//! Product-boundary tests. Input exercises and later measurements share
//! neither a parser type nor an evaluator. Only the committed result links them.
use std::sync::atomic::AtomicBool;
use twin_explain::{
    Verdict::{Block, Clear, Hold},
    assessment,
    case::{self, Answer, Document, Settings, Study},
    receive, schedule,
};
fn evaluate(d: &Document) -> case::Output {
    case::evaluate(d, Settings::default(), &AtomicBool::new(false)).unwrap()
}
fn fixture(study: Study, name: &str) -> Document {
    Document::example(study, name).unwrap()
}

#[test]
fn warehouse_success_is_independent_of_a_failed_isolation_rule() {
    use twin_explain::flow::{Prerequisite, Presence, SupportChoice};

    let mut question = fixture(Study::Compare, "broad");
    let Answer::Compare(known) = evaluate(&question).analysis else {
        unreachable!()
    };
    assert_eq!(
        (known.warehouse, known.isolation, known.mandatory),
        (Clear, Block, Block)
    );

    let case::Evidence::Compare(pair) = &mut question.evidence else {
        unreachable!()
    };
    let candidate = &mut pair.candidate;
    candidate.support.path_a = Presence::Unknown;
    candidate.support.path_b = Presence::Unknown;
    candidate.card.support_choices = [Prerequisite::PathA, Prerequisite::PathB]
        .into_iter()
        .map(|stage| SupportChoice {
            stage,
            variable: "maintenance".into(),
            available_when: false,
            source: "schedule".into(),
        })
        .collect();
    let Answer::Compare(conditional) = evaluate(&question).analysis else {
        unreachable!()
    };
    assert_eq!(conditional.warehouse, Hold);
    assert_eq!(
        (conditional.isolation, conditional.mandatory),
        (Block, Block)
    );
}

#[test]
fn catalogue_is_closed_and_questions_are_replayable() {
    for study in [
        Study::Flow,
        Study::History,
        Study::Incident,
        Study::Compare,
        Study::Restore,
        Study::Direct,
        Study::Capacity,
        Study::Cohort,
        Study::Order,
        Study::Service,
        Study::Worlds,
    ] {
        let mut names = std::collections::BTreeSet::new();
        for name in study.cases() {
            assert!(names.insert(name));
            let d = fixture(study, name);
            let raw = serde_json::to_vec_pretty(&d).unwrap();
            let envelope = receive(&raw, false).unwrap();
            assert!(receive(&raw, true).is_err());
            let normalized = Document::parse(&envelope.data).unwrap();
            assert_eq!(d, normalized);
            assert_eq!(study, normalized.study());
            let o = evaluate(&normalized);
            assert!(
                o.complete && o.synthetic_only && !o.change_authorized && !o.installation_observed,
                "{} / {name}",
                study.label()
            );
            assert_eq!(
                o.result_digest.as_deref().unwrap(),
                twin_explain::fingerprint(&o.analysis).unwrap()
            );
            let report = serde_json::to_vec(&o).unwrap();
            assert!(report.len() <= 16 * 1024 * 1024);
            let repeated = case::evaluate(
                &d,
                Settings {
                    only: None,
                    options: schedule::Options {
                        workers: 16,
                        delay_first: true,
                        ..Default::default()
                    },
                },
                &AtomicBool::new(false),
            )
            .unwrap();
            assert_eq!(
                report,
                serde_json::to_vec(&repeated).unwrap(),
                "{} / {name}",
                study.label()
            );
        }
    }
}

#[test]
fn example_links_one_attempt_after_an_immutable_forecast_only() {
    let saved = evaluate(&fixture(Study::Flow, "narrow"));
    let digest = saved.result_digest.clone();
    let template = assessment::scoped_blank(&saved).unwrap();
    assert!(template.linkage.is_none());
    assert_eq!(
        assessment::examine(&saved, &template).unwrap().agreement,
        Hold
    );
    let measured = assessment::linked_example(&saved).unwrap();
    let raw = serde_json::to_vec_pretty(&measured).unwrap();
    assert!(Document::parse(&raw).is_err() && receive(&raw, false).is_err());
    let admitted = receive(&raw, true).unwrap();
    let observed: assessment::Evidence = serde_json::from_slice(&admitted.data).unwrap();
    assert_eq!(measured, observed);
    let report = assessment::examine(&saved, &observed).unwrap();
    let q = report.linkage.unwrap();
    assert_eq!(q.joined, Clear);
    assert_eq!(
        (q.selection, q.delivery, q.effect, q.exactly_once),
        (Clear, Clear, Clear, Clear)
    );
    assert_eq!(q.owner_acceptance, Hold);
    assert_eq!(report.agreement, Hold);
    assert_eq!(saved.result_digest, digest);
    let other = evaluate(&fixture(Study::Flow, "broad"));
    assert!(assessment::examine(&other, &observed).is_err());
    assert!(assessment::linked_example(&other).is_err());
    let mut oversized = observed.clone();
    oversized.records[0].trial = "x".repeat(65);
    assert!(assessment::examine(&saved, &oversized).is_err());
    let mut stale = observed;
    stale.linkage.as_mut().unwrap().binding.forecast = "0".repeat(64);
    assert!(assessment::examine(&saved, &stale).is_err());
}

#[test]
fn joint_delivery_and_observed_business_success_are_distinct() {
    for (n, current, prescribed) in [
        ("forced", Clear, Clear),
        ("independent", Block, Block),
        ("bypass", Clear, Block),
    ] {
        let d = fixture(Study::Cohort, n);
        let out = evaluate(&d);
        let Answer::Cohort(r) = out.analysis else {
            unreachable!()
        };
        assert_eq!((r.current, r.prescribed), (current, prescribed), "{n}");
        assert!(!out.change_authorized && !out.installation_observed);
        assert!(case::restricted(&d).is_err());
    }
    let mut d = fixture(Study::Cohort, "forced");
    let case::Evidence::Cohort(q) = &mut d.evidence else {
        unreachable!()
    };
    q.capacity.aggregate_authorized = false;
    assert!(case::evaluate(&d, Settings::default(), &AtomicBool::new(false)).is_err());
}
#[test]
fn unsupported_work_profiles_cannot_silently_complete() {
    let mut cfg = Settings::default();
    cfg.options.budget = 1;
    for study in [
        Study::Service,
        Study::Capacity,
        Study::History,
        Study::Direct,
        Study::Restore,
        Study::Worlds,
        Study::Compare,
    ] {
        assert!(
            case::evaluate(
                &fixture(study, study.cases()[0]),
                cfg,
                &AtomicBool::new(false)
            )
            .is_err()
        );
    }
    for study in [Study::Cohort, Study::Flow, Study::Order, Study::Incident] {
        let result = case::evaluate(
            &fixture(study, study.cases()[0]),
            cfg,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(!result.complete && result.result_digest.is_none());
        assert!(assessment::blank(&result).is_err());
    }
}

#[test]
fn local_truth_survives_removing_only_the_authority_link() {
    let frozen = evaluate(&fixture(Study::Flow, "narrow"));
    let mut data = assessment::dual_issuer_example(&frozen).unwrap();
    let check = |observed: &assessment::Evidence| {
        let bytes = serde_json::to_vec_pretty(observed).unwrap();
        let normalized = receive(&bytes, true).unwrap();
        let actual = serde_json::from_slice(&normalized.data).unwrap();
        assessment::examine(&frozen, &actual)
            .unwrap()
            .linkage
            .unwrap()
    };
    let linked = check(&data);
    assert_eq!(
        (linked.local_resolution, linked.selection, linked.joined),
        (Clear, Clear, Clear)
    );
    assert!(!linked.equivalence_witnesses.is_empty());
    data.linkage.as_mut().unwrap().identity_evidence = None;
    let separate = check(&data);
    assert_eq!(
        (
            separate.local_resolution,
            separate.selection,
            separate.joined
        ),
        (Clear, Hold, Hold)
    );
    assert_eq!(separate.local_handler, linked.local_handler);
    assert_eq!(separate.matching_effect, Clear);
}
#[test]
fn wrong_commit_and_matching_existence_are_different_predicates() {
    let Answer::Service(s) = evaluate(&fixture(Study::Service, "wrong-account")).analysis else {
        unreachable!()
    };
    let q = &s.requests[0];
    assert_eq!(
        (
            q.server_effect.verdict,
            q.matching_effect.verdict,
            q.effect.verdict
        ),
        (Clear, Hold, Block)
    );
    for n in ["dispatch-window", "dispatch-unbridged", "dispatch-conflict"] {
        let Answer::Service(s) = evaluate(&fixture(Study::Service, n)).analysis else {
            unreachable!()
        };
        let w = &s.dispatch_windows[0];
        assert_eq!(w.selection.current.eligible.possible.len(), 3);
        assert_eq!(w.handler.is_some(), n == "dispatch-window");
        assert_eq!(s.requests[0].matching_effect.verdict, Clear);
    }
}

#[test]
fn payload_comparison_must_not_borrow_credit_from_legacy_operation() {
    let model = evaluate(&fixture(Study::Flow, "narrow"));
    let legacy = assessment::linked_example(&model).unwrap();
    let strict = assessment::payload_example(&model).unwrap();
    assert_eq!(legacy.forecast, strict.forecast);
    for (input, claim) in [(legacy, Hold), (strict, Clear)] {
        let encoded = serde_json::to_vec_pretty(&input).unwrap();
        let parsed = receive(&encoded, true).unwrap();
        let report =
            assessment::examine(&model, &serde_json::from_slice(&parsed.data).unwrap()).unwrap();
        let link = report.linkage.unwrap();
        assert_eq!(
            (
                link.joined,
                link.payload_identity.verdict,
                link.payload_bound_effect
            ),
            (Clear, claim, claim)
        );
        assert_eq!((link.owner_acceptance, report.agreement), (Hold, Hold));
    }
    for (name, expected) in [
        ("payload-match", Clear),
        ("payload-mismatch", Block),
        ("payload-conflict", Hold),
    ] {
        let Answer::Service(s) = evaluate(&fixture(Study::Service, name)).analysis else {
            unreachable!()
        };
        assert_eq!(s.requests[0].payload_bound_effect, expected);
        assert_eq!(s.requests[1].payload_identity.verdict, Hold);
    }
}
