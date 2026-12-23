use super::*;
use std::collections::{BTreeMap, BTreeSet};

const TEN: u64 = 36_000_000;
const MINUTE: u64 = 60_000;

fn key(task: &str, attempt: u32) -> Attempt {
    Attempt {
        task: task.into(),
        attempt,
    }
}

fn when(minute: u64) -> u64 {
    TEN + minute * MINUTE
}

fn tick(report: &Report, at_ms: u64) -> &Decision {
    report.decisions.iter().find(|p| p.at_ms == at_ms).unwrap()
}

fn again(job: &Job, at_ms: u64) -> Delivery {
    Delivery {
        target: job.target.clone(),
        receipt: job.receipt.clone(),
        outcome: job.outcome,
        at_ms,
    }
}

// A third observation path. Reconstruct leases as callbacks arrive, without
// using the report or relying on the scheduler's readiness calculation.
fn observed(input: &Input) -> Report {
    let mut slots = BTreeMap::new();
    let mut entered = BTreeSet::new();
    let mut succeeded = BTreeSet::new();
    let mut failed = BTreeSet::new();
    let mut trace = Vec::new();
    let mut last_ms = 0;
    let mut peak = 0;
    let report = run(input, |event| {
        let job = input
            .jobs
            .iter()
            .find(|j| j.target == event.target)
            .unwrap();
        assert!(event.at_ms >= last_ms);
        assert!(event.slot < input.capacity);
        last_ms = event.at_ms;
        match event.action {
            Action::Start => {
                assert!(entered.insert(event.target.clone()));
                assert!(job.requested_ms <= event.at_ms);
                assert!(
                    !job.requires_approval
                        || input
                            .approvals
                            .iter()
                            .any(|a| a.target == event.target && a.at_ms <= event.at_ms)
                );
                assert!(job.depends_on.iter().all(|d| succeeded.contains(d)));
                if job.target.attempt > 1 {
                    assert!(failed.contains(&key(&job.target.task, job.target.attempt - 1)));
                }
                assert_eq!(
                    slots.insert(
                        event.slot,
                        (event.target.clone(), event.at_ms + job.duration_ms)
                    ),
                    None
                );
            }
            Action::Release => {
                assert_eq!(
                    slots.remove(&event.slot),
                    Some((event.target.clone(), event.at_ms))
                );
                match job.outcome {
                    Outcome::Success => {
                        succeeded.insert(job.target.task.clone());
                    }
                    Outcome::Failure => {
                        failed.insert(job.target.clone());
                    }
                }
            }
        }
        assert_eq!(event.occupied, slots.len());
        peak = peak.max(slots.len());
        trace.push(event.clone());
    })
    .unwrap();
    assert!(slots.is_empty());
    assert_eq!(report.peak, peak);
    assert_eq!(report.trace, trace);
    assert_eq!(report.runner, trace);
    assert_eq!(report.completed.len(), entered.len());
    assert!(
        report
            .completed
            .iter()
            .all(|c| entered.contains(&c.target) && c.digest.len() == 64)
    );
    report
}

#[test]
fn independent_work_uses_the_slot_without_granting_blocked_work() {
    let mut chain = example("approval-blocked").unwrap();
    let first = observed(&chain);
    assert_eq!(first.decision, Verdict::Hold);
    assert_eq!(first.completed.len(), 1);
    let d = tick(&first, TEN);
    assert_eq!(d.eligible, [key("C", 1)]);
    assert_eq!(d.started, d.eligible);
    assert_eq!(
        d.occupants,
        [Occupant {
            slot: 0,
            target: key("C", 1)
        }]
    );
    assert!(d.blocked[0].awaiting_approval);
    assert_eq!(d.blocked[1].target, key("B", 1));
    assert_eq!(d.blocked[1].awaiting_success_of, ["A"]);
    assert_eq!(tick(&first, when(1)).blocked, d.blocked);

    chain.jobs[1].depends_on.clear();
    assert_eq!(chain, example("independent").unwrap());
    let second = observed(&chain);
    let d = tick(&second, TEN);
    assert_eq!(d.eligible, [key("B", 1), key("C", 1)]);
    assert_eq!(
        (d.started.len(), d.waiting.len(), d.occupants.len()),
        (1, 1, 1)
    );
    assert_ne!(d.started, d.waiting);
    assert_eq!(second.peak, 1);
    assert_eq!(second.completed.len(), 2);
}

#[test]
fn no_grant_when_all_paths_await_approval_then_success_unblocks_the_chain() {
    let mut input = example("approval-blocked").unwrap();
    input.jobs[2].requires_approval = true;
    let blocked = observed(&input);
    assert_eq!(blocked.peak, 0);
    assert!(blocked.trace.is_empty() && blocked.completed.is_empty());
    assert_eq!(blocked.decisions.len(), 1);
    assert_eq!(tick(&blocked, TEN).blocked.len(), 3);

    input.approvals.push(Approval {
        target: key("A", 1),
        at_ms: when(2),
    });
    let allowed = observed(&input);
    assert_eq!(tick(&allowed, when(2)).eligible, [key("A", 1)]);
    assert_eq!(tick(&allowed, when(3)).started, [key("B", 1)]);
    assert_eq!(allowed.decision, Verdict::Hold);
    input.jobs[0].outcome = Outcome::Failure;
    let failed = observed(&input);
    assert_eq!(failed.decision, Verdict::Block);
    assert_eq!(failed.completed.len(), 1);
    assert!(tick(&failed, when(3)).eligible.is_empty());
}

#[test]
fn end_is_exclusive_and_one_millisecond_early_means_a_real_wait() {
    let mut input = example("at-release").unwrap();
    let exact = observed(&input);
    assert_eq!(exact.decision, Verdict::Clear);
    assert_eq!(exact.peak, 1);
    let release: Vec<_> = exact
        .runner
        .iter()
        .filter(|e| e.at_ms == when(10))
        .map(|e| (e.action, e.occupied))
        .collect();
    assert_eq!(release, [(Action::Release, 0), (Action::Start, 1)]);
    assert_eq!(
        exact.completed[1].started_ms,
        exact.completed[1].requested_ms
    );
    input.jobs[1].requested_ms -= 1;
    assert_eq!(input, example("before-release").unwrap());
    let early = observed(&input);
    let before = tick(&early, when(10) - 1);
    assert_eq!(before.waiting, [key("B", 1)]);
    assert_eq!(before.occupants[0].target, key("A", 1));
    assert_eq!(early.completed[1].started_ms, when(10));
    assert_eq!(early.runner, exact.runner);
}

#[test]
fn replay_does_not_finish_the_retry_or_open_an_extra_slot() {
    let mut input = example("retry-replay").unwrap();
    let replay = observed(&input);
    assert_eq!(replay.duplicates, input.redeliveries);
    assert_eq!(replay.completed.len(), 3);
    assert_eq!(replay.completed[0].outcome, Outcome::Failure);
    assert_eq!(replay.completed[1].outcome, Outcome::Success);
    assert_eq!(replay.decision, Verdict::Clear);
    for t in [4, 5] {
        assert_eq!(
            tick(&replay, when(t)).occupants,
            [Occupant {
                slot: 0,
                target: key("A", 2)
            }]
        );
    }
    assert_eq!(tick(&replay, when(5)).waiting, [key("B", 1)]);
    assert_eq!(replay.completed[2].started_ms, when(8));

    input.redeliveries.clear();
    assert_eq!(input, example("retry-clean").unwrap());
    let clean = observed(&input);
    assert_eq!(clean.trace, replay.trace);
    assert_eq!(clean.completed, replay.completed);
    assert_eq!(tick(&clean, when(5)), tick(&replay, when(5)));
}

#[test]
fn failed_retry_releases_once_at_its_own_finish_even_with_coincident_replays() {
    let mut input = example("retry-clean").unwrap();
    input.jobs[1].outcome = Outcome::Failure;
    input.redeliveries = [2, 3, 4, 4, 5, 8, 9]
        .map(|t| again(&input.jobs[0], when(t)))
        .into();
    input.redeliveries.push(again(&input.jobs[1], when(8)));
    let r = observed(&input);
    assert_eq!(r.decision, Verdict::Block);
    assert_eq!(r.duplicates.len(), 8);
    assert_eq!(r.completed.len(), 3);
    let releases: Vec<_> = r
        .runner
        .iter()
        .filter(|e| e.action == Action::Release)
        .map(|e| (e.target.clone(), e.at_ms))
        .collect();
    assert_eq!(
        releases,
        [
            (key("A", 1), when(2)),
            (key("A", 2), when(8)),
            (key("B", 1), when(9))
        ]
    );
    assert_eq!(tick(&r, when(5)).waiting, [key("B", 1)]);
    assert_eq!(tick(&r, when(8)).started, [key("B", 1)]);
}

#[test]
fn retry_needs_its_own_approval_and_actual_prior_failure_before_start() {
    let mut input = example("retry-clean").unwrap();
    input.capacity = 3;
    input.jobs[0].requires_approval = true;
    input.jobs[1].requires_approval = true;
    input.jobs[1].requested_ms = TEN;
    input.jobs[2].depends_on.push("A".into());
    input.approvals.push(Approval {
        target: key("A", 1),
        at_ms: TEN,
    });
    let hold = observed(&input);
    assert_eq!(hold.completed.len(), 1);
    let retry = &tick(&hold, TEN).blocked[0];
    assert_eq!(retry.awaiting_failure_of, Some(key("A", 1)));
    assert!(retry.awaiting_approval);
    assert!(tick(&hold, when(2)).blocked[0].awaiting_approval);
    input.approvals.push(Approval {
        target: key("A", 2),
        at_ms: when(1),
    });
    let ok = observed(&input);
    assert!(tick(&ok, when(1)).eligible.is_empty());
    assert_eq!(tick(&ok, when(2)).started, [key("A", 2)]);
    assert_eq!(tick(&ok, when(7)).started, [key("B", 1)]);
    assert_eq!(ok.decision, Verdict::Clear);
}

#[test]
fn simultaneous_release_approval_dependency_and_request_are_one_ordered_tick() {
    let mut input = example("independent").unwrap();
    input.capacity = 2;
    input.approvals.push(Approval {
        target: key("A", 1),
        at_ms: when(1),
    });
    let mut extra = input.jobs[1].clone();
    extra.target = key("D", 1);
    extra.receipt = "D-done".into();
    extra.requested_ms = when(1);
    extra.depends_on = vec!["B".into(), "C".into()];
    input.jobs.push(extra);
    input.redeliveries = vec![
        again(&input.jobs[2], when(1)),
        again(&input.jobs[1], when(1)),
    ];
    let expected = observed(&input);
    assert_eq!(expected.peak, 2);
    let at = tick(&expected, when(1));
    assert_eq!(at.started, [key("A", 1), key("D", 1)]);
    let occupied: Vec<_> = expected
        .trace
        .iter()
        .filter(|e| e.at_ms == when(1))
        .map(|e| e.occupied)
        .collect();
    assert_eq!(occupied, [1, 0, 1, 2]);
    input.jobs[3].depends_on.reverse();
    input.jobs.reverse();
    input.redeliveries.reverse();
    assert_eq!(observed(&input), expected);
}

#[test]
fn reject_conflicts_before_dispatch_and_reject_a_replay_before_real_completion() {
    let edits: &[fn(&mut Input)] = &[
        |i| i.redeliveries[0].outcome = Outcome::Success,
        |i| i.redeliveries[0].target = key("A", 2),
        |i| i.redeliveries[0].receipt = "other".into(),
        |i| i.redeliveries[0].at_ms = when(2) - 1,
        |i| i.jobs[0].receipt = i.jobs[1].receipt.clone(),
    ];
    for edit in edits {
        let mut input = example("retry-replay").unwrap();
        edit(&mut input);
        assert!(run(&input, |_| panic!("invalid input dispatched work")).is_err());
    }
    let mut input = example("independent").unwrap();
    input.redeliveries.push(again(&input.jobs[2], when(1)));
    assert!(validate(&input).is_ok());
    let err = evaluate(&input).unwrap_err().to_string();
    assert!(err.contains("precedes the original completion"));
}

#[test]
fn malformed_graph_scope_counts_and_times_are_bounded() {
    let edits: &[fn(&mut Input)] = &[
        |i| i.capacity = 0,
        |i| i.capacity = 17,
        |i| i.jobs.clear(),
        |i| i.jobs = vec![i.jobs[0].clone(); 33],
        |i| i.jobs[1].target = i.jobs[0].target.clone(),
        |i| i.jobs[0].target.attempt = 0,
        |i| i.jobs[0].target.attempt = u32::MAX,
        |i| i.jobs[1].target = key("A", 2),
        |i| i.jobs[0].target.task = "a".repeat(65),
        |i| i.jobs[0].receipt = "invalid name".into(),
        |i| i.jobs[0].depends_on.push("B".into()),
        |i| i.jobs[1].depends_on.push("A".into()),
        |i| i.jobs[2].depends_on.push("missing".into()),
        |i| i.jobs[1].duration_ms = 0,
        |i| i.jobs[1].duration_ms = 86_400_001,
        |i| i.jobs[1].requested_ms = u64::MAX,
        |i| {
            i.approvals.push(Approval {
                target: key("A", 2),
                at_ms: TEN,
            })
        },
        |i| {
            i.approvals.push(Approval {
                target: key("A", 1),
                at_ms: u64::MAX,
            })
        },
        |i| i.redeliveries = vec![again(&i.jobs[2], when(3)); 33],
    ];
    for (idx, edit) in edits.iter().enumerate() {
        let mut input = example("approval-blocked").unwrap();
        edit(&mut input);
        assert!(
            evaluate(&input).is_err(),
            "unexpectedly accepted edit {idx}"
        );
    }
    let mut delayed = example("independent").unwrap();
    for job in &mut delayed.jobs {
        job.requested_ms = 253_402_300_799_999 - MINUTE;
    }
    assert!(
        evaluate(&delayed)
            .unwrap_err()
            .to_string()
            .contains("UTC range")
    );
}

#[test]
fn strict_inputs_roundtrip_and_reports_are_reproducible() {
    for case in CASES {
        let input = example(case).unwrap();
        let mut json = serde_json::to_value(&input).unwrap();
        assert_eq!(
            serde_json::from_value::<Input>(json.clone()).unwrap(),
            input
        );
        json["jobs"][0]["command"] = true.into();
        assert!(serde_json::from_value::<Input>(json).is_err());
        let report = observed(&input);
        let wire = serde_json::to_vec(&report).unwrap();
        assert_eq!(serde_json::from_slice::<Report>(&wire).unwrap(), report);
        assert_eq!(
            serde_json::to_vec(&evaluate(&input).unwrap()).unwrap(),
            wire
        );
    }
    assert!(example("unknown").is_err());
}
