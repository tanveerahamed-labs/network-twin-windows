//! Evaluate contradictions within a trial and sample. An aggregate model
//! mismatch cannot be hidden by another trial whose result happened to fit.
use super::*;
use crate::flow::{Act, Hook, Trace, Winner};

type Key = (Predicate, Phase);
type Ledger = BTreeMap<Key, BTreeMap<String, Votes>>;

fn keys(subject: Subject) -> Vec<Key> {
    use Phase::*;
    use Predicate::*;
    let mut keys = vec![];
    for (site, phase) in routes::points(subject) {
        let predicate = match site {
            Site::Ingress => Permit,
            Site::ReturnFilter => {
                keys.push((Discard, phase));
                Permit
            }
            Site::Dispatch => Dispatch,
            Site::Listener => ListenerReceipt,
            Site::Database => RequestReceipt,
            Site::Interface => InterfaceReceipt,
            Site::Member => MemberReceipt,
            Site::Backend => BackendReceipt,
            Site::Client => ClientReceipt,
        };
        keys.push((predicate, phase));
    }
    match subject {
        Subject::A | Subject::B => keys.push((Completion, Response)),
        Subject::Guest => keys.push((NamedDeny, Syn)),
        Subject::X => keys.extend([(NonDelivery, SynAck), (NonDelivery, Response)]),
    }
    keys.sort();
    keys
}

fn winner(t: &Trace, phase: Phase) -> Option<&Winner> {
    let hook = if matches!(phase, Phase::SynAck | Phase::Response) {
        Hook::ReturnEgress
    } else {
        Hook::Ingress
    };
    t.winners
        .iter()
        .find(|w| w.hook == hook && w.phase == phase)
}

fn model(t: &Trace, (predicate, phase): Key) -> Verdict {
    use Predicate::*;
    let negative = |v| match v {
        Verdict::Clear => Verdict::Block,
        Verdict::Block => Verdict::Clear,
        Verdict::Hold => Verdict::Hold,
    };
    let interface = || {
        t.control_phases
            .iter()
            .find(|p| p.phase == phase)
            .map_or(Verdict::Hold, |p| p.non_delivery)
    };
    let received = || {
        if phase == Phase::SynAck {
            t.database_syn_ack
        } else {
            t.database_reply
        }
    };
    let supported = match predicate {
        Permit | Discard => winner(t, phase).and_then(|w| match w.action {
            Act::Permit => Some(predicate == Permit),
            Act::Deny => Some(predicate == Discard),
            _ => None,
        }),
        NamedDeny => {
            return t
                .attribution
                .first()
                .map_or(Verdict::Hold, |item| item.verdict);
        }
        Completion | ClientReceipt => return t.packet,
        Dispatch => t.dispatch,
        ListenerReceipt => t.listener_receipt,
        RequestReceipt => t.application_receipt,
        MemberReceipt => received(),
        InterfaceReceipt if t.subject == Subject::X => return negative(interface()),
        InterfaceReceipt => received(),
        BackendReceipt => t.backend_reply,
        NonDelivery => return interface(),
    };
    supported.map_or(Verdict::Hold, truth)
}

/// A trial names an execution and a phase, not a particular retransmission
/// or fragment. A single sampled loss can only rule out progression when
/// every corresponding recovery path is excluded by this transport profile.
struct Delivery {
    early: bool,
    single_path: bool,
    fragmented: bool,
}

impl Delivery {
    fn profile(m: &flow::Report, subject: Subject) -> Self {
        let branch = if subject == Subject::A {
            &m.card.a
        } else {
            &m.card.b
        };
        let transport = branch.transport.as_ref();
        let fragmented = branch.response.as_ref().map_or(
            m.prerequisites.response_bytes > m.prerequisites.effective_mtu,
            |p| u32::from(p.bytes) + u32::from(p.overhead) > u32::from(p.mtu),
        );
        Self {
            early: transport.map_or(m.prerequisites.early_data, |t| t.early_data),
            single_path: transport.is_none_or(|t| {
                t.retry == flow::Presence::Absent && t.alternate_path == flow::Presence::Absent
            }),
            fragmented,
        }
    }

    fn decisive(&self, subject: Subject, phase: Phase) -> bool {
        subject == Subject::X
            || (self.single_path && !(phase == Phase::Response && self.fragmented))
    }
}

fn collect(
    ledger: &mut Ledger,
    m: &flow::Report,
    delivery: &Delivery,
    r: &Observation,
    site: Site,
    phase: Phase,
) {
    use Predicate::*;
    let rule = r.scope.as_ref().and_then(|s| s.rule.as_deref());
    let mut add = |p: Predicate, phase, yes| {
        let row = ledger
            .entry((p, phase))
            .or_default()
            .entry(r.trial.clone())
            .or_default();
        row.push(&r.id, &r.family, yes);
        if matches!(p, Permit | NamedDeny)
            && let Some(name) = rule
        {
            row.rules.insert(name.into());
        }
    };
    match (site, r.kind) {
        (
            Site::Ingress | Site::ReturnFilter,
            Kind::Allow | Kind::NamedDeny | Kind::Deny | Kind::Delivered,
        ) => {
            let allowed = matches!(r.kind, Kind::Allow | Kind::Delivered);
            // Passing a named control in the legacy card refutes its
            // enforcement without identifying the actual stage winner.
            if r.kind != Kind::Delivered {
                add(Permit, phase, allowed);
            }
            if r.intended == Subject::Guest {
                if allowed {
                    add(NamedDeny, phase, false);
                } else if let Some(name) = rule {
                    add(NamedDeny, phase, name == m.card.guest_rule);
                } else if r.scope.is_none() {
                    add(NamedDeny, phase, true);
                }
            }
        }
        (Site::Dispatch, _) => add(Dispatch, phase, true),
        (Site::Listener, _) => add(ListenerReceipt, phase, true),
        (Site::Database, _) => add(RequestReceipt, phase, true),
        (Site::Member, _) => add(MemberReceipt, phase, true),
        (Site::Backend, _) => add(BackendReceipt, phase, true),
        (Site::Client, _) => {
            add(ClientReceipt, phase, true);
            add(Completion, phase, true);
        }
        (Site::Interface, _) => {
            add(InterfaceReceipt, phase, true);
            if r.intended == Subject::X {
                add(NonDelivery, phase, false);
            }
        }
        (Site::ReturnFilter, Kind::Discard) => {
            add(Discard, phase, true);
            // Retain the drop itself, even if the evidence does not cover
            // a whole response, its required fragments or a recovery.
            if !delivery.decisive(r.intended, phase) {
                return;
            }
            if r.intended != Subject::A {
                add(InterfaceReceipt, phase, false);
            }
            if r.intended == Subject::X {
                add(NonDelivery, phase, true);
            } else {
                add(MemberReceipt, phase, false);
                add(Completion, Phase::Response, false);
            }
        }
        _ => unreachable!("route admission and event type must agree"),
    }
}

type Event<'a> = (&'a Observation, Site, Phase);

/// The closure follows execution order within a trial. X's two phases are
/// prescribed independent packets. An ingress denial precedes every
/// downstream step and cannot be repaired by a database retry.
fn incompatible(stop: (Site, Phase), later: Event<'_>, delivery: &Delivery) -> bool {
    let (r, site, phase) = later;
    if stop == (site, phase) {
        return matches!(r.kind, Kind::Allow | Kind::Delivered);
    }
    match stop {
        (Site::Ingress, blocked) => {
            if site != Site::Ingress {
                return true;
            }
            matches!(
                (blocked, phase),
                (Phase::Syn, Phase::Ack | Phase::Request) | (Phase::Ack, Phase::Request)
            )
        }
        (Site::ReturnFilter, blocked) if delivery.decisive(r.intended, blocked) => {
            if r.intended == Subject::X {
                return site == Site::Interface && phase == blocked;
            }
            match site {
                Site::Database => blocked == Phase::SynAck && !delivery.early,
                Site::Interface | Site::Member | Site::ReturnFilter => {
                    phase == blocked || blocked == Phase::SynAck
                }
                Site::Backend | Site::Client => true,
                _ => false,
            }
        }
        _ => false,
    }
}

/// Propagate incompatibility through shared observations, not the whole
/// subject. An earlier listener receipt and dispatch remain independent.
fn reconcile(ledger: &mut Ledger, admitted: &[Event<'_>], delivery: &Delivery) {
    let mut disputes = BTreeMap::<String, Vec<BTreeSet<String>>>::new();
    let mut stops = BTreeMap::<(&str, Site, Phase), BTreeSet<String>>::new();
    for &(r, site, phase) in admitted {
        if matches!(r.kind, Kind::Deny | Kind::NamedDeny | Kind::Discard) {
            stops
                .entry((&r.trial, site, phase))
                .or_default()
                .insert(r.id.clone());
        }
    }
    for ((trial, site, phase), mut ids) in stops {
        let before = ids.len();
        for &event in admitted {
            if event.0.trial == trial && incompatible((site, phase), event, delivery) {
                ids.insert(event.0.id.clone());
            }
        }
        if ids.len() != before {
            disputes.entry(trial.to_owned()).or_default().push(ids);
        }
    }
    for trials in ledger.values() {
        for (trial, v) in trials {
            if !v.support.is_empty() && !v.opposition.is_empty() {
                disputes
                    .entry(trial.clone())
                    .or_default()
                    .push(v.support.union(&v.opposition).cloned().collect());
            }
        }
    }
    for trials in ledger.values_mut() {
        for (trial, v) in trials {
            if let Some(groups) = disputes.get(trial) {
                for ids in groups {
                    if !ids.is_disjoint(&v.support) || !ids.is_disjoint(&v.opposition) {
                        v.incompatible.extend(ids.iter().cloned());
                    }
                }
            }
        }
    }
}

fn summarize(traces: &[&Trace], key: Key, trials: BTreeMap<String, Votes>) -> Claim {
    let (predicate, phase) = key;
    let predicted = Verdict::across(traces.iter().map(|t| model(t, key)));
    let samples = trials
        .into_iter()
        .map(|(trial, votes)| {
            let matched = votes.rules.first().map(|rule| {
                if votes.rules.len() != 1 || !votes.incompatible.is_empty() {
                    return Verdict::Hold;
                }
                Verdict::across(traces.iter().map(|t| match winner(t, phase) {
                    Some(w) if !w.provisional => truth(w.rule.as_ref() == Some(rule)),
                    _ => Verdict::Hold,
                }))
            });
            votes.finish(&trial, predicted, matched)
        })
        .collect::<Vec<_>>();
    Claim {
        predicate,
        phase,
        predicted,
        observed: Verdict::across(samples.iter().map(|s| s.observed)),
        agreement: Verdict::all(samples.iter().map(|s| s.agreement)),
        witnesses: references(&samples),
        samples,
    }
}

// A permit whose rule is unidentified cannot establish a named permit.
// An opposite action refutes it even when the winning identity is missing.
fn named(
    requirement: &flow::Enforcement,
    traces: &[&Trace],
    admitted: &[Event<'_>],
    ledger: &Ledger,
) -> EnforcementCheck {
    let predicted = Verdict::across(traces.iter().map(|t| {
        t.attribution
            .iter()
            .find(|a| a.requirement == *requirement)
            .map_or(Verdict::Hold, |a| a.verdict)
    }));
    let site = match requirement.hook {
        Hook::Ingress => Site::Ingress,
        Hook::ReturnEgress => Site::ReturnFilter,
    };
    let mut votes = BTreeMap::<&str, Votes>::new();
    for &(r, _, _) in admitted {
        let Some(s) = &r.scope else {
            continue;
        };
        if r.phase != Some(requirement.phase) || s.site != site {
            continue;
        }
        let action = match r.kind {
            Kind::Allow => Act::Permit,
            Kind::Deny | Kind::NamedDeny => Act::Deny,
            _ => continue,
        };
        if s.rule.is_none() && action == requirement.action {
            continue;
        }
        let v = votes.entry(&r.trial).or_default();
        v.push(
            &r.id,
            &r.family,
            action == requirement.action && s.rule.as_ref() == Some(&requirement.rule),
        );
        v.rules.extend(s.rule.iter().cloned());
        if let Some(stage) = ledger
            .get(&(Predicate::Permit, requirement.phase))
            .and_then(|trials| trials.get(&r.trial))
        {
            v.incompatible.clone_from(&stage.incompatible);
        }
    }
    let samples = votes
        .into_iter()
        .map(|(trial, v)| v.finish(trial, predicted, None))
        .collect::<Vec<_>>();
    EnforcementCheck {
        requirement: requirement.clone(),
        predicted,
        observed: Verdict::across(samples.iter().map(|s| s.observed)),
        agreement: Verdict::all(samples.iter().map(|s| s.agreement)),
        witnesses: references(&samples),
        samples,
    }
}

pub(super) fn check(m: &flow::Report, evidence: &Evidence) -> Vec<Check> {
    let mut rows = evidence
        .records
        .iter()
        .filter(|r| r.known_at <= evidence.cutoff)
        .collect::<Vec<_>>();
    rows.sort_by_key(|r| &r.id);
    // Validate an event's complete scope before letting it affect anyone
    // else's trial. Two eligible, different branches still cannot share it.
    let mut subjects = BTreeMap::<&str, BTreeSet<Subject>>::new();
    let rows = rows
        .into_iter()
        .map(|r| {
            let result = routes::binding(m, r).and_then(|_| {
                let actual = r.actual.ok_or(Exclusion::WrongSubject)?;
                let point = routes::point(m, r, actual);
                if point.is_ok() {
                    subjects.entry(&r.trial).or_default().insert(actual);
                }
                if actual != r.intended {
                    return Err(Exclusion::WrongSubject);
                }
                point
            });
            (r, result)
        })
        .collect::<Vec<_>>();
    m.subjects
        .iter()
        .map(|item| {
            let subject = item.subject;
            let mut ledger = Ledger::new();
            let mut exclusions = vec![];
            let mut records = vec![];
            let mut trials = BTreeSet::new();
            let mut admitted = vec![];
            let delivery = Delivery::profile(m, subject);
            for &(r, result) in rows.iter().filter(|(r, _)| r.intended == subject) {
                records.push(r.clone());
                let result = result.and_then(|point| {
                    if subjects.get(r.trial.as_str()).is_some_and(|s| s.len() > 1) {
                        return Err(Exclusion::AmbiguousTrial);
                    }
                    Ok(point)
                });
                match result {
                    Ok((site, phase)) => {
                        trials.insert(&r.trial);
                        admitted.push((r, site, phase));
                        collect(&mut ledger, m, &delivery, r, site, phase);
                    }
                    Err(reason) => exclusions.push(Excluded {
                        id: r.id.clone(),
                        reason,
                    }),
                }
            }
            reconcile(&mut ledger, &admitted, &delivery);
            let traces = m
                .worlds
                .iter()
                .flat_map(|w| &w.traces)
                .filter(|t| t.subject == subject)
                .collect::<Vec<_>>();
            let predicted = if subject == Subject::Guest {
                Verdict::across(
                    traces
                        .iter()
                        .map(|t| model(t, (Predicate::NamedDeny, Phase::Syn))),
                )
            } else {
                item.packet
            };
            let enforcement = m
                .card
                .requirements
                .iter()
                .filter(|r| r.subject == subject)
                .map(|r| named(r, &traces, &admitted, &ledger))
                .collect::<Vec<_>>();
            let claims = keys(subject)
                .into_iter()
                .map(|key| summarize(&traces, key, ledger.remove(&key).unwrap_or_default()))
                .collect::<Vec<_>>();
            let primary = match subject {
                Subject::A | Subject::B => Predicate::Completion,
                Subject::X => Predicate::NonDelivery,
                Subject::Guest => Predicate::NamedDeny,
            };
            let required = claims
                .iter()
                .filter(|c| c.predicate == primary)
                .collect::<Vec<_>>();
            let mut observations = vec![];
            let mut agreements = vec![];
            for trial in trials {
                agreements.extend(enforcement.iter().map(|c| {
                    c.samples
                        .iter()
                        .find(|s| s.trial == *trial)
                        .map_or(Verdict::Hold, |s| s.agreement)
                }));
                let samples = required
                    .iter()
                    .map(|c| c.samples.iter().find(|s| s.trial == *trial))
                    .collect::<Vec<_>>();
                let observed = Verdict::all(
                    samples
                        .iter()
                        .map(|s| s.map_or(Verdict::Hold, |s| s.observed)),
                );
                observations.push(observed);
                agreements.push(compare(predicted, observed));
                agreements.extend(
                    samples
                        .iter()
                        .map(|s| s.map_or(Verdict::Hold, |s| s.agreement)),
                );
            }
            // Auxiliary claims are optional. A demonstrated disagreement or
            // contradiction remains visible even if the final terminal fits.
            for c in &claims {
                if !c.samples.is_empty() && c.predicate != primary {
                    if c.agreement == Verdict::Block {
                        agreements.push(Verdict::Block);
                    }
                    if c.samples.iter().any(|s| s.conflict) {
                        agreements.push(Verdict::Hold);
                    }
                }
            }
            Check {
                subject,
                predicted,
                observed: Verdict::all(observations),
                agreement: Verdict::all(agreements),
                witnesses: required
                    .iter()
                    .flat_map(|c| c.witnesses.iter().cloned())
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect(),
                excluded: exclusions.iter().map(|x| x.id.clone()).collect(),
                exclusions,
                claims,
                enforcement,
                records,
            }
        })
        .collect()
}
