use super::*;
use Action::{
    Delete, Export, Inspect, Lose, LoseManifest, Pin, Reclaim, Reconcile, Restore, Retire,
    Retrieve, Unpin,
};
use Case::{Derived, Held, Independent, Primary, Source};
use History::{Complete, Missing};
use Version::{DerivedV1, PrivateV1, SharedV1, SourceV1, SourceV2};

fn at(position: u64, covered: u64) -> LocalContext {
    LocalContext {
        epoch: 1,
        generation: 1,
        position,
        covered,
        cancelled: false,
    }
}

fn newer(position: u64, covered: u64) -> LocalContext {
    LocalContext {
        epoch: 2,
        ..at(position, covered)
    }
}

fn decision(ledger: &mut Ledger, context: LocalContext, action: Action, code: &str) {
    let before = ledger.clone();
    let change = ledger.apply(&action, &context).unwrap();
    assert_eq!(change.code, code, "{action:?} at {context:?}");
    assert_eq!(change.changed, before != *ledger);
    if change.grade != Grade::Clear {
        assert_eq!(before, *ledger);
    }
    ledger.check().unwrap();
}

fn erased() -> Ledger {
    let mut ledger = Ledger::default();
    decision(&mut ledger, at(1, 0), Delete { case: Primary }, "deleted");
    decision(
        &mut ledger,
        at(2, 1),
        Retire { version: PrivateV1 },
        "retirement_recorded",
    );
    ledger
}

#[test]
fn every_trace_recomputes_and_its_witnesses_resolve() {
    for &(slug, _) in examples() {
        let document = serde_json::to_value(example(slug).unwrap()).unwrap();
        let trace: Input = serde_json::from_value(document.clone()).unwrap();
        let report = evaluate(&trace).unwrap();
        assert_eq!(report.grade, Grade::Clear, "{slug}");
        assert_eq!(report.findings.len(), trace.steps.len());
        for finding in report.findings {
            assert_eq!(finding.witnesses.len(), 1);
            assert!(document.pointer(&finding.witnesses[0]).is_some());
        }
    }
    assert!(example("unrecognized").is_err());
    let mut edited = example("shared-held").unwrap();
    edited.steps[5].covered = 5;
    let report = evaluate(&edited).unwrap();
    assert_eq!(report.grade, Grade::Block);
    assert_eq!(report.findings[5].grade, Grade::Block);
    assert!(report.findings[5].detail.contains("Observed reclaimed"));
}

#[test]
fn exact_covered_position_and_terminal_binding_are_required() {
    let ledger = erased();
    let terminal = ledger.receipts[1].retirement.as_ref().unwrap();
    assert_eq!(terminal.decision, 2);
    assert_eq!(terminal.version, PrivateV1);
    assert_eq!(terminal.erasures, [(Primary, 1)]);
    assert!(terminal.retained.contains(&(Held, SharedV1)));
    for (coverage, outcome) in [(1, "need_coverage"), (2, "reclaimed"), (3, "reclaimed")] {
        decision(
            &mut ledger.clone(),
            at(4, coverage),
            Reclaim { version: PrivateV1 },
            outcome,
        );
    }
    let data = serde_json::to_vec(&ledger).unwrap();
    let reopened: Ledger = serde_json::from_slice(&data).unwrap();
    assert_eq!(ledger, reopened);
    reopened.check().unwrap();
    for index in 0..5 {
        let mut corrupt = ledger.clone();
        let proof = corrupt.receipts[1].retirement.as_mut().unwrap();
        match index {
            0 => proof.version = SourceV2,
            1 => proof.decision = 1,
            2 => proof.erasures.clear(),
            3 => proof.retained.clear(),
            _ => proof.settled_pins.push((3, 7)),
        }
        assert!(corrupt.check().is_err());
        let before = corrupt.clone();
        assert!(
            corrupt
                .apply(&Inspect { case: Independent }, &at(3, 2))
                .is_err()
        );
        assert_eq!(corrupt, before);
    }
}

#[test]
fn replay_keeps_erasure_held_reference_and_unrelated_root_separate() {
    let mut l = erased();
    decision(
        &mut l,
        at(3, 2),
        Reclaim { version: PrivateV1 },
        "reclaimed",
    );
    decision(&mut l, at(4, 3), Restore { history: Complete }, "isolated");
    decision(
        &mut l,
        at(5, 4),
        Inspect { case: Independent },
        "need_replay",
    );
    decision(
        &mut l,
        at(6, 4),
        Reconcile { history: Complete },
        "need_epoch",
    );
    decision(
        &mut l,
        newer(7, 3),
        Reconcile { history: Complete },
        "need_coverage",
    );
    decision(
        &mut l,
        newer(8, 4),
        Reconcile { history: Missing },
        "missing_history",
    );
    decision(
        &mut l,
        newer(9, 4),
        Reconcile { history: Complete },
        "reconciled",
    );
    decision(
        &mut l,
        newer(10, 8),
        Inspect { case: Independent },
        "need_coverage",
    );
    let checks = [
        (Inspect { case: Primary }, "suppressed"),
        (
            Retrieve {
                case: Primary,
                version: SharedV1,
            },
            "suppressed",
        ),
        (Inspect { case: Held }, "held"),
        (Delete { case: Held }, "held"),
        (Pin { case: Held, pin: 1 }, "held"),
        (Retire { version: SharedV1 }, "held"),
        (Reclaim { version: SharedV1 }, "held"),
        (
            Retrieve {
                case: Primary,
                version: PrivateV1,
            },
            "retired",
        ),
        (Inspect { case: Independent }, "available"),
    ];
    for (i, (action, code)) in checks.into_iter().enumerate() {
        decision(&mut l, newer(11 + i as u64, 9), action, code);
    }
    decision(
        &mut l,
        newer(20, 19),
        Restore { history: Complete },
        "isolated",
    );
    let epoch3 = |position| LocalContext {
        epoch: 3,
        ..at(position, position - 1)
    };
    decision(
        &mut l,
        epoch3(21),
        Reconcile { history: Complete },
        "reconciled",
    );
    decision(&mut l, epoch3(22), Inspect { case: Primary }, "suppressed");
    decision(
        &mut l,
        epoch3(23),
        Reclaim { version: PrivateV1 },
        "already_recorded",
    );
}

#[test]
fn loss_matrix_requires_a_complete_dependency_inventory() {
    for (version, affected) in [
        (SharedV1, vec![Primary]),
        (PrivateV1, vec![Primary]),
        (SourceV1, vec![Source, Derived]),
        (DerivedV1, vec![Derived]),
        (SourceV2, vec![Independent]),
    ] {
        let mut l = Ledger::default();
        decision(&mut l, at(1, 0), Lose { version }, "loss_recorded");
        decision(&mut l, at(2, 1), Restore { history: Complete }, "isolated");
        decision(
            &mut l,
            newer(3, 2),
            Reconcile { history: Complete },
            "reconciled",
        );
        for (i, case) in [Primary, Source, Derived, Independent]
            .into_iter()
            .enumerate()
        {
            let expected = if affected.contains(&case) {
                "quarantined"
            } else {
                "available"
            };
            decision(&mut l, newer(4 + i as u64, 3), Inspect { case }, expected);
        }
        decision(&mut l, newer(8, 7), Inspect { case: Held }, "held");
    }
    let mut l = erased();
    decision(
        &mut l,
        at(3, 2),
        LoseManifest { case: Source },
        "manifest_lost",
    );
    decision(&mut l, at(4, 3), Inspect { case: Derived }, "inventory_gap");
    decision(&mut l, at(5, 4), Inspect { case: Independent }, "available");
    decision(
        &mut l,
        at(6, 5),
        Reclaim { version: PrivateV1 },
        "inventory_gap",
    );
}

#[test]
fn terminal_for_one_revision_never_covers_its_sibling_or_an_unexplained_loss() {
    let mut l = Ledger::default();
    decision(&mut l, at(1, 0), Delete { case: Source }, "deleted");
    decision(
        &mut l,
        at(2, 1),
        Retire { version: SourceV1 },
        "live_reference",
    );
    decision(&mut l, at(3, 2), Delete { case: Derived }, "deleted");
    decision(
        &mut l,
        at(4, 3),
        Retire { version: SourceV1 },
        "retirement_recorded",
    );
    let proof = l.receipts[2].retirement.as_ref().unwrap();
    assert_eq!(proof.erasures, [(Source, 1), (Derived, 3)]);
    assert!(proof.retained.contains(&(Independent, SourceV2)));
    decision(&mut l, at(5, 4), Delete { case: Independent }, "deleted");
    decision(
        &mut l,
        at(6, 5),
        Reclaim { version: SourceV2 },
        "need_retirement",
    );
    decision(
        &mut l,
        at(7, 6),
        Lose { version: SourceV2 },
        "loss_recorded",
    );
    decision(
        &mut l,
        at(8, 7),
        Retire { version: SourceV2 },
        "quarantined",
    );
    decision(&mut l, at(9, 8), Reclaim { version: SourceV1 }, "reclaimed");
}

#[test]
fn deletion_supersedes_access_but_cannot_dispose_of_a_live_pin() {
    let mut l = Ledger::default();
    let open = Pin {
        case: Primary,
        pin: 22,
    };
    let send = Export {
        case: Primary,
        pin: 22,
    };
    decision(&mut l, at(1, 0), open, "pinned");
    decision(&mut l, at(2, 1), open, "already_recorded");
    decision(
        &mut l,
        at(3, 2),
        Export {
            case: Source,
            pin: 22,
        },
        "conflict",
    );
    decision(&mut l, at(4, 3), Delete { case: Primary }, "deleted");
    decision(&mut l, at(5, 4), send, "suppressed");
    decision(
        &mut l,
        at(6, 5),
        Retire { version: PrivateV1 },
        "active_pin",
    );
    decision(
        &mut l,
        at(7, 6),
        Unpin {
            case: Primary,
            pin: 22,
        },
        "released",
    );
    decision(
        &mut l,
        at(8, 7),
        Retire { version: PrivateV1 },
        "retirement_recorded",
    );
    assert_eq!(
        l.receipts[3].retirement.as_ref().unwrap().settled_pins,
        [(22, 7)]
    );
    decision(&mut l, at(9, 8), open, "suppressed");
}

#[test]
fn pending_and_completed_exports_cannot_be_reissued_by_recovery() {
    let mut l = Ledger::default();
    let send = Export {
        case: Source,
        pin: 1,
    };
    let pending = Export {
        case: Derived,
        pin: 2,
    };
    decision(&mut l, at(1, 0), send, "unknown_pin");
    decision(
        &mut l,
        at(2, 1),
        Pin {
            case: Source,
            pin: 1,
        },
        "pinned",
    );
    decision(&mut l, at(3, 1), send, "need_coverage");
    decision(&mut l, at(4, 2), send, "exported");
    decision(&mut l, at(5, 3), send, "need_coverage");
    decision(&mut l, at(6, 4), send, "prior_export");
    decision(
        &mut l,
        at(7, 6),
        Pin {
            case: Derived,
            pin: 2,
        },
        "pinned",
    );
    decision(&mut l, at(8, 7), Restore { history: Complete }, "isolated");
    decision(
        &mut l,
        newer(9, 8),
        Reconcile { history: Complete },
        "reconciled",
    );
    decision(&mut l, newer(10, 9), pending, "restart");
    decision(&mut l, newer(11, 10), send, "prior_export");
    decision(
        &mut l,
        newer(12, 11),
        Pin {
            case: Derived,
            pin: 2,
        },
        "restart",
    );
}

#[test]
fn unknown_or_missing_history_stays_isolated_despite_late_coverage() {
    for (history, closed, reason) in [(Missing, 1, "missing_history"), (Complete, 0, "uncertain")] {
        let mut l = Ledger::default();
        decision(&mut l, at(1, 0), Delete { case: Primary }, "deleted");
        decision(&mut l, at(2, closed), Restore { history }, "isolated");
        decision(&mut l, newer(3, 2), Reconcile { history: Complete }, reason);
        decision(
            &mut l,
            newer(4, 3),
            Restore { history: Complete },
            "need_replay",
        );
        decision(
            &mut l,
            newer(5, 4),
            Inspect { case: Primary },
            "need_replay",
        );
        decision(
            &mut l,
            newer(6, 5),
            Inspect { case: Independent },
            "need_replay",
        );
    }
}

#[test]
fn stale_cancelled_ambiguous_and_malformed_inputs_never_mutate() {
    let mut l = Ledger::default();
    let pin = Pin {
        case: Primary,
        pin: 512,
    };
    let send = Export {
        case: Primary,
        pin: 512,
    };
    let start = LocalContext {
        generation: 2,
        ..newer(3, 1)
    };
    decision(&mut l, start, pin, "pinned");
    decision(&mut l, start, pin, "stale");
    decision(&mut l, at(4, 3), send, "stale");
    decision(&mut l, newer(4, 3), send, "stale");
    decision(
        &mut l,
        LocalContext {
            cancelled: true,
            position: 4,
            ..start
        },
        send,
        "cancelled",
    );
    decision(
        &mut l,
        LocalContext {
            epoch: 3,
            ..at(5, 4)
        },
        send,
        "restart",
    );
    let before = l.clone();
    for id in [0, 513, u16::MAX] {
        assert!(
            l.apply(
                &Pin {
                    case: Primary,
                    pin: id
                },
                &at(4, 2)
            )
            .is_err()
        );
    }
    assert!(l.apply(&pin, &at(4, 4)).is_err());
    assert_eq!(before, l);
    assert!(
        serde_json::from_str::<Action>(r#"{"action":"delete","case":"primary","path":"x"}"#)
            .is_err()
    );
    assert!(serde_json::from_str::<Action>(r#"{"action":"delete","case":"arbitrary"}"#).is_err());
}

#[test]
fn trace_ranges_cover_both_ends_and_reject_regressions() {
    let step = Step {
        epoch: 1,
        covered: 0,
        operation: Inspect { case: Primary },
        expect: Outcome::Available,
    };
    for count in [0, 1, 64, 65] {
        let result = evaluate(&Input {
            steps: vec![step.clone(); count],
        });
        assert_eq!(result.is_ok(), (1..=64).contains(&count));
    }
    for (index, epoch, covered) in [(0, 0, 0), (0, 1, 1), (2, 1, 0), (2, 1, 1)] {
        let mut input = Input {
            steps: vec![step.clone(); 3],
        };
        input.steps[1].epoch = 2;
        input.steps[1].covered = 1;
        input.steps[index].epoch = epoch;
        input.steps[index].covered = covered;
        assert!(evaluate(&input).is_err());
    }
}

#[test]
fn open_custody_is_independent_of_coverage_and_accepted_retirements() {
    assert!(!Ledger::default().pending());
    let mut l = erased();
    assert!(!l.pending());
    decision(&mut l, at(3, 2), Inspect { case: Independent }, "available");
    assert!(!l.pending());
    for (operation, code) in [
        (Lose { version: SourceV1 }, "loss_recorded"),
        (LoseManifest { case: Source }, "manifest_lost"),
        (
            Pin {
                case: Derived,
                pin: 7,
            },
            "pinned",
        ),
        (Restore { history: Missing }, "isolated"),
        (Restore { history: Complete }, "isolated"),
    ] {
        let mut ledger = l.clone();
        decision(&mut ledger, at(3, 2), operation, code);
        assert!(ledger.pending(), "{operation:?}");
        let bytes = serde_json::to_vec(&ledger).unwrap();
        let reopened: Ledger = serde_json::from_slice(&bytes).unwrap();
        assert!(reopened.pending());
    }
    l.receipts[1].context.epoch = 0;
    assert!(l.check().is_err());
    assert!(l.pending());
}

#[test]
fn cancellation_only_drains_exact_live_pins_without_disclosing_other_bindings() {
    let mut l = Ledger::default();
    decision(
        &mut l,
        at(1, 0),
        Pin {
            case: Primary,
            pin: 1,
        },
        "pinned",
    );
    decision(
        &mut l,
        at(2, 1),
        Pin {
            case: Derived,
            pin: 2,
        },
        "pinned",
    );
    decision(&mut l, at(3, 2), Delete { case: Primary }, "deleted");
    let cancelled = |position| LocalContext {
        cancelled: true,
        ..at(position, 5)
    };
    let release = Unpin {
        case: Primary,
        pin: 1,
    };
    for operation in [
        Unpin {
            case: Independent,
            pin: 1,
        },
        Unpin {
            case: Primary,
            pin: 10,
        },
        Pin {
            case: Source,
            pin: 3,
        },
        Export {
            case: Derived,
            pin: 2,
        },
        Inspect { case: Independent },
        Retrieve {
            case: Independent,
            version: SourceV2,
        },
        Delete { case: Source },
        Retire { version: PrivateV1 },
        Reclaim { version: PrivateV1 },
        Restore { history: Complete },
        Reconcile { history: Complete },
        Lose { version: SourceV1 },
        LoseManifest { case: Independent },
    ] {
        decision(&mut l, cancelled(6), operation, "cancelled");
        assert!(l.pending());
    }
    decision(&mut l, cancelled(6), release, "released");
    assert!(l.pending());
    decision(&mut l, cancelled(7), release, "cancelled");
    decision(&mut l, at(7, 5), Inspect { case: Independent }, "stale");
    decision(
        &mut l,
        cancelled(7),
        Unpin {
            case: Derived,
            pin: 2,
        },
        "released",
    );
    assert!(!l.pending());
    let reopened: Ledger = serde_json::from_slice(&serde_json::to_vec(&l).unwrap()).unwrap();
    reopened.check().unwrap();
    assert!(!reopened.pending());
}

#[test]
fn recovery_retires_interrupted_readers_but_preserves_unresolved_loss() {
    for loss in [false, true] {
        let mut ledger = Ledger::default();
        decision(
            &mut ledger,
            at(1, 0),
            Pin {
                case: Primary,
                pin: 8,
            },
            "pinned",
        );
        if loss {
            decision(
                &mut ledger,
                at(2, 1),
                Lose { version: SourceV1 },
                "loss_recorded",
            );
        }
        decision(
            &mut ledger,
            at(3, 2),
            Restore { history: Complete },
            "isolated",
        );
        assert!(ledger.pending());
        decision(
            &mut ledger,
            newer(4, 3),
            Reconcile { history: Complete },
            "reconciled",
        );
        assert_eq!(ledger.pending(), loss);
        decision(
            &mut ledger,
            newer(5, 4),
            Export {
                case: Primary,
                pin: 8,
            },
            "restart",
        );
        decision(
            &mut ledger,
            newer(6, 5),
            Inspect { case: Independent },
            "available",
        );
    }
}

#[test]
fn team_coverage_cannot_close_a_stranded_pin_or_missing_history() -> Result<()> {
    use crate::team::{
        self,
        Operation::{Cancel, Cover, Retention},
        Request,
    };
    let request = |request| Request::new(Retention { request });
    let mut trace = team::Input {
        requests: vec![
            request(Pin {
                case: Primary,
                pin: 7,
            }),
            Request::new(Cancel),
            Request::new(Cover { through: 2 }),
        ],
    };
    assert_eq!(team::evaluate(&trace)?.grade, Grade::Hold);
    trace.requests.push(request(Unpin {
        case: Primary,
        pin: 7,
    }));
    assert_eq!(team::evaluate(&trace)?.grade, Grade::Hold);
    trace.requests.push(Request::new(Cover { through: 4 }));
    assert_eq!(team::evaluate(&trace)?.grade, Grade::Clear);
    let isolated = team::Input {
        requests: vec![
            request(Restore { history: Missing }),
            Request::new(Cover { through: 1 }),
        ],
    };
    assert_eq!(team::evaluate(&isolated)?.grade, Grade::Hold);
    Ok(())
}

#[test]
fn transfer_abort_and_pin_release_have_independent_authority_and_receipts() -> Result<()> {
    use crate::team::{
        Actor,
        Operation::{Cancel, Cover, Retention, Revoke, Transfer},
        Request, State,
    };
    use crate::transfer::{Action as Transit, Direction::AToB};
    let mut state = State::default();
    for op in [
        Retention {
            request: Pin {
                case: Primary,
                pin: 9,
            },
        },
        Transfer {
            request: Transit::Reserve {
                id: "a".into(),
                direction: AToB,
                payload: "b".into(),
            },
        },
        Cancel,
        Transfer {
            request: Transit::Abort {
                id: "a".into(),
                direction: AToB,
                payload: "b".into(),
            },
        },
        Cover { through: 4 },
    ] {
        assert!(state.apply(&Request::new(op))?.changed);
    }
    assert!(state.transfers.drained());
    assert!(state.retention.pending());
    let release = Request::new(Retention {
        request: Unpin {
            case: Primary,
            pin: 9,
        },
    });
    let mut unauthorized = release.clone();
    unauthorized.actor = Actor::Worker;
    assert_eq!(state.apply(&unauthorized)?.code, "withheld");
    unauthorized = release.clone();
    unauthorized.authority = false;
    assert_eq!(state.apply(&unauthorized)?.code, "suspended");
    unauthorized = release.clone();
    unauthorized.epoch = 2;
    assert_eq!(state.apply(&unauthorized)?.code, "fenced");
    assert!(state.retention.pending());
    let mut revoked = state.clone();
    assert!(
        revoked
            .apply(&Request::new(Revoke {
                actor: Actor::Custodian
            }))?
            .changed
    );
    unauthorized = release.clone();
    unauthorized.grant = revoked.grant;
    assert_eq!(revoked.apply(&unauthorized)?.code, "withheld");
    assert!(revoked.retention.pending());
    assert_eq!(state.apply(&release)?.code, "released");
    assert!(!state.retention.pending());
    assert_eq!((state.position, state.covered), (6, 5));
    assert!(state.apply(&Request::new(Cover { through: 6 }))?.changed);
    assert_eq!(state.position, state.covered);
    Ok(())
}

#[test]
fn standalone_agreement_and_obligations_remain_separate() -> Result<()> {
    let metric = |study: &crate::Study, label: &str| {
        study
            .metrics
            .iter()
            .find(|m| m.label == label)
            .unwrap()
            .value
            .clone()
    };
    for (slug, obligations, changes) in [
        ("shared-held", "None open", "0"),
        ("pin-race", "None open", "1"),
        ("lost-history", "Pending", "0"),
        ("dependency-loss", "Pending", "0"),
        ("version-boundary", "None open", "0"),
        ("uncovered-work", "Pending", "0"),
    ] {
        let mut input = example(slug)?;
        let report = evaluate(&input)?;
        assert_eq!(report.grade, Grade::Clear);
        assert!(report.summary.contains("agreement only"));
        assert_eq!(
            metric(&report, "Custody obligations (unscored)"),
            obligations
        );
        assert_eq!(metric(&report, "Uncovered changes (unscored)"), changes);
        input.steps[0].expect = Outcome::Cancelled;
        let mismatch = evaluate(&input)?;
        assert_eq!(mismatch.grade, Grade::Block);
        assert_eq!(mismatch.metrics[6..], report.metrics[6..]);
    }
    Ok(())
}
