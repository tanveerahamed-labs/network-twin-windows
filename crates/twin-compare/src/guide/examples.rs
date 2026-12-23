use super::*;

pub const CASES: &[&str] = &[
    "baseline",
    "missing-prerequisite",
    "conflicting-policy",
    "resolved-policy",
    "expired-evidence",
    "budget-exhausted",
    "permission-expired",
    "observation-timeout",
    "unknown-count",
    "unsupported",
    "ticket-context",
    "all-clear",
    "three-check-plan",
];

fn check(id: &str, subject: &str, question: &str, operation: &str) -> Step {
    Step {
        id: id.into(),
        subject: subject.into(),
        question: question.into(),
        requires: Vec::new(),
        plan: Some(Plan {
            actions: vec![Action {
                id: "source".into(),
                method: Method::StoredSource,
                purpose: Purpose::Observe,
                operation: operation.into(),
                owner: "evidence-reviewer".into(),
                cost: 1,
            }],
            max_age: 20,
            deadline: 130,
            outcomes: vec![
                Outcome {
                    signal: "pass".into(),
                    answer: Answer::Pass,
                    requires: Vec::new(),
                },
                Outcome {
                    signal: "fail".into(),
                    answer: Answer::Violation,
                    requires: Vec::new(),
                },
            ],
            exhaustive: true,
            mandatory_subjects: Some(vec![subject.into()]),
        }),
    }
}

pub fn example(name: &str) -> Result<Input> {
    ensure!(CASES.contains(&name), "unknown guided investigation");
    let focus = Scope {
        tenant: "training".into(),
        investigation: "orders-17".into(),
        service: "orders".into(),
        map: "orders-paths".into(),
        element: "ingress-b".into(),
        as_of: 100,
        direction: Direction::Forward,
        result_revision: "result-7".into(),
    };
    let version = "orders-2".to_owned();
    let mut b = check(
        "ingress-b",
        "B",
        "Does the installed ingress policy admit B?",
        "Review the effective ingress policy and source context for B.",
    );
    let plan = b.plan.as_mut().unwrap();
    plan.actions[0].method = Method::ScopedFile;
    plan.actions[0].owner = "policy-owner".into();
    plan.actions[0].cost = 2;
    plan.actions.push(Action {
        id: "installation".into(),
        method: Method::ScopedFile,
        purpose: Purpose::ReconcileInstallation,
        operation: "Verify installation state and observer identity for both B policy summaries."
            .into(),
        owner: "installation-reviewer".into(),
        cost: 3,
    });
    plan.outcomes.push(Outcome {
        signal: "not-installed".into(),
        answer: Answer::Violation,
        requires: Vec::new(),
    });
    if name == "unknown-count" {
        plan.exhaustive = false;
        plan.mandatory_subjects = None;
    }
    let mut service = check(
        "service-b",
        "B",
        "Did the B service check succeed?",
        "Review the B transaction at the selected cut.",
    );
    service.requires.push(Condition {
        step: b.id.clone(),
        when: Answer::Pass,
    });
    let mut broad = check(
        "summary",
        "orders",
        "Is the wider Orders summary consistent?",
        "Review the stored Orders network summary.",
    );
    broad.plan.as_mut().unwrap().mandatory_subjects = Some(vec!["A".into(), "B".into()]);
    let mut steps = vec![
        check(
            "control-a",
            "A",
            "Does the A control pass?",
            "Review the A policy extract.",
        ),
        check(
            "guest-isolation",
            "guest",
            "Was guest access denied?",
            "Review the guest isolation result.",
        ),
        b,
        service,
        broad,
    ];
    if name == "unsupported" {
        steps.push(Step {
            id: "extension".into(),
            subject: "partner".into(),
            question: "Can the unmodelled partner continuation be established?".into(),
            requires: Vec::new(),
            plan: None,
        });
    }
    let mut permits = Vec::new();
    let mut evidence = Vec::new();
    for step in &steps {
        let Some(plan) = &step.plan else { continue };
        for action in &plan.actions {
            permits.push(Permit {
                id: format!("permit-{}-{}", step.id, action.id),
                focus: focus.clone(),
                version: version.clone(),
                step: step.id.clone(),
                subject: step.subject.clone(),
                action: action.clone(),
                starts: 90,
                expires: if name == "permission-expired" && step.id == "ingress-b" {
                    105
                } else {
                    120
                },
                revoked: false,
            });
        }
        if (step.id == "summary" && name != "all-clear")
            || (step.id == "ingress-b"
                && matches!(
                    name,
                    "missing-prerequisite"
                        | "ticket-context"
                        | "permission-expired"
                        | "budget-exhausted"
                        | "observation-timeout"
                        | "unknown-count"
                ))
        {
            continue;
        }
        evidence.push(Observation {
            id: format!("observation-{}", step.id),
            step: step.id.clone(),
            focus: focus.clone(),
            version: version.clone(),
            subject: step.subject.clone(),
            observer: "training-observer".into(),
            observed_at: 98,
            expires: if name == "expired-evidence" && step.id == "ingress-b" {
                105
            } else {
                150
            },
            signal: if step.id == "guest-isolation" && name != "all-clear" {
                "fail"
            } else {
                "pass"
            }
            .into(),
            installation: None,
        });
    }
    if matches!(name, "conflicting-policy" | "resolved-policy") {
        let summary = evidence
            .iter()
            .find(|e| e.step == "ingress-b")
            .unwrap()
            .clone();
        evidence.push(Observation {
            id: "second-summary".into(),
            observer: "another-observer".into(),
            signal: "fail".into(),
            ..summary.clone()
        });
        if name == "resolved-policy" {
            evidence.push(Observation {
                id: "installed-policy".into(),
                observer: "installation-observer".into(),
                installation: Some(Installation {
                    installed_revision: "installed-4".into(),
                    resolves: vec![summary.id.clone(), "second-summary".into()],
                }),
                ..summary
            });
        }
    }
    if name == "observation-timeout" {
        steps
            .iter_mut()
            .find(|s| s.id == "ingress-b")
            .unwrap()
            .plan
            .as_mut()
            .unwrap()
            .deadline = 105;
    }
    let ticket = (name == "ticket-context").then(|| Ticket {
        reference: "INC-17".into(),
        focus: focus.clone(),
        version: version.clone(),
    });
    let required_steps = if name == "three-check-plan" {
        evidence.clear();
        vec![
            "control-a".into(),
            "guest-isolation".into(),
            "ingress-b".into(),
        ]
    } else {
        vec![]
    };
    Ok(Input::Investigation(Box::new(Investigation {
        selected: focus.clone(),
        procedure: Procedure {
            version,
            focus,
            symptom: "Intermittent Orders failure from B".into(),
            ticket_references: vec!["INC-17".into()],
            required_steps,
            steps,
        },
        ticket,
        now: 105,
        budget: if name == "budget-exhausted" { 0 } else { 5 },
        permits,
        evidence,
    })))
}
