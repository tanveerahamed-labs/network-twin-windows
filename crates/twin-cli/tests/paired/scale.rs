//! Public examples only. These checks do not depend on a supervisor or saved room.
use super::*;

#[test]
fn scale_lists_distinct_studies_and_round_trips_a_local_report() {
    let dir = root();
    let index = report(twin(&dir).args(["scale", "list"]));
    let kinds = index.as_array().unwrap();
    assert_eq!(kinds.len(), 9);
    for expected in [
        "team",
        "procedure",
        "transfer",
        "retention",
        "capacity",
        "ingest",
        "interactive",
        "bulk",
        "successor",
    ] {
        let mut matching = kinds.iter().filter(|item| item["kind"] == expected);
        let examples = matching.next().unwrap()["examples"].as_array().unwrap();
        assert!(!examples.is_empty());
        assert!(matching.next().is_none());
    }
    let input = "example.json";
    let output = "assessment.json";
    let study = ["scale", "study", "team"];
    let generated = report(
        twin(&dir)
            .args(study)
            .args(["--case", "lost-ack", "--emit", input]),
    );
    assert_eq!(generated["study"]["kind"], "team");
    let exported = capture(
        twin(&dir)
            .arg("--json")
            .args(study)
            .args(["--input", input, "--export", output]),
        true,
    );
    let bytes = fs::read(dir.join(output)).unwrap();
    assert_eq!(exported.stdout, bytes);
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), generated);
    let again = report(
        twin(&dir)
            .args(study)
            .args(["--input", input, "--verify", output]),
    );
    assert_eq!(again, generated);

    // Different input and a reused destination must leave the first report intact.
    for flag in ["--verify", "--export"] {
        refused(
            twin(&dir)
                .args(study)
                .args(["--case", "pending", flag, output]),
        );
        assert_eq!(fs::read(dir.join(output)).unwrap(), bytes);
    }
}

#[test]
fn scale_rejects_cross_workspace_inputs_and_ambiguous_profiles() {
    let dir = root();
    let input = "recovery.json";
    report(twin(&dir).args([
        "scale", "study", "team", "--case", "lost-ack", "--emit", input,
    ]));
    for (args, expected) in [
        (vec!["scale", "study", "bulk", "--input", input], 3),
        (
            vec![
                "scale", "study", "team", "--input", input, "--case", "pending",
            ],
            2,
        ),
        (vec!["scale", "study", "team", "--input", "absent.json"], 1),
    ] {
        let out = capture(twin(&dir).args(args).arg("--json"), false);
        assert_eq!(out.status.code(), Some(expected));
        assert!(out.stdout.is_empty());
    }
    refused(twin(&dir).args(["extend", "recovery", "--input", input]));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
}
