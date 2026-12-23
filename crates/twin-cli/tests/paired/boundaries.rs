//! Check release, observation timing and approval scopes through the paired app.
use super::*;
use twin_compare::{
    case::{Document, Evidence, Study},
    waves::{self, Phase},
};

fn write(doc: &impl serde::Serialize, dir: &Path, name: &str) {
    fs::write(dir.join(name), serde_json::to_vec(doc).unwrap()).unwrap();
}

#[test]
fn received_query_copy_expires_at_the_first_boundary_even_on_reexport() {
    let dir = root();
    let mut d = Document::example(Study::Query, "baseline").unwrap();
    d.access.allow_reexport = true;
    let Evidence::Query(ref mut q) = d.evidence else {
        unreachable!()
    };
    q.grant.expires_at = 220;
    q.question.expires_at = 230;
    write(&d, &dir, "query.json");
    report(twin(&dir).args(["review", "query", "--input", "query.json", "--save", "q"]));
    let sent = report(twin(&dir).args(["review", "handover", "--review", "q", "--save", "first"]));
    let receive = |location: &str, now: &str| {
        let mut c = twin(&dir);
        c.args([
            "review",
            "receive",
            "--handover",
            location,
            "--audience",
            "local-operator",
            "--version",
            "1",
            "--receipt",
            sent["receipt"].as_str().unwrap(),
            "--at",
            now,
        ]);
        c
    };
    let read = report(&mut receive("first", "219"));
    assert_eq!(read["report"]["permit"]["until"], 220);
    assert_eq!(
        sent,
        report(receive("first", "219").args(["--save", "second"]))
    );
    assert_eq!(read, report(&mut receive("second", "219")));
    let verify = |at: &str| {
        let mut c = twin(&dir);
        c.args([
            "review",
            "verify",
            "--review",
            "q",
            "--handover",
            "second",
            "--at",
            at,
        ]);
        c
    };
    assert_eq!(sent, report(&mut verify("219")));
    refused(&mut verify("220"));
    refused(&mut receive("first", "220"));
    refused(receive("second", "220").args(["--save", "late"]));
    assert!(!dir.join("late").exists());
}

#[test]
fn receipt_template_requires_export_permission_and_the_selected_saved_case() {
    let dir = root();
    let mut doc = Document::example(Study::Change, "baseline").unwrap();
    doc.access.allow_export = false;
    write(&doc, &dir, "restricted.json");
    report(twin(&dir).args([
        "review",
        "change",
        "--input",
        "restricted.json",
        "--save",
        "saved",
    ]));
    refused(twin(&dir).args([
        "review",
        "measure",
        "--review",
        "saved",
        "--case",
        "baseline",
        "--emit",
        "attempt.json",
    ]));
    assert!(!dir.join("attempt.json").exists());
    report(twin(&dir).args(["review", "reopen", "--review", "saved"]));
}

#[test]
fn half_open_deadline_and_retry_identity_are_preserved_on_readback() {
    let dir = root();
    report(twin(&dir).args([
        "review", "change", "--case", "baseline", "--save", "proposal",
    ]));
    capture(
        twin(&dir).args([
            "review",
            "measure",
            "--review",
            "proposal",
            "--case",
            "retry-success",
            "--emit",
            "facts.json",
        ]),
        true,
    );
    let mut facts: waves::Input =
        serde_json::from_slice(&fs::read(dir.join("facts.json")).unwrap()).unwrap();
    let terminal = facts
        .receipts
        .iter_mut()
        .find(|r| r.id == "pilot-retry")
        .unwrap();
    terminal.at = 18;
    let mut queued = terminal.clone();
    queued.at = queued.issued_at;
    queued.id = "retry-queued".into();
    queued.outcome = waves::Outcome::Queued;
    queued.evidence = "queue-entry".into();
    facts.receipts.push(queued);
    let inspect = |file: &str, deadline: &str| {
        let mut c = twin(&dir);
        c.args([
            "attempt",
            "--review",
            "proposal",
            "--input",
            file,
            "--operation",
            "op-pilot-retry",
            "--step",
            "pilot",
            "--number",
            "2",
            "--deadline",
            deadline,
        ]);
        c
    };
    write(&facts, &dir, "observed.json");
    for cancel in ["17", "19"] {
        let early = report(inspect("observed.json", "20").args([
            "--cancelled-at",
            cancel,
            "--notified-at",
            "19",
        ]));
        let late = report(inspect("observed.json", "20").args([
            "--cancelled-at",
            cancel,
            "--notified-at",
            "70",
        ]));
        assert_eq!(early["assessment"], late["assessment"]);
        assert_ne!(early["notice_lag"], late["notice_lag"]);
    }
    for (at, status) in [
        ("17", "cancelled"),
        ("18", "unverified"),
        ("19", "completed"),
    ] {
        let r = report(inspect("observed.json", "20").args(["--cancelled-at", at]));
        assert_eq!(r["status"], status);
        assert_eq!(r["can_execute"], false);
    }
    assert_eq!(
        report(&mut inspect("observed.json", "18"))["status"],
        "timed_out"
    );
    facts
        .receipts
        .iter_mut()
        .find(|r| r.id == "pilot-retry")
        .unwrap()
        .attempt = 1;
    write(&facts, &dir, "prior.json");
    assert_eq!(
        report(&mut inspect("prior.json", "20"))["status"],
        "unverified"
    );
    let terminal = facts
        .receipts
        .iter_mut()
        .find(|r| r.id == "pilot-retry")
        .unwrap();
    terminal.attempt = 2;
    terminal.outcome = waves::Outcome::Failed;
    let history = facts
        .histories
        .iter_mut()
        .find(|h| h.step == "pilot")
        .unwrap();
    history.at = 19;
    history.state_version = Some(8);
    write(&facts, &dir, "failure.json");
    for (v, status) in [("8", "clear"), ("7", "hold")] {
        let r = report(inspect("failure.json", "20").args([
            "--current-version",
            "8",
            "--expected-version",
            v,
        ]));
        assert_eq!(r["recovery_precondition"], status);
        assert_eq!(r["recovery"]["current_version"], 8);
        let named = report(inspect("failure.json", "20").args([
            "--current-version",
            "8",
            "--expected-version",
            v,
            "--display-name",
            "New display title",
        ]));
        assert_eq!(named["assessment"], r);
        assert_eq!(r["can_execute"], false);
    }
    refused(inspect("failure.json", "20").args(["--current-version", "8"]));
}

#[test]
fn measurements_before_their_named_operation_cannot_establish_forecast_agreement() {
    let dir = root();
    report(twin(&dir).args(["review", "change", "--case", "baseline", "--save", "saved"]));
    capture(
        twin(&dir).args([
            "review",
            "measure",
            "--review",
            "saved",
            "--case",
            "baseline",
            "--emit",
            "normal.json",
        ]),
        true,
    );
    let mut sample: waves::Input =
        serde_json::from_slice(&fs::read(dir.join("normal.json")).unwrap()).unwrap();
    let cp = sample
        .checkpoints
        .iter()
        .find(|c| c.step == "pilot" && c.phase == Phase::Candidate)
        .unwrap()
        .id
        .clone();
    let action = sample
        .receipts
        .iter_mut()
        .find(|r| r.id == "pilot-install")
        .unwrap();
    action.issued_at = 30;
    action.at = 32;
    sample
        .histories
        .iter_mut()
        .find(|h| h.step == "pilot")
        .unwrap()
        .at = 33;
    write(&sample, &dir, "before.json");
    for (file, expected) in [("before.json", "hold"), ("normal.json", "clear")] {
        let r =
            report(twin(&dir).args(["review", "measure", "--review", "saved", "--input", file]));
        let check = r["comparison"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["checkpoint"] == cp)
            .unwrap();
        assert_eq!(check["agrees"], expected);
        assert_eq!(check["installation"], "clear");
        if expected == "hold" {
            assert!(check["next"].as_str().unwrap().contains("completion"));
        }
        let transactions = check["transactions"].as_array().unwrap();
        assert!(!transactions.is_empty());
        assert!(transactions.iter().all(|t| t["agrees"] == expected));
    }
}

#[test]
fn typed_decimal_evidence_uses_paired_intake_without_changing_opaque_identities() {
    use serde_json::json;
    use twin_explain::case::{Document, Study};
    let work = root();
    let mut doc =
        serde_json::to_value(Document::example(Study::Worlds, "possible").unwrap()).unwrap();
    let state = &mut doc["evidence"]["input"];
    let factors = state["factors"].as_array_mut().unwrap();
    factors.push(json!({"id":"history","values":["primary","failover"]}));
    factors.push(json!({"id":"terminal","values":["1","2","3","4","5","6","7","8"]}));
    state["constraints"] = json!([
        {"id":"dispatch-history","evidence":{"source":"model","locator":"expected"},
        "allowed":[[{"field":"history","equals":"primary"},{"field":"active","equals":"east"},{"field":"terminal","equals":"4"}],
                   [{"field":"history","equals":"failover"},{"field":"active","equals":"west"},{"field":"terminal","equals":"6"}]]},
        {"id":"observation","evidence":{"source":"independent-observer","locator":"station"},"allowed":[[{"field":"terminal","equals":"4"}]]}
    ]);
    let mut values = vec![];
    for (n, input) in [
        json!({"unsigned_decimal":"4"}),
        json!({"unsigned_decimal":"04"}),
        json!({"unsigned_decimal":"5"}),
        json!({"unsigned_decimal":"6"}),
        json!("04"),
        json!({"unsigned_decimal":"4","unknown":"1"}),
    ]
    .into_iter()
    .enumerate()
    {
        doc["evidence"]["input"]["constraints"][1]["allowed"][0][0]["equals"] = input;
        let file = format!("case-{n}.json");
        write(&doc, &work, &file);
        let mut command = twin(&work);
        command.args(["explain", "worlds", "--input", &file]);
        if n < 4 {
            let stdout = capture(&mut command, true).stdout;
            let text = String::from_utf8(stdout).unwrap();
            let count = if n == 2 { 0 } else { 1 };
            assert!(text.contains(&format!("consistent assignments {count}")));
            let a = report(&mut command);
            values.push(a["analysis"]["result"].clone());
        } else {
            let err = capture(command.arg("--json"), false);
            assert_eq!(err.status.code(), Some(1));
            assert!(!err.stderr.is_empty() && err.stdout.is_empty());
        }
    }
    assert_eq!(values[0], values[1]);
    assert_eq!(values[0]["coverage"]["consistent_assignments"], 1);
    assert_eq!(values[0]["worlds"][0]["state"]["history"], "primary");
    assert_eq!(values[2]["coverage"]["consistent_assignments"], 0);
    assert_eq!(values[2]["coverage"]["domain"], "conflict");
    assert_eq!(values[3]["coverage"]["consistent_assignments"], 1);
    assert_eq!(values[3]["worlds"][0]["state"]["history"], "failover");
}

#[test]
fn a_required_three_check_plan_cannot_be_shortened_in_the_cli() {
    let work = root();
    let doc = report(twin(&work).args([
        "review",
        "guide",
        "--case",
        "three-check-plan",
        "--save",
        "g",
    ]));
    assert_eq!(
        doc["investigation"]["required_steps"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    for (budget, fits) in [("2", false), ("3", true)] {
        let r = report(twin(&work).args(["step-fit", "--review", "g", "--limit", budget]));
        assert_eq!(r["fits_selected_steps"], fits);
        let err = capture(
            twin(&work).args([
                "step-fit",
                "--review",
                "g",
                "--step",
                "control-a",
                "--step",
                "ingress-b",
                "--limit",
                budget,
            ]),
            false,
        );
        assert_eq!(err.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&err.stderr).contains("omits a required step"));
    }
}

#[test]
fn coherent_completion_tracks_attempt_number_independently_of_the_selected_view() {
    let dir = root();
    for (name, direction) in [("forward", false), ("reverse", true)] {
        let mut c = twin(&dir);
        c.args(["review", "change", "--case", "baseline", "--save", name]);
        if direction {
            c.arg("--reverse");
        }
        report(&mut c);
    }
    capture(
        twin(&dir).args([
            "review",
            "measure",
            "--review",
            "forward",
            "--case",
            "baseline",
            "--emit",
            "sample.json",
        ]),
        true,
    );
    let mut d: waves::Input =
        serde_json::from_slice(&fs::read(dir.join("sample.json")).unwrap()).unwrap();
    for (number, status) in [(2, "completed"), (1, "unverified")] {
        d.receipts
            .iter_mut()
            .find(|r| r.id == "pilot-install")
            .unwrap()
            .attempt = number;
        assert!(
            waves::evaluate(&d)
                .unwrap()
                .coherent_receipts("pilot")
                .is_some()
        );
        let file = format!("attempt-{number}.json");
        write(&d, &dir, &file);
        let mut prior = None;
        for direction in ["forward", "reverse"] {
            let out = report(twin(&dir).args([
                "attempt",
                "--review",
                direction,
                "--input",
                &file,
                "--step",
                "pilot",
                "--operation",
                "op-pilot-install",
                "--number",
                "2",
                "--deadline",
                "20",
                "--display-name",
                "Pilot installation",
            ]));
            assert_eq!(out["direction"], direction);
            assert_eq!(out["assessment"]["status"], status);
            assert_eq!(out["assessment"]["can_execute"], false);
            if let Some(prev) = prior {
                assert_eq!(out["assessment"], prev);
            }
            prior = Some(out["assessment"].clone());
        }
    }
}

#[test]
fn a_valid_operator_handover_is_still_the_wrong_folder_for_a_limited_check() {
    let dir = root();
    report(twin(&dir).args([
        "review", "physical", "--case", "baseline", "--save", "source",
    ]));
    for (chosen, other) in [("limited", "operator"), ("operator", "limited")] {
        let mut issue = twin(&dir);
        issue.args(["review", "handover", "--review", "source", "--save", chosen]);
        if chosen == "limited" {
            issue.arg("--limited");
        }
        let issued = report(&mut issue);
        let check = |scope: &str| {
            let mut c = twin(&dir);
            c.args([
                "review",
                "verify",
                "--review",
                "source",
                "--handover",
                chosen,
                "--expect-scope",
                scope,
            ]);
            c
        };
        assert_eq!(issued, report(&mut check(chosen)));
        let wrong = capture(check(other).arg("--json"), false);
        assert_eq!(wrong.status.code(), Some(1));
        assert!(
            wrong.stdout.is_empty()
                && String::from_utf8_lossy(&wrong.stderr).contains("operation unavailable")
        );
        assert_eq!(issued, report(&mut check(chosen)));
    }
}

#[test]
fn later_knowledge_is_visible_only_at_its_own_review_cut() {
    let dir = root();
    let mut doc = Document::example(Study::Change, "full-plan").unwrap();
    let Evidence::Change(d) = &mut doc.evidence else {
        unreachable!()
    };
    d.current.now_from = 15;
    d.current.now_through = 15;
    let mut later = d.current.reads[0].clone();
    later.at = 13;
    later.known = 20;
    later.revision = "m5".into();
    later.evidence = "registry-E2".into();
    d.current.reads.push(later);
    write(&doc, &dir, "early.json");
    report(twin(&dir).args([
        "review",
        "change",
        "--input",
        "early.json",
        "--save",
        "frozen",
    ]));
    let print = |name: &str| {
        String::from_utf8(
            capture(
                twin(&dir).args(["review", "reopen", "--review", name, "--at", "125"]),
                true,
            )
            .stdout,
        )
        .unwrap()
    };
    let before = print("frozen");
    assert!(!before.contains("registry-E2"));
    let Evidence::Change(d) = &mut doc.evidence else {
        unreachable!()
    };
    d.current.now_from = 25;
    d.current.now_through = 25;
    write(&doc, &dir, "later.json");
    let later =
        report(twin(&dir).args(["review", "change", "--input", "later.json", "--save", "new"]));
    assert_ne!(later["decision"], "clear");
    let after = print("new");
    assert!(after.contains("registry-E2"));
    assert!(
        after.contains("observed tick 13")
            && after.contains("known tick 20")
            && after.contains("review through tick 25"),
        "{after}"
    );
    assert_eq!(before, print("frozen"));
}

#[test]
fn disputed_prior_receipt_or_history_cannot_erase_stops_or_clear_recovery() {
    let dir = root();
    for (plan, sample, operation, number) in [
        ("baseline", "retry-success", "op-pilot-retry", "2"),
        ("reviewed-checks", "check-clean", "op-pilot-install", "1"),
    ] {
        report(twin(&dir).args(["review", "change", "--case", plan, "--save", plan]));
        let file = format!("{sample}.json");
        capture(
            twin(&dir).args([
                "review", "measure", "--review", plan, "--case", sample, "--emit", &file,
            ]),
            true,
        );
        let mut facts: waves::Input =
            serde_json::from_slice(&fs::read(dir.join(&file)).unwrap()).unwrap();
        facts
            .receipts
            .iter_mut()
            .find(|r| r.operation == operation)
            .unwrap()
            .outcome = waves::Outcome::Failed;
        if number == "2" {
            let mut r = facts
                .receipts
                .iter()
                .find(|r| r.id == "pilot-install")
                .unwrap()
                .clone();
            r.evidence = "different-evidence".into();
            facts.receipts.push(r);
        } else {
            facts
                .histories
                .iter_mut()
                .find(|h| h.id == "pilot-history")
                .unwrap()
                .state_version = Some(8);
            facts
                .check_receipts
                .iter_mut()
                .find(|r| r.id == "pilot-before-check")
                .unwrap()
                .id = "pilot-history".into();
        }
        let input = format!("disputed-{file}");
        write(&facts, &dir, &input);
        let a = report(twin(&dir).args(["review", "measure", "--review", plan, "--input", &input]));
        assert_eq!(a["decision"], "block");
        let b = report(twin(&dir).args([
            "attempt",
            "--review",
            plan,
            "--input",
            &input,
            "--step",
            "pilot",
            "--operation",
            operation,
            "--number",
            number,
            "--deadline",
            "20",
            "--current-version",
            "8",
            "--expected-version",
            "8",
        ]));
        assert_eq!(b["step_continuation"], a["decision"]);
        assert_eq!(b["mandatory_failures"].as_array().unwrap().len(), 1);
        assert_eq!(b["mandatory_failures"][0]["operation"], operation);
        assert_eq!(b["recovery_precondition"], "hold");
        assert_eq!(b["can_execute"], false);
    }
}
