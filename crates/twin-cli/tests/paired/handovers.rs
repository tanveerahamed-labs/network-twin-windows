use super::*;
use twin_compare::{
    case::{Document, Evidence, Study},
    handoff::{Manifest, Report},
};

#[test]
fn w6_2_fixed_report_checks_the_recipient_id_and_w2_2_refuses_an_original_row() {
    fn refused(c: &mut Command) {
        let failure = capture(c.arg("--json"), false);
        assert_eq!(failure.status.code(), Some(1));
        assert!(failure.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&failure.stderr).trim(),
            "Inspection held: recipient operation unavailable under this scope or reference"
        );
    }
    let work = root();
    let mut doc = Document::example(Study::Ledger, "membership-total").unwrap();
    doc.access.audience = "L".into();
    let Evidence::Ledger(input) = &mut doc.evidence else {
        unreachable!()
    };
    input.audience = "L".into();
    let original = input.rows[2].clone();
    fs::write(work.join("input.json"), serde_json::to_vec(&doc).unwrap()).unwrap();
    report(twin(&work).args([
        "review",
        "ledger",
        "--input",
        "input.json",
        "--save",
        "source",
    ]));
    let issued = report(twin(&work).args([
        "review",
        "handover",
        "--review",
        "source",
        "--limited",
        "--save",
        "delivery",
    ]));
    let receipt = issued["receipt"].as_str().unwrap();
    let read = |id: &str, display: &str, version: &str, now: &str, retained: &str| {
        let mut cmd = twin(&work);
        cmd.args([
            "review",
            "receive",
            "--handover",
            "delivery",
            "--receipt",
            retained,
            "--audience",
            id,
            "--display-name",
            display,
            "--version",
            version,
            "--at",
            now,
        ]);
        cmd
    };
    let verify = || {
        let mut cmd = twin(&work);
        cmd.args([
            "review",
            "verify",
            "--review",
            "source",
            "--handover",
            "delivery",
        ]);
        cmd
    };
    assert_eq!(report(&mut verify())["receipt"], receipt);
    let path = work.join("delivery/report.json");
    let meta = work.join("delivery/receipt.json");
    let bytes = fs::read(&path).unwrap();
    let manifest = fs::read(&meta).unwrap();
    let accepted = capture(
        read("L", "Reader L", "1", "100", receipt).arg("--json"),
        true,
    );
    let renamed = capture(
        read("L", "Renamed", "1", "100", receipt).arg("--json"),
        true,
    );
    assert_eq!(accepted.stdout, renamed.stdout);
    assert!(accepted.stderr.is_empty() && renamed.stderr.is_empty());
    let view: Value = serde_json::from_slice(&accepted.stdout).unwrap();
    assert_eq!(
        view["report"]["membership_total"],
        serde_json::json!({"value":12})
    );
    assert_eq!(view["report"]["rows"], serde_json::json!([]));
    assert!(view["report"].get("ledger").is_none());
    assert_eq!(view["report"]["permit"]["audience"], "L");
    assert_eq!(view["report"]["report_only"], true);
    assert_eq!(view["report"]["can_execute"], false);
    assert!(view["report"].get("recipient_acknowledgement").is_none());
    for (id, display, version, now) in [
        ("M", "Reader L", "1", "100"),
        ("L", "Reader L", "2", "100"),
        ("L", "Reader L", "1", "99"),
        ("L", "Reader L", "1", "1000"),
        ("L", "bad\nlabel", "1", "100"),
    ] {
        refused(&mut read(id, display, version, now, receipt));
    }
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::read(&meta).unwrap(), manifest);

    // Preserve the original order and change only [] into a single source row.
    let text = std::str::from_utf8(&bytes).unwrap();
    let exposed = text.replacen(
        r#""rows":[]"#,
        &format!(r#""rows":[{}]"#, serde_json::to_string(&original).unwrap()),
        1,
    );
    assert_ne!(exposed, text);
    let parsed: Value = serde_json::from_str(&exposed).unwrap();
    assert_eq!(
        parsed["membership_total"],
        view["report"]["membership_total"]
    );
    assert_eq!(parsed["rows"].as_array().unwrap().len(), 1);
    fs::write(&path, &exposed).unwrap();
    refused(&mut read("L", "Reader L", "1", "100", receipt));
    // Even a replaced reference and matching outer digests cannot admit a source row.
    let mut changed: Manifest = serde_json::from_slice(&manifest).unwrap();
    changed.report = twin_core::digest(exposed.as_bytes());
    let altered = serde_json::to_vec(&changed).unwrap();
    fs::write(&meta, &altered).unwrap();
    refused(&mut read(
        "L",
        "Reader L",
        "1",
        "100",
        &twin_core::digest(&altered),
    ));
    refused(&mut verify());
    assert!(serde_json::from_str::<Report>(&exposed).is_err());
}

#[test]
fn signed_training_replay_and_unsigned_matching_bytes_preserve_different_authority() {
    let work = root();
    report(twin(&work).args([
        "demo", "--case", "1", "--form", "derived", "--export", "unsigned",
    ]));
    let compared =
        report(twin(&work).args(["compare", "unsigned", "--case", "1", "--form", "derived"]));
    assert_eq!(compared["comparison"]["signed"], false);
    assert_eq!(compared["comparison"]["recipient_authorized"], false);
    let case = fixture("x01-derived", false);
    for name in ["manifest.cbor", "projection/result.cbor"] {
        assert_eq!(
            fs::read(work.join("unsigned").join(name)).unwrap(),
            fs::read(case.join("bundle").join(name)).unwrap()
        );
    }
    let verified = report(&mut exercise_packet(
        &work,
        "x01-derived",
        false,
        "derived",
        "1",
        "profile",
    ));
    assert_eq!(verified["training_only"], true);
    assert_eq!(verified["result_matched"], true);
    assert_eq!(verified["view"]["answers"], compared["answers"]);
    refused(
        twin(&work)
            .args([
                "verify",
                "unsigned",
                "--form",
                "derived",
                "--profile",
                "profile",
                "--authority",
            ])
            .arg(case.join("authority")),
    );
}
