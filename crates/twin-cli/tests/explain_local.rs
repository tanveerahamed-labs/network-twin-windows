//! Exercise synthetic input, ordinary executable and local replay together.
#![cfg(feature = "paired-tests")]
#![forbid(unsafe_code)]
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
static N: AtomicU64 = AtomicU64::new(1);
fn folder() -> PathBuf {
    let tmp = twin_runtime::input::private_temp();
    #[cfg(windows)]
    assert!(
        tmp.to_string_lossy()
            .to_ascii_lowercase()
            .starts_with(r"c:\")
    );
    let p = tmp.join(format!(
        "s2-case-{}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&p).unwrap();
    p
}
fn cli(dir: &Path, args: &[&str], success: bool) -> Output {
    let base = PathBuf::from(std::env::var_os("TWIN_PAIR").unwrap());
    let output = Command::new(base.join(format!("twin{}", std::env::consts::EXE_SUFFIX)))
        .current_dir(dir)
        .args(["explain", "--json"])
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        output.status.success(),
        success,
        "{args:?} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}
fn answer(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_slice(&cli(dir, args, true).stdout).unwrap()
}
fn get(p: &Path, file: &str) -> Value {
    serde_json::from_slice(&fs::read(p.join(file)).unwrap()).unwrap()
}
fn put(p: &Path, file: &str, v: &Value) {
    fs::write(p.join(file), serde_json::to_vec(v).unwrap()).unwrap()
}
fn outcome(v: &Value) -> &Value {
    &v["analysis"]["result"]
}
#[test]
fn replay_checks_actual_input_and_result() {
    let d = folder();
    let a = answer(&d, &["flow", "--case", "baseline", "--save", "ledger"]);
    assert_eq!(
        a,
        answer(&d, &["reopen", "--forecast", "ledger", "--workers", "16"])
    );
    let root = d.join("ledger");
    let mut altered = get(&root, "answer.json");
    altered["analysis"]["result"]["decision"] = json!("clear");
    put(&root, "answer.json", &altered);
    let b = fs::read(root.join("answer.json")).unwrap();
    let mut receipt = get(&root, "receipt.json");
    receipt["answer"] = json!(twin_core::digest(&b));
    put(&root, "receipt.json", &receipt);
    assert!(
        cli(&d, &["reopen", "--forecast", "ledger"], false)
            .stdout
            .is_empty()
    );
}
#[test]
fn archive_keeps_budget_and_refuses_a_partial_save() {
    let d = folder();
    let a = answer(
        &d,
        &[
            "order",
            "--case",
            "good-first",
            "--budget",
            "2",
            "--save",
            "done",
        ],
    );
    assert_eq!(get(&d.join("done"), "receipt.json")["budget"], 2);
    assert_eq!(a, answer(&d, &["reopen", "--forecast", "done"]));
    let b = answer(
        &d,
        &[
            "order",
            "--case",
            "good-first",
            "--budget",
            "1",
            "--delay-first",
            "--workers",
            "16",
            "--save",
            "not-complete",
        ],
    );
    assert!(b["result_digest"].is_null() && !d.join("not-complete").exists());
    assert_eq!(outcome(&b)["prefix"], json!(["A"]));
    assert_eq!(outcome(&b)["decision"], "hold");
    let p = answer(
        &d,
        &["incident", "--case", "baseline", "--interrupt-after", "1"],
    );
    assert!(p["result_digest"].is_null() && outcome(&p).get("history").is_none());
}
#[test]
fn imported_bypass_dominates_an_unknown_and_never_carries_z() {
    let d = folder();
    cli(
        &d,
        &["flow", "--case", "bypass", "--emit", "input.json"],
        true,
    );
    let mut f = get(&d, "input.json");
    f["evidence"]["input"]["support"]["dnat"] = json!("unknown");
    put(&d, "input.json", &f);
    let a = answer(&d, &["flow", "--input", "input.json"]);
    assert_eq!(outcome(&a)["decision"], "block");
    assert_eq!(outcome(&a)["subjects"][1]["verdict"], "block");
    assert_eq!(outcome(&a)["subjects"][0]["verdict"], "hold");
    f["evidence"]["input"]["network_observation"] = json!({"result":"clear"});
    put(&d, "input.json", &f);
    assert!(
        cli(&d, &["flow", "--input", "input.json"], false)
            .stdout
            .is_empty()
    );
}
#[test]
fn assessment_requires_independent_trials_and_both_control_samples() {
    let d = folder();
    answer(&d, &["flow", "--case", "narrow", "--save", "predict"]);
    cli(
        &d,
        &[
            "assess",
            "--forecast",
            "predict",
            "--emit",
            "observations.json",
        ],
        true,
    );
    let mut doc = get(&d, "observations.json");
    let v = doc["records"].as_array_mut().unwrap();
    assert_eq!(v.len(), 5);
    for (i, r) in v.iter_mut().enumerate() {
        r["actual"] = r["intended"].clone();
        r["linked"] = json!(true);
        r["authoritative"] = json!(true);
        let (kind, where_) = match i {
            0 | 1 => ("delivered", "warehouse.client"),
            2 => ("named_deny", "G"),
            _ => ("discard", "only-return"),
        };
        r["kind"] = json!(kind);
        r["location"] = json!(where_);
    }
    put(&d, "observations.json", &doc);
    let a = answer(
        &d,
        &[
            "assess",
            "--forecast",
            "predict",
            "--input",
            "observations.json",
        ],
    );
    assert_eq!(a["agreement"], "clear");
    // A discard in one phase and delivery in another do not conflict.
    let mut mixed = doc.clone();
    let x = &mut mixed["records"][4];
    x["kind"] = json!("delivered");
    x["location"] = json!("B.db-facing");
    put(&d, "observations.json", &mixed);
    let counterexample = answer(
        &d,
        &[
            "assess",
            "--forecast",
            "predict",
            "--input",
            "observations.json",
        ],
    );
    assert_eq!(counterexample["checks"][3]["observed"], "block");
    assert_eq!(counterexample["agreement"], "block");
    let v = doc["records"].as_array_mut().unwrap();
    v[1]["trial"] = v[0]["trial"].clone();
    v.pop();
    put(&d, "observations.json", &doc);
    let b = answer(
        &d,
        &[
            "assess",
            "--forecast",
            "predict",
            "--input",
            "observations.json",
        ],
    );
    for i in [0, 1, 3] {
        assert_eq!(b["checks"][i]["observed"], "hold");
    }
}
#[test]
fn restricted_output_excludes_a_foreign_ledger() {
    let d = folder();
    let a = answer(&d, &["incident", "--case", "baseline", "--restricted"]);
    let b = answer(&d, &["incident", "--case", "withdrawn", "--restricted"]);
    assert_eq!(a, b);
    assert_eq!(a["permitted"].as_object().unwrap().len(), 1);
    cli(
        &d,
        &["capacity", "--case", "shared", "--emit", "capacity.json"],
        true,
    );
    let mut q = get(&d, "capacity.json");
    q["evidence"]["input"]["aggregate_authorized"] = json!(false);
    put(&d, "capacity.json", &q);
    assert!(
        cli(
            &d,
            &["capacity", "--input", "capacity.json", "--save", "private"],
            false
        )
        .stdout
        .is_empty()
    );
    assert!(!d.join("private").exists());
    let restricted = answer(
        &d,
        &["capacity", "--input", "capacity.json", "--restricted"],
    );
    assert_eq!(restricted["permitted"]["result"], "hold");
    assert!(restricted.get("analysis").is_none());
}
