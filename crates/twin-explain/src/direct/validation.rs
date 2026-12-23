use super::*;
use crate::valid_id;

fn address(a: [u8; 4]) -> bool {
    matches!(a, [192, 0, 2, _] | [198, 51, 100, _] | [203, 0, 113, _])
}

fn tuple(h: Header) -> bool {
    address(h.src) && address(h.dst) && h.sport != 0 && h.dport != 0
}

fn evidence(e: &Evidence) -> bool {
    valid_id(&e.source) && e.from < e.until && e.until <= 86_400 && e.learned < 86_400
}

fn identity(id: &Identity) -> bool {
    valid_id(&id.object) && valid_id(&id.incarnation)
}

fn location(l: &Location) -> bool {
    valid_id(&l.device) && valid_id(&l.interface) && valid_id(&l.zone)
}

fn installed(id: &InstalledRule) -> bool {
    valid_id(&id.id) && valid_id(&id.version) && valid_id(&id.source)
}

fn terminal(action: Action, scope: Option<Scope>) -> bool {
    matches!(
        (action, scope),
        (Action::Permit, Some(Scope::Chain | Scope::Stage))
            | (Action::Deny | Action::Reject, Some(Scope::Path))
    )
}

fn validate_peer(p: &mut Peer) -> Result<()> {
    ensure!(
        valid_id(&p.id)
            && p.ownership.as_ref().is_none_or(evidence)
            && p.installed
                .as_ref()
                .is_none_or(|d| valid_id(&d.revision) && evidence(&d.evidence)),
        "invalid peer or installation evidence"
    );
    if let Some(i) = &mut p.inventory {
        ensure!(
            evidence(&i.evidence) && i.records.len() <= 32,
            "invalid state inventory"
        );
        let mut seen = BTreeSet::new();
        for r in &i.records {
            ensure!(
                valid_id(&r.source)
                    && seen.insert(&r.source)
                    && valid_id(&r.session)
                    && valid_id(&r.binding)
                    && valid_id(&r.origin)
                    && valid_id(&r.policy)
                    && r.session_generation > 0
                    && r.generation > 0
                    && r.created < r.expires
                    && r.expires <= 86_400
                    && tuple(r.original)
                    && tuple(r.translated),
                "invalid active state or duplicate source"
            );
        }
        i.records.sort_by(|a, b| a.source.cmp(&b.source));
    }
    Ok(())
}

fn validate_leg(
    leg: &mut Pipeline,
    bindings: &BTreeSet<&str>,
    stages: &mut BTreeSet<String>,
) -> Result<()> {
    validate_peer(&mut leg.peer)?;
    let translator = leg.translation_device.as_deref().unwrap_or(&leg.peer.id);
    ensure!(valid_id(translator), "invalid logical translation device");
    if let Some(f) = &mut leg.fallback {
        ensure!(evidence(&f.evidence), "invalid fallback evidence");
        if let Some(p) = &mut f.peer {
            ensure!(p.id != leg.peer.id, "fallback repeats the same peer");
            validate_peer(p)?;
        }
    }
    let t = &mut leg.terminal;
    ensure!(
        identity(&t.required) && t.substitutes.len() <= 16 && t.substitutes.iter().all(identity),
        "invalid terminal identity or substitution set"
    );
    t.substitutes.sort();
    ensure!(
        !t.substitutes.contains(&t.required) && t.substitutes.windows(2).all(|w| w[0] != w[1]),
        "duplicate authorized identity"
    );
    if let Some(e) = &t.endpoint {
        ensure!(
            address(e.address)
                && e.port > 0
                && evidence(&e.evidence)
                && e.identity.as_ref().is_none_or(identity),
            "invalid scoped endpoint"
        );
    }
    ensure!(
        (1..=16).contains(&leg.stages.len()),
        "empty or oversized packet pipeline"
    );
    leg.stages.sort_by_key(|s| s.order);
    ensure!(
        leg.stages.windows(2).all(|w| w[0].order != w[1].order),
        "ambiguous hook order"
    );
    let mut used = BTreeSet::new();
    for s in &leg.stages {
        ensure!(
            valid_id(&s.id)
                && stages.insert(s.id.clone())
                && location(&s.location)
                && s.evidence.as_ref().is_none_or(evidence)
                && (s.hook == Hook::Route || s.reachable.is_none())
                && (s.hook == Hook::Translate) == s.binding.is_some(),
            "ambiguous stage or hook fields"
        );
        if let Some(id) = &s.binding {
            ensure!(
                s.location.device == translator && used.insert(id.as_str()),
                "wrong translation device or duplicate translation"
            );
        }
    }
    ensure!(used == *bindings, "each binding needs one hook on each leg");
    Ok(())
}

fn validate_policy(p: &mut Policy) -> Result<()> {
    ensure!(
        valid_id(&p.stage)
            && valid_id(&p.revision)
            && valid_id(&p.entry)
            && location(&p.location)
            && evidence(&p.evidence)
            && p.rules.len() <= 64
            && p.default
                .is_none_or(|a| matches!(a, Action::Permit | Action::Deny | Action::Reject)),
        "invalid policy or default"
    );
    p.rules
        .sort_by(|a, b| (&a.chain, a.order).cmp(&(&b.chain, b.order)));
    ensure!(
        p.rules
            .windows(2)
            .all(|w| w[0].chain != w[1].chain || w[0].order != w[1].order),
        "repeated instruction position"
    );
    let mut ids = BTreeSet::new();
    for r in &p.rules {
        ensure!(
            valid_id(&r.chain)
                && installed(&r.identity)
                && ids.insert((&r.identity.id, &r.identity.version))
                && r.match_if.as_ref().is_none_or(|v| valid_id(&v.key))
                && r.conditions.len() <= 4
                && matches!(r.action, Action::Call | Action::Jump) == r.target.is_some()
                && r.target.as_deref().is_none_or(valid_id),
            "invalid chain, rule version, target or match condition"
        );
        if let Some(a) = &r.alternative {
            ensure!(
                valid_id(&a.when.key)
                    && installed(&a.identity)
                    && ids.insert((&a.identity.id, &a.identity.version)),
                "ambiguous installed rule version"
            );
        }
        match r.action {
            Action::Permit | Action::Deny | Action::Reject => {
                ensure!(terminal(r.action, r.scope), "invalid terminal scope")
            }
            _ => ensure!(r.scope.is_none(), "scope on nonterminal instruction"),
        }
        for c in &r.conditions {
            ensure!(
                c.src.is_none_or(address)
                    && c.dst.is_none_or(address)
                    && c.sport != Some(0)
                    && c.dport != Some(0)
                    && (c.src.is_some()
                        || c.dst.is_some()
                        || c.sport.is_some()
                        || c.dport.is_some()),
                "invalid header clause, use an empty list for a wildcard"
            );
        }
    }
    Ok(())
}

impl Input {
    pub fn canonical(&self) -> Result<Self> {
        ensure!(
            valid_id(&self.realm)
                && valid_id(&self.session)
                && self.generation > 0
                && self.cutoff < 86_400
                && self.forward.at <= self.reverse.at
                && self.reverse.at < 86_400
                && tuple(self.original)
                && tuple(self.translated),
            "invalid direct session, timing or documentation tuple"
        );
        ensure!(
            matches!(
                (self.transport, self.forward.phase, self.reverse.phase),
                (Transport::New, Phase::Syn, Phase::SynAck)
                    | (
                        Transport::Existing,
                        Phase::Ack | Phase::Request,
                        Phase::Ack | Phase::Response
                    )
            ),
            "select fresh synchronization or existing TCP packets"
        );
        ensure!(
            (1..=2).contains(&self.bindings.len()) && self.policies.len() <= 32,
            "empty or oversized binding or policy population"
        );
        let mut x = self.clone();
        let mut ids = BTreeSet::new();
        let mut source = false;
        let mut destination = false;
        x.bindings.sort_by(|a, b| a.id.cmp(&b.id));
        for b in &x.bindings {
            ensure!(
                valid_id(&b.id)
                    && valid_id(&b.policy)
                    && ids.insert(b.id.as_str())
                    && b.generation > 0
                    && (1..=86_400).contains(&b.expires)
                    && b.configured.as_ref().is_none_or(evidence),
                "invalid binding"
            );
            if b.part != Part::Destination {
                ensure!(!source, "duplicate source translation");
                source = true;
            }
            if b.part != Part::Source {
                ensure!(!destination, "duplicate destination translation");
                destination = true;
            }
        }
        ensure!(
            source || (x.original.src, x.original.sport) == (x.translated.src, x.translated.sport),
            "unbound source transformation"
        );
        ensure!(
            destination
                || (x.original.dst, x.original.dport) == (x.translated.dst, x.translated.dport),
            "unbound destination transformation"
        );
        let mut stages = BTreeSet::new();
        validate_leg(&mut x.forward, &ids, &mut stages)?;
        validate_leg(&mut x.reverse, &ids, &mut stages)?;
        if let Some(q) = &mut x.sequence {
            ensure!(
                x.transport == Transport::New
                    && x.reverse.at <= q.ack_at
                    && q.ack_at <= q.request_at
                    && q.request_at <= q.response_at
                    && q.response_at < 86_400
                    && q.forward_peer.id == x.forward.peer.id
                    && q.reverse_peer.id == x.reverse.peer.id,
                "invalid sequence chronology, mode or peer"
            );
            validate_peer(&mut q.forward_peer)?;
            validate_peer(&mut q.reverse_peer)?;
        }
        if let Some(j) = &mut x.transfers {
            ensure!(
                evidence(&j.evidence) && j.records.len() <= 32,
                "invalid replication journal"
            );
            let mut seen = BTreeSet::new();
            for t in &j.records {
                ensure!(
                    valid_id(&t.source)
                        && (t.learned > x.cutoff || seen.insert(&t.source))
                        && valid_id(&t.from)
                        && valid_id(&t.to)
                        && t.from != t.to
                        && valid_id(&t.session)
                        && valid_id(&t.binding)
                        && valid_id(&t.policy)
                        && t.session_generation > 0
                        && t.generation > 0
                        && t.at.is_none_or(|at| at <= t.learned)
                        && t.learned < 86_400,
                    "invalid transfer or duplicate transfer source"
                );
            }
            j.records.sort_by(|a, b| a.source.cmp(&b.source));
        }
        let mut seen = BTreeSet::new();
        for p in &mut x.policies {
            validate_policy(p)?;
            ensure!(
                p.evidence.learned > x.cutoff || seen.insert((&p.stage, &p.evidence.source)),
                "ambiguous policy source"
            );
        }
        x.policies
            .sort_by(|a, b| (&a.stage, &a.evidence.source).cmp(&(&b.stage, &b.evidence.source)));
        if let Some(c) = &x.required_control {
            ensure!(
                valid_id(&c.rule)
                    && c.version.as_deref().is_none_or(valid_id)
                    && terminal(c.action, Some(c.scope))
                    && c.phase.is_none_or(|phase| x
                        .moments()
                        .iter()
                        .any(|&(d, p, _)| d == c.direction && p == phase))
                    && x.pipeline(c.direction)
                        .stages
                        .iter()
                        .any(|s| s.hook == Hook::Policy && s.id == c.stage),
                "invalid control target or scope"
            );
        }
        ensure!(x.keys().len() <= 4, "at most four shared binary choices");
        Ok(x)
    }

    fn moments(&self) -> Vec<(Direction, Phase, u32)> {
        let mut events = vec![
            (Direction::Forward, self.forward.phase, self.forward.at),
            (Direction::Reverse, self.reverse.phase, self.reverse.at),
        ];
        if let Some(q) = &self.sequence {
            events.extend([
                (Direction::Forward, Phase::Ack, q.ack_at),
                (Direction::Forward, Phase::Request, q.request_at),
                (Direction::Reverse, Phase::Response, q.response_at),
            ]);
        }
        events
    }

    pub(super) fn keys(&self) -> BTreeSet<&str> {
        let times = self.moments();
        self.policies
            .iter()
            .filter(|p| {
                times.iter().any(|&(direction, _, at)| {
                    self.pipeline(direction).stages.iter().any(|s| {
                        s.id == p.stage
                            && s.hook == Hook::Policy
                            && s.location == p.location
                            && s.evidence
                                .as_ref()
                                .is_some_and(|e| e.covers(at, self.cutoff))
                    }) && p.evidence.covers(at, self.cutoff)
                })
            })
            .flat_map(|p| &p.rules)
            .flat_map(|r| {
                r.match_if
                    .iter()
                    .map(|m| m.key.as_str())
                    .chain(r.alternative.iter().map(|a| a.when.key.as_str()))
            })
            .collect()
    }
}

impl Peer {
    fn retain_visible(&mut self, cutoff: u32) {
        if self.ownership.as_ref().is_some_and(|e| e.learned > cutoff) {
            self.ownership = None;
        }
        if self
            .installed
            .as_ref()
            .is_some_and(|d| d.evidence.learned > cutoff)
        {
            self.installed = None;
        }
        if self
            .inventory
            .as_ref()
            .is_some_and(|i| i.evidence.learned > cutoff)
        {
            self.inventory = None;
        }
    }
}

impl Input {
    /// Preserve the requested pipeline and each missing boundary, but make
    /// future records indistinguishable from withheld evidence in *all*
    /// witnesses, exclusions, choices, counters and the model commitment.
    pub(super) fn visible(mut self) -> Self {
        let cutoff = self.cutoff;
        self.policies.retain(|p| p.evidence.learned <= cutoff);
        for b in &mut self.bindings {
            if b.configured.as_ref().is_some_and(|e| e.learned > cutoff) {
                b.configured = None;
            }
        }
        if let Some(j) = &mut self.transfers {
            if j.evidence.learned > cutoff {
                self.transfers = None;
            } else {
                j.records.retain(|r| r.learned <= cutoff);
            }
        }
        if let Some(q) = &mut self.sequence {
            q.forward_peer.retain_visible(cutoff);
            q.reverse_peer.retain_visible(cutoff);
        }
        for leg in [&mut self.forward, &mut self.reverse] {
            leg.peer.retain_visible(cutoff);
            if let Some(f) = &mut leg.fallback {
                if f.evidence.learned > cutoff {
                    leg.fallback = None;
                } else if let Some(peer) = &mut f.peer {
                    peer.retain_visible(cutoff);
                }
            }
            for stage in &mut leg.stages {
                if stage.evidence.as_ref().is_none_or(|e| e.learned > cutoff) {
                    stage.evidence = None;
                    stage.reachable = None;
                }
            }
            if leg
                .terminal
                .endpoint
                .as_ref()
                .is_some_and(|e| e.evidence.learned > cutoff)
            {
                leg.terminal.endpoint = None;
            }
        }
        self
    }
}
