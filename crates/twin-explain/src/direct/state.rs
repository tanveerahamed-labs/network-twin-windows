//! Generation-qualified state lookup. State is always joined to the active
//! session and, on return, the exact selected forward epoch. A configuration
//! can support creation, but is never substituted for a missing inventory.
use super::*;

impl Lookup {
    fn fail(mut self, stop: Stop, why: &str) -> Self {
        self.stop = Some(stop);
        self.verdict = match stop {
            Stop::StateMiss | Stop::Unreachable => Verdict::Block,
            _ => Verdict::Hold,
        };
        self.reason = why.into();
        self
    }

    fn select(mut self, state: State, why: &str) -> Self {
        self.selected = Some(state);
        self.verdict = Verdict::Clear;
        self.reason = why.into();
        self
    }
}

fn state_test(
    x: &Input,
    binding: &Binding,
    peer: &Peer,
    at: u32,
    state: &State,
    prior: Option<&State>,
) -> Option<&'static str> {
    if state.session != x.session || state.session_generation != x.generation {
        return Some("other transport incarnation");
    }
    if state.binding != binding.id || state.generation != binding.generation {
        return Some("other binding or generation");
    }
    if state.created > at || at >= state.expires {
        return Some("not live at the selected instant");
    }
    if state.policy != binding.policy {
        return Some("different creation policy");
    }
    if state.original != x.original || state.translated != x.translated {
        return Some("different direct or inverse tuple");
    }
    if let Some(parent) = prior {
        if state.origin != parent.origin
            || state.created != parent.created
            || state.expires != parent.expires
        {
            return Some("different owner, creation instant or timeout");
        }
    } else if state.origin != peer.id || state.created >= at {
        return Some(
            "pre-existing session not established on this owner before the forward packet",
        );
    }
    None
}

fn replication(
    x: &Input,
    binding: &Binding,
    origin: &str,
    peer: &Peer,
    lookup: &mut Lookup,
    (selected_at, at): (u32, u32),
) -> Option<(Stop, &'static str)> {
    let Some(j) = &x.transfers else {
        return Some((Stop::Missing, "missing peer transfer journal"));
    };
    let mut unknown = false;
    let mut found = false;
    lookup.journal = Some(j.evidence.source.clone());
    lookup.journal_complete =
        j.complete && j.evidence.covers(selected_at, x.cutoff) && j.evidence.covers(at, x.cutoff);
    for r in &j.records {
        let relevant = r.from == origin
            && r.to == peer.id
            && r.policy == binding.policy
            && r.session == x.session
            && r.session_generation == x.generation
            && r.binding == binding.id
            && r.generation == binding.generation;
        let failure = if !relevant {
            Some("other transfer endpoints, session, policy or binding generation")
        } else if r.learned > x.cutoff || j.evidence.learned > x.cutoff {
            unknown = true;
            Some("transfer outside the knowledge cut")
        } else {
            match r.at {
                Some(t) if !j.evidence.covers(t, x.cutoff) => Some("outside journal validity"),
                Some(t) if t < selected_at || t > at => Some("outside the handoff interval"),
                Some(t) if t > selected_at && t < at => None,
                _ => {
                    unknown = true;
                    Some("transfer and packet ordering unresolved")
                }
            }
        };
        found |= failure.is_none();
        lookup.transfers.push(Candidate {
            source: r.source.clone(),
            generation: r.generation,
            usable: failure.is_none(),
            reason: failure
                .unwrap_or("transfer after epoch creation and before lookup")
                .into(),
        });
    }
    if found {
        None
    } else if unknown || !lookup.journal_complete {
        Some((Stop::Missing, "transfer coverage or ordering unresolved"))
    } else {
        Some((
            Stop::StateMiss,
            "closed journal has no qualifying transfer before the reply",
        ))
    }
}

/// A matching active inventory is also evidence against fresh creation
/// when it describes an incompatible, already occupied session key.
fn inventory(
    x: &Input,
    binding: &Binding,
    peer: &Peer,
    at: u32,
    expected: Option<&State>,
    fresh: bool,
    lookup: &mut Lookup,
) -> std::result::Result<Option<State>, &'static str> {
    let Some(i) = &peer.inventory else {
        return Ok(None);
    };
    lookup.inventory = Some(i.evidence.source.clone());
    let current = i.evidence.covers(at, x.cutoff);
    lookup.complete = current && i.complete;
    let mut selected: Option<&State> = None;
    let mut incompatible = false;
    let mut impossible = false;
    for r in &i.records {
        let live_key = r.session == x.session
            && r.session_generation == x.generation
            && r.binding == binding.id
            && r.generation == binding.generation
            && r.created <= at
            && at < r.expires;
        let issue = if !current {
            Some("inventory outside validity or knowledge cut")
        } else if live_key && r.created > i.evidence.learned {
            impossible = true;
            Some("the active inventory was learned before the epoch was created")
        } else {
            state_test(x, binding, peer, at, r, expected)
        };
        if issue.is_none() {
            if let Some(prior) = selected {
                incompatible |= r.created != prior.created || r.expires != prior.expires;
            } else {
                selected = Some(r);
            }
        } else if current && live_key {
            incompatible = true;
        }
        lookup.candidates.push(Candidate {
            source: r.source.clone(),
            generation: r.generation,
            usable: issue.is_none(),
            reason: issue.unwrap_or("usable active mapping").into(),
        });
    }
    if impossible {
        Err("active inventory predates creation of the requested epoch")
    } else if fresh && incompatible {
        Err(
            "fresh creation conflicts with an active mapping under the same session and binding generation",
        )
    } else if selected.is_some() && incompatible {
        Err("incompatible state evidence for the same live binding generation")
    } else {
        Ok(selected.cloned())
    }
}

pub(super) fn lookup(
    x: &Input,
    direction: Direction,
    leg: &Pipeline,
    peer: &Peer,
    binding: &Binding,
    previous: Option<(&str, &State)>,
    fallback: bool,
) -> Lookup {
    let at = leg.at;
    let create = leg.phase == Phase::Syn && x.transport == Transport::New;
    let remote = previous.filter(|(from, _)| *from != peer.id);
    let selection = if fallback {
        Selection::Fallback
    } else if create {
        Selection::Create
    } else if remote.is_some() {
        Selection::Replica
    } else {
        Selection::Local
    };
    let mut result = Lookup {
        selection,
        binding: binding.id.clone(),
        required_generation: binding.generation,
        peer: peer.id.clone(),
        policy: binding.policy.clone(),
        ownership: peer
            .ownership
            .as_ref()
            .filter(|e| e.covers(at, x.cutoff))
            .map(|e| e.source.clone()),
        installed: peer
            .installed
            .as_ref()
            .filter(|d| d.evidence.covers(at, x.cutoff))
            .map(|d| d.revision.clone()),
        inventory: None,
        complete: false,
        candidates: vec![],
        journal: None,
        journal_complete: false,
        transfers: vec![],
        selected: None,
        verdict: Verdict::Hold,
        stop: None,
        reason: String::new(),
    };
    if (direction == Direction::Reverse || (x.transport == Transport::New && !create))
        && previous.is_none()
    {
        return result.fail(Stop::Missing, "forward binding was never selected");
    }
    if create {
        let Some(e) = binding
            .configured
            .as_ref()
            .filter(|e| e.covers(at, x.cutoff))
        else {
            return result.fail(
                Stop::Missing,
                "missing effective mapping for fresh creation",
            );
        };
        if result.ownership.is_none() || result.installed.is_none() {
            return result.fail(
                Stop::Missing,
                "missing time-valid owner or deployment for creation",
            );
        }
        if result.installed.as_ref() != Some(&binding.policy) || at >= binding.expires {
            return result.fail(
                Stop::Unreachable,
                "wrong creation revision or elapsed binding timeout",
            );
        }
        let fresh = State {
            source: e.source.clone(),
            session: x.session.clone(),
            session_generation: x.generation,
            binding: binding.id.clone(),
            generation: binding.generation,
            policy: binding.policy.clone(),
            origin: peer.id.clone(),
            created: at,
            expires: binding.expires,
            original: x.original,
            translated: x.translated,
        };
        return match inventory(x, binding, peer, at, Some(&fresh), true, &mut result) {
            Err(reason) => result.fail(Stop::Conflict, reason),
            Ok(Some(state)) => result.select(
                state,
                "observed epoch corroborates fresh creation at the same instant",
            ),
            Ok(None) => result.select(fresh, "fresh epoch created from the effective mapping"),
        };
    }

    // This profile carries a fixed mapping. An existing session can have
    // reached the peer before the first packet in the question. The epoch's
    // creation, not that packet, is the lower bound for a qualifying copy.
    let transfer_issue = remote.and_then(|(origin, state)| {
        replication(x, binding, origin, peer, &mut result, (state.created, at))
    });
    let selected = match inventory(
        x,
        binding,
        peer,
        at,
        previous.map(|(_, s)| s),
        false,
        &mut result,
    ) {
        Ok(value) => value,
        Err(reason) => return result.fail(Stop::Conflict, reason),
    };
    if previous.is_some_and(|(_, s)| at >= s.expires) {
        // Expiry belongs to the selected epoch itself. Retrying the same
        // epoch on an alternate peer cannot restore its validity interval.
        return result.fail(
            Stop::Unreachable,
            "the selected forward epoch expired before inverse lookup",
        );
    }
    if selected.is_none() && result.complete {
        return result.fail(
            Stop::StateMiss,
            "closed peer inventory excludes the requested active epoch",
        );
    }
    if let Some((stop, why)) = transfer_issue {
        return result.fail(stop, why);
    }
    let Some(state) = selected else {
        return result.fail(
            Stop::Missing,
            "active session inventory is absent, stale or incomplete",
        );
    };
    if result.ownership.is_none() || result.installed.is_none() {
        return result.fail(
            Stop::Missing,
            "missing time-valid peer ownership or installed revision",
        );
    }
    if result.installed.as_ref() != Some(&binding.policy) {
        return result.fail(
            Stop::StateMiss,
            "installed revision does not support the pinned creation policy",
        );
    }
    result.select(
        state,
        "live binding, ownership, installed policy and any required transfer agree",
    )
}
