use super::*;

fn sample(name: &str) -> Input {
    example(name).unwrap()
}

fn edit(input: &mut Input) -> &mut Investigation {
    let Input::Investigation(i) = input else {
        panic!("expected investigation")
    };
    i
}

fn row<'a>(report: &'a Report, step: &str) -> &'a StepResult {
    report.steps.iter().find(|s| s.step == step).unwrap()
}

fn plan<'a>(input: &'a mut Input, id: &str) -> &'a mut Plan {
    edit(input)
        .procedure
        .steps
        .iter_mut()
        .find(|s| s.id == id)
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
}

fn ingress(input: &mut Input) -> &mut Observation {
    edit(input)
        .evidence
        .iter_mut()
        .find(|s| s.step == "ingress-b")
        .unwrap()
}

#[test]
fn examples_reproduce_after_serialization_and_permutation() {
    assert_eq!(CASES[0], "baseline");
    for name in CASES {
        let mut input = sample(name);
        let report = evaluate(&input).unwrap();
        let bytes = serde_json::to_vec(&input).unwrap();
        assert_eq!(serde_json::from_slice::<Input>(&bytes).unwrap(), input);
        assert_eq!(report.next.as_ref(), report.ranked.first());
        let case = edit(&mut input);
        case.evidence.reverse();
        case.permits.reverse();
        case.procedure.steps.reverse();
        for step in &mut case.procedure.steps {
            if let Some(plan) = &mut step.plan {
                plan.outcomes.reverse();
                plan.actions.reverse();
            }
        }
        assert_eq!(evaluate(&input).unwrap(), report, "{name}");
        let ids: BTreeSet<_> = report.findings.iter().map(|f| &f.id).collect();
        assert_eq!(ids.len(), report.findings.len());
        assert!(ids.iter().all(|id| id.is_ascii() && id.len() <= 96));
    }
    let closed = evaluate(&sample("all-clear")).unwrap();
    assert_eq!(closed.decision, Verdict::Clear);
    assert!(closed.next.is_none());
    assert!(example("unknown").is_err());
}

#[test]
fn r05_removing_one_prerequisite_preserves_independent_conclusions() {
    let baseline = sample("baseline");
    let mut changed = baseline.clone();
    edit(&mut changed)
        .evidence
        .retain(|e| e.step != "ingress-b");
    assert_eq!(changed, sample("missing-prerequisite"));
    let replay = replay(&baseline, &changed).unwrap();
    assert_eq!(replay.retained, ["control-a", "guest-isolation"]);
    assert_eq!(row(&replay.original, "service-b").branch, Branch::Pass);
    let report = replay.current;
    assert_eq!(row(&report, "service-b").stop, Stop::AwaitPrerequisite);
    assert!(row(&report, "service-b").evidence.is_empty());
    assert_eq!(report.findings[0].id, "guide-guest-isolation");
    assert_eq!(report.decision, Verdict::Block);
    assert_eq!(report.ranked.len(), 2);
    let next = report.next.unwrap();
    assert_eq!(next.step, "ingress-b");
    assert_eq!(next.separates, Some(3));
    assert_eq!(next.mandatory_split, Some(true));
    assert_eq!(next.owner.as_deref(), Some("policy-owner"));
    assert_eq!(next.authorization.unwrap().cost, 2);
    assert!(next.operation.contains("source context"));
}

#[test]
fn same_id_new_evidence_rechecks_descendants_but_an_unrelated_clock_does_not() {
    let base = sample("baseline");
    let mut later = base.clone();
    edit(&mut later).now = 120;
    let result = replay(&base, &later).unwrap();
    assert!(result.current.next.is_none());
    assert!(result.retained.iter().any(|id| id == "service-b"));
    ingress(&mut later).observer = "second-observer".into();
    let result = replay(&base, &later).unwrap();
    assert_eq!(result.retained, ["control-a", "guest-isolation"]);
    ingress(&mut later).signal = "not-installed".into();
    let result = replay(&base, &later).unwrap();
    assert_eq!(
        row(&result.current, "service-b").branch,
        Branch::NotApplicable
    );
    assert_eq!(row(&result.current, "ingress-b").branch, Branch::Violation);
    assert!(
        !result
            .current
            .findings
            .iter()
            .any(|f| f.id == "guide-service-b")
    );
}

#[test]
fn r15_matching_ticket_only_adds_a_local_receipt() {
    let mut input = sample("ticket-context");
    let mut report = evaluate(&input).unwrap();
    let receipt = report.receipt.take().unwrap();
    assert_eq!(receipt.ticket, edit(&mut input).ticket.clone().unwrap());
    assert_eq!(receipt.next_step.as_deref(), Some("ingress-b"));
    assert_eq!(receipt.decision, report.decision);
    assert_eq!(report, evaluate(&sample("missing-prerequisite")).unwrap());
    for mutation in 0..11 {
        let mut changed = input.clone();
        let ticket = edit(&mut changed).ticket.as_mut().unwrap();
        match mutation {
            0 => ticket.focus.tenant.push('1'),
            1 => ticket.focus.investigation.push('1'),
            2 => ticket.focus.map.push('1'),
            3 => ticket.focus.element.push('1'),
            4 => ticket.focus.result_revision.push('1'),
            5 => ticket.focus.direction = Direction::Reverse,
            6 => ticket.focus.as_of -= 1,
            7 => ticket.focus.service.push('1'),
            8 => ticket.version.push('1'),
            9 => ticket.reference = "INC-18".into(),
            _ => ticket.reference = "https://invalid".into(),
        }
        assert_eq!(
            evaluate(&changed).unwrap_err().to_string(),
            "selected investigation unavailable"
        );
    }
    let mut encoded = serde_json::to_value(&input).unwrap();
    encoded["investigation"]["ticket"]["callback"] = serde_json::json!("forbidden");
    assert!(serde_json::from_value::<Input>(encoded).is_err());
    edit(&mut input).selected.map = "wrong-map".into();
    assert!(evaluate(&input).is_err());
}

#[test]
fn only_specific_current_installation_can_settle_a_conflict() {
    let report = evaluate(&sample("conflicting-policy")).unwrap();
    let next = report.next.unwrap();
    assert_eq!(
        next.authorization.unwrap().purpose,
        Purpose::ReconcileInstallation
    );
    assert!(next.operation.contains("observer identity"));
    let mut input = sample("resolved-policy");
    let report = evaluate(&input).unwrap();
    assert_eq!(row(&report, "ingress-b").branch, Branch::Pass);
    assert_eq!(row(&report, "ingress-b").evidence.len(), 3);
    edit(&mut input)
        .evidence
        .last_mut()
        .unwrap()
        .installation
        .as_mut()
        .unwrap()
        .resolves[0] = "another".into();
    assert_eq!(
        row(&evaluate(&input).unwrap(), "ingress-b").branch,
        Branch::Conflict
    );
    edit(&mut input)
        .permits
        .retain(|p| p.action.purpose != Purpose::ReconcileInstallation);
    let report = evaluate(&input).unwrap();
    assert_eq!(row(&report, "ingress-b").stop, Stop::PermissionRequired);
    assert_eq!(report.next.unwrap().step, "summary");
    edit(&mut input)
        .evidence
        .last_mut()
        .unwrap()
        .observer
        .clear();
    assert!(evaluate(&input).is_err());
}

#[test]
fn evidence_gates_are_distinct_and_allow_the_next_permitted_check() {
    for (name, branch, stop) in [
        (
            "permission-expired",
            Branch::Missing,
            Stop::PermissionRequired,
        ),
        (
            "budget-exhausted",
            Branch::Missing,
            Stop::InsufficientBudget,
        ),
        ("observation-timeout", Branch::Missing, Stop::TimeLimit),
        ("expired-evidence", Branch::Expired, Stop::RequestEvidence),
    ] {
        let report = evaluate(&sample(name)).unwrap();
        let b = row(&report, "ingress-b");
        assert_eq!((b.branch, b.stop), (branch, stop));
        assert_eq!(row(&report, "service-b").branch, Branch::Waiting);
        let next = report.next.as_ref().map(|r| r.step.as_str());
        assert_eq!(
            next,
            match name {
                "budget-exhausted" => None,
                "expired-evidence" => Some("ingress-b"),
                _ => Some("summary"),
            }
        );
    }
    let mut input = sample("missing-prerequisite");
    edit(&mut input).budget = 1;
    let report = evaluate(&input).unwrap();
    assert_eq!(report.next.unwrap().step, "summary");
    assert_eq!(
        row(&evaluate(&sample("unsupported")).unwrap(), "extension").branch,
        Branch::Unsupported
    );
}

#[test]
fn unrelated_context_cannot_supply_evidence_or_authorize_a_request() {
    for mutation in 0..8 {
        let mut input = sample("all-clear");
        let e = ingress(&mut input);
        match mutation {
            0 => e.focus.map.push('1'),
            1 => e.focus.direction = Direction::Reverse,
            2 => e.focus.result_revision.push('1'),
            3 => e.subject = "A".into(),
            4 => e.version.push('1'),
            5 => e.observed_at = 101,
            6 => e.observed_at = 80,
            _ => e.expires = 105,
        }
        let p = edit(&mut input)
            .permits
            .iter_mut()
            .find(|p| p.step == "ingress-b")
            .unwrap();
        match mutation {
            0 => p.focus.tenant.push('1'),
            1 => p.action.owner.push('1'),
            2 => p.action.cost = 0,
            3 => p.action.operation.push('1'),
            4 => p.subject.push('1'),
            5 => p.starts = 106,
            6 => p.version.push('1'),
            _ => p.revoked = true,
        }
        let report = evaluate(&input).unwrap();
        assert_eq!(report.decision, Verdict::Hold);
        let b = row(&report, "ingress-b");
        assert_eq!(b.stop, Stop::PermissionRequired);
        assert_eq!(b.excluded.len(), 1);
        assert!(report.next.is_none());
    }
}

#[test]
fn ranking_uses_remaining_outcomes_then_mandatory_impact_cost_and_id() {
    let mut input = sample("missing-prerequisite");
    let first = |case: &Input| evaluate(case).unwrap().next.unwrap().step;
    plan(&mut input, "ingress-b").outcomes[2]
        .requires
        .push(Condition {
            step: "control-a".into(),
            when: Answer::Violation,
        });
    assert_eq!(first(&input), "summary"); // tie in outcomes, two subjects
    plan(&mut input, "summary").outcomes[0].answer = Answer::Violation;
    assert_eq!(first(&input), "ingress-b"); // mandatory split
    plan(&mut input, "summary").outcomes[0].answer = Answer::Pass;
    plan(&mut input, "summary").mandatory_subjects = Some(vec!["B".into()]);
    assert_eq!(first(&input), "summary"); // same scope, lower cost
    plan(&mut input, "summary").actions[0].cost = 2;
    edit(&mut input)
        .permits
        .iter_mut()
        .find(|p| p.step == "summary")
        .unwrap()
        .action
        .cost = 2;
    assert_eq!(first(&input), "ingress-b"); // stable ID
    let report = evaluate(&sample("unknown-count")).unwrap();
    let unknown = report
        .ranked
        .iter()
        .find(|r| r.step == "ingress-b")
        .unwrap();
    assert_eq!(
        (unknown.separates, unknown.affected_mandatory),
        (None, None)
    );
    assert_eq!(report.next.unwrap().step, "summary");
}

#[test]
fn malformed_and_cyclic_procedures_are_rejected() {
    for mutation in 0..6 {
        let mut input = sample("baseline");
        let c = edit(&mut input);
        match mutation {
            0 => c.procedure.steps[0].id = c.procedure.steps[1].id.clone(),
            1 => c.evidence.push(c.evidence[0].clone()),
            2 => c.procedure.steps[2].requires.push(Condition {
                step: "service-b".into(),
                when: Answer::Pass,
            }),
            3 => c.procedure.steps[0].requires.push(Condition {
                step: "absent".into(),
                when: Answer::Pass,
            }),
            4 => plan(&mut input, "ingress-b").outcomes[0]
                .requires
                .push(Condition {
                    step: "service-b".into(),
                    when: Answer::Pass,
                }),
            _ => c.procedure.steps.resize(257, c.procedure.steps[0].clone()),
        }
        assert!(evaluate(&input).is_err());
    }
}

#[test]
fn imported_findings_use_only_visible_context_and_never_invent_grants() {
    let mut rows = vec![
        Finding::new(
            "a",
            "one",
            "check",
            Verdict::Hold,
            "open",
            vec!["w".into()],
            "review w",
        ),
        Finding::new(
            "z",
            "two",
            "check",
            Verdict::Block,
            "failed",
            vec![],
            "retain",
        ),
        Finding::new(
            "c",
            "three",
            "check",
            Verdict::Clear,
            "ok",
            vec![],
            "retain",
        ),
    ];
    let input = from_findings(&rows).unwrap();
    rows.reverse();
    assert_eq!(input, from_findings(&rows).unwrap());
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Verdict::Block);
    assert_eq!(report.findings[0].id, "z");
    assert_eq!(report.ranked.len(), 1);
    let next = report.next.unwrap();
    assert_eq!(next.step, "a");
    assert_eq!(next.local_check.unwrap().stated_need, "review w");
    assert!(next.authorization.is_none() && next.owner.is_none() && next.separates.is_none());
    rows.push(rows[0].clone());
    assert!(from_findings(&rows).is_err());
    assert!(from_findings(&[]).is_err());
}

#[test]
fn feasible_alternatives_do_not_settle_an_unproved_condition() {
    let mut input = sample("baseline");
    plan(&mut input, "ingress-b").outcomes[0]
        .requires
        .push(Condition {
            step: "summary".into(),
            when: Answer::Pass,
        });
    let report = evaluate(&input).unwrap();
    assert_eq!(row(&report, "ingress-b").branch, Branch::Waiting);
    assert_eq!(row(&report, "ingress-b").signal.as_deref(), Some("pass"));
    assert_eq!(row(&report, "ingress-b").alternatives.len(), 3);
    assert_eq!(row(&report, "service-b").branch, Branch::Waiting);
    assert_eq!(report.next.unwrap().step, "summary");
}

#[test]
fn a_stored_check_precedes_a_file_request_only_with_budget_and_permission() {
    let mut input = sample("missing-prerequisite");
    let mut grant = edit(&mut input)
        .permits
        .iter()
        .find(|p| p.step == "ingress-b")
        .unwrap()
        .clone();
    grant.id = "permit-stored".into();
    grant.action.method = Method::StoredSource;
    grant.action.id = "stored".into();
    grant.action.cost = 4;
    plan(&mut input, "ingress-b")
        .actions
        .push(grant.action.clone());
    edit(&mut input).permits.push(grant);
    let method = |input: &Input| {
        evaluate(input)
            .unwrap()
            .next
            .unwrap()
            .authorization
            .unwrap()
            .method
    };
    assert_eq!(method(&input), Method::StoredSource);
    edit(&mut input).budget = 3;
    assert_eq!(method(&input), Method::ScopedFile);
    edit(&mut input).budget = 4;
    edit(&mut input).permits.last_mut().unwrap().revoked = true;
    assert_eq!(method(&input), Method::ScopedFile);
}

#[test]
fn a_single_impossible_signal_cannot_request_two_summary_reconciliation() {
    let mut input = sample("all-clear");
    let b = plan(&mut input, "ingress-b");
    b.outcomes.truncate(2);
    b.outcomes[0].requires.push(Condition {
        step: "control-a".into(),
        when: Answer::Violation,
    });
    b.outcomes[1].requires.push(Condition {
        step: "control-a".into(),
        when: Answer::Pass,
    });
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Verdict::Hold);
    let conflict = row(&report, "ingress-b");
    assert_eq!(conflict.branch, Branch::PrerequisiteConflict);
    assert_eq!(conflict.stop, Stop::ReviewConflict);
    assert_eq!(conflict.signal.as_deref(), Some("pass"));
    assert_eq!(row(&report, "service-b").branch, Branch::Waiting);
    assert!(report.ranked.is_empty());
}

#[test]
fn live_installation_is_not_silently_overruled_when_one_summary_expires() {
    let mut input = sample("all-clear");
    let mut disputed = sample("resolved-policy");
    let case = edit(&mut input);
    case.evidence.retain(|e| e.step != "ingress-b");
    case.evidence.extend(
        edit(&mut disputed)
            .evidence
            .iter()
            .filter(|e| e.step == "ingress-b")
            .cloned(),
    );
    case.now = 10;
    case.selected.as_of = 10;
    case.procedure.focus.as_of = 10;
    for e in &mut case.evidence {
        e.focus.as_of = 10;
        e.observed_at = 10;
        match e.id.as_str() {
            "observation-ingress-b" => e.expires = 30,
            "second-summary" => e.expires = 20,
            "installed-policy" => {
                e.signal = "fail".into();
                e.expires = 40;
            }
            _ => {}
        }
    }
    let mut later = input.clone();
    edit(&mut later).now = 20;
    let result = replay(&input, &later).unwrap();
    assert_eq!(result.original.decision, Verdict::Block);
    assert_eq!(result.current.decision, Verdict::Hold);
    let conflict = row(&result.current, "ingress-b");
    assert_eq!(conflict.branch, Branch::ResolutionConflict);
    assert_eq!(conflict.stop, Stop::ReviewConflict);
    assert_eq!(
        conflict.evidence,
        ["installed-policy", "observation-ingress-b"]
    );
    assert_eq!(
        conflict.excluded,
        [Excluded {
            id: "second-summary".into(),
            reason: Exclusion::Expired
        }]
    );
    assert_eq!(row(&result.current, "service-b").branch, Branch::Waiting);
    assert!(result.current.ranked.is_empty());
}

#[test]
fn mutually_exclusive_transitive_requirements_do_not_inflate_the_rank() {
    // The service check can only pass on a passing A control. A violation
    // together with a passing service is not a possible way to admit B.
    let mut input = sample("missing-prerequisite");
    edit(&mut input).evidence.retain(|e| e.step != "control-a");
    let service = edit(&mut input)
        .procedure
        .steps
        .iter_mut()
        .find(|s| s.id == "service-b")
        .unwrap();
    service.requires[0].step = "control-a".into();
    plan(&mut input, "ingress-b").outcomes[0].requires = vec![
        Condition {
            step: "control-a".into(),
            when: Answer::Violation,
        },
        Condition {
            step: "service-b".into(),
            when: Answer::Pass,
        },
    ];
    let report = evaluate(&input).unwrap();
    assert_eq!(report.next.unwrap().step, "summary");
    let request = report
        .ranked
        .iter()
        .find(|r| r.step == "ingress-b")
        .unwrap();
    assert_eq!(request.separates, Some(2));
    assert_eq!(request.mandatory_split, Some(false));
}

#[test]
fn contradictory_installations_cannot_be_fixed_by_appending_another_summary() {
    let mut input = sample("resolved-policy");
    let case = edit(&mut input);
    let mut disagreement = case.evidence.last().unwrap().clone();
    disagreement.id = "different-installation".into();
    disagreement.signal = "fail".into();
    case.evidence.push(disagreement);
    let report = evaluate(&input).unwrap();
    let b = row(&report, "ingress-b");
    assert_eq!(b.branch, Branch::ResolutionConflict);
    assert_eq!(b.stop, Stop::ReviewConflict);
    assert_eq!(report.next.unwrap().step, "summary");
}

#[test]
fn conditional_support_with_unresolved_choices_has_no_speculative_count() {
    let mut input = sample("missing-prerequisite");
    edit(&mut input).evidence.retain(|e| e.step != "control-a");
    let a = plan(&mut input, "control-a");
    a.outcomes[0].requires.push(Condition {
        step: "summary".into(),
        when: Answer::Pass,
    });
    a.outcomes.push(Outcome {
        signal: "other-pass".into(),
        answer: Answer::Pass,
        requires: vec![Condition {
            step: "summary".into(),
            when: Answer::Violation,
        }],
    });
    plan(&mut input, "ingress-b").outcomes[0]
        .requires
        .push(Condition {
            step: "control-a".into(),
            when: Answer::Pass,
        });
    let report = evaluate(&input).unwrap();
    let request = report
        .ranked
        .iter()
        .find(|r| r.step == "ingress-b")
        .unwrap();
    assert_eq!(request.separates, None);
    assert_eq!(request.mandatory_split, None);
}

fn request_for<'a>(report: &'a Report, id: &str) -> &'a Request {
    report.ranked.iter().find(|r| r.step == id).unwrap()
}

fn before(report: &Report, id: &str) -> u64 {
    request_for(report, id)
        .authorization
        .as_ref()
        .unwrap()
        .request_before
}

fn condition(step: &str, when: Answer) -> Condition {
    Condition {
        step: step.into(),
        when,
    }
}

#[test]
fn request_window_tracks_the_actual_prerequisite_chain() {
    let mut input = sample("baseline");
    edit(&mut input).evidence.retain(|e| e.step != "service-b");
    for e in &mut edit(&mut input).evidence {
        e.expires = match e.step.as_str() {
            "guest-isolation" => 106,
            "control-a" => 109,
            "ingress-b" => 111,
            _ => e.expires,
        };
    }
    // The short-lived guest result is independent. A gate on an unobserved
    // alternative also cannot shorten the already established ingress answer.
    plan(&mut input, "ingress-b").outcomes[1]
        .requires
        .push(condition("guest-isolation", Answer::Violation));
    let report = evaluate(&input).unwrap();
    assert_eq!(before(&report, "service-b"), 111);
    assert_eq!(before(&report, "summary"), 120);
    plan(&mut input, "ingress-b").outcomes[0]
        .requires
        .push(condition("control-a", Answer::Pass));
    let report = evaluate(&input).unwrap();
    assert_eq!(before(&report, "service-b"), 109);
    assert_eq!(before(&report, "summary"), 120);
    let mut earlier = input.clone();
    plan(&mut earlier, "service-b").deadline = 107;
    assert_eq!(before(&evaluate(&earlier).unwrap(), "service-b"), 107);

    let mut later = input.clone();
    edit(&mut later).now = 109;
    let report = replay(&input, &later).unwrap().current;
    assert_eq!(row(&report, "control-a").branch, Branch::Expired);
    assert_eq!(row(&report, "service-b").stop, Stop::AwaitPrerequisite);
    assert!(report.ranked.iter().all(|r| r.step != "service-b"));
}

#[test]
fn the_dispute_and_its_resolution_each_limit_a_request() {
    let mut dispute = sample("conflicting-policy");
    edit(&mut dispute)
        .evidence
        .iter_mut()
        .find(|e| e.id == "second-summary")
        .unwrap()
        .expires = 108;
    let mut excluded = ingress(&mut dispute).clone();
    excluded.id = "other-cut".into();
    excluded.focus.map.push('2');
    excluded.expires = 106;
    edit(&mut dispute).evidence.push(excluded);
    let report = evaluate(&dispute).unwrap();
    assert_eq!(before(&report, "ingress-b"), 108);
    assert_eq!(before(&report, "summary"), 120);
    edit(&mut dispute).now = 108;
    let report = evaluate(&dispute).unwrap();
    assert_eq!(row(&report, "ingress-b").branch, Branch::Pass);
    assert!(report.ranked.iter().all(|r| r.step != "ingress-b"));

    let mut resolved = sample("resolved-policy");
    edit(&mut resolved)
        .evidence
        .retain(|e| e.step != "service-b");
    edit(&mut resolved)
        .evidence
        .iter_mut()
        .find(|e| e.installation.is_some())
        .unwrap()
        .expires = 110;
    assert_eq!(before(&evaluate(&resolved).unwrap(), "service-b"), 110);
    edit(&mut resolved).now = 110;
    let report = evaluate(&resolved).unwrap();
    assert_eq!(row(&report, "ingress-b").branch, Branch::Conflict);
    assert_eq!(row(&report, "service-b").branch, Branch::Waiting);
    assert_eq!(before(&report, "ingress-b"), 120);
}

#[test]
fn waiting_signal_limits_the_split_without_settling_the_step() {
    let mut input = sample("baseline");
    edit(&mut input).evidence.retain(|e| e.step != "control-a");
    ingress(&mut input).expires = 109;
    plan(&mut input, "ingress-b").outcomes[0]
        .requires
        .push(condition("control-a", Answer::Pass));
    plan(&mut input, "summary").outcomes[1]
        .requires
        .push(condition("ingress-b", Answer::Violation));
    let report = evaluate(&input).unwrap();
    let waiting = row(&report, "ingress-b");
    assert_eq!(waiting.signal.as_deref(), Some("pass"));
    assert_eq!(waiting.stop, Stop::AwaitPrerequisite);
    let summary = request_for(&report, "summary");
    assert_eq!(
        (summary.separates, summary.mandatory_split),
        (Some(1), Some(false))
    );
    assert_eq!(before(&report, "summary"), 109);
    assert_eq!(report.next.unwrap().step, "control-a");

    // A different pass signal has no gate. It cannot substitute for the
    // observed signal when the latter's own prerequisites are contradictory.
    let mut impossible = input.clone();
    plan(&mut impossible, "ingress-b").outcomes.push(Outcome {
        signal: "other-pass".into(),
        answer: Answer::Pass,
        requires: Vec::new(),
    });
    plan(&mut impossible, "summary").outcomes[0].requires = vec![
        condition("ingress-b", Answer::Pass),
        condition("control-a", Answer::Violation),
    ];
    let report = evaluate(&impossible).unwrap();
    assert_eq!(row(&report, "summary").stop, Stop::Unsupported);
    assert!(report.ranked.iter().all(|r| r.step != "summary"));

    edit(&mut input).now = 109;
    let report = evaluate(&input).unwrap();
    let summary = request_for(&report, "summary");
    assert_eq!(
        (summary.separates, summary.mandatory_split),
        (Some(2), Some(true))
    );
    assert_eq!(before(&report, "summary"), 120);
}

#[test]
fn blocked_step_keeps_its_evidence_hidden_but_cannot_invent_a_violation() {
    let mut input = sample("missing-prerequisite");
    plan(&mut input, "summary").outcomes[1]
        .requires
        .push(condition("service-b", Answer::Violation));
    let report = evaluate(&input).unwrap();
    let service = row(&report, "service-b");
    assert_eq!(service.stop, Stop::AwaitPrerequisite);
    assert!(service.signal.is_none() && service.evidence.is_empty());
    let summary = request_for(&report, "summary");
    assert_eq!(
        (summary.separates, summary.mandatory_split),
        (Some(1), Some(false))
    );
    edit(&mut input).evidence.retain(|e| e.step != "service-b");
    let report = evaluate(&input).unwrap();
    let summary = request_for(&report, "summary");
    assert_eq!(
        (summary.separates, summary.mandatory_split),
        (Some(2), Some(true))
    );
}

#[test]
fn matching_signals_cannot_reconcile_different_installed_revisions() {
    let mut input = sample("resolved-policy");
    let mut second = edit(&mut input).evidence.last().unwrap().clone();
    second.id = "another-installation".into();
    second.observer = "another-installer".into();
    second.installation.as_mut().unwrap().resolves.reverse();
    second.expires = 109;
    edit(&mut input).evidence.push(second);
    let report = evaluate(&input).unwrap();
    assert_eq!(row(&report, "ingress-b").branch, Branch::Pass);
    assert_eq!(row(&report, "ingress-b").evidence.len(), 4);

    edit(&mut input)
        .evidence
        .last_mut()
        .unwrap()
        .installation
        .as_mut()
        .unwrap()
        .installed_revision
        .push('2');
    let report = evaluate(&input).unwrap();
    let b = row(&report, "ingress-b");
    assert_eq!(b.branch, Branch::ResolutionConflict);
    assert_eq!(b.stop, Stop::ReviewConflict);
    assert!(b.signal.is_none());
    assert_eq!(b.evidence.len(), 4);
    assert_eq!(row(&report, "service-b").stop, Stop::AwaitPrerequisite);
    assert_eq!(report.next.as_ref().unwrap().step, "summary");
    edit(&mut input).evidence.reverse();
    assert_eq!(evaluate(&input).unwrap(), report);
    edit(&mut input).now = 109;
    assert_eq!(
        row(&evaluate(&input).unwrap(), "ingress-b").branch,
        Branch::Pass
    );
}

#[test]
fn r05_replay_cannot_reuse_the_version_to_bypass_a_gate() {
    let mut original = sample("missing-prerequisite");
    edit(&mut original)
        .evidence
        .retain(|e| e.step != "service-b");
    let report = evaluate(&original).unwrap();
    assert_eq!(row(&report, "service-b").stop, Stop::AwaitPrerequisite);
    for mutation in 0..5 {
        let mut changed = original.clone();
        let service = edit(&mut changed)
            .procedure
            .steps
            .iter_mut()
            .find(|s| s.id == "service-b")
            .unwrap();
        match mutation {
            0 => service.requires.clear(),
            1 => service.requires[0].step = "control-a".into(),
            2 => service.requires[0].when = Answer::Violation,
            3 => service.plan.as_mut().unwrap().outcomes[0]
                .requires
                .push(condition("control-a", Answer::Pass)),
            _ => service.question.push('?'),
        }
        // A separate synthetic input can describe a different procedure.
        let report = evaluate(&changed).unwrap();
        if mutation <= 1 {
            assert_eq!(row(&report, "service-b").stop, Stop::RequestEvidence);
        }
        assert!(replay(&original, &changed).is_err());
    }
    let mut changed = original.clone();
    edit(&mut changed)
        .permits
        .iter_mut()
        .filter(|p| p.step == "ingress-b")
        .for_each(|p| p.revoked = true);
    let report = replay(&original, &changed).unwrap().current;
    assert_eq!(row(&report, "ingress-b").stop, Stop::PermissionRequired);
    assert_eq!(report.next.unwrap().step, "summary");
}

#[test]
fn r15_receipt_binds_the_evidence_content_and_ignores_set_order() {
    let mut original = sample("resolved-policy");
    edit(&mut original).ticket = edit(&mut sample("ticket-context")).ticket.clone();
    edit(&mut original)
        .procedure
        .ticket_references
        .push("INC-18".into());
    plan(&mut original, "ingress-b").outcomes[0].requires = vec![
        condition("control-a", Answer::Pass),
        condition("guest-isolation", Answer::Violation),
    ];
    let report = evaluate(&original).unwrap();
    let mut reordered = original.clone();
    let c = edit(&mut reordered);
    c.procedure.ticket_references.reverse();
    c.procedure.steps.reverse();
    c.permits.reverse();
    c.evidence.reverse();
    c.evidence
        .iter_mut()
        .find_map(|e| e.installation.as_mut())
        .unwrap()
        .resolves
        .reverse();
    plan(&mut reordered, "summary")
        .mandatory_subjects
        .as_mut()
        .unwrap()
        .reverse();
    plan(&mut reordered, "ingress-b").outcomes[0]
        .requires
        .reverse();
    plan(&mut reordered, "ingress-b").outcomes.reverse();
    plan(&mut reordered, "ingress-b").actions.reverse();
    let unchanged = replay(&original, &reordered).unwrap();
    assert_eq!(unchanged.current, report);
    assert_eq!(
        unchanged.retained,
        ["control-a", "guest-isolation", "ingress-b", "service-b"]
    );

    let mut prior = report;
    let receipt = prior.receipt.take().unwrap();
    for mutation in 0..4 {
        let mut changed = original.clone();
        let installation = edit(&mut changed)
            .evidence
            .iter_mut()
            .find(|e| e.installation.is_some())
            .unwrap();
        match mutation {
            0 => installation.observer.push('2'),
            1 => installation
                .installation
                .as_mut()
                .unwrap()
                .installed_revision
                .push('2'),
            2 => installation.observed_at -= 1,
            _ => ingress(&mut changed).observer.push('2'),
        }
        let replay = replay(&original, &changed).unwrap();
        assert_eq!(replay.retained, ["control-a", "guest-isolation"]);
        let mut current = replay.current;
        let new = current.receipt.take().unwrap();
        assert_eq!(current, prior);
        assert_ne!(new.report_revision, receipt.report_revision);
    }
}
