use std::sync::atomic::AtomicBool;
use twin_explain::{
    Verdict::*,
    flow::{self, Phase, Profile, Report, ResultKind, Subject::*},
    schedule::{self, Options},
};
fn job(case: &str, p: Profile) -> Report {
    flow::evaluate(
        &flow::example(case, p).unwrap(),
        None,
        Options::default(),
        &AtomicBool::new(false),
    )
    .unwrap()
}
#[test]
fn independently_required_controls_are_conjoined_per_completion() {
    for profile in [Profile::Card, Profile::Incident] {
        for (name, a, b, g, x, overall) in [
            ("baseline", Clear, Block, Clear, Clear, Block),
            ("narrow", Clear, Clear, Clear, Clear, Clear),
            ("broad", Clear, Clear, Clear, Block, Block),
            ("withheld", Clear, Hold, Clear, Hold, Hold),
            ("unconditional", Clear, Hold, Clear, Hold, Block),
            ("narrow-first", Clear, Clear, Clear, Hold, Hold),
            ("broad-first", Clear, Clear, Clear, Block, Block),
            ("bypass", Clear, Block, Clear, Clear, Block),
            ("opaque", Clear, Hold, Clear, Clear, Hold),
            ("opaque-same", Clear, Clear, Clear, Clear, Clear),
            ("replacement", Clear, Hold, Clear, Clear, Hold),
            ("wrong-attachment", Clear, Hold, Clear, Hold, Hold),
            ("conflict", Clear, Hold, Clear, Hold, Hold),
            ("guest-route", Clear, Clear, Clear, Clear, Clear),
            ("missing-g", Clear, Clear, Block, Clear, Block),
            ("late", Clear, Hold, Clear, Hold, Hold),
            ("shared-gap", Hold, Hold, Clear, Hold, Hold),
            ("translation-gap", Hold, Hold, Clear, Block, Block),
            ("state-lost", Block, Block, Clear, Clear, Block),
            ("prior-deny", Clear, Block, Clear, Clear, Block),
        ] {
            let report = job(name, profile);
            assert_eq!(
                [
                    report.verdict(A).unwrap(),
                    report.verdict(B).unwrap(),
                    report.verdict(Guest).unwrap(),
                    report.verdict(X).unwrap(),
                    report.decision
                ],
                [a, b, g, x, overall],
                "{profile:?} {name}"
            );
        }
    }
}
#[test]
fn header_binding_and_first_divergence() {
    let a = job("baseline", Profile::Card);
    let b = job("narrow", Profile::Card);
    let t = &a.worlds[0].traces[1];
    assert_eq!(t.database_established, Some(false));
    assert_eq!(t.application_sent, Some(false));
    let denial = t.steps.last().unwrap();
    assert_eq!(denial.phase, Phase::SynAck);
    assert_eq!(
        (
            denial.before.src,
            denial.before.sport,
            denial.before.dst,
            denial.before.dport
        ),
        ([192, 0, 2, 10], 5432, [198, 51, 100, 20], 51000)
    );
    assert!(denial.reference.contains("H-D"));
    let fixed = &b.worlds[0].traces[1];
    assert_eq!(fixed.application_sent, Some(true));
    assert_eq!(
        fixed.steps[0].before.dst,
        fixed.steps.last().unwrap().after.src
    );
    assert_ne!(
        fixed
            .steps
            .iter()
            .find(|s| s.stage == "Destination translation")
            .unwrap()
            .after
            .dst,
        fixed.steps[0].original.dst
    );
    assert!(
        flow::compare(&a, &b).unwrap()[1]
            .first_control
            .as_ref()
            .unwrap()
            .contains("H-narrow")
    );
    assert_eq!(a.worlds[0].traces[2].terminal, "G");
    assert_eq!(
        job("early-data", Profile::Card).worlds[0].traces[1].application_sent,
        None
    );
}
#[test]
fn continuing_controls_and_unknown_mtu() {
    let t = &job("log-return", Profile::Card).worlds[0].traces[1];
    assert_eq!(t.result, Block);
    let ops: Vec<_> = t.steps.iter().map(|s| s.decision.as_str()).collect();
    assert!(
        ops.windows(3)
            .any(|x| x == ["call", "log and continue", "return"])
    );
    assert_eq!(job("loop", Profile::Card).decision, Hold);
    for (n, result) in [("missing-fragment", Hold), ("fragment-loss", Block)] {
        let t = &job(n, Profile::Card).worlds[0].traces[1];
        assert_eq!(t.database_established, Some(true));
        assert_eq!(t.result, result);
    }
    let after = job("allow-then-deny", Profile::Card);
    assert_eq!(after.worlds[0].traces[1].kind, ResultKind::Stop);
}
#[test]
fn no_leakage_from_other_realm_or_future_evidence() {
    let mut data = flow::example("withheld", Profile::Incident).unwrap();
    let base = flow::evaluate(&data, None, Options::default(), &AtomicBool::new(false)).unwrap();
    data.policies.retain(|p| p.realm == flow::Realm::W);
    let mut late = flow::example("narrow", Profile::Incident)
        .unwrap()
        .policies
        .into_iter()
        .find(|p| p.realm == flow::Realm::W && p.hook == flow::Hook::ReturnEgress)
        .unwrap();
    late.learned = data.cutoff + 1;
    data.policies.push(late);
    assert_eq!(
        base,
        flow::evaluate(&data, None, Options::default(), &AtomicBool::new(false)).unwrap()
    );
}
#[test]
fn scopes_and_parallel_completion_order() {
    let stop = AtomicBool::new(false);
    for name in ["narrow", "unconditional", "withheld", "broad"] {
        let mut data = flow::example(name, Profile::Incident).unwrap();
        let a = flow::evaluate(&data, None, Options::default(), &stop).unwrap();
        data.policies.reverse();
        for p in &mut data.policies {
            p.rules.reverse()
        }
        for n in [1, 4, 16] {
            let o = Options {
                workers: n,
                delay_first: true,
                ..Options::default()
            };
            let b = flow::evaluate(&data, None, o, &stop).unwrap();
            assert_eq!(a, b);
            for id in [A, B, Guest, X] {
                let short = flow::evaluate(&data, Some(id), o, &stop).unwrap();
                assert_eq!(short.decision, a.verdict(id).unwrap());
                assert!(
                    short
                        .worlds
                        .iter()
                        .all(|w| w.traces.len() == 1 && w.traces[0].subject == id)
                );
            }
        }
    }
}
#[test]
fn budget_charges_canonical_prefix_not_arrival_order() {
    for workers in [1, 4, 16] {
        for (name, budget, result) in [
            ("good-first", 1, Hold),
            ("good-first", 2, Block),
            ("bad-first", 1, Block),
        ] {
            let data = schedule::example(name).unwrap();
            let output = schedule::evaluate(
                &data,
                Options {
                    workers,
                    budget,
                    delay_first: true,
                    interrupt_after: None,
                },
                &AtomicBool::new(false),
            )
            .unwrap();
            assert_eq!(output.decision, result);
            assert_eq!(output.units, budget);
            assert_eq!(output.remaining.len(), 2 - budget);
        }
    }
}
