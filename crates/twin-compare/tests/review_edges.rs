//! Counterexamples raised during review. These are ordinary synthetic
//! documents, not expectations embedded in the evaluator.
use std::sync::atomic::AtomicBool;
use twin_compare::{
    Verdict::{Block, Clear, Hold},
    case::{Analysis, Direction, Document, Evidence, Output, Study},
    handoff::{Audience, Delivery},
    ledger,
    waves::{self, Outcome, Phase},
};
fn run(doc: &Document) -> Output {
    Output::evaluate(doc, &AtomicBool::new(false)).unwrap()
}
fn project(doc: &Document, scope: Audience, clock: u64) -> anyhow::Result<Delivery> {
    let out = run(doc);
    let focus = out.focus(doc, None, Direction::Forward)?;
    let view = Delivery::construct(doc, &out, &focus, scope, clock)?;
    view.check()?;
    Ok(view)
}

#[test]
fn operator_claim_never_upgrades_a_checkpoint_or_a_single_attempt() {
    for (study, id, claim) in [
        (Study::Transition, "checkpoint-only", "Checkpoints only"),
        (
            Study::Transition,
            "temporary-broad",
            "Continuous protection",
        ),
        (Study::Strategy, "conditional", "Fixed action"),
        (Study::Strategy, "one-attempt", "Single attempt"),
        (Study::Strategy, "observed", "Decision strategy"),
    ] {
        let doc = Document::example(study, id).unwrap();
        let received = project(&doc, Audience::Operator, 100).unwrap().report;
        assert_eq!(received.scope_label, claim);
        if id == "checkpoint-only" {
            let ctx = received.transition.unwrap();
            assert_eq!(received.decision, Some(Clear));
            assert_eq!(
                (ctx.checkpoints, ctx.continuous, ctx.actual_delivery),
                (Clear, Block, Hold)
            );
        }
    }
}

#[test]
fn query_permit_ends_at_the_first_exclusive_boundary() {
    for (outer, grant, question) in [(1000, 220, 230), (1000, 230, 220), (220, 230, 240)] {
        let mut d = Document::example(Study::Query, "baseline").unwrap();
        d.access.grant_until = outer;
        let Evidence::Query(q) = &mut d.evidence else {
            unreachable!()
        };
        q.grant.expires_at = grant;
        q.question.expires_at = question;
        let p = project(&d, Audience::Operator, 100).unwrap().report.permit;
        assert_eq!(p.until, 220);
        assert!(p.check("local-operator", 1, 219).is_ok());
        assert!(p.check("local-operator", 1, 220).is_err());
        assert!(project(&d, Audience::Operator, 220).is_err());
    }
}

#[test]
fn closed_zero_and_missing_grants_have_different_results() {
    let mut d = Document::example(Study::Ledger, "membership-total").unwrap();
    let Evidence::Ledger(i) = &mut d.evidence else {
        unreachable!()
    };
    i.rows.retain(|row| row.role == ledger::Role::Inventory);
    assert!(project(&d, Audience::Limited, 100).is_err());
    let Evidence::Ledger(i) = &mut d.evidence else {
        unreachable!()
    };
    i.grants.retain(|g| g.role == ledger::Role::Inventory);
    let released = project(&d, Audience::Limited, 100).unwrap().report;
    assert_eq!(released.membership_total.unwrap().value, 0);
    assert!(released.ledger.is_none() && released.rows.is_empty());
    let Evidence::Ledger(i) = &mut d.evidence else {
        unreachable!()
    };
    i.complete = false;
    assert!(project(&d, Audience::Limited, 100).is_err());
}

#[test]
fn equal_counts_are_insufficient_when_authorized_members_differ() {
    let mut left = ledger::example("additional-member").unwrap();
    let mut right = left.clone();
    left.grants.retain(|g| g.local_row != "L01");
    right.grants.retain(|g| g.local_row != "L02");
    let a = ledger::evaluate(&left).unwrap().projection.unwrap();
    let b = ledger::evaluate(&right).unwrap().projection.unwrap();
    assert_eq!(a.membership.len(), b.membership.len());
    assert_eq!(
        ledger::compare_export_scope((&left, &a), (&right, &b)).unwrap(),
        Block
    );
    left.grants.reverse();
    assert_eq!(
        ledger::compare_export_scope((&left, &a), (&left, &a)).unwrap(),
        Clear
    );
}

#[test]
fn historical_votes_do_not_request_fresh_work_for_a_superseded_cut() {
    let d = Document::example(Study::Continuity, "fresh-approval").unwrap();
    let out = run(&d);
    let Analysis::Continuity(h) = &out.analysis else {
        unreachable!()
    };
    assert!(h.rows.iter().any(|r| r.decision == Hold));
    let advice = out.guide().unwrap();
    assert_eq!(advice.decision, out.decision);
    assert!(advice.ranked.is_empty() && advice.next.is_none());
    assert!(advice.findings.iter().all(|f| f.stage.contains("tick 115")));
    assert!(out.findings.len() > advice.findings.len());
}

#[test]
fn disputed_completion_does_not_establish_a_workflow_result() {
    for status in [Clear, Block] {
        let mut d = waves::example("check-clean").unwrap();
        let r = d
            .receipts
            .iter()
            .find(|r| r.id == "pilot-install")
            .unwrap()
            .clone();
        let mut disputed = r.clone();
        disputed.outcome = Outcome::Queued;
        d.receipts.push(disputed);
        d.check_receipts
            .iter_mut()
            .find(|c| c.step == "pilot" && c.phase == Phase::Candidate)
            .unwrap()
            .outcome = status;
        let pilot = |d: &waves::Input| {
            let report = waves::evaluate(d).unwrap();
            let step = report.steps.iter().find(|s| s.id == "pilot").unwrap();
            let cp = step
                .checkpoints
                .iter()
                .find(|c| c.phase == Phase::Candidate)
                .unwrap();
            (cp.reported, cp.check_receipt, step.decision)
        };
        assert_eq!(pilot(&d), (Hold, Some(Hold), Hold));
        let mut independent = r;
        independent.id = "fresh-completion".into();
        d.receipts.push(independent);
        let result = pilot(&d);
        assert_eq!((result.0, result.1), (Clear, Some(status)));
        assert_ne!(result.2, Clear);
    }
}

#[test]
fn a_grant_that_already_expired_at_its_own_query_clock_cannot_form_a_report() {
    let mut doc = Document::example(Study::Query, "baseline").unwrap();
    let Evidence::Query(q) = &mut doc.evidence else {
        unreachable!()
    };
    q.grant.expires_at = 120;
    q.question.expires_at = 130;
    assert_eq!(q.now, 180);
    let msg = Output::evaluate(&doc, &AtomicBool::new(false))
        .unwrap_err()
        .to_string();
    assert!(msg.contains("clock is not authorized"), "{msg}");
}
