use std::sync::atomic::AtomicBool;
use twin_explain::{
    Verdict::{Block, Clear, Hold},
    flow::{self, Act, Hook, Pattern, Phase, Profile, Realm, Rule, Subject},
    schedule::Options,
};
fn review(input: &flow::Input) -> flow::Report {
    flow::evaluate(input, None, Options::default(), &AtomicBool::new(false)).unwrap()
}
fn add_rule(input: &mut flow::Input, hook: Hook, rule: Rule) {
    input
        .policies
        .iter_mut()
        .find(|p| p.realm == Realm::W && p.hook == hook)
        .unwrap()
        .rules
        .push(rule);
}
#[test]
fn warehouse_syn_permit_cannot_override_a_request_deny() {
    let mut input = flow::example("narrow", Profile::Card).unwrap();
    add_rule(
        &mut input,
        Hook::Ingress,
        Rule {
            id: "deny-request".into(),
            chain: 0,
            order: 1,
            pattern: Pattern::Warehouse,
            phase: Some(Phase::Request),
            action: Act::Deny,
            target: None,
            uncertain_match: None,
        },
    );
    let result = review(&input);
    assert_eq!(result.decision, Block);
    assert_eq!(result.verdict(Subject::A), Some(Block));
    assert_eq!(result.worlds[0].traces[1].terminal, "deny-request");
    assert_eq!(
        result.worlds[0].traces[1].steps.last().unwrap().phase,
        Phase::Request
    );
}
#[test]
fn unresolved_control_phase_cannot_hide_separate_delivery() {
    let mut input = flow::example("broad", Profile::Card).unwrap();
    add_rule(
        &mut input,
        Hook::ReturnEgress,
        Rule {
            id: "absent-chain".into(),
            chain: 0,
            order: 1,
            pattern: Pattern::Control,
            phase: Some(Phase::SynAck),
            action: Act::Jump,
            target: Some(8),
            uncertain_match: None,
        },
    );
    let report = review(&input);
    let t = &report.worlds[0].traces[3];
    assert_eq!(report.verdict(Subject::X), Some(Block));
    assert_eq!(t.terminal, "B.db-facing");
    assert!(
        t.steps
            .iter()
            .any(|s| s.phase == Phase::SynAck && s.decision == "jump")
    );
    assert!(
        t.steps
            .iter()
            .any(|s| s.phase == Phase::Response && s.decision == "delivered")
    );
}
#[test]
fn comparison_reports_a_change_in_the_later_compatible_world() {
    let mut base = flow::example("baseline", Profile::Card).unwrap();
    base.policies
        .iter_mut()
        .find(|p| p.realm == Realm::W && p.hook == Hook::ReturnEgress)
        .unwrap()
        .rules[0]
        .uncertain_match = Some("u".into());
    let mut candidate = base.clone();
    candidate
        .policies
        .iter_mut()
        .find(|p| p.realm == Realm::W && p.hook == Hook::ReturnEgress)
        .unwrap()
        .rules[0]
        .action = Act::Permit;
    let w = flow::compare(&review(&base), &review(&candidate)).unwrap();
    assert_eq!((w[1].before, w[1].after), (Block, Hold));
    assert!(
        w[1].first_control
            .as_ref()
            .is_some_and(|id| id.contains("H-D"))
    );
}
#[test]
fn new_target_never_certifies_the_reviewed_old_target() {
    use twin_explain::case::{self, Answer, Document, Evidence, Settings, Study};
    let mut d = Document::example(Study::Compare, "narrow").unwrap();
    let Evidence::Compare(p) = &mut d.evidence else {
        panic!("wrong exercise")
    };
    p.candidate.support.reviewed_b = "B-3".into();
    p.candidate.support.actual_b = "B-3".into();
    p.candidate.card.b.member = "B-3".into();
    let report = case::evaluate(&d, Settings::default(), &AtomicBool::new(false)).unwrap();
    let Answer::Compare(v) = report.analysis else {
        panic!("wrong answer")
    };
    assert_eq!(v.candidate.decision, Clear);
    assert_eq!(v.changes[1].after, Hold);
    assert!(!v.candidate.review_identity_matches);
    assert_eq!((v.warehouse, v.isolation, v.mandatory), (Hold, Clear, Hold));
}
