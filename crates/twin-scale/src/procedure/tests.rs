use super::access::{Audience, Check, Context, Group, Principal, Rights};
use super::steps::Stop;
use super::*;
use serde_json::json;

fn fixture(slug: &str) -> Input {
    example(slug).unwrap()
}

fn body(input: &Input) -> Handover {
    Handover::deserialize(&input.handover).unwrap()
}

fn checkpoint(access: &mut Access, index: usize) -> &mut Check {
    match index {
        0 => &mut access.open,
        1 => &mut access.resume,
        2 => &mut access.disclosure,
        _ => unreachable!(),
    }
}

fn assert_denied(input: &Input) {
    let report = evaluate(input).unwrap();
    assert!(withheld(&report));
    assert_eq!(report.grade, Grade::Block);
    assert_eq!(report.findings.len(), 1);
    assert_eq!(report.findings[0].witnesses, ["/access"]);
    assert!(report.points.is_empty() && report.metrics.is_empty());
    let actual = serde_json::to_vec(&report).unwrap();
    assert_eq!(actual, serde_json::to_vec(&denial()).unwrap());
}

fn metric<'a>(study: &'a Study, label: &str) -> &'a str {
    &study
        .metrics
        .iter()
        .find(|m| m.label == label)
        .unwrap()
        .value
}

#[test]
fn examples_replay_with_resolvable_witnesses() {
    assert!(example("unknown").is_err());
    assert_eq!(examples()[0].0, "missing-b");
    for &(slug, _) in examples() {
        let input = fixture(slug);
        let encoded = serde_json::to_value(&input).unwrap();
        let second: Input = serde_json::from_value(encoded.clone()).unwrap();
        let result = evaluate(&input).unwrap();
        assert_eq!(result, evaluate(&second).unwrap());
        assert!(result.next.len() <= 1000 && result.summary.len() <= 1000);
        for m in &result.metrics {
            assert!(m.label.len() <= 80 && m.value.len() <= 250);
        }
        for f in &result.findings {
            assert!(!f.witnesses.is_empty());
            for path in &f.witnesses {
                assert!(encoded.pointer(path).is_some(), "{slug} {path}");
            }
        }
        match slug {
            "revoked" | "changed-step" | "expired" => assert_denied(&input),
            "guest-violation" => {
                assert_eq!(result.grade, Grade::Block);
                assert_eq!(result.findings[0].id, "step-guest");
                assert!(result.next.contains("for B"));
                assert!(!withheld(&result));
            }
            "restored-b" | "approve" | "export" => assert_eq!(result.grade, Grade::Clear),
            _ => assert_eq!(result.grade, Grade::Hold),
        }
    }
}

#[test]
fn specific_gap_and_contradiction_keep_the_controls() {
    let missing = evaluate(&fixture("missing-b")).unwrap();
    assert_eq!(metric(&missing, "A outcome"), "Retained / pass");
    assert_eq!(metric(&missing, "Guest outcome"), "Retained / pass");
    assert_eq!(metric(&missing, "B outcome"), "Retained / missing evidence");
    assert!(missing.next.contains("exact effective policy"));
    assert!(missing.next.contains("source context"));
    let conflict = evaluate(&fixture("contradiction")).unwrap();
    assert_eq!(
        metric(&conflict, "B outcome"),
        "Rechecked / conflicting summaries"
    );
    assert!(conflict.next.contains("installation state"));
    assert!(conflict.next.contains("observer identity"));
    let restored = evaluate(&fixture("restored-b")).unwrap();
    assert_eq!(metric(&restored, "Reopened steps"), "1");
    assert_eq!(metric(&restored, "Prior stop"), "B / scoped file");
    assert_eq!(metric(&restored, "Current stop"), "Complete");
    assert_ne!(
        metric(&restored, "Saved SHA-256"),
        metric(&restored, "Current SHA-256")
    );
    let timer = evaluate(&fixture("timer-only")).unwrap();
    assert_eq!(metric(&timer, "Reopened steps"), "0");
    assert_eq!(timer.next, missing.next);
}

#[test]
fn each_operation_has_its_own_right_and_role_at_every_boundary() {
    for slug in ["view", "missing-b", "approve", "export"] {
        let original = fixture(slug);
        assert!(original.access.admitted());
        for index in 0..3 {
            let mut denied = original.clone();
            let operation = denied.access.operation;
            let check = checkpoint(&mut denied.access, index);
            check.rights = Rights {
                view: true,
                run: true,
                approve: true,
                export: true,
            };
            match operation {
                Operation::View => check.rights.view = false,
                Operation::Run => check.rights.run = false,
                Operation::Approve => check.rights.approve = false,
                Operation::Export => check.rights.export = false,
            }
            assert_denied(&denied);
            let mut outside = original.clone();
            checkpoint(&mut outside.access, index).actor = Principal::OutsideGroup;
            assert_denied(&outside);
            let mut no_view = original.clone();
            checkpoint(&mut no_view.access, index).rights.view = false;
            assert_denied(&no_view);
            if operation != Operation::View {
                let mut reader = original.clone();
                checkpoint(&mut reader.access, index).actor = Principal::Reader;
                assert_denied(&reader);
            }
            if operation == Operation::Export {
                let mut destination = original.clone();
                checkpoint(&mut destination.access, index).audience = Audience::Other;
                assert_denied(&destination);
            }
        }
    }
}

#[test]
fn any_invalid_snapshot_withholds_the_entire_study() {
    for index in 0..3 {
        for fault in 0..14 {
            let mut input = fixture("restored-b");
            let check = checkpoint(&mut input.access, index);
            match fault {
                0 => check.revoked = true,
                1 => check.issuer_valid = false,
                2 => check.time_continuous = false,
                3 => check.pin.group = Group::East,
                4 => check.pin.group_revision += 1,
                5 => check.pin.policy_version += 1,
                6 => check.pin.procedure_version += 1,
                7 => check.pin.issuer_version += 1,
                8 => check.pin.generation += 1,
                9 => check.pin.tenant += 1,
                10 => check.pin.case_revision += 1,
                11 => check.pin.selected_step = Step::A,
                12 => check.context = Context::PartialFields,
                _ => check.context = Context::ForeignProcess,
            }
            assert_denied(&input);
        }
    }
    let mut substituted = fixture("missing-b");
    substituted.access.disclosure.actor = Principal::FirstEngineer;
    assert_denied(&substituted);
    let mut coordinated = fixture("missing-b");
    coordinated.access.grant.pin.group = Group::East;
    for index in 0..3 {
        checkpoint(&mut coordinated.access, index).pin.group = Group::East;
    }
    assert!(!coordinated.access.admitted());
}

#[test]
fn use_the_entire_time_interval_and_exclusive_cutoffs() {
    for (latest, allowed) in [(159, true), (160, false), (161, false)] {
        let mut input = fixture("missing-b");
        input.access.disclosure.latest_s = latest;
        assert_eq!(input.access.admitted(), allowed);
    }
    for (latest, allowed) in [(199, true), (200, false), (201, false), (u64::MAX, false)] {
        let mut input = fixture("missing-b");
        input.access.grant.max_offline_s = 200;
        input.access.disclosure.latest_s = latest;
        assert_eq!(input.access.admitted(), allowed);
    }
    for (earliest, allowed) in [(99, false), (100, true), (101, true)] {
        let mut input = fixture("missing-b");
        input.access.grant.last_trusted_s = 95;
        input.access.open.earliest_s = earliest;
        input.access.open.latest_s = 101;
        assert_eq!(input.access.admitted(), allowed);
    }
    let mut input = fixture("missing-b");
    input.access.disclosure.earliest_s = 129;
    input.access.disclosure.latest_s = 129;
    assert_denied(&input);
    input.access.disclosure.earliest_s = 140;
    assert_denied(&input);
    input.access.disclosure.latest_s = 140;
    input.access.grant.last_trusted_s = u64::MAX;
    assert_denied(&input);
}

#[test]
fn immediate_revocation_requires_online_checks_at_all_boundaries() {
    let mut input = fixture("missing-b");
    input.access.grant.immediate_revocation = true;
    for index in 0..3 {
        assert_denied(&input);
        checkpoint(&mut input.access, index).online_verified = true;
    }
    assert!(input.access.admitted());
    input.access.disclosure.revoked = true;
    assert_denied(&input);
}

#[test]
fn denied_output_is_independent_of_private_content_and_shape() {
    let mut input = fixture("revoked");
    let variants = [
        Value::Null,
        json!({"hidden_name": "UNKNOWN_SENTINEL", "count": 937}),
        json!([false, 123, "unexpected"]),
        fixture("guest-violation").handover,
        fixture("restored-b").handover,
        fixture("contradiction").handover,
    ];
    for variant in variants {
        input.handover = variant;
        let wire = serde_json::to_vec(&input).unwrap();
        assert_denied(&serde_json::from_slice(&wire).unwrap());
    }
    let input_without_body = json!({"access": input.access});
    assert_denied(&serde_json::from_value(input_without_body).unwrap());
}

#[test]
fn substitution_and_stale_progress_cannot_claim_a_pass() {
    let mut input = fixture("missing-b");
    let mut changed = body(&input);
    changed.saved.progress.b = Branch::Pass;
    input.handover = serde_json::to_value(changed).unwrap();
    assert_denied(&input);
    input.access.grant.saved_sha256 = changed.saved.digest().unwrap();
    assert!(evaluate(&input).is_err());
    let mut substituted = fixture("missing-b");
    substituted.handover["saved"]["pin"]["selected_step"] = json!("a");
    substituted.handover["resumed"] = json!("malformed");
    assert_denied(&substituted);
    for slug in ["view", "approve", "export"] {
        let mut stale = fixture(slug);
        stale.handover["resumed"]["a"]["revision"] = json!(2);
        assert_denied(&stale);
    }
}

#[test]
fn authorized_inputs_reject_shape_range_and_stale_source_errors() {
    let mut input = fixture("restored-b");
    input.handover["resumed"]["b"]["revision"] = json!(1);
    assert!(evaluate(&input).is_err());
    for (key, bad) in [
        ("revision", json!(0)),
        ("elapsed_s", json!(3601)),
        ("budget_units", json!(11)),
        ("effect", json!("UNKNOWN_SENTINEL")),
        ("extra", json!(true)),
    ] {
        let mut input = fixture("restored-b");
        input.handover["resumed"]["b"][key] = bad;
        let message = evaluate(&input).unwrap_err().to_string();
        assert!(!message.contains("UNKNOWN_SENTINEL"));
    }
    let mut top = serde_json::to_value(fixture("missing-b")).unwrap();
    top["access"]["open"]["extra"] = json!(1);
    assert!(serde_json::from_value::<Input>(top).is_err());
    let mut positional = fixture("restored-b");
    positional.handover["resumed"]["b"] = json!([2, "permit", "effective_at_cut", 3, 4, false]);
    assert!(evaluate(&positional).is_err());
}

#[test]
fn effective_actions_are_relative_to_the_mandatory_predicate() {
    let mut evidence = body(&fixture("approve")).resumed;
    for (effect, warehouse, guest) in [
        (Effect::Permit, Branch::Pass, Branch::Violation),
        (Effect::DenyByG, Branch::Violation, Branch::Pass),
        (Effect::DenyOther, Branch::Violation, Branch::Violation),
        (Effect::Missing, Branch::Missing, Branch::Missing),
        (Effect::Conflicting, Branch::Conflict, Branch::Conflict),
        (
            Effect::Unsupported,
            Branch::Unsupported,
            Branch::Unsupported,
        ),
    ] {
        evidence.a.effect = effect;
        evidence.b.effect = effect;
        evidence.guest.effect = effect;
        let actual = evidence.replay(None);
        assert_eq!(
            (actual.a, actual.b, actual.guest),
            (warehouse, warehouse, guest)
        );
    }
    evidence.a.effect = Effect::Permit;
    evidence.a.source = Source::OtherRealm;
    evidence.b.effect = Effect::Permit;
    evidence.b.source = Source::UnboundSummary;
    let actual = evidence.replay(None);
    assert_eq!((actual.a, actual.b), (Branch::Missing, Branch::Missing));
}

#[test]
fn budget_timeout_and_next_observation_respect_stable_order() {
    let mut evidence = body(&fixture("missing-b")).resumed;
    for (seconds, outcome) in [
        (29, Branch::Pass),
        (30, Branch::TimedOut),
        (31, Branch::TimedOut),
    ] {
        evidence.a.elapsed_s = seconds;
        assert_eq!(evidence.replay(None).a, outcome);
    }
    evidence.a = evidence.b;
    evidence.b.stored_source = true;
    assert_eq!(
        evidence.replay(None).stop,
        Stop::Observation {
            step: Step::B,
            stored: true,
            units: 1,
        }
    );
    evidence.a.stored_source = true;
    assert_eq!(
        evidence.replay(None).stop,
        Stop::Observation {
            step: Step::A,
            stored: true,
            units: 1,
        }
    );
    evidence.a.budget_units = 0;
    evidence.b.budget_units = 1;
    let cut = evidence.replay(None);
    assert_eq!(cut.a, Branch::InsufficientBudget);
    assert_eq!(cut.b, Branch::Missing);
    assert_eq!(cut.stop, Stop::Budget { step: Step::A });
    evidence.b.budget_units = 2;
    assert_eq!(
        evidence.replay(None).stop,
        Stop::Observation {
            step: Step::B,
            stored: true,
            units: 1,
        }
    );
}

#[test]
fn selective_replay_agrees_with_independent_full_recalculation() {
    let saved = body(&fixture("missing-b")).saved;
    let effects = [
        Effect::DenyByG,
        Effect::Permit,
        Effect::Missing,
        Effect::Conflicting,
    ];
    for a in effects {
        for b in effects {
            for guest in effects {
                let mut current = saved.evidence;
                for (step, effect) in [
                    (&mut current.a, a),
                    (&mut current.b, b),
                    (&mut current.guest, guest),
                ] {
                    if step.effect != effect {
                        step.effect = effect;
                        step.source = Source::EffectiveAtCut;
                        step.revision += 1;
                    }
                }
                current.check(saved.evidence).unwrap();
                assert_eq!(
                    current.replay(Some((saved.evidence, saved.progress))),
                    current.replay(None)
                );
            }
        }
    }
}
