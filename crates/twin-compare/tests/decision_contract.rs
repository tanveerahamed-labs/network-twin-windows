//! Current decision contract. Keep the previous strict scores in the release
//! record. These tests operate on the actual preserved pair and on new
//! single-variable controls, without changing the historical test code.
use anyhow::Result;
use twin_compare::{
    Finding,
    Verdict::{self, Block, Clear, Hold},
    case::{Document, Evidence},
    change,
    waves::{self, Outcome},
};

fn source(data: &[u8]) -> Result<waves::Input> {
    let doc = Document::parse(data)?;
    let Evidence::Waves(w) = doc.evidence else {
        anyhow::bail!("expected wave record")
    };
    Ok(*w)
}
fn step<'a>(r: &'a waves::Report, id: &str) -> &'a waves::StepResult {
    r.steps.iter().find(|x| x.id == id).unwrap()
}

#[test]
fn duplicate_conflict_and_independent_failure_have_distinct_effects() -> Result<()> {
    let duplicate = source(include_bytes!("../../../qa/decisions/C07-a.json"))?;
    let dispute = source(include_bytes!("../../../qa/decisions/C07-b.json"))?;
    let mut control = dispute.clone();
    let second = control
        .receipts
        .iter_mut()
        .find(|x| x.id == "branch-331" && x.outcome == Outcome::Failed)
        .unwrap();
    second.outcome = Outcome::Completed;
    assert_eq!(control, duplicate);
    let one = waves::evaluate(&duplicate)?;
    assert_eq!(one.duplicates, ["branch-331"]);
    assert_eq!(
        one.receipts.iter().filter(|r| r.id == "branch-331").count(),
        1
    );
    assert_eq!(step(&one, "dependent").decision, Clear);
    assert_eq!(one.decision, Clear);
    let held = waves::evaluate(&dispute)?;
    assert_eq!(held.conflicts, ["branch-331"]);
    assert_eq!(
        held.receipts
            .iter()
            .filter(|r| r.id == "branch-331")
            .count(),
        2
    );
    for outcome in [Outcome::Completed, Outcome::Failed] {
        assert!(
            held.receipts
                .iter()
                .any(|r| r.id == "branch-331" && r.outcome == outcome)
        );
    }
    assert_eq!(held.decision, Hold);
    assert_eq!(step(&held, "dependent").decision, Hold);
    assert_eq!(step(&held, "dependent").reported, Hold);
    assert!(step(&held, "dependent").decision_at.is_none());
    assert_eq!(step(&held, "pilot"), step(&one, "pilot"));
    assert_eq!(step(&held, "independent"), step(&one, "independent"));
    let mut reverse = dispute.clone();
    reverse.receipts.reverse();
    assert_eq!(waves::evaluate(&reverse)?, held);
    for (input, local) in [(duplicate, Clear), (dispute, Hold)] {
        let mut extra = input;
        extra
            .receipts
            .iter_mut()
            .find(|r| r.id == "independent-install")
            .unwrap()
            .outcome = Outcome::Failed;
        let blocked = waves::evaluate(&extra)?;
        assert_eq!(blocked.decision, Block);
        assert_eq!(step(&blocked, "independent").decision, Block);
        assert_eq!(step(&blocked, "dependent").decision, local);
        assert_eq!(step(&blocked, "pilot").decision, Clear);
        assert!(blocked.findings.iter().any(|f| f.stage == "failure"
            && f.verdict == Block
            && f.witnesses.iter().any(|w| w == "independent-install")));
    }
    Ok(())
}

/// These are the only additional findings permitted for this fixed synthetic
/// approval. Even a matching headline fails if a shared witness is missing.
fn expected_gate(
    plan: &change::Report,
    subject: &str,
    verdict: Verdict,
    mut witnesses: Vec<String>,
) -> Finding {
    witnesses.push(plan.record.clone());
    Finding::new(
        format!("continuation-{subject}"),
        subject,
        "Continuation",
        verdict,
        if verdict == Hold {
            "The available issue-time bounds cannot establish every prerequisite."
        } else {
            "A required action was outside its review interval or depended on such an action."
        },
        witnesses,
        "Obtain a fresh complete review. Keep the original measurements attached.",
    )
}

#[test]
fn scoped_findings_match_exactly_and_only_the_saved_review_applies_approval_time() -> Result<()> {
    let plan = change::evaluate(&change::example("baseline")?)?;
    assert_eq!(plan.reviewed_at, 6);
    assert_eq!(plan.issue_before.get("pilot"), Some(&120));
    let facts = change::measurement_form(&plan, "conflicting-receipt")?;
    let plain = waves::evaluate(&facts)?;
    let governed = change::measure(&plan, &facts)?;
    assert_eq!(plain.decision, Hold);
    assert_eq!(plain.conflicts, ["pilot-install"]);
    assert_eq!(plain.findings.len(), 6);
    let mut expected = plain.clone();
    let witnesses = vec!["op-pilot-install".into(), "pilot-history".into()];
    expected
        .steps
        .iter_mut()
        .find(|s| s.id == "pilot")
        .unwrap()
        .paused_by = witnesses.clone();
    expected.findings.push(expected_gate(
        &plan,
        "dependent",
        Hold,
        vec!["pilot".into()],
    ));
    expected
        .findings
        .push(expected_gate(&plan, "pilot", Hold, witnesses));
    assert_eq!(governed, expected);
    assert_eq!(step(&governed, "independent").decision, Clear);
    // Underlying conflict persists with independent evidence of time.
    for (at, answer, n) in [(5, Block, 2), (6, Hold, 0), (11, Hold, 0)] {
        let mut f = facts.clone();
        let mut queue = f
            .receipts
            .iter()
            .find(|r| r.id == "pilot-install")
            .unwrap()
            .clone();
        queue.id = "separate-queue".into();
        queue.evidence = "recorded-by-queue".into();
        queue.outcome = Outcome::Queued;
        queue.issued_at = at;
        queue.at = at;
        f.receipts.push(queue);
        let a = change::measure(&plan, &f)?;
        assert_eq!(a.conflicts, ["pilot-install"]);
        assert_eq!(a.decision, answer);
        assert_eq!(step(&a, "pilot").decision, answer);
        assert_eq!(step(&a, "independent").decision, Clear);
        assert_eq!(
            a.findings
                .iter()
                .filter(|r| r.stage == "Continuation")
                .count(),
            n
        );
        if n == 0 {
            assert_eq!(a, waves::evaluate(&f)?);
        } else {
            assert!(a.findings.iter().any(|f| f.stage == "Continuation"
                && f.subject == "pilot"
                && f.verdict == Block
                && f.witnesses.iter().any(|w| w == "separate-queue")));
        }
    }
    Ok(())
}
