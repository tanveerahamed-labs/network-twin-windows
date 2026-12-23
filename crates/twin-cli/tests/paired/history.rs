//! G4 paired checks use the ordinary executable, published history reader,
//! and real local files. None of the controls can alter the original case.
use super::*;
use twin_compare::{
    case::{Document, Evidence, Study},
    guide,
};

#[test]
fn distinct_phase_tabs_survive_reverse_reopen_and_are_bound_to_the_selection() {
    let dir = root();
    let mut expected = Vec::new();
    for phase in ["before", "after", "reversed"] {
        let answer = report(twin(&dir).args([
            "review",
            "physical",
            "--case",
            "baseline",
            "--element",
            "port-050",
            "--focus",
            "ph-after-move-2",
            "--reverse",
            "--phase",
            phase,
            "--save",
            phase,
        ]));
        assert_eq!(answer["focus"]["phase"], phase);
        assert_eq!(answer["focus"]["direction"], "reverse");
        assert_eq!(answer["focus"]["element"], "port-050");
        assert_eq!(answer["focus"]["finding"], "ph-after-move-2");
        expected.push(answer);
    }
    for pair in expected.windows(2) {
        assert_eq!(pair[0]["revision"], pair[1]["revision"]);
        assert_eq!(pair[0]["analysis"], pair[1]["analysis"]);
        assert_ne!(pair[0]["focus"], pair[1]["focus"]);
    }
    for phase in ["reversed", "after", "before"] {
        let answer = report(twin(&dir).args(["review", "reopen", "--review", phase]));
        assert_eq!(answer, expected.pop().unwrap());
        let limited =
            report(twin(&dir).args(["review", "preview", "--review", phase, "--limited"]));
        assert!(limited["report"]["focus"].is_null());
        refused(twin(&dir).args(["review", "reinterpret", "--review", phase]));
    }
    refused(twin(&dir).args(["review", "change", "--phase", "after"]));
    refused(twin(&dir).args(["review", "reopen", "--review", "before", "--phase", "after"]));
    refused(twin(&dir).args(["review", "physical", "--phase", "unknown"]));
    let selected = dir.join("after/review.json");
    let old = fs::read_to_string(&selected).unwrap();
    let changed = old.replace(r#""phase":"after""#, r#""phase":"before""#);
    assert_ne!(old, changed);
    fs::write(selected, changed).unwrap();
    for op in ["reopen", "reinterpret"] {
        refused(twin(&dir).args(["review", op, "--review", "after"]));
    }
    // A valid but partial folder cannot be reinterpreted as a complete save.
    fs::create_dir(dir.join("partial")).unwrap();
    for file in ["review.json", "question.json", "result.json"] {
        fs::copy(
            dir.join("before").join(file),
            dir.join("partial").join(file),
        )
        .unwrap();
    }
    let failure = capture(
        twin(&dir).args(["review", "reopen", "--review", "partial"]),
        false,
    );
    assert!(String::from_utf8_lossy(&failure.stderr).contains("investigation.json"));
    refused(twin(&dir).args([
        "review",
        "reinterpret",
        "--review",
        "partial",
        "--save",
        "bad",
    ]));
    assert!(!dir.join("bad").exists());
}

#[test]
fn history_replays_across_two_index_moves_without_treating_a_filter_as_a_missing_event() {
    let dir = root();
    let mut doc = Document::example(Study::Continuity, "member-changed").unwrap();
    doc.access.map = "B7".into();
    fs::write(dir.join("history.json"), serde_json::to_vec(&doc).unwrap()).unwrap();
    report(twin(&dir).args([
        "review",
        "continuity",
        "--input",
        "history.json",
        "--save",
        "case",
    ]));
    let request = |baseline: &str| {
        let mut c = twin(&dir);
        c.args(["lineage", "--review", "case", "--baseline", baseline]);
        c
    };
    let v4 = report(request("B7").args(["--reader", "4", "--save", "index"]));
    assert_eq!(v4["schema"], 3);
    assert_eq!(v4["verified_events"], 3);
    let first = v4["view"]["events"][0]["id"].as_str().unwrap();
    fs::rename(dir.join("index"), dir.join("moved")).unwrap();
    for (baseline, maximum, message) in [
        ("B8", "3", "saved baseline differs"),
        ("B7", "2", "unsupported lineage schema"),
    ] {
        let failure = capture(
            request(baseline).args(["--verify", "moved", "--schema-max", maximum, "--json"]),
            false,
        );
        assert_eq!(failure.status.code(), Some(1));
        assert!(failure.stdout.is_empty());
        assert!(String::from_utf8_lossy(&failure.stderr).contains(message));
    }
    let v5 = report(request("B7").args(["--reader", "5", "--verify", "moved"]));
    assert_eq!(v5["lineage_sha256"], v4["lineage_sha256"]);
    assert_eq!(v4["reader_revision"], 4);
    assert_eq!(v5["reader_revision"], 5);
    assert!(v4["view"]["events"][1]["changes"].is_null());
    assert!(v5["view"]["events"][1]["changes"].is_object());
    let hidden =
        report(request("B7").args(["--verify", "moved", "--hide-event", first, "--tab", "Other"]));
    assert_eq!(hidden["verified_events"], 3);
    assert_eq!(hidden["view"]["events"].as_array().unwrap().len(), 2);
    assert_eq!(hidden["lineage_sha256"], v5["lineage_sha256"]);
    let relabeled = report(request("B7").args(["--verify", "moved", "--tab", "Other"]));
    assert_eq!(relabeled["view"]["events"], v5["view"]["events"]);
    fs::rename(dir.join("moved"), dir.join("again")).unwrap();
    assert_eq!(
        v4,
        report(request("B7").args(["--reader", "4", "--verify", "again"]))
    );
    let f = dir.join("again/lineage.json");
    let mut cut: Value = serde_json::from_slice(&fs::read(&f).unwrap()).unwrap();
    cut["cuts"].as_array_mut().unwrap().remove(0);
    fs::write(f, serde_json::to_vec(&cut).unwrap()).unwrap();
    refused(request("B7").args(["--verify", "again"]));
    refused(request("B7").args(["--save", "case/inside"]));
    assert!(!dir.join("case/inside").exists());
    assert_eq!(v4, report(request("B7").args(["--reader", "4"])));
}

#[test]
fn fixed_investigation_step_budget_is_not_a_new_permission_or_global_search() {
    let work = root();
    let mut doc = Document::example(Study::Guide, "baseline").unwrap();
    let Evidence::Guide(q) = &mut doc.evidence else {
        unreachable!()
    };
    let guide::Input::Investigation(case) = q.as_mut() else {
        unreachable!()
    };
    case.evidence.clear();
    fs::write(work.join("guide.json"), serde_json::to_vec(&doc).unwrap()).unwrap();
    report(twin(&work).args([
        "review",
        "guide",
        "--input",
        "guide.json",
        "--save",
        "guide",
    ]));
    for (limit, expected) in [("3", true), ("2", false)] {
        let a = report(twin(&work).args([
            "step-fit",
            "--review",
            "guide",
            "--step",
            "control-a",
            "--step",
            "guest-isolation",
            "--step",
            "ingress-b",
            "--limit",
            limit,
        ]));
        assert_eq!(a["fits_selected_steps"], expected);
        assert_eq!(a["can_execute"], false);
        assert_eq!(a["other_strategies_evaluated"], false);
    }
    refused(twin(&work).args([
        "step-fit",
        "--review",
        "guide",
        "--step",
        "control-a",
        "--step",
        "control-a",
        "--limit",
        "3",
    ]));
    refused(twin(&work).args([
        "step-fit",
        "--review",
        "guide",
        "--step",
        "no-such-permit",
        "--limit",
        "3",
    ]));
}
