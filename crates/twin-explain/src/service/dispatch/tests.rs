use super::*;

#[test]
fn example_reports() {
    for (name, status) in [
        ("dispatch-window", Status::Attributed),
        ("dispatch-unbridged", Status::Unresolved),
        ("dispatch-conflict", Status::Conflict),
    ] {
        let report = crate::service::evaluate(&example(name).unwrap()).unwrap();
        let window = &report.dispatch_windows[0];
        assert_eq!(window.status, status, "{name} {:?}", window.issues);
    }
}

use crate::{case, service};
use clock::{Interval, Ns, Time};

fn scenario() -> Input {
    service::example("dispatch-window").unwrap()
}

fn question(input: &mut Input) -> &mut clock::Query {
    input.dispatch_windows[0]
        .history
        .selection
        .as_mut()
        .unwrap()
}

fn answer(input: &Input) -> Report {
    service::evaluate(input).unwrap().dispatch_windows.remove(0)
}

fn identities(members: &[clock::Identity]) -> Vec<&str> {
    members.iter().map(|m| m.entity.as_str()).collect()
}

#[test]
fn exact_boundary_and_membership_never_decide_the_journal() {
    let input = scenario();
    let result = service::evaluate(&input).unwrap();
    let window = &result.dispatch_windows[0];
    let finding = &window.selection.current;
    let eligible = &finding.eligible;
    assert_eq!(eligible.windows.len(), 2);
    assert!(eligible.complete);
    assert_eq!(identities(&eligible.possible), ["A", "B", "C"]);
    assert_eq!(identities(eligible.necessary.as_ref().unwrap()), ["A"]);
    assert_eq!(identities(&eligible.windows[0].identities), ["A", "C"]);
    assert_eq!(identities(&eligible.windows[1].identities), ["A", "B"]);
    assert_eq!(eligible.windows[0].witnesses, ["before"]);
    assert_eq!(eligible.windows[1].witnesses, ["after"]);
    let Time::Interval(right) = eligible.windows[1].time else {
        panic!()
    };
    assert_eq!(finding.actual.time, Some(Time::Point(right.from_ns)));
    assert_eq!(finding.actual.bridges, ["bridge-T7.1"]);
    assert_eq!(
        finding.actual.ownership.as_ref().unwrap().windows[0].witnesses,
        ["lease"]
    );
    assert_eq!(window.handler.as_ref().unwrap().issuer, "directory");
    assert_eq!(window.handler.as_ref().unwrap().entity, "A");
    assert!(window.service_witnesses.contains(&"identity-A".into()));
    assert!(window.service_witnesses.contains(&"bridge-T7.1".into()));
    assert!(!window.no_dispatch_possible);
    let order = &result.requests[0];
    assert_eq!(order.attempts[0].timeout.verdict, Verdict::Clear);
    assert_eq!(order.exactly_once.verdict, Verdict::Clear);
    assert_eq!(order.attempts[0].account.verdict, Verdict::Clear);
    let mut empty = input.clone();
    empty
        .events
        .retain(|e| !matches!(e.fact, Fact::Commit { .. } | Fact::Seal { .. }));
    let report = service::evaluate(&empty).unwrap();
    assert_eq!(report.dispatch_windows, result.dispatch_windows);
    assert_eq!(
        report.requests[0].attempts[0].account.verdict,
        Verdict::Hold
    );
    assert_eq!(report.requests[0].exactly_once.verdict, Verdict::Hold);
    let mut wrong = input;
    for e in &mut wrong.events {
        if let Fact::Commit { key, account, .. } = &mut e.fact
            && key == &window.key
        {
            account.push('x');
        }
    }
    let wrong = service::evaluate(&wrong).unwrap();
    assert_eq!(wrong.dispatch_windows, result.dispatch_windows);
    assert_eq!(
        wrong.requests[0].attempts[0].account.verdict,
        Verdict::Block
    );
}

#[test]
fn bridge_withdrawal_preserves_other_request_exchange_eligibility_and_timeout() {
    let full = service::evaluate(&scenario()).unwrap();
    let absent = service::evaluate(&example("dispatch-unbridged").unwrap()).unwrap();
    let report = &absent.dispatch_windows[0];
    assert!(report.no_dispatch_possible);
    assert_eq!(report.handler, None);
    assert_eq!(report.selection.current.actual.handler, None);
    assert_eq!(
        report.selection.current.eligible,
        full.dispatch_windows[0].selection.current.eligible
    );
    assert_eq!(absent.requests[1], full.requests[1]);
    assert_eq!(
        absent.requests[0].attempts[0].timeout,
        full.requests[0].attempts[0].timeout
    );
    assert_eq!(
        absent.requests[0].exactly_once,
        full.requests[0].exactly_once
    );
    assert_eq!(absent.requests[0].attempts[0].member, None);
    assert!(absent.unassigned_exchanges.contains(&"X7".into()));
    for drop_service in [false, true] {
        let mut input = scenario();
        if drop_service {
            input.events.retain(|e| e.id != "bridge-T7.1");
        } else {
            question(&mut input)
                .records
                .retain(|o| o.id != "bridge-T7.1");
        }
        let report = answer(&input);
        assert_eq!(report.status, Status::Unresolved);
        assert!(!report.no_dispatch_possible);
        assert!(report.handler.is_none());
        assert_eq!(
            report.selection.current.actual.handler.is_some(),
            drop_service
        );
    }
}

#[test]
fn conflicts_keep_originals_and_independent_business_evidence() {
    let mut input = example("dispatch-conflict").unwrap();
    let joint = service::evaluate(&input).unwrap();
    let report = &joint.dispatch_windows[0];
    assert!(report.handler.is_none());
    assert_eq!(report.status, Status::Conflict);
    assert_eq!(
        report.selection.current.actual.identity_state,
        history::State::Conflict
    );
    assert_eq!(
        identities(&report.selection.current.actual.reported_identities),
        ["B"]
    );
    assert!(
        report
            .selection
            .current
            .conflicts
            .iter()
            .any(|c| c.witnesses.contains(&"lease".into())
                && c.witnesses.contains(&"bridge-T7.1".into()))
    );
    input.dispatch_windows.clear();
    input.profile.dispatch_authority = None;
    let plain = service::evaluate(&input).unwrap();
    assert_eq!(plain.requests, joint.requests);
    assert_eq!(plain.backend_connections, joint.backend_connections);
}

#[test]
fn exact_scope_is_independent_of_case_labels_or_authority_text() {
    for mutation in 0..30 {
        let mut input = scenario();
        let window = &mut input.dispatch_windows[0];
        let q = window.history.selection.as_mut().unwrap();
        let c = q.scope.context.as_mut().unwrap();
        let w = &mut window.witness;
        match mutation {
            0 => c.issuer.push('x'),
            1 => c.case.push('x'),
            2 => c.tenant.push('x'),
            3 => c.attempt_namespace.push('x'),
            4 => c.service.push('x'),
            5 => q.scope.adc.push('x'),
            6 => q.scope.realm.push('x'),
            7 => q.scope.routing_instance.push('x'),
            8 => q.scope.partition.push('x'),
            9 => q.scope.stage.push('x'),
            10 => q.scope.pool.push('x'),
            11 => q.scope.network.push('x'),
            12 => q.attempt.as_mut().unwrap().push('x'),
            13 => w.service_scope.environment.push('x'),
            14 => w.service_scope.cohort.push('x'),
            15 => w.listener.push('x'),
            16 => w.rule.push('x'),
            17 => w.observer = "independent".into(),
            18 => window.key.frontend_generation = None,
            19 => window.key.frontend_connection.push('x'),
            20 => window.key.idempotency_scope.push('x'),
            21 => window.key.stream.push('x'),
            22 => window.key.client_incarnation.push('x'),
            23 => window.key.operation.push('x'),
            24 => input.requests[1].attempts[0]
                .id
                .clone_from(&window.key.attempt),
            25 => input.profile.dispatch_authority = None,
            26 => input.profile.pool.push('x'),
            27 => input.profile.scope.tenant.push('x'),
            28 => input.profile.scope.service.push('x'),
            _ => q.scope.context = None,
        }
        assert!(service::evaluate(&input).is_err(), "mutation {mutation}");
    }
}

#[test]
fn qualified_issuer_and_family_are_mandatory() {
    for mutation in 0..11 {
        let mut input = scenario();
        let selector = input
            .observers
            .iter_mut()
            .find(|o| o.id == "selector")
            .unwrap();
        match mutation {
            0 => selector.origin = Origin::Prediction,
            1 => selector.origin = Origin::Forwarded,
            2 => selector.roles.clear(),
            3 => selector.scope.environment.push('x'),
            4 => selector.family.push('x'),
            5 => selector.failure_domain.clear(),
            6 => selector.through = 101,
            7 => selector.known_at = input.cutoff + 1,
            8 => question(&mut input).records[1].family = "not-selector".into(),
            9 => question(&mut input).records[3].family = "not-directory".into(),
            _ => question(&mut input).records[4].family = "not-proxy".into(),
        }
        if matches!(mutation, 4 | 8..=10) {
            // A foreign family has exactly the effect of deleting that
            // source. It cannot furnish a fact or poison independent ones.
            let report = answer(&input);
            let q = question(&mut input);
            if mutation == 4 {
                q.records.retain(|o| o.family != "dispatch-1");
            } else {
                q.records.retain(|o| !o.family.starts_with("not-"));
            }
            assert_eq!(report, answer(&input), "mutation {mutation}");
            if mutation != 8 {
                assert!(report.handler.is_none());
            } else {
                assert!(report.selection.current.eligible.necessary.is_none());
                assert_eq!(report.status, Status::Attributed);
            }
        } else {
            assert!(service::evaluate(&input).is_err(), "mutation {mutation}");
        }
    }
}

#[test]
fn spoofed_incarnation_and_cross_issuer_lookalikes_are_never_joined() {
    for mutation in 0..4 {
        let mut input = scenario();
        for o in &mut question(&mut input).records {
            if let clock::Fact::Eligible(list) | clock::Fact::Ownership { list, .. } = &mut o.fact {
                for id in &mut list.identities {
                    if id.entity == "A" {
                        match mutation {
                            0 => id.issuer.push('x'),
                            1 => id.incarnation.push('x'),
                            2 => id.entity.push('x'),
                            _ => {}
                        }
                    }
                }
            }
        }
        if mutation == 3 {
            let mut other = input
                .observers
                .iter()
                .find(|o| o.id == "directory")
                .unwrap()
                .clone();
            other.id = "another-directory".into();
            input
                .events
                .iter_mut()
                .find(|e| e.id == "identity-A")
                .unwrap()
                .observer
                .clone_from(&other.id);
            input.observers.push(other);
        }
        let report = answer(&input);
        assert!(report.selection.current.actual.handler.is_some());
        assert!(report.handler.is_none(), "mutation {mutation}");
        assert!(report.issues.contains(if mutation == 3 {
            &Issue::UnverifiedIssuer
        } else {
            &Issue::IdentityConflict
        }));
    }
}

#[test]
fn rejects_oversized_ledger_mixed_case_legacy_and_duplicate_intake() {
    for mutation in 0..7 {
        let mut input = scenario();
        let original = input.dispatch_windows[0].clone();
        match mutation {
            0 => input.dispatch_windows = vec![original; 17],
            1 => {
                input.dispatch_windows[0].history.records =
                    history::example("base").unwrap().records
            }
            2 => {
                let q = question(&mut input);
                q.records = vec![q.records[0].clone(); 97];
            }
            3 => input.dispatch_windows = vec![original; 2],
            4 => input.dispatch_windows[0].witness.id = "bridge-T7.1".into(),
            5 => input.dispatch_windows[0].witness.id = "lease".into(),
            _ => {
                let q = question(&mut input);
                q.records = vec![q.records[0].clone(); 65];
                input.dispatch_windows = vec![input.dispatch_windows[0].clone(); 3];
            }
        }
        if !matches!(mutation, 3..=5) {
            assert!(bounds(&input).is_err());
        }
        assert!(service::evaluate(&input).is_err());
    }
}

#[test]
fn clock_binding_rejects_rebasing_rounding_and_out_of_range_intervals() {
    for mutation in 0..15 {
        let mut input = scenario();
        let authority = input.profile.dispatch_authority.as_mut().unwrap();
        let window = &mut input.dispatch_windows[0];
        let w = &mut window.witness;
        let q = window.history.selection.as_mut().unwrap();
        match mutation {
            0 => authority.utc_day_ns.0 -= DAY,
            1 => authority.utc_day_ns.0 += 1,
            2 => authority.utc_day_ns = Ns(i64::MAX - i64::MAX.rem_euclid(DAY)),
            3 => window.history.cutoff += 1,
            4 => q.cutoff_ns.0 += 1,
            5 => q.time = Time::Point(w.interval.from_ns),
            6 => q.precision_ns = 2,
            7 => w.interval.from_ns.0 += 1,
            8 => w.observed_ns.0 = w.known_ns.0 + 1,
            9 => q.prior_cutoff_ns = Some(Ns(w.known_ns.0 - 1)),
            10 => {
                w.interval.from_ns = Ns(authority.tick(100).0 - 1);
                q.time = Time::Interval(w.interval);
            }
            11 => {
                w.interval.until_ns = Ns(authority.tick(111).0 + 1);
                q.time = Time::Interval(w.interval);
            }
            12 => {
                w.interval.until_ns = w.interval.from_ns;
                q.time = Time::Interval(w.interval);
            }
            13 => q.cutoff_ns.0 -= DAY,
            _ => window.history.selection = None,
        }
        assert!(service::evaluate(&input).is_err(), "mutation {mutation}");
    }
    // The last nanosecond of the inclusive finish second remains in scope.
    let mut input = example("dispatch-unbridged").unwrap();
    let end = input.profile.dispatch_authority.as_ref().unwrap().tick(111);
    let interval = Interval {
        from_ns: Ns(end.0 - 1),
        until_ns: end,
    };
    input.dispatch_windows[0].witness.interval = interval;
    question(&mut input).time = Time::Interval(interval);
    let report = answer(&input);
    assert_eq!(
        report.selection.current.feasible,
        Some(Time::Interval(interval))
    );
    assert!(report.selection.current.eligible.necessary.is_none());
}

#[test]
fn original_locator_generation_stream_operation_tuple_and_clock_all_matter() {
    for mutation in 0..10 {
        let mut input = scenario();
        let end = input.dispatch_windows[0].witness.interval.until_ns;
        let record = question(&mut input).records.last_mut().unwrap();
        let clock::Fact::Dispatch {
            generation,
            stream,
            operation,
            time,
            ..
        } = &mut record.fact
        else {
            panic!()
        };
        match mutation {
            0 => record.id = "different-id".into(),
            1 => record.id = "bridge-T8.1".into(),
            2 => generation.push('x'),
            3 => stream.push('x'),
            4 => operation.push('x'),
            5 => record.known_ns.0 += SECOND,
            6 => *time = Time::Point(end),
            7 => {
                let e = input
                    .events
                    .iter_mut()
                    .find(|e| e.id == "bridge-T7.1")
                    .unwrap();
                e.at -= 1;
                e.latest -= 1;
            }
            _ => {
                for event in &mut input.events {
                    if let Fact::Bridge { peer, .. } | Fact::Exchange { peer, .. } = &mut event.fact
                    {
                        peer.translated_tuple = if mutation == 8 {
                            "192.0.2.1:50000 → 198.51.100.20:443"
                        } else {
                            "unstructured-198.51.100.10"
                        }
                        .into();
                    }
                }
            }
        }
        let report = answer(&input);
        assert!(report.handler.is_none(), "mutation {mutation}");
        assert_eq!(
            report.status,
            if mutation == 0 || mutation == 9 {
                Status::Unresolved
            } else {
                Status::Conflict
            },
            "mutation {mutation} {:?}",
            report.issues
        );
    }
}

#[test]
fn independently_witnessed_cache_excludes_dispatch_and_a_bridge_conflicts() {
    for bridge in [false, true] {
        let mut input = example(if bridge {
            "dispatch-window"
        } else {
            "dispatch-unbridged"
        })
        .unwrap();
        let key = input.dispatch_windows[0].key.clone();
        input.events.push(Event {
            id: "cache-7".into(),
            observer: "front".into(),
            scope: input.profile.scope.clone(),
            at: 105,
            latest: 105,
            known_at: 106,
            fact: Fact::CacheOnly { key, status: 200 },
        });
        let report = answer(&input);
        assert_eq!(
            report.status,
            if bridge {
                Status::Conflict
            } else {
                Status::NoDispatch
            }
        );
        assert!(report.handler.is_none());
        assert_eq!(report.no_dispatch_possible, !bridge);
        assert!(report.service_witnesses.contains(&"cache-7".into()));
    }
}

#[test]
fn late_ownership_and_incomplete_eligibility_preserve_universal_uncertainty() {
    let mut input = scenario();
    let day = input.profile.dispatch_authority.as_ref().unwrap().clone();
    let q = question(&mut input);
    q.prior_cutoff_ns = Some(day.tick(130));
    q.records
        .iter_mut()
        .find(|o| o.id == "lease")
        .unwrap()
        .known_ns = day.tick(150);
    let report = answer(&input);
    let prior = report.selection.previous.as_ref().unwrap();
    assert!(prior.actual.handler.is_none());
    assert!(!prior.actual.candidates_complete);
    assert!(prior.actual.bridges.contains(&"bridge-T7.1".into()));
    assert!(report.handler.is_some());
    assert_ne!(prior.answer_id, report.selection.current.answer_id);
    let mut old = input.clone();
    old.cutoff = 130;
    old.dispatch_windows[0].history.cutoff = old.cutoff;
    question(&mut old).cutoff_ns = day.tick(130);
    question(&mut old).prior_cutoff_ns = None;
    assert_eq!(answer(&old).selection.current, *prior);
    question(&mut input).records.retain(|o| o.id != "before");
    let report = answer(&input);
    assert!(!report.selection.current.eligible.complete);
    assert!(report.selection.current.eligible.necessary.is_none());
    assert_eq!(report.status, Status::Attributed);
}

#[test]
fn order_and_invisible_or_foreign_records_do_not_change_the_answer() {
    let mut input = scenario();
    let baseline = service::evaluate(&input).unwrap();
    let q = question(&mut input);
    let mut extra = q.records[4].clone();
    extra.known_ns = Ns(q.cutoff_ns.0 + 1);
    extra.precision_ns = 0;
    q.records.push(extra.clone());
    extra.known_ns = q.cutoff_ns;
    extra.scope.context.as_mut().unwrap().case.push('x');
    q.records.push(extra);
    q.records.reverse();
    input.events.reverse();
    input.observers.reverse();
    input.requests.reverse();
    let mut future = input.dispatch_windows[0].clone();
    future.witness.known_ns = Ns(future.history.selection.as_ref().unwrap().cutoff_ns.0 + 1);
    future.key.operation.push('x');
    input.dispatch_windows.push(future);
    assert_eq!(service::evaluate(&input).unwrap(), baseline);
}

#[test]
fn old_wire_form_is_stable_new_questions_round_trip_without_derived_claims() {
    let legacy = service::example("shared").unwrap();
    let old = serde_json::to_string(&legacy).unwrap();
    assert!(!old.contains("dispatch_authority") && !old.contains("dispatch_windows"));
    assert_eq!(serde_json::from_str::<Input>(&old).unwrap(), legacy);
    let old = serde_json::to_string(&service::evaluate(&legacy).unwrap()).unwrap();
    assert!(!old.contains("dispatch_windows"));
    let input = scenario();
    let doc = case::Document {
        schema: case::SCHEMA.into(),
        evidence: case::Evidence::Service(Box::new(input.clone())),
    };
    assert_eq!(
        case::Document::parse(&serde_json::to_vec(&doc).unwrap()).unwrap(),
        doc
    );
    let report = service::evaluate(&input).unwrap();
    assert_eq!(
        serde_json::from_slice::<service::Report>(&serde_json::to_vec(&report).unwrap()).unwrap(),
        report
    );
    let mut forged = serde_json::to_value(&input).unwrap();
    forged["dispatch_windows"][0]["handler"] = "A".into();
    assert!(serde_json::from_value::<Input>(forged).is_err());
}

#[test]
fn reused_address_at_a_one_tick_boundary_never_picks_the_friendlier_owner() {
    let mut input = scenario();
    let interval = input.dispatch_windows[0].witness.interval;
    let q = question(&mut input);
    let boundary = Ns(interval.from_ns.0 + 100);
    let mut previous = q.records[3].clone();
    previous.id = "prior-lease".into();
    let clock::Fact::Ownership { list, .. } = &mut previous.fact else {
        panic!()
    };
    list.revision = "prior".into();
    list.valid.until_ns = boundary;
    list.identities[0].entity = "C".into();
    list.identities[0].incarnation = "C-1".into();
    q.records.push(previous);
    let clock::Fact::Ownership { list, .. } = &mut q.records[3].fact else {
        panic!()
    };
    list.valid.from_ns = boundary;
    assert_eq!(answer(&input).status, Status::Attributed);
    let clock::Fact::Dispatch { time, .. } = &mut question(&mut input).records[4].fact else {
        panic!()
    };
    *time = Time::Point(Ns(boundary.0 - 1));
    let earlier = answer(&input);
    assert_eq!(
        earlier.selection.current.actual.handler.unwrap().entity,
        "C"
    );
    assert_eq!(earlier.status, Status::Conflict);
    assert_eq!(earlier.handler, None);
    let clock::Fact::Dispatch { time, .. } = &mut question(&mut input).records[4].fact else {
        panic!()
    };
    *time = Time::Interval(interval);
    let crossing = answer(&input);
    assert_eq!(crossing.status, Status::Unresolved);
    assert_eq!(crossing.handler, None);
    assert_eq!(
        identities(&crossing.selection.current.actual.candidates),
        ["A", "C"]
    );
    assert!(crossing.selection.current.actual.candidates_complete);
}

#[test]
fn two_windows_replay_independently_but_cannot_rewrite_one_original() {
    let mut input = scenario();
    let first = answer(&input);
    let mut second = input.dispatch_windows[0].clone();
    let request = &input.requests[1];
    second.key = request.key(&request.attempts[0]);
    second.witness.id = "selector-bound-8".into();
    let q = second.history.selection.as_mut().unwrap();
    q.attempt = Some(second.key.attempt.clone());
    q.records.retain(|o| {
        !matches!(
            o.fact,
            clock::Fact::Dispatch { .. } | clock::Fact::Arrival { .. }
        )
    });
    input.dispatch_windows.insert(0, second);
    let both = service::evaluate(&input).unwrap();
    assert_eq!(both.dispatch_windows[0], first);
    // The T8 bridge at 104s is outside the supplied T8 selector window at 102s.
    assert_eq!(both.dispatch_windows[1].status, Status::Conflict);
    assert!(
        both.dispatch_windows[1]
            .issues
            .contains(&Issue::ClockConflict)
    );
    input.dispatch_windows.reverse();
    assert_eq!(service::evaluate(&input).unwrap(), both);
    question(&mut input).records[1].precision_ns += 1;
    assert!(service::evaluate(&input).is_err());
}

#[test]
fn effective_authority_tracks_event_time_not_query_or_receipt_time() {
    let mut input = scenario();
    let day = input.profile.dispatch_authority.as_ref().unwrap().clone();
    for observer in &mut input.observers {
        if observer.id == "selector" {
            observer.from = 102;
            observer.through = 102;
        } else if observer.id == "front" {
            // A valid arrival precedes the entire selector window.
            observer.from = 100;
            observer.through = 100;
        }
    }
    let expected = answer(&input);
    assert_eq!(expected.status, Status::Attributed);
    assert_eq!(expected.selection.current.arrival_ns, Some(day.tick(100)));
    let q = question(&mut input);
    let attempt = q.attempt.clone().unwrap();
    let mut cancel = q.records[1].clone();
    cancel.id = "cancel-before-authorization".into();
    // Cancellation *reported* while authorized, event one second too early.
    cancel.fact = clock::Fact::Cancelled {
        attempt: attempt.clone(),
        at_ns: day.tick(101),
    };
    let mut timeout = q.records[0].clone();
    timeout.id = "timeout-after-authorization".into();
    timeout.fact = clock::Fact::Timeout {
        attempt,
        at_ns: day.tick(110),
    };
    timeout.observed_ns = day.tick(110);
    timeout.known_ns = day.tick(111);
    q.records.extend([cancel, timeout]);
    assert_eq!(answer(&input), expected);
    let q = question(&mut input);
    let clock::Fact::Cancelled { at_ns, .. } = &mut q.records[5].fact else {
        panic!()
    };
    *at_ns = day.tick(102);
    let now = answer(&input);
    assert_eq!(now.status, Status::Conflict);
    assert_eq!(
        now.selection.current.selection_until_ns,
        Some(day.tick(102))
    );
    assert!(now.selection.current.timeout_ns.is_empty());
}

#[test]
fn permissions_are_applied_at_each_cut_without_rewriting_evidence() {
    let mut input = scenario();
    let day = input.profile.dispatch_authority.as_ref().unwrap().clone();
    input
        .observers
        .iter_mut()
        .find(|o| o.id == "directory")
        .unwrap()
        .known_at = 135;
    question(&mut input).prior_cutoff_ns = Some(day.tick(130));
    let now = answer(&input);
    assert_eq!(now.status, Status::Attributed);
    let earlier = now.selection.previous.as_ref().unwrap();
    assert!(earlier.actual.handler.is_none());
    assert!(!earlier.observations.iter().any(|o| o.id == "lease"));
    assert_eq!(
        now.selection
            .current
            .observations
            .iter()
            .find(|o| o.id == "lease")
            .unwrap()
            .known_ns,
        day.tick(103)
    );
    input.cutoff = 130;
    input.dispatch_windows[0].history.cutoff = 130;
    let q = question(&mut input);
    q.cutoff_ns = day.tick(130);
    q.prior_cutoff_ns = None;
    assert_eq!(&answer(&input).selection.current, earlier);
}

#[test]
fn narrowed_source_has_no_authority_over_disjoint_lease_or_alternate_bridge() {
    let mut input = scenario();
    let day = input.profile.dispatch_authority.as_ref().unwrap().clone();
    let mut interval = input.dispatch_windows[0].witness.interval;
    interval.until_ns = day.tick(104);
    input.dispatch_windows[0].witness.interval = interval;
    question(&mut input).time = Time::Interval(interval);
    let issuer = input
        .observers
        .iter_mut()
        .find(|o| o.id == "directory")
        .unwrap();
    issuer.through = 102;
    // The original lease lies entirely in the authorized slice.
    let expected = answer(&input);
    assert_eq!(expected.status, Status::Attributed);
    let q = question(&mut input);
    let mut lease = q.records[3].clone();
    lease.id = "unauthorized-lease".into();
    let clock::Fact::Ownership { list, .. } = &mut lease.fact else {
        panic!()
    };
    list.valid.until_ns = day.tick(104);
    list.revision = "wider".into();
    list.identities.clear();
    q.records.push(lease);
    assert_eq!(answer(&input), expected);
    let mut input = scenario();
    let selector = input
        .observers
        .iter_mut()
        .find(|o| o.id == "selector")
        .unwrap();
    selector.from = 102;
    selector.through = 102;
    let expected = answer(&input);
    let q = question(&mut input);
    let mut bridge = q.records[4].clone();
    bridge.id = "unauthorized-proxy".into();
    let clock::Fact::Dispatch { time, .. } = &mut bridge.fact else {
        panic!()
    };
    *time = Time::Point(day.tick(101));
    q.records.push(bridge);
    assert_eq!(answer(&input), expected);
}
