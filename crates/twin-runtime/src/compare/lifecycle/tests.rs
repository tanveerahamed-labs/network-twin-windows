use super::*;
use std::sync::atomic::AtomicBool;
use twin_compare::{
    case::{Direction, Document, Output, Study},
    change, waves,
};

fn attempt() -> Attempt<'static> {
    Attempt {
        step: "pilot",
        operation: "op-pilot-retry",
        number: 2,
        deadline: 20,
        cancelled_at: None,
        recovery: None,
    }
}

fn terminal(input: &mut waves::Input) -> &mut waves::Receipt {
    input
        .receipts
        .iter_mut()
        .find(|r| r.id == "pilot-retry")
        .unwrap()
}

fn retry(plan: &change::Report) -> Result<waves::Input> {
    let mut input = change::measurement_form(plan, "retry-success")?;
    let completion = terminal(&mut input);
    completion.at = 18;
    let mut queued = completion.clone();
    queued.id = "retry-queued".into();
    queued.at = queued.issued_at;
    queued.outcome = Outcome::Queued;
    queued.evidence = "queue-entry".into();
    input.receipts.push(queued);
    Ok(input)
}

fn fixture() -> Result<(change::Report, waves::Input)> {
    let plan = change::evaluate(&change::example("baseline")?)?;
    let input = retry(&plan)?;
    Ok((plan, input))
}

fn measure(plan: &change::Report, input: &waves::Input) -> Result<Measured> {
    Measured::from_evidence(&plan.record, plan, input)
}

#[test]
fn recorded_cancellation_orders_publication_independently_of_notification() -> Result<()> {
    let (plan, input) = fixture()?;
    let measured = measure(&plan, &input)?;
    for (cancel, expected, at, receipt) in [
        (17, Status::Cancelled, 17, None),
        (19, Status::Completed, 18, Some("pilot-retry")),
    ] {
        let query = Attempt {
            cancelled_at: Some(cancel),
            ..attempt()
        };
        let answer = measured.replay_attempt(query)?;
        assert_eq!(
            (answer.status, answer.at, answer.receipt),
            (expected, Some(at), receipt)
        );
        assert!(!answer.can_execute);
        // Notification time belongs to the consumer's envelope. It has no
        // place in the replay request or the bound evidence.
        let notify = |when| {
            measured
                .replay_attempt(query)?
                .present("Retry", Direction::Forward, Some(when))
        };
        let early = notify(19)?;
        let late = notify(70)?;
        assert_ne!(early.notified_at, late.notified_at);
        assert_ne!(early.notice_lag, late.notice_lag);
        assert_eq!(early.assessment, late.assessment);
        assert!(notify(15).is_err());
    }
    Ok(())
}

#[test]
fn conflicting_sequence_and_exclusive_deadline_do_not_publish_success() -> Result<()> {
    let (plan, mut input) = fixture()?;
    let measured = measure(&plan, &input)?;
    let tied = measured.replay_attempt(Attempt {
        cancelled_at: Some(18),
        ..attempt()
    })?;
    assert_eq!(
        (tied.status, tied.owner_acceptance),
        (Status::Unverified, Hold)
    );
    for (event, expected) in [
        (19, Status::Completed),
        (20, Status::TimedOut),
        (21, Status::TimedOut),
    ] {
        terminal(&mut input).at = event;
        let measured = measure(&plan, &input)?;
        let replay = measured.replay_attempt(attempt())?;
        assert_eq!((replay.status, replay.at), (expected, Some(event.min(20))));
    }
    Ok(())
}

#[test]
fn delivery_cut_excludes_the_future_then_admits_the_original_event() -> Result<()> {
    let (plan, mut input) = fixture()?;
    terminal(&mut input).received_at = Some(30);
    let query = Attempt {
        cancelled_at: Some(19),
        ..attempt()
    };
    for (cut, expected, at, known) in [
        (17, Status::Pending, None, 16),
        (19, Status::Cancelled, Some(19), 19),
        (29, Status::Cancelled, Some(19), 19),
        (30, Status::Completed, Some(18), 30),
    ] {
        input.as_of = cut;
        let measured = measure(&plan, &input)?;
        let replay = measured.replay_attempt(query)?;
        assert_eq!(
            (replay.status, replay.at, replay.known_at),
            (expected, at, Some(known))
        );
    }
    Ok(())
}

#[test]
fn completion_belongs_to_the_exact_attempt_in_either_investigation_direction() -> Result<()> {
    let document = Document::example(Study::Change, "baseline")?;
    let output = Output::evaluate(&document, &AtomicBool::new(false))?;
    let plan = output.change()?;
    let mut facts = retry(plan)?;
    let original = facts.clone();
    for (number, status, acceptance) in
        [(2, Status::Completed, Clear), (1, Status::Unverified, Hold)]
    {
        terminal(&mut facts).attempt = number;
        let measured = Measured::from_evidence(&output.revision, plan, &facts)?;
        let forward = output.focus(&document, None, Direction::Forward)?;
        let a = measured.replay_attempt(attempt())?;
        let reverse = output.focus(&document, None, Direction::Reverse)?;
        let b = measured.replay_attempt(attempt())?;
        assert_ne!(forward, reverse);
        assert_eq!(a, b);
        assert_eq!((a.status, a.owner_acceptance), (status, acceptance));
    }
    terminal(&mut facts).attempt = 2;
    assert_eq!(facts, original);
    Ok(())
}

#[test]
fn owner_vote_for_another_attempt_does_not_supply_current_acceptance() -> Result<()> {
    let (plan, mut input) = fixture()?;
    let old = change::measurement_form(&plan, "baseline")?;
    let candidate = |p: &&waves::Checkpoint| p.step == "pilot" && p.phase == Phase::Candidate;
    let prior_vote = old
        .checkpoints
        .iter()
        .find(candidate)
        .unwrap()
        .acceptance
        .as_ref()
        .unwrap();
    let current = input
        .checkpoints
        .iter_mut()
        .find(|p| p.step == "pilot" && p.phase == Phase::Candidate)
        .unwrap();
    let vote = current.acceptance.as_mut().unwrap();
    assert_ne!(vote.result, prior_vote.result);
    vote.result.clone_from(&prior_vote.result);
    let measured = measure(&plan, &input)?;
    let replay = measured.replay_attempt(attempt())?;
    assert_eq!(
        (replay.status, replay.owner_acceptance),
        (Status::Completed, Hold)
    );
    Ok(())
}

fn recovery(expected_version: u64) -> Attempt<'static> {
    Attempt {
        recovery: Some(RecoveryCheck {
            current_version: 8,
            expected_version,
        }),
        ..attempt()
    }
}

fn pilot_history(input: &mut waves::Input) -> &mut waves::History {
    input
        .histories
        .iter_mut()
        .find(|h| h.step == "pilot")
        .unwrap()
}

fn failed_attempt() -> Result<(change::Report, waves::Input)> {
    let (plan, mut input) = fixture()?;
    terminal(&mut input).outcome = Outcome::Failed;
    pilot_history(&mut input).at = 19;
    pilot_history(&mut input).state_version = Some(8);
    Ok((plan, input))
}

fn check_recovery(plan: &change::Report, input: &waves::Input, expected: Verdict) -> Result<()> {
    let measured = measure(plan, input)?;
    let result = measured.replay_attempt(recovery(8))?;
    assert_eq!(result.status, Status::Failed);
    assert_eq!(result.recovery_precondition, Some(expected));
    assert!(!result.can_execute);
    Ok(())
}

#[test]
fn recovery_compares_the_exact_version_without_mutating_any_state() -> Result<()> {
    let (plan, input) = failed_attempt()?;
    let mut measured = measure(&plan, &input)?;
    let original = measured.clone();
    for (expected, verdict) in [(8, Clear), (7, Hold)] {
        let result = measured.replay_attempt(recovery(expected))?;
        assert_eq!(
            (result.status, result.recovery_precondition),
            (Status::Failed, Some(verdict))
        );
        assert!(!result.can_execute);
        assert_eq!(measured, original);
        let projection = serde_json::to_vec(&result)?;
        let label = &mut measured.comparison[0].next;
        let previous = std::mem::replace(label, "Review recovery".into());
        assert_eq!(
            projection,
            serde_json::to_vec(&measured.replay_attempt(recovery(expected))?)?
        );
        measured.comparison[0].next = previous;
        assert_eq!(measured, original);
    }
    Ok(())
}

#[test]
fn unknown_work_holds_only_after_trusted_scoped_history_arrives() -> Result<()> {
    let (plan, mut input) = failed_attempt()?;
    let mut extra = pilot_history(&mut input).clone();
    extra.id = "additional-work".into();
    extra.at = 22;
    extra.received_at = Some(90);
    extra.operations.push(waves::Operation {
        id: "missing-lineage".into(),
        terminal: Clear,
        children_settled: Clear,
    });
    input.histories.push(extra.clone());
    input.as_of = 89;
    check_recovery(&plan, &input, Clear)?;
    input.as_of = 90;
    check_recovery(&plan, &input, Hold)?;
    let mut later = pilot_history(&mut input).clone();
    later.id = "later-omission".into();
    later.at = 24;
    input.histories.push(later);
    check_recovery(&plan, &input, Hold)?;
    input.histories.retain(|h| h.id != extra.id);
    let mut other_epoch = extra.clone();
    other_epoch.scope.epoch += 1;
    other_epoch.id = "other-epoch".into();
    input.histories.push(other_epoch);
    extra.observer = "different-observer".into();
    input.histories.push(extra);
    check_recovery(&plan, &input, Clear)?;
    Ok(())
}

#[test]
fn version_match_requires_one_complete_post_receipt_history() -> Result<()> {
    let (plan, input) = failed_attempt()?;
    for case in 0..6 {
        let mut facts = input.clone();
        let history = pilot_history(&mut facts);
        match case {
            0 => history.at = 18,
            1 => history.complete = false,
            2 => history.operations[0].terminal = Hold,
            3 => history.operations[0].children_settled = Hold,
            4 => {
                let mut conflict = history.clone();
                conflict.id = "contradictory-history".into();
                conflict.operations[0].terminal = Hold;
                facts.histories.push(conflict);
                facts.histories.reverse();
            }
            _ => facts.histories.retain(|h| h.step != "pilot"),
        }
        check_recovery(&plan, &facts, Hold)?;
    }
    let mut contradiction = input.clone();
    let mut later = terminal(&mut contradiction).clone();
    later.id = "contradictory-completion".into();
    later.at = 19;
    later.outcome = Outcome::Completed;
    contradiction.receipts.push(later);
    pilot_history(&mut contradiction).at = 20;
    check_recovery(&plan, &contradiction, Hold)?;
    Ok(())
}

#[test]
fn child_needs_explicit_terminal_and_descendant_settlement() -> Result<()> {
    let (plan, mut input) = failed_attempt()?;
    let mut child = terminal(&mut input).clone();
    child.id = "child-queued".into();
    child.parent = Some(child.operation.clone());
    child.operation = "retry-child".into();
    child.issued_at = 17;
    child.outcome = Outcome::Queued;
    input.receipts.push(child);
    check_recovery(&plan, &input, Hold)?;
    for (terminal, children_settled, expected) in [
        (Hold, Clear, Hold),
        (Clear, Hold, Hold),
        (Clear, Clear, Clear),
    ] {
        pilot_history(&mut input).operations.push(waves::Operation {
            id: "retry-child".into(),
            terminal,
            children_settled,
        });
        check_recovery(&plan, &input, expected)?;
        pilot_history(&mut input).operations.pop();
    }
    Ok(())
}

fn add_child(input: &mut waves::Input, parent: &str, operation: &str, issued: u64) {
    let mut child = input
        .receipts
        .iter()
        .find(|r| r.operation == parent)
        .unwrap()
        .clone();
    child.id = format!("receipt-{operation}");
    child.operation = operation.into();
    child.parent = Some(parent.into());
    child.issued_at = issued;
    child.at = issued;
    child.outcome = Outcome::Queued;
    child.evidence = format!("evidence-{operation}");
    let history = input
        .histories
        .iter_mut()
        .find(|h| h.step == child.step)
        .unwrap();
    history.operations.push(waves::Operation {
        id: operation.into(),
        terminal: Clear,
        children_settled: Clear,
    });
    input.receipts.push(child);
}

fn failed_root() -> Result<(change::Report, waves::Input, Attempt<'static>)> {
    let plan = change::evaluate(&change::example("baseline")?)?;
    let mut input = change::measurement_form(&plan, "baseline")?;
    input
        .checkpoints
        .retain(|p| p.step != "pilot" || p.phase == Phase::Before);
    let root = input
        .receipts
        .iter_mut()
        .find(|r| r.step == "pilot")
        .unwrap();
    root.operation = "I".into();
    root.issued_at = 20;
    root.at = 25;
    root.outcome = Outcome::Failed;
    let history = pilot_history(&mut input);
    history.at = 35;
    history.state_version = Some(8);
    history.operations[0].id = "I".into();
    add_child(&mut input, "I", "C", 22);
    let query = Attempt {
        operation: "I",
        number: 1,
        deadline: 29,
        ..recovery(8)
    };
    Ok((plan, input, query))
}

#[test]
fn settled_children_cannot_erase_effects_at_or_after_the_root_failure() -> Result<()> {
    let (plan, base, query) = failed_root()?;
    for nested in [false, true] {
        let mut input = base.clone();
        if nested {
            add_child(&mut input, "I", "sibling", 21);
            add_child(&mut input, "C", "grandchild", 23);
        }
        for outcome in [Outcome::EffectObserved, Outcome::Completed] {
            for (at, expected) in [(24, Clear), (25, Hold), (30, Hold)] {
                let child = input.receipts.last_mut().unwrap();
                child.at = at;
                child.outcome = outcome;
                let measured = measure(&plan, &input)?;
                let replay = measured.replay_attempt(query)?;
                assert_eq!((replay.status, replay.at), (Status::Failed, Some(25)));
                assert_eq!(
                    replay.recovery_precondition,
                    Some(expected),
                    "{nested} {outcome:?} {at}"
                );
                assert!(!replay.can_execute);
            }
        }
    }
    Ok(())
}

#[test]
fn child_effect_applies_at_knowledge_cut_and_only_in_its_target_scope() -> Result<()> {
    let (plan, mut input, query) = failed_root()?;
    let mut late = input.receipts.last().unwrap().clone();
    late.id = "effect-C".into();
    late.at = 30;
    late.received_at = Some(90);
    late.outcome = Outcome::EffectObserved;
    input.receipts.push(late);
    add_child(&mut input, "op-independent-install", "other-child", 22);
    let other = input.receipts.last_mut().unwrap();
    other.at = 30;
    other.outcome = Outcome::EffectObserved;
    input
        .histories
        .iter_mut()
        .find(|h| h.step == "independent")
        .unwrap()
        .at = 35;
    input.receipts.reverse();
    for (cut, expected) in [(89, Clear), (90, Hold)] {
        input.as_of = cut;
        let measured = measure(&plan, &input)?;
        let replay = measured.replay_attempt(query)?;
        assert_eq!(
            (replay.status, replay.recovery_precondition),
            (Status::Failed, Some(expected))
        );
    }
    Ok(())
}

#[test]
fn unbound_or_mixed_child_lineage_cannot_establish_a_recovery_target() -> Result<()> {
    let (plan, base, query) = failed_root()?;
    for case in 0..3 {
        let mut input = base.clone();
        let child = input.receipts.last_mut().unwrap();
        match case {
            0 => child.parent = Some("unknown".into()),
            1 => child.attempt = 2,
            _ => child.action = Action::Compensate,
        }
        let measured = measure(&plan, &input)?;
        let replay = measured.replay_attempt(query)?;
        assert_eq!(
            (replay.status, replay.recovery_precondition),
            (Status::Unverified, Some(Hold))
        );
    }
    Ok(())
}

#[test]
fn earlier_attempt_child_can_still_affect_the_same_target() -> Result<()> {
    let (plan, mut input) = failed_attempt()?;
    pilot_history(&mut input).at = 35;
    add_child(&mut input, "op-pilot-install", "old-child", 13);
    check_recovery(&plan, &input, Clear)?;
    let child = input.receipts.last_mut().unwrap();
    child.at = 30;
    child.outcome = Outcome::EffectObserved;
    check_recovery(&plan, &input, Hold)?;
    Ok(())
}

#[test]
fn duplicate_old_failure_cannot_release_a_new_attempt_or_satisfy_its_completion() -> Result<()> {
    let (plan, mut input) = fixture()?;
    input.receipts.retain(|r| r.id != "pilot-retry");
    let old = input
        .receipts
        .iter_mut()
        .find(|r| r.id == "pilot-install")
        .unwrap();
    old.outcome = Outcome::Failed;
    let mut repeat = old.clone();
    repeat.received_at = Some(19);
    input.receipts.push(repeat);
    input.as_of = 19;
    let measured = measure(&plan, &input)?;
    assert_eq!(measured.review.duplicates, ["pilot-install"]);
    let old = measured.replay_attempt(Attempt {
        operation: "op-pilot-install",
        number: 1,
        ..recovery(8)
    })?;
    let current = measured.replay_attempt(recovery(8))?;
    assert_eq!(
        (old.status, old.recovery_precondition),
        (Status::Failed, Some(Hold))
    );
    assert_eq!(
        (current.status, current.recovery_precondition),
        (Status::Pending, Some(Hold))
    );
    Ok(())
}

#[test]
fn scope_conflicts_and_invalid_clocks_fail_closed() -> Result<()> {
    let (plan, mut input) = fixture()?;
    terminal(&mut input).outcome = Outcome::Failed;
    let measured = measure(&plan, &input)?;
    for query in [
        Attempt {
            cancelled_at: Some(15),
            ..recovery(8)
        },
        Attempt {
            deadline: 16,
            ..recovery(8)
        },
        Attempt {
            number: 0,
            ..recovery(8)
        },
    ] {
        assert!(measured.replay_attempt(query).is_err());
    }
    let wrong_step = measured.replay_attempt(Attempt {
        step: "independent",
        ..recovery(8)
    })?;
    assert_eq!(
        (wrong_step.status, wrong_step.recovery_precondition),
        (Status::Unverified, Some(Hold))
    );
    let mut wrong_scope = input.clone();
    terminal(&mut wrong_scope).scope.epoch += 1;
    let disputed = measure(&plan, &wrong_scope)?;
    let result = disputed.replay_attempt(recovery(8))?;
    assert_eq!(
        (result.status, result.recovery_precondition),
        (Status::Unverified, Some(Hold))
    );
    terminal(&mut input).received_at = Some(17);
    assert!(measure(&plan, &input).is_err());
    Ok(())
}

#[test]
fn matching_request_parameters_cannot_supply_a_missing_controller_version() -> Result<()> {
    let (plan, mut data) = failed_attempt()?;
    for version in [None, Some(7), Some(9)] {
        pilot_history(&mut data).state_version = version;
        check_recovery(&plan, &data, Hold)?;
    }
    pilot_history(&mut data).state_version = Some(8);
    let m = measure(&plan, &data)?;
    let original = m.replay_attempt(recovery(8))?.present(
        "Restore operating state",
        Direction::Forward,
        None,
    )?;
    let renamed =
        m.replay_attempt(recovery(8))?
            .present("Recovery display", Direction::Forward, None)?;
    assert_ne!(original.display_name, renamed.display_name);
    assert_eq!(original.assessment, renamed.assessment);
    assert_eq!(original.assessment.recovery_precondition, Some(Clear));
    assert_eq!(
        m.replay_attempt(recovery(7))?.recovery_precondition,
        Some(Hold)
    );
    assert_eq!(pilot_history(&mut data).state_version, Some(8));
    Ok(())
}

#[test]
fn delayed_failure_keeps_the_original_publication_and_stops_current_acceptance() -> Result<()> {
    let plan = change::evaluate(&change::example("baseline")?)?;
    let mut facts = change::measurement_form(&plan, "delayed-receipt-before")?;
    let after = change::measurement_form(&plan, "delayed-receipt-after")?;
    let query = Attempt {
        operation: "op-pilot-install",
        number: 1,
        ..attempt()
    };
    assert_eq!(facts.as_of, 89);
    let early = measure(&plan, &facts)?;
    let first = early.replay_attempt(query)?;
    assert_eq!(
        (
            first.status,
            first.at,
            first.owner_acceptance,
            first.step_continuation
        ),
        (Status::Completed, Some(12), Clear, Clear)
    );
    assert!(first.mandatory_failures.is_empty());
    facts.as_of = 90;
    assert_eq!(facts, after);
    let late = measure(&plan, &facts)?;
    let next = late.replay_attempt(query)?;
    assert_eq!(next.status, first.status);
    assert_eq!(next.receipt, first.receipt);
    assert_eq!(next.checkpoint_acceptance, Clear);
    assert_eq!(next.owner_acceptance, Hold);
    assert_eq!(next.step_continuation, twin_compare::Verdict::Block);
    assert_eq!(next.mandatory_failures.len(), 1);
    let witness = next.mandatory_failures[0];
    assert_eq!(
        (witness.id.as_str(), witness.at, witness.received_at),
        ("pilot-failure", 16, Some(90))
    );
    assert_eq!(first, early.replay_attempt(query)?);
    Ok(())
}

#[test]
fn disputed_earlier_installation_does_not_hide_an_independent_failed_retry() -> Result<()> {
    let (plan, mut facts) = fixture()?;
    terminal(&mut facts).outcome = Outcome::Failed;
    let original = facts
        .receipts
        .iter()
        .find(|r| r.id == "pilot-install")
        .unwrap()
        .clone();
    let mut dispute = original;
    dispute.evidence = "changed-evidence".into();
    dispute.received_at = Some(90);
    facts.receipts.push(dispute);
    for cut in [89, 90] {
        facts.as_of = cut;
        let measured = measure(&plan, &facts)?;
        assert_eq!(measured.review.conflicts.is_empty(), cut == 89);
        let step = measured
            .review
            .steps
            .iter()
            .find(|s| s.id == "pilot")
            .unwrap();
        assert_eq!(step.decision, Verdict::Block);
        let replay = measured.replay_attempt(recovery(8))?;
        assert_eq!(replay.step_continuation, step.decision);
        assert_eq!(replay.mandatory_failures.len(), 1);
        assert_eq!(replay.mandatory_failures[0].id, "pilot-retry");
        assert_eq!(
            replay.status,
            if cut == 89 {
                Status::Failed
            } else {
                Status::Unverified
            }
        );
        assert_eq!(replay.recovery_precondition, Some(Hold));
        assert!(!replay.can_execute);
        let wrong = measured.replay_attempt(Attempt {
            number: 1,
            ..attempt()
        })?;
        assert_eq!(wrong.status, Status::Unverified);
        assert!(wrong.mandatory_failures.is_empty());
        let unrelated = measured.replay_attempt(Attempt {
            operation: "op-absent",
            ..attempt()
        })?;
        assert!(unrelated.mandatory_failures.is_empty());
        let mut reordered = facts.clone();
        reordered.receipts.reverse();
        assert_eq!(
            measure(&plan, &reordered)?.replay_attempt(recovery(8))?,
            replay
        );
    }
    let mut contested = terminal(&mut facts).clone();
    contested.outcome = Outcome::Completed;
    facts.receipts.push(contested);
    let measured = measure(&plan, &facts)?;
    let disputed = measured.replay_attempt(recovery(8))?;
    assert!(disputed.mandatory_failures.is_empty());
    assert_eq!(disputed.step_continuation, Hold);
    assert_eq!(disputed.owner_acceptance, Hold);
    Ok(())
}

#[test]
fn disputed_history_does_not_confirm_recovery_or_erase_a_failed_action() -> Result<()> {
    let plan = change::evaluate(&change::example("reviewed-checks")?)?;
    let mut facts = change::measurement_form(&plan, "check-clean")?;
    facts
        .receipts
        .iter_mut()
        .find(|r| r.id == "pilot-install")
        .unwrap()
        .outcome = Outcome::Failed;
    pilot_history(&mut facts).state_version = Some(8);
    let query = Attempt {
        operation: "op-pilot-install",
        number: 1,
        ..recovery(8)
    };
    let control = measure(&plan, &facts)?;
    assert_eq!(
        control.replay_attempt(query)?.recovery_precondition,
        Some(Clear)
    );
    let check = facts
        .check_receipts
        .iter_mut()
        .find(|r| r.id == "pilot-before-check")
        .unwrap();
    check.id = "pilot-history".into();
    check.received_at = Some(90);
    for cut in [89, 90] {
        facts.as_of = cut;
        let measured = measure(&plan, &facts)?;
        assert_eq!(measured.review.conflicts.is_empty(), cut == 89);
        let replay = measured.replay_attempt(query)?;
        assert_eq!(replay.status, Status::Failed);
        assert_eq!(replay.step_continuation, Verdict::Block);
        assert_eq!(replay.mandatory_failures.len(), 1);
        assert!(!replay.can_execute);
        assert_eq!(
            replay.recovery_precondition,
            Some(if cut == 89 { Clear } else { Hold })
        );
    }
    Ok(())
}
