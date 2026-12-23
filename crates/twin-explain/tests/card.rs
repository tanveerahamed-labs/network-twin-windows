use std::sync::atomic::AtomicBool;
use twin_explain::{
    Verdict::{Block, Clear, Hold},
    flow::{
        self, Phase, Profile, ResultKind,
        Subject::{A, B, Guest, X},
    },
    schedule::Options,
};
fn run(i: &flow::Input) -> flow::Report {
    flow::evaluate(i, None, Options::default(), &AtomicBool::new(false)).unwrap()
}
fn model(name: &str) -> flow::Input {
    flow::example(name, Profile::Card).unwrap()
}
#[test]
fn tuple_continuity_from_frontend_to_independent_leg() {
    let f = model("separate-sockets");
    let r = run(&f);
    assert_eq!(r.decision, Clear);
    let t = &r.worlds[0].traces[1];
    assert_eq!(t.steps[0].original, f.card.warehouse);
    let last = t.steps.last().unwrap();
    assert_eq!(last.after.sport, f.card.warehouse.dport);
    assert_eq!(last.after.dst, f.card.warehouse.src);
    assert_eq!(last.after.dport, f.card.warehouse.sport);
    assert!(t.steps.iter().any(|s| s.before == f.card.b.upstream));
    assert_eq!(
        t.winners
            .iter()
            .find(|w| w.phase == Phase::SynAck)
            .unwrap()
            .header
            .dport,
        f.card.b.database.sport
    );
    assert_eq!(t.listener_receipt, Some(true));
    assert_eq!(t.dispatch, Some(true));
    assert_eq!(t.database_reply, Some(true));
    assert_eq!(t.backend_reply, Some(true));
    assert_eq!(r.worlds[0].traces[3].control_phases.len(), 2);
    for end in &r.worlds[0].traces[3].control_phases {
        assert_eq!(end.header, f.card.control);
        assert_eq!(end.non_delivery, Clear);
    }
    let mut g = f.clone();
    g.card.warehouse.dst = [0; 4];
    g.card.guest.dst = g.card.warehouse.dst;
    assert!(g.canonical().is_err());
    let mut g = f;
    g.card.control.src = g.card.b.database.dst;
    assert!(g.canonical().is_err());
}
#[test]
fn loss_and_mtu_are_scoped_by_member_and_stream() {
    for (name, required) in [
        ("large-b", Hold),
        ("lost-b", Block),
        ("recovered-b", Clear),
        ("unknown-recovery", Hold),
    ] {
        let r = run(&model(name));
        assert_eq!(r.verdict(A), Some(Clear));
        assert_eq!(r.verdict(X), Some(Clear));
        assert_eq!(r.verdict(B), Some(required));
        let t = &r.worlds[0].traces[1];
        assert_eq!(t.database_established, Some(true));
        assert_eq!(t.application_receipt, Some(true));
        let detail = t.payload.as_ref().unwrap();
        assert_eq!(detail.profile.required_fragment, "part-2");
        assert_eq!(detail.wire_bytes, 1528);
        assert_eq!(detail.complete, required);
        let mut f = model(name);
        f.card.b.response.as_mut().unwrap().mtu = 1528;
        assert_eq!(run(&f).verdict(B), Some(Clear));
    }
}
#[test]
fn outcomes_and_attribution_are_independent() {
    let r = run(&model("named-winner"));
    assert_eq!(
        (r.decision, r.subjects[1].packet, r.subjects[1].enforcement),
        (Hold, Clear, Some(Hold))
    );
    let mut f = model("named-winner");
    f.card.requirements.clear();
    assert_eq!(run(&f).decision, Clear);
    let g = run(&model("renamed-control"));
    assert_eq!(g.verdict(Guest), Some(Clear));
    assert_eq!(g.worlds[0].traces[2].terminal, "visitor-deny");
    let g = run(&model("missing-guest"));
    assert_eq!(
        (g.verdict(A), g.verdict(B), g.verdict(Guest), g.verdict(X)),
        (Some(Clear), Some(Clear), Some(Hold), Some(Clear))
    );
}
#[test]
fn ambiguous_instruction_preserves_coherent_combinations() {
    let r = run(&model("first-uncertain"));
    assert_eq!(r.worlds.len(), 2);
    assert_eq!(r.verdict(B), Some(Hold));
    assert_eq!(r.worlds[0].traces[1].kind, ResultKind::Permit);
    assert_eq!(r.worlds[1].traces[1].kind, ResultKind::Deny);
    let r = run(&model("alternate-effect"));
    assert_eq!(
        (r.decision, r.verdict(B), r.verdict(X)),
        (Block, Some(Hold), Some(Hold))
    );
    assert_eq!(r.worlds.len(), 2);
    assert!(r.worlds.iter().all(|w| w.result == Block));
    let mut f = model("first-uncertain");
    f.card.variants[0].alternative.order = 10;
    assert!(flow::evaluate(&f, None, Options::default(), &AtomicBool::new(false)).is_err());
}
#[test]
fn earlier_dependency_invalidates_delivery_witness() {
    let r = run(&model("shared-stage"));
    assert_eq!(r.worlds.len(), 2);
    assert_eq!(r.verdict(X), Some(Hold));
    assert_eq!(r.verdict(Guest), Some(Clear));
    assert_eq!(r.decision, Block); // the *same* failed stage precludes both warehouse paths
    let x = &r.worlds[0].traces[3];
    assert!(x.winners.is_empty());
}
#[test]
fn admission_does_not_turn_a_blocked_handshake_into_a_failed_business_transaction() {
    let ordinary = run(&model("baseline"));
    let t = &ordinary.worlds[0].traces[1];
    assert_eq!(t.database_established, Some(false));
    assert_eq!(t.application_receipt, Some(false));
    let early = run(&model("early-data"));
    assert_eq!(early.worlds[0].traces[1].application_receipt, None);
    let fallback = run(&model("retry-uncertain"));
    assert_eq!(fallback.verdict(B), Some(Hold));
    assert_eq!(fallback.worlds[0].traces[1].database_syn_ack, Some(false));
    let later = run(&model("phase-deny"));
    let t = &later.worlds[0].traces[1];
    assert_eq!(t.application_sent, Some(true));
    assert_eq!(t.database_reply, Some(false));
    assert_eq!(t.winners.last().unwrap().phase, Phase::Response);
}

#[test]
fn default_is_not_a_named_rule_and_members_require_binding() {
    let mut f = model("missing-g");
    f.card.guest_rule = "default".into();
    assert_eq!(run(&f).verdict(Guest), Some(Block));
    let mut f = model("narrow");
    f.card.b.member = "B-3".into();
    let r = run(&f);
    assert_eq!(r.verdict(B), Some(Hold));
    assert!(!r.review_identity_matches);
    assert_eq!(r.worlds[0].traces[1].kind, ResultKind::Conflict);
}
#[test]
fn conflicting_failures_can_jointly_refute_all_equivalence_pairs() {
    let a = run(&model("baseline"));
    let mut f = model("first-uncertain");
    let v = &mut f.card.variants[0];
    v.alternative.order = 5;
    v.alternative.pattern = flow::Pattern::Control;
    let b = run(&f);
    let c = flow::compare(&a, &b).unwrap();
    assert_eq!((c[1].equivalence, c[3].equivalence), (Hold, Hold));
    assert_eq!(flow::joint_equivalence(&a, &b, &c), Block);
    let narrow = run(&model("narrow"));
    let changes = flow::compare(&a, &narrow).unwrap();
    assert_eq!(changes[3].first_control, None);
}

#[test]
fn guests_and_omitted_policy_have_distinct_alternatives() {
    let mut f = model("narrow");
    let p = f
        .policies
        .iter_mut()
        .find(|p| p.hook == flow::Hook::Ingress)
        .unwrap();
    let mut v = p.rules[0].clone();
    v.order = 1;
    v.id = "other".into();
    v.uncertain_match = Some("membership".into());
    p.rules.push(v);
    let r = run(&f);
    assert_eq!(
        (
            r.verdict(Guest),
            r.subjects[2].packet,
            r.subjects[2].enforcement
        ),
        (Some(Hold), Clear, Some(Hold))
    );
    let p = f
        .policies
        .iter_mut()
        .find(|p| p.hook == flow::Hook::Ingress)
        .unwrap();
    p.rules.clear();
    p.tail = flow::Tail::OneAction;
    let r = run(&f);
    assert_eq!(r.decision, Block);
    assert!(r.worlds.iter().all(|w| w.result == Block));
    let a = run(&model("withheld"));
    let mut g = model("baseline");
    let h = g
        .policies
        .iter_mut()
        .find(|p| p.realm == flow::Realm::W && p.hook == flow::Hook::ReturnEgress)
        .unwrap();
    h.rules.truncate(1);
    h.rules[0].action = flow::Act::Log;
    h.tail = flow::Tail::Missing;
    let b = run(&g);
    let c = flow::compare(&a, &b).unwrap();
    assert_eq!(c[1].paired_worlds, 16);
    assert_eq!(flow::joint_equivalence(&a, &b, &c), Hold);
}
#[test]
fn an_equal_headline_does_not_erase_changed_packet_and_control_claims() {
    let mut f = model("narrow");
    f.card.requirements.push(flow::Enforcement {
        subject: B,
        hook: flow::Hook::ReturnEgress,
        phase: Phase::SynAck,
        rule: "pinned".into(),
        action: flow::Act::Permit,
    });
    let a = run(&f);
    let rule = f
        .policies
        .iter_mut()
        .flat_map(|p| p.rules.iter_mut())
        .find(|r| r.id == "H-narrow")
        .unwrap();
    rule.id = "pinned".into();
    rule.phase = Some(Phase::SynAck);
    let b = run(&f);
    let c = flow::compare(&a, &b).unwrap();
    assert_eq!(
        (c[1].before, c[1].after, c[1].equivalence),
        (Block, Block, Block)
    );
    assert_eq!(flow::joint_equivalence(&a, &b, &c), Block);
    let d = flow::compare(&run(&model("baseline")), &run(&model("retry-uncertain"))).unwrap();
    assert_eq!(d[1].first_control.as_deref(), Some("DB.retry"));
}
#[test]
fn unsupported_prefix_is_not_the_later_phase() {
    let mut f = model("narrow");
    let p = f
        .policies
        .iter_mut()
        .find(|p| p.realm == flow::Realm::W && p.hook == flow::Hook::ReturnEgress)
        .unwrap();
    p.rules.push(flow::Rule {
        id: "incomplete".into(),
        order: 1,
        pattern: flow::Pattern::Control,
        phase: Some(Phase::SynAck),
        action: flow::Act::Jump,
        chain: 0,
        target: Some(8),
        uncertain_match: None,
    });
    let g = run(&f);
    assert_eq!(
        g.subjects[3].frontier.as_ref().unwrap().phase,
        Phase::SynAck
    );
}
#[test]
fn a_changed_independent_subject_cannot_erase_a_conditional_joint_failure() {
    use twin_explain::case::*;
    let mut d = Document::example(Study::Compare, "unconditional").unwrap();
    let Evidence::Compare(p) = &mut d.evidence else {
        unreachable!()
    };
    p.candidate.card.guest_id = "another".into();
    let Answer::Compare(c) = evaluate(&d, Settings::default(), &AtomicBool::new(false))
        .unwrap()
        .analysis
    else {
        unreachable!()
    };
    assert_eq!(c.changes[2].after, Hold);
    assert_eq!(c.mandatory, Block);
}

#[test]
fn unknown_prefix_does_not_invent_installed_rules() {
    let f = model("unplaced");
    let r = run(&f);
    assert_eq!(
        (r.verdict(A), r.verdict(Guest), r.verdict(B), r.verdict(X)),
        (Some(Clear), Some(Clear), Some(Hold), Some(Hold))
    );
    assert!(r.worlds.iter().any(|w| {
        w.traces[1]
            .winners
            .iter()
            .any(|x| x.provisional && x.rule.is_none())
    }));
    assert!(r.worlds.iter().any(|w| {
        w.traces[1]
            .winners
            .iter()
            .any(|x| x.rule.as_deref() == Some("H-narrow"))
    }));
    let mut f = f;
    f.card.unknown_prefix = None;
    assert_eq!(run(&f).verdict(B), Some(Clear));
}

#[test]
fn explicit_binary_support_requires_faithful_joint_completions() {
    let mut q = model("independent-stages");
    let r = run(&q);
    assert_eq!(r.worlds.len(), 4);
    assert_eq!(r.decision, Hold);
    assert!(r.open_world.is_none());
    let good = &r.worlds[r.supporting_world.unwrap()];
    assert!(good.traces.iter().all(|t| t.result == Clear));
    assert!(good.traces[3].winners.is_empty());
    let bad = &r.worlds[r.failing_world.unwrap()];
    assert_eq!(bad.result, Block);
    assert_eq!(r.worlds.iter().filter(|w| w.result == Clear).count(), 1);
    for w in &r.worlds {
        let dnat = w.choices["path/map"];
        let path = w.choices["path/adjacency"];
        assert_eq!(w.assumptions.len(), 2);
        assert_eq!(w.traces[2].result, Clear);
        assert_eq!(w.traces[0].result == Clear, dnat);
        assert_eq!(w.traces[1].result == Clear, dnat);
        assert_eq!(w.traces[3].result == Block, path);
        assert_eq!(w.traces[3].winners.is_empty(), !path);
        if !path {
            assert_eq!(w.traces[3].steps.last().unwrap().reference, "W.to-H");
        }
    }
    q.card.support_choices.reverse();
    assert_eq!(run(&q), r);
    q.card.support_choices.clear();
    let open = run(&q);
    assert_eq!(open.worlds.len(), 1);
    assert_eq!(
        (open.supporting_world, open.failing_world, open.open_world),
        (None, None, Some(0))
    );
    let linked = run(&model("linked-stages"));
    assert_eq!(linked.worlds.len(), 2);
    assert_eq!(linked.decision, Block);
    assert!(linked.supporting_world.is_none());
}
#[test]
fn assumptions_cannot_replace_known_or_conflicting_evidence() {
    let mut q = model("independent-stages");
    q.support.dnat = flow::Presence::Conflict;
    assert!(q.canonical().is_err());
    q.support.dnat = flow::Presence::Known;
    assert!(q.canonical().is_err());
    q.support.dnat = flow::Presence::Unknown;
    q.card
        .support_choices
        .push(q.card.support_choices[0].clone());
    assert!(q.canonical().is_err());
}
