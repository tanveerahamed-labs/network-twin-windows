use super::*;
use crate::service::Peer;
use std::net::{Ipv4Addr, SocketAddrV4};

type Issues = BTreeSet<Issue>;

impl Issue {
    fn conflict(&self) -> bool {
        matches!(
            self,
            Self::SelectionConflict
                | Self::CacheConflict
                | Self::ClockConflict
                | Self::BridgeConflict
                | Self::IdentityConflict
        )
    }
}

// No substring matching on free-form translated tuples. Only a canonical
// numeric IPv4 tuple in the existing flow::Header::describe format can
// establish that the service peer and clock record name the same endpoint.
fn destination(peer: &Peer) -> Option<Ipv4Addr> {
    let (src, dst) = peer.translated_tuple.split_once(" → ")?;
    let source = src.parse::<SocketAddrV4>().ok()?;
    let target = dst.parse::<SocketAddrV4>().ok()?;
    (source.port() != 0
        && target.port() != 0
        && source.to_string() == src
        && target.to_string() == dst)
        .then_some(*target.ip())
}

fn ticks(time: clock::Time) -> (clock::Ns, clock::Ns) {
    match time {
        clock::Time::Point(t) => (t, t),
        clock::Time::Interval(i) => (i.from_ns, clock::Ns(i.until_ns.0 - 1)),
    }
}

// The generic service verdict permits adjacent identity intervals from
// several observers. This join requires coverage from the *named* issuer.
fn principal_covered(
    authority: &Authority,
    peer: &Peer,
    service: &[&Event],
    time: clock::Time,
) -> bool {
    let mut ranges: Vec<_> = service
        .iter()
        .filter_map(|e| {
            if let Fact::Identity {
                identity,
                from,
                through,
            } = &e.fact
                && e.observer == authority.identity_issuer
                && identity == &peer.identity
            {
                Some((authority.tick(*from), authority.tick(*through + 1)))
            } else {
                None
            }
        })
        .collect();
    ranges.sort_unstable();
    let (mut needed, last) = ticks(time);
    for (start, until) in ranges {
        if start > needed {
            break;
        }
        needed = needed.max(until);
    }
    needed > last
}

fn targets(
    issues: &mut Issues,
    authority: &Authority,
    service: &[&Event],
    peer: &Peer,
    actual: &clock::Attribution,
) {
    if let Some(member) = &actual.handler {
        if authority.identity_issuer != member.issuer
            || peer.identity.member != member.entity
            || peer.identity.incarnation != member.incarnation
        {
            issues.insert(Issue::IdentityConflict);
        }
    } else {
        issues.insert(Issue::UnknownIncarnation);
    }
    if actual
        .time
        .is_none_or(|t| !principal_covered(authority, peer, service, t))
    {
        issues.insert(Issue::UnverifiedIssuer);
    }
    match (destination(peer), actual.address) {
        (Some(a), Some(b)) if a != b => {
            issues.insert(Issue::IdentityConflict);
        }
        (Some(_), Some(_)) => {}
        _ => {
            issues.insert(Issue::UnverifiedTuple);
        }
    }
}

fn originals(
    issues: &mut Issues,
    authority: &Authority,
    window: &Window,
    service: &[&Event],
    finding: &clock::Finding,
) {
    let mut shared = false;
    for o in &finding.observations {
        let clock::Fact::Dispatch {
            operation,
            generation,
            stream,
            ..
        } = &o.fact
        else {
            continue;
        };
        if operation != &window.key.operation {
            issues.insert(Issue::BridgeConflict);
        }
        let Some(event) = service.iter().find(|e| e.id == o.id) else {
            continue;
        };
        let Fact::Bridge {
            key,
            peer,
            stream: output,
            ..
        } = &event.fact
        else {
            issues.insert(Issue::BridgeConflict);
            continue;
        };
        if key != &window.key
            || event.observer != window.witness.observer
            || peer.generation.as_ref() != Some(generation)
            || output.as_ref() != Some(stream)
        {
            issues.insert(Issue::BridgeConflict);
            continue;
        }
        if o.known_ns < authority.tick(event.known_at)
            || o.known_ns >= authority.tick(event.known_at + 1)
        {
            issues.insert(Issue::ClockConflict);
        }
        shared = true;
    }
    if !shared {
        issues.insert(Issue::MissingCommonLocator);
    }
}

fn clocks(
    issues: &mut Issues,
    authority: &Authority,
    service: &[&Event],
    finding: &clock::Finding,
) {
    let Some(time) = finding.actual.time.or(finding.feasible) else {
        return;
    };
    let (first, last) = ticks(time);
    let mut lower = first;
    let mut upper = last;
    for e in service {
        let start = authority.tick(e.at);
        let end = clock::Ns(authority.tick(e.latest + 1).0 - 1);
        match e.fact {
            Fact::Accepted { .. } => {
                lower = lower.max(start);
                if finding.arrival_ns.is_some_and(|t| t < start || t > end) {
                    issues.insert(Issue::ClockConflict);
                }
            }
            Fact::Bridge { .. } => {
                lower = lower.max(start);
                upper = upper.min(end);
            }
            Fact::Exchange { .. } => upper = upper.min(end),
            _ => {}
        }
    }
    // Require one common instant across *all* original observations. If
    // the precise ledger gave a dispatch, require its whole surviving
    // interval to fit. Never pick a favorable tick out of a wider claim.
    if lower > upper || (finding.actual.time.is_some() && (lower, upper) != (first, last)) {
        issues.insert(Issue::ClockConflict);
    }
}

pub(super) fn reconcile(
    window: &Window,
    authority: &Authority,
    attempt: &AttemptOutcome,
    selection: clock::Analysis,
    all: &[&Event],
) -> Report {
    let finding = &selection.current;
    let actual = &finding.actual;
    let mut issues = Issues::new();
    let service: Vec<_> = all
        .iter()
        .copied()
        .filter(|e| {
            attempt.dispatch.witnesses.contains(&e.id)
                || (e.fact.key() == Some(&window.key)
                    && matches!(
                        e.fact,
                        Fact::Accepted { .. } | Fact::Bridge { .. } | Fact::CacheOnly { .. }
                    ))
        })
        .collect();
    let has_bridge = service
        .iter()
        .any(|e| matches!(&e.fact, Fact::Bridge{key,..} if key == &window.key));
    let has_cache = service
        .iter()
        .any(|e| matches!(e.fact, Fact::CacheOnly { .. }));
    if actual.dispatch == history::State::Conflict
        || actual.identity_state == history::State::Conflict
        || finding.feasible.is_none()
        || (finding.arrival_ns.is_none()
            && finding
                .observations
                .iter()
                .any(|o| matches!(o.fact, clock::Fact::Arrival { .. })))
    {
        issues.insert(Issue::SelectionConflict);
    }
    if has_cache && (!actual.bridges.is_empty() || attempt.dispatch.verdict != Verdict::Block) {
        issues.insert(Issue::CacheConflict);
    }
    clocks(&mut issues, authority, &service, finding);
    if attempt.dispatch.verdict != Verdict::Block {
        if !service
            .iter()
            .any(|e| matches!(e.fact, Fact::Accepted { .. }))
        {
            issues.insert(Issue::UnverifiedAcceptance);
        }
        if !has_bridge {
            issues.insert(Issue::MissingServiceBridge);
        } else if attempt.dispatch.verdict != Verdict::Clear {
            issues.insert(Issue::UnresolvedServiceDispatch);
        }
        if actual.bridges.is_empty() {
            issues.insert(Issue::MissingPreciseBridge);
        } else {
            originals(&mut issues, authority, window, all, finding);
            if let Some(peer) = &attempt.peer {
                targets(&mut issues, authority, &service, peer, actual);
            }
        }
    }
    let status = if issues.iter().any(Issue::conflict) {
        Status::Conflict
    } else if attempt.dispatch.verdict == Verdict::Block {
        Status::NoDispatch
    } else if issues.is_empty()
        && attempt.dispatch.verdict == Verdict::Clear
        && actual.dispatch == history::State::Observed
        && actual.handler.is_some()
    {
        Status::Attributed
    } else {
        Status::Unresolved
    };
    let handler = if status == Status::Attributed {
        actual.handler.clone()
    } else {
        None
    };
    Report {
        key: window.key.clone(),
        authority: authority.clone(),
        witness: window.witness.clone(),
        status,
        no_dispatch_possible: status == Status::NoDispatch
            || (status == Status::Unresolved && !has_bridge && finding.no_dispatch_possible),
        handler,
        selection,
        issues: issues.into_iter().collect(),
        service_witnesses: service.iter().map(|e| e.id.clone()).collect(),
    }
}
