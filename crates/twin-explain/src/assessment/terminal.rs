//! A direct receipt proves tuple arrival separately from the identity
//! predicate and from agreement with the modeled terminal incarnation.
use super::*;
use crate::direct::{Finding, Report as Model};

fn findings(m: &Model) -> impl Iterator<Item = &Finding> {
    [&m.forward, &m.reverse].into_iter().chain(&m.sequence)
}

pub(super) fn blank(m: &Model) -> Vec<DirectObservation> {
    findings(m)
        .map(|d| DirectObservation {
            forecast: String::new(),
            observer: "observer".into(),
            id: format!("event-{:?}-{:?}", d.direction, d.phase),
            family: "observer".into(),
            origin: "independent".into(),
            realm: m.realm.clone(),
            trial: "trial-direct".into(),
            session: m.session.clone(),
            generation: m.generation,
            direction: d.direction,
            phase: d.phase,
            at: d.at,
            known_at: d.at,
            model_revision: m.revision.clone(),
            intended: d.required.clone(),
            intended_object: d.required_object.clone(),
            actual: None,
            actual_object: None,
            location: d.required_object.clone(),
            header: d.header,
            kind: Kind::Missing,
            coverage: Coverage::Unknown,
            lossy: None,
            linked: false,
            authoritative: false,
        })
        .collect()
}

// Source row identifiers belong to the model channel. An observation
// cannot attest its own independence by reusing one of these identifiers.
fn sources(x: &crate::direct::Input) -> BTreeSet<&str> {
    fn peer<'a>(p: &'a crate::direct::Peer, ids: &mut BTreeSet<&'a str>) {
        if let Some(e) = &p.ownership {
            ids.insert(&e.source);
        }
        if let Some(i) = &p.installed {
            ids.insert(&i.evidence.source);
        }
        if let Some(i) = &p.inventory {
            ids.insert(&i.evidence.source);
            ids.extend(i.records.iter().map(|r| r.source.as_str()));
        }
    }
    let mut ids = BTreeSet::<&str>::new();
    for p in [&x.forward, &x.reverse] {
        peer(&p.peer, &mut ids);
        if let Some(f) = &p.fallback {
            ids.insert(&f.evidence.source);
            if let Some(other) = &f.peer {
                peer(other, &mut ids);
            }
        }
        if let Some(t) = &p.terminal.endpoint {
            ids.insert(&t.evidence.source);
        }
        ids.extend(
            p.stages
                .iter()
                .filter_map(|s| s.evidence.as_ref().map(|e| e.source.as_str())),
        );
    }
    if let Some(q) = &x.sequence {
        peer(&q.forward_peer, &mut ids);
        peer(&q.reverse_peer, &mut ids);
    }
    if let Some(j) = &x.transfers {
        ids.insert(&j.evidence.source);
        ids.extend(j.records.iter().map(|r| r.source.as_str()));
    }
    ids.extend(
        x.bindings
            .iter()
            .filter_map(|b| b.configured.as_ref().map(|e| e.source.as_str())),
    );
    for p in &x.policies {
        ids.insert(&p.evidence.source);
        for rule in &p.rules {
            ids.insert(&rule.identity.source);
            if let Some(alt) = &rule.alternative {
                ids.insert(&alt.identity.source);
            }
        }
    }
    ids
}

fn admit<'a>(
    m: &Model,
    d: &Finding,
    r: &'a DirectObservation,
    sources: &BTreeSet<&str>,
) -> Result<(&'a str, &'a str), Exclusion> {
    use Exclusion::*;
    if !r.authoritative
        || r.origin != "independent"
        || [&r.id, &r.family, &r.observer]
            .iter()
            .any(|s| sources.contains(s.as_str()))
    {
        return Err(NotIndependent);
    }
    if !r.linked {
        return Err(Unlinked);
    }
    if r.realm != m.realm {
        return Err(WrongRealm);
    }
    if r.model_revision != m.revision {
        return Err(WrongRevision);
    }
    if r.session != m.session {
        return Err(WrongSession);
    }
    if r.generation != m.generation {
        return Err(WrongGeneration);
    }
    if r.at != d.at {
        return Err(WrongInstant);
    }
    if r.phase != d.phase {
        return Err(WrongPhase);
    }
    if r.intended != d.required || r.intended_object != d.required_object {
        return Err(WrongTarget);
    }
    if r.header != d.header {
        return Err(WrongHeader);
    }
    if let Some(reason) = coverage(r.kind, r.coverage, r.lossy) {
        return Err(reason);
    }
    if r.kind != Kind::Delivered {
        return Err(UnsupportedEvent);
    }
    let (Some(object), Some(incarnation)) = (r.actual_object.as_deref(), r.actual.as_deref())
    else {
        return Err(WrongTarget);
    };
    if object != r.location {
        return Err(WrongLocation);
    }
    Ok((object, incarnation))
}

pub(super) fn check(m: &Model, evidence: &Evidence) -> Vec<DirectCheck> {
    let sources = sources(&m.records);
    findings(m)
        .enumerate()
        .map(|(index, d)| {
            let mut records = evidence
                .direct
                .iter()
                .filter(|r| {
                    if r.known_at > evidence.cutoff || r.direction != d.direction {
                        return false;
                    }
                    // A phase outside the frozen question gets one exclusion
                    // on that direction's opening finding, never a vote.
                    r.phase == d.phase
                        || (index < 2
                            && !findings(m).any(|other| {
                                other.direction == d.direction && other.phase == r.phase
                            }))
                })
                .cloned()
                .collect::<Vec<_>>();
            records.sort_by(|a, b| a.id.cmp(&b.id));
            let mut exclusions = vec![];
            let mut trials = BTreeMap::<&str, (Votes, BTreeSet<(&str, &str)>)>::new();
            for r in &records {
                match admit(m, d, r, &sources) {
                    Ok((object, incarnation)) => {
                        let (votes, identities) = trials.entry(&r.trial).or_default();
                        identities.insert((object, incarnation));
                        votes.push(
                            &r.id,
                            &r.family,
                            d.accepted
                                .iter()
                                .any(|id| id.object == object && id.incarnation == incarnation),
                        );
                    }
                    Err(reason) => exclusions.push(Excluded {
                        id: r.id.clone(),
                        reason,
                    }),
                }
            }
            let mut exact = vec![];
            let mut samples = vec![];
            for (trial, (mut votes, identities)) in trials {
                if identities.len() != 1 {
                    votes.incompatible = votes.support.union(&votes.opposition).cloned().collect();
                }
                let mut sample = votes.finish(trial, d.verdict, None);
                let terminal = match (
                    sample.conflict,
                    d.actual_object.as_deref(),
                    d.actual.as_deref(),
                ) {
                    (true, _, _) => Verdict::Hold,
                    (_, Some(object), Some(incarnation)) => {
                        truth(identities.contains(&(object, incarnation)))
                    }
                    _ if d.traversal == Verdict::Block => Verdict::Block,
                    _ => Verdict::Hold,
                };
                exact.push(terminal);
                if !sample.conflict {
                    sample.agreement = Verdict::all([
                        sample.agreement,
                        terminal,
                        compare(d.traversal, Verdict::Clear),
                        compare(d.identity, sample.observed),
                    ]);
                }
                samples.push(sample);
            }
            let observed = Verdict::across(samples.iter().map(|s| s.observed));
            DirectCheck {
                at: d.at,
                header: d.header,
                predicted_traversal: d.traversal,
                predicted_identity: d.identity,
                direction: d.direction,
                phase: d.phase,
                required: d.required.clone(),
                required_object: d.required_object.clone(),
                predicted: d.verdict,
                observed,
                identity: observed,
                terminal_agreement: Verdict::all(exact),
                traversal: if samples.is_empty() {
                    Verdict::Hold
                } else {
                    Verdict::Clear
                },
                agreement: Verdict::all(samples.iter().map(|s| s.agreement)),
                witnesses: references(&samples),
                samples,
                excluded: exclusions.iter().map(|x| x.id.clone()).collect(),
                exclusions,
                records,
            }
        })
        .collect()
}
