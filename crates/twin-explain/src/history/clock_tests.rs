use super::*;
use selection::{Fact, Interval, Ns, Time};
use transport::{Control, Use};

fn selected(i: &Input) -> selection::Finding {
    evaluate(i).unwrap().t.selection.unwrap().current
}

fn transition(i: &Input) -> i64 {
    i.selection
        .as_ref()
        .unwrap()
        .records
        .iter()
        .find_map(|o| match &o.fact {
            Fact::Eligible(list) if list.supersedes.is_some() => Some(list.valid.from_ns.0),
            _ => None,
        })
        .unwrap()
}

fn incarnations(values: &[selection::Identity]) -> Vec<&str> {
    values.iter().map(|id| id.incarnation.as_str()).collect()
}

#[test]
fn points_and_tick_intervals_retain_original_kind_and_boundary() {
    let mut i = example("selection-point").unwrap();
    let change = transition(&i);
    for offset in [-1, 0, 1] {
        for time in [
            Time::Point(Ns(change + offset)),
            Time::Interval(Interval {
                from_ns: Ns(change + offset),
                until_ns: Ns(change + offset + 1),
            }),
        ] {
            i.selection.as_mut().unwrap().time = time;
            let result = selected(&i);
            let expected = ["east-v1", if offset < 0 { "west-v1" } else { "west-v2" }];
            assert_eq!(result.feasible, Some(time));
            assert_eq!(result.eligible.windows.len(), 1);
            assert_eq!(result.eligible.windows[0].time, time);
            assert!(result.eligible.complete && result.no_dispatch_possible);
            assert_eq!(incarnations(&result.eligible.possible), expected);
            assert_eq!(
                incarnations(result.eligible.necessary.as_ref().unwrap()),
                expected
            );
            assert_eq!(result.actual.dispatch, State::Unknown);
            assert!(result.actual.handler.is_none());
            assert!(result.next.as_ref().unwrap().request.contains("bridge"));
            assert!(result.frontend.iter().any(|o| matches!(
                o.event,
                Event::Timeout {
                    attempt: Attempt::T
                }
            )));
        }
    }
}

#[test]
fn split_intersections_match_a_tick_by_tick_independent_oracle() {
    let mut i = example("selection-crossing").unwrap();
    let cut = transition(&i);
    // The small exhaustive oracle counts individual ticks, while the engine
    // partitions once at each validity endpoint independent of interval size.
    for lo in -4..4 {
        for hi in (lo + 1)..=4 {
            let requested = Interval {
                from_ns: Ns(cut + lo),
                until_ns: Ns(cut + hi),
            };
            i.selection.as_mut().unwrap().time = Time::Interval(requested);
            let result = selected(&i);
            let mut cursor = cut + lo;
            let mut union = BTreeSet::new();
            let mut common = BTreeSet::from(["east-v1", "west-v1", "west-v2"]);
            for w in &result.eligible.windows {
                let Time::Interval(interval) = w.time else {
                    panic!("lost interval")
                };
                assert_eq!(interval.from_ns.0, cursor);
                assert!(
                    interval.until_ns > interval.from_ns && interval.until_ns <= requested.until_ns
                );
                assert!(w.complete && w.witnesses.len() == 1);
                for ns in interval.from_ns.0..interval.until_ns.0 {
                    let expected = ["east-v1", if ns < cut { "west-v1" } else { "west-v2" }];
                    assert_eq!(incarnations(&w.identities), expected);
                    common.retain(|x| expected.contains(x));
                    union.extend(expected);
                }
                cursor = interval.until_ns.0;
            }
            assert_eq!(cursor, cut + hi);
            assert_eq!(
                incarnations(&result.eligible.possible),
                union.into_iter().collect::<Vec<_>>()
            );
            assert_eq!(
                incarnations(result.eligible.necessary.as_ref().unwrap()),
                common.into_iter().collect::<Vec<_>>()
            );
        }
    }
}

#[test]
fn timeout_does_not_cancel_a_queued_dispatch_and_only_validity_can_close_a_roster() {
    let mut i = example("address-window").unwrap();
    let result = selected(&i);
    assert_eq!(result.actual.dispatch, State::Observed);
    assert_eq!(result.actual.identity_state, State::Unknown);
    assert!(!result.no_dispatch_possible && result.actual.handler.is_none());
    let owners = result.actual.ownership.unwrap();
    assert_eq!(incarnations(&owners.possible), ["west-v1", "west-v2"]);
    assert!(owners.necessary.unwrap().is_empty());
    assert_eq!(owners.windows.len(), 2);
    assert!(result.next.unwrap().request.contains("leases"));
    assert_eq!(evaluate(&i).unwrap().t.timeout.state, State::Observed);
    let q = i.selection.as_mut().unwrap();
    q.records
        .retain(|o| o.id != "roster-after" && o.id != "leases-after");
    let result = selected(&i);
    assert!(!result.eligible.complete && result.eligible.necessary.is_none());
    assert_eq!(result.actual.dispatch, State::Observed);
    assert!(result.actual.handler.is_none());
    assert!(!result.actual.ownership.unwrap().complete);
    let cancel = i.records.iter_mut().find(|r| r.id == "t-queue").unwrap();
    cancel.at = 34200;
    cancel.known_at = 34200;
    cancel.event = Event::Cancelled {
        attempt: Attempt::T,
    };
    let blocked = selected(&i);
    assert_eq!(blocked.feasible, None);
    assert!(!blocked.eligible.complete && blocked.eligible.possible.is_empty());
    assert_eq!(blocked.actual.dispatch, State::Conflict);
    assert!(blocked.actual.witnesses.iter().any(|s| s == "t-queue"));
    assert_eq!(evaluate(&i).unwrap().t.timeout.state, State::Observed);
}

#[test]
fn a_late_bridge_cannot_mutate_a_preceding_answer_or_restricted_view() {
    let mut earlier = example("address-before").unwrap();
    let mut later = example("address-after").unwrap();
    let original = selected(&earlier);
    assert!(original.no_dispatch_possible && original.actual.handler.is_none());
    assert!(
        original
            .observations
            .iter()
            .all(|o| !matches!(o.fact, Fact::Dispatch { .. }))
    );
    let new = evaluate(&later).unwrap();
    let analysis = new.t.selection.unwrap();
    assert_eq!(analysis.previous, Some(original.clone()));
    assert_ne!(original.answer_id, analysis.current.answer_id);
    assert_eq!(analysis.current.cutoff_ns.0, original.cutoff_ns.0 + 1);
    let actual = analysis.current.actual;
    assert_eq!(actual.handler.unwrap().incarnation, "west-v2");
    assert_eq!(actual.time, Some(Time::Point(Ns(transition(&later)))));
    assert_eq!(actual.witnesses, ["leases-after", "proxy-destination"]);
    assert_eq!(new.t.timeout.state, State::Observed);
    assert_eq!(restricted(&earlier).unwrap(), restricted(&later).unwrap());
    earlier
        .selection
        .as_mut()
        .unwrap()
        .records
        .retain(|o| !matches!(o.fact, Fact::Dispatch { .. }));
    assert_eq!(selected(&earlier), original);
    later.selection.as_mut().unwrap().records.reverse();
    assert_eq!(selected(&later).answer_id, analysis.current.answer_id);
    later.records.retain(|r| r.id == "r-timeout");
    later.selection.as_mut().unwrap().cutoff_ns = Ns(i64::MIN);
    assert_eq!(
        serde_json::to_string(&restricted(&later).unwrap()).unwrap(),
        r#"{"timeout_observed":true}"#
    );
}

#[test]
fn scoped_links_are_not_substitutable_by_matching_addresses_or_future_owners() {
    for change in 0..9 {
        let mut i = example("address-after").unwrap();
        let record = i
            .selection
            .as_mut()
            .unwrap()
            .records
            .iter_mut()
            .find(|r| r.id == "leases-after")
            .unwrap();
        match change {
            0 => record.scope.realm = "Z".into(),
            1 => record.scope.network = "other".into(),
            2 => record.scope.routing_instance = "outside".into(),
            3 => record.scope.adc = "adc-2".into(),
            4 => record.scope.partition = "other".into(),
            5 => record.scope.pool = "draining".into(),
            6 => record.scope.stage = "before-nat".into(),
            7 => record.observer = Observer::Derived,
            _ => record.known_ns = Ns(i64::MAX),
        }
        let answer = selected(&i);
        assert!(answer.eligible.complete);
        assert_eq!(answer.actual.dispatch, State::Observed);
        assert!(answer.actual.handler.is_none() && !answer.no_dispatch_possible);
        assert_eq!(answer.actual.identity_state, State::Unknown);
    }
    let mut i = example("address-after").unwrap();
    let r = i
        .selection
        .as_mut()
        .unwrap()
        .records
        .iter_mut()
        .find(|r| r.id == "proxy-destination")
        .unwrap();
    if let Fact::Dispatch { attempt, .. } = &mut r.fact {
        *attempt = "s".into();
    }
    assert!(selected(&i).no_dispatch_possible);
}

#[test]
fn conflicting_and_superseding_rosters_have_different_proofs() {
    let mut i = example("selection-tick").unwrap();
    let q = i.selection.as_mut().unwrap();
    let mut other = q
        .records
        .iter()
        .find(|r| r.id == "roster-after")
        .unwrap()
        .clone();
    other.id = "revision-three".into();
    if let Fact::Eligible(list) = &mut other.fact {
        list.revision = other.id.clone();
        list.identities.pop();
    }
    q.records.push(other);
    let disputed = selected(&i);
    assert!(!disputed.eligible.complete);
    assert_eq!(
        disputed.conflicts[0].witnesses,
        ["revision-three", "roster-after"]
    );
    let q = i.selection.as_mut().unwrap();
    if let Fact::Eligible(list) = &mut q.records.last_mut().unwrap().fact {
        list.supersedes = Some("roster-after".into());
    }
    let result = selected(&i);
    assert!(result.eligible.complete && result.conflicts.is_empty());
    assert_eq!(result.eligible.windows[0].superseded, ["roster-after"]);
    assert_eq!(incarnations(&result.eligible.possible), ["east-v1"]);
    assert!(result.no_dispatch_possible && result.actual.handler.is_none());
}

#[test]
fn strict_signed_ticks_bounds_and_visibility_are_checked_without_rounding() {
    let i = example("selection-tick").unwrap();
    let raw = serde_json::to_value(&i).unwrap();
    assert!(raw["selection"]["cutoff_ns"].is_string());
    for invalid in ["+1", "1.0", " 1", "-0", "01", "1e4", "9223372036854775808"] {
        assert!(serde_json::from_value::<Ns>(serde_json::json!(invalid)).is_err());
    }
    for tick in [i64::MIN, -1, 0, 1, i64::MAX] {
        let encoded = serde_json::to_vec(&Ns(tick)).unwrap();
        assert_eq!(serde_json::from_slice::<Ns>(&encoded).unwrap(), Ns(tick));
    }
    assert!(serde_json::from_value::<Ns>(serde_json::json!(1)).is_err());
    for change in 0..8 {
        let mut bad = i.clone();
        let q = bad.selection.as_mut().unwrap();
        match change {
            0 => q.cutoff_ns = Ns(i64::MIN),
            1 => q.cutoff_ns = Ns(i64::MAX),
            2 => {
                q.time = Time::Interval(Interval {
                    from_ns: Ns(1),
                    until_ns: Ns(1),
                })
            }
            3 => q.precision_ns = 0,
            4 => q.prior_cutoff_ns = Some(q.cutoff_ns),
            5 => q.records[0].observed_ns = Ns(i64::MAX),
            6 => q.records[0].precision_ns = 0,
            // The profile budget counts distinct in-scope source locators.
            _ => {
                q.records = (0..97)
                    .map(|n| {
                        let mut row = q.records[0].clone();
                        row.id = format!("record-{n}");
                        row
                    })
                    .collect()
            }
        }
        assert!(evaluate(&bad).is_err());
    }
    let mut tampered = raw;
    tampered["selection"]["records"][0]["fact"]["eligible"]["expected"] = true.into();
    assert!(serde_json::from_value::<Input>(tampered).is_err());
}

#[test]
fn receipt_on_an_independent_generation_uses_only_that_generations_control() {
    let mut i = example("independent-path").unwrap();
    let report = evaluate(&i).unwrap();
    assert_eq!(report.r.delivery.state, State::Conflict);
    assert_eq!(report.r.drop.state, State::Observed);
    assert_eq!(report.r.database_receipt.state, State::Observed);
    assert!(report.r.received.is_empty());
    assert_eq!(report.transports.len(), 2);
    let side = report
        .transports
        .iter()
        .find(|t| t.exchange.generation == "tcp-side")
        .unwrap();
    assert!(side.bridge_to_r.is_empty() && side.conflicts.is_empty());
    assert_eq!(side.database_receipt, ["side-db"]);
    assert_eq!(side.establishment, ["side-open"]);
    assert_eq!(
        side.received,
        [ByteRange {
            start: 1000,
            end: 1400
        }]
    );
    let p = &side.segments[0];
    assert_eq!(p.control, Some(Control::Named("edge".into())));
    assert_eq!(p.path_witnesses, ["side-route"]);
    assert_eq!(p.rules.len(), 1);
    assert_eq!(p.rules[0].witness, "side-permit");
    assert_eq!(p.use_for_r, Use::DifferentExchange);
    assert!(p.counted_for_r.is_none());
    assert!(
        !report
            .conflicts
            .iter()
            .any(|c| c.witnesses.iter().any(|w| w.starts_with("side-")))
    );
    i.records.retain(|r| !r.id.starts_with("segment-"));
    let report = evaluate(&i).unwrap();
    assert_eq!(report.r.delivery.state, State::Unknown);
    assert!(report.r.received.is_empty() && report.conflicts.is_empty());
    assert_eq!(
        report.r.missing,
        [ByteRange {
            start: 1000,
            end: 1400
        }]
    );
    for r in &mut i.records {
        if let Event::ReturnRule { action, .. } = &mut r.event {
            *action = Action::Deny;
        }
    }
    let disputed = evaluate(&i).unwrap();
    assert_eq!(disputed.r, report.r);
    assert!(disputed.conflicts.is_empty());
    let side = disputed
        .transports
        .iter()
        .find(|t| t.exchange.generation == "tcp-side")
        .unwrap();
    assert_eq!(
        side.conflicts[0].witnesses,
        ["side-payload", "side-permit", "side-route"]
    );
    assert!(side.received.is_empty());
}

#[test]
fn independent_drop_survives_bridge_withdrawal_and_partial_ranges_stay_explicit() {
    let mut i = example("independent-path").unwrap();
    i.records
        .retain(|r| !matches!(r.event, Event::Dispatch { .. }));
    let result = evaluate(&i).unwrap();
    assert_eq!(result.r.drop.state, State::Unknown);
    assert_eq!(result.r.timeout.state, State::Observed);
    let path = result
        .transports
        .iter()
        .find(|p| p.exchange.generation == "tcp-17")
        .unwrap();
    assert_eq!(path.discards, ["discard-31"]);
    assert_eq!(path.database_receipt, ["db-31"]);
    assert!(path.segments.iter().all(|p| p.use_for_r == Use::NoBridge));
    assert_eq!(path.conflicts.len(), 2);
    let mut i = example("retry").unwrap();
    let packet = i.records.iter_mut().find(|r| r.id == "segment-1").unwrap();
    if let Event::Received { bytes, .. } = &mut packet.event {
        *bytes = Some(ByteRange {
            start: 900,
            end: 1100,
        });
    }
    let result = evaluate(&i).unwrap();
    assert_eq!(
        result.r.missing,
        [ByteRange {
            start: 1100,
            end: 1200
        }]
    );
    let s = result.transports[0]
        .segments
        .iter()
        .find(|s| s.witness == "segment-1")
        .unwrap();
    assert_eq!(
        s.payload,
        Some(ByteRange {
            start: 900,
            end: 1100
        })
    );
    assert_eq!(
        s.counted_for_r,
        Some(ByteRange {
            start: 1000,
            end: 1100
        })
    );
    assert_eq!(s.use_for_r, Use::Coverage);
    let ack = evaluate(&example("ack").unwrap()).unwrap();
    assert!(
        ack.transports[0]
            .segments
            .iter()
            .any(|s| s.use_for_r == Use::PureAck && s.counted_for_r.is_none())
    );
}

#[test]
fn independent_replays_roundtrip_reversed_observations_and_legacy_json() {
    let i = example("base").unwrap();
    let raw = serde_json::to_value(&i).unwrap();
    assert!(raw.get("selection").is_none());
    assert_eq!(serde_json::from_value::<Input>(raw).unwrap(), i);
    for name in selection::EXAMPLES
        .iter()
        .copied()
        .chain(["independent-path"])
    {
        let mut i = example(name).unwrap();
        let expected = evaluate(&i).unwrap();
        let doc = crate::case::Document {
            schema: crate::case::SCHEMA.into(),
            evidence: crate::case::Evidence::History(Box::new(i.clone())),
        };
        let d = crate::case::Document::parse(&serde_json::to_vec(&doc).unwrap()).unwrap();
        assert_eq!(d, doc);
        assert_eq!(
            serde_json::from_slice::<Report>(&serde_json::to_vec(&expected).unwrap()).unwrap(),
            expected
        );
        i.records.reverse();
        if let Some(q) = &mut i.selection {
            q.records.reverse();
        }
        assert_eq!(evaluate(&i).unwrap(), expected);
        assert_eq!(
            restricted(&i).unwrap(),
            Receipt {
                timeout_observed: true
            }
        );
    }
}

#[test]
fn direct_principal_evidence_can_narrow_uncertainty_without_inventing_an_exact_tick() {
    let mut i = example("address-window").unwrap();
    let q = i.selection.as_mut().unwrap();
    let identity = q
        .records
        .iter()
        .find_map(|o| match &o.fact {
            Fact::Ownership { list, .. } if list.supersedes.is_some() => {
                Some(list.identities[0].clone())
            }
            _ => None,
        })
        .unwrap();
    for o in &mut q.records {
        if let Fact::Dispatch {
            identity: principal,
            ..
        } = &mut o.fact
        {
            *principal = Some(identity.clone());
        }
    }
    let result = selected(&i);
    assert!(result.conflicts.is_empty());
    assert_eq!(result.actual.handler.as_ref(), Some(&identity));
    assert_eq!(result.actual.candidates, [identity]);
    assert!(matches!(result.actual.time, Some(Time::Interval(_))));
    assert_eq!(result.actual.ownership.unwrap().possible.len(), 2);
    let q = i.selection.as_mut().unwrap();
    for o in &mut q.records {
        if let Fact::Dispatch { time, .. } = &mut o.fact {
            *time = Time::Point(match q.time {
                Time::Interval(t) => t.from_ns,
                _ => panic!(),
            });
        }
    }
    let conflict = selected(&i);
    assert_eq!(conflict.actual.dispatch, State::Observed);
    assert_eq!(conflict.actual.identity_state, State::Conflict);
    assert!(conflict.actual.handler.is_none() && !conflict.no_dispatch_possible);
    assert!(
        conflict.conflicts[0]
            .witnesses
            .iter()
            .any(|id| id == "leases-before")
    );
}

#[test]
fn crossing_rule_assignment_is_half_open_and_keeps_the_control_on_its_path() {
    let mut i = example("independent-path").unwrap();
    let rule = i
        .records
        .iter_mut()
        .find(|r| r.id == "side-permit")
        .unwrap();
    if let Event::ReturnRule { until, .. } = &mut rule.event {
        *until = 36601;
    }
    let mut replacement = rule.clone();
    replacement.id = "next-rule".into();
    replacement.at = 36601;
    replacement.known_at = 36602;
    if let Event::ReturnRule {
        until,
        action,
        revision,
        ..
    } = &mut replacement.event
    {
        *until = DAY;
        *action = Action::Deny;
        *revision = "later-deny".into();
    }
    i.records.push(replacement);
    let original = evaluate(&i).unwrap();
    let side = original
        .transports
        .iter()
        .find(|p| p.exchange.generation == "tcp-side")
        .unwrap();
    assert_eq!(side.segments[0].path_consistency, State::Conflict);
    assert_eq!(side.segments[0].rules[0].witness, "next-rule");
    assert!(side.received.is_empty());
    let p = i
        .records
        .iter_mut()
        .find(|r| r.id == "side-payload")
        .unwrap();
    if let Event::Received { crossed_at, .. } = &mut p.event {
        *crossed_at = 36600;
    }
    let earlier = evaluate(&i).unwrap();
    assert_eq!(earlier.r, original.r);
    let side = earlier
        .transports
        .iter()
        .find(|p| p.exchange.generation == "tcp-side")
        .unwrap();
    assert_eq!(side.segments[0].path_consistency, State::Observed);
    assert_eq!(side.segments[0].rules[0].witness, "side-permit");
    assert_eq!(side.segments[0].at, 36602);
}

#[test]
fn valid_pre_epoch_days_and_independent_frontend_bounds_survive_the_query() {
    let mut i = example("selection-point").unwrap();
    let q = i.selection.as_mut().unwrap();
    let day = 86400_i64 * 1_000_000_000;
    let shift = q.cutoff_ns.0.div_euclid(day) * day + day;
    q.cutoff_ns.0 -= shift;
    if let Time::Point(t) = &mut q.time {
        t.0 -= shift;
    }
    for o in &mut q.records {
        o.known_ns.0 -= shift;
        o.observed_ns.0 -= shift;
        if let Fact::Eligible(list) | Fact::Ownership { list, .. } = &mut o.fact {
            list.valid.from_ns.0 -= shift;
            list.valid.until_ns.0 -= shift;
        }
    }
    let result = selected(&i);
    assert!(result.cutoff_ns.0 < 0 && result.eligible.complete);
    assert_eq!(result.arrival_ns, Some(Ns(-day + 32400 * 1_000_000_000)));
    assert_eq!(
        result.selection_until_ns,
        Some(Ns(-day + 34201 * 1_000_000_000))
    );
    assert_eq!(result.eligible.windows.len(), 1);
    assert_eq!(
        incarnations(&result.eligible.possible),
        ["east-v1", "west-v2"]
    );
}

#[test]
fn independent_investigation_has_its_own_frontend_clocks_and_no_orders_receipt() {
    let mut i = example("scoped-selection").unwrap();
    assert!(!i.incident_compatible() && i.records.is_empty());
    assert!(restricted(&i).is_err());
    let report = evaluate(&i).unwrap();
    assert!(!report.r.applicable() && report.transports.is_empty());
    assert!(report.witnesses.is_empty() && report.next_steps.is_empty());
    assert_eq!(report.t.timeout.state, State::Observed);
    assert_eq!(report.t.timeout.witnesses, ["client-timeout"]);
    let analysis = report.t.selection.as_ref().unwrap();
    assert_eq!(analysis.attempt.as_deref(), Some("inventory-request-54"));
    let context = analysis.scope.context.as_ref().unwrap();
    assert_eq!(context.service, "Inventory");
    let current = &analysis.current;
    let previous = analysis.previous.as_ref().unwrap();
    let start = transition(&i) - 2;
    assert_eq!(current.arrival_ns, Some(Ns(start - 500_000_000)));
    assert_eq!(current.timeout_ns, [Ns(start - 100_000_000)]);
    assert_eq!(current.timeout_witnesses, ["client-timeout"]);
    assert_eq!(current.selection_until_ns, Some(Ns(start + 500_000_000)));
    assert_eq!(previous.timeout_ns, current.timeout_ns);
    assert_eq!(previous.actual.dispatch, State::Unknown);
    assert_eq!(current.actual.dispatch, State::Observed);
    assert_eq!(
        current.actual.handler.as_ref().unwrap().incarnation,
        "west-v2"
    );
    assert!(current.frontend.is_empty());
    let wire = serde_json::to_value(&report).unwrap();
    assert!(wire.get("r").is_none());
    assert_eq!(serde_json::from_value::<Report>(wire).unwrap(), report);
    let doc = crate::case::Document {
        schema: crate::case::SCHEMA.into(),
        evidence: crate::case::Evidence::History(Box::new(i.clone())),
    };
    assert_eq!(
        crate::case::Document::parse(&serde_json::to_vec(&doc).unwrap()).unwrap(),
        doc
    );
    let reviewed = crate::case::evaluate(
        &doc,
        crate::case::Settings::default(),
        &std::sync::atomic::AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(
        reviewed.analysis,
        crate::case::Answer::History(Box::new(report.clone()))
    );
    assert!(crate::case::restricted(&doc).is_err());
    i.selection.as_mut().unwrap().records.reverse();
    assert_eq!(evaluate(&i).unwrap(), report);
}

#[test]
fn foreign_contexts_cannot_replace_or_conflict_with_a_scoped_observation() {
    let original = example("scoped-selection").unwrap();
    let expected = evaluate(&original).unwrap();
    for change in 0..6 {
        let mut i = original.clone();
        let q = i.selection.as_mut().unwrap();
        let mut foreign = q.records.clone();
        for o in &mut foreign {
            let context = o.scope.context.as_mut().unwrap();
            match change {
                0 => context.issuer = "other".into(),
                1 => context.tenant = "other".into(),
                2 => context.case = "other".into(),
                3 => context.service = "other".into(),
                4 => context.attempt_namespace = "other".into(),
                _ => o.scope.realm = "other".into(),
            }
            // Deliberately reuse every original locator and add a disagreement.
            o.family = "different".into();
        }
        q.records.extend(foreign.clone());
        assert_eq!(evaluate(&i).unwrap(), expected);
        i.selection.as_mut().unwrap().records = foreign;
        let unsupported = evaluate(&i).unwrap();
        assert!(unsupported.t.handler.is_none() && unsupported.t.candidates.is_empty());
        assert_eq!(unsupported.t.timeout.state, State::Unknown);
        assert!(unsupported.conflicts.is_empty());
    }
    let mut i = original;
    let q = i.selection.as_mut().unwrap();
    for o in &mut q.records {
        if let Fact::Arrival { attempt, .. }
        | Fact::Timeout { attempt, .. }
        | Fact::Cancelled { attempt, .. }
        | Fact::Dispatch { attempt, .. } = &mut o.fact
        {
            *attempt = "another".into();
        }
    }
    let unsupported = selected(&i);
    assert!(unsupported.arrival_ns.is_none() && unsupported.timeout_ns.is_empty());
    assert_eq!(unsupported.actual.dispatch, State::Unknown);
    assert!(unsupported.eligible.complete);
}

#[test]
fn legacy_and_independent_contexts_never_fall_back_to_each_other() {
    let original = example("scoped-selection").unwrap();
    for change in 0..5 {
        let mut bad = original.clone();
        let q = bad.selection.as_mut().unwrap();
        match change {
            0 => q.attempt = None,
            1 => q.scope.context = None,
            2 => q.scope.context.as_mut().unwrap().issuer.clear(),
            3 => q.scope.realm.clear(),
            _ => bad.records = example("base").unwrap().records,
        }
        assert!(!bad.incident_compatible());
        assert!(evaluate(&bad).is_err());
        assert!(restricted(&bad).is_err());
    }
    let mut legacy = example("address-after").unwrap();
    assert!(legacy.incident_compatible());
    let permitted = restricted(&legacy).unwrap();
    legacy
        .selection
        .as_mut()
        .unwrap()
        .records
        .extend(original.selection.unwrap().records);
    assert_eq!(restricted(&legacy).unwrap(), permitted);
    assert_eq!(
        evaluate(&legacy).unwrap(),
        evaluate(&example("address-after").unwrap()).unwrap()
    );
    legacy.selection.as_mut().unwrap().scope.realm = "east".into();
    assert!(!legacy.incident_compatible());
    assert!(evaluate(&legacy).is_err());
}

#[test]
fn a_claimed_foreign_incarnation_does_not_replace_history_or_erase_the_frontend() {
    let mut i = example("scoped-selection").unwrap();
    let unexpected = selection::Identity {
        issuer: "new-owner".into(),
        entity: "other-worker".into(),
        incarnation: "west-v2".into(),
    };
    for o in &mut i.selection.as_mut().unwrap().records {
        if let Fact::Dispatch { identity, .. } = &mut o.fact {
            *identity = Some(unexpected.clone());
        }
    }
    let answer = selected(&i);
    assert_eq!(answer.actual.reported_identities, [unexpected]);
    assert_eq!(answer.actual.dispatch, State::Observed);
    assert_eq!(answer.actual.identity_state, State::Conflict);
    assert!(answer.actual.handler.is_none());
    assert_eq!(answer.timeout_witnesses, ["client-timeout"]);
    assert!(answer.eligible.complete);
    assert!(answer.next.unwrap().request.contains("Reconcile"));
}

#[test]
fn observation_bounds_the_dispatch_even_when_its_report_arrives_after_a_handover() {
    let mut i = example("address-window").unwrap();
    let cut = transition(&i);
    let q = i.selection.as_mut().unwrap();
    let bridge = q
        .records
        .iter_mut()
        .find(|r| matches!(r.fact, Fact::Dispatch { .. }))
        .unwrap();
    bridge.observed_ns = Ns(cut - 2);
    bridge.known_ns = Ns(cut + 8);
    let answer = selected(&i);
    assert_eq!(
        answer.actual.handler.as_ref().unwrap().incarnation,
        "west-v1"
    );
    assert_eq!(
        answer.actual.time,
        Some(Time::Interval(Interval {
            from_ns: Ns(cut - 2),
            until_ns: Ns(cut - 1)
        }))
    );
    i.selection.as_mut().unwrap().time = Time::Point(Ns(cut + 1));
    let answer = selected(&i);
    assert_eq!(answer.actual.dispatch, State::Conflict);
    assert!(answer.actual.handler.is_none());
    assert_eq!(answer.actual.witnesses, ["proxy-destination"]);
}

#[test]
fn contradictory_rosters_preserve_all_common_exclusions_without_a_lease() {
    let mut i = example("address-after").unwrap();
    let q = i.selection.as_mut().unwrap();
    q.records
        .retain(|o| !matches!(o.fact, Fact::Ownership { .. }));
    let idx = q
        .records
        .iter()
        .position(|o| o.id == "roster-after")
        .unwrap();
    let mut other = q.records[idx].clone();
    other.id = "opposing-roster".into();
    if let Fact::Eligible(list) = &mut other.fact {
        list.identities.remove(0);
        list.revision = "other-roster".into();
    }
    if let Fact::Eligible(list) = &mut q.records[idx].fact {
        list.identities.pop();
    }
    q.records.push(other);
    for o in &mut q.records {
        if let Fact::Dispatch { identity, .. } = &mut o.fact {
            *identity = Some(selection::Identity {
                issuer: "source".into(),
                entity: "another".into(),
                incarnation: "third".into(),
            });
        }
    }
    let answer = selected(&i);
    assert_eq!(answer.actual.identity_state, State::Conflict);
    assert!(answer.actual.handler.is_none() && answer.actual.candidates.is_empty());
    assert_eq!(
        answer.actual.witnesses,
        ["opposing-roster", "proxy-destination", "roster-after"]
    );
    assert_eq!(answer.actual.dispatch, State::Observed);
    let q = i.selection.as_mut().unwrap();
    q.records.retain(|o| o.id != "opposing-roster");
    for o in &mut q.records {
        match &mut o.fact {
            Fact::Eligible(list) => list.identities.clear(),
            Fact::Dispatch { identity, .. } => *identity = None,
            _ => (),
        }
    }
    let empty = selected(&i);
    assert_eq!(empty.actual.identity_state, State::Conflict);
    assert_eq!(
        empty.actual.witnesses,
        ["proxy-destination", "roster-after"]
    );
    assert!(empty.actual.feasible_windows.is_empty());
}

#[test]
fn only_feasible_owner_gaps_keep_ownership_unresolved() {
    let mut i = example("address-window").unwrap();
    let cut = transition(&i);
    let q = i.selection.as_mut().unwrap();
    q.records.retain(|o| o.id != "leases-before");
    let roster = q
        .records
        .iter_mut()
        .find(|o| o.id == "roster-before")
        .unwrap();
    if let Fact::Eligible(list) = &mut roster.fact {
        list.identities.truncate(1);
    }
    let possible = selected(&i);
    assert!(possible.actual.handler.is_none() && !possible.actual.candidates_complete);
    let q = i.selection.as_mut().unwrap();
    let roster = q
        .records
        .iter_mut()
        .find(|o| o.id == "roster-before")
        .unwrap();
    if let Fact::Eligible(list) = &mut roster.fact {
        list.identities.clear();
    }
    let narrowed = selected(&i);
    assert_eq!(narrowed.actual.handler.unwrap().incarnation, "west-v2");
    assert_eq!(
        narrowed.actual.feasible_windows,
        [Time::Interval(Interval {
            from_ns: Ns(cut),
            until_ns: Ns(cut + 3)
        })]
    );
    assert!(
        narrowed
            .actual
            .witnesses
            .iter()
            .any(|w| w == "roster-before")
    );
    assert!(!narrowed.actual.ownership.unwrap().complete);
}

#[test]
fn visibility_and_original_locator_deduplication_precede_profile_cost() {
    let mut i = example("selection-point").unwrap();
    let template = i.selection.as_ref().unwrap().records[0].clone();
    let mut duplicate = template.clone();
    i.selection.as_mut().unwrap().records = vec![template.clone(); 96];
    let expected = selected(&i);
    i.selection
        .as_mut()
        .unwrap()
        .records
        .push(duplicate.clone());
    assert_eq!(selected(&i), expected);
    let q = i.selection.as_mut().unwrap();
    q.records = (0..96)
        .map(|n| {
            let mut row = template.clone();
            row.id = format!("locator-{n}");
            row
        })
        .collect();
    let expected = selected(&i);
    duplicate.known_ns = Ns(i64::MAX);
    let mut foreign = template.clone();
    foreign.scope.realm = "elsewhere".into();
    i.selection
        .as_mut()
        .unwrap()
        .records
        .extend([duplicate, foreign]);
    assert_eq!(selected(&i), expected);
    i.selection.as_mut().unwrap().records.push(template.clone());
    assert!(evaluate(&i).is_err());
    i.selection.as_mut().unwrap().records = vec![template; 1025];
    assert!(evaluate(&i).is_err());
}

#[test]
fn exclusive_cancellation_in_the_proof_is_distinct_from_a_frontend_timeout() {
    let mut i = example("scoped-selection").unwrap();
    let cut = transition(&i);
    let q = i.selection.as_mut().unwrap();
    let request = q.time;
    for o in &mut q.records {
        match &mut o.fact {
            Fact::Cancelled { at_ns, .. } => *at_ns = Ns(cut),
            Fact::Dispatch { time, .. } => *time = request,
            _ => (),
        }
    }
    let current = selected(&i);
    assert_eq!(current.actual.handler.unwrap().incarnation, "west-v1");
    assert!(
        current
            .actual
            .witnesses
            .iter()
            .any(|id| id == "selector-stop")
    );
    assert!(
        !current
            .actual
            .witnesses
            .iter()
            .any(|id| id == "client-timeout")
    );
    i.selection
        .as_mut()
        .unwrap()
        .records
        .retain(|o| o.id != "selector-stop");
    assert_eq!(selected(&i).actual.identity_state, State::Unknown);
}

#[test]
fn supersession_uses_only_revision_edges_valid_on_this_slice() {
    let mut i = example("selection-point").unwrap();
    let cut = transition(&i);
    let q = i.selection.as_mut().unwrap();
    let template = q
        .records
        .iter()
        .find(|o| o.id == "roster-after")
        .unwrap()
        .clone();
    q.records.clear();
    for (id, from, until, parent) in [
        ("first", -20, 10, None),
        ("middle", -10, 0, Some("first")),
        ("latest", 0, 10, Some("middle")),
    ] {
        let mut row = template.clone();
        row.id = id.into();
        if let Fact::Eligible(list) = &mut row.fact {
            list.revision = id.into();
            list.supersedes = parent.map(String::from);
            list.valid = Interval {
                from_ns: Ns(cut + from),
                until_ns: Ns(cut + until),
            };
            list.identities[0].entity = id.into();
        }
        q.records.push(row);
    }
    let answer = selected(&i);
    assert_eq!(answer.eligible.windows[0].witnesses, ["first", "latest"]);
    assert!(answer.eligible.windows[0].superseded.is_empty());
    assert!(!answer.eligible.complete);
    if let Fact::Eligible(list) = &mut i.selection.as_mut().unwrap().records[1].fact {
        list.valid.until_ns = Ns(cut + 1);
    }
    let answer = selected(&i);
    assert_eq!(answer.eligible.windows[0].witnesses, ["latest"]);
    assert_eq!(answer.eligible.windows[0].superseded, ["first", "middle"]);
    assert!(answer.eligible.complete);
}

#[test]
fn identity_labels_disambiguate_issuer_and_entity_collisions() {
    let mut i = example("selection-point").unwrap();
    for o in &mut i.selection.as_mut().unwrap().records {
        if let Fact::Eligible(list) = &mut o.fact {
            for member in &mut list.identities {
                member.incarnation = "same".into();
            }
        }
    }
    let result = evaluate(&i).unwrap();
    assert_eq!(
        result.t.candidates,
        [
            "workload-owner/worker-east/same",
            "workload-owner/worker-west/same"
        ]
    );
}

#[test]
fn account_and_fallback_disagreement_never_erase_dispatch_clock_bounds() {
    for attempt in [Attempt::T, Attempt::R] {
        let mut i = example("later").unwrap();
        let mut second = i
            .records
            .iter()
            .find(|r| matches!(r.event,Event::Arrival{attempt:a,..} if a==attempt))
            .unwrap()
            .clone();
        second.id = "independent-arrival".into();
        if let Event::Arrival { fallback, .. } = &mut second.event {
            *fallback = true;
        }
        let mut early = i
            .records
            .iter()
            .find(|r| r.id == "proxy-31")
            .unwrap()
            .clone();
        early.id = "too-early".into();
        early.at = second.at - 1;
        if let Event::Dispatch { attempt: a, .. } = &mut early.event {
            *a = attempt;
        }
        i.records.retain(|r| r.id != "proxy-31");
        i.records.extend([second, early]);
        let result = evaluate(&i).unwrap();
        let (dispatch, handler) = if attempt == Attempt::T {
            (&result.t.dispatch, &result.t.handler)
        } else {
            (&result.r.dispatch, &result.r.handler)
        };
        assert_eq!(dispatch.state, State::Conflict);
        assert!(
            handler.is_none()
                && dispatch
                    .witnesses
                    .iter()
                    .any(|id| id == "independent-arrival")
        );
        assert_eq!(result.r.commit.state, State::Observed);
        assert_eq!(result.r.timeout.state, State::Observed);
        i.records.reverse();
        assert_eq!(evaluate(&i).unwrap(), result);
    }
    let mut i = example("linked").unwrap();
    let mut second = i
        .records
        .iter()
        .find(|r| r.id == "r-arrival")
        .unwrap()
        .clone();
    second.id = "fallback-observed".into();
    if let Event::Arrival { fallback, .. } = &mut second.event {
        *fallback = true;
    }
    i.records.push(second);
    let result = evaluate(&i).unwrap();
    assert_eq!(result.r.dispatch.state, State::Observed);
    assert_eq!(result.r.cause, Cause::Unresolved);
}

#[test]
fn both_dispatches_respect_authoritative_stops_and_ignore_expired_queue_windows() {
    for queue in [false, true] {
        let mut i = example("base").unwrap();
        let mut stop = i
            .records
            .iter()
            .find(|r| r.id == "t-cancel")
            .unwrap()
            .clone();
        stop.id = "r-stop".into();
        stop.at = if queue { 36500 } else { 36602 };
        stop.known_at = 36602;
        stop.event = if queue {
            Event::QueueLimit {
                attempt: Attempt::R,
                until: 36602,
            }
        } else {
            Event::Cancelled {
                attempt: Attempt::R,
            }
        };
        i.records.push(stop);
        for t in [36601, 36602, 36603] {
            let proxy = i.records.iter_mut().find(|r| r.id == "proxy-31").unwrap();
            proxy.at = t;
            proxy.known_at = t;
            let r = evaluate(&i).unwrap().r;
            if t < 36602 {
                assert_eq!(r.dispatch.state, State::Observed);
            } else {
                assert_eq!(r.dispatch.state, State::Conflict);
                assert!(r.handler.is_none());
                assert!(r.dispatch.witnesses.iter().any(|id| id == "r-stop"));
                assert_eq!(r.database_receipt.state, State::Unknown);
            }
            assert_eq!(r.timeout.state, State::Observed);
        }
    }
    let mut i = example("selection-point").unwrap();
    let expected = selected(&i);
    for end in [32399, 32400] {
        let mut queue = i
            .records
            .iter()
            .find(|r| r.id == "t-queue")
            .unwrap()
            .clone();
        queue.id = format!("expired-{end}");
        queue.at = 32000;
        queue.known_at = 32000;
        queue.event = Event::QueueLimit {
            attempt: Attempt::T,
            until: end,
        };
        i.records.push(queue);
        let report = evaluate(&i).unwrap();
        assert_eq!(report.t.end_exclusive, Some(34201));
        assert_eq!(report.t.selection.unwrap().current, expected);
    }
}
