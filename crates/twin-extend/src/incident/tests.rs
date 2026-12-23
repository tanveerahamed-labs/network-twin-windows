use super::*;
use crate::{Finding, Mode, Product, Reading};
use serde_json::{Value, json};

const GROUP: &str = "incident.group.morning-application";
const SEPARATE: &str = "incident.separate.morning-application";
const UNCERTAIN: &str = "incident.uncertain.morning-application";

fn base() -> Input {
    example("shared-window").expect("valid joint example")
}

fn review(input: &Input) -> Result<Reading> {
    let raw = crate::encode("incident", input)?;
    read(&raw)
}

fn read(raw: &[u8]) -> Result<Reading> {
    let request = crate::request(raw, Mode::Inspect, &[])?;
    let Product::Review(reading) = crate::unpack(&crate::receive(&request)?)? else {
        anyhow::bail!("Expected a review")
    };
    reading.validate(raw)?;
    Ok(*reading)
}

fn has(report: &Assessment, id: &str) -> bool {
    report.findings.iter().any(|f| f.id == id)
}

fn finding<'a>(report: &'a Assessment, id: &str) -> &'a Finding {
    report
        .findings
        .iter()
        .find(|f| f.id == id)
        .unwrap_or_else(|| panic!("Missing finding {id}"))
}

fn metric<'a>(report: &'a Assessment, label: &str) -> &'a str {
    &report
        .metrics
        .iter()
        .find(|m| m.label == label)
        .unwrap_or_else(|| panic!("Missing metric {label}"))
        .value
}

fn failure(input: &mut Input) -> &mut journey::Observation {
    input
        .journey
        .observations
        .iter_mut()
        .find(|r| r.id == "morning-application")
        .expect("morning observation")
}

fn no_link(report: &Assessment) {
    assert!(
        !report
            .findings
            .iter()
            .any(|f| f.id.starts_with("incident.group."))
    );
    for label in [
        "Linked client observations",
        "Linked down readings",
        "Linked external alarms",
    ] {
        assert_eq!(metric(report, label), "0");
    }
}

#[test]
fn examples_preserve_every_source_finding_and_its_witnesses() -> Result<()> {
    for &(slug, _) in EXAMPLES {
        let input = example(slug)?;
        let actual = review(&input)?;
        assert_eq!(actual, review(&input)?);
        let report = &actual.assessment;
        let journey = journey::evaluate(&input.journey)?;
        let stream = stream::evaluate(&input.stream)?;
        assert_eq!(report.decision, journey.decision);
        assert!(report.summary.contains(&journey.summary));
        assert!(report.summary.contains(&stream.summary));
        for (field, source) in [("journey", journey), ("stream", stream)] {
            for mut original in source.findings {
                for p in &mut original.witnesses {
                    *p = p.replacen("/input", &format!("/input/{field}"), 1);
                }
                assert_eq!(finding(report, &original.id), &original);
            }
        }
        if slug == "shared-window" {
            assert!(has(report, GROUP));
        } else {
            no_link(report);
            assert_eq!(has(report, SEPARATE), slug != "client-clear");
        }
    }
    assert!(example("unknown").is_err());
    Ok(())
}

#[test]
fn later_health_monitor_missing_sample_and_alarm_origins_stay_visible() -> Result<()> {
    let input = base();
    let report = review(&input)?.assessment;
    assert_eq!(report.decision, Decision::Block);
    assert!(report.summary.contains("Later pass retry"));
    assert!(report.summary.contains("Check monitor passed"));
    assert!(report.summary.contains("Fresh up"));
    for (id, grade) in [
        ("journey-attempt-morning", Decision::Block),
        ("journey-attempt-monitor", Decision::Clear),
        ("journey-attempt-retry", Decision::Clear),
        ("stream.failure", Decision::Block),
        ("stream.sample_gap", Decision::Hold),
        ("stream.heartbeat_gap", Decision::Hold),
        ("stream.current", Decision::Clear),
    ] {
        assert_eq!(finding(&report, id).decision, grade);
    }
    assert_eq!(metric(&report, "Cause"), "Unknown");
    assert_eq!(metric(&report, "Missing samples"), "1 of 2 due");
    assert_eq!(metric(&report, "Linked down readings"), "1");
    assert_eq!(metric(&report, "Linked external alarms"), "2");
    let group = finding(&report, GROUP);
    assert_eq!(group.decision, Decision::Block);
    for id in ["outage", "external1", "external2", "Cause unknown"] {
        assert!(group.detail.contains(id), "{id}");
    }
    for path in [
        "/input/binding",
        "/input/shared_clock",
        "/input/journey/attempts/0",
        "/input/journey/observations/4",
        "/input/stream/cut",
        "/input/stream/signal",
        "/input/stream/rows/1",
        "/input/stream/alarms/0",
        "/input/stream/alarms/1",
    ] {
        assert!(group.witnesses.iter().any(|p| p == path), "{path}");
    }
    Ok(())
}

#[test]
fn every_signal_key_and_both_observer_roles_are_required() -> Result<()> {
    for field in [
        "tenant",
        "source",
        "scope",
        "observer",
        "subscription",
        "generation",
        "path",
        "filter",
        "service",
        "identity",
        "dependency",
    ] {
        for parent in [
            "binding/signal",
            "stream/rows/1/signal",
            "stream/alarms/0/signal",
        ] {
            let mut value = serde_json::to_value(base())?;
            *value.pointer_mut(&format!("/{parent}/{field}")).unwrap() = if field == "generation" {
                json!(2)
            } else {
                json!("other")
            };
            let report = evaluate(&serde_json::from_value(value)?)?;
            assert_eq!(report.decision, Decision::Block);
            if parent == "stream/alarms/0/signal" {
                let group = finding(&report, GROUP);
                assert!(!group.detail.contains("external1"));
                assert!(group.detail.contains("external2"));
                assert_eq!(metric(&report, "Linked external alarms"), "1");
            } else {
                no_link(&report);
            }
        }
    }
    for path in [
        "/binding/scope/realm",
        "/binding/scope/subject",
        "/binding/scope/service",
        "/binding/scope/vantage",
        "/binding/observer",
        "/journey/observations/4/observer",
        "/journey/observations/4/resource",
    ] {
        let mut value = serde_json::to_value(base())?;
        *value.pointer_mut(path).unwrap() = json!("another");
        let report = evaluate(&serde_json::from_value(value)?)?;
        assert_eq!(report.decision, Decision::Block);
        no_link(&report);
    }
    let mut input = base();
    failure(&mut input).resource = None;
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Block);
    no_link(&report);
    Ok(())
}

#[test]
fn no_scope_or_permission_is_never_a_wildcard() -> Result<()> {
    for clock in [None, Some(false)] {
        let mut input = base();
        input.shared_clock = clock;
        let report = review(&input)?.assessment;
        no_link(&report);
        assert_eq!(report.decision, Decision::Block);
    }
    let mut wire: Value = serde_json::from_slice(&crate::encode("incident", base())?)?;
    let object = wire["input"].as_object_mut().unwrap();
    object.remove("binding");
    object.remove("shared_clock");
    let report = read(&serde_json::to_vec(&wire)?)?.assessment;
    no_link(&report);
    assert!(has(&report, SEPARATE));
    for field in ["scope", "observer", "from_us", "until_us"] {
        let mut raw = serde_json::to_value(base())?;
        raw["journey"]["observations"][4][field] = Value::Null;
        let report = evaluate(&serde_json::from_value(raw)?)?;
        no_link(&report);
        assert_eq!(report.decision, Decision::Hold);
        assert!(!has(&report, SEPARATE));
    }
    let mut input = base();
    failure(&mut input).stage = journey::Stage::Unsupported;
    let report = evaluate(&input)?;
    no_link(&report);
    assert_eq!(report.decision, Decision::Hold);
    Ok(())
}

#[test]
fn monitor_or_alarm_alone_never_substitutes_for_a_failed_client() -> Result<()> {
    let mut monitor = base();
    monitor.journey.attempts[0].kind = journey::Kind::Synthetic;
    let report = evaluate(&monitor)?;
    no_link(&report);
    assert_eq!(report.decision, Decision::Clear);
    assert_eq!(metric(&report, "Signal decision"), "Block");
    monitor.journey.attempts[2].kind = journey::Kind::Synthetic;
    let report = evaluate(&monitor)?;
    no_link(&report);
    assert_eq!(report.decision, Decision::Hold);
    assert!(has(&report, "journey-no-client"));

    let mut alarms = base();
    alarms.stream.rows.clear();
    let report = evaluate(&alarms)?;
    no_link(&report);
    assert_eq!(report.decision, Decision::Block);
    assert_eq!(metric(&report, "Signal decision"), "Hold");
    assert!(has(&report, "stream.alarm_group"));
    Ok(())
}

#[test]
fn event_and_knowledge_are_both_required_for_down_and_alarm_membership() -> Result<()> {
    let early = evaluate(&example("earlier-cut")?)?;
    no_link(&early);
    assert_eq!(early.decision, Decision::Block);
    assert!(!has(&early, "stream.failure"));
    let later = evaluate(&base())?;
    assert!(
        finding(&later, "stream.earlier")
            .detail
            .contains("No observed down readings")
    );
    for (event, known, count) in [(10, 12, "0"), (11, 12, "1"), (12, 12, "1"), (12, 13, "2")] {
        let mut input = base();
        input.stream.cut = stream::Cut { event, known };
        let report = evaluate(&input)?;
        let group = finding(&report, GROUP);
        assert_eq!(metric(&report, "Linked external alarms"), count);
        assert_eq!(group.detail.contains("external1"), count != "0");
        assert_eq!(group.detail.contains("external2"), count == "2");
        assert_eq!(has(&report, "stream.alarm_group"), count == "2");
    }
    let mut changed = base();
    let mut late = changed.stream.rows[1].clone();
    late.known = 25;
    late.state = Some(stream::State::Up);
    changed.stream.rows.push(late);
    let mut alarm = changed.stream.alarms[1].clone();
    alarm.known = 25;
    alarm.start = 9;
    changed.stream.alarms.push(alarm);
    assert_eq!(evaluate(&changed)?, later);
    changed.stream.cut.known = 25;
    let disputed = evaluate(&changed)?;
    no_link(&disputed);
    assert!(has(&disputed, "stream.conflict"));
    assert!(!has(&disputed, "stream.alarm_group"));
    assert_eq!(disputed.decision, Decision::Block);
    Ok(())
}

#[test]
fn deduplication_keeps_raw_receipts_and_disputed_counters_keep_agreed_state() -> Result<()> {
    let mut input = base();
    let mut row = input.stream.rows[1].clone();
    row.known = 13;
    input.stream.rows.push(row.clone());
    row.id = "same-slot".into();
    input.stream.rows.push(row);
    let mut alarm = input.stream.alarms[0].clone();
    alarm.known += 2;
    input.stream.alarms.push(alarm);
    let report = review(&input)?.assessment;
    assert_eq!(metric(&report, "Linked down readings"), "1");
    assert_eq!(metric(&report, "Linked external alarms"), "2");
    assert!(has(&report, "stream.duplicate"));
    assert!(
        report
            .summary
            .contains("Measured zeros in the admitted readings total 1.")
    );
    assert_eq!(
        finding(&report, GROUP).detail.matches("external1").count(),
        1
    );
    assert!(
        finding(&report, "stream.playback")
            .detail
            .contains("same-slot")
    );
    assert_eq!(
        finding(&report, "stream.alarms")
            .detail
            .matches("external1")
            .count(),
        2
    );
    assert!(
        finding(&report, "stream.duplicate")
            .witnesses
            .iter()
            .any(|p| p == "/input/stream/alarms/2")
    );

    let mut counter = base();
    let mut conflict = counter.stream.rows[1].clone();
    conflict.counter = Some(999);
    counter.stream.rows.push(conflict);
    let report = evaluate(&counter)?;
    assert!(has(&report, "stream.conflict"));
    assert!(
        report
            .summary
            .contains("Measured zeros in the admitted readings total 0.")
    );
    assert_eq!(metric(&report, "Linked down readings"), "1");

    let mut slot = base();
    let mut contrary = slot.stream.rows[1].clone();
    contrary.id = "contrary".into();
    contrary.state = Some(stream::State::Up);
    slot.stream.rows.push(contrary);
    let report = evaluate(&slot)?;
    assert!(has(&report, "stream.conflict"));
    no_link(&report);
    Ok(())
}

#[test]
fn stage_boundary_and_alarm_core_must_cover_every_possible_instant() -> Result<()> {
    let boundary = evaluate(&example("no-overlap")?)?;
    no_link(&boundary);
    assert!(
        finding(&boundary, SEPARATE)
            .detail
            .contains("No admitted down reading overlaps")
    );
    let mut input = base();
    input.stream.rows[1].uncertainty = None;
    let report = evaluate(&input)?;
    assert!(has(&report, "stream.clock"));
    no_link(&report);
    input.stream.rows[1].uncertainty = Some(1);
    failure(&mut input).from_us = Some(9_000_000);
    failure(&mut input).until_us = Some(11_000_000);
    let report = evaluate(&input)?;
    assert!(finding(&report, SEPARATE).detail.contains("uncertainty"));
    no_link(&report);
    failure(&mut input).until_us = Some(11_000_001);
    let report = evaluate(&input)?;
    let group = finding(&report, GROUP);
    assert!(group.detail.contains("external1"));
    assert!(!group.detail.contains("external2"));
    assert_eq!(metric(&report, "Linked external alarms"), "1");
    input.stream.alarms[0].uncertainty = Some(1);
    let report = evaluate(&input)?;
    assert!(has(&report, GROUP));
    assert_eq!(metric(&report, "Linked external alarms"), "0");
    Ok(())
}

#[test]
fn overlapping_chains_do_not_merge_different_down_instants() -> Result<()> {
    let mut input = base();
    failure(&mut input).until_us = Some(11_500_000);
    let mut other = input.stream.rows[1].clone();
    other.id = "second".into();
    other.seq = None;
    other.event = 11;
    input.stream.rows.push(other);
    input.stream.alarms[0].end = 10;
    input.stream.alarms[1].end = 11;
    let mut tail = input.stream.alarms[1].clone();
    tail.start = 11;
    tail.end = 12;
    tail.id = "external3".into();
    input.stream.alarms.push(tail);
    let report = evaluate(&input)?;
    assert!(has(&report, "stream.alarm_group"));
    assert!(has(&report, "stream.alarm_group.2"));
    let detail = &finding(&report, GROUP).detail;
    let readings: Vec<_> = detail
        .lines()
        .filter(|line| line.starts_with("Down reading "))
        .collect();
    assert_eq!(readings.len(), 2);
    assert!(readings[0].contains("external1") && readings[0].contains("external2"));
    assert!(!readings[0].contains("external3"));
    assert!(readings[1].contains("external2") && readings[1].contains("external3"));
    assert!(!readings[1].contains("external1"));
    for (id, suffix) in [
        ("external1", "numbers 1."),
        ("external2", "numbers 1, 2."),
        ("external3", "numbers 2."),
    ] {
        assert!(
            detail
                .lines()
                .any(|s| s.contains(id) && s.ends_with(suffix))
        );
    }
    input.stream.rows.reverse();
    input.stream.alarms.reverse();
    input.journey.observations.reverse();
    input.journey.attempts.reverse();
    assert_eq!(&finding(&evaluate(&input)?, GROUP).detail, detail);
    Ok(())
}

#[test]
fn maximum_seconds_convert_exactly_and_one_alarm_can_cover_a_reading() -> Result<()> {
    let mut input = base();
    let instant = u64::from(u32::MAX) * 1_000_000;
    input.journey.attempts[0].from_us = instant;
    input.journey.attempts[0].until_us = instant + 1;
    failure(&mut input).from_us = Some(instant);
    failure(&mut input).until_us = Some(instant + 1);
    input.stream.start = u32::MAX - 10;
    input.stream.stop = u32::MAX;
    input.stream.cut = stream::Cut {
        event: u32::MAX,
        known: u32::MAX,
    };
    input.stream.earlier.clear();
    let mut row = input.stream.rows[1].clone();
    row.event = u32::MAX;
    row.known = u32::MAX;
    row.id = "測定値 🔻".into();
    input.stream.rows = vec![row];
    let mut alarm = input.stream.alarms[0].clone();
    alarm.start = u32::MAX;
    alarm.end = u32::MAX;
    alarm.known = u32::MAX;
    alarm.id = "一次通知".into();
    input.stream.alarms = vec![alarm];
    let report = review(&input)?.assessment;
    assert_eq!(metric(&report, "Alarm groups"), "0");
    assert_eq!(metric(&report, "Linked external alarms"), "1");
    assert!(finding(&report, GROUP).detail.contains("測定値 🔻"));
    assert!(finding(&report, GROUP).detail.contains("一次通知"));
    Ok(())
}

fn largest_case() -> Input {
    let mut input = base();
    let attempt = input.journey.attempts[0].clone();
    let observation = failure(&mut input).clone();
    let packet = input.journey.packets[0].clone();
    input.journey.attempts = (0..8)
        .map(|n| journey::Attempt {
            id: format!("{n:02}{}", "a".repeat(46)),
            access: journey::Access::Wired,
            ..attempt.clone()
        })
        .collect();
    input.journey.observations = (0..64)
        .map(|n| journey::Observation {
            id: format!("{n:02}{}", "b".repeat(46)),
            attempt: input.journey.attempts[n % 8].id.clone(),
            ..observation.clone()
        })
        .collect();
    input.journey.packets = (0..16)
        .map(|n| journey::Packet {
            id: format!("{n:02}{}", "p".repeat(46)),
            attempt: input.journey.attempts[n % 8].id.clone(),
            ..packet.clone()
        })
        .collect();
    let down = input.stream.rows[1].clone();
    let alarm = input.stream.alarms[0].clone();
    input.stream.rows = (0..24)
        .map(|n| stream::Row {
            id: format!("{n:02}{}", "\"".repeat(62)),
            kind: stream::Kind::Snapshot,
            seq: None,
            ..down.clone()
        })
        .collect();
    input.stream.alarms = (0..12)
        .map(|n| stream::Alarm {
            id: format!("{n:02}{}", "\\".repeat(62)),
            ..alarm.clone()
        })
        .collect();
    input
}

#[test]
fn maximum_joint_fanout_fits_and_one_extra_receipt_is_rejected() -> Result<()> {
    let input = largest_case();
    let reading = review(&input)?;
    let report = &reading.assessment;
    assert_eq!(metric(report, "Linked client observations"), "64");
    assert_eq!(metric(report, "Linked down readings"), "24");
    assert_eq!(metric(report, "Linked external alarms"), "12");
    assert!(report.metrics.len() <= 20 && report.findings.len() <= 512);
    for f in &report.findings {
        assert!(f.detail.len() <= 16_384);
        assert!((1..=64).contains(&f.witnesses.len()));
    }
    let report = reading.report(&"a".repeat(64))?;
    assert!(serde_json::to_vec(&report)?.len() <= crate::MAX_OUTPUT);
    for key in ["attempts", "observations", "packets", "rows", "alarms"] {
        let mut wire = serde_json::to_value(&input)?;
        let branch = if matches!(key, "rows" | "alarms") {
            "stream"
        } else {
            "journey"
        };
        let records = wire[branch][key].as_array_mut().unwrap();
        let mut extra = records[0].clone();
        extra["id"] = json!("extra");
        records.push(extra);
        assert!(evaluate(&serde_json::from_value(wire)?).is_err(), "{key}");
    }
    Ok(())
}

#[test]
fn invalid_or_unexpected_binding_fields_fail_before_joining() -> Result<()> {
    for (path, value) in [
        ("/binding/scope/subject", json!("invalid subject")),
        ("/binding/observer", json!("bad observer")),
        ("/binding/signal/identity", json!("")),
        ("/stream/rows/1/id", json!("red\u{202e}blue")),
        ("/stream/rows/1/id", json!("界".repeat(22))),
        ("/shared_clock", json!("true")),
        ("/binding", json!([])),
    ] {
        let mut wire: Value = serde_json::from_slice(&crate::encode("incident", base())?)?;
        *wire["input"].pointer_mut(path).unwrap() = value;
        assert!(read(&serde_json::to_vec(&wire)?).is_err(), "{path}");
    }
    let mut wire: Value = serde_json::from_slice(&crate::encode("incident", base())?)?;
    wire["input"]["binding"]["override"] = json!(true);
    assert!(read(&serde_json::to_vec(&wire)?).is_err());
    Ok(())
}

#[test]
fn proven_and_uncertain_readings_keep_separate_witnesses_and_counts() -> Result<()> {
    let mut input = base();
    input.stream.sequenced = false;
    input.stream.rows[1].seq = None;
    let mut edge = input.stream.rows[1].clone();
    edge.id = "edge-down".into();
    edge.uncertainty = Some(1);
    edge.counter = None;
    let edge_path = format!("/input/stream/rows/{}", input.stream.rows.len());
    input.stream.rows.push(edge);

    let report = review(&input)?.assessment;
    assert_eq!(report.decision, Decision::Block);
    assert_eq!(metric(&report, "Signal decision"), "Block");
    assert_eq!(metric(&report, "Down readings"), "2");
    assert_eq!(metric(&report, "Linked client observations"), "1");
    assert_eq!(metric(&report, "Linked down readings"), "1");
    assert_eq!(metric(&report, "Linked external alarms"), "2");
    assert_eq!(metric(&report, "Missing samples"), "1 of 2 due");
    assert!(
        report
            .summary
            .contains("Measured zeros in the admitted readings total 1.")
    );
    assert_eq!(report.metrics.len(), 20);
    assert!(!has(&report, SEPARATE));

    let group = finding(&report, GROUP);
    let hold = finding(&report, UNCERTAIN);
    assert_eq!(group.decision, Decision::Block);
    assert_eq!(hold.decision, Decision::Hold);
    assert!(group.detail.contains("outage"));
    assert!(!group.detail.contains("edge-down"));
    assert!(hold.detail.contains("edge-down"));
    assert!(hold.detail.contains("[9, 11] s"));
    assert!(!hold.detail.contains("outage"));
    assert!(group.witnesses.iter().any(|p| p == "/input/stream/rows/1"));
    assert!(!group.witnesses.contains(&edge_path));
    assert!(hold.witnesses.contains(&edge_path));
    assert!(!hold.witnesses.iter().any(|p| p == "/input/stream/rows/1"));
    assert!(
        !hold
            .witnesses
            .iter()
            .any(|p| p.starts_with("/input/stream/alarms"))
    );
    for path in [
        "/input/journey/observations/4",
        "/input/journey/attempts/0",
        "/input/binding",
        "/input/shared_clock",
        "/input/stream/cut",
    ] {
        assert!(hold.witnesses.iter().any(|p| p == path), "{path}");
    }
    input.stream.rows.remove(1);
    let only_uncertain = review(&input)?.assessment;
    no_link(&only_uncertain);
    assert!(has(&only_uncertain, UNCERTAIN));
    assert!(has(&only_uncertain, SEPARATE));
    assert_eq!(only_uncertain.decision, Decision::Block);
    Ok(())
}

#[test]
fn maximum_mixed_fanout_preserves_all_uncertain_comparisons() -> Result<()> {
    let mut input = largest_case();
    for row in input.stream.rows.iter_mut().take(12) {
        row.uncertainty = Some(1);
    }
    let reading = review(&input)?;
    let report = &reading.assessment;
    assert_eq!(metric(report, "Linked client observations"), "64");
    assert_eq!(metric(report, "Linked down readings"), "12");
    assert_eq!(metric(report, "Linked external alarms"), "12");
    for prefix in ["incident.group.", "incident.uncertain."] {
        let items = report.findings.iter().filter(|f| f.id.starts_with(prefix));
        assert_eq!(items.count(), 64);
    }
    assert!(serde_json::to_vec(&reading.report(&"a".repeat(64))?)?.len() <= crate::MAX_OUTPUT);
    Ok(())
}

#[test]
fn a_vantage_mismatch_is_named_even_when_both_signals_are_visible() -> Result<()> {
    let r = evaluate(&example("wrong-scope")?)?;
    assert_eq!(r.decision, Decision::Block);
    assert!(
        r.findings
            .iter()
            .any(|f| f.id.starts_with("incident.separate.") && f.detail.contains("vantage"))
    );
    Ok(())
}

const RECEIPT_BOUND: &str = "/input/stream/receipt_error_seconds";

fn check_bound(item: &Finding, supplied: bool) {
    assert_eq!(
        item.witnesses
            .iter()
            .filter(|p| *p == RECEIPT_BOUND)
            .count(),
        if supplied { 1 } else { 0 },
        "{}",
        item.id
    );
}

#[test]
fn incident_receipts_settle_at_their_own_upper_bounds() -> Result<()> {
    let mut input = base();
    input.stream.receipt_error_seconds = Some(1);
    input.stream.cut = stream::Cut {
        event: 12,
        known: 12,
    };
    let early = review(&input)?.assessment;
    assert_eq!(early.decision, Decision::Block);
    no_link(&early);
    assert!(!has(&early, UNCERTAIN));
    assert!(has(&early, "stream.clock"));
    check_bound(finding(&early, SEPARATE), true);

    input.stream.cut.known = 13;
    let report = review(&input)?.assessment;
    let group = finding(&report, GROUP);
    check_bound(group, true);
    assert_eq!(metric(&report, "Linked down readings"), "1");
    assert_eq!(metric(&report, "Linked external alarms"), "1");
    assert!(
        group
            .detail
            .contains("[10, 10] s inclusive, receipt 12 ± 1 s (latest 13 s).")
    );
    assert!(
        group
            .detail
            .contains("\"external1\" · receipt 12 ± 1 s (latest 13 s).")
    );
    assert!(!group.detail.contains("known at 12 s."));
    assert!(!group.detail.contains("external2"));
    assert!(group.witnesses.iter().any(|p| p == "/input/stream/rows/1"));
    assert!(
        group
            .witnesses
            .iter()
            .any(|p| p == "/input/stream/alarms/0")
    );
    assert!(
        !group
            .witnesses
            .iter()
            .any(|p| p == "/input/stream/alarms/1")
    );

    input.stream.cut.known = 14;
    let both = review(&input)?.assessment;
    let detail = &finding(&both, GROUP).detail;
    assert!(detail.contains("\"external2\" · receipt 13 ± 1 s (latest 14 s)."));
    input.stream.alarms.reverse();
    input.stream.rows.reverse();
    let reversed = review(&input)?.assessment;
    assert_eq!(&finding(&reversed, GROUP).detail, detail);
    Ok(())
}

#[test]
fn uncertain_source_timing_survives_shared_and_independent_receipt_clocks() -> Result<()> {
    let mut input = base();
    input.stream.sequenced = false;
    input.stream.receipt_error_seconds = None;
    input.stream.cut = stream::Cut {
        event: 12,
        known: 13,
    };
    let mut down = input.stream.rows[1].clone();
    down.seq = None;
    let edge = stream::Row {
        id: "edge".into(),
        uncertainty: Some(1),
        ..down.clone()
    };
    input.stream.rows = vec![down, edge];
    input.stream.alarms.truncate(1);
    input.stream.alarms[0].uncertainty = Some(1);
    let shared = review(&input)?.assessment;
    let group = finding(&shared, GROUP);
    let hold = finding(&shared, UNCERTAIN);
    check_bound(group, false);
    check_bound(hold, false);
    assert!(
        group
            .detail
            .contains("[10, 10] s inclusive, known at 12 s.")
    );
    assert!(
        group
            .detail
            .contains("\"external1\" · receipt 12 ± 1 s (latest 13 s).")
    );
    assert!(
        hold.detail
            .contains("[9, 11] s inclusive, receipt 12 ± 1 s (latest 13 s).")
    );
    let mut wire: Value = serde_json::from_slice(&crate::encode("incident", &input)?)?;
    wire["input"]["stream"]
        .as_object_mut()
        .unwrap()
        .remove("receipt_error_seconds");
    assert_eq!(read(&serde_json::to_vec(&wire)?)?.assessment, shared);

    input.stream.cut.known = 12;
    let early = review(&input)?.assessment;
    assert!(has(&early, GROUP));
    assert!(!has(&early, UNCERTAIN));
    assert_eq!(metric(&early, "Linked external alarms"), "0");

    for (error, label) in [
        (0, "known at 12 s."),
        (2, "receipt 12 ± 2 s (latest 14 s)."),
    ] {
        input.stream.receipt_error_seconds = Some(error);
        input.stream.cut.known = 12 + error;
        let report = review(&input)?.assessment;
        assert_eq!(metric(&report, "Linked down readings"), "1");
        assert_eq!(metric(&report, "Linked external alarms"), "1");
        let group = finding(&report, GROUP);
        let hold = finding(&report, UNCERTAIN);
        check_bound(group, true);
        check_bound(hold, true);
        assert_eq!(hold.decision, Decision::Hold);
        assert!(
            group
                .detail
                .contains(&format!("[10, 10] s inclusive, {label}"))
        );
        assert!(
            hold.detail
                .contains(&format!("[9, 11] s inclusive, {label}"))
        );
        assert!(!group.detail.contains("\"edge\""));
        assert!(!hold.detail.contains("external1"));
        assert!(!hold.detail.contains("outage"));
        assert!(hold.witnesses.iter().any(|p| p == "/input/stream/rows/1"));
        assert!(!group.witnesses.iter().any(|p| p == "/input/stream/rows/1"));
    }

    // A wider client stage contains both source windows. Shared margins
    // still belong to the individual readings, independent of row order.
    input.stream.receipt_error_seconds = None;
    input.stream.cut.known = 13;
    failure(&mut input).from_us = Some(9_000_000);
    failure(&mut input).until_us = Some(11_000_001);
    let wider = review(&input)?.assessment;
    assert!(!has(&wider, UNCERTAIN));
    let detail = &finding(&wider, GROUP).detail;
    assert!(detail.contains("\"edge\" in [9, 11] s inclusive, receipt 12 ± 1 s (latest 13 s)."));
    assert!(detail.contains("\"outage\" in [10, 10] s inclusive, known at 12 s."));
    input.stream.rows.reverse();
    assert_eq!(&finding(&review(&input)?.assessment, GROUP).detail, detail);
    Ok(())
}

#[test]
fn dense_receipt_labels_fit_at_the_largest_knowledge_cut_without_clipping() -> Result<()> {
    let mut input = largest_case();
    input.stream.cut.known = u32::MAX;
    input.stream.receipt_error_seconds = Some(u32::MAX - 12);
    let reading = review(&input)?;
    let report = &reading.assessment;
    assert_eq!(metric(report, "Linked client observations"), "64");
    assert_eq!(metric(report, "Linked down readings"), "24");
    assert_eq!(metric(report, "Linked external alarms"), "12");
    for f in report
        .findings
        .iter()
        .filter(|f| f.id.starts_with("incident.group."))
    {
        check_bound(f, true);
        assert_eq!(f.witnesses.len(), 44);
        assert!(f.detail.len() <= 16_384);
        assert!(f.detail.contains("Dense alarm set."));
        let label = "receipt 12 ± 4294967283 s (latest 4294967295 s).";
        assert_eq!(f.detail.matches(label).count(), 36);
    }
    assert!(serde_json::to_vec(&reading.report(&"a".repeat(64))?)?.len() <= crate::MAX_OUTPUT);

    input.stream.receipt_error_seconds = Some(u32::MAX - 11);
    let beyond = review(&input)?.assessment;
    no_link(&beyond);
    assert!(has(&beyond, "stream.clock"));
    Ok(())
}
