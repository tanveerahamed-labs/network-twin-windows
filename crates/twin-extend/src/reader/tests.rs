use super::*;
use Decision::{Block, Clear, Hold};
use serde_json::{Value, json};

const HEADER: &str = "RIBBON 3 bay7 north c2 cut8\n";
const CARDS: &str = "{\"schema\":\"prism-5\",\"target\":\"bay7\",\"context\":\"north\",\"scope\":\"c2\",\"revision\":\"cut8\"}\n";
const CARD: &str = "{\"lane\":\"ja4\",\"gate\":\"on\",\"octets\":\"9007199254740993\"}\n";

fn replace(input: &mut Input, payload: String) {
    let receipt = input.receipt.as_mut().unwrap();
    receipt.length = Some(u32::try_from(payload.len()).unwrap());
    receipt.sha256 = Some(digest(&payload));
    input.payload = payload;
}

fn file(profile: Profile, payload: String) -> Input {
    let mut input = example(match profile {
        Profile::Ribbon => "ribbon-table",
        Profile::Prism => "prism-counters",
    })
    .unwrap();
    replace(&mut input, payload);
    input
}

fn result(input: &Input, expected: Decision) -> Assessment {
    let report = evaluate(input).unwrap();
    assert_eq!(report.decision, expected, "{report:#?}");
    // Neither summary can replace or weaken any underlying check.
    let underlying = report
        .findings
        .iter()
        .filter(|f| !matches!(f.id.as_str(), "reader-population" | "reader-scoped-total"))
        .map(|f| f.decision)
        .max();
    assert_eq!(underlying, Some(expected));
    finding(&report, "reader-scoped-total", expected);
    let total = metric(&report, "Scoped lane total");
    if expected == Clear {
        assert_eq!(total, metric(&report, "Distinct lane IDs"));
        assert!(total.parse::<usize>().is_ok());
    } else {
        assert_eq!(total, "Unavailable");
    }
    let wire = json!({"input": input});
    let mut ids = BTreeSet::new();
    for finding in &report.findings {
        assert!(ids.insert(&finding.id));
        assert!(finding.id.len() <= 160 && finding.detail.len() <= 16_384);
        assert!(!finding.witnesses.is_empty());
        for ptr in &finding.witnesses {
            assert!(wire.pointer(ptr).is_some(), "{ptr}");
        }
    }
    report
}

fn finding<'a>(report: &'a Assessment, id: &str, expected: Decision) -> &'a str {
    let item = report.findings.iter().find(|f| f.id == id).unwrap();
    assert_eq!(item.decision, expected, "{id}");
    &item.detail
}

fn no_rows(report: &Assessment) {
    assert!(
        !report
            .findings
            .iter()
            .any(|f| f.id.starts_with("reader-row-"))
    );
}

#[test]
fn examples_are_deterministic_and_round_trip() {
    let mut slugs = BTreeSet::new();
    for &(slug, _) in EXAMPLES {
        assert!(slugs.insert(slug));
        let input = example(slug).unwrap();
        let encoded = serde_json::to_string(&input).unwrap();
        let decoded = serde_json::from_str(&encoded).unwrap();
        let decision = match slug {
            "prism-counters" | "ribbon-table" | "ribbon-empty" => Clear,
            "ribbon-target" | "ribbon-expired" | "ribbon-conflict" => Block,
            "prism-cut" | "prism-version" | "prism-embedded" => Hold,
            _ => panic!("No decision for {slug}"),
        };
        assert_eq!(result(&input, decision), result(&decoded, decision));
    }
    assert!(example("other").is_err());
}

#[test]
fn independently_counted_utf8_spans_and_known_digests() {
    let input = example("ribbon-table").unwrap();
    assert_eq!(input.payload.len(), 66);
    assert_eq!(
        digest(&input.payload),
        "12cfe4220d9161dd9871b4713e7f00a258447508e8e087fecd99ec736cd4d916"
    );
    let report = result(&input, Clear);
    let row = finding(&report, "reader-row-ja4", Clear);
    for phrase in [
        "Line 2 [28,58)",
        "text ja4 [33,36)",
        "text open [37,41)",
        "text 9007199254740993 [42,58)",
    ] {
        assert!(row.contains(phrase), "{row}");
    }
    let cards = file(Profile::Prism, format!("{CARDS}{CARD}{{\"end\":1}}\n"));
    assert_eq!(cards.payload.len(), 151);
    assert_eq!(
        digest(&cards.payload),
        "3f538d0d0bb764c78957b7e91fb60787f2bb9dec7bc52a1e5b863a0b6e870767"
    );
    let report = result(&cards, Clear);
    let row = finding(&report, "reader-row-ja4", Clear);
    for literal in ["\"ja4\"", "\"on\"", "\"9007199254740993\""] {
        let start = cards.payload.find(literal).unwrap();
        let end = start + literal.len();
        assert!(
            row.contains(&format!("string {literal} [{start},{end})")),
            "{row}"
        );
    }
}

#[test]
fn adjacent_and_maximum_counters_survive_without_conversion() {
    let report = result(&example("prism-counters").unwrap(), Clear);
    assert!(finding(&report, "reader-row-ja4", Clear).contains("9007199254740993 octets"));
    assert!(finding(&report, "reader-row-jt5", Clear).contains("integer 9007199254740992"));
    for value in ["18446744073709551615", "\"18446744073709551615\""] {
        let card = format!("{{ \"octets\" : {value} ,\t\"gate\":\"off\", \"lane\":\"X\" }}");
        let report = result(
            &file(Profile::Prism, format!("{CARDS}{card}\n{{\"end\":1}}")),
            Clear,
        );
        assert!(
            finding(&report, "reader-row-X", Clear)
                .contains("shut with 18446744073709551615 octets")
        );
    }
}

#[test]
fn empty_needs_both_frame_and_success_for_either_dialect() {
    for (p, header, end) in [
        (Profile::Ribbon, HEADER, "SEAL 0"),
        (Profile::Prism, CARDS, "{\"end\":0}"),
    ] {
        let mut zero = file(p, format!("{header}{end}"));
        assert!(result(&zero, Clear).summary.contains("complete empty"));
        for outcome in [None, Some("failed".into()), Some("partial".into())] {
            zero.receipt.as_mut().unwrap().outcome = outcome;
            let report = result(&zero, Hold);
            finding(&report, "reader-outcome", Hold);
            assert!(finding(&report, "reader-population", Clear).contains("zero terminal count"));
            assert!(!report.summary.contains("complete empty"));
        }
        for text in [String::new(), header.into(), end.into()] {
            no_rows(&result(&file(p, text), Hold));
        }
        let false_zero = file(p, format!("{header}{}", end.replace('0', "1")));
        let report = result(&false_zero, Block);
        finding(&report, "reader-frame", Block);
        no_rows(&report);
    }
}

#[test]
fn same_bytes_do_not_imply_release_or_option_support() {
    for slug in ["ribbon-table", "prism-counters"] {
        let base = example(slug).unwrap();
        result(&base, Clear);
        for (key, replacement) in [
            ("vendor", json!("Other")),
            ("family", json!("Unknown")),
            ("release", json!("5.0.1")),
            ("operation", json!("totals")),
            ("argument", json!("subset")),
            ("role", json!("summary")),
            ("privilege", json!("visitor")),
            ("encoding", json!("utf16")),
            ("interpretation", json!("next")),
            ("method", json!("other-file")),
            ("features", json!(["wide"])),
            ("deviations", json!(["changed"])),
        ] {
            let mut wire = serde_json::to_value(&base).unwrap();
            for side in ["grant", "receipt"] {
                wire[side]["source"][key] = replacement.clone();
            }
            let revised: Input = serde_json::from_value(wire).unwrap();
            assert_eq!(revised.payload, base.payload);
            let report = result(&revised, Hold);
            finding(&report, "reader-scope", Clear);
            finding(&report, "reader-bytes", Clear);
            finding(&report, "reader-profile", Hold);
            no_rows(&report);
        }
    }
    let prism = example("prism-counters").unwrap();
    let ribbon = example("ribbon-table").unwrap();
    for (profile, bytes) in [
        (Profile::Prism, ribbon.payload),
        (Profile::Ribbon, prism.payload),
    ] {
        let report = result(&file(profile, bytes), Hold);
        finding(&report, "reader-header", Hold);
        no_rows(&report);
    }
}

#[test]
fn source_fields_are_distinct_and_missing_never_matches() {
    let base = serde_json::to_value(example("prism-counters").unwrap()).unwrap();
    for (name, original) in base["receipt"]["source"].as_object().unwrap() {
        let mut wire = base.clone();
        wire["grant"]["source"][name] = if original.is_array() {
            json!(["other"])
        } else {
            json!("other")
        };
        let blocked = result(&serde_json::from_value(wire).unwrap(), Block);
        assert!(finding(&blocked, "reader-scope", Block).contains(name));
        finding(&blocked, "reader-row-ja4", Clear);
        let mut missing = base.clone();
        missing["receipt"]["source"]
            .as_object_mut()
            .unwrap()
            .remove(name);
        let held = result(&serde_json::from_value(missing).unwrap(), Hold);
        assert!(finding(&held, "reader-profile", Hold).contains(name));
        finding(&held, "reader-scope", Hold);
        no_rows(&held);
    }
    let mut reordered = base;
    reordered["grant"]["source"]["features"] = json!(["wide", "lanes"]);
    result(&serde_json::from_value(reordered).unwrap(), Clear);
}

#[test]
fn incomplete_grants_do_not_erase_proved_mismatches() {
    let mut grant = example("ribbon-target").unwrap();
    grant
        .receipt
        .as_mut()
        .unwrap()
        .source
        .as_mut()
        .unwrap()
        .release = None;
    grant.receipt.as_mut().unwrap().sha256 = None;
    grant.grant.as_mut().unwrap().from = None;
    grant.review_tick = Some(30);
    let report = result(&grant, Block);
    let detail = finding(&report, "reader-scope", Block);
    for name in ["release", "target", "review tick", "grant start"] {
        assert!(detail.contains(name), "{detail}");
    }
    finding(&report, "reader-profile", Hold);
    finding(&report, "reader-bytes", Hold);
    let missing: Input = serde_json::from_value(json!({"payload":HEADER})).unwrap();
    no_rows(&result(&missing, Hold));
    let mut preview = example("ribbon-table").unwrap();
    preview.grant = None;
    let report = result(&preview, Hold);
    finding(&report, "reader-row-ja4", Clear);
    finding(&report, "reader-scope", Hold);
}

#[test]
fn grant_period_is_half_open_and_cannot_authorize_a_future_report() {
    let mut input = example("ribbon-table").unwrap();
    for (tick, review, expected) in [
        (10, 10, Clear),
        (29, 29, Clear),
        (9, 20, Block),
        (20, 19, Block),
        (20, 30, Block),
        (30, 30, Block),
        (0, u32::MAX, Block),
    ] {
        input.review_tick = Some(review);
        input.receipt.as_mut().unwrap().tick = Some(tick);
        finding(&result(&input, expected), "reader-scope", expected);
    }
    input.grant = None;
    input.receipt.as_mut().unwrap().tick = Some(11);
    input.review_tick = Some(10);
    finding(&result(&input, Block), "reader-scope", Block);
}

#[test]
fn byte_integrity_and_attribution_are_independent() {
    for (profile, header, end) in [
        (Profile::Ribbon, HEADER, "SEAL 0"),
        (Profile::Prism, CARDS, "{\"end\":0}"),
    ] {
        for word in ["bay7", "north", "c2", "cut8"] {
            let report = result(
                &file(profile, format!("{}{end}", header.replace(word, "other"))),
                Block,
            );
            finding(&report, "reader-header", Block);
            finding(&report, "reader-bytes", Clear);
            finding(&report, "reader-population", Clear);
        }
        let mut input = file(profile, format!("{header}{end}"));
        input.payload = input.payload.replace("bay7", "bay8");
        let report = result(&input, Block);
        finding(&report, "reader-header", Block);
        assert!(finding(&report, "reader-bytes", Block).contains("SHA-256"));
        input.receipt.as_mut().unwrap().sha256 = None;
        input.payload.push('\n');
        let report = result(&input, Block);
        let detail = finding(&report, "reader-bytes", Block);
        assert!(detail.contains("file length") && detail.contains("SHA-256"));
    }
}

#[test]
fn native_failures_never_become_empty_or_hide_good_rows() {
    for bad in [
        "LANE  bad open 1",
        "LANE x unset 1",
        "LANE x open -1",
        "LANE x open +1",
        "LANE x open 1.0",
        "LANE x open \"1\"",
        "LANE x open 18446744073709551616",
        "LANE x open 000000000000000000000",
        "LANE x shut 10 ",
        "LANE x open 0\rX",
        "LANE ☃ open 1",
        "",
        "page 1",
    ] {
        let report = result(
            &file(
                Profile::Ribbon,
                format!("{HEADER}{bad}\nLANE independent open 000\nSEAL 2"),
            ),
            Hold,
        );
        finding(&report, "reader-reject-2", Hold);
        finding(&report, "reader-row-independent", Clear);
        finding(&report, "reader-population", Hold);
    }
    for bad in [
        r#"{"lane":"x","gate":"on","octets":18446744073709551616}"#,
        r#"{"lane":"x","gate":"on","octets":"18446744073709551616"}"#,
        r#"{"lane":"x","gate":"on","octets":1e0}"#,
        r#"{"lane":"x","gate":"on","octets":1.0}"#,
        r#"{"lane":"x","gate":"on","octets":01}"#,
        r#"{"lane":"x","gate":"on","octets":-0}"#,
        r#"{"lane":"x","gate":"on","octets":true}"#,
        r#"{"lane":"x","gate":"on","octets":null}"#,
        r#"{"lane":"x","gate":"on","octets":[]}"#,
        r#"{"lane":"x","gate":"on","octets":{"value":1}}"#,
        r#"{"lane":"x","gate":"on","octets":1,"octets":1}"#,
        r#"{"lane":"x","gate":"on","octets":1,"other":"z"}"#,
        r#"{"lane":"x","gate":"on","octets":1,}"#,
        r#"{"lane":"x","gate":"on","octets":1}{}"#,
        r#"{"lane":7,"gate":"on","octets":1}"#,
        r#"{"lane":"x","gate":"on","octets":"\u0031"}"#,
        r#"{"lane":"x","gate":"open","octets":1}"#,
        r#"{"output":"LANE x open 1"}"#,
        "LANE x open 1",
    ] {
        let report = result(
            &file(Profile::Prism, format!("{CARDS}{bad}\n{CARD}{{\"end\":2}}")),
            Hold,
        );
        finding(&report, "reader-reject-2", Hold);
        finding(&report, "reader-row-ja4", Clear);
        assert!(!report.findings.iter().any(|f| f.id == "reader-row-x"));
    }
}

#[test]
fn duplicate_normalization_conflicts_and_reordering() {
    for (profile, header, a, same, conflict, other, end) in [
        (
            Profile::Ribbon,
            HEADER,
            "LANE x open 0007",
            "LANE x open 7",
            "LANE x shut 7",
            "LANE y open 2",
            "SEAL 3",
        ),
        (
            Profile::Prism,
            CARDS,
            r#"{"gate":"on","octets":"0007","lane":"x"}"#,
            r#"{"lane":"x","octets":7,"gate":"on"}"#,
            r#"{"lane":"x","octets":8,"gate":"on"}"#,
            r#"{"lane":"y","octets":2,"gate":"on"}"#,
            r#"{"end":3}"#,
        ),
    ] {
        for (b, expected) in [(same, Hold), (conflict, Block)] {
            for (left, right) in [(a, b), (b, a)] {
                let body = format!("{header}{left}\n{other}\n{right}\n{end}");
                let report = result(&file(profile, body), expected);
                finding(&report, "reader-row-x", expected);
                finding(&report, "reader-row-y", Clear);
                finding(&report, "reader-frame", Clear);
                finding(&report, "reader-population", expected);
            }
        }
    }
}

#[test]
fn unterminated_or_concatenated_frames_keep_only_independent_rows() {
    for (profile, header, row, end, bad_end) in [
        (
            Profile::Ribbon,
            HEADER,
            "LANE ja4 open 1\n",
            "SEAL 1",
            "SEAL -1",
        ),
        (
            Profile::Prism,
            CARDS,
            CARD,
            "{\"end\":1}",
            "{\"end\":\"1\"}",
        ),
    ] {
        for suffix in [
            String::new(),
            bad_end.to_string(),
            format!("{end}\n{row}"),
            format!("{header}{row}{end}"),
        ] {
            let report = result(&file(profile, format!("{header}{row}{suffix}")), Hold);
            finding(&report, "reader-frame", Hold);
            finding(&report, "reader-population", Hold);
            finding(&report, "reader-row-ja4", Clear);
        }
        let wrong = format!("{header}{row}{}", end.replace('1', "0"));
        let report = result(&file(profile, wrong), Block);
        finding(&report, "reader-frame", Block);
        finding(&report, "reader-population", Block);
        finding(&report, "reader-row-ja4", Clear);
    }
}

#[test]
fn byte_ranges_account_for_multibyte_rejects_and_crlf() {
    let text = format!("{HEADER}☃\nLANE lamp shut 001\nSEAL 2\n").replace('\n', "\r\n");
    let start = text.find("LANE").unwrap();
    let report = result(&file(Profile::Ribbon, text), Hold);
    assert!(finding(&report, "reader-reject-2", Hold).contains("Line 2 [29,32)"));
    let row = finding(&report, "reader-row-lamp", Clear);
    assert!(
        row.contains(&format!("Line 3 [{start},{})", start + 18)),
        "{row}"
    );
    assert!(row.contains("shut with 1 octet"));
}

#[test]
fn shape_and_native_resource_limits_apply_before_interpretation() {
    let mut input = example("ribbon-table").unwrap();
    for (payload, ok) in [
        ("\n".repeat(98), true),
        ("\n".repeat(99), false),
        (format!("{}\r\n", "x".repeat(1024)), true),
        ("x".repeat(1025), false),
        (format!("{}\n", "x".repeat(1023)).repeat(32), true),
        (format!("{}\n", "x".repeat(1023)).repeat(32) + "x", false),
    ] {
        input.payload = payload;
        assert_eq!(check(&input).is_ok(), ok);
        assert_eq!(evaluate(&input).is_ok(), ok);
    }
    let input = example("ribbon-table").unwrap();
    let mut wire = serde_json::to_value(&input).unwrap();
    let extra = Value::Bool(true);
    for path in ["/grant", "/receipt", "/grant/source", "/receipt/source", ""] {
        let mut altered = wire.clone();
        altered.pointer_mut(path).unwrap()["extra"] = extra.clone();
        assert!(serde_json::from_value::<Input>(altered).is_err());
    }
    for (path, value) in [
        ("/receipt/source/target", json!("a b")),
        ("/grant/source/observer", json!("-bc")),
        ("/receipt/source/scope", json!("X".repeat(49))),
        ("/receipt/source/features", json!(["wide", "wide"])),
        (
            "/grant/source/deviations",
            json!((0..13).map(|n| n.to_string()).collect::<Vec<_>>()),
        ),
        ("/receipt/sha256", json!("A".repeat(64))),
        ("/receipt/outcome", json!("")),
        ("/grant/from", json!(30)),
        ("/grant/until", json!(0)),
    ] {
        let mut altered = wire.clone();
        *altered.pointer_mut(path).unwrap() = value;
        let invalid = serde_json::from_value(altered).unwrap();
        assert!(check(&invalid).is_err(), "{path}");
        assert!(evaluate(&invalid).is_err());
    }
    wire["receipt"]["length"] = json!(4294967296u64);
    assert!(serde_json::from_value::<Input>(wire).is_err());
}

#[test]
fn maximum_rows_and_repeats_remain_bounded() {
    let unique = (0..96)
        .map(|i| format!("LANE lane-{i} open 1\n"))
        .collect::<String>();
    let report = result(
        &file(Profile::Ribbon, format!("{HEADER}{unique}SEAL 96\n")),
        Clear,
    );
    assert_eq!(
        report
            .findings
            .iter()
            .filter(|f| f.id.starts_with("reader-row-"))
            .count(),
        96
    );
    let repeated = "LANE one open 1\n".repeat(97);
    let report = result(&file(Profile::Ribbon, format!("{HEADER}{repeated}")), Hold);
    assert!(finding(&report, "reader-row-one", Hold).contains("Line 98"));
    assert!(serde_json::to_vec(&report).unwrap().len() < 1_048_576);
}

fn metric<'a>(report: &'a Assessment, label: &str) -> &'a str {
    &report
        .metrics
        .iter()
        .find(|m| m.label == label)
        .unwrap()
        .value
}

#[test]
fn another_dialects_header_ends_attribution_in_both_directions() {
    let prism = CARDS.replace("bay7", "bay8");
    let ribbon = HEADER.replace("bay7", "bay8");
    for (profile, header, second, late, end) in [
        (
            Profile::Ribbon,
            HEADER,
            prism.as_str(),
            "LANE late open 1",
            "SEAL 2",
        ),
        (
            Profile::Prism,
            CARDS,
            ribbon.as_str(),
            r#"{"lane":"late","gate":"on","octets":1}"#,
            r#"{"end":2}"#,
        ),
    ] {
        let mut input = file(profile, format!("{header}{second}{late}\n{end}"));
        for omit_binding in [false, true] {
            if omit_binding {
                let receipt = input.receipt.as_mut().unwrap();
                receipt.length = None;
                receipt.sha256 = None;
            }
            let report = result(&input, Hold);
            finding(
                &report,
                "reader-bytes",
                if omit_binding { Hold } else { Clear },
            );
            finding(&report, "reader-header", Clear);
            finding(&report, "reader-frame", Hold);
            finding(&report, "reader-population", Hold);
            assert!(finding(&report, "reader-reject-2", Hold).contains("Another header"));
            finding(&report, "reader-reject-3", Hold);
            finding(&report, "reader-reject-4", Hold);
            no_rows(&report);
            assert_eq!(metric(&report, "Rejected lines"), "3");
            assert_eq!(metric(&report, "Scoped lane total"), "Unavailable");
        }
    }
}

#[test]
fn a_second_header_preserves_only_rows_before_it_even_when_fields_reorder() {
    let reordered = r#"  {"scope":"c2", "revision":"cut8", "target":"bay8", "schema":"prism-5", "context":"north"}  "#;
    let payload = format!("{HEADER}LANE early open 8\n{reordered}\nLANE late shut 3\nSEAL 3\n")
        .replace('\n', "\r\n");
    let report = result(&file(Profile::Ribbon, payload), Hold);
    finding(&report, "reader-row-early", Clear);
    finding(&report, "reader-frame", Hold);
    finding(&report, "reader-reject-3", Hold);
    assert!(!report.findings.iter().any(|f| f.id == "reader-row-late"));
    assert_eq!(metric(&report, "Valid native rows"), "1");
    assert_eq!(metric(&report, "Distinct lane IDs"), "1");
    assert_eq!(metric(&report, "Scoped lane total"), "Unavailable");
}

#[test]
fn embedded_or_incomplete_foreign_headers_cannot_end_a_frame() {
    let prism = CARDS.trim_end();
    let ribbon = HEADER.trim_end();
    for (profile, header, row, end, fragments) in [
        (
            Profile::Ribbon,
            HEADER,
            "LANE ja4 open 1\n",
            "SEAL 2",
            [
                format!("annotation {prism}"),
                format!("{prism} trailing"),
                format!("{{\"note\":{prism}}}"),
                r#"{"schema":"prism-5","target":"bay8","scope":"c2"}"#.to_owned(),
            ],
        ),
        (
            Profile::Prism,
            CARDS,
            CARD,
            r#"{"end":2}"#,
            [
                format!("annotation {ribbon}"),
                format!("{ribbon} trailing"),
                format!("{{\"note\":\"{ribbon}\"}}"),
                "RIBBON 3 bay8 north".to_owned(),
            ],
        ),
    ] {
        for fragment in fragments {
            let report = result(
                &file(profile, format!("{header}{fragment}\n{row}{end}")),
                Hold,
            );
            let detail = finding(&report, "reader-reject-2", Hold);
            assert!(!detail.contains("Another header"));
            finding(&report, "reader-row-ja4", Clear);
            finding(&report, "reader-frame", Clear);
            assert_eq!(metric(&report, "Rejected lines"), "1");
            assert_eq!(metric(&report, "Scoped lane total"), "Unavailable");
        }
    }
}

#[test]
fn unavailable_interpretation_cannot_look_like_an_empty_read() {
    let mut incomplete = example("ribbon-table").unwrap();
    incomplete.receipt.as_mut().unwrap().source = None;
    let mut mismatch = example("prism-version").unwrap();
    mismatch.receipt.as_mut().unwrap().length = Some(1);
    for (input, expected, reason) in [
        (example("prism-version").unwrap(), Hold, "unsupported"),
        (incomplete, Hold, "lacks a complete source profile"),
        (
            file(Profile::Ribbon, CARDS.to_string()),
            Hold,
            "unrecognized",
        ),
        (
            file(Profile::Prism, HEADER.to_string()),
            Hold,
            "unrecognized",
        ),
        (
            file(Profile::Ribbon, String::new()),
            Hold,
            "header is missing",
        ),
        (mismatch, Block, "unsupported"),
    ] {
        let report = result(&input, expected);
        assert!(report.summary.split('.').next().unwrap().contains(reason));
        assert!(!report.summary.contains("0 valid") && !report.summary.contains("0 distinct"));
        // An independent byte contradiction blocks the scoped review even
        // though no native row population could be checked.
        assert!(finding(&report, "reader-scoped-total", expected).contains("unavailable"));
        assert!(finding(&report, "reader-population", Hold).contains("unavailable"));
        no_rows(&report);
        assert_eq!(
            metric(&report, "Payload bytes"),
            input.payload.len().to_string()
        );
        for label in [
            "Valid native rows",
            "Distinct lane IDs",
            "Rejected lines",
            "Repeated lane IDs",
            "Conflicting lane IDs",
            "Scoped lane total",
        ] {
            assert_eq!(metric(&report, label), "Unavailable", "{label}");
        }
        if expected == Block {
            finding(&report, "reader-bytes", Block);
            assert!(report.summary.contains("conflicts"));
        }
    }
}

#[test]
fn a_computed_preview_count_and_an_accepted_scoped_total_are_separate() {
    for (slug, expected, parsed, accepted) in [
        ("ribbon-empty", Clear, "0", "0"),
        ("prism-counters", Clear, "2", "2"),
        ("prism-cut", Hold, "1", "Unavailable"),
        ("prism-embedded", Hold, "0", "Unavailable"),
        ("ribbon-target", Block, "1", "Unavailable"),
        ("ribbon-conflict", Block, "2", "Unavailable"),
    ] {
        let report = result(&example(slug).unwrap(), expected);
        assert_eq!(metric(&report, "Distinct lane IDs"), parsed);
        assert_eq!(metric(&report, "Scoped lane total"), accepted);
    }
}

#[test]
fn every_population_verdict_has_both_the_file_and_declaration() {
    for (slug, _) in EXAMPLES {
        let report = evaluate(&example(slug).unwrap()).unwrap();
        let f = report
            .findings
            .iter()
            .find(|f| f.id == "reader-scoped-total")
            .unwrap();
        assert_eq!(f.decision, report.decision);
        for path in ["/input/payload", "/input"] {
            assert!(
                f.witnesses.iter().any(|p| p == path),
                "{slug} missing {path}"
            );
        }
        let population = report
            .findings
            .iter()
            .find(|item| item.id == "reader-population")
            .unwrap();
        assert_eq!(population.witnesses, ["/input/payload", "/input"]);
        let expected = match *slug {
            "ribbon-table" | "prism-counters" | "ribbon-empty" | "ribbon-expired"
            | "ribbon-target" => Clear,
            "prism-cut" | "prism-embedded" | "prism-version" => Hold,
            "ribbon-conflict" => Block,
            _ => panic!("No file decision for {slug}"),
        };
        assert_eq!(population.decision, expected, "{slug}");
    }
}

#[test]
fn complete_rows_never_override_scope_completion_or_byte_checks() {
    for slug in ["ribbon-table", "prism-counters", "ribbon-empty"] {
        let input = example(slug).unwrap();
        let original = result(&input, Clear);
        let detail = finding(&original, "reader-population", Clear);
        assert!(detail.contains("file rows and framing only"));
        assert!(!detail.contains("scoped"));
        for (path, value, gate, expected) in [
            ("/review_tick", json!(30), "reader-scope", Block),
            ("/receipt/tick", json!(29), "reader-scope", Block),
            ("/grant", Value::Null, "reader-scope", Hold),
            ("/receipt/outcome", json!("partial"), "reader-outcome", Hold),
            (
                "/receipt/sha256",
                json!("0".repeat(64)),
                "reader-bytes",
                Block,
            ),
            ("/receipt/length", Value::Null, "reader-bytes", Hold),
        ] {
            let mut raw = serde_json::to_value(&input).unwrap();
            *raw.pointer_mut(path).unwrap() = value;
            let report = result(&serde_json::from_value(raw).unwrap(), expected);
            finding(&report, gate, expected);
            assert_eq!(finding(&report, "reader-population", Clear), detail);
            assert!(finding(&report, "reader-scoped-total", expected).contains("unavailable"));
        }
    }
}

#[test]
fn broken_frames_cannot_prove_a_count_conflict_or_an_empty_file() {
    for (profile, header, row, end) in [
        (Profile::Ribbon, HEADER, "LANE ja4 open 1\n", "SEAL 1"),
        (Profile::Prism, CARDS, CARD, r#"{"end":1}"#),
    ] {
        let zero = end.replace('1', "0");
        for separator in ["\n", "\r\n"] {
            let empty = format!("{header}\n{zero}").replace('\n', separator);
            let report = result(&file(profile, empty), Hold);
            assert!(finding(&report, "reader-reject-2", Hold).contains("blank line"));
            finding(&report, "reader-frame", Hold);
            finding(&report, "reader-population", Hold);
            assert_eq!(metric(&report, "Valid native rows"), "0");
            for body in [
                format!("\n{row}{end}"),
                format!(" \t\n{row}{zero}"),
                format!("broken\n{row}{end}"),
                format!("{row}{zero}\n\n"),
            ] {
                let payload = format!("{header}{body}").replace('\n', separator);
                let start = payload.find(row.trim_end()).unwrap();
                let report = result(&file(profile, payload), Hold);
                finding(&report, "reader-frame", Hold);
                finding(&report, "reader-population", Hold);
                assert_eq!(metric(&report, "Rejected lines"), "1");
                assert_eq!(metric(&report, "Valid native rows"), "1");
                let observed = finding(&report, "reader-row-ja4", Clear);
                assert!(observed.contains(&format!("[{start},{})", start + row.trim_end().len())));
            }
        }
    }
    // Broken framing does not erase an independent lane contradiction.
    let input = file(
        Profile::Ribbon,
        format!("{HEADER}\nLANE x open 1\nLANE x shut 1\nSEAL 0"),
    );
    let report = result(&input, Block);
    finding(&report, "reader-frame", Hold);
    finding(&report, "reader-row-x", Block);
    finding(&report, "reader-population", Block);
}
