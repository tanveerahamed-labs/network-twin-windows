//! Full-process, local-only checks. xtask stages a fresh, pinned reader first.
#![cfg(feature = "paired-tests")]
#![forbid(unsafe_code)]
use rusqlite::Connection;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use twin_core::{Role, exercise};
#[path = "paired/boundaries.rs"]
mod boundaries;
#[path = "paired/decisions.rs"]
mod decisions;
#[path = "paired/handovers.rs"]
mod handovers;
#[path = "paired/history.rs"]
mod history;
#[path = "paired/preservation.rs"]
mod preservation;
#[path = "paired/scale.rs"]
mod scale;
#[path = "paired/tools.rs"]
mod tools;
static NUMBER: AtomicU64 = AtomicU64::new(0);
fn root() -> PathBuf {
    let t = twin_runtime::input::private_temp();
    assert!(t.is_absolute());
    #[cfg(windows)]
    assert!(t.to_string_lossy().to_ascii_lowercase().starts_with("c:\\"));
    let dir = t.join(format!(
        "ntwin-review-{}-{}-{}",
        std::process::id(),
        NUMBER.fetch_add(1, Ordering::Relaxed),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    dir
}
fn pair() -> PathBuf {
    std::env::var_os("TWIN_PAIR")
        .expect("run via cargo run -p xtask -- test")
        .into()
}
fn twin(dir: &Path) -> Command {
    let mut c = Command::new(pair().join(format!("twin{}", std::env::consts::EXE_SUFFIX)));
    c.current_dir(dir);
    c
}
fn capture(c: &mut Command, expected: bool) -> Output {
    let v = c.output().unwrap();
    assert_eq!(
        v.status.success(),
        expected,
        "{c:?}\n{}",
        String::from_utf8_lossy(&v.stderr)
    );
    v
}
fn report(c: &mut Command) -> Value {
    let v = capture(c.arg("--json"), true);
    serde_json::from_slice(&v.stdout).unwrap()
}
fn refused(c: &mut Command) {
    let v = capture(c.arg("--json"), false);
    assert!(v.stdout.is_empty());
}
fn make_inputs(root: &Path, n: u16) -> PathBuf {
    let dir = root.join(format!("x{n}"));
    fs::create_dir(&dir).unwrap();
    for (r, b) in exercise::example(n).unwrap() {
        fs::write(dir.join(r.filename()), b).unwrap()
    }
    dir
}
#[test]
fn source_review_and_identical_reopen() {
    let work = root();
    let f = make_inputs(&work, 1);
    let a = report(twin(&work).arg("inspect").arg(&f));
    assert_eq!(a["answers"][3]["state"], "lower");
    assert_eq!(a["answers"][3]["file_only"], true);
    let exact =
        report(
            twin(&work)
                .arg("inspect")
                .arg(&f)
                .args(["--training", "--save", "case.db"]),
        );
    assert_eq!(exact["answers"][3]["state"], "exact");
    let next = report(twin(&work).args(["demo", "--case", "5", "--save", "case.db"]));
    assert_eq!(next["answers"][3]["values"], serde_json::json!([]));
    assert_eq!(
        report(twin(&work).args(["reopen", "case.db", "--revision", "1"])),
        exact
    );
    assert_eq!(
        report(twin(&work).args(["demo", "--case", "1", "--save", "case.db"])),
        exact
    );
    assert_eq!(report(twin(&work).args(["reopen", "case.db"])), next);
    assert_eq!(
        report(twin(&work).args(["history", "case.db"]))
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn text_is_unbound_without_automatic_cataloging() {
    let work = root();
    let dir = work.join("raw-unbound");
    fs::create_dir(&dir).unwrap();
    let path = dir.join("sample.txt");
    let bytes = "évidence\r\n\nobserved 09:00";
    fs::write(&path, bytes).unwrap();
    let preview = report(twin(&work).arg("text").arg(&path).args(["--line", "1"]));
    assert_eq!(preview["tier"], "unbound");
    assert_eq!(preview["claims"], serde_json::json!([]));
    assert_eq!(preview["text"], "évidence");
    assert_eq!(preview["receipt"]["lines"][0]["end"], 9);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    refused(
        twin(&work)
            .arg("text")
            .arg(&path)
            .arg("--archive")
            .arg(dir.join("in-source")),
    );
    refused(
        twin(&work)
            .arg("text")
            .arg(&path)
            .args(["--archive", "no-entry", "--line", "4"]),
    );
    assert!(!work.join("no-entry").exists());
    let saved =
        report(
            twin(&work)
                .arg("text")
                .arg(&path)
                .args(["--line", "1", "--archive", "archive"]),
        );
    assert_eq!(preview, saved);
    let reopened = report(twin(&work).args(["text", "archive", "--reopen", "--line", "1"]));
    assert_eq!(preview, reopened);
    let invalid = work.join("incomplete");
    fs::create_dir(&invalid).unwrap();
    for f in ["capture.txt", "receipt.json"] {
        fs::write(
            invalid.join(f),
            fs::read(work.join("archive").join(f)).unwrap(),
        )
        .unwrap()
    }
    fs::write(invalid.join("capture.txt"), b"changed").unwrap();
    refused(twin(&work).arg("text").arg(&invalid).arg("--reopen"));
    fs::write(invalid.join("capture.txt"), bytes).unwrap();
    fs::write(invalid.join(".pending"), b"").unwrap();
    refused(twin(&work).arg("text").arg(invalid).arg("--reopen"));
    fs::write(&path, b"\x00bad").unwrap();
    refused(twin(&work).arg("text").arg(&path));
}

#[test]
fn revocation_follows_the_selected_profile_into_signed_handoff() {
    let work = root();
    let folder = make_inputs(&work, 1);
    refused(&mut exercise_packet(
        &work,
        "x10-revoked",
        true,
        "derived",
        "4",
        "selected",
    ));
    let x = fixture("x10-limited", false);
    let dest = work.join("withheld");
    refused(
        twin(&work)
            .arg("handoff")
            .arg(folder)
            .args([
                "--case",
                "10",
                "--form",
                "derived",
                "--profile",
                "selected",
                "--to",
            ])
            .arg(&dest)
            .arg("--authority")
            .arg(x.join("authority"))
            .arg("--approval")
            .arg(x.join("bundle")),
    );
    assert!(!dest.exists());
}
#[test]
fn reverse_file_creation_keeps_digests_and_cost() {
    let work = root();
    for (case, name) in [(1, "x01-derived"), (10, "x10-limited")] {
        let folder = work.join(name);
        fs::create_dir(&folder).unwrap();
        let files = exercise::example(case).unwrap();
        for (role, bytes) in files.iter().rev() {
            fs::write(folder.join(role.filename()), bytes).unwrap()
        }
        let mut prior = None;
        for n in [1, 4, 16] {
            let run = report(
                twin(&work)
                    .arg("run")
                    .arg(&folder)
                    .arg("--case")
                    .arg(case.to_string())
                    .arg("--workers")
                    .arg(n.to_string())
                    .arg("--journal")
                    .arg(format!("{case}-{n}.jsonl")),
            );
            let observed = (
                run["answer"].clone(),
                run["result_sha256"].clone(),
                run["step"]["completed_digest"].clone(),
            );
            if let Some(old) = prior.replace(observed.clone()) {
                assert_eq!(old, observed)
            }
            assert_eq!(run["step"]["workers_started"], n);
            assert!(run["step"]["peak_active"].as_u64().unwrap() <= 2);
        }
    }
}
#[test]
fn damaged_catalog_cannot_be_acknowledged() {
    let work = root();
    capture(twin(&work).args(["demo", "--save", "case.db"]), true);
    for sql in [
        "UPDATE revisions SET entry_count=2",
        "UPDATE revisions SET version='stale'",
        "UPDATE revisions SET proof='wrong'",
        "UPDATE evidence SET payload=X'01'",
    ] {
        let dst = work.join("bad.db");
        fs::copy(work.join("case.db"), &dst).unwrap();
        {
            let db = Connection::open(&dst).unwrap();
            db.execute(sql, []).unwrap();
        }
        let b = fs::read(&dst).unwrap();
        refused(twin(&work).args(["reopen", "bad.db"]));
        refused(twin(&work).args(["demo", "--save", "bad.db"]));
        assert_eq!(fs::read(&dst).unwrap(), b);
    }
}
#[test]
fn bad_input_never_changes_head() {
    let work = root();
    let f = make_inputs(&work, 1);
    let before = report(twin(&work).args(["demo", "--save", "case.db"]));
    let x = f.join("l1.csv");
    fs::write(&x, format!("{}\n{}\n", Role::L1.header(), "a".repeat(513))).unwrap();
    refused(
        twin(&work)
            .arg("inspect")
            .arg(&f)
            .args(["--training", "--save", "case.db"]),
    );
    assert_eq!(report(twin(&work).args(["reopen", "case.db"])), before);
}
#[test]
fn limited_never_loads_unrelated_inputs() {
    let work = root();
    let f = make_inputs(&work, 1);
    fs::write(f.join("o1.csv"), b"\xff").unwrap();
    let v = report(twin(&work).arg("inspect").arg(&f).args([
        "--training",
        "--limited",
        "--budget",
        "7",
        "--save",
        "limited.db",
    ]));
    assert_eq!(v["units"], 7);
    assert_eq!(v["sources"].as_object().unwrap().len(), 2);
    assert_eq!(v["answers"].as_array().unwrap().len(), 2);
    refused(
        twin(&work)
            .arg("inspect")
            .arg(&f)
            .args(["--training", "--limited", "--budget", "6"]),
    );
    refused(twin(&work).args(["reopen", "limited.db"]));
    refused(twin(&work).args(["demo", "--save", "limited.db"]));
    assert_eq!(
        v,
        report(twin(&work).args(["reopen", "limited.db", "--limited"]))
    );
    let disk = fs::read(work.join("limited.db")).unwrap();
    for bad in [
        "Team-Orders",
        "198.51.100.20",
        "Obs1",
        "A1/WA",
        "FW1",
        "09:00:00",
    ] {
        assert!(!disk.windows(bad.len()).any(|s| s == bad.as_bytes()));
    }
}
#[test]
fn outputs_do_not_enter_input_or_overwrite_arbitrary_files() {
    let work = root();
    let f = make_inputs(&work, 1);
    for (a, b) in [("--save", "in.db"), ("--export", "out")] {
        refused(
            twin(&work)
                .arg("inspect")
                .arg(&f)
                .arg("--training")
                .arg(a)
                .arg(f.join(b)),
        );
        assert!(!f.join(b).exists());
    }
    fs::write(work.join("foreign.db"), [65_u8; 96]).unwrap();
    refused(twin(&work).args(["demo", "--save", "foreign.db"]));
    assert_eq!(fs::read(work.join("foreign.db")).unwrap(), vec![65_u8; 96]);
    fs::write(f.join("extra.txt"), "unrecognized").unwrap();
    refused(twin(&work).arg("inspect").arg(&f));
}
#[test]
fn swapped_omitted_and_modified_vectors_are_refused() {
    let work = root();
    for mode in ["intake", "original", "derived"] {
        let dir = work.join(mode);
        report(twin(&work).args(["demo", "--form", mode, "--export", mode]));
        let original = report(twin(&work).args(["compare", mode, "--case", "1", "--form", mode]));
        assert_eq!(original["units"], 20);
        assert_eq!(original["comparison"]["form"], mode);
        assert_eq!(original["comparison"]["signed"], false);
        assert_eq!(
            original["comparison"]["csv_rows_and_offsets"],
            if mode == "original" {
                "supplied_original_objects"
            } else {
                "installed_example"
            }
        );
        refused(twin(&work).args(["demo", "--form", mode, "--export", mode]));
        if mode == "intake" {
            fs::create_dir(dir.join("projection")).unwrap();
            fs::write(dir.join("projection/result.cbor"), "hidden").unwrap();
        } else if mode == "derived" {
            let a = dir.join("roles/w1.cbor");
            let b = dir.join("roles/l1.cbor");
            let xa = fs::read(&a).unwrap();
            fs::copy(&b, &a).unwrap();
            fs::write(b, xa).unwrap();
        } else {
            let first = fs::read_dir(dir.join("objects"))
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path();
            fs::write(first, b"changed").unwrap();
        }
        refused(twin(&work).args(["compare", mode, "--case", "1", "--form", mode]));
    }
}
#[test]
fn limited_example_is_minimal_and_neutral_on_failure() {
    let work = root();
    report(twin(&work).args(["demo", "--limited", "--export", "limited"]));
    let output = report(twin(&work).args(["compare", "limited", "--case", "10"]));
    assert_eq!(output["units"], 7);
    let dir = work.join("limited");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
    let mut files = fs::read_dir(dir.join("roles"))
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect::<Vec<_>>();
    files.sort();
    assert_eq!(files, ["i1.cbor", "l1.cbor"]);
    fs::write(dir.join("roles/another.cbor"), "extra").unwrap();
    let result = capture(
        twin(&work).args(["compare", "limited", "--case", "10"]),
        false,
    );
    assert!(String::from_utf8_lossy(&result.stderr).contains("restricted operation unavailable"));
}
#[test]
fn absent_or_altered_reader_cannot_fall_back() {
    let work = root();
    let bin = work.join(format!("twin{}", std::env::consts::EXE_SUFFIX));
    fs::copy(pair().join(bin.file_name().unwrap()), &bin).unwrap();
    refused(Command::new(&bin).arg("demo"));
    let worker = format!("twin-worker{}", std::env::consts::EXE_SUFFIX);
    fs::copy(pair().join(&worker), work.join(&worker)).unwrap();
    fs::write(work.join("orders-reader.wasm"), b"changed").unwrap();
    refused(Command::new(&bin).arg("demo"));
}
#[test]
fn hardlink_is_not_a_regular_input() {
    let work = root();
    let f = make_inputs(&work, 1);
    fs::hard_link(f.join("d1.csv"), work.join("other.csv")).unwrap();
    refused(twin(&work).arg("inspect").arg(&f));
}
#[cfg(windows)]
#[test]
fn alternate_stream_is_refused() {
    let work = root();
    let f = make_inputs(&work, 1);
    fs::write(f.join("d1.csv:auxmeta"), b"extra").unwrap();
    refused(twin(&work).arg("inspect").arg(&f));
}

#[test]
fn interrupted_transaction_is_recovered_before_read() {
    const MARKER: &str = "TWIN_TEST_INTERRUPTED_CHILD";
    if std::env::var_os(MARKER).is_some() {
        let dir = std::env::current_dir().unwrap();
        if !dir.starts_with(twin_runtime::input::private_temp())
            || !dir
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("ntwin-review-")
        {
            panic!("unexpected test target")
        }
        let c = injecting_connection(&dir.join("recover.db"));
        c.execute_batch("PRAGMA cache_size=2; PRAGMA journal_mode=DELETE;")
            .unwrap();
        switch_uncommitted(&c);
        c.execute_batch(
            "INSERT INTO evidence(hash,payload) VALUES ('uncommitted',zeroblob(1048576));",
        )
        .unwrap();
        assert!(dir.join("recover.db-journal").exists());
        // Child ends without running Connection::drop or committing.
        std::process::exit(79)
    }
    let work = root();
    report(twin(&work).args(["demo", "--case", "5", "--save", "recover.db"]));
    let old = report(twin(&work).args(["demo", "--save", "recover.db"]));
    let start = active_head(&injecting_connection(&work.join("recover.db")));
    let s = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "interrupted_transaction_is_recovered_before_read",
        ])
        .current_dir(&work)
        .env(MARKER, "1")
        .output()
        .unwrap();
    assert_eq!(s.status.code(), Some(79), "{s:?}");
    assert!(work.join("recover.db-journal").is_file());
    assert_eq!(old, report(twin(&work).args(["reopen", "recover.db"])));
    assert_recovered(&work.join("recover.db"), start);
    for _ in 0..2 {
        report(twin(&work).args(["demo", "--case", "5", "--save", "recover.db"]));
    }
    assert_eq!(
        report(twin(&work).args(["history", "recover.db"]))
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // The two saved fixtures already exist. Prove a genuinely new write too.
    let retry = report(twin(&work).args(["demo", "--case", "21", "--save", "recover.db"]));
    assert_ne!(
        active_head(&injecting_connection(&work.join("recover.db"))),
        start
    );
    assert_eq!(retry, report(twin(&work).args(["reopen", "recover.db"])));
}

#[test]
fn independent_question_uses_only_the_earlier_listener_and_event() {
    let dir = root();
    let folder = make_inputs(&dir, 1);
    let all = report(twin(&dir).arg("inspect").arg(&folder).arg("--training"));
    let mut a = twin(&dir);
    a.arg("conversation")
        .arg(&folder)
        .args(["--training", "--budget", "5"]);
    let only = report(&mut a);
    assert_eq!(only["answer"], all["answers"][5]);
    assert_eq!(only["units"], 5);
    assert_eq!(
        only["sources"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        ["i1", "o1"]
    );
    assert_ne!(only["identity"], all["identity"]);
    fs::write(folder.join("l1.csv"), "x".repeat(5000)).unwrap();
    fs::write(folder.join("unrelated.txt"), "ignored").unwrap();
    assert_eq!(
        report(
            twin(&dir)
                .arg("conversation")
                .arg(&folder)
                .arg("--training")
        ),
        only
    );
    refused(
        twin(&dir)
            .arg("conversation")
            .arg(&folder)
            .args(["--training", "--budget", "4"]),
    );
    let other = make_inputs(&dir, 7);
    let absent = report(twin(&dir).arg("conversation").arg(other).arg("--training"));
    assert_eq!(absent["answer"]["state"], "unknown");
    assert_eq!(absent["answer"]["values"], serde_json::json!([]));
}
#[test]
fn empty_folder_content_needs_the_named_external_exercise_proof() {
    let work = root();
    let dir = make_inputs(&work, 5);
    let mut values = Vec::new();
    for n in ["5", "13"] {
        let result = report(twin(&work).arg("inspect").arg(&dir).args([
            "--exercise-card",
            n,
            "--save",
            "zero.db",
        ]));
        let expected = report(twin(&work).args(["demo", "--case", n]));
        assert_eq!(result, expected);
        values.push(result);
    }
    assert_eq!(values[0]["answers"][3]["state"], "exact");
    assert_eq!(values[1]["answers"][3]["state"], "unknown");
    assert_ne!(values[0]["identity"], values[1]["identity"]);
    refused(twin(&work).arg("inspect").arg(&dir).args([
        "--exercise-card",
        "1",
        "--save",
        "zero.db",
    ]));
    assert_eq!(report(twin(&work).args(["reopen", "zero.db"])), values[1]);
    assert_eq!(
        report(twin(&work).args(["reopen", "zero.db", "--revision", "1"])),
        values[0]
    );
}
#[test]
fn a_consistent_digest_of_a_false_result_does_not_grant_replay() {
    use twin_core::{reason::Inspection, wire};
    let work = root();
    let claimed = report(twin(&work).args(["demo", "--case", "27", "--export", "answer"]));
    let correct = report(twin(&work).args([
        "demo", "--case", "27", "--form", "intake", "--export", "input",
    ]));
    assert_eq!(correct, claimed);
    let mut independently_opened =
        report(twin(&work).args(["compare", "input", "--case", "27", "--form", "intake"]));
    let provenance = independently_opened
        .as_object_mut()
        .unwrap()
        .remove("comparison")
        .unwrap();
    assert_eq!(
        provenance["classification"],
        "original_classification_unverified"
    );
    assert_eq!(provenance["recipient_authorized"], false);
    assert_eq!(independently_opened, correct);
    let mut trial: Inspection = serde_json::from_value(claimed).unwrap();
    let projection = work.join("answer/projection/result.cbor");
    let manifest = work.join("answer/manifest.cbor");
    let actual = fs::read(&projection).unwrap();
    trial.answers[3].values.truncate(1);
    let wrong = wire::result(&trial).unwrap();
    assert!(wrong.len() < actual.len() && wrong.len() > 255);
    let mut bytes = fs::read(&manifest).unwrap();
    let old = hash_bytes(&actual);
    let new = hash_bytes(&wrong);
    let offsets: Vec<usize> = bytes
        .windows(32)
        .enumerate()
        .filter_map(|(i, s)| (s == old).then_some(i))
        .collect();
    assert_eq!(offsets.len(), 2);
    let pos = offsets[0];
    assert_eq!(&bytes[pos - 5..pos - 4], &[0x19]);
    assert_eq!(
        &bytes[pos - 4..pos - 2],
        &(actual.len() as u16).to_be_bytes()
    );
    bytes[pos - 4..pos - 2].copy_from_slice(&(wrong.len() as u16).to_be_bytes());
    for i in offsets {
        bytes[i..i + 32].copy_from_slice(&new)
    }
    fs::write(projection, wrong).unwrap();
    fs::write(manifest, bytes).unwrap();
    refused(twin(&work).args(["compare", "answer", "--case", "27"]));
}
fn hash_bytes(data: &[u8]) -> Vec<u8> {
    let digest = twin_core::digest(data);
    (0..32)
        .map(|n| u8::from_str_radix(&digest[n * 2..n * 2 + 2], 16).unwrap())
        .collect()
}

#[test]
fn matched_save_keeps_the_omission_receipt_but_no_excluded_payload() {
    let dir = root();
    let folder = make_inputs(&dir, 1);
    let marker = b"mismatched-header\nEXCLUDED-D1-MARKER\n";
    fs::write(folder.join("d1.csv"), marker).unwrap();
    let args = ["--matched-only", "--save", "narrow.db"];
    let v = report(twin(&dir).arg("inspect").arg(&folder).args(args));
    assert_eq!(v["omissions"]["d1"], "failed");
    assert_eq!(v["sources"].as_object().unwrap().len(), 5);
    assert_eq!(v, report(twin(&dir).args(["reopen", "narrow.db"])));
    assert_eq!(v, report(twin(&dir).arg("inspect").arg(&folder).args(args)));
    let h = report(twin(&dir).args(["history", "narrow.db"]));
    assert_eq!(h[0]["files"], 5);
    assert_eq!(h.as_array().unwrap().len(), 1);
    let raw = fs::read(dir.join("narrow.db")).unwrap();
    assert!(!raw.windows(marker.len()).any(|x| x == marker));
    fs::write(folder.join("d1.csv"), b"mismatched-header\nDIFFERENT\n").unwrap();
    let w = report(twin(&dir).arg("inspect").arg(&folder).args(args));
    assert_ne!(w["identity"], v["identity"]);
    assert_eq!(w["answers"], v["answers"]);
    assert_eq!(
        v,
        report(twin(&dir).args(["reopen", "narrow.db", "--revision", "1"]))
    );
    {
        let db = Connection::open(dir.join("narrow.db")).unwrap();
        db.execute(
            "UPDATE revisions SET kind=(SELECT kind FROM revisions WHERE id=1) WHERE id=2",
            [],
        )
        .unwrap();
    }
    refused(twin(&dir).args(["reopen", "narrow.db"]));
}

#[test]
fn matched_only_quarantines_bad_framing_without_relaxing_intake_limits() {
    let dir = root();
    let folder = make_inputs(&dir, 1);
    let w = folder.join("w1.csv");
    let mut source = fs::read(&w).unwrap();
    source[0] = 0xff;
    fs::write(&w, &source).unwrap();
    let first = report(twin(&dir).arg("inspect").arg(&folder).args([
        "--matched-only",
        "--save",
        "recover.db",
    ]));
    assert_eq!(first["units"], 18);
    assert_eq!(first["sources"].as_object().unwrap().len(), 5);
    assert_eq!(first["omissions"]["w1"], "failed");
    assert_eq!(first["answers"][3]["state"], "exact");
    assert_eq!(first["answers"][4]["state"], "unknown");
    assert_eq!(first["answers"][5]["values"][0], "E1");
    assert_eq!(first, report(twin(&dir).args(["reopen", "recover.db"])));
    refused(
        twin(&dir)
            .arg("inspect")
            .arg(&folder)
            .args(["--training", "--save", "recover.db"]),
    );
    source[0] = b'a';
    source.pop();
    fs::write(&w, &source).unwrap();
    let second = report(twin(&dir).arg("inspect").arg(&folder).arg("--matched-only"));
    assert_eq!(first["answers"], second["answers"]);
    assert_ne!(first["identity"], second["identity"]);
    fs::write(&w, format!("{}\n{}\n", Role::W1.header(), "b".repeat(513))).unwrap();
    refused(twin(&dir).arg("inspect").arg(&folder).args([
        "--matched-only",
        "--save",
        "recover.db",
    ]));
    assert_eq!(first, report(twin(&dir).args(["reopen", "recover.db"])));
    fs::write(folder.join("o1.csv"), [0xff]).unwrap();
    let q = report(
        twin(&dir)
            .arg("conversation")
            .arg(&folder)
            .arg("--matched-only"),
    );
    assert_eq!(q["answer"]["state"], "unknown");
    assert_eq!(q["omissions"]["o1"], "failed");
    assert_eq!(q["sources"].as_object().unwrap().len(), 1);
}

fn fixture(name: &str, rejected: bool) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .join(if rejected {
            "qa/denials"
        } else {
            "examples/t1"
        })
        .join(name)
}
fn exercise_packet(
    work: &Path,
    case: &str,
    rejected: bool,
    form: &str,
    n: &str,
    profile: &str,
) -> Command {
    let loc = fixture(case, rejected);
    let mut c = twin(work);
    let private = work.join(profile);
    if !private.exists() {
        fs::create_dir(&private).unwrap();
    }
    c.arg("verify")
        .arg(loc.join("bundle"))
        .arg("--authority")
        .arg(loc.join("authority"))
        .arg("--profile")
        .arg(private)
        .args(["--form", form, "--workers", n]);
    if case.starts_with("x10-") {
        c.arg("--limited");
    }
    c
}
#[test]
fn independent_nonfixture_case_requires_recomputation_and_worker_agreement() {
    let work = root();
    let mut previous = None;
    for form in ["derived", "original"] {
        let mut pinned = None;
        for n in ["1", "4", "16"] {
            let doc = report(&mut exercise_packet(
                &work,
                &format!("n7001-{form}"),
                false,
                form,
                n,
                "p",
            ));
            assert_eq!(doc["result_matched"], true);
            assert!(doc["training_only"].as_bool().unwrap());
            assert_eq!(
                doc["view"]["answers"][3]["values"],
                serde_json::json!(["B1", "Z7"])
            );
            assert_eq!(
                doc["view"]["answers"][4]["values"],
                serde_json::json!(["B1/WB", "Z7/WZ"])
            );
            assert_eq!(doc["work"]["workers_started"], n.parse::<u64>().unwrap());
            assert_eq!(doc["work"]["prefix"], 20);
            assert_eq!(doc["work"]["status"], "complete");
            assert!(doc["work"]["peak_active"].as_u64().unwrap() <= 2);
            assert_eq!(
                doc["computed_result_sha256"],
                "ccc66d0c4177d1188ea374ab96da7b71e35afb8abceca59781569ead71949b84"
            );
            assert_eq!(
                doc["view"]["sources"]["l1"]["lines"]
                    .as_array()
                    .unwrap()
                    .is_empty(),
                form == "derived"
            );
            let digest = doc["work"]["completed_digest"].clone();
            assert!(digest.is_string());
            if let Some(other) = pinned.replace(digest.clone()) {
                assert_eq!(digest, other);
            }
            if let Some(v) = previous.replace(doc["view"]["answers"].clone()) {
                assert_eq!(v, doc["view"]["answers"]);
            }
        }
    }
}
#[test]
fn validly_signed_false_result_and_bad_envelopes_fail_closed() {
    let work = root();
    let intake = report(&mut exercise_packet(
        &work,
        "x27-intake",
        false,
        "intake",
        "1",
        "p",
    ));
    assert!(intake["result_matched"].is_null());
    assert_eq!(
        intake["view"]["answers"][3]["values"],
        serde_json::json!(["A1", "B1"])
    );
    for item in fs::read_dir(fixture("", true)).unwrap() {
        let case = item.unwrap().file_name().into_string().unwrap();
        let form = if case.starts_with("x14-") {
            "intake"
        } else if case == "n7101-false-classifier" {
            "original"
        } else {
            "derived"
        };
        let result = capture(
            exercise_packet(&work, &case, true, form, "4", &case).arg("--json"),
            false,
        );
        assert!(result.stdout.is_empty());
        let reason = String::from_utf8_lossy(&result.stderr);
        if case == "x27-false" {
            assert!(reason.contains("computed result disagrees"));
        }
        if case.starts_with("x10-") {
            assert_eq!(
                reason.trim(),
                "Inspection held: restricted operation unavailable"
            );
        }
    }
}
#[test]
fn lost_scope_or_revocation_survives_a_new_process() {
    let work = root();
    let packet = report(&mut exercise_packet(
        &work,
        "x10-limited",
        false,
        "derived",
        "16",
        "profile",
    ));
    assert_eq!(packet["view"]["answers"].as_array().unwrap().len(), 2);
    assert_eq!(packet["work"]["prefix"], 7);
    assert_eq!(packet["view"]["sources"].as_object().unwrap().len(), 2);
    for hidden in ["FW1", "Team-Orders", "Obs1", "A1/WA", "198.51.100.20"] {
        assert!(!packet.to_string().contains(hidden));
    }
    refused(&mut exercise_packet(
        &work,
        "x10-revoked",
        true,
        "derived",
        "1",
        "profile",
    ));
    refused(&mut exercise_packet(
        &work,
        "x10-limited",
        false,
        "derived",
        "1",
        "profile",
    ));
    let dir = fixture("x10-limited", false);
    refused(
        twin(&work)
            .arg("verify")
            .arg(dir.join("bundle"))
            .arg("--authority")
            .arg(dir.join("authority"))
            .args(["--profile", "profile", "--form", "derived"]),
    );
}
#[test]
fn a_stopped_attempt_has_no_result_and_restart_is_independent() {
    let work = root();
    let folder = make_inputs(&work, 1);
    let start = capture(
        twin(&work).arg("run").arg(&folder).args([
            "--workers",
            "4",
            "--budget",
            "19",
            "--journal",
            "paused.jsonl",
            "--json",
        ]),
        false,
    );
    let partial: Value = serde_json::from_slice(&start.stdout).unwrap();
    assert_eq!(partial["step"]["prefix"], 19);
    assert_eq!(partial["step"]["next_unit"], "events");
    assert!(
        partial.get("answer").is_none()
            && partial.get("result_sha256").is_none()
            && partial["step"]["completed_digest"].is_null()
    );
    let before = fs::read(work.join("paused.jsonl")).unwrap();
    let r = report(twin(&work).arg("run").arg(&folder).args([
        "--workers",
        "16",
        "--journal",
        "restarted.jsonl",
        "--resume",
        "paused.jsonl",
    ]));
    assert_eq!(r["step"]["prefix"], 20);
    assert_eq!(r["restarted"], true);
    assert_eq!(r["answer"], report(twin(&work).args(["demo"])));
    assert_eq!(before, fs::read(work.join("paused.jsonl")).unwrap());
    refused(twin(&work).arg("run").arg(&folder).args([
        "--journal",
        "refused.jsonl",
        "--resume",
        "restarted.jsonl",
    ]));
    refused(
        twin(&work)
            .arg("run")
            .arg(&folder)
            .args(["--journal", "paused.jsonl"]),
    );
    let limited = report(twin(&work).arg("run").arg(&folder).args([
        "--case",
        "10",
        "--workers",
        "4",
        "--journal",
        "limited.jsonl",
    ]));
    assert_eq!(limited["step"]["prefix"], 7);
    assert_eq!(limited["step"]["role_slots"], 2);
    assert_eq!(
        limited["result_sha256"],
        "02bf9fa77adc34179f39bad2881a1cf6009638af30a90bcd99f14ae7d87968e3"
    );
}

#[test]
fn signed_clock_dispute_and_classification_survive_reopen() {
    let work = root();
    let closed = report(&mut exercise_packet(
        &work,
        "x05-closed",
        false,
        "derived",
        "4",
        "shared",
    ));
    assert_eq!(closed["view"]["answers"][3]["state"], "exact");
    for p in ["shared", "other"] {
        refused(&mut exercise_packet(
            &work,
            "x05-competing",
            true,
            "derived",
            "4",
            p,
        ));
        refused(&mut exercise_packet(
            &work,
            "x05-closed",
            false,
            "derived",
            "4",
            p,
        ));
    }
    for example in ["x01", "n7001", "x21", "x212"] {
        let get = |form: &str| {
            report(&mut exercise_packet(
                &work,
                &format!("{example}-{form}"),
                false,
                form,
                "4",
                "pairs",
            ))
        };
        let raw = get("original");
        let derived = get("derived");
        assert_eq!(raw["source_sha256"], derived["source_sha256"]);
        assert_eq!(raw["view"]["answers"], derived["view"]["answers"]);
        assert_eq!(
            raw["view"]["sources"]["l1"]["counts"],
            derived["view"]["sources"]["l1"]["counts"]
        );
        assert_eq!(
            raw["computed_result_sha256"],
            derived["computed_result_sha256"]
        );
        assert_ne!(raw["manifest_sha256"], derived["manifest_sha256"]);
    }
    for (bad, form, text) in [
        ("n7001-reused-r1", "derived", "baseline identity"),
        ("n7101-false-classifier", "original", "original classifier"),
    ] {
        let r = capture(
            exercise_packet(&work, bad, true, form, "4", "bad").arg("--json"),
            false,
        );
        assert!(r.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&r.stderr).contains(text),
            "{:?}",
            String::from_utf8_lossy(&r.stderr)
        );
    }
}
#[test]
fn replay_partial_progress_is_durable_scoped_and_independent() {
    let work = root();
    for (example, budget, next) in [
        ("x01-derived", 19, "events"),
        ("x10-limited", 6, "members"),
        ("x01-original", 9, "o1"),
    ] {
        let file = work.join(format!("{example}.jsonl"));
        let again = work.join(format!("{example}-again.jsonl"));
        let form = if example.ends_with("original") {
            "original"
        } else {
            "derived"
        };
        refused(
            exercise_packet(&work, example, false, form, "4", "p")
                .arg("--journal")
                .arg(&file)
                .arg("--budget")
                .arg(budget.to_string()),
        );
        let old = fs::read_to_string(&file).unwrap();
        let mark: Value = serde_json::from_str(old.lines().last().unwrap()).unwrap();
        assert_eq!(mark["progress"]["prefix"], budget);
        assert_eq!(mark["progress"]["next_unit"], next);
        assert_eq!(mark["progress"]["status"], "exhausted");
        assert!(mark["progress"]["completed_digest"].is_null());
        let changed = work.join(format!("changed-{example}.jsonl"));
        let mut lines = old.lines().map(str::to_string).collect::<Vec<_>>();
        let line = lines.last_mut().unwrap();
        *line = line.replace(next, "wrong");
        fs::write(&changed, lines.join("\n") + "\n").unwrap();
        refused(
            exercise_packet(&work, example, false, form, "4", "p")
                .arg("--journal")
                .arg(&again)
                .arg("--resume")
                .arg(&changed),
        );
        assert!(!again.exists());
        let final_view = report(
            exercise_packet(&work, example, false, form, "16", "p")
                .arg("--journal")
                .arg(&again)
                .arg("--resume")
                .arg(&file),
        );
        assert_eq!(final_view["result_matched"], true);
        assert_eq!(fs::read_to_string(&file).unwrap(), old);
        let fresh = fs::read_to_string(again).unwrap();
        let first: Value = serde_json::from_str(fresh.lines().nth(1).unwrap()).unwrap();
        assert_eq!(first["progress"]["prefix"], 1);
    }
}
#[test]
fn a_fresh_recipient_reopens_the_actual_export() {
    let work = root();
    let input = make_inputs(&work, 1);
    for (case, form, name) in [
        (1, "original", "x01-original"),
        (1, "derived", "x01-derived"),
        (10, "derived", "x10-limited"),
    ] {
        let reference = fixture(name, false);
        let profile = work.join(format!("issue-{name}"));
        fs::create_dir(&profile).unwrap();
        let packet = work.join(name);
        let emitted = report(
            twin(&work)
                .arg("handoff")
                .arg(&input)
                .arg("--case")
                .arg(case.to_string())
                .args(["--form", form])
                .arg("--profile")
                .arg(&profile)
                .arg("--authority")
                .arg(reference.join("authority"))
                .arg("--approval")
                .arg(reference.join("bundle"))
                .arg("--to")
                .arg(&packet),
        );
        assert_eq!(emitted["receiver_matched"], true);
        for leaf in ["manifest.cbor", "manifest.sig", "projection/result.cbor"] {
            assert_eq!(
                fs::read(packet.join(leaf)).unwrap(),
                fs::read(reference.join("bundle").join(leaf)).unwrap()
            );
        }
        let new_profile = work.join(format!("new-{name}"));
        fs::create_dir(&new_profile).unwrap();
        let mut cmd = twin(&work);
        cmd.arg("verify")
            .arg(&packet)
            .args(["--form", form])
            .arg("--profile")
            .arg(new_profile)
            .arg("--authority")
            .arg(reference.join("authority"));
        if case == 10 {
            cmd.arg("--limited");
        }
        let fresh = report(&mut cmd);
        assert_eq!(fresh["manifest_sha256"], emitted["manifest_sha256"]);
        assert_eq!(fresh["result_matched"], true);
    }
}

#[test]
fn a_long_reader_keeps_its_snapshot_and_the_next_checkpoint_catches_up() {
    let work = root();
    let db = work.join("live.db");
    let old = report(twin(&work).args(["demo", "--save", "live.db"]));
    let reader = Connection::open(&db).unwrap();
    let mode: String = reader
        .pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    reader.execute_batch("BEGIN").unwrap();
    let head = || {
        reader
            .query_row("SELECT head FROM active", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(head(), 1);
    let written = capture(
        twin(&work).args(["demo", "--case", "5", "--save", "live.db", "--json"]),
        true,
    );
    let after: Value = serde_json::from_slice(&written.stdout).unwrap();
    let status = String::from_utf8_lossy(&written.stderr);
    assert!(
        status.contains("frames,") && !status.contains("frames, 0 pending"),
        "{status}"
    );
    assert_eq!(head(), 1);
    assert_eq!(report(twin(&work).args(["reopen", "live.db"])), after);
    assert_eq!(
        report(twin(&work).args(["reopen", "live.db", "--revision", "1"])),
        old
    );
    reader.execute_batch("COMMIT").unwrap();
    assert_eq!(head(), 2);
    let stats: (i64, i64, i64) = reader
        .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    assert_eq!(stats.0, 0);
    assert_eq!(stats.1, stats.2);
}
#[test]
fn sqlite_full_quota_preserves_head_and_allows_clean_retry() {
    let work = root();
    report(twin(&work).args(["demo", "--case", "21", "--save", "tiny.db"]));
    let base = report(twin(&work).args(["demo", "--save", "tiny.db"]));
    let start = {
        let con = injecting_connection(&work.join("tiny.db"));
        let pages: u64 = con
            .pragma_query_value(None, "page_count", |r| r.get(0))
            .unwrap();
        con.pragma_update(None, "max_page_count", pages).unwrap();
        let start = switch_uncommitted(&con);
        let err = con
            .execute_batch("INSERT INTO evidence VALUES('trial-full',zeroblob(1048576));COMMIT")
            .unwrap_err();
        assert_eq!(err.sqlite_error_code(), Some(rusqlite::ErrorCode::DiskFull));
        start
    };
    assert_recovered(&work.join("tiny.db"), start);
    assert_eq!(report(twin(&work).args(["reopen", "tiny.db"])), base);
    let fresh = report(twin(&work).args(["demo", "--case", "5", "--save", "tiny.db"]));
    assert_eq!(fresh, report(twin(&work).args(["reopen", "tiny.db"])));
}
#[test]
fn lost_acknowledgement_after_commit_has_a_single_effect() {
    let work = root();
    let a = report(twin(&work).args(["demo", "--save", "ack.db"]));
    let mut child = twin(&work);
    child
        .args(["demo", "--case", "5", "--save", "ack.db", "--json"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    assert!(child.status().unwrap().success());
    let recovered = report(twin(&work).args(["reopen", "ack.db"]));
    let retry = report(twin(&work).args(["demo", "--case", "5", "--save", "ack.db"]));
    assert_eq!(recovered, retry);
    assert_ne!(a, recovered);
    assert_eq!(
        report(twin(&work).args(["history", "ack.db"]))
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[cfg(target_os = "linux")]
#[test]
fn private_attempts_require_a_real_isolated_directory() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let work = root();
    let secret = work.join("private-marker");
    let refuse = |path: Option<&Path>, reason: &str| {
        let mut command = twin(&work);
        command.args(["demo", "--case", "1", "--json"]);
        if let Some(path) = path {
            command.env("TWIN_ATTEMPTS", path);
        } else {
            command.env_remove("TWIN_ATTEMPTS");
        }
        let output = capture(&mut command, false);
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(reason), "{error}");
        assert!(!error.contains("private-marker"));
        assert!(output.stdout.is_empty());
    };
    refuse(None, "TWIN_ATTEMPTS");
    for path in ["", "/", "private-marker", "/tmp/../private-marker"] {
        refuse(Some(Path::new(path)), "absolute");
    }
    refuse(Some(&secret), "missing");
    fs::write(&secret, b"private-marker").unwrap();
    refuse(Some(&secret), "real directories");
    let alias = work.join("alias");
    symlink(&work, &alias).unwrap();
    refuse(Some(&alias), "real directories");
    let shared = work.join("shared");
    fs::create_dir(&shared).unwrap();
    let nested = shared.join("child");
    fs::create_dir(&nested).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).unwrap();
    refuse(Some(&shared), "0700");
    refuse(Some(&nested), "unsafe");
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(fs::read_dir(&nested).unwrap().count(), 0);
    assert_eq!(fs::read(&secret).unwrap(), b"private-marker");
}

#[cfg(target_os = "linux")]
#[test]
fn concurrent_previews_use_fresh_private_receipts() {
    use std::os::unix::fs::PermissionsExt;
    let work = root();
    let attempts = work.join("attempts");
    fs::create_dir(&attempts).unwrap();
    fs::set_permissions(&attempts, fs::Permissions::from_mode(0o700)).unwrap();
    let preview = || {
        capture(
            twin(&work)
                .env("TWIN_ATTEMPTS", &attempts)
                .arg("preview")
                .arg(pair().join("examples/orders"))
                .arg("--json"),
            true,
        )
        .stdout
    };
    let outputs = std::thread::scope(|scope| {
        let first = scope.spawn(preview);
        let second = preview();
        [first.join().unwrap(), second, preview()]
    });
    assert!(!outputs[0].is_empty());
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[1], outputs[2]);
    let receipts: Vec<_> = fs::read_dir(attempts)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    assert_eq!(receipts.len(), 3);
    for file in receipts {
        let rows = fs::read_to_string(file).unwrap();
        let last: Value = serde_json::from_str(rows.lines().last().unwrap()).unwrap();
        assert_eq!(last["terminal"], true);
    }
}

fn injecting_connection(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    for (pragma, expected) in [("foreign_keys", true), ("defer_foreign_keys", false)] {
        let enabled: bool = db
            .pragma_query_value(None, pragma, |row| row.get(0))
            .unwrap();
        assert_eq!(enabled, expected);
    }
    db
}

fn active_head(db: &Connection) -> i64 {
    db.query_row("SELECT head FROM active", [], |r| r.get(0))
        .unwrap()
}

fn switch_uncommitted(db: &Connection) -> i64 {
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    let start = active_head(db);
    let other: i64 = db
        .query_row(
            "SELECT id FROM revisions WHERE id<>?1 ORDER BY id LIMIT 1",
            [start],
            |r| r.get(0),
        )
        .unwrap();
    assert_ne!(start, other);
    assert_eq!(db.execute("UPDATE active SET head=?1", [other]).unwrap(), 1);
    assert_eq!(active_head(db), other);
    assert!(!db.is_autocommit());
    start
}

fn assert_recovered(path: &Path, start: i64) {
    let db = injecting_connection(path);
    assert_eq!(active_head(&db), start);
    let leaked: i64 = db
        .query_row(
            "SELECT count(*) FROM evidence WHERE hash IN ('trial-full','uncommitted')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(leaked, 0);
    assert!(
        !db.prepare("PRAGMA foreign_key_check")
            .unwrap()
            .exists([])
            .unwrap()
    );
}

#[test]
fn invalid_head_is_rejected_immediately_by_the_foreign_key() {
    let work = root();
    report(twin(&work).args(["demo", "--save", "bad-head.db"]));
    let db = injecting_connection(&work.join("bad-head.db"));
    let start = active_head(&db);
    let error = db.execute("UPDATE active SET head=99999", []).unwrap_err();
    assert_eq!(
        error.sqlite_error().unwrap().extended_code,
        rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY
    );
    assert_eq!(active_head(&db), start);
}
