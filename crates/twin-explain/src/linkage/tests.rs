use super::*;
use service::Fact;
use std::sync::atomic::AtomicBool;

type Example = (flow::Input, assessment::Evidence, Input);
fn freeze(input: &flow::Input) -> case::Output {
    case::evaluate(
        &case::Document {
            schema: case::SCHEMA.into(),
            evidence: case::Evidence::Flow(Box::new(input.clone())),
        },
        case::Settings::default(),
        &AtomicBool::new(false),
    )
    .unwrap()
}

fn review((model, evidence, input): &Example) -> Report {
    let frozen = freeze(model);
    let observed = assessment::examine(&frozen, evidence).unwrap();
    let report = evaluate(&frozen, &observed, input).unwrap();
    assert_eq!(
        frozen.result_digest.as_ref(),
        Some(&report.binding.forecast)
    );
    report
}

#[test]
fn one_measured_attempt_leaves_other_obligations_open() {
    let data = example().unwrap();
    let report = review(&data);
    assert_eq!(report.joined, Clear, "{report:#?}");
    assert_eq!(
        (
            report.selection,
            report.delivery,
            report.delivery_to_effect,
            report.effect,
            report.exactly_once
        ),
        (Clear, Clear, Clear, Clear, Clear)
    );
    assert_eq!((report.fulfillment, report.owner_acceptance), (Hold, Hold));
    assert!(report.issues.is_empty());
    let assessed = assessment::examine(&freeze(&data.0), &data.1).unwrap();
    assert_eq!(assessed.agreement, Hold);
}

fn event_mut<'a>(data: &'a mut Example, id: &str) -> &'a mut service::Event {
    data.2
        .service
        .events
        .iter_mut()
        .find(|e| e.id == id)
        .unwrap()
}

fn measured_mut<'a>(data: &'a mut Example, id: &str) -> &'a mut assessment::Observation {
    data.1.records.iter_mut().find(|e| e.id == id).unwrap()
}

#[test]
fn remove_each_decisive_witness_independently() {
    let original = example().unwrap();
    let b = &original.2.binding;
    let mut data = original.clone();
    data.2
        .history
        .selection
        .as_mut()
        .unwrap()
        .records
        .retain(|o| o.id != b.bridge);
    let r = review(&data);
    assert_eq!(
        (
            r.selection,
            r.delivery_to_effect,
            r.dispatch,
            r.effect,
            r.joined
        ),
        (Hold, Clear, Clear, Clear, Hold)
    );
    assert!(r.issues.contains(&Issue::MissingSelection));
    let mut data = original.clone();
    data.2.service.events.retain(|o| o.id != b.bridge);
    let r = review(&data);
    assert_eq!(
        (
            r.selection,
            r.delivery_to_effect,
            r.delivery,
            r.effect,
            r.joined
        ),
        (Hold, Hold, Clear, Clear, Hold)
    );
    assert!(r.historical_handler.is_some());
    let mut data = original.clone();
    data.1.records.retain(|o| o.id != b.reply);
    let r = review(&data);
    assert_eq!(
        (
            r.selection,
            r.delivery_to_effect,
            r.delivery,
            r.effect,
            r.joined
        ),
        (Clear, Hold, Hold, Clear, Hold)
    );
    let mut data = original.clone();
    data.1.records.retain(|o| o.id != b.bridge);
    let r = review(&data);
    assert_eq!(
        (
            r.selection,
            r.measured_dispatch,
            r.delivery,
            r.delivery_to_effect,
            r.effect
        ),
        (Clear, Hold, Clear, Hold, Clear)
    );
    let mut data = original.clone();
    data.2
        .service
        .events
        .retain(|e| e.id != b.receipt && !matches!(e.fact, Fact::Seal { .. }));
    let r = review(&data);
    assert_eq!(
        (
            r.selection,
            r.delivery,
            r.effect,
            r.delivery_to_effect,
            r.exactly_once,
            r.joined
        ),
        (Clear, Clear, Hold, Hold, Hold, Hold)
    );
    let mut data = original.clone();
    data.2
        .service
        .events
        .retain(|e| !matches!(e.fact, Fact::Seal { .. }));
    let r = review(&data);
    assert_eq!(
        (
            r.selection,
            r.delivery,
            r.effect,
            r.delivery_to_effect,
            r.exactly_once,
            r.joined
        ),
        (Clear, Clear, Clear, Clear, Hold, Hold)
    );
}

#[test]
fn history_issuer_namespace_and_precise_clock_are_not_interchangeable() {
    let original = example().unwrap();
    for i in 0..10 {
        let mut data = original.clone();
        let q = data.2.history.selection.as_mut().unwrap();
        let c = q.scope.context.as_mut().unwrap();
        match i {
            0 => c.issuer.push('x'),
            1 => c.attempt_namespace.push('x'),
            2 => c.tenant.push('x'),
            3 => c.case.push('x'),
            4 => q.scope.routing_instance.push('x'),
            5 => q.scope.partition.push('x'),
            6 => q.scope.pool.push('x'),
            7 => q.scope.adc.push('x'),
            8 => q.scope.realm.push('x'),
            _ => q.scope.stage.push('x'),
        }
        for o in &mut q.records {
            o.scope = q.scope.clone();
        }
        let r = review(&data);
        assert_eq!(
            (r.selection, r.delivery_to_effect, r.joined),
            (Hold, Clear, Hold)
        );
        assert!(r.issues.contains(&Issue::SelectionScopeMismatch));
    }
    let mut data = original.clone();
    let q = data.2.history.selection.as_mut().unwrap();
    if let clock::Time::Interval(w) = &mut q.time {
        w.from_ns.0 += 1;
        w.until_ns.0 += 1;
    }
    let r = review(&data);
    assert_eq!(
        (r.selection, r.delivery_to_effect, r.effect),
        (Hold, Clear, Clear)
    );
    assert!(!r.selection_conflicts.is_empty());
    let mut data = original.clone();
    let q = data.2.history.selection.as_mut().unwrap();
    for o in &mut q.records {
        if let clock::Fact::Ownership { list, .. } = &mut o.fact {
            list.valid.from_ns.0 += 1;
        }
    }
    let r = review(&data);
    assert_eq!(
        (r.selection, r.delivery_to_effect, r.joined),
        (Hold, Clear, Hold)
    );
}

#[test]
fn historical_dispatch_needs_qualified_identity_and_closed_intersection() {
    let original = example().unwrap();
    for i in 0..11 {
        let mut data = original.clone();
        let q = data.2.history.selection.as_mut().unwrap();
        for o in &mut q.records {
            match &mut o.fact {
                clock::Fact::Dispatch {
                    operation,
                    stream,
                    generation,
                    address,
                    identity,
                    ..
                } => match i {
                    0 => operation.push('x'),
                    1 => stream.push('x'),
                    2 => generation.push('x'),
                    3 => *address = [192, 0, 2, 78].into(),
                    4 => o.id.push('x'),
                    5 => o.family.push('x'),
                    6 => *identity = Some(data.2.binding.member.clone()),
                    _ => {}
                },
                clock::Fact::Ownership { list, .. } => match i {
                    6 => list.closed = false,
                    7 => list.identities[0].issuer.push('x'),
                    8 => list.identities[0].incarnation.push('x'),
                    9 => list.identities[0].entity.push('x'),
                    _ => {}
                },
                clock::Fact::Eligible(list) if i == 10 => list.closed = false,
                _ => {}
            }
        }
        let r = review(&data);
        assert_eq!(
            (r.selection, r.delivery_to_effect, r.joined),
            (Hold, Clear, Hold),
            "mutation {i}"
        );
    }
}

#[test]
fn assessment_rejections_conflicts_and_sample_coverage_are_binding() {
    let original = example().unwrap();
    let b = &original.2.binding;
    for i in 0..8 {
        let mut data = original.clone();
        let record = measured_mut(&mut data, &b.reply);
        match i {
            0 => record.actual = Some(flow::Subject::B),
            1 => record.linked = false,
            2 => record.authoritative = false,
            3 => record.known_at = original.1.cutoff + 1,
            4 => record.trial = "other-measured-trial".into(),
            5 => record.scope.as_mut().unwrap().generation = Some(999),
            6 => record.scope.as_mut().unwrap().coverage = assessment::Coverage::Partial,
            _ => record.scope = None,
        }
        let r = review(&data);
        assert_eq!(
            (
                r.selection,
                r.delivery,
                r.delivery_to_effect,
                r.effect,
                r.joined
            ),
            (Clear, Hold, Hold, Clear, Hold),
            "mutation {i}"
        );
        if i != 3 && i != 4 {
            assert!(r.exclusions.iter().any(|e| e.id == b.reply), "mutation {i}");
        }
        if i == 7 {
            assert!(
                r.exclusions
                    .iter()
                    .any(|e| e.id == b.reply && e.reason == assessment::Exclusion::MissingScope)
            );
        }
    }
    let mut data = original.clone();
    let mut other = assessment::scoped_blank(&freeze(&data.0))
        .unwrap()
        .records
        .into_iter()
        .find(|r| {
            r.intended == flow::Subject::B
                && r.scope.as_ref().unwrap().site == assessment::Site::Client
        })
        .unwrap();
    other.trial = b.trial.clone();
    other.actual = Some(flow::Subject::B);
    other.authoritative = true;
    other.linked = true;
    other.kind = assessment::Kind::Delivered;
    other.scope.as_mut().unwrap().coverage = assessment::Coverage::Event;
    data.1.records.push(other);
    let r = review(&data);
    assert_eq!(r.delivery_to_effect, Hold);
    assert!(
        r.exclusions
            .iter()
            .any(|e| e.reason == assessment::Exclusion::AmbiguousTrial)
    );
}

#[test]
fn forwarding_caches_and_separate_receipts_cannot_prove_a_joint_effect() {
    let original = example().unwrap();
    let b = &original.2.binding;
    for i in 0..9 {
        let mut data = original.clone();
        let mut extra = event_mut(&mut data, &b.reply).clone();
        let bridge = event_mut(&mut data, &b.bridge).clone();
        let Fact::Bridge {
            peer,
            exchange,
            stream,
            ..
        } = bridge.fact
        else {
            panic!()
        };
        match i {
            0 | 1 => {
                extra.id = "cache-witness".into();
                if i == 0 {
                    extra.fact = Fact::CacheOnly {
                        key: b.key.clone(),
                        status: 200,
                    };
                } else {
                    extra.observer = "worker".into();
                    extra.fact = Fact::BackendCache {
                        key: b.key.clone(),
                        peer,
                        exchange,
                        stream: stream.unwrap(),
                        transaction: b.transaction.clone(),
                        status: 200,
                    };
                }
                data.2.service.events.push(extra);
            }
            2 => {
                data.2
                    .service
                    .observers
                    .iter_mut()
                    .find(|o| o.roles.contains(&service::Role::Commit))
                    .unwrap()
                    .origin = service::Origin::Forwarded
            }
            3 => {
                data.2
                    .service
                    .observers
                    .iter_mut()
                    .find(|o| o.roles.contains(&service::Role::Commit))
                    .unwrap()
                    .family = extra.observer
            }
            4 => data.2.binding.receipt.push('x'),
            5 => data.2.binding.transaction.push('x'),
            6 => measured_mut(&mut data, &b.reply)
                .scope
                .as_mut()
                .unwrap()
                .observer
                .push('x'),
            7 => measured_mut(&mut data, &b.bridge).family.push('x'),
            _ => {
                if let Fact::Commit { producer, .. } = &mut event_mut(&mut data, &b.receipt).fact {
                    producer.as_mut().unwrap().incarnation.push('x');
                }
            }
        }
        let r = review(&data);
        assert_eq!(r.delivery_to_effect, Hold, "mutation {i}");
        assert_ne!(r.joined, Clear);
        assert_eq!(r.delivery, Clear);
        if i == 0 || i == 1 {
            assert!(r.issues.contains(&Issue::CacheEvidence));
        }
        if i == 0 {
            assert!(r.issues.contains(&Issue::DispatchConflict));
        }
        if i == 3 {
            assert!(r.issues.contains(&Issue::JournalNotIndependent));
        }
        if i != 2 {
            assert_eq!(r.effect, Clear);
        }
    }
}

#[test]
fn unrelated_and_wrong_effects_are_distinct() {
    let original = example().unwrap();
    let b = &original.2.binding;
    let mut data = original.clone();
    if let Fact::Commit { account, .. } = &mut event_mut(&mut data, &b.receipt).fact {
        account.push('x');
    }
    let r = review(&data);
    assert_eq!(
        (
            r.delivery,
            r.effect,
            r.delivery_to_effect,
            r.exactly_once,
            r.joined
        ),
        (Clear, Block, Block, Block, Block)
    );
    let mut data = original.clone();
    data.2
        .service
        .events
        .retain(|e| !matches!(e.fact, Fact::Seal { .. }));
    if let Fact::Commit { key, .. } = &mut event_mut(&mut data, &b.receipt).fact {
        key.request.push('x');
    }
    let r = review(&data);
    assert_eq!(
        (r.delivery, r.effect, r.delivery_to_effect, r.joined),
        (Clear, Hold, Hold, Hold)
    );
    assert!(r.service_exclusions.iter().any(|e| e.id == b.receipt));
    let mut data = original.clone();
    let mut duplicate = event_mut(&mut data, &b.receipt).clone();
    duplicate.id.push('x');
    data.2.service.events.push(duplicate.clone());
    assert_eq!(review(&data).joined, Clear);
    if let Fact::Commit { account, .. } = &mut data.2.service.events.last_mut().unwrap().fact {
        account.push('x');
    }
    let r = review(&data);
    assert_eq!(
        (r.effect, r.delivery_to_effect, r.exactly_once, r.joined),
        (Hold, Hold, Hold, Hold)
    );
    if let Fact::Commit { transaction, .. } = &mut duplicate.fact {
        transaction.push('y');
    }
    *data.2.service.events.last_mut().unwrap() = duplicate;
    let r = review(&data);
    assert_eq!((r.effect, r.exactly_once, r.joined), (Clear, Block, Block));
}

#[test]
fn cutoffs_reordering_bounds_and_frozen_binding() {
    let mut data = example().unwrap();
    assert_eq!(forecast().unwrap(), data.0);
    let before = review(&data);
    data.2.service.events.reverse();
    data.1.records.reverse();
    data.2.history.selection.as_mut().unwrap().records.reverse();
    assert_eq!(review(&data), before);
    let mut future = data.2.service.events[0].clone();
    future.known_at = data.1.cutoff + 1;
    future.observer = "future".into();
    data.2.service.events.push(future);
    let q = data.2.history.selection.as_mut().unwrap();
    let mut future = q.records[0].clone();
    future.known_ns.0 = q.cutoff_ns.0 + 1;
    future.family = "future".into();
    q.records.push(future);
    assert_eq!(review(&data), before);
    let mut wire = serde_json::to_value(&data.2).unwrap();
    wire["binding"]["expected"] = true.into();
    assert!(serde_json::from_value::<Input>(wire).is_err());
    let mut wire = serde_json::to_value(&before).unwrap();
    wire["expected"] = true.into();
    assert!(serde_json::from_value::<Report>(wire).is_err());
    let frozen = freeze(&data.0);
    let observed = assessment::examine(&frozen, &data.1).unwrap();
    let mut tampered = frozen.clone();
    tampered.installation_observed = true;
    assert!(evaluate(&tampered, &observed, &data.2).is_err());
    data.2.service.cutoff += 1;
    assert!(evaluate(&frozen, &observed, &data.2).is_err());
    data.2.service.cutoff -= 1;
    data.2.binding.forecast = "f".repeat(64);
    assert!(evaluate(&frozen, &observed, &data.2).is_err());
    data.2.history.records = history::example("base").unwrap().records;
    assert!(data.2.bounds().is_err());
    data.2.history.records.clear();
    data.2.binding.key.request = "x".repeat(65);
    assert!(data.2.bounds().is_err());
}

#[test]
fn an_uncertain_dispatch_must_fit_the_same_measured_second() {
    let mut data = example().unwrap();
    let q = data.2.history.selection.as_mut().unwrap();
    let clock::Time::Interval(mut window) = q.time else {
        panic!()
    };
    window.until_ns.0 = window.from_ns.0.div_euclid(SECOND) * SECOND + SECOND + 1;
    q.time = clock::Time::Interval(window);
    for o in &mut q.records {
        if let clock::Fact::Dispatch { time, .. } = &mut o.fact {
            *time = q.time;
            o.observed_ns = window.until_ns;
            o.known_ns = window.until_ns;
        }
    }
    let r = review(&data);
    assert_eq!(r.selection_window, clock::Time::Interval(window));
    assert_eq!(r.selection_precision_ns, 1);
    assert!(r.issues.contains(&Issue::SelectionClockMismatch));
    assert_eq!(
        (r.selection, r.delivery_to_effect, r.effect, r.joined),
        (Hold, Clear, Clear, Hold)
    );
}

#[test]
fn request_generation_principal_and_member_provenance_are_required() {
    let original = example().unwrap();
    for i in 0..14 {
        let mut data = original.clone();
        let b = &mut data.2.binding;
        match i {
            0 => b.key.request.push('x'),
            1 => b.key.attempt.push('x'),
            2 => b.key.operation.push('x'),
            3 => b.key.stream.push('x'),
            4 => b.key.frontend_connection.push('x'),
            5 => b.key.frontend_generation.as_mut().unwrap().push('x'),
            6 => b.key.idempotency_scope.push('x'),
            7 => b.key.client_incarnation.push('x'),
            8 => b.member.issuer.push('x'),
            9 => b.member_principal.push('x'),
            10 => b.principal.push('x'),
            11 => b.target.push('x'),
            12 => b.account.push('x'),
            _ => b.service_scope.environment.push('x'),
        }
        let r = review(&data);
        assert_eq!(
            (r.selection, r.delivery_to_effect, r.joined),
            (Hold, Hold, Hold),
            "mutation {i}"
        );
        assert_eq!(r.delivery, Clear);
    }
}

#[test]
fn server_effect_and_deadline_failure_are_distinct() {
    let mut data = example().unwrap();
    let id = data.2.binding.receipt.clone();
    let commit = event_mut(&mut data, &id);
    commit.at += 6;
    commit.latest += 6;
    commit.known_at += 6;
    let r = review(&data);
    assert_eq!(
        (r.server_effect, r.effect, r.exactly_once, r.joined),
        (Clear, Block, Clear, Block)
    );
    assert!(r.issues.contains(&Issue::DeadlineMissed));
    assert!(!r.issues.contains(&Issue::WrongEffect));
}

#[test]
fn malformed_dispatch_window_cannot_supply_a_link() {
    let mut data = example().unwrap();
    let q = data.2.history.selection.as_mut().unwrap();
    for o in &mut q.records {
        if let clock::Fact::Dispatch { time, .. } = &mut o.fact {
            *time = clock::Time::Interval(clock::Interval {
                from_ns: o.observed_ns,
                until_ns: o.observed_ns,
            });
        }
    }
    let frozen = freeze(&data.0);
    let observed = assessment::examine(&frozen, &data.1).unwrap();
    assert!(evaluate(&frozen, &observed, &data.2).is_err());
}

#[test]
fn simultaneous_relabeling_cannot_reuse_frozen_trial_origins() {
    let original = example().unwrap();
    assert_eq!(review(&original).origin, Clear);
    for i in 0..4 {
        let mut data = original.clone();
        let b = &mut data.2.binding;
        let q = data.2.history.selection.as_mut().unwrap();
        let c = q.scope.context.as_mut().unwrap();
        match i {
            0 => c.case.push('x'),
            1 => c.attempt_namespace.push('x'),
            2 => {
                c.case.push('x');
                c.attempt_namespace.push('x');
            }
            _ => {
                b.utc_day_ns.0 += DAY;
                q.cutoff_ns.0 += DAY;
                let shift = |time: &mut clock::Time| match time {
                    clock::Time::Point(p) => p.0 += DAY,
                    clock::Time::Interval(w) => {
                        w.from_ns.0 += DAY;
                        w.until_ns.0 += DAY;
                    }
                };
                shift(&mut q.time);
                for o in &mut q.records {
                    o.known_ns.0 += DAY;
                    o.observed_ns.0 += DAY;
                    match &mut o.fact {
                        clock::Fact::Arrival { at_ns, .. }
                        | clock::Fact::Timeout { at_ns, .. }
                        | clock::Fact::Cancelled { at_ns, .. } => at_ns.0 += DAY,
                        clock::Fact::Dispatch { time, .. } => shift(time),
                        clock::Fact::Eligible(r) | clock::Fact::Ownership { list: r, .. } => {
                            r.valid.from_ns.0 += DAY;
                            r.valid.until_ns.0 += DAY;
                        }
                    }
                }
            }
        }
        for o in &mut q.records {
            o.scope = q.scope.clone();
        }
        b.scope = q.scope.clone();
        let r = review(&data);
        assert_eq!(
            (r.origin, r.selection, r.delivery_to_effect, r.joined),
            (Hold, Hold, Hold, Hold),
            "mutation {i}"
        );
        assert_eq!((r.delivery, r.effect), (Clear, Clear));
        assert!(r.issues.contains(&Issue::OriginMismatch));
        // Renaming the binding's proposed locator cannot alter the two
        // qualified original sources either.
        data.2.binding.trial = data.2.binding.qualified_trial().unwrap();
        assert_eq!(review(&data).joined, Hold);
    }
    let mut data = original;
    data.2.history.selection.as_mut().unwrap().cutoff_ns.0 += 1;
    let r = review(&data);
    assert!(r.issues.contains(&Issue::CutoffMismatch));
    assert_eq!(
        (r.selection, r.delivery_to_effect, r.joined),
        (Hold, Clear, Hold)
    );
}

#[test]
fn only_independent_journal_reports_may_narrow_a_commit_clock() {
    let original = example().unwrap();
    let receipt = &original.2.binding.receipt;
    for use_domain in [false, true] {
        let mut data = original.clone();
        let service = &mut data.2.service;
        service.requests[0].deadline = data.0.at + 1;
        let proxy = service
            .observers
            .iter()
            .find(|o| o.roles.contains(&service::Role::Dispatch))
            .unwrap();
        let mut observer = service
            .observers
            .iter()
            .find(|o| o.roles.contains(&service::Role::Commit))
            .unwrap()
            .clone();
        observer.id.push('x');
        if use_domain {
            observer.failure_domain = proxy.failure_domain.clone();
        } else {
            observer.acquisition = proxy.acquisition.clone();
        }
        let mut duplicate = service
            .events
            .iter()
            .find(|e| &e.id == receipt)
            .unwrap()
            .clone();
        duplicate.id.push('x');
        duplicate.observer = observer.id.clone();
        service.observers.push(observer);
        service.events.push(duplicate.clone());
        let commit = event_mut(&mut data, receipt);
        commit.latest += 3;
        commit.known_at = commit.latest;
        let r = review(&data);
        assert_eq!(r.dependent_journal, vec![duplicate.id.clone()]);
        assert_eq!(
            (r.effect, r.exactly_once, r.delivery_to_effect, r.joined),
            (Clear, Clear, Hold, Hold)
        );
        assert!(r.issues.contains(&Issue::JournalNotIndependent));
        assert!(!r.independent_journal_witnesses.contains(&duplicate.id));
        // A redundant wide report cannot invalidate sufficient original evidence.
        let commit = event_mut(&mut data, receipt);
        commit.latest = commit.at;
        let extra = event_mut(&mut data, &duplicate.id);
        extra.latest += 3;
        extra.known_at = extra.latest;
        assert_eq!(review(&data).joined, Clear);
    }
}

#[test]
fn qualified_coverage_must_survive_removing_dependent_sources() {
    let mut data = example().unwrap();
    let s = &mut data.2.service;
    let identity = s
        .observers
        .iter()
        .find(|o| o.roles.contains(&service::Role::Identity))
        .unwrap();
    let mut witness = s
        .observers
        .iter()
        .find(|o| o.roles.contains(&service::Role::Coverage))
        .unwrap()
        .clone();
    witness.id.push('x');
    witness.family = identity.family.clone();
    let seal = s
        .events
        .iter_mut()
        .find(|e| matches!(e.fact, Fact::Seal { .. }))
        .unwrap();
    seal.observer = witness.id.clone();
    s.observers.push(witness);
    let r = review(&data);
    assert_eq!(
        (
            r.effect,
            r.delivery_to_effect,
            r.exactly_once,
            r.independent_uniqueness,
            r.joined
        ),
        (Clear, Clear, Clear, Hold, Hold)
    );
    assert!(r.issues.contains(&Issue::JournalNotIndependent));
}

#[test]
fn independent_local_claims_survive_an_unlinked_service_authority() {
    let mut data = dual_issuer_example().unwrap();
    let r = review(&data);
    assert_eq!(
        (
            r.historical_dispatch,
            r.local_resolution,
            r.selection,
            r.joined
        ),
        (Clear, Clear, Clear, Clear),
        "{r:#?}"
    );
    assert_eq!(
        r.historical_dispatch_witnesses,
        vec![data.2.binding.bridge.clone()]
    );
    assert_eq!(r.local_resolution_witnesses.len(), 2);
    assert_ne!(
        r.local_handler.as_ref().unwrap().issuer,
        r.binding.member.issuer
    );
    assert_eq!(r.equivalence_witnesses.len(), 1);
    assert!(
        r.cross_study_witnesses
            .iter()
            .any(|w| w.starts_with("grant/"))
    );
    assert!(r.selection_reason.is_none());
    data.2.identity_evidence = None;
    let unresolved = review(&data);
    assert_eq!(
        (
            unresolved.historical_dispatch,
            unresolved.local_resolution,
            unresolved.selection,
            unresolved.joined
        ),
        (Clear, Clear, Hold, Hold)
    );
    assert_eq!(unresolved.selection_reason, Some(Issue::EquivalenceMissing));
    assert_eq!(unresolved.local_handler, r.local_handler);
    assert_eq!(
        unresolved.local_resolution_witnesses,
        r.local_resolution_witnesses
    );
    assert_eq!(
        unresolved.historical_dispatch_witnesses,
        r.historical_dispatch_witnesses
    );
    assert!(unresolved.cross_study_witnesses.is_empty());
    assert_eq!(
        (unresolved.delivery_to_effect, unresolved.effect),
        (Clear, Clear)
    );
    data.2.service.events.retain(|o| o.id != r.binding.bridge);
    let only_local = review(&data);
    assert_eq!(
        (
            only_local.historical_dispatch,
            only_local.local_resolution,
            only_local.dispatch,
            only_local.selection
        ),
        (Clear, Clear, Hold, Hold)
    );
    data.2
        .history
        .selection
        .as_mut()
        .unwrap()
        .records
        .retain(|o| !matches!(o.fact, clock::Fact::Ownership { .. }));
    let address_lost = review(&data);
    assert_eq!(
        (
            address_lost.historical_dispatch,
            address_lost.local_resolution,
            address_lost.selection
        ),
        (Clear, Hold, Hold)
    );
    assert_eq!(
        address_lost.local_resolution_reason,
        Some(Issue::OwnershipUnverified)
    );
    assert!(address_lost.local_handler.is_none());
}

#[test]
fn matching_labels_cannot_substitute_for_direct_evidence() {
    let mut data = example().unwrap();
    let q = data.2.history.selection.as_mut().unwrap();
    for o in &mut q.records {
        if let clock::Fact::Eligible(list) | clock::Fact::Ownership { list, .. } = &mut o.fact {
            list.identities[0].issuer.push('x');
        }
    }
    let r = review(&data);
    assert_eq!(
        (r.historical_dispatch, r.local_resolution, r.selection),
        (Clear, Clear, Hold)
    );
    assert_eq!(r.selection_reason, Some(Issue::EquivalenceMissing));
    let old = serde_json::to_value(&data.2).unwrap();
    assert!(old.get("identity_evidence").is_none());
    assert_eq!(serde_json::from_value::<Input>(old).unwrap(), data.2);
}

#[test]
fn cross_issuer_proof_requires_validity_qualified_authority_and_original_scope() {
    let original = dual_issuer_example().unwrap();
    for i in 0..22 {
        let mut data = original.clone();
        let input = &mut data.2;
        let proof = input.identity_evidence.as_mut().unwrap();
        let r = &mut proof.records[0];
        let grant = &mut proof.grants[0];
        let observer = input
            .service
            .observers
            .iter_mut()
            .find(|o| o.id == r.observer)
            .unwrap();
        let clock::Time::Interval(time) = input.history.selection.as_ref().unwrap().time else {
            panic!()
        };
        let old = r.id.clone();
        match i {
            0 => r.historical.incarnation.push('x'),
            1 => r.service.incarnation.push('x'),
            2 => r.scope.context.as_mut().unwrap().case.push('x'),
            3 => r
                .scope
                .context
                .as_mut()
                .unwrap()
                .attempt_namespace
                .push('x'),
            4 => r.key.attempt.push('x'),
            5 => r.utc_day_ns.0 += DAY,
            6 => r.service_scope.tenant.push('x'),
            7 => r.origin = service::Origin::Forwarded,
            8 => r.observed_ns.0 = time.from_ns.0 - 1,
            9 => r.known_ns.0 = input.history.selection.as_ref().unwrap().cutoff_ns.0 + 1,
            10 => r.valid.until_ns = time.from_ns,
            11 => r.valid.from_ns = time.until_ns,
            12 => grant.historical_issuer.push('x'),
            13 => grant.service_issuer.push('x'),
            14 => grant.valid.until_ns = time.from_ns,
            15 => observer.roles = vec![service::Role::Dispatch],
            16 => observer.origin = service::Origin::Prediction,
            17 => observer.failure_domain = "zone-selector".into(),
            18 => input.service.events.retain(|o| o.id != old),
            19 => r.bridge.push('x'),
            20 => r.address = [192, 0, 2, 78].into(),
            _ => r.id = "another-event".into(),
        }
        if i < 12 || i == 19 || i == 20 {
            // Reissue a syntactically consistent source to exercise the
            // semantic checks as well as the original locator check.
            r.id = r.qualified_id().unwrap();
            input
                .service
                .events
                .iter_mut()
                .find(|o| o.id == old)
                .unwrap()
                .id
                .clone_from(&r.id);
        }
        let result = review(&data);
        assert_eq!(
            (
                result.historical_dispatch,
                result.local_resolution,
                result.selection,
                result.joined
            ),
            (Clear, Clear, Hold, Hold),
            "mutation {i}"
        );
        assert!(result.selection_reason.is_some());
        assert!(result.equivalence_witnesses.is_empty());
        assert!(result.cross_study_witnesses.is_empty());
    }
}

#[test]
fn conflicting_authorized_mappings_hold_without_erasing_local_claims() {
    let mut data = dual_issuer_example().unwrap();
    let proof = data.2.identity_evidence.as_mut().unwrap();
    let mut other = proof.records[0].clone();
    let mut event = data
        .2
        .service
        .events
        .iter()
        .find(|e| e.id == other.id)
        .unwrap()
        .clone();
    other.historical.incarnation.push('x');
    other.id = other.qualified_id().unwrap();
    event.id.clone_from(&other.id);
    proof.records.push(other);
    data.2.service.events.push(event);
    let r = review(&data);
    assert_eq!(
        (
            r.historical_dispatch,
            r.local_resolution,
            r.selection,
            r.joined
        ),
        (Clear, Clear, Hold, Hold)
    );
    assert_eq!(r.selection_reason, Some(Issue::EquivalenceConflict));
    assert_eq!(r.equivalence_conflicts.len(), 2);
    data.2.identity_evidence.as_mut().unwrap().records.reverse();
    data.2.service.events.reverse();
    assert_eq!(review(&data), r);
}

#[test]
fn authority_intake_is_bounded_and_rejects_invented_fields() {
    let mut data = dual_issuer_example().unwrap();
    let mut wire = serde_json::to_value(&data.2).unwrap();
    wire["identity_evidence"]["records"][0]["alias"] = true.into();
    assert!(serde_json::from_value::<Input>(wire).is_err());
    let proof = data.2.identity_evidence.as_mut().unwrap();
    proof.records.resize(17, proof.records[0].clone());
    assert!(data.2.bounds().is_err());
}

#[test]
fn two_unrelated_rejections_cannot_create_an_identity_conflict() {
    let mut data = dual_issuer_example().unwrap();
    let input = data.2.identity_evidence.as_mut().unwrap();
    let mut other = input.records[0].clone();
    other.id = "unregistered-evidence".into();
    other.grant = "none".into();
    other.origin = service::Origin::Forwarded;
    input.records.push(other.clone());
    other.service.incarnation = "unrelated".into();
    input.records.push(other);
    let report = review(&data);
    assert_eq!(report.equivalence_rejected, vec!["unregistered-evidence"]);
    assert!(report.equivalence_conflicts.is_empty());
    assert_eq!(
        (report.local_resolution, report.selection, report.joined),
        (Clear, Clear, Clear)
    );
    data.2.identity_evidence.as_mut().unwrap().records.reverse();
    assert_eq!(report, review(&data));
}
#[test]
fn an_accepted_key_from_another_cohort_cannot_bind_the_trial() {
    let mut data = example().unwrap();
    let s = &mut data.2.service;
    let patch = |scope: &mut service::Scope| scope.cohort = "another-cohort".into();
    patch(&mut s.profile.scope);
    for o in &mut s.observers {
        patch(&mut o.scope)
    }
    for m in &mut s.members {
        patch(&mut m.scope)
    }
    for e in &mut s.events {
        patch(&mut e.scope)
    }
    let r = review(&data);
    assert!(r.issues.contains(&Issue::ContextMismatch));
    assert_eq!((r.origin, r.selection, r.joined), (Hold, Hold, Hold));
    assert_eq!(r.local_resolution, Clear);
}
#[test]
fn the_join_does_not_cite_a_roster_outside_dispatch() {
    let mut data = example().unwrap();
    let q = data.2.history.selection.as_mut().unwrap();
    let clock::Time::Interval(mut window) = q.time else {
        unreachable!()
    };
    let selected = window.from_ns;
    window.from_ns.0 -= 2;
    q.time = clock::Time::Interval(window);
    let mut other = q
        .records
        .iter()
        .find(|r| matches!(r.fact, clock::Fact::Eligible(_)))
        .unwrap()
        .clone();
    other.id = "before-the-selection".into();
    if let clock::Fact::Eligible(ref mut row) = other.fact {
        row.revision = "predecessor".into();
        row.valid.from_ns = window.from_ns;
        row.valid.until_ns = selected;
    }
    q.records.push(other);
    let r = review(&data);
    assert_eq!(r.selection, Clear);
    assert!(
        !r.selection_witnesses
            .iter()
            .any(|x| x == "before-the-selection")
    );
    assert!(
        !r.cross_study_witnesses
            .iter()
            .any(|x| x.ends_with("before-the-selection"))
    );
}
