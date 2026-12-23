use super::*;
use crate::{Mode, Product, digest};
use Decision::{Block, Clear, Hold};
use serde_json::{Value, json};

fn finding<'a>(report: &'a Assessment, id: &str, expected: Decision) -> &'a str {
    let item = report.findings.iter().find(|f| f.id == id).unwrap();
    assert_eq!(item.decision, expected, "{item:?}");
    &item.detail
}

fn witnesses<'a>(report: &'a Assessment, id: &str) -> &'a [String] {
    &report
        .findings
        .iter()
        .find(|f| f.id == id)
        .unwrap()
        .witnesses
}

fn review(input: &Input, expected: Decision) -> Assessment {
    let report = evaluate(input).unwrap();
    assert_eq!(report.decision, expected, "{report:#?}");
    let attribution = finding(&report, "operation-attribution", expected);
    assert!(attribution.contains("independent acquisition or capture time"));
    assert!(attribution.contains("current grant or attempt identity"));
    if expected == Clear {
        let receipt = input.read.receipt.as_ref().unwrap();
        let source = receipt.source.as_ref().unwrap();
        for part in [
            "Synthetic batch review-7 generation 1",
            input.card.as_deref().unwrap(),
            source.target.as_deref().unwrap(),
            source.vendor.as_deref().unwrap(),
            source.family.as_deref().unwrap(),
            source.release.as_deref().unwrap(),
            source.method.as_deref().unwrap(),
            source.interpretation.as_deref().unwrap(),
            source.operation.as_deref().unwrap(),
            "[10,30)",
            receipt.sha256.as_deref().unwrap(),
        ] {
            assert!(
                attribution.contains(part),
                "missing {part} in {attribution}"
            );
        }
    } else {
        assert!(attribution.contains("No synthetic sub-operation is assigned"));
    }
    let doc = json!({"input":input});
    for path in crate::references(&report).unwrap() {
        assert!(doc.pointer(&path).is_some(), "{path}");
    }
    for item in &report.findings {
        assert!(!item.witnesses.is_empty());
        if item.id.starts_with("reader-") {
            for p in &item.witnesses {
                assert!(p == "/input/read" || p.starts_with("/input/read/"));
            }
        }
    }
    report
}

fn rehash(read: &mut reader::Input) {
    let receipt = read.receipt.as_mut().unwrap();
    receipt.length = Some(u32::try_from(read.payload.len()).unwrap());
    receipt.sha256 = Some(digest(read.payload.as_bytes()));
}

#[test]
fn wrong_environment_opens_the_saved_value_and_preserves_the_other_job_witnesses() {
    let input = serde_json::to_value(example("wrong-environment").unwrap()).unwrap();
    let Product::Review(reading) = wire(&input, Mode::Inspect).unwrap() else {
        panic!("Missing review")
    };
    let report = &reading.assessment;
    let detail = finding(report, "operation-job", Block);
    assert!(detail.starts_with("Saved environment is other-lab. Expected synthetic."));
    assert_eq!(
        witnesses(report, "operation-job"),
        [
            "/input/environment",
            "/input/actor",
            "/input/card",
            "/input/generation",
            "/input/grant_id",
            "/input/purpose",
            "/input/tenant",
            "/input/work",
        ]
    );
    finding(report, "operation-attribution", Block);
    finding(report, "reader-population", Clear);
}

#[test]
fn wrong_target_explains_the_two_saved_targets_and_the_declared_object_only() {
    for (slug, selected, unrelated) in [
        ("other-target", "Ribbon", "Prism"),
        ("prism-counters", "Prism", "Ribbon"),
    ] {
        let mut input = example(slug).unwrap();
        input.card = Some("bay8-read".into());
        let report = review(&input, Block);
        let source = finding(&report, "operation-source", Block);
        assert!(source.starts_with(
            "Saved grant.target is bay7. Expected bay8. Saved receipt.target is bay7. Expected bay8."
        ));
        assert_eq!(
            witnesses(&report, "operation-source"),
            [
                "/input/read/grant/source/target",
                "/input/read/receipt/source/target",
                "/input/card",
                "/input/read/grant",
                "/input/read/receipt",
            ]
        );
        let object = finding(&report, "operation-object", Block);
        let saved = digest(input.read.payload.as_bytes());
        let expected = digest(input.read.payload.replace("bay7", "bay8").as_bytes());
        assert!(object.starts_with(&format!(
            "Saved receipt SHA-256 is {saved}. Expected {expected}."
        )));
        assert!(object.contains(&format!(
            "Saved payload SHA-256 is {saved}. Expected {expected}."
        )));
        assert_eq!(
            &witnesses(&report, "operation-object")[..2],
            ["/input/read/receipt/sha256", "/input/read/payload"]
        );
        for detail in [source, object] {
            assert!(detail.contains(selected));
            assert!(!detail.contains(unrelated));
            assert!(!detail.contains("grant.vendor") && !detail.contains("receipt.family"));
        }
        finding(&report, "reader-population", Clear);
    }
}

#[test]
fn conflicts_lead_missing_claims_without_inventing_evidence() {
    let mut raw = serde_json::to_value(example("wrong-environment").unwrap()).unwrap();
    raw.as_object_mut().unwrap().remove("actor");
    raw["generation"] = json!(2);
    raw["read"].as_object_mut().unwrap().remove("receipt");
    raw["read"]["grant"]["source"]["features"] = json!(["wide"]);
    let Product::Review(reading) = wire(&raw, Mode::Inspect).unwrap() else {
        panic!("Missing review")
    };
    let report = &reading.assessment;
    let job = finding(report, "operation-job", Block);
    assert!(job.contains("Saved generation is 2. Expected 1. Missing actor."));
    assert_eq!(
        &witnesses(report, "operation-job")[..3],
        ["/input/environment", "/input/generation", "/input"]
    );
    let source = finding(report, "operation-source", Block);
    assert!(source.starts_with("Saved grant.features is [wide]. Expected [lanes, wide]"));
    assert!(source.contains("Missing receipt.source.") && !source.contains("Prism"));
    assert_eq!(
        witnesses(report, "operation-source")[0],
        "/input/read/grant/source/features"
    );
    finding(report, "operation-object", Hold);
    finding(report, "operation-attribution", Block);
    assert!(!report.metrics.iter().any(|m| m.value == "Corroborated"));
}

#[test]
fn overlapping_time_conflicts_cite_both_ticks_once() {
    let mut input = example("ribbon-table").unwrap();
    input.read.receipt.as_mut().unwrap().tick = Some(30);
    let report = review(&input, Block);
    let period = finding(&report, "operation-period", Block);
    assert!(period.starts_with("Saved receipt tick is 30. Expected a tick in [10,30)."));
    assert!(period.contains("no later than review tick 28"));
    assert_eq!(
        witnesses(&report, "operation-period"),
        [
            "/input/read/receipt/tick",
            "/input/read/review_tick",
            "/input/card",
            "/input/read/grant",
            "/input/read/receipt",
        ]
    );
}

#[test]
fn mixed_declarations_preserve_both_directions_of_the_conflict() {
    let mut input = example("ribbon-table").unwrap();
    let prism = example("prism-counters").unwrap();
    input.read.receipt.as_mut().unwrap().source = prism.read.receipt.unwrap().source;
    let report = review(&input, Block);
    for id in ["operation-source", "operation-object"] {
        let detail = finding(&report, id, Block);
        assert!(detail.contains("Saved receipt.family is Prism. Expected Ribbon."));
        assert!(detail.contains("Saved grant.family is Ribbon. Expected Prism."));
        for side in ["receipt", "grant"] {
            let pointer = format!("/input/read/{side}/source/family");
            assert!(witnesses(&report, id).contains(&pointer));
        }
    }
}

#[test]
fn widest_unrecognized_source_keeps_both_profiles_inside_report_limits() {
    let mut raw = serde_json::to_value(example("ribbon-table").unwrap()).unwrap();
    let values: Vec<_> = (0..12)
        .map(|n| format!("{}-{n:02}", "x".repeat(45)))
        .collect();
    for side in ["grant", "receipt"] {
        let fields = raw["read"][side]["source"].as_object_mut().unwrap();
        for value in fields.values_mut() {
            *value = if value.is_array() {
                json!(values)
            } else {
                json!("z".repeat(48))
            };
        }
    }
    let Product::Review(reading) = wire(&raw, Mode::Inspect).unwrap() else {
        panic!("Missing review")
    };
    let report = &reading.assessment;
    let source = finding(report, "operation-source", Block);
    assert!(source.contains("Ribbon comparison.") && source.contains("Prism comparison."));
    assert!(source.contains(&values[11]));
    let paths = witnesses(report, "operation-source");
    assert_eq!(paths.len(), 37);
    assert_eq!(paths.iter().collect::<BTreeSet<_>>().len(), paths.len());
    assert!(paths.len() <= 64 && source.len() <= 16_384);
    finding(report, "operation-object", Hold);
}

#[test]
fn exercise_outcomes_and_scope() {
    let mut slugs = BTreeSet::new();
    for &(slug, _) in EXAMPLES {
        assert!(slugs.insert(slug));
        let expected = match slug {
            "ribbon-table" | "prism-counters" | "bay8-table" => Clear,
            "partial" | "unknown-card" | "missing-receipt" => Hold,
            "expired" | "other-target" | "wrong-operation" | "wrong-environment"
            | "edited-bytes" | "wrong-generation" => Block,
            _ => panic!("Unexpected example {slug}"),
        };
        let input = example(slug).unwrap();
        let first = review(&input, expected);
        let wire = serde_json::to_value(&input).unwrap();
        let second = review(&serde_json::from_value(wire).unwrap(), expected);
        assert_eq!(first, second);
        assert!(first.summary.contains("no external authority"));
        assert!(first.summary.contains("source population closure"));
        assert!(
            first
                .metrics
                .iter()
                .any(|m| m.label == "Source population" && m.value == "Unverified")
        );
    }
    assert!(example("unlisted").is_err());
}

#[test]
fn same_receipt_under_two_cards_preserves_every_file_finding() {
    for slug in ["ribbon-table", "prism-counters"] {
        let mut input = example(slug).unwrap();
        let mut file = reader::evaluate(&input.read).unwrap();
        nest_file(&mut file).unwrap();
        let granted = review(&input, Clear);
        input.card = Some("bay8-read".into());
        let refused = review(&input, Block);
        assert!(finding(&refused, "operation-source", Block).contains("receipt.target"));
        finding(&refused, "operation-object", Block);
        finding(&refused, "reader-population", Clear);
        for report in [&granted, &refused] {
            assert!(report.findings.ends_with(&file.findings));
        }
        let read = &mut input.read;
        read.payload = read.payload.replace("bay7", "bay8");
        for src in [
            &mut read.grant.as_mut().unwrap().source,
            &mut read.receipt.as_mut().unwrap().source,
        ] {
            src.as_mut().unwrap().target = Some("bay8".into());
        }
        rehash(read);
        review(&input, Clear);
        input.card = Some("bay7-read".into());
        review(&input, Block);
    }
}

#[test]
fn carried_claims_cannot_rewrite_the_installation() {
    let input = serde_json::to_value(example("ribbon-table").unwrap()).unwrap();
    for name in [
        "environment",
        "tenant",
        "actor",
        "work",
        "generation",
        "grant_id",
        "purpose",
    ] {
        let mut wire = input.clone();
        wire[name] = if name == "generation" {
            json!(u32::MAX)
        } else {
            json!("changed")
        };
        let blocked = review(&serde_json::from_value(wire.clone()).unwrap(), Block);
        assert!(finding(&blocked, "operation-job", Block).contains(name));
        finding(&blocked, "reader-population", Clear);
        wire.as_object_mut().unwrap().remove(name);
        let held = review(&serde_json::from_value(wire).unwrap(), Hold);
        assert!(finding(&held, "operation-job", Hold).contains(name));
    }
    let mut unknown = example("unknown-card").unwrap();
    let held = review(&unknown, Hold);
    assert!(finding(&held, "operation-card", Hold).contains("Unsupported"));
    unknown.card = None;
    let absent = review(&unknown, Hold);
    assert!(finding(&absent, "operation-card", Hold).contains("missing"));
    unknown.read.receipt.as_mut().unwrap().length = Some(0);
    let blocked = review(&unknown, Block);
    finding(&blocked, "reader-bytes", Block);
    finding(&blocked, "operation-card", Hold);
}

#[test]
fn every_source_field_is_bound_on_both_sides_even_when_the_two_claims_agree() {
    for slug in ["prism-counters", "ribbon-table"] {
        let base = serde_json::to_value(example(slug).unwrap()).unwrap();
        for (key, original) in base["read"]["receipt"]["source"].as_object().unwrap() {
            let mut altered = base.clone();
            for side in ["receipt", "grant"] {
                altered["read"][side]["source"][key] = if original.is_array() {
                    json!(["other"])
                } else {
                    json!("other")
                };
                let mut incomplete = base.clone();
                incomplete["read"][side]["source"][key] = Value::Null;
                let held = review(&serde_json::from_value(incomplete).unwrap(), Hold);
                let name = format!("{side}.{key}");
                assert!(finding(&held, "operation-source", Hold).contains(&name));
                let single = review(&serde_json::from_value(altered.clone()).unwrap(), Block);
                assert!(finding(&single, "operation-source", Block).contains(&name));
            }
            let blocked = review(&serde_json::from_value(altered).unwrap(), Block);
            finding(&blocked, "reader-scope", Clear);
            if key == "release" || key == "operation" {
                finding(&blocked, "reader-profile", Hold);
            }
        }
        let mut reordered = base;
        reordered["read"]["receipt"]["source"]["features"] = json!(["wide", "lanes"]);
        review(&serde_json::from_value(reordered).unwrap(), Clear);
    }
}

#[test]
fn exact_period_half_open_ticks_and_missing_evidence_are_independent() {
    for (from, until, tick, review_tick, expected) in [
        (10, 30, 10, 10, Clear),
        (10, 30, 29, 29, Clear),
        (10, 30, 9, 10, Block),
        (10, 30, 29, 30, Block),
        (10, 30, 20, 19, Block),
        (11, 29, 20, 28, Block),
        (0, u32::MAX, 20, 28, Block),
    ] {
        let mut input = example("ribbon-table").unwrap();
        let grant = input.read.grant.as_mut().unwrap();
        grant.from = Some(from);
        grant.until = Some(until);
        input.read.receipt.as_mut().unwrap().tick = Some(tick);
        input.read.review_tick = Some(review_tick);
        finding(&review(&input, expected), "operation-period", expected);
    }
    let mut input = example("expired").unwrap();
    input.read.grant = None;
    input.read.receipt.as_mut().unwrap().tick = None;
    let report = review(&input, Block);
    let detail = finding(&report, "operation-period", Block);
    assert!(detail.contains("review tick") && detail.contains("receipt tick"));
    finding(&report, "reader-scope", Hold);
    input.read.review_tick = None;
    review(&input, Hold);
}

#[test]
fn file_completeness_and_object_attribution_are_distinct() {
    let changed = example("edited-bytes").unwrap();
    let report = review(&changed, Block);
    finding(&report, "reader-population", Clear);
    finding(&report, "reader-bytes", Clear);
    assert!(finding(&report, "operation-object", Block).contains("payload SHA-256"));
    let mut input = example("prism-counters").unwrap();
    input.read.payload = example("ribbon-table").unwrap().read.payload;
    rehash(&mut input.read);
    let crossed = review(&input, Block);
    finding(&crossed, "operation-source", Clear);
    finding(&crossed, "reader-bytes", Clear);
    finding(&crossed, "reader-header", Hold);
    finding(&crossed, "operation-object", Block);
    let mut empty = example("ribbon-table").unwrap();
    empty.read = reader::example("ribbon-empty").unwrap();
    let zero = review(&empty, Block);
    finding(&zero, "reader-population", Clear);
    finding(&zero, "operation-object", Block);
    let mut original = example("ribbon-table").unwrap();
    let receipt = original.read.receipt.as_mut().unwrap();
    receipt.sha256 = None;
    receipt.length = None;
    let held = review(&original, Hold);
    finding(&held, "operation-object", Hold);
    original.read.payload.push('\n');
    let blocked = review(&original, Block);
    let detail = finding(&blocked, "operation-object", Block);
    assert!(detail.contains("payload length") && detail.contains("receipt SHA-256"));
}

#[test]
fn scope_conflicts_cannot_reopen_a_cross_dialect_object() {
    for (declared, substitute) in [
        ("prism-counters", "ribbon-table"),
        ("ribbon-table", "prism-counters"),
    ] {
        let mut input = example(declared).unwrap();
        let original = input.read.payload.clone();
        input.read.payload = example(substitute).unwrap().read.payload;
        rehash(&mut input.read);
        let report = review(&input, Block);
        finding(&report, "operation-source", Clear);
        finding(&report, "operation-object", Block);
        for src in [
            &mut input.read.grant.as_mut().unwrap().source,
            &mut input.read.receipt.as_mut().unwrap().source,
        ] {
            src.as_mut().unwrap().scope = Some("other".into());
        }
        let report = review(&input, Block);
        finding(&report, "operation-source", Block);
        finding(&report, "reader-bytes", Clear);
        let conflict = finding(&report, "operation-object", Block);
        assert!(conflict.contains("receipt.family") && conflict.contains("grant.family"));

        // Restore the matching object only. The scope contradiction remains.
        input.read.payload = original;
        rehash(&mut input.read);
        let report = review(&input, Block);
        finding(&report, "operation-source", Block);
        finding(&report, "operation-object", Clear);
    }
}

#[test]
fn any_surviving_dialect_identifier_constrains_both_file_and_receipt() {
    for (declared, substitute) in [
        ("prism-counters", "ribbon-table"),
        ("ribbon-table", "prism-counters"),
    ] {
        let base = serde_json::to_value(example(declared).unwrap()).unwrap();
        let other = example(substitute).unwrap();
        for key in [
            "vendor",
            "family",
            "release",
            "method",
            "interpretation",
            "operation",
        ] {
            for side in ["receipt", "grant"] {
                let mut wire = base.clone();
                wire["read"]["grant"]["source"] = json!({"scope":"other"});
                wire["read"]["receipt"]["source"] = json!({"scope":"other"});
                wire["read"][side]["source"][key] = base["read"][side]["source"][key].clone();
                let mut input: Input = serde_json::from_value(wire).unwrap();
                input.read.payload.clone_from(&other.read.payload);
                rehash(&mut input.read);
                let report = review(&input, Block);
                let detail = finding(&report, "operation-object", Block);
                assert!(detail.contains(&format!("{side}.{key}")));
                let mut bytes_only = input.clone();
                let receipt = bytes_only.read.receipt.as_mut().unwrap();
                receipt.sha256 = None;
                receipt.length = None;
                finding(&review(&bytes_only, Block), "operation-object", Block);
                input.read.payload.clear();
                finding(&review(&input, Block), "operation-object", Block);
            }
        }
    }
}

#[test]
fn missing_unsupported_and_conflicting_dialects_are_distinct() {
    let mut input = example("ribbon-table").unwrap();
    input.read.receipt.as_mut().unwrap().source = None;
    input.read.grant.as_mut().unwrap().source = None;
    let absent = review(&input, Hold);
    assert!(finding(&absent, "operation-object", Hold).contains("dialect"));
    let mut claim = reader::Source {
        release: Some("unknown".into()),
        ..Default::default()
    };
    input.read.grant.as_mut().unwrap().source = Some(claim.clone());
    let unsupported = review(&input, Block);
    finding(&unsupported, "operation-source", Block);
    finding(&unsupported, "operation-object", Hold);
    claim.family = Some("Prism".into());
    input.read.grant.as_mut().unwrap().source = Some(claim);
    let contradicted = review(&input, Block);
    finding(&contradicted, "operation-object", Block);
    input.read.receipt.as_mut().unwrap().source = Some(reader::Source {
        family: Some("Ribbon".into()),
        ..Default::default()
    });
    let split = review(&input, Block);
    let detail = finding(&split, "operation-object", Block);
    assert!(detail.contains("receipt.family") && detail.contains("grant.family"));
}

#[test]
fn only_a_finished_receipt_qualifies_even_for_exact_original_bytes() {
    for outcome in [None, Some("failed"), Some("partial"), Some("unknown")] {
        let mut input = example("prism-counters").unwrap();
        input.read.receipt.as_mut().unwrap().outcome = outcome.map(str::to_owned);
        let report = review(&input, Hold);
        finding(&report, "operation-object", Clear);
        finding(&report, "reader-outcome", Hold);
        finding(&report, "reader-row-jt5", Clear);
        finding(&report, "reader-population", Clear);
        finding(&report, "reader-scoped-total", Hold);
    }
}

#[test]
fn readable_file_never_certifies_an_expired_or_partial_read() {
    for (slug, expected, gate) in [
        ("expired", Block, "reader-scope"),
        ("partial", Hold, "reader-outcome"),
    ] {
        let input = example(slug).unwrap();
        let mut file = reader::evaluate(&input.read).unwrap();
        assert_eq!(file.decision, expected);
        nest_file(&mut file).unwrap();
        let Product::Review(reading) =
            wire(&serde_json::to_value(input).unwrap(), Mode::Inspect).unwrap()
        else {
            panic!("Missing review")
        };
        let report = &reading.assessment;
        assert_eq!(report.decision, expected);
        assert_eq!(
            report.findings.iter().map(|f| f.decision).max(),
            Some(expected)
        );
        assert!(report.findings.ends_with(&file.findings));
        finding(report, gate, expected);
        assert!(finding(report, "reader-row-ja4", Clear).contains("Line 2 [28,58)"));
        assert!(finding(report, "reader-population", Clear).contains("1 valid row"));
        assert!(finding(report, "reader-scoped-total", expected).contains("unavailable"));
        for id in ["reader-population", "reader-scoped-total"] {
            assert_eq!(
                witnesses(report, id),
                ["/input/read/payload", "/input/read"]
            );
        }
        assert!(
            report
                .metrics
                .iter()
                .any(|m| m.label == "Scoped lane total" && m.value == "Unavailable")
        );
        assert!(
            finding(report, "operation-attribution", expected)
                .contains("No synthetic sub-operation is assigned")
        );
    }
}

fn wire(input: &Value, mode: Mode) -> Result<Product> {
    let raw = crate::encode("operation", input)?;
    let packet = crate::request(&raw, mode, &[])?;
    let product = crate::unpack(&crate::receive(&packet)?)?;
    if let Product::Review(reading) = &product {
        reading.validate(&raw)?;
    }
    Ok(product)
}

#[test]
fn omitted_fields_are_anchored_to_present_objects() {
    for input in [
        json!({"read":{"payload":""}}),
        json!({"read":{"payload":"","grant":{},"receipt":{}}}),
        json!({"read":{"payload":"","receipt":{"source":{}}},"card":"bay7-read"}),
    ] {
        let Product::Review(reading) = wire(&input, Mode::Inspect).unwrap() else {
            panic!("Missing review")
        };
        assert_eq!(reading.assessment.decision, Hold);
        assert!(reading.anchors.iter().any(|a| a.pointer == "/input/read"));
    }
}

#[test]
fn closed_shapes_token_bounds_and_no_attachment() {
    let base = serde_json::to_value(example("ribbon-table").unwrap()).unwrap();
    let mut longest = base.clone();
    longest["card"] = json!("x".repeat(48));
    wire(&longest, Mode::Inspect).unwrap();
    for (key, value) in [
        ("card", json!("x".repeat(49))),
        ("card", json!({"target":"bay7"})),
        ("actor", json!("-learner")),
        ("tenant", json!("one two")),
        ("environment", json!("")),
        ("generation", json!(4294967296_u64)),
        ("generation", json!(-1)),
        ("purpose", json!("lane\nreview")),
        ("authority", json!(true)),
        ("read", json!([null, null, null, ""])),
        ("read", json!({"payload":"x".repeat(1025)})),
        ("read", json!({"payload":"\n".repeat(99)})),
    ] {
        let mut input = base.clone();
        input[key] = value;
        let err = wire(&input, Mode::Inspect).unwrap_err();
        assert!(err.is::<crate::Rejected>(), "{key}: {err}");
        assert!(err.to_string().len() <= 300);
    }
    for mode in [
        Mode::Attach,
        Mode::Minimize,
        Mode::Withdraw,
        Mode::WithdrawRealm,
    ] {
        assert!(wire(&base, mode).unwrap_err().is::<crate::Rejected>());
    }
}
