use super::*;
use crate::{Finding, incident};
use serde_json::{Value, json};

mod clock_edges;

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

// The source reading spans [9, 11]. Each alarm's guaranteed core is
// [9, 11] and its last possible endpoint is 13. Only receipt time varies.
fn bounded(mut input: Input) -> Input {
    input.receipt_error_seconds = None;
    input.sample_period = Some(20);
    input.heartbeat_period = None;
    input.earlier.clear();
    input.cut = Cut {
        event: 13,
        known: 14,
    };
    let mut down = input.rows[1].clone();
    down.kind = Kind::Update;
    down.uncertainty = Some(1);
    down.known = 14;
    input.rows = vec![down];
    for alarm in &mut input.alarms {
        alarm.start = 8;
        alarm.end = 12;
        alarm.known = 14;
        alarm.uncertainty = Some(1);
    }
    input
}

fn study() -> Result<Input> {
    Ok(bounded(example("brief-outage")?))
}

#[test]
fn the_same_nominal_receipt_is_future_then_unsettled_then_admitted() -> Result<()> {
    let mut input = study()?;
    input.cut.known = 13;
    let before = evaluate(&input)?;
    let mut empty = input.clone();
    empty.rows.clear();
    empty.alarms.clear();
    assert_eq!(before, evaluate(&empty)?);
    let first = input.cut;
    input.cut.known = 14;
    let at = evaluate(&input)?;
    assert_eq!(at.decision, Decision::Hold);
    assert_eq!(metric(&at, "Accepted records"), "0");
    assert_eq!(metric(&at, "Measured zeros"), "0");
    assert_eq!(metric(&at, "Current reading"), "Unknown state");
    assert_eq!(metric(&at, "Alarm groups"), "0");
    assert!(!has(&at, "stream.failure"));
    assert!(!has(&at, "stream.alarm_unmatched"));
    assert!(!has(&at, "stream.late"));
    for ledger in ["stream.playback", "stream.alarms"] {
        let line = &finding(&at, ledger).detail;
        assert!(line.contains("known 14 ± 1 s (unsettled at knowledge cut)"));
    }
    let issue = finding(&at, "stream.clock");
    assert_eq!(issue.decision, Decision::Hold);
    for path in ["/input/rows/0", "/input/alarms/0", "/input/alarms/1"] {
        assert!(issue.witnesses.iter().any(|p| p == path));
    }
    input.earlier = vec![input.cut, first];
    input.cut.known = 15;
    let after = evaluate(&input)?;
    assert_eq!(after.decision, Decision::Block);
    assert_eq!(metric(&after, "Down readings"), "1");
    assert_eq!(metric(&after, "Measured zeros"), "1");
    assert_eq!(metric(&after, "Alarm groups"), "1");
    assert!(!has(&after, "stream.clock"));
    assert_eq!(
        finding(&after, "stream.earlier").detail,
        format!("{}\n{}", before.summary, at.summary)
    );
    Ok(())
}

fn inspect_wire(document: &Value) -> Result<crate::Reading> {
    let raw = serde_json::to_vec(document)?;
    let request = crate::request(&raw, crate::Mode::Inspect, &[])?;
    let crate::Product::Review(reading) = crate::unpack(&crate::receive(&request)?)? else {
        anyhow::bail!("Expected a review")
    };
    reading.validate(&raw)?;
    Ok(*reading)
}

#[test]
fn an_independent_clock_is_optional_unsigned_and_visible_in_the_evidence() -> Result<()> {
    let mut wire: Value = serde_json::from_slice(&crate::encode("stream", study()?)?)?;
    let field = "receipt_error_seconds";
    assert_eq!(wire["input"].get(field), Some(&Value::Null));
    let shared = inspect_wire(&wire)?.assessment;
    assert_eq!(shared.decision, Decision::Hold);
    wire["input"].as_object_mut().unwrap().remove(field);
    assert_eq!(inspect_wire(&wire)?.assessment, shared);
    wire["input"][field] = json!(0);
    let exact = inspect_wire(&wire)?.assessment;
    assert_eq!(exact.decision, Decision::Block);
    assert_eq!(metric(&exact, "Alarm groups"), "1");
    assert!(
        finding(&exact, "stream.playback")
            .detail
            .contains("known 14 ± 0 s")
    );
    for id in ["stream.history", "stream.playback", "stream.alarms"] {
        assert!(
            finding(&exact, id)
                .witnesses
                .iter()
                .any(|p| p == "/input/receipt_error_seconds")
        );
    }
    wire["input"][field] = json!(2);
    wire["input"]["cut"]["known"] = json!(15);
    assert_eq!(inspect_wire(&wire)?.assessment.decision, Decision::Hold);
    wire["input"]["cut"]["known"] = json!(16);
    assert_eq!(inspect_wire(&wire)?.assessment.decision, Decision::Block);
    for bad in [
        json!(-1),
        json!(4_294_967_296_u64),
        json!(0.5),
        json!("0"),
        json!(true),
    ] {
        wire["input"][field] = bad;
        assert!(inspect_wire(&wire).is_err());
    }
    Ok(())
}

#[test]
fn exact_receipt_never_supplies_a_source_bound_or_erases_the_event_cut() -> Result<()> {
    let mut input = study()?;
    input.receipt_error_seconds = Some(0);
    input.cut.event = 10;
    let crossing = evaluate(&input)?;
    assert!(has(&crossing, "stream.clock"));
    assert_eq!(metric(&crossing, "Down readings"), "0");
    input.cut.event = 12;
    let waiting = evaluate(&input)?;
    assert_eq!(metric(&waiting, "Down readings"), "1");
    assert_eq!(metric(&waiting, "Alarm groups"), "0");
    input.cut.event = 13;
    input.rows[0].uncertainty = None;
    for a in &mut input.alarms {
        a.uncertainty = None;
    }
    let unknown = evaluate(&input)?;
    assert_eq!(unknown.decision, Decision::Hold);
    assert!(has(&unknown, "stream.clock"));
    assert_eq!(metric(&unknown, "Down readings"), "0");
    assert_eq!(metric(&unknown, "Alarm groups"), "0");
    input.rows[0].uncertainty = Some(1);
    input.rows[0].known = 10;
    assert_eq!(metric(&evaluate(&input)?, "Down readings"), "0");
    Ok(())
}

#[test]
fn a_snapshot_keeps_its_original_freshness_bound_after_receipt_settles() -> Result<()> {
    let mut input = example("measured-zero")?;
    input.sample_period = Some(20);
    input.heartbeat_period = None;
    input.max_age = 3;
    input.rows.truncate(1);
    let snapshot = &mut input.rows[0];
    snapshot.event = 10;
    snapshot.known = 12;
    snapshot.uncertainty = Some(1);
    input.cut = Cut {
        event: 12,
        known: 12,
    };
    let exact = evaluate(&input)?;
    assert_eq!(exact.decision, Decision::Clear);
    input.receipt_error_seconds = None;
    input.cut = Cut {
        event: 11,
        known: 11,
    };
    let future = evaluate(&input)?;
    assert!(!has(&future, "stream.playback"));
    assert!(!has(&future, "stream.clock"));
    input.cut.known = 12;
    let waiting = evaluate(&input)?;
    assert!(has(&waiting, "stream.clock"));
    assert_eq!(metric(&waiting, "Current reading"), "Unknown state");
    input.cut.known = 13;
    assert_eq!(evaluate(&input)?.decision, Decision::Clear);
    input.cut.event = 12;
    let successor = evaluate(&input)?;
    assert_eq!(successor.decision, Decision::Clear);
    assert_eq!(
        metric(&exact, "Current reading"),
        metric(&successor, "Current reading")
    );
    input.max_age = 2;
    let stale = evaluate(&input)?;
    assert_eq!(stale.decision, Decision::Hold);
    assert!(metric(&stale, "Current reading").contains("between 9 and 11"));
    Ok(())
}

#[test]
fn unsettled_conflicts_cannot_cancel_an_admitted_slot_id_or_alarm() -> Result<()> {
    for same_id in [true, false] {
        let mut input = study()?;
        input.rows[0].known = 13;
        for alarm in &mut input.alarms {
            alarm.known = 13;
        }
        let mut contrary = input.rows[0].clone();
        contrary.known = 14;
        contrary.state = Some(State::Up);
        if !same_id {
            contrary.id = "other-slot-witness".into();
        }
        input.rows.push(contrary);
        let mut revised = input.alarms[0].clone();
        revised.start = 7;
        revised.known = 14;
        input.alarms.push(revised);
        for _ in 0..2 {
            let at = evaluate(&input)?;
            assert_eq!(at.decision, Decision::Block);
            assert_eq!(metric(&at, "Down readings"), "1");
            assert_eq!(metric(&at, "Measured zeros"), "1");
            assert_eq!(metric(&at, "Alarm groups"), "1");
            assert!(has(&at, "stream.clock"));
            assert!(!has(&at, "stream.conflict"));
            input.earlier.push(input.cut);
            input.cut.known = 15;
            let after = evaluate(&input)?;
            assert_eq!(after.decision, Decision::Hold);
            assert_eq!(metric(&after, "Down readings"), "0");
            assert_eq!(metric(&after, "Alarm groups"), "0");
            assert!(has(&after, "stream.conflict"));
            assert_eq!(finding(&after, "stream.earlier").detail, at.summary);
            input.cut = input.earlier.pop().unwrap();
            input.rows.reverse();
            input.alarms.reverse();
        }
    }
    Ok(())
}

#[test]
fn repeated_deliveries_keep_the_first_settled_record_across_cuts() -> Result<()> {
    let mut input = study()?;
    input.rows[0].known = 13;
    input.rows[0].state = Some(State::Up);
    let mut repeat = input.rows[0].clone();
    repeat.known = 14;
    input.rows.push(repeat.clone());
    repeat.id = "alias".into();
    input.rows.push(repeat);
    for alarm in &mut input.alarms {
        alarm.known = 13;
    }
    let mut repeat = input.alarms[0].clone();
    repeat.known = 14;
    input.alarms.push(repeat);
    for _ in 0..2 {
        for known in [14, 15] {
            input.cut.known = known;
            let report = evaluate(&input)?;
            let pending = known == 14;
            assert_eq!(has(&report, "stream.clock"), pending);
            assert_eq!(has(&report, "stream.duplicate"), !pending);
            assert_eq!(metric(&report, "Accepted records"), "1");
            assert_eq!(metric(&report, "Measured zeros"), "1");
            assert_eq!(metric(&report, "Alarm groups"), "1");
            assert_eq!(finding(&report, "stream.current").decision, Decision::Clear);
            let expected = if pending {
                Decision::Hold
            } else {
                Decision::Clear
            };
            assert_eq!(report.decision, expected);
            let replay = Replay::at(&input, input.cut);
            assert_eq!(replay.rows[0].1.known, 13);
            assert_eq!(replay.alarms.len(), 2);
            assert!(replay.alarms.iter().all(|(_, a)| a.known == 13));
            assert_eq!(replay.receipts.len(), 3);
            assert_eq!(replay.alarm_receipts.len(), 3);
        }
        input.rows.reverse();
        input.alarms.reverse();
    }
    Ok(())
}

#[test]
fn an_unsettled_restart_cannot_separate_two_settled_slot_claims() -> Result<()> {
    let mut input = study()?;
    input.alarms.clear();
    input.rows[0].known = 13;
    let before = Row {
        id: "before".into(),
        event: 4,
        known: 6,
        state: Some(State::Up),
        ..input.rows[0].clone()
    };
    let restart = Row {
        id: "restart".into(),
        kind: Kind::Restart,
        event: 7,
        known: 14,
        state: None,
        seq: None,
        counter: None,
        ..input.rows[0].clone()
    };
    input.rows.extend([before, restart]);
    let at = evaluate(&input)?;
    assert!(has(&at, "stream.clock"));
    assert!(has(&at, "stream.conflict"));
    assert!(!has(&at, "stream.restart"));
    assert_eq!(metric(&at, "Down readings"), "0");
    input.cut.known = 15;
    let after = evaluate(&input)?;
    assert_eq!(after.decision, Decision::Block);
    assert!(has(&after, "stream.restart"));
    assert!(!has(&after, "stream.conflict"));
    Ok(())
}

fn heartbeat() -> Result<Input> {
    let mut input = example("measured-zero")?;
    input.mode = Mode::OnChange;
    input.sample_period = None;
    input.max_age = 10;
    let mut pulse = input.rows[2].clone();
    pulse.seq = Some(1);
    input.rows.truncate(1);
    input.rows.push(pulse);
    input.cut = Cut {
        event: 10,
        known: 12,
    };
    Ok(input)
}

#[test]
fn exact_local_heartbeat_and_shared_clock_use_the_same_source_interval() -> Result<()> {
    let mut input = heartbeat()?;
    input.rows[1].event = 5;
    input.rows[1].known = 6;
    input.rows[1].uncertainty = Some(1);
    input.cut = Cut { event: 6, known: 6 };
    input.grace = 2;
    assert_eq!(input.receipt_error_seconds, Some(0));
    assert_eq!(evaluate(&input)?.decision, Decision::Clear);
    input.receipt_error_seconds = None;
    let at = evaluate(&input)?;
    assert_eq!(metric(&at, "Accepted records"), "1");
    assert!(has(&at, "stream.liveness"));
    assert!(has(&at, "stream.clock"));
    input.cut.known = 7;
    let settled = evaluate(&input)?;
    assert_eq!(metric(&settled, "Accepted records"), "2");
    assert!(has(&settled, "stream.liveness"));
    assert!(has(&settled, "stream.clock"));
    assert!(!has(&settled, "stream.late"));
    input.grace = 3;
    assert_eq!(evaluate(&input)?.decision, Decision::Clear);
    Ok(())
}

#[test]
fn a_scheduled_heartbeat_must_meet_its_deadline_across_the_receipt_interval() -> Result<()> {
    let mut input = heartbeat()?;
    input.receipt_error_seconds = Some(1);
    // Source time 10, deadline 11. Receipt [10, 12] or [11, 13] can
    // straddle the deadline. Only [12, 14] establishes a late receipt.
    for known in [11, 12, 13] {
        input.rows[1].known = known;
        input.cut.known = known + 1;
        let report = evaluate(&input)?;
        assert_eq!(report.decision, Decision::Hold);
        assert_eq!(metric(&report, "Missing heartbeats"), "1 of 1 due");
        assert!(has(&report, "stream.liveness"));
        assert_eq!(has(&report, "stream.late"), known == 13);
        assert_eq!(has(&report, "stream.clock"), known != 13);
    }
    input.rows[1].known = 10;
    input.cut.known = 11;
    assert_eq!(evaluate(&input)?.decision, Decision::Clear);
    let mut repeat = input.rows[1].clone();
    repeat.id = "alias".into();
    repeat.known = 11;
    input.rows.insert(0, repeat);
    let waiting = evaluate(&input)?;
    assert_eq!(waiting.decision, Decision::Hold);
    assert!(has(&waiting, "stream.clock"));
    assert!(!has(&waiting, "stream.liveness"));
    assert_eq!(metric(&waiting, "Missing heartbeats"), "0 of 1 due");
    input.cut.known = 12;
    let after = evaluate(&input)?;
    assert!(has(&after, "stream.duplicate"));
    assert_eq!(after.decision, Decision::Clear);
    Ok(())
}

#[test]
fn an_unsettled_sample_cannot_supply_coverage_health_or_a_zero() -> Result<()> {
    let mut input = example("measured-zero")?;
    input.rows = vec![input.rows[1].clone()];
    input.rows[0].known = 11;
    input.heartbeat_period = None;
    input.receipt_error_seconds = Some(1);
    input.cut = Cut {
        event: 10,
        known: 11,
    };
    let waiting = evaluate(&input)?;
    assert_eq!(waiting.decision, Decision::Hold);
    assert_eq!(metric(&waiting, "Missing samples"), "1 of 1 due");
    assert_eq!(metric(&waiting, "Measured zeros"), "0");
    assert_eq!(metric(&waiting, "Current reading"), "Unknown state");
    assert!(!has(&waiting, "stream.late"));
    input.earlier.push(input.cut);
    input.cut.known = 12;
    let settled = evaluate(&input)?;
    assert_eq!(metric(&settled, "Missing samples"), "0 of 1 due");
    assert_eq!(metric(&settled, "Measured zeros"), "1");
    assert_eq!(finding(&settled, "stream.earlier").detail, waiting.summary);
    assert!(has(&settled, "stream.clock"));
    assert!(!has(&settled, "stream.late"));
    input.rows[0].known = 13;
    input.cut.known = 14;
    let late = evaluate(&input)?;
    assert_eq!(late.decision, Decision::Clear);
    assert!(has(&late, "stream.late"));
    assert_eq!(metric(&late, "Missing samples"), "0 of 1 due");
    Ok(())
}

#[test]
fn overlapping_receipt_bounds_cannot_prove_reversed_delivery() -> Result<()> {
    let mut input = study()?;
    input.alarms.clear();
    input.receipt_error_seconds = Some(1);
    input.cut.known = 17;
    input.rows[0].known = 13;
    input.rows[0].uncertainty = Some(0);
    let earlier = Row {
        id: "prior".into(),
        kind: Kind::Snapshot,
        event: 9,
        known: 15,
        seq: None,
        ..input.rows[0].clone()
    };
    input.rows.push(earlier);
    let touching = evaluate(&input)?;
    assert!(has(&touching, "stream.clock"));
    assert!(!has(&touching, "stream.late"));
    input.rows[1].known = 16;
    let separated = evaluate(&input)?;
    assert!(has(&separated, "stream.late"));
    assert!(!has(&separated, "stream.clock"));
    Ok(())
}

#[test]
fn maximum_receipt_timestamps_are_widened_before_addition() -> Result<()> {
    let mut input = study()?;
    input.cut.known = u32::MAX;
    for receipt_error in [None, Some(1), Some(u32::MAX)] {
        input.receipt_error_seconds = receipt_error;
        input.rows[0].known = u32::MAX;
        for alarm in &mut input.alarms {
            alarm.known = u32::MAX;
        }
        let crossing = evaluate(&input)?;
        assert_eq!(crossing.decision, Decision::Hold);
        assert_eq!(metric(&crossing, "Alarm groups"), "0");
        assert!(has(&crossing, "stream.clock"));
    }
    input.receipt_error_seconds = None;
    input.rows[0].known -= 1;
    for alarm in &mut input.alarms {
        alarm.known -= 1;
    }
    let edge = evaluate(&input)?;
    assert_eq!(edge.decision, Decision::Block);
    assert_eq!(metric(&edge, "Alarm groups"), "1");
    let mut pulse = heartbeat()?;
    pulse.grace = u32::MAX;
    pulse.receipt_error_seconds = Some(u32::MAX - 10);
    pulse.rows[1].known = 10;
    pulse.cut.known = u32::MAX;
    let report = evaluate(&pulse)?;
    assert_eq!(report.decision, Decision::Clear);
    assert!(!has(&report, "stream.late"));
    Ok(())
}

#[test]
fn incident_keeps_client_block_and_joins_only_settled_down_and_alarm_receipts() -> Result<()> {
    let mut input = incident::example("shared-window")?;
    input.stream = bounded(input.stream);
    let failure = input
        .journey
        .observations
        .iter_mut()
        .find(|o| o.id == "morning-application")
        .expect("example client failure");
    failure.from_us = Some(9_000_000);
    failure.until_us = Some(11_000_001);
    for (known, down, alarms) in [(13, "0", "0"), (14, "0", "0"), (15, "1", "2")] {
        input.stream.cut.known = known;
        let report = incident::evaluate(&input)?;
        assert_eq!(report.decision, Decision::Block);
        assert_eq!(report.metrics.len(), 20);
        assert_eq!(metric(&report, "Down readings"), down);
        assert_eq!(metric(&report, "Linked client observations"), down);
        assert_eq!(metric(&report, "Linked down readings"), down);
        assert_eq!(metric(&report, "Linked external alarms"), alarms);
        assert_eq!(
            has(&report, "incident.group.morning-application"),
            known == 15
        );
        assert_eq!(has(&report, "stream.clock"), known == 14);
    }
    input.stream.cut.known = 14;
    input.stream.rows[0].known = 13;
    let signal_only = incident::evaluate(&input)?;
    assert_eq!(metric(&signal_only, "Linked down readings"), "1");
    assert_eq!(metric(&signal_only, "Linked external alarms"), "0");
    let note = finding(&signal_only, "stream.clock");
    assert!(note.witnesses.iter().any(|p| p == "/input/stream/alarms/0"));
    input.stream.receipt_error_seconds = Some(0);
    let wire = serde_json::from_slice(&crate::encode("incident", &input)?)?;
    let exact = inspect_wire(&wire)?.assessment;
    assert_eq!(metric(&exact, "Linked external alarms"), "2");
    assert!(
        finding(&exact, "stream.history")
            .witnesses
            .iter()
            .any(|p| p == "/input/stream/receipt_error_seconds")
    );
    input.shared_clock = None;
    let unbound = incident::evaluate(&input)?;
    assert_eq!(unbound.decision, Decision::Block);
    assert_eq!(metric(&unbound, "Linked down readings"), "0");
    Ok(())
}

#[test]
fn settled_boundary_id_dispute_vetoes_only_the_affected_client_link() -> Result<()> {
    let mut card = incident::example("shared-window")?;
    card.stream = bounded(card.stream);
    let x = &mut card.stream;
    x.cut = Cut {
        event: 12,
        known: 15,
    };
    x.rows[0].uncertainty = Some(0);
    x.rows[0].known = 11;
    x.rows[0].seq = None;
    let mut other = x.rows[0].clone();
    other.state = Some(State::Up);
    other.event = 13;
    other.known = 14;
    other.uncertainty = Some(1);
    x.rows.push(other);
    let result = incident::evaluate(&card)?;
    assert_eq!(result.decision, Decision::Block);
    assert_eq!(metric(&result, "Linked down readings"), "0");
    assert_eq!(metric(&result, "Signal decision"), "Hold");
    assert!(has(&result, "stream.conflict"));
    card.stream.rows.reverse();
    assert_eq!(
        metric(&incident::evaluate(&card)?, "Linked down readings"),
        "0"
    );
    card.stream.cut.known = 14;
    assert_eq!(
        metric(&incident::evaluate(&card)?, "Linked down readings"),
        "1"
    );
    card.stream.cut.known = 15;
    card.stream.rows[0].event = 14;
    assert_eq!(
        metric(&incident::evaluate(&card)?, "Linked down readings"),
        "1"
    );
    Ok(())
}

#[test]
fn settled_ambiguous_alarm_uses_the_same_cut_and_id_screen() -> Result<()> {
    let mut x = study()?;
    x.cut = Cut {
        event: 12,
        known: 15,
    };
    for r in &mut x.alarms {
        r.uncertainty = Some(0);
        r.start = 9;
        r.end = 11;
        r.known = 11;
    }
    let mut other = x.alarms[0].clone();
    other.uncertainty = Some(1);
    other.end = 13;
    other.known = 14;
    x.alarms.push(other);
    let result = evaluate(&x)?;
    assert_eq!(metric(&result, "Alarm groups"), "0");
    assert!(has(&result, "stream.conflict"));
    x.alarms[2].end = 14;
    assert_eq!(metric(&evaluate(&x)?, "Alarm groups"), "1");
    Ok(())
}

#[test]
fn a_disputed_counter_is_not_a_proven_zero_from_one_eligible_copy() -> Result<()> {
    let mut x = study()?;
    x.cut = Cut {
        event: 12,
        known: 15,
    };
    x.alarms.clear();
    x.rows[0].known = 10;
    x.rows[0].counter = Some(7);
    let mut other = x.rows[0].clone();
    other.known = 12;
    other.counter = Some(0);
    x.rows.push(other);
    for different_id in [false, true] {
        if different_id {
            x.rows[0].id = "another".into();
        }
        for _ in 0..2 {
            let r = evaluate(&x)?;
            assert_eq!(r.decision, Decision::Block);
            assert_eq!(metric(&r, "Down readings"), "1");
            assert!(has(&r, "stream.conflict"));
            assert_eq!(metric(&r, "Measured zeros"), "0");
            x.rows.reverse();
        }
    }
    x.rows.remove(0);
    assert_eq!(metric(&evaluate(&x)?, "Measured zeros"), "1");
    Ok(())
}

#[test]
fn unsettled_repeat_of_an_admitted_counter_variant_is_not_a_new_state() -> Result<()> {
    for state in [State::Down, State::Up] {
        let mut x = study()?;
        x.cut = Cut {
            event: 10,
            known: 13,
        };
        x.max_age = 0;
        x.receipt_error_seconds = Some(1);
        x.alarms.clear();
        let r = &mut x.rows[0];
        r.known = 11;
        r.counter = Some(7);
        r.state = Some(state);
        r.uncertainty = Some(0);
        let mut second = r.clone();
        second.known = 12;
        second.counter = Some(0);
        x.rows.push(second.clone());
        let before = evaluate(&x)?;
        assert_eq!(
            finding(&before, "stream.current").decision,
            if state == State::Up {
                Decision::Clear
            } else {
                Decision::Block
            }
        );
        second.known = 13;
        x.rows.push(second);
        for _ in 0..2 {
            let after = evaluate(&x)?;
            assert_eq!(
                metric(&before, "Current reading"),
                metric(&after, "Current reading")
            );
            assert_eq!(metric(&after, "Measured zeros"), "0");
            assert!(has(&after, "stream.clock"));
            x.rows.reverse();
        }
    }
    Ok(())
}

#[test]
fn every_possible_restart_must_precede_the_new_snapshot_and_pulse() -> Result<()> {
    let mut x = heartbeat()?;
    x.cut = Cut {
        event: 15,
        known: 16,
    };
    x.max_age = 3;
    x.grace = 2;
    x.heartbeat_period = Some(20);
    x.receipt_error_seconds = Some(1);
    x.rows[1].event = 14;
    x.rows[1].known = 15;
    let mut restore = x.rows[0].clone();
    restore.event = 12;
    restore.known = 15;
    restore.id = "restored".into();
    x.rows.push(restore.clone());
    let mut restart = restore;
    restart.id = "narrow".into();
    restart.kind = Kind::Restart;
    restart.state = None;
    restart.event = 10;
    x.rows.push(restart.clone());
    let initial = evaluate(&x)?;
    assert_eq!(
        finding(&initial, "stream.current").decision,
        Decision::Clear
    );
    assert!(!has(&initial, "stream.liveness"));
    restart.id = "wide".into();
    restart.event = 8;
    restart.uncertainty = Some(7);
    x.rows.push(restart);
    let changed = evaluate(&x)?;
    assert_eq!(finding(&changed, "stream.current").decision, Decision::Hold);
    assert!(has(&changed, "stream.liveness"));
    x.rows.last_mut().unwrap().uncertainty = Some(3);
    let restored = evaluate(&x)?;
    assert_eq!(
        finding(&restored, "stream.current").decision,
        Decision::Clear
    );
    assert!(!has(&restored, "stream.liveness"));
    Ok(())
}

#[test]
fn a_later_nominal_time_does_not_defeat_a_stronger_freshness_bound() -> Result<()> {
    let mut x = study()?;
    x.alarms.clear();
    x.cut = Cut {
        event: 13,
        known: 15,
    };
    x.max_age = 3;
    let a = &mut x.rows[0];
    a.event = 10;
    a.known = 10;
    a.uncertainty = Some(0);
    a.seq = None;
    a.kind = Kind::Snapshot;
    a.state = Some(State::Up);
    a.counter = None;
    let mut b = a.clone();
    b.id = "overlap".into();
    b.event = 11;
    b.known = 13;
    b.uncertainty = Some(2);
    x.rows.push(b);
    let both = evaluate(&x)?;
    assert_eq!(both.decision, Decision::Clear);
    assert!(metric(&both, "Current reading").contains("Fresh up"));
    x.rows.reverse();
    assert_eq!(evaluate(&x)?.decision, Decision::Clear);
    x.rows[0].state = Some(State::Down);
    let competing = evaluate(&x)?;
    assert_eq!(competing.decision, Decision::Block);
    assert_eq!(
        finding(&competing, "stream.current").decision,
        Decision::Hold
    );
    x.rows[0].state = Some(State::Up);
    x.rows.pop();
    assert_eq!(evaluate(&x)?.decision, Decision::Hold);
    Ok(())
}

#[test]
fn early_copy_cannot_age_a_later_qualified_delivery_of_the_same_observation() -> Result<()> {
    let mut x = study()?;
    x.receipt_error_seconds = Some(0);
    x.cut = Cut {
        event: 12,
        known: 13,
    };
    x.max_age = 3;
    x.grace = 3;
    x.sequenced = false;
    x.alarms.clear();
    let rec = &mut x.rows[0];
    rec.seq = None;
    rec.known = 12;
    rec.state = Some(State::Up);
    rec.counter = Some(0);
    let mut early = rec.clone();
    early.known = 10;
    x.rows.push(early);
    for different_counter in [false, true] {
        if different_counter {
            x.rows[1].counter = Some(9);
        }
        for _ in 0..2 {
            let result = evaluate(&x)?;
            assert_eq!(result.decision, Decision::Hold);
            assert!(has(&result, "stream.clock"));
            assert_eq!(finding(&result, "stream.current").decision, Decision::Clear);
            assert_eq!(
                metric(&result, "Measured zeros"),
                if different_counter { "0" } else { "1" }
            );
            x.rows.reverse();
        }
    }
    x.rows[1].state = Some(State::Down);
    let conflict = evaluate(&x)?;
    assert_eq!(
        finding(&conflict, "stream.current").decision,
        Decision::Hold
    );
    assert!(!has(&conflict, "stream.failure"));
    Ok(())
}

#[test]
fn a_counter_alone_does_not_set_the_freshness_of_an_agreed_state() -> Result<()> {
    let mut x = study()?;
    x.receipt_error_seconds = Some(1);
    x.cut = Cut {
        event: 10,
        known: 13,
    };
    x.max_age = 0;
    x.alarms.clear();
    let a = &mut x.rows[0];
    a.state = Some(State::Up);
    a.counter = Some(0);
    a.known = 11;
    a.uncertainty = Some(0);
    let mut later = a.clone();
    later.known = 13;
    later.counter = Some(7);
    x.rows.push(later);
    for k in [13, 14] {
        x.cut.known = k;
        let r = evaluate(&x)?;
        assert_eq!(finding(&r, "stream.current").decision, Decision::Clear);
        assert_eq!(r.decision, Decision::Hold);
        assert_eq!(
            metric(&r, "Measured zeros"),
            if k == 13 { "1" } else { "0" }
        );
    }
    x.rows[1].state = Some(State::Down);
    x.cut.known = 13;
    assert_eq!(
        finding(&evaluate(&x)?, "stream.current").decision,
        Decision::Hold
    );
    Ok(())
}

#[test]
fn a_stronger_lower_bound_keeps_the_independent_post_restart_snapshot() -> Result<()> {
    let mut x = study()?;
    x.receipt_error_seconds = Some(0);
    x.cut = Cut {
        event: 13,
        known: 15,
    };
    x.max_age = 4;
    x.alarms.clear();
    x.sequenced = false;
    let mut snap = x.rows[0].clone();
    snap.id = "bound".into();
    snap.event = 11;
    snap.known = 13;
    snap.uncertainty = Some(2);
    snap.kind = Kind::Snapshot;
    snap.seq = None;
    snap.state = Some(State::Up);
    snap.counter = None;
    let mut marker = snap.clone();
    marker.id = "marker".into();
    marker.kind = Kind::Restart;
    marker.state = None;
    marker.event = 5;
    marker.known = 5;
    marker.uncertainty = Some(0);
    let mut event = snap.clone();
    event.id = "exact".into();
    event.kind = Kind::Update;
    event.event = 10;
    event.known = 10;
    event.uncertainty = Some(0);
    x.rows = vec![marker, snap];
    assert_eq!(
        finding(&evaluate(&x)?, "stream.current").decision,
        Decision::Clear
    );
    x.rows.push(event);
    assert_eq!(
        finding(&evaluate(&x)?, "stream.current").decision,
        Decision::Clear
    );
    x.rows[0].event = 9;
    x.rows[0].known = 9;
    assert_eq!(
        finding(&evaluate(&x)?, "stream.current").decision,
        Decision::Hold
    );
    Ok(())
}

#[test]
fn uncertain_middle_reading_cannot_mask_a_supported_counter_drop() -> Result<()> {
    let mut x = study()?;
    x.receipt_error_seconds = Some(0);
    x.cut = Cut {
        event: 12,
        known: 12,
    };
    x.sequenced = false;
    x.alarms.clear();
    x.grace = 2;
    let base = x.rows[0].clone();
    x.rows = [
        ("earlier", 7, 0, 7, 9),
        ("overlap", 9, 2, 11, 10),
        ("later", 10, 0, 12, 5),
    ]
    .into_iter()
    .map(|(name, event, error, known, n)| Row {
        id: name.into(),
        event,
        uncertainty: Some(error),
        known,
        seq: None,
        counter: Some(n),
        state: Some(State::Up),
        ..base.clone()
    })
    .collect();
    for _ in 0..2 {
        let r = evaluate(&x)?;
        assert!(has(&r, "stream.clock"));
        let finding = finding(&r, "stream.counter_reset");
        assert!(finding.witnesses.iter().any(|p| p == "/input/rows/0"));
        assert!(finding.witnesses.iter().any(|p| p == "/input/rows/2"));
        x.rows.reverse();
    }
    let mut restart = base.clone();
    restart.id = "barrier".into();
    restart.state = None;
    restart.counter = None;
    restart.seq = None;
    restart.event = 8;
    restart.known = 10;
    restart.kind = Kind::Restart;
    restart.uncertainty = Some(0);
    x.rows.push(restart);
    assert!(!has(&evaluate(&x)?, "stream.counter_reset"));
    x.rows[3].event = 6;
    x.rows[3].uncertainty = Some(2);
    assert!(!has(&evaluate(&x)?, "stream.counter_reset"));
    x.rows[3].uncertainty = Some(0);
    assert!(has(&evaluate(&x)?, "stream.counter_reset"));
    Ok(())
}
