use super::*;

fn exercise(raw: &[u8]) -> Result<Reading> {
    let b = request(raw, Mode::Inspect, &[])?;
    let Product::Review(study) = unpack(&receive(&b)?)? else {
        anyhow::bail!("append instead of read")
    };
    study.validate(raw)?;
    Ok(*study)
}

#[test]
fn every_registered_example_has_a_verifiable_file_and_source_map() {
    let mut entries = BTreeSet::new();
    for &kind in KINDS {
        assert!(!examples(kind).is_empty());
        for &(slug, _) in examples(kind) {
            assert!(entries.insert((kind, slug)));
            let bytes = make_example(kind, slug).unwrap();
            let doc: Value = serde_json::from_slice(&bytes).unwrap();
            let a = exercise(&bytes).unwrap_or_else(|e| panic!("{kind}/{slug} failed {e:?}"));
            assert_eq!(a.kind, kind);
            assert_eq!(a, exercise(&bytes).unwrap());
            for p in &a.anchors {
                let expected = doc.pointer(&p.pointer).unwrap();
                let physical: Value =
                    serde_json::from_slice(&bytes[p.start as usize..p.end as usize]).unwrap();
                assert_eq!(expected, &physical);
            }
        }
        assert!(make_example(kind, "bad-slug").is_err());
    }
    assert!(entries.len() >= 50);
}
#[test]
fn reader_rejects_unknown_shape_and_ambiguous_structs() {
    for text in [
        r#"{"format":"ntwin-extend/1","kind":"reader","input":[]}"#,
        r#"{"format":"ntwin-extend/1","kind":"reader","input":{"payload":"","p\u0061yload":"x"}}"#,
        r#"{"format":"ntwin-extend/1","kind":"reader","input":{"payload":"","unexpected":1}}"#,
        r#"{"format":"ntwin-extend/1","kind":"reader","input":{"payload":"","receipt":[null,null,null,null,null]}}"#,
        r#"{"format":"ntwin-extend/1","kind":"reader","input":{"payload":""},"answer":"clear"}"#,
        r#"{"format":"ntwin-extend/9","kind":"reader","input":{"payload":""}}"#,
        r#"{"format":"ntwin-extend/1","kind":"missing","input":{}}"#,
    ] {
        assert!(exercise(text.as_bytes()).is_err(), "{text}")
    }
}
#[test]
fn cutoffs_and_exact_bytes_bind_the_report() {
    let bytes = make_example("journey", examples("journey")[0].0).unwrap();
    let j = exercise(&bytes).unwrap();
    let mut before = b"\r\n".to_vec();
    before.extend(&bytes);
    let changed = exercise(&before).unwrap();
    assert_ne!(j.source, changed.source);
    assert_eq!(j.assessment, changed.assessment);
    assert!(j.validate(&before).is_err());
    for (a, b) in j.anchors.iter().zip(&changed.anchors) {
        assert_eq!(a.start + 2, b.start);
        assert_eq!(a.line + 1, b.line);
    }
    let mut wrong = j.clone();
    wrong.anchors[0].end = u32::MAX;
    assert!(wrong.validate(&bytes).is_err());
    let mut wrong = j.clone();
    wrong.anchors.pop();
    assert!(wrong.validate(&bytes).is_err());
    let mut wrong = j.clone();
    wrong.anchors[0].sha256.clear();
    assert!(wrong.validate(&bytes).is_err());
    let actual = j.clone().report(&"0".repeat(64)).unwrap();
    assert_ne!(actual.digest, j.report(&"1".repeat(64)).unwrap().digest);
}
#[test]
fn trailing_work_and_wrong_modes_never_supply_a_result() {
    let raw = make_example("recovery", examples("recovery")[0].0).unwrap();
    assert!(request(&raw, Mode::Withdraw, b"extra").is_err());
    assert!(request(&[], Mode::Inspect, &[]).is_err());
    let frame = request(&raw, Mode::Inspect, &[]).unwrap();
    let mut response = receive(&frame).unwrap();
    response.push(0);
    assert!(unpack(&response).is_err());
    for position in [0, 1, MAGIC.len(), MAGIC.len() + 1, frame.len() - 1] {
        assert!(unpack(&receive(&frame[..position]).unwrap()).is_err());
    }
    let mut trailing = frame.clone();
    trailing.push(0);
    assert!(unpack(&receive(&trailing).unwrap()).is_err());
    for m in [Mode::Attach, Mode::Withdraw, Mode::Minimize] {
        assert!(unpack(&receive(&request(&raw, m, &[]).unwrap()).unwrap()).is_err());
    }
}
#[test]
fn minimization_and_withdrawal_emit_only_replayable_inputs() {
    let a = make_example("replay", "broad").unwrap();
    let Product::Input { bytes: b, .. } =
        decode(&request(&a, Mode::Minimize, &[]).unwrap()).unwrap()
    else {
        panic!()
    };
    let Product::Input { bytes: c, .. } =
        decode(&request(&b, Mode::Withdraw, &[]).unwrap()).unwrap()
    else {
        panic!()
    };
    let x = exercise(&a).unwrap();
    let y = exercise(&b).unwrap();
    let z = exercise(&c).unwrap();
    assert!(a.len() > b.len() && b.len() > c.len());
    assert_eq!(x.assessment.decision, Decision::Block);
    assert_eq!(x.assessment.decision, y.assessment.decision);
    assert_eq!(z.assessment.decision, Decision::Hold);
    assert!(!std::str::from_utf8(&b).unwrap().contains("\"assessment\""));
}

#[test]
fn a_valid_hash_at_another_field_is_not_evidence_for_this_pointer() {
    let bytes = make_example("reader", "ribbon-table").unwrap();
    let a = exercise(&bytes).unwrap();
    let mut changed = a.clone();
    let donor = a
        .anchors
        .iter()
        .find(|p| p.pointer == "/input/payload")
        .unwrap()
        .clone();
    let f = changed
        .anchors
        .iter_mut()
        .find(|p| p.pointer == "/input/receipt")
        .unwrap();
    *f = Anchor {
        pointer: f.pointer.clone(),
        ..donor
    };
    assert!(changed.validate(&bytes).is_err());
    let mut mislabeled = a;
    mislabeled.kind = "inventory".into();
    assert!(mislabeled.validate(&bytes).is_err());
}
#[test]
fn a_structural_error_is_different_from_an_invalid_reply() {
    let bad = receive(&request(b"{}", Mode::Inspect, &[]).unwrap()).unwrap();
    assert!(unpack(&bad).unwrap_err().is::<Rejected>());
    assert!(!unpack(b"").unwrap_err().is::<Rejected>());
}

#[test]
fn empty_chain_alternatives_are_distinct_from_null_or_unlisted_fields() {
    let mut doc: Value =
        serde_json::from_slice(&make_example("chain", "complete").unwrap()).unwrap();
    let trial = |d: &Value| exercise(&serde_json::to_vec(d).unwrap());
    let n = doc["input"]["replies"]
        .as_array()
        .unwrap()
        .iter()
        .position(|s| s["state"] == "present")
        .unwrap();
    let full = trial(&doc).unwrap();
    doc["input"]["replies"][n]
        .as_object_mut()
        .unwrap()
        .remove("alternatives");
    assert_eq!(trial(&doc).unwrap().assessment, full.assessment);
    doc["input"]["replies"][n]["alternatives"] = serde_json::json!([]);
    assert_eq!(trial(&doc).unwrap().assessment, full.assessment);
    for other in [
        serde_json::json!(null),
        serde_json::json!(["one"]),
        serde_json::json!(["one", "two"]),
    ] {
        doc["input"]["replies"][n]["alternatives"] = other;
        assert!(trial(&doc).is_err());
    }
    doc["input"]["replies"][n]["alternatives"] = serde_json::json!([]);
    doc["input"]["replies"][n]["state"] = serde_json::json!("ambiguous");
    assert!(trial(&doc).is_err());
}

#[test]
fn each_documented_wire_example_executes_with_real_source_pointers() {
    let mut seen = 0;
    for kind in KINDS {
        let guide = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../qa/extend")
            .join(format!("{kind}.md"));
        let text = std::fs::read_to_string(guide).unwrap();
        let lines: Vec<_> = text.lines().collect();
        let mut in_guide = 0;
        for (i, line) in lines.iter().enumerate() {
            if !matches!(*line, "~~~json" | "```json") {
                continue;
            }
            let until = lines[i + 1..]
                .iter()
                .position(|s| *s == &line[..3])
                .unwrap();
            let raw = lines[i + 1..i + 1 + until].join("\n");
            let value = exercise(raw.as_bytes())
                .unwrap_or_else(|e| panic!("{kind} guide sample {i}: {e:?}"));
            assert_eq!(&value.kind, kind);
            assert!(!value.anchors.is_empty());
            in_guide += 1;
        }
        assert_eq!(in_guide, if *kind == "platform" { 3 } else { 1 }, "{kind}");
        seen += in_guide;
    }
    assert_eq!(seen, 13);
}

#[test]
fn displayed_withdrawal_counts_match_the_actual_transformation() {
    for (slug, _) in examples("replay") {
        let bytes = make_example("replay", slug).unwrap();
        let report = exercise(&bytes).unwrap();
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        let n = doc["input"]["facts"].as_array().unwrap().len();
        for (label, mode) in [
            ("Candidate H records in W", Mode::WithdrawRealm),
            ("Candidate H records overall", Mode::Withdraw),
        ] {
            let removed: usize = report
                .assessment
                .metrics
                .iter()
                .find(|m| m.label == label)
                .unwrap()
                .value
                .parse()
                .unwrap();
            let frame = request(&bytes, mode, &[]).unwrap();
            let Product::Input { bytes: after, .. } = unpack(&receive(&frame).unwrap()).unwrap()
            else {
                panic!("missing revised input")
            };
            let post: Value = serde_json::from_slice(&after).unwrap();
            assert_eq!(
                post["input"]["facts"].as_array().unwrap().len() + removed,
                n
            );
        }
    }
}

#[test]
fn a_save_from_other_rules_gets_reopening_guidance_only_after_integrity_checks() {
    let raw = make_example("operation", "expired").unwrap();
    let report = exercise(&raw).unwrap().report(&"0".repeat(64)).unwrap();
    let mut record = Record::new(&report, &serde_json::to_vec(&report).unwrap(), None).unwrap();
    assert!(record.verify().is_ok());
    record.rule_version = "other".into();
    let altered = record.verify().unwrap_err().to_string();
    assert!(altered.contains("changed saved record") && !altered.contains("input.json"));
    record.checksum = record.identity().unwrap();
    let message = record.verify().unwrap_err().to_string();
    assert!(
        message.contains("original app")
            && message.contains("input.json")
            && message.contains("separate case")
    );
    assert!(!message.contains("other"));
}

#[test]
fn request_frame_boundaries_round_trip() {
    let modes = [
        Mode::Inspect,
        Mode::Minimize,
        Mode::Withdraw,
        Mode::Attach,
        Mode::Record,
        Mode::WithdrawRealm,
    ];
    let mut disagreements = Vec::new();
    for n in [0, 1, 4096, 1_048_575, 1_048_576, 1_048_577] {
        let raw = vec![79; n];
        for mode in modes {
            for size in [0, 1, 32767, 32768, 32769] {
                let payload = vec![43; size];
                let expected = (1..=1_048_576).contains(&n)
                    && (size == 0 || (mode == Mode::Attach && size <= 32768));
                let frame = request(&raw, mode, &payload);
                if frame.is_ok() != expected {
                    disagreements.push((n, mode, size, expected, frame.is_ok()));
                }
                if let Ok(packet) = frame {
                    assert!(packet.len() <= MAX_PACKET);
                    let header = packet.strip_prefix(MAGIC).unwrap();
                    assert_eq!(header[0], mode as u8);
                    let len = u32::from_be_bytes(header[1..5].try_into().unwrap()) as usize;
                    let (body, attachment) = header[5..].split_at(len);
                    assert_eq!(body, raw);
                    assert_eq!(attachment, payload);
                }
            }
        }
    }
    assert!(disagreements.is_empty(), "{disagreements:?}");
}
