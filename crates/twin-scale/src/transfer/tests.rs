use super::*;
use serde_json::json;

fn ctx(position: u64) -> LocalContext {
    LocalContext {
        epoch: 1,
        generation: 1,
        position,
        covered: position - 1,
        cancelled: false,
    }
}

fn op(action: &str, id: &str, direction: Direction) -> Action {
    serde_json::from_value(json!({
        "action": action, "id": id, "direction": direction, "payload": "input_a"
    }))
    .unwrap()
}

fn a(action: &str, id: &str) -> Action {
    op(action, id, Direction::AToB)
}

fn step(ledger: &mut Ledger, action: Action, context: LocalContext) -> Change {
    let old = ledger.clone();
    let change = ledger.apply(&action, &context).unwrap();
    assert_eq!(change.changed, *ledger != old);
    ledger.check().unwrap();
    change
}

#[test]
fn examples_use_the_wire_input_and_point_to_real_controls() {
    for (name, expected) in [
        ("opposite", Grade::Clear),
        ("shortage", Grade::Hold),
        ("gap", Grade::Hold),
        ("unknown", Grade::Hold),
        ("conflict", Grade::Block),
        ("cancel", Grade::Block),
        ("failure", Grade::Block),
    ] {
        let doc = serde_json::to_value(example(name).unwrap()).unwrap();
        let input: Input = serde_json::from_value(doc.clone()).unwrap();
        let result = evaluate(&input).unwrap();
        assert_eq!(result.grade, expected, "{name}");
        for finding in &result.findings {
            assert!(!finding.witnesses.is_empty());
            for pointer in &finding.witnesses {
                assert!(doc.pointer(pointer).is_some(), "{name} {pointer}");
            }
        }
        if name == "opposite" {
            for (label, value) in [
                ("Unique reservations", "4"),
                ("Accepted", "2"),
                ("Aborted", "2"),
                ("Retired source credits", "4"),
                ("Children finished", "2"),
                ("Lost acknowledgments", "1"),
                ("Covered winners returned", "6"),
                ("Covered recoveries", "2"),
                ("Unreconciled receipts", "0"),
                ("Child credits open", "0"),
            ] {
                assert!(
                    result
                        .metrics
                        .iter()
                        .any(|m| m.label == label && m.value == value),
                    "{label}"
                );
            }
        }
    }
    assert!(example("not-a-profile").is_err());
}

#[test]
fn input_changes_recompute_the_answer_and_even_quarantined_tails_are_validated() {
    let mut shortage = example("shortage").unwrap();
    shortage.a_to_b = 2;
    let held = evaluate(&shortage).unwrap();
    assert!(!held.findings.iter().any(|f| f.id == "step-capacity"));
    assert_eq!(held.grade, Grade::Hold); // now c is still reserved
    shortage.steps.push(Step::Submit {
        command: Action::Abort {
            id: "c".into(),
            direction: Direction::AToB,
            payload: "input_c".into(),
        },
    });
    shortage.steps.push(Step::Cover {});
    assert_eq!(evaluate(&shortage).unwrap().grade, Grade::Clear);

    let mut gap = example("gap").unwrap();
    gap.steps.push(Step::Submit {
        command: a("reserve", "bad id"),
    });
    assert!(evaluate(&gap).is_err());
    gap.steps = vec![Step::Cover {}; 161];
    assert!(evaluate(&gap).is_err());
    gap.steps = vec![Step::Recover {}; 9];
    assert!(evaluate(&gap).is_err());
    gap.steps = vec![Step::LoseAck {
        command: a("finish", "a"),
    }];
    assert!(evaluate(&gap).is_err());
}

#[test]
fn lanes_are_separate_and_a_child_keeps_its_slot_until_covered_acceptance_and_finish() {
    let mut l = Ledger::default();
    let config = Action::Configure {
        a_to_b: 2,
        b_to_a: 1,
        workers_a: 64,
        workers_b: 1,
    };
    assert!(step(&mut l, config.clone(), ctx(1)).changed);
    assert!(!step(&mut l, config, ctx(2)).changed);
    for (i, id) in ["x", "y"].into_iter().enumerate() {
        assert!(step(&mut l, a("reserve", id), ctx(3 + i as u64)).changed);
    }
    assert_eq!(step(&mut l, a("reserve", "z"), ctx(5)).code, "capacity");
    assert!(step(&mut l, op("reserve", "b", Direction::BToA), ctx(6)).changed);
    assert!(step(&mut l, a("accept", "x"), ctx(7)).changed);
    assert_eq!(l.book().unwrap().used, [2, 1]);
    assert_eq!(step(&mut l, a("reserve", "z"), ctx(8)).code, "capacity");
    let lag = LocalContext {
        covered: 6,
        ..ctx(9)
    };
    assert_eq!(
        step(&mut l, a("finish", "x"), lag).code,
        "acceptance-pending"
    );
    assert_eq!(l.book().unwrap().used, [2, 1]);
    assert!(step(&mut l, a("finish", "x"), ctx(10)).changed);
    assert!(step(&mut l, a("reserve", "z"), ctx(11)).changed);
    assert_eq!(
        step(&mut l, a("reserve", "x"), ctx(12)).code,
        "receipt-accepted"
    );
    assert_eq!(l.book().unwrap().used, [2, 1]);
    assert!(!l.drained());
}

#[test]
fn both_winners_survive_a_loss_epoch_change_late_cancel_and_competing_retries() {
    for (winner, loser, code) in [
        ("accept", "abort", "receipt-accepted"),
        ("abort", "accept", "receipt-aborted"),
    ] {
        let mut l = Ledger::default();
        step(&mut l, a("reserve", "x"), ctx(1));
        let ordered = step(&mut l, a(winner, "x"), ctx(2));
        assert!(ordered.changed);
        assert_eq!(ordered.grade, Grade::Hold);
        let pending = step(
            &mut l,
            a(loser, "x"),
            LocalContext {
                covered: 1,
                ..ctx(3)
            },
        );
        assert_eq!(pending.code, code);
        assert_eq!(pending.grade, Grade::Hold);
        let mut reopened: Ledger =
            serde_json::from_slice(&serde_json::to_vec(&l).unwrap()).unwrap();
        let recovery = LocalContext {
            epoch: 2,
            generation: 2,
            cancelled: true,
            ..ctx(4)
        };
        let gap = LocalContext {
            covered: 1,
            ..recovery
        };
        assert_eq!(
            step(&mut reopened, a("receipt", "x"), gap).code,
            "recovery-gap"
        );
        for (index, operation) in [winner, loser, "reserve", "receipt"]
            .into_iter()
            .enumerate()
        {
            let now = LocalContext {
                position: 5 + index as u64,
                ..recovery
            };
            let prior = step(&mut reopened, a(operation, "x"), now);
            assert_eq!(prior.code, code);
            assert_eq!(prior.grade, Grade::Clear);
            assert!(!prior.changed);
        }
        assert_eq!(reopened, l);
        let settled = step(
            &mut reopened,
            a("finish", "x"),
            LocalContext {
                position: 9,
                ..recovery
            },
        );
        assert_eq!(settled.changed, winner == "accept");
        assert_eq!(
            settled.code,
            if winner == "accept" {
                "finished"
            } else {
                "no-child"
            }
        );
        let again = LocalContext {
            position: 10,
            covered: 9,
            ..recovery
        };
        assert_eq!(step(&mut reopened, a(loser, "x"), again).code, code);
        assert!(reopened.drained());
        assert!(!reopened.failed());
    }
}

#[test]
fn cancel_first_allows_abort_and_preserves_the_winning_receipt() {
    let mut l = Ledger::default();
    step(&mut l, a("reserve", "x"), ctx(1));
    let cancelled = |pos| LocalContext {
        cancelled: true,
        ..ctx(pos)
    };
    assert_eq!(step(&mut l, a("accept", "x"), cancelled(2)).code, "closed");
    assert_eq!(step(&mut l, a("reserve", "y"), cancelled(3)).code, "closed");
    assert!(!l.drained());
    assert!(step(&mut l, a("abort", "x"), cancelled(4)).changed);
    assert_eq!(
        step(&mut l, a("accept", "x"), cancelled(5)).code,
        "receipt-aborted"
    );
    assert_eq!(
        step(&mut l, a("reserve", "y"), ctx(6)).code,
        "stale-context"
    );
    assert!(l.drained());
}

#[test]
fn failure_closes_new_work_but_does_not_rewrite_acceptance_or_strand_a_peer() {
    let mut l = Ledger::default();
    step(&mut l, a("reserve", "x"), ctx(1));
    step(&mut l, op("reserve", "y", Direction::BToA), ctx(2));
    step(&mut l, a("accept", "x"), ctx(3));
    step(&mut l, a("fail", "x"), ctx(4));
    assert!(l.failed());
    assert!(!l.drained());
    assert_eq!(
        step(&mut l, a("finish", "x"), ctx(5)).code,
        "receipt-failed"
    );
    assert_eq!(
        step(&mut l, a("abort", "x"), ctx(6)).code,
        "receipt-accepted"
    );
    assert_eq!(
        step(&mut l, op("accept", "y", Direction::BToA), ctx(7)).code,
        "closed"
    );
    assert!(step(&mut l, op("abort", "y", Direction::BToA), ctx(8)).changed);
    assert!(l.drained() && l.failed());
}

#[test]
fn identity_conflicts_unknowns_and_stale_authority_cannot_mutate() {
    let mut l = Ledger::default();
    assert_eq!(step(&mut l, a("receipt", "x"), ctx(1)).code, "unknown");
    let now = LocalContext {
        epoch: 4,
        generation: 3,
        ..ctx(4)
    };
    step(&mut l, a("reserve", "x"), now);
    let saved = l.clone();
    let next = LocalContext {
        position: 6,
        covered: 4,
        ..now
    };
    for bad in [
        LocalContext { epoch: 3, ..next },
        LocalContext {
            generation: 2,
            ..next
        },
        LocalContext { covered: 2, ..next },
        now,
    ] {
        assert_eq!(step(&mut l, a("accept", "x"), bad).code, "stale-context");
    }
    assert_eq!(step(&mut l, a("receipt", "x"), next).code, "undecided");
    assert_eq!(step(&mut l, a("finish", "x"), next).code, "no-acceptance");
    assert_eq!(
        step(&mut l, op("abort", "x", Direction::BToA), next).code,
        "identity-conflict"
    );
    let mismatched = Action::Accept {
        id: "x".into(),
        direction: Direction::AToB,
        payload: "input_b".into(),
    };
    assert_eq!(step(&mut l, mismatched, next).code, "identity-conflict");
    assert_eq!(l, saved);
}

#[test]
fn bounds_and_corrupt_replay_fail_closed() {
    let mut l = Ledger::default();
    for size in [0, 65] {
        let invalid = Action::Configure {
            a_to_b: size,
            b_to_a: 1,
            workers_a: 1,
            workers_b: 1,
        };
        assert!(l.apply(&invalid, &ctx(1)).is_err());
    }
    for bad in ["".to_owned(), ".".into(), "x".repeat(49)] {
        assert!(l.apply(&a("reserve", &bad), &ctx(1)).is_err());
    }
    assert!(
        l.apply(
            &a("reserve", "x"),
            &LocalContext {
                covered: 1,
                ..ctx(1)
            }
        )
        .is_err()
    );
    assert_eq!(l, Ledger::default());
    assert!(
        serde_json::from_value::<Action>(json!({
            "action":"reserve", "id":"x", "direction":"a_to_b", "payload":"p", "extra":true
        }))
        .is_err()
    );
    assert!(step(&mut l, a("reserve", &"x".repeat(48)), ctx(1)).changed);
    l.entries.push(l.entries[0].clone());
    assert!(l.check().is_err());
    assert!(!l.drained());
    assert!(l.failed());
    let old = l.clone();
    assert!(l.apply(&a("reserve", "x"), &ctx(2)).is_err());
    assert_eq!(l, old);
}

#[test]
fn journal_bound_prevents_new_entries_but_never_evicts_a_winner() {
    let mut l = Ledger::default();
    for i in 0..256_u64 {
        let id = format!("p{i}");
        assert!(
            l.apply(&a("reserve", &id), &ctx(2 * i + 1))
                .unwrap()
                .changed
        );
        assert!(l.apply(&a("abort", &id), &ctx(2 * i + 2)).unwrap().changed);
    }
    assert!(l.drained());
    assert_eq!(
        step(&mut l, a("reserve", "new"), ctx(513)).code,
        "ledger-full"
    );
    assert_eq!(
        step(&mut l, a("accept", "p0"), ctx(514)).code,
        "receipt-aborted"
    );
}
