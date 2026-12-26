use super::*;

#[test]
fn every_exercise_reopens_and_points_to_supplied_fields() {
    let mut names = BTreeSet::new();
    for &kind in KINDS {
        assert!(!examples(kind).is_empty());
        for &(slug, title) in examples(kind) {
            assert!(names.insert((kind, slug)) && !title.is_empty());
            let bytes = example(kind, slug).unwrap();
            let report = review(&bytes).unwrap_or_else(|e| panic!("{kind}/{slug} {e}"));
            assert_eq!(report, review(&bytes).unwrap());
            let value: Value = serde_json::from_slice(&bytes).unwrap();
            if report.withheld() {
                assert!(report.bytes.is_none() && report.anchors.is_empty());
            } else {
                assert_eq!(report.source, Some(digest(&bytes)));
                for a in report.anchors {
                    let v = &value["input"].pointer(&a.pointer).unwrap();
                    assert_eq!(digest(&serde_json::to_vec(v).unwrap()), a.sha256);
                }
            }
        }
    }
}
#[test]
fn strict_object_input_has_unambiguous_keys_and_integers() {
    for b in [
        r#"{"x":1,"\u0078":2}"#,
        r#"{"x":[{"a":1,"a":2}]}"#,
        r#"{"x":1.1}"#,
        r#"{"x":1}{}"#,
    ] {
        assert!(strict::<Value>(b.as_bytes()).is_err());
    }
    for s in [
        format!("{}1{}", "[".repeat(45), "]".repeat(45)),
        format!("[{}0]", "1,".repeat(65537)),
        " ".repeat(MAX_INPUT + 1),
    ] {
        assert!(strict::<Value>(s.as_bytes()).is_err())
    }
    let mut v: Value = serde_json::from_slice(&example("capacity", "heavy-late").unwrap()).unwrap();
    v["extra"] = true.into();
    assert!(review(&serde_json::to_vec(&v).unwrap()).is_err());
}

#[test]
fn an_envelope_never_binds_positional_fields_to_named_evidence() -> Result<()> {
    let bytes = example("successor", "clean")?;
    let input: Value = serde_json::from_slice(&bytes)?;
    let positional = serde_json::to_vec(&serde_json::json!([FORMAT, "successor", input["input"]]))?;
    assert!(review(&positional).is_err());
    assert!(successor_input(&positional).is_err());
    assert!(review(&bytes).is_ok() && successor_input(&bytes).is_ok());
    Ok(())
}
