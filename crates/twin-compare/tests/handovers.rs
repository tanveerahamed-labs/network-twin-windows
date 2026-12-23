use anyhow::Result;
use serde_json::json;
use std::sync::atomic::AtomicBool;
use twin_compare::{
    case::{Analysis, Direction, Document, Evidence, Output, Study},
    fingerprint,
    handoff::{Audience, Delivery, Report},
    intake, ledger,
    query::{self, Field, Filter, Value},
};

fn limited(doc: &Document) -> Result<Delivery> {
    let out = Output::evaluate(doc, &AtomicBool::new(false))?;
    let focus = out.focus(doc, None, Direction::Forward)?;
    let delivery = Delivery::construct(doc, &out, &focus, Audience::Limited, 100)?;
    delivery.check()?;
    Ok(delivery)
}

fn evidence(doc: &mut Document) -> &mut ledger::Input {
    let Evidence::Ledger(input) = &mut doc.evidence else {
        panic!("expected ledger evidence")
    };
    input
}

#[test]
fn w2_2_only_the_derived_total_and_its_permitted_label_can_leave() -> Result<()> {
    let mut doc = Document::example(Study::Ledger, "membership-total")?;
    let mut delivered = limited(&doc)?;
    let raw = serde_json::to_vec(&delivered.report)?;
    let opened = intake::receive(intake::REPORT, &raw)?;
    assert_eq!(raw, opened.normal);
    assert_eq!(serde_json::from_slice::<Report>(&raw)?, delivered.report);
    assert_eq!(
        serde_json::to_value(delivered.report.membership_total)?,
        json!({"value":12})
    );
    assert!(delivered.report.rows.is_empty() && delivered.report.ledger.is_none());
    assert!(delivered.workbook.is_none());
    for private in [
        "private-",
        "asset-",
        "unit-",
        "evidence-",
        "withheld-",
        "case-local-01",
    ] {
        assert!(!std::str::from_utf8(&raw)?.contains(private));
    }

    // Keep every other value, including the total, and supply one actual source record.
    let mut exposed = serde_json::to_value(&delivered.report)?;
    let original = &evidence(&mut doc).rows[2];
    assert_eq!(original.role, ledger::Role::Membership);
    exposed["rows"] = json!([original]);
    assert_eq!(exposed["membership_total"], json!({"value":12}));
    assert!(intake::receive(intake::REPORT, &serde_json::to_vec(&exposed)?).is_err());

    // Even a correctly encoded and freshly fingerprinted operator finding is out of scope.
    let out = Output::evaluate(&doc, &AtomicBool::new(false))?;
    let Analysis::Ledger(report) = &out.analysis else {
        unreachable!()
    };
    assert!(ledger::project(report, &doc.access.audience).is_err());
    let mut widened = delivered.clone();
    widened
        .report
        .rows
        .push(out.row("member-private-member1")?.clone());
    widened.report.revision.clear();
    widened.report.revision = fingerprint(&widened.report)?;
    assert_eq!(
        widened.report.membership_total,
        delivered.report.membership_total
    );
    assert!(
        widened
            .check()
            .unwrap_err()
            .to_string()
            .contains("outside its scope")
    );

    let mut labeled = limited(&Document::example(
        Study::Ledger,
        "membership-total-labeled",
    )?)?;
    assert_ne!(labeled.report.revision, delivered.report.revision);
    assert_eq!(
        serde_json::to_value(labeled.report.membership_total)?,
        json!({"value":12, "label":"Permitted memberships"})
    );
    delivered.report.membership_total.as_mut().unwrap().label =
        Some(ledger::TotalLabel::PermittedMemberships);
    delivered.report.revision.clear();
    labeled.report.revision.clear();
    assert_eq!(delivered, labeled);
    let mut invalid = serde_json::from_slice::<serde_json::Value>(&raw)?;
    invalid["membership_total"]["label"] = json!("private-member1");
    assert!(intake::receive(intake::REPORT, &serde_json::to_vec(&invalid)?).is_err());
    Ok(())
}

#[test]
fn total_counts_only_complete_granted_memberships_and_rechecks_the_source() -> Result<()> {
    let mut doc = Document::example(Study::Ledger, "membership-total")?;
    let before = limited(&doc)?;
    let mut hidden = evidence(&mut doc).rows[2].clone();
    hidden.id = "private-ungranted".into();
    evidence(&mut doc).rows.push(hidden);
    assert_eq!(limited(&doc)?, before);
    let out = Output::evaluate(&doc, &AtomicBool::new(false))?;
    let focus = out.focus(&doc, None, Direction::Forward)?;
    evidence(&mut doc)
        .grants
        .retain(|grant| grant.local_row != "L12");
    assert!(Delivery::construct(&doc, &out, &focus, Audience::Limited, 100).is_err());
    assert_eq!(limited(&doc)?.report.membership_total.unwrap().value, 11);

    let mut incomplete = doc.clone();
    evidence(&mut incomplete).complete = false;
    assert!(limited(&incomplete).is_err());
    let mut missing = doc.clone();
    evidence(&mut missing).rows.remove(0);
    assert!(limited(&missing).is_err());
    let mut wrong = doc.clone();
    wrong.access.audience = "M".into();
    assert!(limited(&wrong).is_err());
    doc.access.allow_export = false;
    assert!(limited(&doc).is_err());
    Ok(())
}

#[test]
fn ordinary_recipient_fields_are_canonical_and_private_edits_stay_private() -> Result<()> {
    let mut doc = Document::example(Study::Ledger, "baseline")?;
    assert!(!serde_json::to_string(&doc)?.contains("membership_total"));
    evidence(&mut doc).grants[0].allow_value = false;
    let report = limited(&doc)?.report;
    let encoded = serde_json::to_vec(&report)?;
    assert!(!std::str::from_utf8(&encoded)?.contains("membership_total"));
    let projection = report.ledger.unwrap();
    assert_eq!(
        serde_json::to_value(&projection.inventory[0])?,
        json!({
            "role":"inventory", "row":"I01", "subject":"unit-a", "locator":"evidence-I01",
            "state":"withheld", "value":null
        })
    );
    assert_eq!(
        serde_json::to_value(&projection.membership[0])?,
        json!({
            "role":"membership", "row":"L01", "subject":"unit-a", "locator":"evidence-L01",
            "state":"present", "value":"Orders"
        })
    );
    let input = evidence(&mut doc);
    input.rows[0].value = Some("unreleased".into());
    input.rows[0].owner = Some("other-owner".into());
    input.rows.reverse();
    input.grants.reverse();
    assert_eq!(serde_json::to_vec(&limited(&doc)?.report)?, encoded);
    Ok(())
}

#[test]
fn typed_integer_bound_distinguishes_two_from_ten_and_rejects_text() -> Result<()> {
    let mut input = query::example("role-bay")?;
    for (bound, expected) in [
        (2, vec!["p4", "p3", "p5", "p1", "p2"]),
        (10, vec!["p1", "p2"]),
    ] {
        input.question.filter = Filter::AtLeast {
            field: Field::Bay,
            value: Value::Number(bound),
        };
        assert_eq!(query::evaluate(&input)?.result_ids, expected);
    }
    input.question.filter = Filter::AtLeast {
        field: Field::Bay,
        value: Value::Text("10".into()),
    };
    assert!(query::evaluate(&input).is_err());
    Ok(())
}
