use std::{collections::BTreeSet, sync::atomic::AtomicBool};
use twin_compare::{
    Verdict::{Block, Clear, Hold},
    case::{Analysis, Direction, Document, Evidence, Output, Study},
    change,
    handoff::{self, Audience, Delivery},
    intake, workbook,
};
fn run(doc: &Document) -> Output {
    Output::evaluate(doc, &AtomicBool::new(false)).unwrap()
}
fn projection(d: &Document, scope: Audience) -> Delivery {
    let output = run(d);
    let focus = output.focus(d, None, Direction::Forward).unwrap();
    Delivery::construct(d, &output, &focus, scope, 100).unwrap()
}
#[test]
fn every_teaching_case_passes_the_real_input_contract() {
    for study in Study::ALL {
        let mut names = BTreeSet::new();
        for name in study.cases() {
            assert!(names.insert(name));
            let d = Document::example(study, name).unwrap();
            let encoded = serde_json::to_vec_pretty(&d).unwrap();
            let parse = intake::receive(intake::QUESTION, &encoded).unwrap();
            let parsed = Document::parse(&parse.normal).unwrap();
            assert_eq!(parsed, d);
            let r = run(&parsed);
            assert!(r.synthetic_only && !r.external_actions && !r.approval_to_execute);
            assert_eq!(run(&d), r);
            let next = r.guide().unwrap();
            if study != Study::Guide {
                use twin_compare::guide::Focus;
                let expected = Focus::LocalReview {
                    revision: r.revision.clone(),
                };
                assert_eq!(next.focus, expected);
                assert!(next.ranked.iter().all(|req| req.focus == expected));
                assert!(next.next.as_ref().is_none_or(|req| req.focus == expected));
            }
            let f = r.focus(&d, None, Direction::Reverse).unwrap();
            r.check_focus(&d, &f).unwrap();
            let mut changed = f.clone();
            changed.revision.push('x');
            assert!(r.check_focus(&d, &changed).is_err());
        }
    }
}
#[test]
fn a_headline_names_only_the_promise_decided_in_that_result() {
    for (study, case, title) in [
        (Study::Transition, "checkpoint-only", "Checkpoints only"),
        (
            Study::Transition,
            "temporary-broad",
            "Continuous protection",
        ),
        (Study::Strategy, "one-attempt", "Single attempt"),
        (Study::Strategy, "conditional", "Fixed action"),
        (Study::Strategy, "observed", "Decision strategy"),
    ] {
        let result = run(&Document::example(study, case).unwrap());
        assert_eq!(result.claim_title(), title);
    }
}

#[test]
fn only_the_exact_saved_change_can_receive_the_reported_history() {
    let original = run(&Document::example(Study::Change, "baseline").unwrap());
    let current = original.change().unwrap();
    let observations = change::measurement_form(current, "failed-transaction").unwrap();
    assert_eq!(current.decision, Clear);
    assert_eq!(
        change::measure(current, &observations).unwrap().decision,
        Block
    );
    let unreviewed = run(&Document::example(Study::Change, "rewritten").unwrap());
    assert!(change::measure(unreviewed.change().unwrap(), &observations).is_err());
    assert_eq!(current.recovery, Hold);
}
#[test]
fn reconcile_every_header_cell_and_child_without_promoting_edits() {
    let d = Document::example(Study::Physical, "baseline").unwrap();
    let p = projection(&d, Audience::Operator);
    let b = p.workbook.unwrap();
    assert_eq!(b.sockets.rows.len(), 144);
    assert!(b.observations.rows.len() >= 2);
    let wire = workbook::write(&b).unwrap();
    let captured = intake::receive(intake::SHEET, &wire).unwrap();
    let mut opened = serde_json::from_slice::<workbook::Workbook>(&captured.normal).unwrap();
    let compared = handoff::reconcile(&b, &opened);
    assert!(compared.matches && compared.proposal_only && !compared.transferred_authority);
    let old = opened.sockets.rows[24][0].clone();
    opened.sockets.rows[24][0] = "unexpected".into();
    let delta = handoff::reconcile(&b, &opened);
    assert_eq!(delta.missing_sockets, vec![old]);
    assert_eq!(
        (delta.matches, delta.unexpected_sockets, delta.changed_cells),
        (false, 1, 1)
    );
    let mut swapped = b.clone();
    swapped.observations.rows.swap(0, 1);
    assert!(!handoff::reconcile(&b, &swapped).matches);
    let mut edited = b.clone();
    edited.observations.columns[0] = "parent".into();
    assert_eq!(handoff::reconcile(&b, &edited).changed_cells, 1);
}
#[test]
fn limited_bytes_remain_identical_when_private_content_changes() {
    let d = Document::example(Study::Physical, "limited").unwrap();
    let view = projection(&d, Audience::Limited);
    view.check().unwrap();
    let bytes = serde_json::to_vec(&view).unwrap();
    let mut d2 = d.clone();
    d2.access.case_id = "not-for-customer".into();
    let Evidence::Physical(p) = &mut d2.evidence else {
        panic!()
    };
    p.sockets[0].label.as_mut().unwrap().value = "withheld-location".into();
    p.moves[0].owner = "withheld-owner".into();
    let changed = projection(&d2, Audience::Limited);
    assert_eq!(bytes, serde_json::to_vec(&changed).unwrap());
    assert!(view.report.decision.is_none() && view.report.focus.is_none());
    let b = view.workbook.as_ref().unwrap();
    assert!(b.observations.columns.contains(&"endpoint_ref".to_string()));
    assert!(!b.observations.columns.contains(&"address".to_string()));
    assert_eq!(
        workbook::write(b).unwrap(),
        workbook::write(changed.workbook.as_ref().unwrap()).unwrap()
    );
    let text = String::from_utf8(bytes).unwrap();
    for name in [
        "PRIVATE-LABEL",
        "Private room",
        "port-001",
        "terminal-v1",
        "rack-north",
        "test-tenant",
        "withheld-owner",
    ] {
        assert!(!text.contains(name), "{name}");
    }
}
#[test]
fn limited_approval_cannot_reveal_global_outcome_or_hidden_selection() {
    let broad = Document::example(Study::Change, "broad").unwrap();
    let narrow = Document::example(Study::Change, "baseline").unwrap();
    assert_eq!(run(&broad).decision, Block);
    assert_eq!(run(&narrow).decision, Clear);
    let shared = projection(&broad, Audience::Limited);
    assert_eq!(shared, projection(&narrow, Audience::Limited));
    assert_eq!(shared.report.rows.len(), 1);
    assert!(shared.report.decision.is_none());
    let permission = shared.report.permit;
    assert!(permission.check("customer-demo", 1, 100).is_ok());
    for (aud, v, at) in [
        ("other", 1, 100),
        ("customer-demo", 2, 100),
        ("customer-demo", 1, 99),
        ("customer-demo", 1, 1000),
    ] {
        assert!(permission.check(aud, v, at).is_err());
    }
}
#[test]
fn costs_and_saved_scope_stay_separate_from_a_page() {
    let d = Document::example(Study::Query, "truncated").unwrap();
    let answer = run(&d);
    let Analysis::Query(q) = &answer.analysis else {
        panic!()
    };
    assert!(!q.exportable);
    let f = answer.focus(&d, None, Direction::Forward).unwrap();
    assert!(Delivery::construct(&d, &answer, &f, Audience::Operator, 100).is_err());
}
