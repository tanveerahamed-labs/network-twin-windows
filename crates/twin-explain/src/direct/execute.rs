use super::*;

struct Path<'a> {
    model: &'a Input,
    leg: &'a Pipeline,
    choices: &'a BTreeMap<String, bool>,
    previous: Option<&'a Trace>,
    epoch: Option<&'a Trace>,
    using_fallback: bool,
    trace: Trace,
}

fn translated(mut current: Header, target: Header, direction: Direction, part: Part) -> Header {
    let reverse = direction == Direction::Reverse;
    if part == Part::Both || (part == Part::Source) != reverse {
        current.src = target.src;
        current.sport = target.sport;
    }
    if part == Part::Both || (part == Part::Destination) != reverse {
        current.dst = target.dst;
        current.dport = target.dport;
    }
    current
}

impl Stage {
    /// A gap cites the pipeline's required hook when no placement record is visible.
    fn source(&self) -> &str {
        self.evidence.as_ref().map_or(&self.id, |e| &e.source)
    }
}

impl Trace {
    fn selected(&self, id: &str) -> Option<(&str, &State)> {
        self.steps.iter().find_map(|step| match &step.detail {
            Event::Translation { lookup } if lookup.binding == id => {
                lookup.selected.as_ref().map(|s| (lookup.peer.as_str(), s))
            }
            _ => None,
        })
    }
}

impl<'a> Path<'a> {
    fn new(
        model: &'a Input,
        choices: &'a BTreeMap<String, bool>,
        direction: Direction,
        leg: &'a Pipeline,
        previous: Option<&'a Trace>,
        epoch: Option<&'a Trace>,
        source: Option<&Trace>,
    ) -> Self {
        let (original, expected) = match direction {
            Direction::Forward => (model.original, model.translated),
            Direction::Reverse => (inverse(model.translated), inverse(model.original)),
        };
        let sender = match source {
            None => Some(model.reverse.terminal.required.clone()),
            Some(t) => {
                t.actual_object
                    .clone()
                    .zip(t.actual.clone())
                    .map(|(object, incarnation)| Identity {
                        object,
                        incarnation,
                    })
            }
        };
        Self {
            model,
            leg,
            choices,
            previous,
            epoch,
            using_fallback: false,
            trace: Trace {
                direction,
                phase: leg.phase,
                at: leg.at,
                peer: leg.peer.id.clone(),
                started: false,
                reason: String::new(),
                sender,
                sender_source: source.and_then(|t| t.terminal_source.clone()),
                original,
                current: original,
                expected,
                steps: vec![],
                frontier: None,
                terminal_source: None,
                actual: None,
                actual_object: None,
                traversal: Verdict::Hold,
                identity: Verdict::Hold,
                verdict: Verdict::Hold,
            },
        }
    }

    fn event(
        &mut self,
        s: &Stage,
        source: &str,
        revision: Option<&str>,
        detail: Event,
        after: Header,
    ) {
        self.trace.steps.push(Step {
            stage: s.id.clone(),
            order: s.order,
            location: s.location.clone(),
            source: source.into(),
            revision: revision.map(String::from),
            before: self.trace.current,
            after,
            detail,
        });
        self.trace.current = after;
    }

    fn halt(
        &mut self,
        s: &Stage,
        stop: Stop,
        why: &str,
        next: String,
        pending: Vec<Pointer>,
    ) -> bool {
        self.trace.traversal = match stop {
            Stop::Denied | Stop::Rejected | Stop::StateMiss | Stop::Unreachable => Verdict::Block,
            _ => Verdict::Hold,
        };
        self.trace.verdict = self.trace.traversal;
        self.trace.reason = why.into();
        self.trace.frontier = Some(Frontier {
            boundary: Boundary::Stage,
            stage: s.id.clone(),
            stop,
            reason: why.into(),
            next,
            pending,
            remaining_stages: self
                .leg
                .stages
                .iter()
                .filter(|x| x.order > s.order)
                .map(|x| x.id.clone())
                .collect(),
        });
        false
    }

    fn translation(&mut self, s: &Stage) -> bool {
        let binding = self
            .model
            .bindings
            .iter()
            .find(|b| Some(&b.id) == s.binding.as_ref())
            .expect("validated hook");
        let prior = self.epoch.and_then(|t| t.selected(&binding.id));
        loop {
            let peer = if self.using_fallback {
                self.leg
                    .fallback
                    .as_ref()
                    .and_then(|f| f.peer.as_ref())
                    .expect("verified fallback")
            } else {
                &self.leg.peer
            };
            let lookup = state::lookup(
                self.model,
                self.trace.direction,
                self.leg,
                peer,
                binding,
                prior,
                self.using_fallback,
            );
            let after = if lookup.verdict == Verdict::Clear {
                translated(
                    self.trace.current,
                    self.trace.expected,
                    self.trace.direction,
                    binding.part,
                )
            } else {
                self.trace.current
            };
            let stop = lookup.stop;
            let reason = lookup.reason.clone();
            let installed = lookup.installed.clone();
            self.event(
                s,
                s.source(),
                installed.as_deref(),
                Event::Translation {
                    lookup: Box::new(lookup),
                },
                after,
            );
            let Some(stop) = stop else { return true };
            let hint = format!(
                "Check {} session {} transport {} binding {} generation {} at {}. Verify owner, mapping, expiry, installed {} and transfer order.",
                peer.id,
                self.model.session,
                self.model.generation,
                binding.id,
                binding.generation,
                self.leg.at,
                binding.policy
            );
            if stop != Stop::StateMiss || self.using_fallback {
                return self.halt(s, stop, &reason, hint, vec![]);
            }
            let Some(f) = self
                .leg
                .fallback
                .as_ref()
                .filter(|f| f.evidence.covers(self.leg.at, self.model.cutoff))
            else {
                return self.halt(
                    s,
                    Stop::Missing,
                    "local state miss with unresolved fallback",
                    format!(
                        "Establish the fallback policy on {} at {} for binding {}.",
                        peer.id, self.leg.at, binding.id
                    ),
                    vec![],
                );
            };
            self.event(
                s,
                &f.evidence.source,
                None,
                Event::Fallback {
                    peer: f.peer.as_ref().map(|p| p.id.clone()),
                },
                self.trace.current,
            );
            if f.peer.is_none() {
                return self.halt(s, stop, &reason, hint, vec![]);
            }
            // A declared fallback remains selected for all subsequent lookups.
            self.using_fallback = true;
        }
    }

    fn policy(&mut self, s: &Stage) -> bool {
        let mut applicable = vec![];
        let mut excluded = vec![];
        for p in self.model.policies.iter().filter(|p| p.stage == s.id) {
            if p.location == s.location && p.evidence.covers(self.leg.at, self.model.cutoff) {
                applicable.push(p);
            } else {
                excluded.push(p.evidence.source.clone());
            }
        }
        self.event(
            s,
            s.source(),
            None,
            Event::Attachment {
                applicable: applicable
                    .iter()
                    .map(|p| p.evidence.source.clone())
                    .collect(),
                excluded,
            },
            self.trace.current,
        );
        let &[p] = applicable.as_slice() else {
            let (stop, why) = if applicable.is_empty() {
                (
                    Stop::Missing,
                    "effective attachment and default unavailable at this hook",
                )
            } else {
                (
                    Stop::Conflict,
                    "multiple effective policy records at the same hook",
                )
            };
            return self.halt(s, stop, why, format!(
                "Identify the effective {:?} {:?} policy, revision and default on {} interface {} zone {} at {}.",
                self.trace.direction, s.location.attachment, s.location.device, s.location.interface, s.location.zone, self.leg.at
            ), vec![]);
        };
        self.instructions(s, p)
    }

    fn policy_event(&mut self, s: &Stage, p: &Policy, event: Event) {
        self.event(
            s,
            &p.evidence.source,
            Some(&p.revision),
            event,
            self.trace.current,
        )
    }

    fn apply_default(&mut self, s: &Stage, p: &Policy) -> bool {
        self.policy_event(s, p, Event::Default { action: p.default });
        match p.default {
            Some(Action::Permit) => true,
            Some(Action::Deny) => self.halt(
                s,
                Stop::Denied,
                "policy default denied the packet",
                format!("Review the default of {} at {}.", p.revision, s.id),
                vec![],
            ),
            Some(Action::Reject) => self.halt(
                s,
                Stop::Rejected,
                "policy default rejected the packet",
                format!("Review the default of {} at {}.", p.revision, s.id),
                vec![],
            ),
            _ => self.halt(
                s,
                Stop::Missing,
                "applicable default not evidenced",
                format!(
                    "Supply the {:?} default for {} on {} interface {} at {}.",
                    s.location.attachment,
                    p.revision,
                    s.location.device,
                    s.location.interface,
                    self.leg.at
                ),
                vec![],
            ),
        }
    }

    fn instructions(&mut self, s: &Stage, p: &Policy) -> bool {
        let mut current = p.pointer(&p.entry, None);
        let mut stack: Vec<Pointer> = vec![];
        let mut visited = BTreeSet::new();
        loop {
            if self.trace.steps.len() >= 96 || !visited.insert((current.clone(), stack.clone())) {
                stack.push(current);
                return self.halt(
                    s,
                    Stop::Unsupported,
                    "cycle or instruction limit in policy continuation",
                    format!(
                        "Resolve the repeated continuation or shorten the path in {}.",
                        p.revision
                    ),
                    stack,
                );
            }
            let Some(order) = current.order else {
                self.policy_event(
                    s,
                    p,
                    Event::ChainEnd {
                        stack: stack.clone(),
                        continuation: if p.complete {
                            stack.last().cloned()
                        } else {
                            None
                        },
                    },
                );
                if !p.complete {
                    let next = format!(
                        "Supply the remaining instructions of {} chain {} and its effective default.",
                        p.revision, current.chain
                    );
                    stack.push(current);
                    return self.halt(s, Stop::Missing, "unobserved policy suffix", next, stack);
                }
                if let Some(resume) = stack.pop() {
                    current = resume;
                    continue;
                }
                return self.apply_default(s, p);
            };
            let r = p
                .rules
                .iter()
                .find(|r| r.chain == current.chain && r.order == order)
                .expect("instruction pointer");
            let identity = r
                .alternative
                .as_ref()
                .filter(|a| self.chosen(&a.when))
                .map(|a| &a.identity)
                .unwrap_or(&r.identity);
            let predicates: Vec<_> = r.conditions.iter().map(|c| c.test(&self.trace)).collect();
            let phase_matched = r.phase.is_none_or(|v| v == self.trace.phase);
            let matched = phase_matched
                && predicates.iter().all(|t| t.matched)
                && r.match_if.as_ref().is_none_or(|v| self.chosen(v));
            let suffix = p.pointer(&current.chain, Some(order));
            let mut continuation = Some(suffix.clone());
            let mut return_address = None;
            let mut unsupported = false;
            if matched {
                match r.action {
                    Action::Call | Action::Jump => {
                        let target = r.target.as_deref().expect("validated branch");
                        let destination = p.pointer(target, None);
                        if r.action == Action::Call {
                            return_address = Some(suffix.clone());
                        }
                        unsupported = destination.order.is_none()
                            || current.chain == target
                            || stack.iter().any(|ptr| ptr.chain == target)
                            || (r.action == Action::Call && stack.len() >= 8);
                        continuation = (!unsupported).then_some(destination);
                    }
                    Action::Return => continuation = stack.last().cloned(),
                    Action::Permit if r.scope == Some(Scope::Chain) => {
                        continuation = stack.last().cloned()
                    }
                    Action::Deny | Action::Reject | Action::Permit => continuation = None,
                    Action::Unsupported => {
                        unsupported = true;
                        continuation = None;
                    }
                    Action::Log | Action::Continue => (),
                }
            }
            self.policy_event(
                s,
                p,
                Event::Instruction {
                    instruction: Box::new(Instruction {
                        pointer: current.clone(),
                        identity: identity.clone(),
                        stack: stack.clone(),
                        predicates,
                        phase_matched,
                        uncertain_match: r.match_if.clone(),
                        matched,
                        action: r.action,
                        scope: r.scope,
                        continuation: continuation.clone(),
                        return_address,
                        winner: matched && r.scope.is_some(),
                    }),
                },
            );
            if unsupported {
                stack.push(suffix);
                return self.halt(s, Stop::Unsupported, "unsupported recursion, target or continuation",
                    format!("Resolve {} chain {} order {} and its caller continuation before using the pending suffix.",
                            p.revision, current.chain, order), stack);
            }
            if matched {
                match r.action {
                    Action::Call => stack.push(suffix),
                    Action::Return => {
                        if stack.pop().is_none() {
                            return self.apply_default(s, p);
                        }
                    }
                    Action::Permit => {
                        if r.scope == Some(Scope::Stage) || stack.pop().is_none() {
                            return true;
                        }
                    }
                    Action::Deny | Action::Reject => {
                        let stop = if r.action == Action::Deny {
                            Stop::Denied
                        } else {
                            Stop::Rejected
                        };
                        return self.halt(
                            s,
                            stop,
                            "a terminal policy instruction consumed the packet",
                            format!(
                                "Review {} version {} at {} chain {} order {}.",
                                identity.id, identity.version, s.id, r.chain, order
                            ),
                            vec![],
                        );
                    }
                    _ => (),
                }
            }
            current = continuation.expect("continuing instruction");
        }
    }

    fn chosen(&self, c: &Choice) -> bool {
        self.choices.get(&c.key) == Some(&c.value)
    }

    fn finish(mut self) -> Trace {
        let terminal = &self.leg.terminal;
        let Some(e) = &terminal
            .endpoint
            .as_ref()
            .filter(|e| e.evidence.covers(self.leg.at, self.model.cutoff))
        else {
            self.trace.reason = "terminal ownership or tuple evidence unavailable".into();
            self.trace.frontier = Some(Frontier {
                boundary: Boundary::Terminal,
                stage: "terminal".into(),
                stop: Stop::Missing,
                reason: self.trace.reason.clone(),
                next: format!(
                    "Establish the terminal address, port and incarnation of {} at {}.",
                    terminal.required.object, self.leg.at
                ),
                pending: vec![],
                remaining_stages: vec![],
            });
            return self.trace;
        };
        self.trace.terminal_source = Some(e.evidence.source.clone());
        if self.trace.current != self.trace.expected
            || (self.trace.current.dst, self.trace.current.dport) != (e.address, e.port)
        {
            self.trace.reason = "no matching endpoint for the resulting tuple".into();
            self.trace.traversal = Verdict::Block;
            self.trace.verdict = Verdict::Block;
            self.trace.frontier = Some(Frontier {
                boundary: Boundary::Terminal,
                stage: "terminal".into(),
                stop: Stop::Unreachable,
                reason: self.trace.reason.clone(),
                next: format!(
                    "Compare the resulting header with endpoint {}.",
                    e.evidence.source
                ),
                pending: vec![],
                remaining_stages: vec![],
            });
            return self.trace;
        }
        self.trace.traversal = Verdict::Clear;
        if let Some(identity) = &e.identity {
            self.trace.actual = Some(identity.incarnation.clone());
            self.trace.actual_object = Some(identity.object.clone());
            if identity == &terminal.required || terminal.substitutes.contains(identity) {
                self.trace.identity = Verdict::Clear;
                self.trace.reason = "tuple reached a required or authorized incarnation".into();
            } else {
                self.trace.identity = Verdict::Block;
                self.trace.reason = "tuple reached a different, unauthorized incarnation".into();
            }
        } else {
            self.trace.reason = "tuple reached but terminal incarnation unresolved".into();
            self.trace.frontier = Some(Frontier {
                boundary: Boundary::Terminal,
                stage: "terminal".into(),
                stop: Stop::Missing,
                reason: self.trace.reason.clone(),
                next: format!(
                    "Bind endpoint {} to an incarnation at {}.",
                    e.evidence.source, self.leg.at
                ),
                pending: vec![],
                remaining_stages: vec![],
            });
        }
        self.trace.verdict = Verdict::all([self.trace.traversal, self.trace.identity]);
        self.trace
    }

    fn sender_gap(mut self, why: &str, next: String) -> Trace {
        self.trace.reason = why.into();
        self.trace.sender = None;
        self.trace.sender_source = None;
        self.trace.frontier = Some(Frontier {
            boundary: Boundary::Sender,
            stage: "responder".into(),
            stop: Stop::Missing,
            reason: why.into(),
            next,
            pending: vec![],
            remaining_stages: self.leg.stages.iter().map(|s| s.id.clone()).collect(),
        });
        self.trace
    }

    fn run(mut self) -> Trace {
        if let Some(t) = self.previous
            && (t.traversal != Verdict::Clear || t.actual.is_none() || self.trace.sender.is_none())
        {
            self.trace.traversal = if t.traversal == Verdict::Block {
                Verdict::Block
            } else {
                Verdict::Hold
            };
            self.trace.verdict = self.trace.traversal;
            self.trace.reason = format!(
                "{:?} requires completion of {:?} at an identified endpoint",
                self.trace.phase, t.phase
            );
            self.trace.sender = None;
            self.trace.sender_source = None;
            self.trace.frontier = Some(Frontier {
                boundary: Boundary::Sender,
                stage: "responder".into(),
                stop: Stop::Dependent,
                reason: self.trace.reason.clone(),
                next: format!(
                    "Resolve the {:?} terminal and identity before {:?}.",
                    t.phase, self.trace.phase
                ),
                pending: vec![],
                remaining_stages: self.leg.stages.iter().map(|s| s.id.clone()).collect(),
            });
            return self.trace;
        }
        if self.previous.is_some() {
            // Delivery authorization concerns the receiving object. It
            // supplies neither a new sender lease nor a TCP state handoff.
            let source = match self.trace.direction {
                Direction::Forward => &self.model.reverse.terminal,
                Direction::Reverse => &self.model.forward.terminal,
            };
            let phase = self.trace.phase;
            let at = self.leg.at;
            if !source.endpoint.as_ref().is_some_and(|ep| {
                ep.evidence.covers(at, self.model.cutoff) && ep.identity == self.trace.sender
            }) {
                return self.sender_gap(
                    "sender identity is not supported at transmission time",
                    format!(
                        "Confirm the same sender incarnation on the endpoint for {phase:?} at {at}."
                    ),
                );
            }
            if self.trace.direction == Direction::Forward
                && self.trace.sender.as_ref() != Some(&source.required)
            {
                let session = self.model.session.clone();
                let generation = self.model.generation;
                return self.sender_gap("return delivery substitution cannot establish continuity of the initiating TCP endpoint",
                    format!("Verify that session {session} generation {generation} remains on the initiating incarnation for {phase:?} at {at}."));
            }
        }
        self.trace.started = true;
        for s in &self.leg.stages {
            if !s
                .evidence
                .as_ref()
                .is_some_and(|e| e.covers(self.leg.at, self.model.cutoff))
            {
                self.event(s, s.source(), None, Event::Gap, self.trace.current);
                self.halt(
                    s,
                    Stop::Missing,
                    "hook placement missing or outside validity",
                    format!(
                        "Establish {} on {} at {} by cut {}.",
                        s.id, s.location.device, self.leg.at, self.model.cutoff
                    ),
                    vec![],
                );
                return self.trace;
            }
            let proceed = match s.hook {
                Hook::Policy => self.policy(s),
                Hook::Translate => self.translation(s),
                Hook::Route => {
                    self.event(
                        s,
                        s.source(),
                        None,
                        Event::Route {
                            reachable: s.reachable,
                        },
                        self.trace.current,
                    );
                    match s.reachable {
                        Some(true) => true,
                        Some(false) => self.halt(
                            s,
                            Stop::Unreachable,
                            "route excludes the current tuple",
                            format!(
                                "Review the route at {} for {}.",
                                s.id,
                                self.trace.current.describe()
                            ),
                            vec![],
                        ),
                        None => self.halt(
                            s,
                            Stop::Missing,
                            "route evidence unavailable",
                            format!(
                                "Supply route evidence at {} for {}.",
                                s.id,
                                self.trace.current.describe()
                            ),
                            vec![],
                        ),
                    }
                }
                Hook::Unsupported => {
                    self.event(s, s.source(), None, Event::Gap, self.trace.current);
                    self.halt(
                        s,
                        Stop::Unsupported,
                        "unsupported hook",
                        format!(
                            "Specify the semantics of {} on {}.",
                            s.id, s.location.device
                        ),
                        vec![],
                    )
                }
            };
            if !proceed {
                return self.trace;
            }
        }
        self.finish()
    }
}

impl Policy {
    fn pointer(&self, chain: &str, after: Option<u16>) -> Pointer {
        Pointer {
            chain: chain.into(),
            order: self
                .rules
                .iter()
                .find(|r| r.chain == chain && after.is_none_or(|v| r.order > v))
                .map(|r| r.order),
        }
    }
}

impl Condition {
    fn test(&self, trace: &Trace) -> Test {
        let h = match self.basis {
            Basis::Original => trace.original,
            Basis::Current => trace.current,
        };
        let matched = self.src.is_none_or(|v| h.src == v)
            && self.dst.is_none_or(|v| h.dst == v)
            && self.sport.is_none_or(|v| h.sport == v)
            && self.dport.is_none_or(|v| h.dport == v);
        Test {
            condition: self.clone(),
            presented: h,
            matched,
        }
    }
}

fn attribution(c: &Control, trace: &Trace) -> ControlProof {
    let mut winners = vec![];
    let mut enforced = false;
    for step in trace.steps.iter().filter(|s| s.stage == c.stage) {
        if let Event::Instruction { instruction: i } = &step.detail
            && i.winner
        {
            winners.push(i.identity.clone());
            enforced |= i.identity.id == c.rule
                && c.version.as_ref().is_none_or(|v| v == &i.identity.version)
                && i.action == c.action
                && i.scope == Some(c.scope);
        }
    }
    let dependent = trace.traversal == Verdict::Hold
        && trace.frontier.as_ref().is_some_and(|f| {
            (f.boundary == Boundary::Stage && f.stage == c.stage)
                || f.remaining_stages.contains(&c.stage)
        });
    let (verdict, reason) = if enforced {
        (
            Verdict::Clear,
            "the named control won in the requested scope",
        )
    } else if dependent {
        (
            Verdict::Hold,
            "an unresolved prefix or continuation can change the required control",
        )
    } else {
        (
            Verdict::Block,
            "the named control did not enforce this decision",
        )
    };
    ControlProof {
        requirement: c.clone(),
        winners,
        verdict,
        reason: reason.into(),
    }
}

pub(super) fn world(x: &Input, choices: BTreeMap<String, bool>) -> World {
    let forward = Path::new(
        x,
        &choices,
        Direction::Forward,
        &x.forward,
        None,
        None,
        None,
    )
    .run();
    let reverse = Path::new(
        x,
        &choices,
        Direction::Reverse,
        &x.reverse,
        Some(&forward),
        Some(&forward),
        Some(&forward),
    )
    .run();
    let packet = Verdict::all([forward.verdict, reverse.verdict]);
    let mut sequence = vec![];
    let mut establishment = None;
    let mut exchange = None;
    if let Some(q) = &x.sequence {
        // Causal prerequisite, selected epoch and sender are distinct.
        // The request depends on the ACK but originates at the receiver of
        // the SYN-ACK. No continuation can allocate a replacement binding.
        let mut outbound = x.forward.clone();
        outbound.peer = q.forward_peer.clone();
        outbound.at = q.ack_at;
        outbound.phase = Phase::Ack;
        let ack = Path::new(
            x,
            &choices,
            Direction::Forward,
            &outbound,
            Some(&reverse),
            Some(&forward),
            Some(&reverse),
        )
        .run();
        establishment = Some(Verdict::all([
            forward.traversal,
            reverse.traversal,
            ack.traversal,
        ]));
        outbound.at = q.request_at;
        outbound.phase = Phase::Request;
        let request = Path::new(
            x,
            &choices,
            Direction::Forward,
            &outbound,
            Some(&ack),
            Some(&ack),
            Some(&reverse),
        )
        .run();
        let mut inbound = x.reverse.clone();
        inbound.peer = q.reverse_peer.clone();
        inbound.at = q.response_at;
        inbound.phase = Phase::Response;
        let response = Path::new(
            x,
            &choices,
            Direction::Reverse,
            &inbound,
            Some(&request),
            Some(&reverse),
            Some(&request),
        )
        .run();
        exchange = Some(Verdict::all([
            packet,
            ack.verdict,
            request.verdict,
            response.verdict,
        ]));
        sequence = vec![ack, request, response];
    }
    let control_proof = x.required_control.as_ref().map(|c| {
        let trace = [&forward, &reverse]
            .into_iter()
            .chain(&sequence)
            .find(|t| t.direction == c.direction && c.phase.is_none_or(|p| p == t.phase))
            .expect("validated control phase");
        attribution(c, trace)
    });
    let control = control_proof.as_ref().map(|proof| proof.verdict);
    let decision = Verdict::all(std::iter::once(exchange.unwrap_or(packet)).chain(control));
    World {
        choices,
        forward,
        reverse,
        sequence,
        establishment,
        exchange,
        packet,
        control,
        control_proof,
        decision,
    }
}
