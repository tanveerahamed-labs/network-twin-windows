use super::*;

fn review(name: &str) -> Report {
    evaluate(&example(name).unwrap()).unwrap()
}
fn step<'a>(r: &'a Report, id: &str) -> &'a StepResult {
    r.steps.iter().find(|s| s.id == id).unwrap()
}
fn pilot(r: &Report) -> &StepResult {
    step(r, "pilot")
}
fn recovered(r: &Report) -> &Recovery {
    pilot(r).recovery.as_ref().unwrap()
}
fn checkpoint(i: &mut Input, phase: Phase) -> &mut Checkpoint {
    i.checkpoints
        .iter_mut()
        .find(|c| c.step == "pilot" && c.phase == phase)
        .unwrap()
}
fn reseal(i: &mut Input) {
    let preflight = i.forecast.preflight.clone();
    bind(i, &preflight).unwrap();
}
fn check(input: &Input) -> Report {
    evaluate(input).unwrap()
}

#[test]
fn cases_round_trip_deterministically() {
    for name in CASES {
        let mut i = example(name).unwrap();
        let encoded = serde_json::to_vec(&i).unwrap();
        let decoded: Input = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(i, decoded);
        let expected = check(&i);
        let decision = match *name {
            "baseline"
            | "duplicate-receipt"
            | "retry-success"
            | "delayed-receipt-before"
            | "check-clean"
            | "check-duplicate" => Clear,
            "check-before-failed"
            | "peer-failure"
            | "rollback-no-check"
            | "accepted-rollback"
            | "completed-with-failure"
            | "failed-transaction"
            | "failed-restoration"
            | "delayed-receipt-after" => Block,
            _ => Hold,
        };
        assert_eq!(expected.decision, decision, "{name}");
        let ids = expected
            .findings
            .iter()
            .map(|f| &f.id)
            .collect::<BTreeSet<_>>();
        assert_eq!(ids.len(), expected.findings.len());
        assert!(ids.iter().all(|id| id.is_ascii() && id.len() <= 96));
        assert_eq!(step(&expected, "independent").decision, Clear);
        assert!(expected.timeline.windows(2).all(|w| w[0].at <= w[1].at));
        let restored: Report =
            serde_json::from_slice(&serde_json::to_vec(&expected).unwrap()).unwrap();
        assert_eq!(expected, restored);
        i.forecast.steps.reverse();
        for s in &mut i.forecast.steps {
            s.peers.reverse();
            s.subjects.reverse();
        }
        i.receipts.reverse();
        i.check_receipts.reverse();
        i.checkpoints.reverse();
        for cp in &mut i.checkpoints {
            cp.sample.installations.reverse();
            cp.sample.checks.reverse();
        }
        i.histories.reverse();
        for h in &mut i.histories {
            h.operations.reverse();
        }
        for b in &mut i.barriers {
            b.peers.reverse();
        }
        assert_eq!(check(&i), expected, "{name}");
    }
    assert!(example("other").is_err());
}

#[test]
fn binding_and_acceptance_are_separate() {
    let mut i = example("baseline").unwrap();
    let sealed = i.sealed.clone();
    assert_eq!(evaluate_bound(&i, "stale").unwrap().binding, Block);
    assert_eq!(
        evaluate_bound(&i, &i.forecast.preflight).unwrap().decision,
        Clear
    );
    let cp = checkpoint(&mut i, Phase::Candidate);
    cp.sample.checks[0].latency_ms = Some(21);
    let r = check(&i);
    assert_eq!(r.binding, Clear);
    assert_eq!(
        (pilot(&r).measured, pilot(&r).accepted, r.decision),
        (Clear, Hold, Hold)
    );
    i.forecast.steps[0].subjects[0].latency_ms += 1;
    assert_eq!(check(&i).binding, Block);
    assert_eq!(sealed, i.sealed);
    bind(&mut i, "new-approval-identity").unwrap();
    assert_ne!(sealed, i.sealed);
    assert_eq!(
        evaluate_bound(&i, "new-approval-identity")
            .unwrap()
            .decision,
        Clear
    );
    let mut i = example("baseline").unwrap();
    checkpoint(&mut i, Phase::Candidate)
        .acceptance
        .as_mut()
        .unwrap()
        .owner = "other".into();
    assert_eq!(pilot(&check(&i)).accepted, Hold);
    checkpoint(&mut i, Phase::Candidate)
        .acceptance
        .as_mut()
        .unwrap()
        .at = 3;
    assert_eq!(pilot(&check(&i)).accepted, Hold);
}

#[test]
fn receipt_replays_and_mandatory_failures_survive_recovery() {
    let duplicate = review("duplicate-receipt");
    assert_eq!(duplicate.duplicates, ["pilot-install"]);
    assert_eq!(duplicate.receipts, review("baseline").receipts);
    let conflict = review("conflicting-receipt");
    assert_eq!(conflict.conflicts, ["pilot-install"]);
    assert_eq!(conflict.receipts.len(), 4);
    let mandatory = review("completed-with-failure");
    assert_eq!(
        (
            pilot(&mandatory).reported,
            pilot(&mandatory).measured,
            pilot(&mandatory).decision
        ),
        (Clear, Clear, Block)
    );
    assert!(
        mandatory
            .findings
            .iter()
            .any(|f| f.verdict == Block && f.witnesses.contains(&"pilot-child".into()))
    );
    let r = review("accepted-rollback");
    assert_eq!(recovered(&r).sustained, Clear);
    assert_eq!(pilot(&r).decision, Block);
    assert_eq!(pilot(&r).checkpoints[1].installations[1].verdict, Block);
    assert_eq!(step(&r, "dependent").paused_by, ["pilot"]);
    let no_check = review("rollback-no-check");
    assert!(pilot(&no_check).recovery.is_none());
    assert_eq!(pilot(&no_check).decision, Block);
    let known = review("failed-restoration");
    let k = recovered(&known);
    assert_eq!(
        (k.configuration, k.service, k.sustained, k.known_incident),
        (Clear, Block, Block, true)
    );
}

#[test]
fn attempts_children_and_late_effects_do_not_disappear() {
    let mut i = example("retry-success").unwrap();
    let h = i.histories.iter_mut().find(|h| h.step == "pilot").unwrap();
    h.operations.retain(|o| o.id != "op-pilot-install");
    assert_eq!(pilot(&check(&i)).decision, Hold);
    let mut i = example("retry-success").unwrap();
    i.receipts
        .iter_mut()
        .find(|r| r.id == "pilot-retry")
        .unwrap()
        .attempt = 1;
    assert_eq!(pilot(&check(&i)).decision, Hold);
    let mut i = example("pending-child").unwrap();
    let child = i
        .receipts
        .iter_mut()
        .find(|r| r.id == "pilot-child")
        .unwrap();
    child.parent = Some("absent-operation".into());
    for h in &mut i.histories {
        for op in &mut h.operations {
            op.terminal = Clear;
        }
    }
    assert_eq!(pilot(&check(&i)).decision, Hold);
    let mut i = example("baseline").unwrap();
    let h = i.histories.iter_mut().find(|h| h.step == "pilot").unwrap();
    h.operations[0].children_settled = Hold;
    assert_eq!(pilot(&check(&i)).decision, Hold);
    let unknown = review("timeout-recovery");
    assert_eq!(
        (recovered(&unknown).observed, recovered(&unknown).sustained),
        (Clear, Hold)
    );
    let late = review("late-effect");
    assert_eq!(recovered(&late).reopened_by, ["pilot-delayed"]);
    let fenced = review("fenced-recovery");
    assert_eq!(recovered(&fenced).sustained, Clear);
    let reopened = review("late-after-fence");
    assert_eq!(recovered(&reopened).sustained, Hold);
    assert_eq!(recovered(&reopened).reopened_by, ["pilot-delayed"]);
    assert_eq!(pilot(&reopened).checkpoints, pilot(&fenced).checkpoints);
    let mut i = example("fenced-recovery").unwrap();
    i.receipts.extend(i.receipts.clone());
    assert_eq!(recovered(&check(&i)).sustained, Clear);
}

#[test]
fn only_scope_complete_enforcement_before_measurement_counts() {
    for n in 0..12 {
        let mut i = example("fenced-recovery").unwrap();
        let b = &mut i.barriers[0];
        match n {
            0 => b.enforced = false,
            1 => b.observer = "workflow-actor".into(),
            2 => b.enforced_by = "ui-status".into(),
            3 => b.minimum_epoch = b.scope.epoch,
            4 => b.scope.epoch += 1,
            5 => b.scope.owner = "other-owner".into(),
            6 => b.scope.controller = "other-controller".into(),
            7 => b.scope.workflow = "other-workflow".into(),
            8 => b.scope.target = "other-target".into(),
            9 => b.scope.change = "other-change".into(),
            10 => b.peers[0] = "same-count-swap".into(),
            _ => b.at = 25,
        }
        assert_eq!(recovered(&check(&i)).sustained, Hold, "{n}");
    }
}

#[test]
fn recovery_requires_every_fresh_independent_predicate() {
    for n in 0..16 {
        let mut i = example("fenced-recovery").unwrap();
        let cp = checkpoint(&mut i, Phase::Recovery);
        let sample = &mut cp.sample;
        match n {
            0 => sample.from += 1,
            1 => sample.checks[0].service = Block,
            2 => sample.checks[0].path = Block,
            3 => sample.checks[0].isolation = Block,
            4 => sample.checks[0].identity = "other-workload".into(),
            5 => sample.checks[0].terminal = "other-terminal".into(),
            6 => sample.checks[0].latency_ms = Some(51),
            7 => sample.checks[0].latency_ms = None,
            8 => sample.service_observer = "workflow-actor".into(),
            9 => sample.installation_observer = "workflow-actor".into(),
            10 => sample.sessions.continuing = Hold,
            11 => sample.sessions.replication = Block,
            12 => sample.installations[0].revision = "v2".into(),
            13 => cp.acceptance = None,
            14 => cp.acceptance.as_mut().unwrap().verdict = Block,
            _ => i.as_of = 131,
        }
        reseal(&mut i);
        assert_ne!(recovered(&check(&i)).sustained, Clear, "{n}");
    }
}

#[test]
fn wrong_peer_hidden_cohort_and_failed_transaction_remain_distinct() {
    let r = review("failed-transaction");
    let p = pilot(&r);
    assert_eq!(
        (p.predicted, p.installed, p.measured, p.accepted),
        (Clear, Clear, Block, Block)
    );
    assert!(
        r.findings
            .iter()
            .any(|f| f.next.contains("fresh-session transaction"))
    );
    let missing = review("missing-subject");
    let cp = &pilot(&missing).checkpoints[1];
    assert_eq!(cp.checks.len(), 3);
    assert!(
        cp.checks
            .iter()
            .any(|c| c.subject == "original" && c.evidence.is_none())
    );
    let mut i = example("peer-failure").unwrap();
    checkpoint(&mut i, Phase::Candidate).sample.checks.clear();
    let r = check(&i);
    assert_eq!(pilot(&r).decision, Block);
    assert_eq!(pilot(&r).checkpoints[1].service, Hold);
}

#[test]
fn predecessor_order_freshness_and_cycle_validation() {
    let mut i = example("baseline").unwrap();
    i.receipts
        .iter_mut()
        .find(|r| r.step == "dependent")
        .unwrap()
        .issued_at = 20;
    assert_eq!(step(&check(&i), "dependent").paused_by, ["pilot"]);
    let mut i = example("baseline").unwrap();
    i.forecast
        .steps
        .iter_mut()
        .find(|s| s.id == "pilot")
        .unwrap()
        .dependencies
        .push("dependent".into());
    assert!(evaluate(&i).is_err());
    let mut i = example("baseline").unwrap();
    i.forecast
        .steps
        .iter_mut()
        .find(|s| s.id == "pilot")
        .unwrap()
        .deadline = 19;
    reseal(&mut i);
    let r = check(&i);
    assert_eq!(pilot(&r).decision, Hold);
    assert_eq!(step(&r, "independent").decision, Clear);
    i.as_of = 18;
    let early = check(&i);
    assert_eq!(early.decision, Hold);
    assert!(early.timeline.iter().all(|event| event.at <= 18));
    assert!(!early.timeline.iter().any(|event| event.step == "dependent"));
    i.as_of = i.forecast.sealed_at;
    assert!(evaluate(&i).is_err());
}

#[test]
fn closed_input_schema_and_denominators() {
    let mut json = serde_json::to_value(example("baseline").unwrap()).unwrap();
    json["receipts"][0]["extension"] = serde_json::json!("unknown");
    assert!(serde_json::from_value::<Input>(json).is_err());
    let mut i = example("baseline").unwrap();
    let cp = checkpoint(&mut i, Phase::Candidate);
    cp.sample.checks[0] = cp.sample.checks[1].clone();
    assert!(evaluate(&i).is_err());
    let mut i = example("baseline").unwrap();
    i.forecast.steps[0].subjects.clear();
    assert!(evaluate(&i).is_err());
}

#[test]
fn forecast_template_excludes_observed_outcomes() {
    let template = template();
    assert!(template.preflight.is_empty());
    for name in CASES {
        let mut actual = example(name).unwrap().forecast;
        actual.preflight.clear();
        if name.starts_with("check-") {
            let pilot = actual.steps.iter_mut().find(|s| s.id == "pilot").unwrap();
            assert!(pilot.require_check_receipts);
            pilot.require_check_receipts = false;
        }
        if *name == "failed-restoration" {
            actual
                .steps
                .iter_mut()
                .find(|s| s.id == "pilot")
                .unwrap()
                .known_incident = false;
        }
        assert_eq!(template, actual, "{name}");
    }
}

#[test]
fn older_compensation_cannot_authorize_new_attempt() {
    let mut i = example("fenced-recovery").unwrap();
    let mut retry = i
        .receipts
        .iter()
        .find(|r| r.action == Action::Compensate)
        .unwrap()
        .clone();
    retry.id = "second-compensation".into();
    retry.operation = "second-op".into();
    retry.attempt = 2;
    retry.issued_at = 22;
    retry.at = 23;
    i.receipts.push(retry);
    assert_eq!(recovered(&check(&i)).sustained, Hold);
    assert!(check(&i).findings.iter().any(|f| f.stage == "rollback"));
    checkpoint(&mut i, Phase::Recovery).operation = Some("second-op".into());
    reseal(&mut i);
    assert_eq!(recovered(&check(&i)).sustained, Clear);
}

fn pilot_history(i: &mut Input) -> &mut History {
    i.histories.iter_mut().find(|h| h.step == "pilot").unwrap()
}
fn empty_history(i: &Input, step: &str, through: u64) -> History {
    let mut history = i.histories.iter().find(|h| h.step == step).unwrap().clone();
    history.id = format!("{step}-empty");
    history.at = through;
    history.received_at = None;
    history.complete = true;
    history.operations.clear();
    history
}
fn generation_only(recovery: bool) -> Input {
    let mut i = example(if recovery {
        "fenced-recovery"
    } else {
        "baseline"
    })
    .unwrap();
    i.histories.retain(|h| h.step != "pilot");
    if !recovery {
        let mut b = example("fenced-recovery").unwrap().barriers.remove(0);
        b.at = 13;
        i.barriers.push(b);
        let cp = checkpoint(&mut i, Phase::Candidate);
        cp.sample.from = 15;
        reseal(&mut i);
    }
    i
}

#[test]
fn revocation_or_same_instant_conflict_invalidates_generation_claim() {
    for recovery in [false, true] {
        let i = generation_only(recovery);
        if recovery {
            assert_eq!(recovered(&check(&i)).sustained, Clear);
        } else {
            assert_eq!(pilot(&check(&i)).decision, Clear);
        }
        for offset in [0, 1, 2, 4, 10] {
            let mut i = i.clone();
            let mut revoked = i.barriers[0].clone();
            revoked.id = "revocation".into();
            revoked.at += offset;
            revoked.enforced = false;
            i.barriers.push(revoked);
            i.barriers.reverse();
            let r = check(&i);
            assert_eq!(
                pilot(&r).decision,
                Hold,
                "recovery {recovery} offset {offset}"
            );
            if recovery {
                assert_eq!(recovered(&r).sustained, Hold, "revocation {offset}");
            }
        }
    }
}

#[test]
fn history_only_operations_must_be_explicitly_settled_or_fenced() {
    let mut i = example("baseline").unwrap();
    checkpoint(&mut i, Phase::Candidate).sample.from = 17;
    pilot_history(&mut i).at = 16;
    let mut prior = pilot_history(&mut i).clone();
    prior.id = "prior".into();
    prior.at = 13;
    prior.operations.push(Operation {
        id: "unreported".into(),
        terminal: Hold,
        children_settled: Hold,
    });
    i.histories.push(prior.clone());
    reseal(&mut i);
    let r = check(&i);
    assert_eq!(pilot(&r).decision, Hold);
    assert!(pilot(&r).remaining.contains(&"unreported".into()));
    let mut settlement = prior;
    settlement.id = "settlement".into();
    settlement.at = 15;
    settlement.operations[1].terminal = Clear;
    i.histories.push(settlement);
    assert_eq!(pilot(&check(&i)).decision, Hold);
    i.histories.last_mut().unwrap().operations[1].children_settled = Clear;
    let no_issue_time = check(&i);
    assert_eq!(pilot(&no_issue_time).checkpoints[1].effects.bounded, Clear);
    assert_eq!(pilot(&no_issue_time).decision, Hold);
    i.histories.insert(0, empty_history(&i, "pilot", 10));
    assert_eq!(pilot(&check(&i)).decision, Clear);
    i.histories.pop();
    let mut b = generation_only(true).barriers.remove(0);
    b.at = 15;
    i.barriers.push(b);
    assert_eq!(pilot(&check(&i)).decision, Clear);
    i.histories.remove(0);
    let no_issue_time = check(&i);
    assert_eq!(pilot(&no_issue_time).checkpoints[1].effects.bounded, Clear);
    assert_eq!(pilot(&no_issue_time).decision, Hold);
}

#[test]
fn compensation_before_baseline_and_predecessor_is_still_an_action() {
    let mut i = example("baseline").unwrap();
    let mut rollback = i
        .receipts
        .iter()
        .find(|r| r.step == "dependent")
        .unwrap()
        .clone();
    rollback.id = "early-rollback".into();
    rollback.operation = "early-compensate".into();
    rollback.action = Action::Compensate;
    rollback.issued_at = 3;
    rollback.at = 4;
    i.histories
        .iter_mut()
        .find(|h| h.step == "dependent")
        .unwrap()
        .operations
        .push(Operation {
            id: rollback.operation.clone(),
            terminal: Clear,
            children_settled: Clear,
        });
    i.receipts.push(rollback);
    let r = check(&i);
    assert_eq!(step(&r, "dependent").decision, Hold);
    assert_eq!(step(&r, "dependent").paused_by, ["pilot"]);
    assert!(
        r.findings
            .iter()
            .any(|f| f.subject == "dependent" && f.stage == "before")
    );
    assert_eq!(pilot(&r).decision, Clear);
}

#[test]
fn cross_addressed_events_and_late_recovery_owner_are_not_admitted() {
    for event in 0..4 {
        let mut i = example("fenced-recovery").unwrap();
        match event {
            0 => pilot_history(&mut i).step = "independent".into(),
            1 => checkpoint(&mut i, Phase::Recovery).step = "independent".into(),
            2 => {
                i.receipts
                    .iter_mut()
                    .find(|r| r.step == "pilot")
                    .unwrap()
                    .step = "independent".into()
            }
            _ => i.barriers[0].step = "independent".into(),
        }
        assert!(evaluate(&i).is_err());
    }
    let mut i = example("fenced-recovery").unwrap();
    i.forecast
        .steps
        .iter_mut()
        .find(|s| s.id == "pilot")
        .unwrap()
        .deadline = 30;
    reseal(&mut i);
    assert_eq!(recovered(&check(&i)).sustained, Hold);
}

#[test]
fn tied_baselines_and_extra_observations_do_not_depend_on_names() {
    for id in ["alpha", "zulu"] {
        let mut i = example("baseline").unwrap();
        let mut b = checkpoint(&mut i, Phase::Before).clone();
        b.id = id.into();
        b.sample.checks[0].path = Hold;
        i.checkpoints.push(b);
        assert_eq!(pilot(&check(&i)).decision, Hold);
    }
    let mut i = example("baseline").unwrap();
    let cp = checkpoint(&mut i, Phase::Candidate);
    cp.sample.installations[0].peer = "unknown-peer".into();
    cp.sample.checks[0].subject = "unknown-subject".into();
    let r = check(&i);
    let p = &pilot(&r).checkpoints[1];
    assert_eq!(p.unexpected_installations[0].peer, "unknown-peer");
    assert_eq!(p.unexpected_checks[0].subject, "unknown-subject");
    assert_eq!(p.measured, Hold);
}

fn pilot_receipt(i: &mut Input) -> &mut Receipt {
    i.receipts
        .iter_mut()
        .find(|r| r.id == "pilot-install")
        .unwrap()
}

#[test]
fn the_same_delayed_failure_changes_only_the_affected_closure_after_delivery() {
    let before = review("delayed-receipt-before");
    let after = review("delayed-receipt-after");
    assert_eq!((before.decision, after.decision), (Clear, Block));
    assert_eq!(before.sealed, after.sealed);
    assert_eq!(before.forecast, after.forecast);
    assert_eq!(step(&before, "independent"), step(&after, "independent"));
    assert_eq!(step(&after, "dependent").paused_by, ["pilot"]);
    assert!(!before.timeline.iter().any(|e| e.id == "pilot-failure"));
    let arrival = after
        .timeline
        .iter()
        .find(|e| e.id == "pilot-failure")
        .unwrap();
    assert_eq!((arrival.at, arrival.received_at), (16, Some(90)));
    let mut earlier = example("delayed-receipt-after").unwrap();
    earlier.as_of = 89;
    assert_eq!(check(&earlier), before);
    earlier.receipts.retain(|r| r.id != "pilot-failure");
    assert_eq!(check(&earlier), before);
}

#[test]
fn duplicate_delivery_clock_does_not_change_event_content_or_earliest_arrival() {
    let mut i = example("baseline").unwrap();
    let original = pilot_receipt(&mut i).clone();
    let mut copy = original.clone();
    copy.received_at = Some(83);
    let mut changed = copy.clone();
    changed.received_at = Some(88);
    changed.evidence = "changed".into();
    assert_eq!(original.content().unwrap(), copy.content().unwrap());
    assert_ne!(original.content().unwrap(), changed.content().unwrap());
    i.as_of = 82;
    let expected = check(&i);
    i.receipts.push(changed);
    i.receipts.push(copy);
    i.receipts.reverse();
    assert_eq!(check(&i), expected);
    i.as_of = 83;
    let repeated = check(&i);
    assert_eq!(repeated.receipts, expected.receipts);
    assert_eq!(repeated.timeline, expected.timeline);
    assert_eq!(repeated.steps, expected.steps);
    assert_eq!(repeated.duplicates, ["pilot-install"]);
    assert!(repeated.conflicts.is_empty());
    assert_eq!(repeated.repeat_deliveries.len(), 1);
    let d = &repeated.repeat_deliveries[0];
    assert_eq!(
        (d.at, d.received_at, d.content.clone()),
        (12, 83, original.content().unwrap())
    );
    i.as_of = 88;
    assert_eq!(check(&i).conflicts, ["pilot-install"]);
    assert_eq!(pilot(&check(&i)).decision, Hold);
}

#[test]
fn future_records_do_not_leak_scope_payload_proof_or_owner_identity() {
    let mut i = example("fenced-recovery").unwrap();
    i.as_of = 72;
    let expected = check(&i);
    let mut hidden = checkpoint(&mut i, Phase::Recovery).clone();
    hidden.received_at = Some(73);
    hidden.step = "independent".into();
    hidden.sample.checks.clear();
    i.checkpoints.push(hidden);
    let mut future = i.barriers[0].clone();
    future.received_at = Some(74);
    future.enforced = false;
    i.barriers.push(future);
    let mut h = pilot_history(&mut i).clone();
    h.received_at = Some(75);
    h.complete = false;
    i.histories.push(h);
    let mut r = pilot_receipt(&mut i).clone();
    r.received_at = Some(76);
    r.actor = "wrong".into();
    i.receipts.push(r);
    assert_eq!(check(&i), expected);
    i.as_of = 73;
    assert!(evaluate(&i).is_err());
    let mut i = example("baseline").unwrap();
    i.as_of = 77;
    let cp = checkpoint(&mut i, Phase::Candidate);
    cp.acceptance.as_mut().unwrap().received_at = Some(78);
    let old = check(&i);
    let p = &pilot(&old).checkpoints[1];
    assert_eq!((p.measured, p.accepted), (Clear, Hold));
    assert!(p.owner_record.is_none());
    assert!(
        !old.timeline
            .iter()
            .any(|e| e.id == "pilot-after" && matches!(e.kind, EventKind::Owner(_)))
    );
    i.as_of = 78;
    let latest = check(&i);
    assert_eq!(pilot(&latest).decision_at, Some(78));
    assert_eq!(step(&latest, "dependent").paused_by, ["pilot"]);
    assert_eq!(p.result, pilot(&latest).checkpoints[1].result);
}

#[test]
fn delayed_confirmation_cannot_retroactively_authorize_a_dependent_wave() {
    for n in 0..3 {
        let mut i = example("baseline").unwrap();
        match n {
            0 => pilot_receipt(&mut i).received_at = Some(80),
            1 => pilot_history(&mut i).received_at = Some(80),
            _ => checkpoint(&mut i, Phase::Candidate).received_at = Some(80),
        }
        i.as_of = 79;
        assert_eq!(pilot(&check(&i)).decision, Hold);
        i.as_of = 80;
        let r = check(&i);
        assert_eq!(
            (pilot(&r).decision, pilot(&r).decision_at),
            (Clear, Some(80))
        );
        assert_eq!(step(&r, "dependent").paused_by, ["pilot"]);
        assert_eq!(step(&r, "independent").decision, Clear);
    }
    let mut i = example("baseline").unwrap();
    checkpoint(&mut i, Phase::Before).received_at = Some(15);
    assert_eq!(pilot(&check(&i)).decision, Hold);
}

#[test]
fn late_history_cannot_erase_pending_work_and_a_delayed_fence_needs_post_fence_evidence() {
    let mut i = example("baseline").unwrap();
    let mut h = pilot_history(&mut i).clone();
    h.id = "queue-disclosure".into();
    h.at = 12;
    h.received_at = Some(92);
    h.complete = false;
    h.operations.push(Operation {
        id: "pending".into(),
        terminal: Hold,
        children_settled: Hold,
    });
    i.histories.push(h);
    i.as_of = 91;
    assert_eq!(check(&i).decision, Clear);
    i.as_of = 92;
    let r = check(&i);
    assert_eq!(pilot(&r).decision, Hold);
    assert!(pilot(&r).remaining.contains(&"pending".to_owned()));
    let mut i = example("fenced-recovery").unwrap();
    i.barriers[0].received_at = Some(70);
    i.as_of = 69;
    assert_eq!(recovered(&check(&i)).sustained, Hold);
    i.as_of = 70;
    assert_eq!(recovered(&check(&i)).sustained, Clear);
    i.barriers[0].at = 26;
    assert_eq!(recovered(&check(&i)).sustained, Hold);
}

#[test]
fn independent_service_window_and_delivery_must_both_be_valid() {
    let mut i = example("baseline").unwrap();
    let cp = checkpoint(&mut i, Phase::Candidate);
    cp.sample.service_window = Some([23, 27]);
    cp.acceptance.as_mut().unwrap().at = 28;
    reseal(&mut i);
    let r = check(&i);
    assert_eq!(r.decision, Clear);
    let p = &pilot(&r).checkpoints[1];
    assert_eq!(p.installation_window, Some([14, 19]));
    assert_eq!(p.service_window, Some([23, 27]));
    assert_eq!(p.received_at, Some(27));
    i.as_of = 26;
    assert_eq!(pilot(&check(&i)).checkpoints.len(), 1);
    i.as_of = 27;
    let r = check(&i);
    assert_eq!((pilot(&r).measured, pilot(&r).accepted), (Clear, Hold));
    i.as_of = 100;
    checkpoint(&mut i, Phase::Candidate).received_at = Some(26);
    assert!(evaluate(&i).is_err());
    checkpoint(&mut i, Phase::Candidate).received_at = Some(28);
    i.forecast
        .steps
        .iter_mut()
        .find(|s| s.id == "pilot")
        .unwrap()
        .max_age = 80;
    reseal(&mut i);
    assert_eq!(pilot(&check(&i)).decision, Hold, "installed state aged out");
    let cp = checkpoint(&mut i, Phase::Candidate);
    cp.sample.from = 23;
    cp.sample.through = 27;
    cp.sample.service_window = Some([14, 19]);
    reseal(&mut i);
    assert_eq!(pilot(&check(&i)).decision, Hold, "transaction aged out");
}

#[test]
fn sustained_restoration_uses_the_common_verified_interval() {
    let mut i = example("fenced-recovery").unwrap();
    let cp = checkpoint(&mut i, Phase::Recovery);
    cp.sample.through = 32;
    cp.sample.service_window = Some([27, 35]);
    cp.received_at = Some(40);
    cp.acceptance.as_mut().unwrap().at = 36;
    reseal(&mut i);
    let r = check(&i);
    assert_eq!(
        (recovered(&r).sustained, recovered(&r).interval),
        (Clear, [27, 32])
    );
    for window in [[14, 19], [23, 29], [28, 35], [33, 35]] {
        checkpoint(&mut i, Phase::Recovery).sample.service_window = Some(window);
        reseal(&mut i);
        let r = check(&i);
        assert_eq!(recovered(&r).sustained, Hold, "{window:?}");
        if window[0] <= 24 {
            assert_eq!(recovered(&r).service, Hold);
        }
    }
}

#[test]
fn impossible_and_future_clocks_are_checked_on_admission() {
    for n in 0..5 {
        let mut i = example("fenced-recovery").unwrap();
        match n {
            0 => pilot_receipt(&mut i).received_at = Some(11),
            1 => pilot_history(&mut i).received_at = Some(22),
            2 => i.barriers[0].received_at = Some(23),
            3 => checkpoint(&mut i, Phase::Recovery).received_at = Some(29),
            _ => {
                checkpoint(&mut i, Phase::Recovery)
                    .acceptance
                    .as_mut()
                    .unwrap()
                    .received_at = Some(30)
            }
        }
        assert!(evaluate(&i).is_err(), "{n}");
    }
    let mut i = example("baseline").unwrap();
    let mut future = pilot_receipt(&mut i).clone();
    future.at = 150;
    future.received_at = Some(120);
    let expected = check(&i);
    i.receipts.push(future);
    assert_eq!(check(&i), expected);
    i.as_of = 151;
    assert!(evaluate(&i).is_err());
}

#[test]
fn all_public_cases_replay_identically_with_future_records_removed() {
    for name in CASES {
        let mut source = example(name).unwrap();
        for cut in [
            2, 11, 12, 16, 19, 20, 23, 24, 29, 30, 31, 39, 40, 70, 89, 90, 100,
        ] {
            source.as_of = cut;
            let mut prefix = source.clone();
            prefix
                .receipts
                .retain(|r| r.received_at.unwrap_or(r.at) <= cut);
            prefix
                .check_receipts
                .retain(|r| r.received_at.unwrap_or(r.at) <= cut);
            prefix
                .histories
                .retain(|h| h.received_at.unwrap_or(h.at) <= cut);
            prefix
                .barriers
                .retain(|b| b.received_at.unwrap_or(b.at) <= cut);
            prefix
                .checkpoints
                .retain(|c| c.received_at.unwrap_or(c.sample.end()) <= cut);
            for cp in &mut prefix.checkpoints {
                if cp
                    .acceptance
                    .as_ref()
                    .is_some_and(|o| o.received_at.unwrap_or(o.at) > cut)
                {
                    cp.acceptance = None;
                }
            }
            assert_eq!(check(&source), check(&prefix), "{name} at {cut}");
        }
    }
}

#[test]
fn legacy_wire_shape_and_owner_binding_do_not_depend_on_delivery() {
    let mut i = example("baseline").unwrap();
    let encoded = serde_json::to_string(&i).unwrap();
    assert!(!encoded.contains("received_at"));
    assert!(!encoded.contains("service_window"));
    assert!(!encoded.contains("check_receipt"));
    let initial = check(&i);
    let cp = checkpoint(&mut i, Phase::Candidate);
    cp.received_at = Some(22);
    cp.acceptance.as_mut().unwrap().received_at = Some(23);
    let delayed = check(&i);
    assert_eq!(initial.sealed, delayed.sealed);
    assert_eq!(
        pilot(&initial).checkpoints[1].result,
        pilot(&delayed).checkpoints[1].result
    );
    assert_eq!(pilot(&delayed).accepted, Clear);
    checkpoint(&mut i, Phase::Candidate).sample.service_window = Some([15, 19]);
    let changed = check(&i);
    assert_ne!(
        pilot(&initial).checkpoints[1].result,
        pilot(&changed).checkpoints[1].result
    );
    assert_eq!(pilot(&changed).accepted, Hold);
}

fn delayed_settlement() -> Input {
    let mut i = example("baseline").unwrap();
    let r = pilot_receipt(&mut i);
    r.issued_at = 3;
    r.at = 4;
    let cp = checkpoint(&mut i, Phase::Before);
    cp.sample.from = 2;
    cp.sample.through = 2;
    let cp = checkpoint(&mut i, Phase::Candidate);
    cp.sample.from = 8;
    cp.sample.through = 9;
    cp.acceptance.as_mut().unwrap().at = 10;
    let mut prior = pilot_history(&mut i).clone();
    pilot_history(&mut i).at = 7;
    prior.id = "open-child".into();
    prior.at = 5;
    prior.operations.push(Operation {
        id: "X".into(),
        terminal: Hold,
        children_settled: Hold,
    });
    i.histories.push(prior.clone());
    prior.id = "settled-child".into();
    prior.at = 6;
    prior.received_at = Some(20);
    prior.operations[1].terminal = Clear;
    prior.operations[1].children_settled = Clear;
    i.histories.push(prior);
    let r = i
        .receipts
        .iter_mut()
        .find(|r| r.step == "dependent")
        .unwrap();
    r.issued_at = 11;
    r.at = 12;
    i.histories
        .iter_mut()
        .find(|h| h.step == "dependent")
        .unwrap()
        .at = 13;
    let b = i
        .checkpoints
        .iter_mut()
        .find(|cp| cp.id == "dependent-before")
        .unwrap();
    b.sample.from = 10;
    b.sample.through = 10;
    let after = i
        .checkpoints
        .iter_mut()
        .find(|cp| cp.id == "dependent-after")
        .unwrap();
    after.sample.from = 14;
    after.sample.through = 16;
    after.acceptance.as_mut().unwrap().at = 17;
    i.as_of = 20;
    reseal(&mut i);
    i
}

#[test]
fn settlement_of_omitted_work_cannot_backdate_continuation() {
    let mut i = delayed_settlement();
    i.as_of = 15;
    assert_eq!(pilot(&check(&i)).decision, Hold);
    i.as_of = 20;
    let no_issue_time = check(&i);
    assert_eq!(pilot(&no_issue_time).checkpoints[1].effects.bounded, Clear);
    assert_eq!(pilot(&no_issue_time).decision_at, None);
    i.histories.push(empty_history(&i, "pilot", 2));
    let r = check(&i);
    assert_eq!(pilot(&r).decision_at, Some(20));
    assert_eq!(step(&r, "dependent").paused_by, ["pilot"]);
    assert!(
        r.findings
            .iter()
            .any(|f| f.witnesses.contains(&"settled-child".to_owned()))
    );
    i.forecast
        .steps
        .iter_mut()
        .find(|s| s.id == "pilot")
        .unwrap()
        .deadline = 18;
    reseal(&mut i);
    let r = check(&i);
    assert_eq!(pilot(&r).decision, Hold);
    assert_eq!(pilot(&r).decision_at, None);
    // A demonstrably independent, already-delivered settlement is sufficient.
    i.histories
        .iter_mut()
        .find(|h| h.id == "pilot-history")
        .unwrap()
        .operations
        .push(Operation {
            id: "X".into(),
            terminal: Clear,
            children_settled: Clear,
        });
    let r = check(&i);
    assert_eq!(pilot(&r).decision_at, Some(10));
    assert_eq!(step(&r, "dependent").decision, Clear);
}

#[test]
fn overlapping_failed_check_blocks_the_whole_sustained_interval() {
    let mut i = example("fenced-recovery").unwrap();
    let cp = checkpoint(&mut i, Phase::Recovery);
    cp.sample.through = 40;
    cp.acceptance.as_mut().unwrap().at = 41;
    let mut failed = cp.clone();
    failed.id = "brief-failure".into();
    failed.sample.from = 26;
    failed.sample.through = 30;
    failed.sample.checks[0].service = Block;
    failed.acceptance = None;
    failed.received_at = Some(50);
    i.checkpoints.push(failed);
    reseal(&mut i);
    i.as_of = 49;
    assert_eq!(recovered(&check(&i)).sustained, Clear);
    i.as_of = 50;
    let r = check(&i);
    assert_eq!(recovered(&r).sustained, Block);
    assert!(recovered(&r).reopened_by.contains(&"brief-failure".into()));
    assert_eq!(pilot(&r).checkpoints.last().unwrap().sustained, Some(Block));
    let cp = i
        .checkpoints
        .iter_mut()
        .find(|c| c.id == "pilot-restored")
        .unwrap();
    cp.sample.from = 30;
    reseal(&mut i);
    assert_eq!(
        recovered(&check(&i)).sustained,
        Block,
        "closed intervals share the last failing tick"
    );
    i.checkpoints
        .iter_mut()
        .find(|c| c.id == "pilot-restored")
        .unwrap()
        .sample
        .from = 31;
    reseal(&mut i);
    let r = check(&i);
    assert_eq!(recovered(&r).sustained, Clear);
    assert_eq!(pilot(&r).decision, Block, "retain the historical failure");
}

#[test]
fn every_required_settlement_contributes_to_the_evidence_clock() {
    let mut i = delayed_settlement();
    i.histories
        .iter_mut()
        .find(|h| h.id == "open-child")
        .unwrap()
        .operations
        .push(Operation {
            id: "Y".into(),
            terminal: Hold,
            children_settled: Hold,
        });
    let settle_x = i
        .histories
        .iter_mut()
        .find(|h| h.id == "settled-child")
        .unwrap();
    let mut settle_y = settle_x.clone();
    settle_y.id = "settled-Y".into();
    settle_y.at = 7;
    settle_y.received_at = Some(25);
    settle_y.operations = vec![Operation {
        id: "Y".into(),
        terminal: Clear,
        children_settled: Clear,
    }];
    i.histories.push(settle_y);
    i.histories
        .iter_mut()
        .find(|h| h.id == "pilot-history")
        .unwrap()
        .at = 8;
    let cp = checkpoint(&mut i, Phase::Candidate);
    cp.sample.from = 9;
    reseal(&mut i);
    assert_eq!(pilot(&check(&i)).decision, Hold);
    i.as_of = 25;
    let no_issue_time = check(&i);
    assert_eq!(pilot(&no_issue_time).checkpoints[1].effects.bounded, Clear);
    assert_eq!(pilot(&no_issue_time).decision_at, None);
    i.histories.push(empty_history(&i, "pilot", 2));
    let r = check(&i);
    assert_eq!(pilot(&r).decision_at, Some(25));
    let evidence = &r
        .findings
        .iter()
        .find(|f| f.stage == "settlement")
        .unwrap()
        .witnesses;
    for id in ["pilot-history", "settled-child", "settled-Y"] {
        assert!(evidence.iter().any(|e| e == id));
    }
}

#[test]
fn overlapping_peer_evidence_cannot_hide_behind_its_own_phase() {
    let mut i = example("accepted-rollback").unwrap();
    let begin = checkpoint(&mut i, Phase::Recovery).sample.from;
    let mut other = checkpoint(&mut i, Phase::Recovery).clone();
    other.id = "old-revision-observed".into();
    other.phase = Phase::Candidate;
    other.sample.from = begin;
    other.sample.through = begin + 1;
    other.acceptance = None;
    for install in &mut other.sample.installations {
        install.revision = "v2".into();
    }
    i.checkpoints.push(other);
    reseal(&mut i);
    let r = check(&i);
    let cp = pilot(&r)
        .checkpoints
        .iter()
        .find(|c| c.id == "old-revision-observed")
        .unwrap();
    assert_eq!(cp.installed, Clear);
    assert_eq!(recovered(&r).sustained, Block);
    assert!(
        recovered(&r)
            .reopened_by
            .contains(&"old-revision-observed".to_string())
    );
    i.checkpoints
        .iter_mut()
        .find(|c| c.id == "old-revision-observed")
        .unwrap()
        .sample
        .installation_observer = "unrelated".into();
    reseal(&mut i);
    assert_eq!(recovered(&check(&i)).sustained, Clear);
    // With installation evidence excluded, a matching candidate path is
    // nevertheless a contradictory recovered transaction in the same interval.
    let other = i
        .checkpoints
        .iter_mut()
        .find(|c| c.id == "old-revision-observed")
        .unwrap();
    for check in &mut other.sample.checks {
        check.path_reference = Some("pilot-v2".into());
    }
    reseal(&mut i);
    let r = check(&i);
    assert_eq!(
        pilot(&r)
            .checkpoints
            .iter()
            .find(|c| c.id == "old-revision-observed")
            .unwrap()
            .path,
        Clear
    );
    assert_eq!(recovered(&r).sustained, Block);
    i.checkpoints
        .iter_mut()
        .find(|c| c.id == "old-revision-observed")
        .unwrap()
        .sample
        .service_observer = "unrelated".into();
    reseal(&mut i);
    assert_eq!(recovered(&check(&i)).sustained, Clear);
}

#[test]
fn overlapping_installation_does_not_reschedule_a_failed_transaction() {
    let mut i = example("fenced-recovery").unwrap();
    let cp = checkpoint(&mut i, Phase::Recovery);
    cp.sample.from = 30;
    cp.sample.through = 45;
    cp.acceptance.as_mut().unwrap().at = 46;
    let mut failed = cp.clone();
    failed.id = "failed-transaction".into();
    failed.sample.from = 28;
    failed.sample.through = 34;
    failed.sample.service_window = Some([25, 27]);
    failed.sample.checks[0].service = Block;
    failed.acceptance = None;
    i.checkpoints.push(failed);
    reseal(&mut i);
    let r = check(&i);
    assert_eq!(recovered(&r).sustained, Clear);
    assert_eq!(pilot(&r).decision, Block);
    i.checkpoints
        .iter_mut()
        .find(|c| c.id == "failed-transaction")
        .unwrap()
        .sample
        .service_window = Some([31, 32]);
    reseal(&mut i);
    assert_eq!(recovered(&check(&i)).sustained, Block);
}

#[test]
fn late_effect_preserves_the_earlier_workload_failure_at_its_own_ticks() {
    let mut i = example("baseline").unwrap();
    let baseline = &mut checkpoint(&mut i, Phase::Before).sample;
    baseline.from = 5;
    baseline.through = 5;
    let r = pilot_receipt(&mut i);
    r.issued_at = 7;
    r.at = 8;
    let mut late = r.clone();
    late.id = "separate-effect".into();
    late.outcome = Outcome::EffectObserved;
    late.at = 13;
    late.received_at = Some(23);
    i.receipts.push(late);
    pilot_history(&mut i).at = 9;
    let cp = checkpoint(&mut i, Phase::Candidate);
    cp.sample.service_window = Some([10, 11]);
    cp.sample.checks[0].service = Block;
    cp.sample.through = 15;
    cp.acceptance.as_mut().unwrap().at = 16;
    reseal(&mut i);
    for (cut, usable, last) in [(22, true, 8), (23, false, 13)] {
        i.as_of = cut;
        let r = check(&i);
        let p = &pilot(&r).checkpoints[1];
        assert_eq!((p.service_usable, p.last_effect_at), (usable, Some(last)));
        assert_eq!(p.service_window, Some([10, 11]));
        assert_eq!(p.installation_window, Some([14, 15]));
        assert_eq!((p.installed, p.service, p.measured), (Clear, Block, Block));
        assert_eq!(p.checks[0].comparison.as_ref().unwrap().observed, Block);
        assert_eq!(pilot(&r).decision, Block);
        assert!(
            r.findings
                .iter()
                .any(|f| f.stage == "failure" && f.witnesses.contains(&p.id))
        );
    }
    checkpoint(&mut i, Phase::Candidate).sample.checks[0].service = Clear;
    reseal(&mut i);
    let r = check(&i);
    assert_eq!(
        (pilot(&r).checkpoints[1].service, pilot(&r).decision),
        (Hold, Hold)
    );
}

#[test]
fn a_spanning_failure_disproves_recovery_only_where_its_service_window_touches() {
    let mut i = example("fenced-recovery").unwrap();
    let mut failed = checkpoint(&mut i, Phase::Recovery).clone();
    failed.id = "crossing".into();
    failed.sample.from = 23;
    failed.sample.through = 24;
    failed.sample.service_window = Some([21, 25]);
    failed.sample.checks[0].service = Block;
    failed.acceptance = None;
    failed.received_at = Some(32);
    i.checkpoints.push(failed);
    i.as_of = 31;
    assert_eq!(recovered(&check(&i)).sustained, Clear);
    i.as_of = 32;
    let r = check(&i);
    assert_eq!(recovered(&r).sustained, Block);
    assert_eq!(recovered(&r).reopened_by, ["crossing"]);
    assert_eq!(pilot(&r).decision, Block);
    let mut disjoint = i.clone();
    disjoint
        .checkpoints
        .last_mut()
        .unwrap()
        .sample
        .service_window = Some([21, 24]);
    let r = check(&disjoint);
    assert_eq!(
        (recovered(&r).sustained, pilot(&r).decision),
        (Clear, Block)
    );
    for mismatch in 0..3 {
        let mut other = i.clone();
        let bad = other.checkpoints.last_mut().unwrap();
        match mismatch {
            0 => bad.scope.epoch += 1,
            1 => bad.sample.service_observer = "wrong-reader".into(),
            _ => bad.sample.checks[0].transaction = Some("wrong-transaction".into()),
        }
        let r = check(&other);
        assert_eq!((recovered(&r).sustained, pilot(&r).decision), (Clear, Hold));
    }
}

#[test]
fn stale_proposal_retains_owner_records_without_authorizing_any_step() {
    let mut i = example("fenced-recovery").unwrap();
    let original = check(&i);
    let external = evaluate_bound(&i, "different-review").unwrap();
    i.forecast.revision = "changed-proposal".into();
    for r in [external, check(&i)] {
        assert_eq!((r.binding, r.decision), (Block, Block));
        assert_eq!(r.timeline, original.timeline);
        for s in &r.steps {
            assert_eq!((s.measured, s.accepted, s.decision_at), (Clear, Hold, None));
            let p = s.checkpoints.last().unwrap();
            let old = step(&original, &s.id).checkpoints.last().unwrap();
            assert_eq!(p.owner_record, old.owner_record);
            assert_eq!(p.accepted, Hold);
        }
        assert_eq!(pilot(&r).checkpoints.last().unwrap().sustained, Some(Hold));
        assert_eq!(recovered(&r).sustained, Hold);
    }
}

#[test]
fn first_sighting_after_acceptance_does_not_date_the_issue() {
    let mut i = example("baseline").unwrap();
    let cp = checkpoint(&mut i, Phase::Candidate);
    cp.sample.through = 16;
    cp.acceptance.as_mut().unwrap().at = 17;
    let b = i
        .checkpoints
        .iter_mut()
        .find(|cp| cp.id == "dependent-before")
        .unwrap();
    b.sample.from = 15;
    b.sample.through = 16;
    let mut sighting = empty_history(&i, "dependent", 20);
    sighting.id = "settled-without-issue".into();
    sighting.operations.push(Operation {
        id: "unreceipted".into(),
        terminal: Clear,
        children_settled: Clear,
    });
    i.histories.push(sighting);
    reseal(&mut i);
    let r = check(&i);
    let dep = step(&r, "dependent");
    assert_eq!(pilot(&r).decision_at, Some(17));
    assert_eq!(dep.paused_by, ["pilot"]);
    assert_eq!((dep.decision, dep.decision_at), (Hold, None));
    assert_eq!((dep.measured, dep.accepted), (Clear, Clear));
    assert_eq!(dep.checkpoints[1].effects.bounded, Clear);
    assert!(dep.remaining.is_empty());
    assert!(
        r.findings
            .iter()
            .any(|f| f.subject == "dependent" && f.stage == "before")
    );
    assert_eq!(step(&r, "independent").decision, Clear);
    i.histories.push(empty_history(&i, "dependent", 16));
    let r = check(&i);
    assert_eq!(step(&r, "dependent").paused_by, ["pilot"]);
    assert!(
        !r.findings
            .iter()
            .any(|f| f.subject == "dependent" && f.stage == "before")
    );
    let h = i.histories.last_mut().unwrap();
    h.at = 17;
    h.received_at = Some(72);
    i.as_of = 71;
    assert_eq!(step(&check(&i), "dependent").decision, Hold);
    i.as_of = 72;
    let r = check(&i);
    assert_eq!(step(&r, "dependent").decision_at, Some(72));
    for mismatch in 0..4 {
        let mut other = i.clone();
        let h = other.histories.last_mut().unwrap();
        match mismatch {
            0 => h.complete = false,
            1 => h.observer = "other".into(),
            2 => h.scope.epoch += 1,
            _ => {
                let mut tied = h.clone();
                tied.id = "conflicting".into();
                tied.complete = false;
                other.histories.push(tied);
            }
        }
        assert_eq!(step(&check(&other), "dependent").decision, Hold);
    }
    i.histories.pop();
    for issued_at in [17, 18, 21] {
        let mut other = i.clone();
        let mut receipt = other
            .receipts
            .iter()
            .find(|r| r.step == "dependent")
            .unwrap()
            .clone();
        receipt.id = "explicit".into();
        receipt.action = Action::Compensate;
        receipt.operation = "unreceipted".into();
        receipt.issued_at = issued_at;
        receipt.at = issued_at;
        other.receipts.push(receipt);
        other
            .histories
            .iter_mut()
            .find(|h| h.id == "dependent-history")
            .unwrap()
            .operations
            .push(Operation {
                id: "unreceipted".into(),
                terminal: Clear,
                children_settled: Clear,
            });
        let r = check(&other);
        assert_eq!(step(&r, "dependent").decision, required(issued_at == 18));
    }
}

#[test]
fn an_omission_of_known_work_cannot_certify_absence_of_other_work() {
    let mut i = example("baseline").unwrap();
    let prior = empty_history(&i, "pilot", 12);
    let h = pilot_history(&mut i);
    let original = h.operations[0].clone();
    h.operations.push(Operation {
        id: "new-work".into(),
        terminal: Clear,
        children_settled: Clear,
    });
    i.histories.push(prior);
    assert_eq!(pilot(&check(&i)).decision, Hold);
    i.histories.last_mut().unwrap().operations.push(original);
    assert_eq!(pilot(&check(&i)).decision, Clear);
    i.histories.reverse();
    assert_eq!(pilot(&check(&i)).decision, Clear);
}

#[test]
fn late_retry_does_not_clear_a_completed_roots_failed_check() {
    let mut i = example("check-clean").unwrap();
    workflow_check(&mut i, Phase::Candidate).outcome = Block;
    let mut retry = pilot_receipt(&mut i).clone();
    retry.operation = "next-operation".into();
    retry.id = "next-receipt".into();
    retry.attempt = 2;
    retry.issued_at = 13;
    retry.at = 14;
    retry.received_at = Some(91);
    retry.outcome = Outcome::Queued;
    i.receipts.push(retry);
    for cut in [90, 91] {
        i.as_of = cut;
        let result = check(&i);
        let p = pilot(&result);
        let cp = p
            .checkpoints
            .iter()
            .find(|c| c.phase == Phase::Candidate)
            .unwrap();
        assert_eq!(p.decision, Block);
        assert_eq!(cp.check_receipt, Some(Block));
        assert_eq!(cp.failed_workflow_checks[0].id, "pilot-after-check");
        assert_eq!(step(&result, "independent").decision, Clear);
    }
}
#[test]
fn confirmed_failed_workflow_check_invalidates_only_overlapping_recovery() {
    let mut i = example("fenced-recovery").unwrap();
    let step = i
        .forecast
        .steps
        .iter_mut()
        .find(|s| s.id == "pilot")
        .unwrap();
    step.known_incident = true;
    let mut early = checkpoint(&mut i, Phase::Recovery).clone();
    early.id = "first-recovery".into();
    early.sample.from = 25;
    early.sample.through = 30;
    early.acceptance = None;
    let bound = CheckReceipt {
        id: "early-transaction-failed".into(),
        step: early.step.clone(),
        scope: early.scope.clone(),
        checkpoint: early.id.clone(),
        phase: Phase::Recovery,
        operation: early.operation.clone(),
        observer: early.sample.service_observer.clone(),
        result: String::new(),
        outcome: Block,
        at: 31,
        received_at: Some(45),
    };
    let later = checkpoint(&mut i, Phase::Recovery);
    later.sample.from = 30;
    later.sample.through = 40;
    later.acceptance.as_mut().unwrap().at = 41;
    i.checkpoints.push(early);
    i.check_receipts.push(bound);
    reseal(&mut i);
    i.as_of = 44;
    assert_eq!(recovered(&check(&i)).sustained, Clear);
    i.as_of = 45;
    let r = check(&i);
    assert_eq!(recovered(&r).sustained, Block);
    assert_eq!(recovered(&r).incident, Some(Incident::Open));
    assert!(
        recovered(&r)
            .reopened_by
            .iter()
            .any(|x| x == "early-transaction-failed")
    );
    i.checkpoints
        .iter_mut()
        .find(|c| c.id == "pilot-restored")
        .unwrap()
        .sample
        .from = 31;
    reseal(&mut i);
    let r = check(&i);
    assert_eq!(recovered(&r).sustained, Clear);
    assert_eq!(
        pilot(&r).decision,
        Block,
        "earlier failed check remains recorded"
    );
}
#[test]
fn shorter_rollback_sample_contradicting_current_installation_pauses_the_candidate() {
    let mut i = example("baseline").unwrap();
    let c = checkpoint(&mut i, Phase::Candidate);
    c.sample.from = 30;
    c.sample.through = 40;
    c.acceptance.as_mut().unwrap().at = 41;
    c.operation = Some("retry".into());
    let mut old = c.clone();
    old.phase = Phase::Recovery;
    old.id = "older-installation".into();
    old.operation = Some("rollback".into());
    old.acceptance = None;
    old.sample.through = 35;
    old.received_at = Some(42);
    for p in &mut old.sample.installations {
        p.revision = "v1".into();
    }
    for t in &mut old.sample.checks {
        t.path_reference = Some("pilot-v1".into());
    }
    i.checkpoints.push(old);
    let mut comp = pilot_receipt(&mut i).clone();
    comp.id = "rollback-receipt".into();
    comp.operation = "rollback".into();
    comp.action = Action::Compensate;
    comp.issued_at = 18;
    comp.at = 19;
    let mut retry = pilot_receipt(&mut i).clone();
    retry.id = "retry-receipt".into();
    retry.operation = "retry".into();
    retry.attempt = 2;
    retry.issued_at = 21;
    retry.at = 22;
    i.receipts.extend([comp, retry]);
    let history = pilot_history(&mut i);
    history.at = 24;
    for id in ["rollback", "retry"] {
        history.operations.push(Operation {
            id: id.into(),
            terminal: Clear,
            children_settled: Clear,
        });
    }
    reseal(&mut i);
    i.as_of = 41;
    assert_eq!(pilot(&check(&i)).decision, Clear);
    i.as_of = 42;
    let r = check(&i);
    let p = pilot(&r);
    assert_eq!(p.decision, Hold);
    assert!(p.remaining.iter().any(|k| k == "older-installation"));
    assert!(p.decision_at.is_none());
    let old = i
        .checkpoints
        .iter_mut()
        .find(|c| c.id == "older-installation")
        .unwrap();
    old.sample.from = 25;
    old.sample.through = 29;
    reseal(&mut i);
    assert_eq!(pilot(&check(&i)).decision, Clear);
}

fn workflow_check(input: &mut Input, phase: Phase) -> &mut CheckReceipt {
    input
        .check_receipts
        .iter_mut()
        .find(|r| r.phase == phase && r.step == "pilot")
        .unwrap()
}

#[test]
fn workflow_precheck_failure_survives_a_completed_job_a_postcheck_and_a_new_baseline() {
    let mut input = example("check-before-failed").unwrap();
    let report = check(&input);
    let step_result = pilot(&report);
    assert_eq!(
        (
            step_result.reported,
            step_result.measured,
            step_result.accepted
        ),
        (Clear, Clear, Clear)
    );
    assert_eq!(step_result.checkpoints[0].check_receipt, Some(Block));
    assert_eq!(
        step_result.checkpoints[0].check_receipt_ids,
        ["pilot-before-check"]
    );
    assert_eq!(step_result.checkpoints[1].check_receipt, Some(Clear));
    assert_eq!(step_result.decision, Block);
    assert_eq!(step_result.decision_at, None);
    assert_eq!(step(&report, "dependent").paused_by, ["pilot"]);
    assert_eq!(step(&report, "independent").decision, Clear);

    // Move the failure to an older baseline. Both a distinct pass on that
    // measurement and a later successful baseline must preserve its identity.
    let mut later = checkpoint(&mut input, Phase::Before).clone();
    later.id = "second-before".into();
    let original = checkpoint(&mut input, Phase::Before);
    original.sample.from = 8;
    original.sample.through = 8;
    let failure = workflow_check(&mut input, Phase::Before);
    failure.at = 8;
    let mut next = failure.clone();
    next.id = "another-check".into();
    next.outcome = Clear;
    next.at = 9;
    input.check_receipts.push(next.clone());
    next.id = "later-check".into();
    next.checkpoint.clone_from(&later.id);
    next.at = 10;
    input.check_receipts.push(next);
    input.checkpoints.push(later);
    reseal(&mut input);
    let report = check(&input);
    assert_eq!(pilot(&report).decision, Block);
    assert_eq!(pilot(&report).checkpoints[1].check_receipt, Some(Clear));
    let failure = report
        .findings
        .iter()
        .find(|f| f.stage == "failure")
        .unwrap();
    assert_eq!(failure.witnesses, ["pilot-before", "pilot-before-check"]);
}

#[test]
fn workflow_policy_is_sealed_and_every_requested_measurement_needs_its_own_receipt() {
    let mut input = example("baseline").unwrap();
    input
        .forecast
        .steps
        .iter_mut()
        .find(|s| s.id == "pilot")
        .unwrap()
        .require_check_receipts = true;
    assert_eq!(check(&input).binding, Block);
    reseal(&mut input);
    let report = check(&input);
    assert_eq!(pilot(&report).decision, Hold);
    assert!(
        pilot(&report)
            .checkpoints
            .iter()
            .all(|cp| cp.check_receipt == Some(Hold))
    );
    for phase in [Phase::Before, Phase::Candidate] {
        let mut input = example("check-clean").unwrap();
        input.check_receipts.retain(|r| r.phase != phase);
        let report = check(&input);
        let p = pilot(&report);
        assert_eq!(
            (p.reported, p.accepted, p.measured, p.decision),
            (Clear, Clear, Clear, Hold)
        );
        let missing = p.checkpoints.iter().find(|p| p.phase == phase).unwrap();
        assert_eq!(missing.check_receipt, Some(Hold));
        assert!(missing.check_receipt_ids.is_empty());
    }
    let mut input = example("check-clean").unwrap();
    let mut older = checkpoint(&mut input, Phase::Before).clone();
    older.id = "earlier".into();
    older.sample.from = 8;
    older.sample.through = 8;
    input.checkpoints.push(older);
    assert_eq!(pilot(&check(&input)).decision, Hold);
}

#[test]
fn optional_check_receipts_are_retained_and_fail_closed_for_unverified_bindings() {
    let mut source = example("check-clean").unwrap();
    source
        .forecast
        .steps
        .iter_mut()
        .find(|s| s.id == "pilot")
        .unwrap()
        .require_check_receipts = false;
    source
        .check_receipts
        .retain(|r| r.phase == Phase::Candidate);
    reseal(&mut source);
    assert_eq!(check(&source).decision, Clear);
    workflow_check(&mut source, Phase::Candidate).outcome = Block;
    assert_eq!(check(&source).decision, Block);
    for error in 0..12 {
        let mut input = source.clone();
        let row = workflow_check(&mut input, Phase::Candidate);
        match error {
            0 => row.checkpoint = "unknown".into(),
            1 => row.scope.workflow = "different-job".into(),
            2 => row.scope.epoch += 1,
            3 => row.phase = Phase::Before,
            4 => row.operation = Some("different-root".into()),
            5 => row.observer = "workflow-actor".into(),
            6 => row.observer = "service-owner".into(),
            7 => row.result = "different-key".into(),
            8 => row.at -= 1,
            9 => row.outcome = Hold,
            10 => row.id = "pilot-install".into(),
            _ => pilot_receipt(&mut input).outcome = Outcome::Acknowledged,
        }
        let report = check(&input);
        assert_eq!(pilot(&report).decision, Hold, "{error}");
        assert_eq!(report.check_receipts, input.check_receipts);
        assert!(report.findings.iter().any(
            |f| f.stage == "check-receipt" && f.witnesses.contains(&input.check_receipts[0].id)
        ));
    }
}

#[test]
fn workflow_arrival_constrains_first_issue_and_the_dependent_decision_clock() {
    let mut input = example("check-late").unwrap();
    assert_eq!(
        pilot(&check(&input)).checkpoints[0].check_receipt,
        Some(Hold)
    );
    workflow_check(&mut input, Phase::Before).outcome = Block;
    assert_eq!(pilot(&check(&input)).decision, Block);
    let mut input = example("check-clean").unwrap();
    workflow_check(&mut input, Phase::Candidate).received_at = Some(61);
    input.as_of = 60;
    let pending = check(&input);
    assert_eq!(pilot(&pending).decision, Hold);
    assert_eq!(pending.check_receipts.len(), 1);
    input.as_of = 100;
    let report = check(&input);
    assert_eq!(pilot(&report).decision_at, Some(61));
    assert_eq!(step(&report, "dependent").paused_by, ["pilot"]);
    workflow_check(&mut input, Phase::Candidate).received_at = Some(60);
    assert_eq!(check(&input).decision, Clear);
    workflow_check(&mut input, Phase::Candidate).received_at = Some(121);
    input.as_of = 121;
    let report = check(&input);
    assert_eq!(pilot(&report).checkpoints[1].check_receipt, Some(Hold));
    assert_eq!(pilot(&report).decision_at, None);
}

#[test]
fn workflow_delivery_deduplicates_admitted_content_but_never_disputed_ids() {
    let clean = review("check-clean");
    let repeat = review("check-duplicate");
    assert_eq!(clean.steps, repeat.steps);
    assert_eq!(clean.timeline, repeat.timeline);
    assert_eq!(clean.check_receipts, repeat.check_receipts);
    assert_eq!(repeat.duplicates, ["pilot-before-check"]);
    assert_eq!(repeat.repeat_deliveries[0].received_at, 90);
    let mut input = example("check-conflict").unwrap();
    input.as_of = 89;
    let mut prefix = example("check-clean").unwrap();
    prefix.as_of = 89;
    assert_eq!(check(&input), check(&prefix));
    input.as_of = 90;
    let report = check(&input);
    assert_eq!(report.conflicts, ["pilot-before-check"]);
    assert_eq!(report.check_receipts.len(), 3);
    assert_eq!(pilot(&report).decision, Hold);
    assert_eq!(pilot(&report).checkpoints[0].check_receipt, Some(Hold));
    // A previously invisible malformed copy cannot contaminate the earlier cut.
    let mut hidden = input.check_receipts[0].clone();
    hidden.at = 92;
    hidden.received_at = Some(91);
    hidden.observer.clear();
    input.check_receipts.push(hidden);
    assert_eq!(check(&input), report);
    input.as_of = 92;
    assert!(evaluate(&input).is_err());
}

#[test]
fn synthetic_check_keys_preserve_issuer_outcome_and_absent_owner() {
    let mut input = example("check-before-failed").unwrap();
    let mut expected = workflow_check(&mut input, Phase::Before).clone();
    let before = checkpoint(&mut input, Phase::Before);
    before.sample.checks[0].latency_ms = Some(22);
    before.sample.checks.reverse();
    let keys = measurement_keys(&input).unwrap();
    assert_eq!(keys.len(), input.checkpoints.len());
    assert_ne!(keys["pilot-before"], expected.result);
    assert_eq!(pilot(&check(&input)).decision, Hold);
    reseal(&mut input);
    expected.result.clone_from(&keys["pilot-before"]);
    assert_eq!(workflow_check(&mut input, Phase::Before), &expected);
    assert!(checkpoint(&mut input, Phase::Before).acceptance.is_none());
    assert_eq!(pilot(&check(&input)).decision, Block);
    checkpoint(&mut input, Phase::Candidate).acceptance = None;
    let report = check(&input);
    let after = &pilot(&report).checkpoints[1];
    assert_eq!((after.check_receipt, after.accepted), (Some(Clear), Hold));
}

fn pilot_check(report: &Report, phase: Phase) -> CheckDiagnostic<'_> {
    report
        .check_diagnostics()
        .into_iter()
        .find(|d| d.step == "pilot" && d.expected_phase.unwrap_or(d.phase) == phase)
        .unwrap()
}

#[test]
fn check_details_preserve_replay_and_do_not_reveal_later_deliveries() {
    assert!(review("baseline").check_diagnostics().is_empty());
    for name in CASES {
        let report = review(name);
        let saved = serde_json::to_vec(&report).unwrap();
        let restored: Report = serde_json::from_slice(&saved).unwrap();
        let diagnostics = report.check_diagnostics();
        assert_eq!(diagnostics, restored.check_diagnostics(), "{name}");
        assert_eq!(saved, serde_json::to_vec(&report).unwrap());
        for s in &report.steps {
            for p in &s.checkpoints {
                let rows = diagnostics
                    .iter()
                    .filter(|d| d.step == s.id && d.checkpoint == p.id);
                let combined = rows.map(|d| d.verdict).reduce(|a, b| Verdict::all([a, b]));
                assert_eq!(combined, p.check_receipt, "{name} / {}", p.id);
            }
        }
    }
    let mut hidden = example("check-before-failed").unwrap();
    let row = workflow_check(&mut hidden, Phase::Before);
    row.received_at = Some(90);
    row.id = "withheld-check".into();
    hidden.as_of = 89;
    let before = check(&hidden);
    let missing = pilot_check(&before, Phase::Before);
    assert_eq!(
        (missing.status, missing.verdict),
        (CheckStatus::Missing, Hold)
    );
    assert_eq!(
        (missing.receipt_id, missing.received_at, missing.known_at),
        (None, None, None)
    );
    assert!(
        !serde_json::to_string(&before.check_diagnostics())
            .unwrap()
            .contains("withheld-check")
    );
    let mut absent = hidden.clone();
    absent.check_receipts.retain(|r| r.phase != Phase::Before);
    assert_eq!(before, check(&absent));
    hidden.as_of = 90;
    let after = check(&hidden);
    let failure = pilot_check(&after, Phase::Before);
    assert_eq!(
        (failure.status, failure.verdict),
        (CheckStatus::Failed, Block)
    );
    assert_eq!(failure.received_at, Some(90));
    assert!(matches!(
        failure.timing,
        Some(CheckTiming::AtOrAfterIssue { issued_by: 11, .. })
    ));
}

#[test]
fn check_details_distinguish_issue_deadline_and_unproven_order() {
    let mut data = example("check-clean").unwrap();
    for (receipt, sample, expected) in [
        (10, 10, CheckStatus::Passed),
        (11, 10, CheckStatus::Late),
        (10, 11, CheckStatus::Late),
    ] {
        workflow_check(&mut data, Phase::Before).received_at = Some(receipt);
        checkpoint(&mut data, Phase::Before).received_at = Some(sample);
        let report = check(&data);
        let d = pilot_check(&report, Phase::Before);
        assert_eq!(
            (d.status, d.known_at),
            (expected, Some(receipt.max(sample)))
        );
        assert_eq!(Some(d.verdict), pilot(&report).checkpoints[0].check_receipt);
        if d.status == CheckStatus::Late {
            assert_eq!(
                d.timing,
                Some(CheckTiming::AtOrAfterIssue {
                    operation: "op-pilot-install",
                    issued_by: 11
                })
            );
        }
    }
    let mut data = example("check-clean").unwrap();
    data.receipts.retain(|r| r.step != "pilot");
    let report = check(&data);
    let d = pilot_check(&report, Phase::Before);
    assert_eq!((d.status, d.verdict), (CheckStatus::Unverified, Hold));
    assert!(matches!(
        d.timing,
        Some(CheckTiming::OrderUnproven {
            lower: None,
            upper: 13,
            ..
        })
    ));
    let mut data = example("check-clean").unwrap();
    data.as_of = 121;
    for (tick, outcome, status, verdict) in [
        (120, Clear, CheckStatus::Passed, Clear),
        (121, Clear, CheckStatus::Late, Hold),
        (121, Block, CheckStatus::Failed, Block),
    ] {
        let row = workflow_check(&mut data, Phase::Candidate);
        row.received_at = Some(tick);
        row.outcome = outcome;
        let report = check(&data);
        let d = pilot_check(&report, Phase::Candidate);
        assert_eq!(
            (d.status, d.verdict, d.known_at),
            (status, verdict, Some(tick))
        );
        assert_eq!(Some(verdict), pilot(&report).checkpoints[1].check_receipt);
        assert_eq!(d.timing == Some(CheckTiming::AfterDeadline), tick > 120);
    }
}

#[test]
fn check_details_separate_repeated_disputed_and_mismatched_evidence() {
    let duplicate = review("check-duplicate");
    let d = pilot_check(&duplicate, Phase::Before);
    assert_eq!(
        (d.status, d.verdict, d.received_at),
        (CheckStatus::Duplicate, Clear, Some(10))
    );
    assert_eq!(d.repeat_received_at, [90]);
    let conflict = review("check-conflict");
    let disputed: Vec<_> = conflict
        .check_diagnostics()
        .into_iter()
        .filter(|d| d.phase == Phase::Before)
        .collect();
    assert_eq!(disputed.len(), 2);
    assert!(
        disputed
            .iter()
            .all(|d| d.status == CheckStatus::Conflicting && d.verdict == Hold)
    );
    assert!(disputed.iter().all(|d| d.reason.contains("tick 90")));
    assert!(
        disputed
            .iter()
            .any(|d| d.receipt_outcome == Some(Block) && d.received_at == Some(90))
    );
    for error in 0..7 {
        let mut data = example("check-clean").unwrap();
        let row = workflow_check(&mut data, Phase::Candidate);
        row.outcome = Block;
        match error {
            0 => row.scope.epoch += 1,
            1 => row.observer = "wrong-observer".into(),
            2 => row.phase = Phase::Before,
            3 => row.operation = Some("wrong-operation".into()),
            4 => row.result = "wrong-result".into(),
            5 => row.at -= 1,
            _ => row.id = "pilot-install".into(),
        }
        let report = check(&data);
        let d = pilot_check(&report, Phase::Candidate);
        assert_eq!(
            d.status,
            if error == 6 {
                CheckStatus::Conflicting
            } else {
                CheckStatus::Mismatched
            }
        );
        assert_eq!((d.receipt_outcome, d.verdict), (Some(Block), Hold));
        assert_eq!(pilot(&report).checkpoints[1].check_receipt, Some(Hold));
        assert!(!d.next.is_empty());
    }
    let mut data = example("check-clean").unwrap();
    workflow_check(&mut data, Phase::Candidate).checkpoint = "unavailable".into();
    let report = check(&data);
    let rows = report.check_diagnostics();
    assert!(
        rows.iter()
            .any(|d| d.checkpoint == "pilot-after" && d.status == CheckStatus::Missing)
    );
    assert!(rows.iter().any(|d| d.checkpoint == "unavailable"
        && d.status == CheckStatus::Unverified
        && d.checkpoint_at.is_none()));
}

#[test]
fn distinct_receipts_contribute_individually_to_the_same_checkpoint() {
    let mut data = example("check-before-failed").unwrap();
    let mut repeated = workflow_check(&mut data, Phase::Before).clone();
    repeated.received_at = Some(90);
    data.check_receipts.push(repeated.clone());
    repeated.id = "independent-pass".into();
    repeated.outcome = Clear;
    repeated.received_at = Some(10);
    data.check_receipts.push(repeated);
    let report = check(&data);
    let rows = report.check_diagnostics();
    assert!(
        rows.iter()
            .any(|r| r.receipt_id == Some("independent-pass") && r.status == CheckStatus::Passed)
    );
    assert!(
        rows.iter()
            .any(|r| r.status == CheckStatus::Failed && r.repeat_received_at == [90])
    );
    assert_eq!(pilot(&report).checkpoints[0].check_receipt, Some(Block));
    data.check_receipts.reverse();
    assert_eq!(check(&data).check_diagnostics(), rows);
}

#[test]
fn same_id_and_clocks_preserve_each_receipts_actual_binding() {
    for field in ["observer", "phase", "operation", "result key", "scope"] {
        let mut data = example("check-clean").unwrap();
        let original = workflow_check(&mut data, Phase::Before).clone();
        let mut disputed = original.clone();
        match field {
            "observer" => disputed.observer = "other-observer".into(),
            "phase" => disputed.phase = Phase::Candidate,
            "operation" => disputed.operation = Some("other-operation".into()),
            "result key" => disputed.result = "other-key".into(),
            _ => disputed.scope.epoch += 1,
        }
        data.check_receipts.push(disputed.clone());
        let report = check(&data);
        let rows: Vec<_> = report
            .check_diagnostics()
            .into_iter()
            .filter(|d| d.receipt_id == Some(original.id.as_str()))
            .collect();
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0].receipt_content, rows[1].receipt_content);
        assert_eq!(pilot(&report).checkpoints[0].check_receipt, Some(Hold));
        for receipt in [&original, &disputed] {
            let token = receipt.content().unwrap();
            let row = rows
                .iter()
                .find(|d| d.receipt_content.as_deref() == Some(token.as_str()))
                .unwrap();
            assert_eq!((row.status, row.verdict), (CheckStatus::Conflicting, Hold));
            assert_eq!(
                (row.at, row.received_at, row.receipt_outcome),
                (Some(10), Some(10), Some(Clear))
            );
            assert_eq!(
                (row.phase, row.expected_phase),
                (receipt.phase, Some(original.phase))
            );
            assert_eq!(row.reported_observer, Some(receipt.observer.as_str()));
            assert_eq!(row.expected_observer, original.observer);
            assert_eq!(row.reported_operation, receipt.operation.as_deref());
            assert_eq!(row.expected_operation, original.operation.as_deref());
            assert_eq!(row.reported_result, Some(receipt.result.as_str()));
            assert_eq!(row.expected_result, Some(original.result.as_str()));
            assert_eq!(row.reported_scope, Some(&receipt.scope));
            assert_eq!(row.expected_scope, &original.scope);
            assert!(row.reason.contains(field), "{field} / {}", row.reason);
        }
        let json = serde_json::to_value(&rows).unwrap();
        assert_ne!(json[0]["receipt_content"], json[1]["receipt_content"]);
        if field == "phase" {
            assert_ne!(json[0]["phase"], json[1]["phase"]);
            assert_eq!(json[0]["expected_phase"], "before");
            assert_eq!(json[1]["expected_phase"], "before");
        }
        if field == "observer" {
            assert_ne!(json[0]["reported_observer"], json[1]["reported_observer"]);
        }
        data.check_receipts.reverse();
        assert_eq!(check(&data).check_diagnostics(), report.check_diagnostics());
    }
}

#[test]
fn conflict_binding_and_content_are_invisible_until_admission() {
    let mut data = example("check-clean").unwrap();
    data.as_of = 89;
    let prefix = check(&data);
    let mut hidden = workflow_check(&mut data, Phase::Before).clone();
    hidden.observer = "withheld-observer".into();
    hidden.received_at = Some(90);
    let token = hidden.content().unwrap();
    data.check_receipts.push(hidden);
    let pending = check(&data);
    assert_eq!(pending.check_diagnostics(), prefix.check_diagnostics());
    let encoded = serde_json::to_string(&pending.check_diagnostics()).unwrap();
    assert!(!encoded.contains("withheld-observer") && !encoded.contains(&token));
    data.as_of = 90;
    let admitted = check(&data);
    assert!(admitted.check_diagnostics().iter().any(|d| {
        d.receipt_content.as_deref() == Some(token.as_str())
            && d.reported_observer == Some("withheld-observer")
            && d.status == CheckStatus::Conflicting
    }));
}

#[test]
fn check_timing_uses_only_work_visible_at_the_cut_and_preserves_failures() {
    let mut data = example("check-clean").unwrap();
    pilot_receipt(&mut data).issued_at = 10;
    data.as_of = 10;
    let early = check(&data);
    let d = pilot_check(&early, Phase::Before);
    assert_eq!((d.status, d.verdict), (CheckStatus::Passed, Clear));
    assert_eq!(d.timing, Some(CheckTiming::NoIssuedWork));
    assert_eq!(
        d.timing_reason.as_deref(),
        Some("No issued work was visible by this cutoff.")
    );
    assert!(!d.reason.contains("met its timing"));
    assert_eq!(pilot(&early).checkpoints[0].check_receipt, Some(Clear));
    assert!(
        !serde_json::to_string(&d)
            .unwrap()
            .contains("op-pilot-install")
    );
    data.as_of = 12;
    let later = check(&data);
    let d = pilot_check(&later, Phase::Before);
    assert_eq!((d.status, d.verdict), (CheckStatus::Late, Hold));
    assert_eq!(
        d.timing,
        Some(CheckTiming::AtOrAfterIssue {
            operation: "op-pilot-install",
            issued_by: 10
        })
    );
    assert_eq!(pilot(&later).checkpoints[0].check_receipt, Some(Hold));

    let mut failed = example("check-before-failed").unwrap();
    failed.receipts.retain(|r| r.step != "pilot");
    let report = check(&failed);
    let d = pilot_check(&report, Phase::Before);
    assert_eq!((d.status, d.verdict), (CheckStatus::Failed, Block));
    assert!(matches!(
        d.timing,
        Some(CheckTiming::OrderUnproven {
            lower: None,
            upper: 13,
            ..
        })
    ));
    let detail = d.timing_reason.as_deref().unwrap();
    assert!(detail.contains("order is unproven") && detail.contains("op-pilot-install"));
    assert_eq!(pilot(&report).checkpoints[0].check_receipt, Some(Block));
}

#[test]
fn disputed_check_identity_withholds_credit_from_the_other_event_and_step() {
    let original = example("check-clean").unwrap();
    let control = check(&original);
    assert_eq!(step(&control, "independent").decision, Clear);
    for name in ["independent-history", "independent-after"] {
        let mut data = original.clone();
        workflow_check(&mut data, Phase::Before).id = name.to_owned();
        let held = check(&data);
        assert_eq!(held.conflicts, [name]);
        assert_eq!(
            held.timeline
                .iter()
                .filter(|e| e.id == name && !matches!(e.kind, EventKind::Owner(_)))
                .count(),
            2
        );
        assert_eq!(pilot(&held).decision, Hold);
        let other = step(&held, "independent");
        assert_eq!(other.decision, Hold);
        let candidate = other
            .checkpoints
            .iter()
            .find(|p| p.phase == Phase::Candidate)
            .unwrap();
        assert_ne!(candidate.effects.bounded, Clear);
        if name == "independent-after" {
            assert_eq!(candidate.measured, Hold);
            assert_eq!(candidate.accepted, Hold);
        }
        let mut permuted = data.clone();
        permuted.check_receipts.reverse();
        permuted.histories.reverse();
        permuted.checkpoints.reverse();
        assert_eq!(held, check(&permuted));
    }
}

#[test]
fn disputed_fence_cannot_sustain_recovery() {
    let mut data = example("fenced-recovery").unwrap();
    let first = check(&data);
    assert_eq!(recovered(&first).sustained, Clear);
    let mut claim = workflow_check(&mut example("check-clean").unwrap(), Phase::Before).clone();
    claim.id = data.barriers[0].id.clone();
    data.check_receipts.push(claim);
    let observed = check(&data);
    assert_eq!(observed.conflicts, [data.barriers[0].id.clone()]);
    assert_eq!(recovered(&observed).sustained, Hold);
    assert_ne!(pilot(&observed).decision, Clear);
}

#[test]
fn disputed_checkpoint_cannot_verify_an_owner_or_a_second_check() {
    let mut facts = example("check-clean").unwrap();
    workflow_check(&mut facts, Phase::Before).id = "pilot-after".into();
    let evaluated = check(&facts);
    assert_eq!(evaluated.conflicts, ["pilot-after"]);
    let after = pilot(&evaluated)
        .checkpoints
        .iter()
        .find(|p| p.phase == Phase::Candidate)
        .unwrap();
    assert_eq!(
        (after.measured, after.accepted, after.check_receipt),
        (Hold, Hold, Some(Hold))
    );
    let status = pilot_check(&evaluated, Phase::Candidate);
    assert_eq!(
        (status.status, status.verdict),
        (CheckStatus::Conflicting, Hold)
    );
    assert_eq!(step(&evaluated, "independent").decision, Clear);
}
