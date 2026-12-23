//! Run every Extend publication through the installed CLI, then use the
//! original reader on the preserved folder. Never target a shipped fixture.
use super::*;
use std::collections::BTreeMap;

fn inventory(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut result = BTreeMap::new();
    let mut remaining = vec![root.to_owned()];
    while let Some(dir) = remaining.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            let bytes = if kind.is_dir() {
                remaining.push(path.clone());
                None
            } else {
                assert!(kind.is_file());
                Some(fs::read(&path).unwrap())
            };
            result.insert(path.strip_prefix(root).unwrap().to_owned(), bytes);
        }
    }
    result
}

fn preserve(work: &Path, folder: &str, children: &[&str]) {
    let root = work.join(folder);
    let before = inventory(&root);
    assert!(!before.is_empty());
    for sub in std::iter::once("").chain(children.iter().copied()) {
        let parent = Path::new(folder).join(sub);
        assert!(work.join(&parent).is_dir());
        for (flag, name) in [
            ("--save", "new-study"),
            ("--emit", "new-input.json"),
            ("--export", "new-result.json"),
        ] {
            let target = parent.join(name);
            assert!(!work.join(&target).exists());
            let refused = capture(
                twin(work)
                    .args(["extend", "journey", flag])
                    .arg(&target)
                    .arg("--json"),
                false,
            );
            assert_eq!(refused.status.code(), Some(1));
            assert!(refused.stdout.is_empty());
            let error = String::from_utf8_lossy(&refused.stderr);
            assert!(
                error.starts_with("Inspection held: choose a destination outside"),
                "{flag} {target:?}: {error}"
            );
            assert!(before == inventory(&root), "{flag} changed {root:?}");
        }
    }
}

fn fresh(work: &Path) {
    let answer = report(twin(work).args(["extend", "journey", "--emit", "editable.json"]));
    assert_eq!(
        answer,
        report(twin(work).args(["extend", "--input", "editable.json", "--save", "sibling"]))
    );
    assert_eq!(
        answer,
        report(twin(work).args([
            "extend",
            "--review",
            "sibling",
            "--export",
            "answer-out.json"
        ]))
    );
    assert_eq!(
        answer,
        report(twin(work).args([
            "extend",
            "--input",
            "editable.json",
            "--verify",
            "answer-out.json"
        ]))
    );
}

#[test]
fn extend_preserves_text_explain_and_relocated_lineage() {
    let work = root();
    fs::create_dir(work.join("raw")).unwrap();
    fs::write(work.join("raw/sample.txt"), "first\r\nsecond\n").unwrap();
    let text = report(twin(&work).args(["text", "raw/sample.txt", "--archive", "archive"]));
    let explanation = report(twin(&work).args([
        "explain", "flow", "--case", "baseline", "--save", "forecast",
    ]));
    let review = report(twin(&work).args([
        "review",
        "continuity",
        "--case",
        "member-changed",
        "--save",
        "service",
    ]));
    let args = [
        "lineage",
        "--review",
        "service",
        "--baseline",
        "map-continuity",
    ];
    let index = report(twin(&work).args(args).args(["--save", "index"]));
    fs::rename(work.join("index"), work.join("moved")).unwrap();

    for folder in ["archive", "forecast", "service", "moved"] {
        preserve(&work, folder, &[]);
    }
    fresh(&work);
    assert_eq!(
        text,
        report(twin(&work).args(["text", "archive", "--reopen"]))
    );
    assert_eq!(
        explanation,
        report(twin(&work).args(["explain", "reopen", "--forecast", "forecast"]))
    );
    assert_eq!(
        review,
        report(twin(&work).args(["review", "reopen", "--review", "service"]))
    );
    assert_eq!(
        index,
        report(twin(&work).args(args).args(["--verify", "moved"]))
    );
}

#[test]
fn extend_preserves_signed_recipient_folders_and_their_authority() {
    for (case, form, name, children) in [
        (
            "1",
            "original",
            "x01-original",
            &["objects", "projection", "roles"][..],
        ),
        ("10", "derived", "x10-limited", &["projection", "roles"][..]),
    ] {
        let work = root();
        let reference = fixture(name, false);
        let input = make_inputs(&work, 1);
        for dir in ["issuer", "recipient", "authority"] {
            fs::create_dir(work.join(dir)).unwrap();
        }
        for file in ["grant.json", "grant.sig", "source.json", "source.sig"] {
            fs::copy(
                reference.join("authority").join(file),
                work.join("authority").join(file),
            )
            .unwrap();
        }
        let issued = report(
            twin(&work)
                .arg("handoff")
                .arg(input)
                .args(["--case", case, "--form", form, "--profile", "issuer"])
                .args(["--authority", "authority", "--approval"])
                .arg(reference.join("bundle"))
                .args(["--to", "recipient-package"]),
        );
        assert_eq!(issued["receiver_matched"], true);
        preserve(&work, "recipient-package", children);
        preserve(&work, "authority", &[]);
        let mut verify = twin(&work);
        verify.args([
            "verify",
            "recipient-package",
            "--form",
            form,
            "--authority",
            "authority",
            "--profile",
            "recipient",
        ]);
        if case == "10" {
            verify.arg("--limited");
        }
        let received = report(&mut verify);
        assert_eq!(received["manifest_sha256"], issued["manifest_sha256"]);
        assert_eq!(received["result_matched"], true);
    }
}

#[test]
fn extend_preserves_unsigned_comparison_including_intake_without_projection() {
    let work = root();
    for (form, children) in [
        ("intake", &["roles"][..]),
        ("derived", &["roles", "projection"][..]),
    ] {
        report(twin(&work).args(["demo", "--form", form, "--export", form]));
        let compare = ["compare", form, "--case", "1", "--form", form];
        let prior = report(twin(&work).args(compare));
        assert_eq!(prior["comparison"]["signed"], false);
        preserve(&work, form, children);
        assert_eq!(prior, report(twin(&work).args(compare)));
    }
}

#[test]
fn similar_names_in_an_ordinary_folder_still_allow_fresh_outputs() {
    let work = root();
    for file in [
        "capture.txt",
        "receipt.json",
        "question.json",
        "answer.json",
        "lineage.json",
        "manifest.cbor",
        "manifest.sig",
        "grant.json",
        "grant.sig",
        "source.json",
        "source.sig",
    ] {
        fs::write(work.join(file), b"{}").unwrap();
    }
    for name in ["roles", "objects", "projection"] {
        fs::create_dir(work.join(name)).unwrap();
    }
    let before = inventory(&work);
    fresh(&work);
    fresh(&work.join("projection"));
    let after = inventory(&work);
    for (path, bytes) in before {
        assert_eq!(after.get(&path), Some(&bytes));
    }
}

#[test]
fn ordinary_receipts_and_an_unrelated_first_record_leave_siblings_writable() {
    let work = root();
    for name in ["receipt.json", "report.json", "notes.txt"] {
        fs::write(
            work.join(name),
            b"ordinary unrelated document, not an archive",
        )
        .unwrap();
    }
    let prior = inventory(&work);
    fresh(&work);
    let after = inventory(&work);
    for (path, bytes) in prior {
        assert_eq!(after.get(&path), Some(&bytes));
    }

    let work = root();
    fs::create_dir(work.join("revision-0001")).unwrap();
    fs::create_dir(work.join("working")).unwrap();
    let record = work.join("revision-0001/record.json");
    let ordinary = br#"{"format":"unrelated","note":"not a saved revision"}"#;
    fs::write(&record, ordinary).unwrap();
    fresh(&work.join("working"));
    fresh(&work);
    assert_eq!(fs::read(record).unwrap(), ordinary);
}

#[test]
fn ambiguous_pairs_and_damaged_recipient_folders_stay_protected() {
    let work = root();
    fs::create_dir(work.join("pair")).unwrap();
    for name in ["receipt.json", "report.json"] {
        fs::write(work.join("pair").join(name), b"{}").unwrap();
    }
    preserve(&work, "pair", &[]);
    report(twin(&work).args([
        "review", "physical", "--case", "baseline", "--save", "source",
    ]));
    report(twin(&work).args([
        "review",
        "handover",
        "--review",
        "source",
        "--save",
        "issued",
        "--limited",
    ]));
    let verify = [
        "review",
        "verify",
        "--review",
        "source",
        "--handover",
        "issued",
        "--expect-scope",
        "limited",
    ];
    let expected = report(twin(&work).args(verify));
    for (folder, kept, other) in [
        ("receipt-left", "receipt.json", "report.json"),
        ("report-left", "report.json", "receipt.json"),
    ] {
        let dest = work.join(folder);
        fs::create_dir(&dest).unwrap();
        fs::copy(work.join("issued").join(kept), dest.join(kept)).unwrap();
        fs::write(dest.join("unrelated.txt"), b"unexpected").unwrap();
        preserve(&work, folder, &[]);
        fs::write(dest.join(other), b"{}").unwrap();
        preserve(&work, folder, &[]);
    }
    assert_eq!(expected, report(twin(&work).args(verify)));
}

#[test]
fn extend_protects_history_and_a_separated_revision_record() {
    let work = root();
    let scheduled = report(twin(&work).args([
        "tools",
        "run",
        "schedule",
        "--case",
        "retry-replay",
        "--save",
        "history",
    ]));
    preserve(&work, "history", &["revision-0001"]);
    fs::create_dir_all(work.join("damaged/revision-0001")).unwrap();
    fs::copy(
        work.join("history/revision-0001/record.json"),
        work.join("damaged/revision-0001/record.json"),
    )
    .unwrap();
    preserve(&work, "damaged", &["revision-0001"]);
    assert_eq!(
        scheduled,
        report(twin(&work).args(["tools", "open", "history"]))
    );
}

#[cfg(windows)]
#[test]
fn a_download_marker_is_neither_archive_identity_nor_permission_to_import() {
    let work = root();
    let original = report(twin(&work).args(["extend", "journey", "--emit", "lineage.json"]));
    let input = ["extend", "--input", "lineage.json"];
    assert_eq!(original, report(twin(&work).args(input)));
    let document = work.join("lineage.json");
    let bytes = fs::read(&document).unwrap();
    let stream = work.join("lineage.json:Zone.Identifier");
    let zone = b"[ZoneTransfer]\r\nZoneId=3\r\n";
    fs::write(&stream, zone).unwrap();
    refused(twin(&work).args(input));
    fresh(&work);
    assert_eq!(fs::read(&document).unwrap(), bytes);
    assert_eq!(fs::read(&stream).unwrap(), zone);
    refused(twin(&work).args(input));

    let marked = work.join("marked");
    fs::create_dir(&marked).unwrap();
    fs::write(
        marked.join("lineage.json"),
        br#"{"format":"service-history-lineage","schema":3,"cuts":[]}"#,
    )
    .unwrap();
    let stream = marked.join("lineage.json:Zone.Identifier");
    fs::write(&stream, zone).unwrap();
    preserve(&work, "marked", &[]);
    assert_eq!(fs::read(&stream).unwrap(), zone);
}

fn reject_sidecar(work: &Path, flag: &str, target: &str) {
    let before = inventory(work);
    let denied = capture(
        twin(work).args(["extend", "journey", flag, target, "--json"]),
        false,
    );
    assert_eq!(denied.status.code(), Some(1));
    assert!(denied.stdout.is_empty());
    let error = String::from_utf8_lossy(&denied.stderr);
    assert!(
        error.contains("reserved SQLite sidecars"),
        "{target}: {error}"
    );
    assert!(before == inventory(work), "{flag} changed {target}");
}

#[test]
fn extend_preserves_absent_catalog_sidecars_and_history() {
    let work = root();
    for db in ["Orders.sqlite3", "Current-orders.db"] {
        let saved = report(twin(&work).args(["demo", "--save", db]));
        let history = report(twin(&work).args(["history", db]));
        assert_eq!(history.as_array().unwrap().len(), 1);
        assert!(!work.join(format!("{db}-journal")).exists());
        for suffix in ["journal", "wal", "shm"] {
            reject_sidecar(&work, "--save", &format!("{db}-{suffix}"));
        }
        for flag in ["--emit", "--export"] {
            reject_sidecar(&work, flag, &format!("{db}-journal"));
        }
        #[cfg(windows)]
        reject_sidecar(&work, "--save", &format!("{}-JoUrNaL", db.to_uppercase()));
        assert_eq!(history, report(twin(&work).args(["history", db])));
        assert_eq!(saved, report(twin(&work).args(["reopen", db])));
    }
    // Short-name creation is optional on NTFS.
    #[cfg(windows)]
    for alias in ["ORDERS~1.SQL", "CURREN~1.DB"] {
        if work.join(alias).is_file() {
            reject_sidecar(&work, "--save", &format!("{alias}-wal"));
        }
    }
}

#[test]
fn extend_preserves_clock_sidecars_and_the_same_profile_still_verifies() {
    let work = root();
    let verify = || {
        report(&mut exercise_packet(
            &work,
            "x01-derived",
            false,
            "derived",
            "1",
            "profile",
        ))
    };
    let first = verify();
    let profile = work.join("profile");
    assert!(profile.join("training-clock.sqlite3").is_file());
    for suffix in ["journal", "wal", "shm"] {
        let name = format!("training-clock.sqlite3-{suffix}");
        assert!(!profile.join(&name).exists());
        reject_sidecar(&profile, "--save", &name);
    }
    let second = verify();
    assert_eq!(second["result_matched"], true);
    assert_eq!(first["manifest_sha256"], second["manifest_sha256"]);
    assert_eq!(first["view"], second["view"]);
}

#[test]
fn ordinary_bases_and_longer_names_still_support_extend_round_trips() {
    let work = root();
    let text = [b'x'; 128];
    fs::write(work.join("notes.sqlite3"), text).unwrap();
    let other = work.join("unrelated.db");
    Connection::open(&other)
        .unwrap()
        .execute_batch("CREATE TABLE notes(content TEXT)")
        .unwrap();
    let bytes = fs::read(&other).unwrap();
    let saved = report(twin(&work).args(["demo", "--save", "Orders.sqlite3"]));
    for name in [
        "notes.sqlite3-journal",
        "unrelated.db-wal",
        "missing.db-shm",
        "Orders.sqlite3-journal-backup",
    ] {
        let answer = report(twin(&work).args(["extend", "journey", "--save", name]));
        assert_eq!(
            answer,
            report(twin(&work).args(["extend", "--review", name]))
        );
    }
    let input = "Orders.sqlite3-wal.json";
    let exported = "Orders.sqlite3-journal.json";
    let answer = report(twin(&work).args(["extend", "journey", "--emit", input]));
    assert_eq!(
        answer,
        report(twin(&work).args(["extend", "--input", input, "--export", exported]))
    );
    assert_eq!(
        answer,
        report(twin(&work).args(["extend", "--input", input, "--verify", exported]))
    );
    assert_eq!(fs::read(work.join("notes.sqlite3")).unwrap(), text);
    assert_eq!(fs::read(other).unwrap(), bytes);
    assert_eq!(
        saved,
        report(twin(&work).args(["reopen", "Orders.sqlite3"]))
    );
}

#[cfg(windows)]
#[test]
fn downloaded_manifest_lookalikes_and_recognizable_transfers_are_distinct() {
    let work = root();
    let zone = b"[ZoneTransfer]\r\nZoneId=3\r\n";
    for (name, bytes) in [("tiny", &b"{}"[..]), ("larger", &[b'x'; 64][..])] {
        let folder = work.join(name);
        fs::create_dir_all(folder.join("roles")).unwrap();
        fs::write(folder.join("manifest.cbor"), bytes).unwrap();
        let stream = folder.join("manifest.cbor:Zone.Identifier");
        fs::write(&stream, zone).unwrap();
        fresh(&folder);
        fresh(&folder.join("roles"));
        assert_eq!(fs::read(folder.join("manifest.cbor")).unwrap(), bytes);
        assert_eq!(fs::read(stream).unwrap(), zone);
    }

    report(twin(&work).args(["demo", "--form", "derived", "--export", "transfer"]));
    let compare = ["compare", "transfer", "--case", "1", "--form", "derived"];
    report(twin(&work).args(compare));
    let stream = work.join("transfer/manifest.cbor:Zone.Identifier");
    fs::write(&stream, zone).unwrap();
    refused(twin(&work).args(compare));
    preserve(&work, "transfer", &["projection", "roles"]);
    assert_eq!(fs::read(stream).unwrap(), zone);
    refused(twin(&work).args(compare));
}
