//! Application-level exercises through the same paired, bounded reader used
//! by the Windows executable. Assertions inspect facts as well as decisions.
use super::*;

fn tool(folder: &Path, args: &[&str]) -> Value {
    report(twin(folder).arg("tools").args(args))
}
fn refused_for(folder: &Path, args: &[&str], reason: &str) {
    let denial = capture(twin(folder).arg("tools").args(args).arg("--json"), false);
    assert_eq!(denial.status.code(), Some(1));
    assert!(denial.stdout.is_empty());
    let message = String::from_utf8(denial.stderr).unwrap();
    assert!(message.contains(reason), "{message}");
}
fn result(v: &Value) -> &Value {
    &v["output"]["analysis"]["result"]
}
fn export(folder: &Path, name: &str) -> Value {
    serde_json::from_slice(&fs::read(folder.join(name)).unwrap()).unwrap()
}

#[test]
fn restored_rollout_preserves_complete_identity_and_presentation_order_is_independent() {
    let dir = root();
    let base = tool(
        &dir,
        &["run", "rollout", "--case", "second", "--save", "source"],
    );
    let mut path = tool(
        &dir,
        &[
            "run",
            "rollout",
            "--case",
            "reordered",
            "--emit",
            "reversed.json",
        ],
    );
    let saved = tool(
        &dir,
        &[
            "open",
            "source",
            "--replace",
            "reversed.json",
            "--save",
            "other",
            "--export",
            "copy.json",
        ],
    );
    assert_eq!(result(&base)["binding"], result(&saved)["binding"]);
    assert_eq!(result(&saved)["rows"], result(&path)["rows"]);
    assert_eq!(result(&saved)["selected_count"], 1);
    let key = &result(&saved)["requested"][0];
    assert_eq!(key["phase"], "phase-2");
    assert_eq!(key["serial"], "B");
    assert_eq!(saved, export(&dir, "copy.json"));
    assert_eq!(saved, tool(&dir, &["open", "other"]));
    assert_eq!(base, tool(&dir, &["open", "source"]));
    let compare = tool(&dir, &["compare", "--left", "source", "--right", "other"]);
    assert_eq!(compare["same_selection"], true);
    assert_eq!(compare["same_basis"], true);
    path = tool(
        &dir,
        &[
            "run",
            "rollout",
            "--case",
            "replace-x",
            "--emit",
            "replace.json",
        ],
    );
    assert_eq!(result(&path)["selected_count"], 0);
    for (name, count, absent) in [("only-x", 0, 1), ("none", 0, 0), ("all", 4, 0)] {
        let old = tool(&dir, &["run", "rollout", "--case", name, "--save", name]);
        let restored = tool(&dir, &["open", name, "--replace", "replace.json"]);
        assert_eq!(result(&old)["selection"], result(&restored)["selection"]);
        assert_eq!(
            result(&restored)["missing"].as_array().unwrap().len(),
            absent
        );
        assert_eq!(result(&restored)["selected_count"], count);
        assert_eq!(result(&restored)["approved"], false);
        assert_eq!(result(&restored)["added"][0]["item"], "Y");
        assert_eq!(result(&restored)["removed"][0]["item"], "X");
        assert_eq!(old, tool(&dir, &["open", name]));
    }
}

#[test]
fn revision_publication_requires_a_current_parent_and_keeps_prior_outputs_intact() {
    let dir = root();
    let first = tool(
        &dir,
        &["run", "rollout", "--case", "approved-a", "--save", "book"],
    );
    let ack = first["stored"]["seal"].as_str().unwrap();
    let output = dir.join("result.json");
    refused_for(
        &dir,
        &[
            "run",
            "rollout",
            "--case",
            "changed-b",
            "--append",
            "book",
            "--expect",
            ack,
            "--export",
            "result.json",
            "--emit",
            output.to_str().unwrap(),
        ],
        "distinct destination",
    );
    assert!(!output.exists());
    assert_eq!(first, tool(&dir, &["open", "book"]));
    let second = tool(
        &dir,
        &[
            "run",
            "rollout",
            "--case",
            "changed-b",
            "--append",
            "book",
            "--expect",
            ack,
        ],
    );
    assert_eq!(second["stored"]["previous"], ack);
    assert_eq!(second["stored"]["number"], 2);
    assert_eq!(result(&first)["approved"], true);
    assert_eq!(result(&second)["approved"], false);
    let current = second["stored"]["seal"].as_str().unwrap();
    refused_for(
        &dir,
        &[
            "open",
            "book",
            "--version",
            "1",
            "--append",
            "book",
            "--expect",
            current,
        ],
        "older revision",
    );
    refused_for(
        &dir,
        &[
            "run",
            "rollout",
            "--case",
            "approved-a",
            "--append",
            "book",
            "--expect",
            current,
        ],
        "generation",
    );
    refused_for(
        &dir,
        &["open", "book", "--append", "book", "--expect", ack],
        "stale",
    );
    refused_for(
        &dir,
        &[
            "open",
            "book",
            "--save",
            "copy",
            "--export",
            "book/report.json",
        ],
        "output would modify",
    );
    assert!(!dir.join("copy").exists());
    assert_eq!(second, tool(&dir, &["open", "book"]));
    assert_eq!(first, tool(&dir, &["open", "book", "--version", "1"]));
    let diff = tool(
        &dir,
        &[
            "compare",
            "--left",
            "book",
            "--left-version",
            "1",
            "--right",
            "book",
        ],
    );
    assert_eq!(diff["same_basis"], false);
    assert_eq!(diff["same_selection"], false);
    assert_eq!(diff["evidence_changed"], true);
    // A torn staged directory cannot hide the last committed revision.
    fs::create_dir(dir.join("book/.compare-91-234.part")).unwrap();
    assert_eq!(second, tool(&dir, &["open", "book"]));
    let record = dir.join("book/revision-0002/result.json");
    let mut altered = fs::read(&record).unwrap();
    altered.push(b' ');
    fs::write(record, altered).unwrap();
    refused_for(&dir, &["open", "book"], "revision 2");
    assert_eq!(first, tool(&dir, &["open", "book", "--version", "1"]));
}

#[cfg(windows)]
#[test]
fn clock_conversions_use_two_windows_rule_sets_on_the_same_pinned_bytes() {
    let dir = root();
    let a = tool(
        &dir,
        &[
            "run",
            "validity",
            "--case",
            "fold-offset",
            "--zone",
            "Eastern Standard Time",
            "--save",
            "window",
        ],
    );
    let b = tool(&dir, &["open", "window", "--zone", "UTC"]);
    let system = tool(&dir, &["open", "window"]);
    assert_eq!(a["output"], b["output"]);
    assert_eq!(a["stored"], system["stored"]);
    assert_eq!(a["result_sha256"], system["result_sha256"]);
    assert_eq!(a["projection"]["from"]["offset_minutes"], -240);
    assert_eq!(a["projection"]["until"]["offset_minutes"], -300);
    assert_eq!(b["projection"]["until"]["offset_minutes"], 0);
    assert_eq!(system["zone_source"], "current_windows_system");
    assert_eq!(a["zone_source"], "named_windows_rules");
    let tests = result(&a)["decisions"].as_array().unwrap();
    assert_eq!(
        tests
            .iter()
            .map(|r| r["valid"].as_bool().unwrap())
            .collect::<Vec<_>>(),
        [false, true, true, false]
    );
}
#[test]
fn actual_workbook_types_are_bound_and_survive_reopen() {
    let dir = root();
    let textual = tool(
        &dir,
        &[
            "run",
            "assets",
            "--case",
            "asset-text-0012",
            "--emit",
            "assets.json",
            "--emit-workbook",
            "text.xlsx",
            "--save",
            "text",
        ],
    );
    let numeric = tool(
        &dir,
        &[
            "run",
            "assets",
            "--case",
            "asset-number-0012",
            "--emit-workbook",
            "number.xlsx",
            "--save",
            "number",
        ],
    );
    let x = &result(&textual)["rows"][0];
    let y = &result(&numeric)["rows"][0];
    assert_eq!(x["asset_id"]["displayed"], "0012");
    assert_eq!(x["asset_id"]["displayed"], y["asset_id"]["displayed"]);
    assert_eq!(x["asset_id"]["stored_type"], "text");
    assert_eq!(y["asset_id"]["stored_type"], "number");
    assert_eq!(x["matched_id"], "device-a");
    assert!(y["matched_id"].is_null());
    assert_eq!(y["verdict"], "withheld");
    assert_eq!(numeric, tool(&dir, &["open", "number"]));
    assert_eq!(textual, tool(&dir, &["open", "text"]));
    let from_file = tool(
        &dir,
        &[
            "run",
            "assets",
            "--input",
            "assets.json",
            "--workbook",
            "text.xlsx",
        ],
    );
    assert_eq!(from_file["output"], textual["output"]);
    fs::copy(
        dir.join("text.xlsx"),
        dir.join("number/revision-0001/assets.xlsx"),
    )
    .unwrap();
    refused_for(&dir, &["open", "number"], "revision 1");
}
#[test]
fn schedule_and_forwarding_keep_their_distinct_stopping_reasons() {
    let dir = root();
    let scheduled = tool(
        &dir,
        &[
            "run",
            "schedule",
            "--case",
            "retry-replay",
            "--save",
            "schedule",
        ],
    );
    assert_eq!(scheduled, tool(&dir, &["open", "schedule"]));
    let flow = result(&scheduled);
    assert_eq!(flow["peak"], 1);
    assert_eq!(flow["runner"], flow["trace"]);
    assert_eq!(flow["trace"].as_array().unwrap().len(), 6);
    assert_eq!(flow["completed"][2]["started_ms"], 36_480_000);
    let mut short = Value::Null;
    for (name, n, reason) in [
        ("adjacency-absent", 1, "adjacency_unsupported"),
        ("bound-2", 2, "bound_reached"),
        ("bound-3", 3, "modeled_terminal"),
    ] {
        let q = tool(&dir, &["run", "forwarding", "--case", name]);
        let r = result(&q);
        assert_eq!(r["transitions"], n);
        assert_eq!(r["outcome"], reason);
        assert_eq!(r["actual_delivery"], "unknown");
        if n == 1 {
            assert!(r["steps"][1]["route"].is_object());
            assert!(r["steps"][1]["adjacency"].is_null());
        } else if n == 2 {
            assert!(r["terminal"].is_null());
            short = r.clone();
        } else {
            assert_eq!(short["evidence_revision"], r["evidence_revision"]);
            assert_eq!(
                short["path"].as_array().unwrap(),
                &r["path"].as_array().unwrap()[..3]
            );
        }
    }
}

#[test]
fn unrelated_writes_cannot_add_members_to_a_review_or_history() {
    let d = root();
    let book = tool(
        &d,
        &[
            "run",
            "schedule",
            "--case",
            "retry-replay",
            "--save",
            "schedule",
        ],
    );
    tool(&d, &["count", "--lower", "2", "--save", "counts"]);
    let saved = report(twin(&d).args(["review", "reopen", "--review", "counts"]));
    for args in [
        &["count", "--lower", "2", "--emit", "schedule/extra.json"][..],
        &[
            "coverage",
            "--case",
            "empty",
            "--save",
            "early",
            "--emit",
            "schedule/revision-0001/extra.json",
        ],
        &[
            "run",
            "forwarding",
            "--case",
            "bound-2",
            "--export",
            "counts/extra.json",
        ],
        &[
            "run",
            "assets",
            "--case",
            "site-blank",
            "--emit-workbook",
            "counts/sheet.xlsx",
        ],
        &["count", "--lower", "10", "--save", "schedule/nested"],
        &["run", "rollout", "--case", "none", "--save", "counts/book"],
        &["trust", "--profile", "counts"],
        &["trust", "--profile", "schedule/revision-0001"],
    ] {
        refused_for(&d, args, "outside saved");
    }
    for args in [
        [
            "review",
            "query",
            "--case",
            "baseline",
            "--emit",
            "schedule/other.json",
        ],
        [
            "review",
            "change",
            "--case",
            "baseline",
            "--save",
            "schedule/new",
        ],
        [
            "review",
            "change",
            "--case",
            "baseline",
            "--emit",
            "counts/other.json",
        ],
    ] {
        let out = capture(twin(&d).args(args).arg("--json"), false);
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        assert!(
            String::from_utf8(out.stderr)
                .unwrap()
                .contains("outside saved")
        );
    }
    assert!(!d.join("early").exists());
    assert_eq!(book, tool(&d, &["open", "schedule"]));
    assert_eq!(
        saved,
        report(twin(&d).args(["review", "reopen", "--review", "counts"]))
    );
    // Adjacent files, including a single identically named export, remain usable.
    tool(
        &d,
        &["coverage", "--case", "empty", "--emit", "review.json"],
    );
    tool(
        &d,
        &[
            "count",
            "--lower",
            "2",
            "--emit",
            "next.json",
            "--save",
            "neighbor",
        ],
    );
    assert!(d.join("next.json").is_file());
    assert!(d.join("neighbor/review.json").is_file());
}

#[test]
fn inventory_restore_and_revision_comparison_keep_their_own_baselines() {
    let d = root();
    let a = tool(
        &d,
        &[
            "run",
            "rollout",
            "--case",
            "approved-a",
            "--save",
            "history",
        ],
    );
    let b = tool(
        &d,
        &[
            "run",
            "rollout",
            "--case",
            "changed-b",
            "--append",
            "history",
            "--expect",
            a["stored"]["seal"].as_str().unwrap(),
        ],
    );
    let repeated = tool(
        &d,
        &[
            "open",
            "history",
            "--append",
            "history",
            "--expect",
            b["stored"]["seal"].as_str().unwrap(),
        ],
    );
    assert_ne!(result(&a)["binding"], result(&b)["binding"]);
    assert_eq!(result(&repeated)["previous_binding"], result(&a)["binding"]);
    assert_eq!(repeated["stored"]["previous"], b["stored"]["seal"]);
    assert_eq!(repeated["output"], b["output"]);
    let comparison = tool(
        &d,
        &[
            "compare",
            "--left",
            "history",
            "--left-version",
            "2",
            "--right",
            "history",
        ],
    );
    assert_eq!(comparison["same_selection"], true);
    assert_eq!(comparison["same_basis"], true);
    assert_eq!(comparison["evidence_changed"], false);
}

#[test]
fn first_publication_exposes_only_a_complete_history() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let d = root();
    let mut writer = twin(&d)
        .args([
            "tools",
            "run",
            "schedule",
            "--case",
            "retry-replay",
            "--save",
            "new",
            "--confirm-stages",
            "--json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut control = writer.stdin.take().unwrap();
    let mut progress = BufReader::new(writer.stderr.take().unwrap());
    for expected in [
        "source_synced",
        "result_synced",
        "record_synced",
        "before_publish",
        "published",
    ] {
        let mut line = String::new();
        progress.read_line(&mut line).unwrap();
        let step: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(step["checkpoint"], expected);
        assert_eq!(d.join("new").exists(), expected == "published");
        if expected == "before_publish" {
            let refusal = capture(
                twin(&d).args([
                    "tools",
                    "count",
                    "--lower",
                    "2",
                    "--emit",
                    "new/extra.json",
                    "--json",
                ]),
                false,
            );
            assert_eq!(refusal.status.code(), Some(1));
            assert!(refusal.stdout.is_empty());
            assert!(!d.join("new").exists());
            let draft = fs::read_dir(&d)
                .unwrap()
                .map(|v| v.unwrap().file_name().into_string().unwrap())
                .find(|name| name.starts_with(".compare-") && name.ends_with(".part"))
                .unwrap();
            refused_for(&d, &["open", &draft], "unpublished draft");
            refused_for(
                &d,
                &[
                    "count",
                    "--lower",
                    "2",
                    "--emit",
                    &format!("{draft}/extra.json"),
                ],
                "unpublished draft",
            );
        }
        if expected == "published" {
            assert_eq!(tool(&d, &["open", "new"])["stored"]["number"], 1);
        }
        writeln!(control, "continue").unwrap();
        control.flush().unwrap();
    }
    drop(control);
    let saved = writer.wait_with_output().unwrap();
    assert!(saved.status.success());
    let doc: Value = serde_json::from_slice(&saved.stdout).unwrap();
    assert_eq!(doc, tool(&d, &["open", "new"]));
    assert!(!d.join("new/extra.json").exists());
    assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn portable_utc_reopens_pinned_fold_without_windows_rules() {
    let dir = root();
    let a = tool(
        &dir,
        &[
            "run",
            "validity",
            "--case",
            "fold-offset",
            "--save",
            "window",
        ],
    );
    let b = tool(&dir, &["open", "window", "--zone", "UTC"]);
    assert_eq!(a["zone_source"], "portable_default_utc");
    assert_eq!(b["zone_source"], "portable_explicit_utc");
    for field in [
        "stored",
        "input_sha256",
        "result_sha256",
        "output",
        "projection",
    ] {
        assert!(!a[field].is_null());
        assert_eq!(a[field], b[field]);
    }
    let view = &a["projection"];
    assert_eq!(view["zone_id"], "UTC");
    assert_eq!(view["from"]["local"], "2026-11-01T05:15:00.000Z");
    assert_eq!(view["until"]["local"], "2026-11-01T06:15:00.000Z");
    assert_eq!(
        view["until"]["unix_ms"].as_i64().unwrap() - view["from"]["unix_ms"].as_i64().unwrap(),
        3_600_000
    );
    for key in ["from", "until"] {
        assert_eq!(view[key]["offset_minutes"], 0);
        assert_eq!(view[key]["unix_ms"], result(&a)[key]["unix_ms"]);
    }
    let rows = result(&a)["decisions"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    for (i, valid) in [false, true, true, false].into_iter().enumerate() {
        assert_eq!(rows[i]["valid"], valid);
        assert_eq!(view["at"][i]["unix_ms"], rows[i]["at"]["unix_ms"]);
        assert_eq!(view["at"][i]["offset_minutes"], 0);
    }
    refused_for(
        &dir,
        &[
            "run",
            "validity",
            "--case",
            "fold-offset",
            "--zone",
            "Eastern Standard Time",
            "--save",
            "blocked",
        ],
        "UTC only",
    );
    assert!(!dir.join("blocked").exists());
    assert_eq!(a, tool(&dir, &["open", "window"]));
}
