use super::*;

pub const CASES: &[&str] = &[
    "baseline",
    "peer-failure",
    "rollback-no-check",
    "accepted-rollback",
    "duplicate-receipt",
    "conflicting-receipt",
    "completed-with-failure",
    "acknowledgement-only",
    "retry-success",
    "failed-transaction",
    "pending-owner",
    "timeout-recovery",
    "late-effect",
    "fenced-recovery",
    "late-after-fence",
    "pending-child",
    "wrong-barrier",
    "failed-restoration",
    "missing-subject",
    "delayed-receipt-before",
    "delayed-receipt-after",
    "check-clean",
    "check-before-failed",
    "check-late",
    "check-duplicate",
    "check-conflict",
];

fn step(name: &str) -> Step {
    Step {
        id: name.into(),
        scope: Scope {
            change: format!("difference-{name}"),
            controller: "controller".into(),
            workflow: "reviewed-job".into(),
            target: format!("target-{name}"),
            owner: "service-owner".into(),
            epoch: 7,
        },
        predicted: Clear,
        dependencies: if name == "dependent" {
            vec!["pilot".into()]
        } else {
            vec![]
        },
        actor: "workflow-actor".into(),
        controller_observer: "queue-auditor".into(),
        installation_observer: "state-reader".into(),
        service_observer: "workload-reader".into(),
        peers: ["a", "b"]
            .map(|peer| Peer {
                id: format!("{name}-{peer}"),
                before: "v1".into(),
                candidate: "v2".into(),
                recovery: "v1".into(),
            })
            .into(),
        subjects: [
            ("retained", true, true),
            ("original", true, false),
            ("entrant", false, true),
        ]
        .map(|(id, original, candidate)| Subject {
            id: id.into(),
            original,
            candidate,
            identity: format!("workload-{id}"),
            terminal: "orders".into(),
            latency_ms: 50,
            transaction: Some(TransactionPlan {
                operation: format!("{name}-{id}-lookup"),
                before: Prediction {
                    path_reference: format!("{name}-v1"),
                    service: Hold,
                },
                candidate: Prediction {
                    path_reference: format!("{name}-v2"),
                    service: Clear,
                },
                recovery: Prediction {
                    path_reference: format!("{name}-v1"),
                    service: Clear,
                },
            }),
        })
        .into(),
        deadline: 120,
        max_age: 100,
        stabilization: 5,
        known_incident: false,
        require_check_receipts: false,
    }
}

fn checkpoint(step: &Step, phase: Phase, from: u64, operation: Option<String>) -> Checkpoint {
    let label = match phase {
        Phase::Before => "before",
        Phase::Candidate => "after",
        Phase::Recovery => "restored",
    };
    let through = if phase == Phase::Before {
        from
    } else {
        from + 5
    };
    Checkpoint {
        received_at: None,
        id: format!("{}-{label}", step.id),
        step: step.id.clone(),
        scope: step.scope.clone(),
        phase,
        operation,
        sample: Sample {
            service_window: None,
            from,
            through,
            installation_observer: step.installation_observer.clone(),
            service_observer: step.service_observer.clone(),
            installations: step
                .peers
                .iter()
                .map(|p| Installation {
                    peer: p.id.clone(),
                    revision: match phase {
                        Phase::Before => p.before.clone(),
                        Phase::Candidate => p.candidate.clone(),
                        Phase::Recovery => p.recovery.clone(),
                    },
                })
                .collect(),
            checks: step
                .subjects
                .iter()
                .map(|s| Check {
                    subject: s.id.clone(),
                    identity: s.identity.clone(),
                    terminal: s.terminal.clone(),
                    path: Clear,
                    service: Clear,
                    isolation: Clear,
                    latency_ms: Some(20),
                    transaction: s.transaction.as_ref().map(|t| t.operation.clone()),
                    path_reference: s
                        .transaction
                        .as_ref()
                        .map(|t| t.for_phase(phase).path_reference.clone()),
                })
                .collect(),
            sessions: Sessions {
                drain: Clear,
                new_session_policy: Clear,
                continuing: Clear,
                replication: Clear,
                removal: Clear,
            },
        },
        acceptance: (phase != Phase::Before).then(|| Acceptance {
            received_at: None,
            owner: step.scope.owner.clone(),
            at: through + 1,
            result: String::new(),
            verdict: Clear,
        }),
    }
}

fn record(step: &Step, action: Action, at: u64) -> Receipt {
    let label = if action == Action::Install {
        "install"
    } else {
        "compensate"
    };
    Receipt {
        received_at: None,
        id: format!("{}-{label}", step.id),
        step: step.id.clone(),
        scope: step.scope.clone(),
        actor: step.actor.clone(),
        operation: format!("op-{}-{label}", step.id),
        parent: None,
        attempt: 1,
        action,
        issued_at: at - 1,
        at,
        outcome: Outcome::Completed,
        evidence: format!("{}-{label}-evidence", step.id),
    }
}

fn settled(r: &Receipt) -> Operation {
    Operation {
        id: r.operation.clone(),
        terminal: Clear,
        children_settled: Clear,
    }
}

fn workflow_checks(input: &mut Input, name: &str) {
    let step = input
        .forecast
        .steps
        .iter_mut()
        .find(|s| s.id == "pilot")
        .expect("pilot");
    step.require_check_receipts = true;
    for cp in input.checkpoints.iter().filter(|cp| cp.step == step.id) {
        let before = cp.phase == Phase::Before;
        input.check_receipts.push(CheckReceipt {
            id: format!("{}-check", cp.id),
            step: step.id.clone(),
            scope: step.scope.clone(),
            checkpoint: cp.id.clone(),
            phase: cp.phase,
            operation: cp.operation.clone(),
            observer: step.service_observer.clone(),
            result: String::new(),
            outcome: if name == "check-before-failed" && before {
                Block
            } else {
                Clear
            },
            at: cp.sample.end(),
            // The first action was issued at 11. A check delivered on that
            // tick cannot establish that the prerequisite was met in time.
            received_at: (name == "check-late" && before).then_some(11),
        });
    }
    if matches!(name, "check-duplicate" | "check-conflict") {
        let mut repeat = input.check_receipts[0].clone();
        repeat.received_at = Some(90);
        if name == "check-conflict" {
            repeat.outcome = Block;
        }
        input.check_receipts.push(repeat);
    }
}

fn restore(input: &mut Input, step: &Step, fenced: bool) {
    let rollback = record(step, Action::Compensate, 22);
    let h = &mut input.histories[0];
    h.at = 23;
    h.operations.push(settled(&rollback));
    input.checkpoints.push(checkpoint(
        step,
        Phase::Recovery,
        25,
        Some(rollback.operation.clone()),
    ));
    input.receipts.push(rollback);
    if fenced {
        input.barriers.push(Barrier {
            received_at: None,
            id: "pilot-floor".into(),
            step: step.id.clone(),
            scope: step.scope.clone(),
            observer: step.controller_observer.clone(),
            at: 24,
            enforced_by: step.scope.controller.clone(),
            enforced: true,
            minimum_epoch: 8,
            peers: step.peers.iter().map(|p| p.id.clone()).collect(),
        });
    }
}

/// Initial plan only. No imported receipts, workflow results or owner records are consulted.
pub fn template() -> Forecast {
    let mut steps = vec![step("dependent"), step("independent"), step("pilot")];
    for step in &mut steps {
        step.subjects.sort_by(|a, b| a.id.cmp(&b.id));
    }
    Forecast {
        revision: "plan-1".into(),
        preflight: String::new(),
        sealed_at: 1,
        steps,
    }
}

pub fn example(name: &str) -> Result<Input> {
    ensure!(CASES.contains(&name), "unknown wave example");
    let pilot = step("pilot");
    let mut input = Input {
        forecast: template(),
        sealed: String::new(),
        as_of: 100,
        receipts: vec![],
        check_receipts: vec![],
        checkpoints: vec![],
        histories: vec![],
        barriers: vec![],
    };
    for (s, start) in input.forecast.steps.iter().rev().zip([10, 12, 60]) {
        let r = record(s, Action::Install, start + 2);
        input
            .checkpoints
            .push(checkpoint(s, Phase::Before, start, None));
        input.checkpoints.push(checkpoint(
            s,
            Phase::Candidate,
            start + 4,
            Some(r.operation.clone()),
        ));
        input.histories.push(History {
            state_version: None,
            received_at: None,
            id: format!("{}-history", s.id),
            step: s.id.clone(),
            scope: s.scope.clone(),
            observer: s.controller_observer.clone(),
            at: start + 3,
            complete: true,
            operations: vec![settled(&r)],
        });
        input.receipts.push(r);
    }
    match name {
        "baseline" => {}
        "check-clean"
        | "check-before-failed"
        | "check-late"
        | "check-duplicate"
        | "check-conflict" => {
            workflow_checks(&mut input, name);
        }
        "delayed-receipt-before" | "delayed-receipt-after" => {
            let mut delayed = input.receipts[0].clone();
            delayed.id = "pilot-failure".into();
            delayed.at = 16;
            delayed.received_at = Some(90);
            delayed.outcome = Outcome::Failed;
            delayed.evidence = "mandatory-failure".into();
            input.receipts.push(delayed);
            input.as_of = if name == "delayed-receipt-before" {
                89
            } else {
                90
            };
        }
        "peer-failure" | "rollback-no-check" | "accepted-rollback" => {
            input.checkpoints[1].sample.installations[1].revision = "v1".into();
            if name != "peer-failure" {
                restore(&mut input, &pilot, false);
                if name == "rollback-no-check" {
                    input.checkpoints.pop();
                }
            }
        }
        "duplicate-receipt" | "conflicting-receipt" => {
            let mut repeat = input.receipts[0].clone();
            if name == "conflicting-receipt" {
                repeat.evidence = "changed-evidence".into();
            }
            input.receipts.push(repeat);
        }
        "completed-with-failure" | "pending-child" => {
            let mut child = input.receipts[0].clone();
            child.id = "pilot-child".into();
            child.parent = Some(child.operation.clone());
            child.operation = "op-pilot-child".into();
            child.issued_at = 12;
            child.outcome = if name == "pending-child" {
                Outcome::Queued
            } else {
                Outcome::Failed
            };
            let mut status = settled(&child);
            if name == "pending-child" {
                status.terminal = Hold;
            }
            input.histories[0].operations.push(status);
            input.receipts.push(child);
        }
        "acknowledgement-only" => input.receipts[0].outcome = Outcome::Acknowledged,
        "retry-success" => {
            input.receipts[0].outcome = Outcome::TimedOut;
            let mut retry = record(&pilot, Action::Install, 17);
            retry.id = "pilot-retry".into();
            retry.operation = "op-pilot-retry".into();
            retry.attempt = 2;
            input.histories[0].at = 18;
            input.histories[0].operations.push(settled(&retry));
            input.checkpoints[1] =
                checkpoint(&pilot, Phase::Candidate, 19, Some(retry.operation.clone()));
            input.receipts.push(retry);
        }
        "failed-transaction" => input.checkpoints[1].sample.checks[0].service = Block,
        "pending-owner" => input.checkpoints[1].acceptance = None,
        "missing-subject" => {
            input.checkpoints[1].sample.checks.remove(1);
        }
        "failed-restoration" => {
            input
                .forecast
                .steps
                .iter_mut()
                .find(|s| s.id == "pilot")
                .expect("pilot")
                .known_incident = true;
            input.checkpoints[0].sample.checks[0].service = Block;
            input.checkpoints[1].sample.checks[0].service = Block;
            restore(&mut input, &pilot, false);
            input
                .checkpoints
                .last_mut()
                .expect("restoration")
                .sample
                .checks[0]
                .service = Block;
        }
        _ => {
            input.receipts[0].outcome = Outcome::TimedOut;
            input.histories[0].complete = false;
            input.histories[0].operations[0].terminal = Hold;
            input.checkpoints.remove(1);
            restore(
                &mut input,
                &pilot,
                matches!(
                    name,
                    "fenced-recovery" | "late-after-fence" | "wrong-barrier"
                ),
            );
            if name == "wrong-barrier" {
                input.barriers[0].scope.epoch = 6;
            }
            if matches!(name, "late-effect" | "late-after-fence") {
                let mut delayed = input.receipts[0].clone();
                delayed.id = "pilot-delayed".into();
                delayed.at = 40;
                delayed.outcome = Outcome::EffectObserved;
                input.receipts.push(delayed);
            }
        }
    }
    bind(&mut input, &fingerprint(&"demonstration-preflight")?)?;
    Ok(input)
}
