//! Contract regressions run with the ordinary paired CLI, never a mock engine.
#![cfg(feature = "paired-tests")]
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn app() -> PathBuf {
    PathBuf::from(std::env::var_os("TWIN_PAIR").expect("xtask supplies the pair"))
        .join(format!("twin{}", std::env::consts::EXE_SUFFIX))
}
fn area(tag: &str) -> PathBuf {
    let path = twin_runtime::input::private_temp().join(format!(
        "extend-{tag}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&path).unwrap();
    path
}
fn call(path: &Path, arguments: &[&str], success: bool) -> Vec<u8> {
    let r = Command::new(app())
        .args(arguments)
        .arg("--json")
        .current_dir(path)
        .output()
        .expect("launch verified CLI");
    assert_eq!(
        r.status.success(),
        success,
        "{arguments:?} {}",
        String::from_utf8_lossy(&r.stderr)
    );
    if success {
        assert!(r.stderr.is_empty());
        let _: Value = serde_json::from_slice(&r.stdout).expect("one JSON document");
    } else {
        assert!(r.stdout.is_empty());
        let err = String::from_utf8_lossy(&r.stderr);
        assert!(
            !err.is_empty() && !err.contains("panicked") && !err.contains("overflowed"),
            "{err}"
        );
    }
    r.stdout
}
fn inventory(p: &Path) -> Vec<(String, Vec<u8>)> {
    let mut entries: Vec<_> = fs::read_dir(p)
        .unwrap()
        .map(|e| {
            let child = e.unwrap();
            assert!(child.file_type().unwrap().is_file());
            (
                child.file_name().into_string().unwrap(),
                fs::read(child.path()).unwrap(),
            )
        })
        .collect();
    entries.sort();
    entries
}
#[test]
fn repeat_and_reopen_observe_the_same_unresolved_deadline() {
    let dir = area("clock");
    let a = call(
        &dir,
        &[
            "extend",
            "recovery",
            "--case",
            "missing-nine",
            "--emit",
            "input.json",
        ],
        true,
    );
    let val: Value = serde_json::from_slice(&a).unwrap();
    assert_eq!(val["assessment"]["decision"], "hold");
    for profile in ["1", "4", "16"] {
        assert_eq!(
            a,
            call(
                &dir,
                &["extend", "--workers", profile, "--input", "input.json"],
                true
            )
        );
    }
    assert_eq!(
        a,
        call(
            &dir,
            &["extend", "--input", "input.json", "--save", "trial"],
            true
        )
    );
    let files = inventory(&dir.join("trial"));
    assert_eq!(
        a,
        call(
            &dir,
            &["extend", "--review", "trial", "--export", "report.json"],
            true
        )
    );
    assert_eq!(
        a,
        call(
            &dir,
            &["extend", "--input", "input.json", "--verify", "report.json"],
            true
        )
    );
    call(
        &dir,
        &["extend", "--review", "trial", "--export", "report.json"],
        false,
    );
    call(
        &dir,
        &["extend", "--input", "input.json", "--save", "trial"],
        false,
    );
    call(
        &dir,
        &["extend", "--review", "trial", "--save", "trial/nested"],
        false,
    );
    call(
        &dir,
        &[
            "extend",
            "--input",
            "input.json",
            "--export",
            "trial/more.json",
        ],
        false,
    );
    call(&dir, &["extend", "replay", "--input", "input.json"], false);
    call(&dir, &["extend", "--input", "report.json"], false);
    assert_eq!(files, inventory(&dir.join("trial")));
    assert_eq!(fs::read(dir.join("report.json")).unwrap(), a);
    fs::write(dir.join("trial/report.json"), b"{}").unwrap();
    call(&dir, &["extend", "--review", "trial"], false);
}

#[test]
fn a_minimum_only_replays_from_its_actual_parent() {
    let root = area("proof");
    call(
        &root,
        &["extend", "replay", "--case", "broad", "--save", "full"],
        true,
    );
    let before = inventory(&root.join("full"));
    let brief = call(
        &root,
        &[
            "extend",
            "--review",
            "full",
            "--minimize",
            "--save",
            "minimal",
        ],
        true,
    );
    assert_eq!(
        brief,
        call(
            &root,
            &[
                "extend",
                "--review",
                "full",
                "--minimize",
                "--check-case",
                "minimal"
            ],
            true
        )
    );
    let lost = call(
        &root,
        &[
            "extend",
            "--review",
            "minimal",
            "--withdraw",
            "--save",
            "omitted",
        ],
        true,
    );
    assert_eq!(lost, call(&root, &["extend", "--review", "omitted"], true));
    assert_eq!(
        lost,
        call(
            &root,
            &[
                "extend",
                "--review",
                "minimal",
                "--withdraw",
                "--check-case",
                "omitted"
            ],
            true
        )
    );
    call(
        &root,
        &[
            "extend",
            "--input",
            "minimal/input.json",
            "--withdraw",
            "--check-case",
            "omitted",
        ],
        false,
    );
    let q: Value = serde_json::from_slice(&lost).unwrap();
    assert_eq!(q["assessment"]["decision"], "hold");
    assert_eq!(q["assessment"]["findings"][1]["decision"], "clear");
    assert_eq!(before, inventory(&root.join("full")));
    fs::write(
        root.join("minimal/record.json"),
        fs::read(root.join("full/record.json")).unwrap(),
    )
    .unwrap();
    call(&root, &["extend", "--review", "minimal"], false);
}

#[test]
fn staging_and_existing_evidence_are_never_output_folders() {
    let root = area("ownership");
    let part = root.join(".compare-44-123456.part");
    call(&root, &["extend", "inventory", "--save", "case"], true);
    fs::rename(root.join("case"), &part).unwrap();
    call(&part, &["extend", "--review", "."], false);
    call(&part, &["extend", "--input", "input.json"], false);
    call(&part, &["extend", "journey", "--emit", "more.json"], false);
    fs::create_dir(root.join("source")).unwrap();
    fs::write(root.join("source/d1.csv"), b"synthetic\n").unwrap();
    call(
        &root,
        &["review", "physical", "--case", "baseline", "--save", "s3"],
        true,
    );
    call(
        &root,
        &[
            "review",
            "handover",
            "--review",
            "s3",
            "--save",
            "package",
            "--limited",
        ],
        true,
    );
    let verify = [
        "review",
        "verify",
        "--review",
        "s3",
        "--handover",
        "package",
        "--expect-scope",
        "limited",
    ];
    let delivered = call(&root, &verify, true);
    for sub in ["s3", "package", "source"] {
        let before = inventory(&root.join(sub));
        for (flag, file) in [
            ("--save", "more"),
            ("--emit", "more.json"),
            ("--export", "more.json"),
        ] {
            call(
                &root,
                &["extend", "journey", flag, &format!("{sub}/{file}")],
                false,
            );
        }
        assert_eq!(before, inventory(&root.join(sub)));
    }
    assert_eq!(delivered, call(&root, &verify, true));
}

#[test]
fn bad_user_data_is_distinct_from_an_unknown_command_or_a_missing_reader() {
    let root = area("input");
    fs::write(
        root.join("input.json"),
        br#"{"format":"ntwin-extend/1","kind":"journey","input":{},"input":{}}"#,
    )
    .unwrap();
    let r = Command::new(app())
        .args(["extend", "--input", "input.json", "--json"])
        .current_dir(root)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(3));
    assert!(r.stdout.is_empty() && r.stderr.starts_with(b"S4 input rejected"));
}
