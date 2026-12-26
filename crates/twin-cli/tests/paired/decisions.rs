//! Use the staged CLI twice so saved evidence and interactive decisions cannot drift.
use super::*;
use serde_json::json;
use twin_compare::case as compare;
use twin_explain::{
    case as explain,
    flow::{Prerequisite, Presence, SupportChoice},
};

fn stored(question: &[u8], command: &[&str], reopen: &[&str]) -> (PathBuf, Value) {
    let dir = root();
    let file = dir.join("question.json");
    fs::write(&file, question).unwrap();
    let first =
        report(
            twin(&dir)
                .args(command)
                .args(["--input", "question.json", "--save", "saved"]),
        );
    let again = report(twin(&dir).args(reopen));
    assert_eq!(first, again, "{command:?} changed on reopen");
    assert_eq!(fs::read(file).unwrap(), question);
    (dir, again)
}

fn warehouse(key_b: &str, polarity_b: bool, reverse: bool) -> Value {
    let mut doc = explain::Document::example(explain::Study::Compare, "narrow").unwrap();
    let explain::Evidence::Compare(pair) = &mut doc.evidence else {
        unreachable!()
    };
    pair.baseline.clone_from(&pair.candidate);
    let input = &mut pair.candidate;
    input.support.path_a = Presence::Unknown;
    input.support.path_b = Presence::Unknown;
    input.card.support_choices = vec![
        SupportChoice {
            stage: Prerequisite::PathA,
            variable: "blue".into(),
            available_when: true,
            source: "north-feed".into(),
        },
        SupportChoice {
            stage: Prerequisite::PathB,
            variable: key_b.into(),
            available_when: polarity_b,
            source: "south-feed".into(),
        },
    ];
    if reverse {
        input.card.support_choices.reverse();
    }
    let (dir, saved) = stored(
        &serde_json::to_vec(&doc).unwrap(),
        &["explain", "compare"],
        &[
            "explain",
            "reopen",
            "--forecast",
            "saved",
            "--workers",
            "16",
        ],
    );
    let result = &saved["analysis"]["result"];
    let words = capture(
        twin(&dir).args(["explain", "reopen", "--forecast", "saved"]),
        true,
    );
    let label = match result["warehouse"].as_str().unwrap() {
        "hold" => "Hold",
        "block" => "Block",
        other => panic!("unexpected warehouse value {other}"),
    };
    assert!(
        String::from_utf8(words.stdout)
            .unwrap()
            .contains(&format!("warehouse {label}"))
    );
    for subject in ["a", "b"] {
        let row = result["changes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["subject"] == subject)
            .unwrap();
        assert_eq!(row["same_question"], true);
        assert_eq!(row["after"], "hold");
        assert!(row["selected_pair"].is_array());
        assert_eq!(row["selected_pair"][0], 0);
        assert_eq!(row["first_stage"], "Proxy adjacency");
        let index = row["selected_pair"][1].as_u64().unwrap() as usize;
        let trace = result["candidate"]["worlds"][index]["traces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["subject"] == subject)
            .unwrap();
        assert_eq!(trace["result"], "block");
    }
    assert_eq!(result["isolation"], "clear");
    result.clone()
}

#[test]
fn warehouse_requires_one_common_assignment_on_reopen() {
    let a = warehouse("blue", false, false);
    let b = warehouse("blue", false, true);
    for result in [a, b] {
        let worlds = result["candidate"]["worlds"].as_array().unwrap();
        assert_eq!(worlds.len(), 2);
        for w in worlds {
            let supply = w["assumptions"].as_array().unwrap();
            assert_eq!(supply.len(), 2);
            assert_ne!(supply[0]["available"], supply[1]["available"]);
        }
        assert_eq!(result["mandatory"], "block");
        assert_eq!(result["warehouse"], "block");
    }
}

#[test]
fn aligned_and_independent_warehouse_paths_keep_conditional_success() {
    for (key, polarity, n) in [("blue", true, 2), ("green", false, 4)] {
        let r = warehouse(key, polarity, true);
        let worlds = r["candidate"]["worlds"].as_array().unwrap();
        assert_eq!(worlds.len(), n);
        assert_eq!(worlds.iter().filter(|w| w["result"] == "clear").count(), 1);
        assert_eq!(r["warehouse"], "hold");
        assert_eq!(r["mandatory"], "hold");
    }
}

fn population(left: usize, right: usize, complete: bool, reverse: bool) -> (String, String) {
    let mut doc = compare::Document::example(compare::Study::Cohorts, "baseline").unwrap();
    let compare::Evidence::Cohorts(input) = &mut doc.evidence else {
        unreachable!()
    };
    input.question.minimum = 3;
    for (capture, count, closed) in [(&mut input.a, left, true), (&mut input.b, right, complete)] {
        let page = &mut capture.inventory.as_mut().unwrap().pages[0];
        let sample = page.rows[0].clone();
        page.last = closed;
        page.rows = (0..count)
            .map(|index| {
                let mut row = sample.clone();
                row.key.id = format!("seat-{index}");
                row.witness = format!("reading-{index}");
                row
            })
            .collect();
        if reverse {
            page.rows.reverse()
        }
    }
    let (_, answer) = stored(
        &serde_json::to_vec(&doc).unwrap(),
        &["review", "cohorts"],
        &["review", "reopen", "--review", "saved"],
    );
    let cells = &answer["analysis"]["result"]["cells"];
    assert_eq!(cells[1]["count_lower"], left);
    assert_eq!(cells[3]["count_lower"], right);
    if complete {
        assert_eq!(cells[3]["count_upper"], right)
    } else {
        assert!(cells[3]["count_upper"].is_null())
    }
    let findings = answer["findings"].as_array().unwrap();
    let lookup = |id: &str| findings.iter().find(|f| f["id"] == id).unwrap();
    let bound = lookup("cohort.population");
    assert_eq!(bound["witnesses"], json!(["A", "B"]));
    assert_eq!(lookup("cohort.joint")["verdict"], answer["decision"]);
    (
        bound["verdict"].as_str().unwrap().into(),
        answer["decision"].as_str().unwrap().into(),
    )
}

#[test]
fn a_closed_nonempty_shortfall_is_a_failure_on_either_side() {
    let observations = [
        population(2, 2, true, false),
        population(2, 2, true, true),
        population(3, 2, true, false),
        population(2, 3, true, true),
        population(2, 2, false, false),
    ];
    for (scope, overall) in observations {
        assert_eq!(scope, "block");
        assert_eq!(overall, "block");
    }
}

#[test]
fn exact_population_and_open_inventory_are_different() {
    for (n, closed, expected) in [(2, false, "hold"), (3, true, "clear"), (4, true, "clear")] {
        let (scope, overall) = population(3, n, closed, true);
        assert_eq!(scope, expected);
        assert_eq!(overall, expected);
    }
}

fn cloud(field: &str, other_denied: bool, reverse: bool, common_tunnel: bool) -> (String, String) {
    let name = if common_tunnel {
        "shared-tunnel"
    } else {
        "separate-paths"
    };
    let mut doc: Value =
        serde_json::from_slice(&twin_extend::make_example("platform", name).unwrap()).unwrap();
    let entries = doc["input"]["study"]["cloud"]["observations"]
        .as_array_mut()
        .unwrap();
    let mut disputed = entries[0].clone();
    disputed["id"] = json!("second-reading");
    disputed[field] = json!(false);
    if other_denied {
        entries[1]["interface_security"] = json!(false)
    }
    entries.push(disputed);
    if reverse {
        entries.reverse()
    }
    let (dir, r) = stored(
        &serde_json::to_vec(&doc).unwrap(),
        &["extend"],
        &[
            "extend",
            "--review",
            "saved",
            "--workers",
            "4",
            "--export",
            "report.json",
        ],
    );
    let verified = report(twin(&dir).args([
        "extend",
        "--workers",
        "16",
        "--input",
        "question.json",
        "--verify",
        "report.json",
    ]));
    assert_eq!(verified, r);
    let answer = &r["assessment"];
    let findings = answer["findings"].as_array().unwrap();
    let get = |id: &str| findings.iter().find(|x| x["id"] == id).unwrap();
    let conflict = get("cloud-conflict");
    assert_eq!(conflict["decision"], "hold");
    let anchors = r["anchors"].as_array().unwrap();
    for i in [0, 2] {
        let pointer = format!("/input/study/cloud/observations/{i}");
        assert!(
            conflict["witnesses"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str() == Some(pointer.as_str()))
        );
        assert!(anchors.iter().any(|a| a["pointer"] == pointer));
    }
    if other_denied {
        assert_eq!(get("cloud-fallback")["decision"], "block");
    }
    if common_tunnel {
        assert_eq!(get("cloud-diversity")["decision"], "block");
    }
    (
        get("cloud-primary")["decision"].as_str().unwrap().into(),
        answer["decision"].as_str().unwrap().into(),
    )
}

#[test]
fn opposed_device_evidence_is_retained_in_both_orders() {
    for (lane, overall) in [
        cloud("route_policy", false, false, false),
        cloud("route_policy", false, true, false),
        cloud("interface_security", false, false, false),
        cloud("interface_security", false, true, false),
    ] {
        assert_eq!(lane, "hold");
        assert_eq!(overall, "hold");
    }
}

#[test]
fn a_disputed_field_does_not_clear_a_separate_failure() {
    for (lane, overall) in [
        cloud("route_policy", true, true, false),
        cloud("route_policy", true, false, false),
        cloud("interface_security", false, false, true),
        cloud("interface_security", false, true, true),
    ] {
        assert_eq!(overall, "block");
        assert_eq!(lane, "hold");
    }
}
