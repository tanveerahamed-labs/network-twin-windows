use super::*;

fn healthy() -> Input {
    example("measured-zero").expect("valid positive example")
}

fn has(report: &Assessment, reason: &str) -> bool {
    report.findings.iter().any(|finding| finding.id == reason)
}

fn detail<'a>(report: &'a Assessment, reason: &str) -> &'a str {
    &report
        .findings
        .iter()
        .find(|f| f.id == reason)
        .expect("expected reason")
        .detail
}

fn validate_witnesses(input: &Input, report: &Assessment) {
    let document = serde_json::json!({"input": input});
    let mut reasons = BTreeSet::new();
    assert!(report.metrics.len() <= 20);
    assert!(report.findings.len() <= 512);
    for finding in &report.findings {
        assert!(reasons.insert(&finding.id));
        assert!(finding.id.len() <= 160);
        assert!(finding.detail.len() <= 16 * 1024);
        assert!((1..=64).contains(&finding.witnesses.len()));
        for reference in &finding.witnesses {
            assert!(document.pointer(reference).is_some(), "{reference}");
        }
    }
}

#[test]
fn examples_round_trip_with_evidence() -> Result<()> {
    let mut names = BTreeSet::new();
    for &(slug, _) in EXAMPLES {
        assert!(names.insert(slug));
        let input = example(slug)?;
        let plain: Input = serde_json::from_str(&serde_json::to_string(&input)?)?;
        let report = evaluate(&plain)?;
        validate_witnesses(&plain, &report);
        assert_eq!(evaluate(&input)?, report);
        let expected = match slug {
            "brief-outage" | "late-evidence" => Decision::Block,
            "measured-zero" => Decision::Clear,
            _ => Decision::Hold,
        };
        assert_eq!(report.decision, expected, "{slug}");
    }
    assert!(example("unsupported").is_err());
    Ok(())
}

#[test]
fn outage_and_health_and_gap_coexist() -> Result<()> {
    let report = evaluate(&example("brief-outage")?)?;
    assert_eq!(report.decision, Decision::Block);
    assert!(detail(&report, "stream.failure").contains("outage at 10"));
    assert!(detail(&report, "stream.current").contains("Fresh up"));
    assert!(has(&report, "stream.heartbeat_gap"));
    assert!(!has(&report, "stream.sample_gap"));
    assert!(detail(&report, "stream.playback").contains("first"));
    assert!(detail(&report, "stream.playback").contains("last"));
    let group = detail(&report, "stream.alarm_group");
    assert!(group.contains("external1") && group.contains("external2") && group.contains("outage"));
    assert!(group.contains("Cause unknown"));
    assert!(detail(&report, "stream.cause").contains("No notifications"));
    Ok(())
}

#[test]
fn late_data_changes_only_successor_and_never_wins_by_receipt() -> Result<()> {
    let mut input = example("late-evidence")?;
    let successor = evaluate(&input)?;
    input.cut = input.earlier.remove(0);
    let predecessor = evaluate(&input)?;
    assert_eq!(predecessor.decision, Decision::Hold);
    assert_eq!(detail(&successor, "stream.earlier"), predecessor.summary);
    assert!(!has(&predecessor, "stream.failure"));
    assert!(has(&predecessor, "stream.sample_gap"));
    assert!(!has(&successor, "stream.sample_gap"));
    assert!(has(&successor, "stream.late"));
    assert!(detail(&successor, "stream.current").contains("Fresh up"));
    assert_eq!(successor.decision, Decision::Block);
    Ok(())
}

#[test]
fn event_and_knowledge_filters_run_before_disputes() -> Result<()> {
    let mut input = healthy();
    let clean = evaluate(&input)?;
    let mut other = input.rows[1].clone();
    other.state = Some(State::Down);
    other.known = 25;
    input.rows.push(other.clone());
    other.event = 21;
    other.known = 21;
    input.rows.push(other);
    assert_eq!(evaluate(&input)?, clean);
    input.cut.known = 25;
    let disputed = evaluate(&input)?;
    assert!(has(&disputed, "stream.conflict"));
    assert_eq!(disputed.decision, Decision::Hold);
    assert!(!has(&disputed, "stream.failure"));
    Ok(())
}

#[test]
fn signal_key_is_indivisible_for_readings_and_alarms() -> Result<()> {
    for key in [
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
        let mut input = example("brief-outage")?;
        let mut wire = serde_json::to_value(&input.signal)?;
        wire[key] = if key == "generation" {
            serde_json::json!(2)
        } else {
            serde_json::json!("other")
        };
        let changed: Signal = serde_json::from_value(wire)?;
        input.rows[1].signal = changed.clone();
        input.alarms[1].signal = changed;
        let report = evaluate(&input)?;
        assert_eq!(report.decision, Decision::Hold, "{key}");
        assert!(has(&report, "stream.sample_gap"));
        assert!(has(&report, "stream.excluded"));
        assert!(!has(&report, "stream.alarm_group"));
        assert!(!has(&report, "stream.failure"));
    }
    Ok(())
}

#[test]
fn missing_and_zero_and_pending_are_distinct() -> Result<()> {
    let mut input = example("missing-sample")?;
    let missing = evaluate(&input)?;
    assert!(has(&missing, "stream.sample_gap"));
    assert!(detail(&missing, "stream.playback").contains("counter 0"));
    input.cut = Cut {
        event: 10,
        known: 10,
    };
    let pending = evaluate(&input)?;
    assert!(has(&pending, "stream.pending"));
    assert!(!has(&pending, "stream.sample_gap"));
    input.cut.known = 11;
    assert!(has(&evaluate(&input)?, "stream.sample_gap"));
    let mut input = healthy();
    input.rows[1].state = None;
    assert_eq!(evaluate(&input)?.decision, Decision::Clear);
    input.rows[1].counter = None;
    let empty = evaluate(&input)?;
    assert!(has(&empty, "stream.empty"));
    assert!(has(&empty, "stream.sample_gap"));
    Ok(())
}

#[test]
fn on_change_requires_a_real_baseline_and_loss_detection() -> Result<()> {
    let mut input = example("updates-only")?;
    assert!(has(&evaluate(&input)?, "stream.baseline"));
    input.rows[0] = healthy().rows[0].clone();
    assert_eq!(evaluate(&input)?.decision, Decision::Clear);
    input.sequenced = false;
    assert!(has(&evaluate(&input)?, "stream.coverage"));
    input.sequenced = true;
    input.heartbeat_period = None;
    assert!(has(&evaluate(&input)?, "stream.coverage"));
    Ok(())
}

#[test]
fn sequence_and_counter_epochs_are_separate() -> Result<()> {
    let reset = evaluate(&example("counter-reset")?)?;
    assert!(has(&reset, "stream.counter_reset"));
    assert!(detail(&reset, "stream.current").contains("Fresh up"));
    let jump = evaluate(&example("sequence-break")?)?;
    assert!(has(&jump, "stream.sequence_gap"));
    let mut restart = example("restart")?;
    restart.rows[1].counter = Some(u64::MAX);
    let after = evaluate(&restart)?;
    assert!(has(&after, "stream.restart"));
    assert!(!has(&after, "stream.counter_reset"));
    assert!(!has(&after, "stream.sequence_gap"));
    assert!(detail(&after, "stream.current").contains("Fresh up"));
    restart.cut = Cut {
        event: 11,
        known: 11,
    };
    assert!(detail(&evaluate(&restart)?, "stream.current").contains("Rebaseline"));
    Ok(())
}

#[test]
fn alarm_groups_require_a_common_window_and_different_ids() -> Result<()> {
    let mut input = example("brief-outage")?;
    let mut third = input.alarms[1].clone();
    third.id = "external3".into();
    third.start = 12;
    third.end = 13;
    input.alarms.push(third);
    let chain = evaluate(&input)?;
    assert!(!detail(&chain, "stream.alarm_group").contains("external3"));
    assert!(!detail(&chain, "stream.alarm_group.2").contains("external1"));
    input.alarms[1].start = 12;
    input.alarms[1].end = 13;
    input.alarms.pop();
    assert!(!has(&evaluate(&input)?, "stream.alarm_group"));
    let dispute = evaluate(&example("alarm-conflict")?)?;
    assert!(has(&dispute, "stream.conflict"));
    assert!(has(&dispute, "stream.duplicate"));
    assert!(!has(&dispute, "stream.alarm_group"));
    assert!(has(&dispute, "stream.alarm_unmatched"));
    Ok(())
}

#[test]
fn uncertainty_can_remove_a_raw_overlap_and_obscure_a_boundary() -> Result<()> {
    let mut input = example("brief-outage")?;
    input.alarms[0].uncertainty = Some(1);
    input.alarms[1].uncertainty = Some(1);
    let no_overlap = evaluate(&input)?;
    assert!(!has(&no_overlap, "stream.alarm_group"));
    input.rows[1].uncertainty = None;
    let uncertain = evaluate(&input)?;
    assert_eq!(uncertain.decision, Decision::Hold);
    assert!(has(&uncertain, "stream.clock"));
    assert!(!has(&uncertain, "stream.failure"));
    Ok(())
}

#[test]
fn conflicts_do_not_hide_an_independent_failure() -> Result<()> {
    let mut input = example("brief-outage")?;
    let mut conflict = input.rows[4].clone();
    conflict.id = "other".into();
    conflict.state = Some(State::Down);
    input.rows.push(conflict);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Block);
    assert!(has(&report, "stream.conflict"));
    assert!(detail(&report, "stream.failure").contains("outage"));
    assert!(!detail(&report, "stream.failure").contains("other"));
    Ok(())
}

#[test]
fn duplicate_receipts_count_once_and_slot_reuse_disputes_both() -> Result<()> {
    let mut input = healthy();
    let mut second = input.rows[1].clone();
    second.known = 12;
    input.rows.push(second);
    let repeat = evaluate(&input)?;
    assert_eq!(repeat.decision, Decision::Clear);
    assert!(has(&repeat, "stream.duplicate"));
    assert_eq!(
        repeat
            .metrics
            .iter()
            .find(|m| m.label == "Measured zeros")
            .expect("zero metric")
            .value,
        "1"
    );
    input.rows[3].seq = Some(1);
    let disputed = evaluate(&input)?;
    assert!(has(&disputed, "stream.conflict"));
    assert!(has(&disputed, "stream.sample_gap"));
    Ok(())
}

#[test]
fn freshness_and_coverage_can_fail_independently() -> Result<()> {
    let mut input = healthy();
    input.cut.event = 24;
    input.max_age = 3;
    let stale = evaluate(&input)?;
    assert_eq!(stale.decision, Decision::Hold);
    assert!(detail(&stale, "stream.current").contains("Stale"));
    assert!(!has(&stale, "stream.heartbeat_gap"));
    input.max_age = 4;
    assert_eq!(evaluate(&input)?.decision, Decision::Clear);
    input.rows.clear();
    assert!(has(&evaluate(&input)?, "stream.empty"));
    Ok(())
}

#[test]
fn no_arithmetic_wrap_or_iteration_over_elapsed_seconds() -> Result<()> {
    let mut input = healthy();
    input.rows.clear();
    input.sample_period = Some(1);
    input.heartbeat_period = Some(1);
    input.stop = u32::MAX;
    input.cut = Cut {
        event: u32::MAX,
        known: u32::MAX,
    };
    input.grace = 0;
    let empty = evaluate(&input)?;
    assert!(detail(&empty, "stream.sample_gap").contains("4294967295"));
    input.grace = u32::MAX;
    assert!(has(&evaluate(&input)?, "stream.pending"));
    let mut input = healthy();
    input.rows[1].seq = Some(u64::MAX);
    input.rows[2].seq = Some(0);
    assert!(has(&evaluate(&input)?, "stream.sequence_gap"));
    Ok(())
}

#[test]
fn malformed_and_oversized_inputs_are_errors() -> Result<()> {
    let mut input = healthy();
    input.earlier.push(input.cut);
    assert!(evaluate(&input).is_err());
    input.earlier.clear();
    input.sample_period = Some(0);
    assert!(evaluate(&input).is_err());
    input.sample_period = None;
    assert!(has(&evaluate(&input)?, "stream.coverage"));
    input.rows[2].counter = Some(0);
    assert!(evaluate(&input).is_err());
    let mut input = example("brief-outage")?;
    input.alarms[0].end = 5;
    assert!(evaluate(&input).is_err());
    let mut wire = serde_json::to_value(healthy())?;
    wire["rows"][0]["extra"] = serde_json::json!(true);
    assert!(serde_json::from_value::<Input>(wire).is_err());
    let mut input = healthy();
    input.rows.resize(49, input.rows[0].clone());
    assert!(evaluate(&input).is_err());
    Ok(())
}

#[test]
fn bounded_worst_case_keeps_valid_witnesses() -> Result<()> {
    let mut input = example("brief-outage")?;
    input.rows.resize(48, input.rows[1].clone());
    input.alarms.resize(24, input.alarms[0].clone());
    for (i, row) in input.rows.iter_mut().enumerate() {
        row.id = format!("{i:064}");
        row.uncertainty = None;
        if row.kind.measured() {
            row.counter = Some(u64::MAX);
        }
    }
    for (i, alarm) in input.alarms.iter_mut().enumerate() {
        alarm.id = format!("{i:064}");
        alarm.uncertainty = None;
    }
    validate_witnesses(&input, &evaluate(&input)?);
    Ok(())
}

#[test]
fn harmless_permutation_only_moves_original_witness_pointers() -> Result<()> {
    for &(slug, _) in EXAMPLES {
        let mut input = example(slug)?;
        let mut before = evaluate(&input)?;
        input.rows.reverse();
        input.alarms.reverse();
        input.earlier.reverse();
        let mut after = evaluate(&input)?;
        validate_witnesses(&input, &after);
        for report in [&mut before, &mut after] {
            for finding in &mut report.findings {
                finding.witnesses.clear();
            }
        }
        assert_eq!(before, after, "{slug}");
    }
    Ok(())
}

#[test]
fn on_change_before_first_deadline_needs_independent_liveness() -> Result<()> {
    let mut input = example("updates-only")?;
    input.rows[0] = healthy().rows[0].clone();
    input.cut = Cut { event: 5, known: 5 };
    let silent = evaluate(&input)?;
    assert_eq!(silent.decision, Decision::Hold);
    assert!(has(&silent, "stream.liveness"));
    assert!(!has(&silent, "stream.heartbeat_gap"));
    assert!(!has(&silent, "stream.baseline"));
    input.earlier.push(input.cut);
    input.cut = Cut {
        event: 10,
        known: 11,
    };
    let observed = evaluate(&input)?;
    assert_eq!(observed.decision, Decision::Clear);
    assert!(!has(&observed, "stream.liveness"));
    assert_eq!(detail(&observed, "stream.earlier"), silent.summary);
    Ok(())
}

#[test]
fn missing_schedules_are_not_claimed_as_zero_misses() -> Result<()> {
    let mut input = healthy();
    input.sample_period = None;
    input.heartbeat_period = None;
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Hold);
    assert!(report.summary.contains("No sample schedule"));
    assert!(report.summary.contains("No heartbeat schedule"));
    assert!(!report.summary.contains("0 missing"));
    let mut input = healthy();
    input.heartbeat_period = None;
    let optional = evaluate(&input)?;
    assert_eq!(optional.decision, Decision::Clear);
    assert!(optional.summary.contains("No heartbeat schedule"));
    assert!(optional.summary.contains("No missed sample ticks"));
    Ok(())
}

#[test]
fn a_shared_external_id_can_be_both_repeated_and_disputed() -> Result<()> {
    let mut input = example("alarm-conflict")?;
    input.alarms.truncate(2);
    let mut conflict = input.alarms[0].clone();
    conflict.start = 8;
    input.alarms.push(conflict);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Hold);
    let receipts = |id: &str| {
        report
            .findings
            .iter()
            .find(|f| f.id == id)
            .expect("retained receipts")
            .witnesses
            .iter()
            .filter(|path| path.starts_with("/input/alarms/"))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(
        receipts("stream.duplicate"),
        ["/input/alarms/0", "/input/alarms/1"]
    );
    assert_eq!(
        receipts("stream.conflict"),
        ["/input/alarms/0", "/input/alarms/1", "/input/alarms/2"]
    );
    assert!(!has(&report, "stream.alarm_group"));
    assert!(!has(&report, "stream.alarm_unmatched"));
    input.alarms.reverse();
    let reversed = evaluate(&input)?;
    assert_eq!(report.summary, reversed.summary);
    validate_witnesses(&input, &reversed);
    Ok(())
}

#[test]
fn mixed_sequence_claims_keep_duplicate_proof_but_cannot_cover_a_tick() -> Result<()> {
    let mut input = healthy();
    let mut repeated = input.rows[1].clone();
    repeated.id = "repeat".into();
    repeated.known = 12;
    let mut disputed = repeated.clone();
    disputed.id = "disputed".into();
    disputed.state = Some(State::Down);
    input.rows.extend([repeated, disputed]);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Hold);
    assert!(has(&report, "stream.duplicate"));
    assert!(has(&report, "stream.conflict"));
    assert!(has(&report, "stream.sample_gap"));
    assert!(!has(&report, "stream.failure"));
    Ok(())
}

#[test]
fn disputed_counters_preserve_agreed_down_state_and_exclude_disputed_zero() -> Result<()> {
    let mut input = example("brief-outage")?;
    let mut second = input.rows[1].clone();
    second.id = "second".into();
    second.kind = Kind::Snapshot;
    second.seq = None;
    second.counter = Some(99);
    input.rows.push(second);
    let report = evaluate(&input)?;
    validate_witnesses(&input, &report);
    assert_eq!(report.decision, Decision::Block);
    let failures = detail(&report, "stream.failure");
    assert!(failures.contains("second") && failures.contains("outage"));
    assert!(has(&report, "stream.conflict"));
    assert!(!has(&report, "stream.sample_gap"));
    assert!(!has(&report, "stream.counter_reset"));
    assert!(
        report
            .metrics
            .iter()
            .any(|metric| metric.label == "Measured zeros" && metric.value == "0")
    );
    input.cut = Cut {
        event: 10,
        known: 12,
    };
    assert!(detail(&evaluate(&input)?, "stream.current").contains("Fresh down"));
    Ok(())
}

#[test]
fn counter_only_dispute_cannot_fill_a_missing_sample() -> Result<()> {
    let mut input = healthy();
    input.rows[1].state = None;
    let mut other = input.rows[1].clone();
    other.kind = Kind::Snapshot;
    other.id = "different-counter".into();
    other.seq = None;
    other.counter = Some(u64::MAX);
    input.rows.push(other);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Hold);
    assert!(has(&report, "stream.conflict"));
    assert!(has(&report, "stream.sample_gap"));
    assert!(!has(&report, "stream.counter_reset"));
    assert!(
        report
            .metrics
            .iter()
            .any(|metric| metric.label == "Measured zeros" && metric.value == "0")
    );
    Ok(())
}

fn metric<'a>(report: &'a Assessment, label: &str) -> &'a str {
    &report
        .metrics
        .iter()
        .find(|m| m.label == label)
        .expect("expected metric")
        .value
}

#[test]
fn disputed_counter_preserves_one_down_per_repeated_id_or_slot() -> Result<()> {
    for same_id in [false, true] {
        let mut input = example("brief-outage")?;
        let mut competing = input.rows[1].clone();
        if !same_id {
            competing.id = "alternate".into();
        }
        competing.counter = Some(99);
        input.rows.push(competing);
        let report = evaluate(&input)?;
        validate_witnesses(&input, &report);
        assert_eq!(report.decision, Decision::Block);
        assert_eq!(metric(&report, "Down readings"), "1");
        assert_eq!(metric(&report, "Accepted records"), "5");
        assert_eq!(metric(&report, "Measured zeros"), "0");
        assert!(has(&report, "stream.conflict"));
        assert!(has(&report, "stream.heartbeat_gap"));
        assert!(!has(&report, "stream.sample_gap"));
        assert!(!has(&report, "stream.sequence_gap"));
        assert!(!has(&report, "stream.counter_reset"));
        let failure = report
            .findings
            .iter()
            .find(|finding| finding.id == "stream.failure")
            .expect("preserved failure");
        assert!(failure.detail.contains("outage at 10"));
        if !same_id {
            assert!(failure.detail.contains("alternate at 10"));
        }
        assert!(failure.witnesses.iter().any(|p| p == "/input/rows/1"));
        assert!(failure.witnesses.iter().any(|p| p == "/input/rows/5"));
        assert!(detail(&report, "stream.current").contains("Fresh up"));
        input.rows.reverse();
        let reversed = evaluate(&input)?;
        assert_eq!(reversed.summary, report.summary);
        assert_eq!(reversed.metrics, report.metrics);
        assert_eq!(detail(&reversed, "stream.failure"), failure.detail);
        input.cut = Cut {
            event: 10,
            known: 12,
        };
        let at_failure = evaluate(&input)?;
        assert!(detail(&at_failure, "stream.current").contains("Fresh down"));
        assert_eq!(at_failure.decision, Decision::Block);
    }
    Ok(())
}

#[test]
fn agreeing_state_does_not_join_incompatible_receipt_identities() -> Result<()> {
    for same_id in [false, true] {
        for mismatch in [
            "time",
            "kind",
            "clock",
            "state",
            "missing_state",
            "sequence",
        ] {
            if !same_id && mismatch == "sequence" {
                continue;
            }
            let mut input = example("brief-outage")?;
            let mut competing = input.rows[1].clone();
            if !same_id {
                competing.id = "alternate".into();
            }
            competing.counter = Some(99);
            match mismatch {
                "time" => competing.event = 11,
                "kind" => competing.kind = Kind::Update,
                "clock" => competing.uncertainty = Some(1),
                "state" => competing.state = Some(State::Up),
                "missing_state" => competing.state = None,
                _ => competing.seq = Some(8),
            }
            input.rows.push(competing);
            let report = evaluate(&input)?;
            assert_eq!(
                report.decision,
                Decision::Hold,
                "same_id={same_id} {mismatch}"
            );
            assert!(has(&report, "stream.conflict"));
            assert!(has(&report, "stream.sample_gap"));
            assert!(!has(&report, "stream.failure"));
            assert_eq!(metric(&report, "Measured zeros"), "0");
        }
    }
    Ok(())
}

#[test]
fn repeated_counter_only_disputes_have_no_state_to_restore() -> Result<()> {
    for same_id in [false, true] {
        let mut input = healthy();
        input.rows[1].state = None;
        let mut competing = input.rows[1].clone();
        if !same_id {
            competing.id = "another".into();
        }
        competing.counter = Some(99);
        input.rows.push(competing);
        let report = evaluate(&input)?;
        assert_eq!(report.decision, Decision::Hold);
        assert!(has(&report, "stream.conflict"));
        assert!(has(&report, "stream.sample_gap"));
        assert_eq!(metric(&report, "Measured zeros"), "0");
    }
    Ok(())
}

#[test]
fn repeated_id_and_slot_and_independent_snapshot_cannot_restore_a_disputed_zero() -> Result<()> {
    let mut input = example("brief-outage")?;
    let mut changed = input.rows[1].clone();
    changed.counter = Some(99);
    let mut repeated_slot = input.rows[1].clone();
    repeated_slot.id = "same-slot".into();
    let mut snapshot = repeated_slot.clone();
    snapshot.id = "separate-snapshot".into();
    snapshot.kind = Kind::Snapshot;
    snapshot.seq = None;
    input.rows.extend([changed, repeated_slot, snapshot]);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Block);
    assert_eq!(metric(&report, "Down readings"), "2");
    assert_eq!(metric(&report, "Measured zeros"), "0");
    assert!(has(&report, "stream.conflict"));
    assert!(has(&report, "stream.duplicate"));
    assert!(!has(&report, "stream.counter_reset"));
    assert!(!has(&report, "stream.sample_gap"));
    assert!(!has(&report, "stream.sequence_gap"));
    Ok(())
}

#[test]
fn disputed_counter_at_a_later_knowledge_cut_preserves_the_earlier_reading() -> Result<()> {
    let mut input = healthy();
    let before = evaluate(&input)?;
    let mut changed = input.rows[1].clone();
    changed.counter = Some(99);
    changed.known = 25;
    input.rows.push(changed);
    assert_eq!(evaluate(&input)?, before);
    input.earlier.push(input.cut);
    input.cut.known = 25;
    let after = evaluate(&input)?;
    assert_eq!(after.decision, Decision::Hold);
    assert_eq!(detail(&after, "stream.earlier"), before.summary);
    assert_eq!(metric(&before, "Measured zeros"), "1");
    assert_eq!(metric(&after, "Measured zeros"), "0");
    assert!(!has(&after, "stream.sample_gap"));
    Ok(())
}

#[test]
fn nominally_outside_readings_may_cross_an_inclusive_boundary() -> Result<()> {
    for (start, event, known) in [(0, 21, 23), (10, 9, 13)] {
        let mut input = healthy();
        input.start = start;
        let unaffected = evaluate(&input)?;
        assert_eq!(unaffected.decision, Decision::Clear);
        let mut uncertain = input.rows[0].clone();
        uncertain.id = "edge".into();
        uncertain.event = event;
        uncertain.known = known;
        uncertain.uncertainty = Some(2);
        uncertain.state = Some(State::Down);
        input.rows.push(uncertain);
        let report = evaluate(&input)?;
        validate_witnesses(&input, &report);
        assert_eq!(report.decision, Decision::Hold);
        assert!(detail(&report, "stream.clock").contains("edge"));
        assert!(detail(&report, "stream.playback").contains("edge"));
        assert!(!has(&report, "stream.failure"));
        input.rows[6].uncertainty = Some(1);
        assert!(has(&evaluate(&input)?, "stream.clock"));
        input.rows[6].uncertainty = Some(0);
        assert_eq!(evaluate(&input)?, unaffected);
        input.rows[6].uncertainty = Some(2);
        input.rows[6].known = 25;
        assert_eq!(evaluate(&input)?, unaffected);
        input.rows[6].known = known;
        input.rows[6].signal.generation = 77;
        assert_eq!(evaluate(&input)?, unaffected);
    }
    Ok(())
}

#[test]
fn late_heartbeat_preserves_the_receipt_and_the_missed_deadline() -> Result<()> {
    let mut input = healthy();
    input.rows[2].known = 15;
    input.earlier.push(Cut {
        event: 10,
        known: 11,
    });
    let late = evaluate(&input)?;
    assert_eq!(late.decision, Decision::Hold);
    assert!(detail(&late, "stream.heartbeat_gap").contains("event 10"));
    assert!(detail(&late, "stream.playback").contains("early-pulse"));
    assert!(has(&late, "stream.late"));
    assert!(!has(&late, "stream.sequence_gap"));
    assert_eq!(metric(&late, "Missing heartbeats"), "1 of 2 due");
    assert!(detail(&late, "stream.earlier").contains("missed heartbeat"));
    input.rows[2].known = 11;
    input.rows[1].known = 15;
    let backfilled_sample = evaluate(&input)?;
    assert_eq!(backfilled_sample.decision, Decision::Clear);
    assert!(!has(&backfilled_sample, "stream.sample_gap"));
    assert!(!has(&backfilled_sample, "stream.heartbeat_gap"));
    assert!(has(&backfilled_sample, "stream.late"));
    assert!(detail(&backfilled_sample, "stream.earlier").contains("missed sample"));
    Ok(())
}

#[test]
fn duplicate_heartbeat_receipts_use_the_earliest_valid_delivery() -> Result<()> {
    let mut input = healthy();
    let mut late = input.rows[2].clone();
    late.id = "alphabetically-first".into();
    late.known = 15;
    input.rows.insert(0, late);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Clear);
    assert!(has(&report, "stream.duplicate"));
    assert!(!has(&report, "stream.heartbeat_gap"));
    assert_eq!(metric(&report, "Accepted records"), "6");
    Ok(())
}

#[test]
fn a_new_id_cannot_reinstate_a_disputed_slot_or_taint_a_new_epoch() -> Result<()> {
    let mut input = example("restart")?;
    let mut contradiction = input.rows[1].clone();
    contradiction.state = Some(State::Down);
    let mut alias = contradiction.clone();
    alias.id = "other-id".into();
    input.rows.extend([contradiction, alias]);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Hold);
    assert!(!has(&report, "stream.failure"));
    assert!(detail(&report, "stream.conflict").contains("other-id"));
    assert_eq!(metric(&report, "Missing samples"), "1 of 2 due");
    assert!(detail(&report, "stream.current").contains("Fresh up"));
    Ok(())
}

fn incident_signal() -> Result<Input> {
    let mut input = example("brief-outage")?;
    let mut reading = input.rows[1].clone();
    reading.kind = Kind::Update;
    reading.counter = None;
    input.rows = vec![reading];
    input.stop = 30;
    input.heartbeat_period = None;
    input.cut = Cut {
        event: 12,
        known: 13,
    };
    input.earlier.clear();
    input.alarms.truncate(1);
    Ok(input)
}

fn competing_update(input: &Input, event: u32, known: u32) -> Row {
    Row {
        id: "other".into(),
        event,
        known,
        state: Some(State::Up),
        ..input.rows[0].clone()
    }
}

fn marker(input: &Input, event: u32, uncertainty: Option<u32>) -> Row {
    Row {
        id: "epoch".into(),
        kind: Kind::Restart,
        state: None,
        seq: None,
        event,
        known: 11,
        uncertainty,
        ..input.rows[0].clone()
    }
}

fn assert_unresolved_slot(input: &Input) -> Result<()> {
    let report = evaluate(input)?;
    validate_witnesses(input, &report);
    assert_eq!(report.decision, Decision::Hold);
    assert!(has(&report, "stream.conflict"));
    assert!(!has(&report, "stream.failure"));
    assert_eq!(metric(&report, "Down readings"), "0");
    let replay = Replay::at(input, input.cut);
    assert!(replay.failures.is_empty());
    assert!(replay.failure_witnesses.is_empty());
    assert_eq!(replay.alarms.len(), 1);
    Ok(())
}

#[test]
fn a_restart_must_be_strictly_between_both_complete_event_windows() -> Result<()> {
    let mut input = incident_signal()?;
    input.rows.push(competing_update(&input, 8, 8));
    for (event, uncertainty) in [
        (9, Some(2)),
        (9, Some(1)),
        (8, Some(0)),
        (10, Some(0)),
        (9, None),
    ] {
        input.rows.push(marker(&input, event, uncertainty));
        assert_unresolved_slot(&input)?;
        let report = evaluate(&input)?;
        assert!(detail(&report, "stream.clock").contains("epoch"));
        input.rows.reverse();
        let reversed = evaluate(&input)?;
        assert_eq!(report.summary, reversed.summary);
        assert_eq!(report.metrics, reversed.metrics);
        input.rows.reverse();
        input.rows.pop();
    }
    input.rows.push(marker(&input, 9, Some(0)));
    let separate = evaluate(&input)?;
    assert_eq!(separate.decision, Decision::Block);
    assert_eq!(metric(&separate, "Down readings"), "1");
    assert!(!has(&separate, "stream.conflict"));
    // A precise marker cannot separate overlapping observation bounds either.
    input.rows[1].known = 9;
    input.rows[1].uncertainty = Some(1);
    assert_unresolved_slot(&input)?;
    input.rows[1].event = 5;
    input.rows[2].event = 8;
    input.rows[2].uncertainty = Some(1);
    assert_eq!(evaluate(&input)?.decision, Decision::Block);
    Ok(())
}

#[test]
fn a_later_restart_can_only_separate_claims_at_a_successor_cut() -> Result<()> {
    let mut input = incident_signal()?;
    input.rows.push(competing_update(&input, 8, 8));
    let before = evaluate(&input)?;
    let mut restart = marker(&input, 9, Some(0));
    restart.known = 14;
    input.rows.push(restart);
    assert_eq!(evaluate(&input)?, before);
    assert_unresolved_slot(&input)?;
    input.earlier.push(input.cut);
    input.cut.known = 14;
    let after = evaluate(&input)?;
    assert_eq!(after.decision, Decision::Block);
    assert_eq!(detail(&after, "stream.earlier"), before.summary);
    input.rows[2].signal.generation = 77;
    assert_unresolved_slot(&input)?;
    input.rows[2].signal = input.signal.clone();
    let mut conflicting_marker = input.rows[2].clone();
    conflicting_marker.event = 7;
    input.rows.push(conflicting_marker);
    assert_unresolved_slot(&input)?;
    Ok(())
}

#[test]
fn an_incompatible_known_slot_claim_cannot_disappear_with_its_clock_bound() -> Result<()> {
    for same_id in [false, true] {
        for uncertainty in [None, Some(0), Some(1), Some(3), Some(u32::MAX)] {
            let mut input = incident_signal()?;
            let mut contender = competing_update(&input, 10, 12);
            contender.uncertainty = uncertainty;
            if same_id {
                contender.id = input.rows[0].id.clone();
            }
            input.rows.push(contender);
            assert_unresolved_slot(&input)?;
            let report = evaluate(&input)?;
            let finding = report
                .findings
                .iter()
                .find(|f| f.id == "stream.conflict")
                .expect("two conflicting claims");
            for pointer in ["/input/rows/0", "/input/rows/1"] {
                assert!(finding.witnesses.iter().any(|w| w == pointer));
            }
        }
    }
    Ok(())
}

#[test]
fn clock_limited_claims_can_veto_only_their_own_visible_sequence() -> Result<()> {
    let mut input = incident_signal()?;
    let clean = evaluate(&input)?;
    let mut contender = competing_update(&input, 10, 14);
    contender.uncertainty = None;
    input.rows.push(contender);
    assert_eq!(evaluate(&input)?, clean);
    input.rows[1].known = 12;
    input.rows[1].signal.generation = 2;
    assert_eq!(evaluate(&input)?.decision, Decision::Block);
    input.rows[1].signal = input.signal.clone();
    input.rows[1].seq = Some(2);
    let separate = evaluate(&input)?;
    assert_eq!(separate.decision, Decision::Block);
    assert!(has(&separate, "stream.clock"));
    assert_eq!(metric(&separate, "Accepted records"), "1");
    input.rows[1].seq = Some(1);
    input.rows[1].event = 13;
    input.rows[1].known = 13;
    input.rows[1].uncertainty = Some(0);
    assert_eq!(evaluate(&input)?, clean);
    input.rows[1].uncertainty = Some(1);
    assert_unresolved_slot(&input)?;
    Ok(())
}

#[test]
fn uncertain_restart_cannot_reinstate_a_slot_disputed_by_receipt_id() -> Result<()> {
    let mut input = incident_signal()?;
    let other = competing_update(&input, 8, 8);
    let mut contested = other.clone();
    contested.state = Some(State::Down);
    input.rows.extend([other, contested]);
    input.rows.push(marker(&input, 9, Some(2)));
    assert_unresolved_slot(&input)?;
    input.rows[3].uncertainty = Some(0);
    assert_eq!(evaluate(&input)?.decision, Decision::Block);
    Ok(())
}

#[test]
fn an_unresolved_slot_cannot_supply_an_alarm_link_or_hide_a_separate_failure() -> Result<()> {
    let mut input = incident_signal()?;
    let mut contender = competing_update(&input, 10, 12);
    contender.uncertainty = None;
    input.rows.push(contender);
    let mut alarm = input.alarms[0].clone();
    alarm.id = "external2".into();
    input.alarms.push(alarm);
    let grouped = evaluate(&input)?;
    assert!(detail(&grouped, "stream.alarm_group").contains("No admitted down"));
    let mut independent = input.rows[0].clone();
    independent.id = "independent".into();
    independent.event = 6;
    independent.known = 7;
    independent.seq = Some(9);
    input.rows.push(independent);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Block);
    assert_eq!(metric(&report, "Down readings"), "1");
    assert!(detail(&report, "stream.failure").contains("independent"));
    assert!(!detail(&report, "stream.failure").contains("outage at 10"));
    assert!(detail(&report, "stream.alarm_group").contains("No admitted down"));
    Ok(())
}

#[test]
fn agreeing_snapshots_use_the_strongest_bound_independently_of_names() -> Result<()> {
    for (precise, broad) in [("a", "z"), ("z", "a")] {
        let mut input = healthy();
        input.stop = 30;
        input.sample_period = Some(20);
        input.heartbeat_period = None;
        input.max_age = 2;
        input.cut = Cut {
            event: 12,
            known: 12,
        };
        let exact = Row {
            id: precise.into(),
            event: 10,
            known: 12,
            ..input.rows[0].clone()
        };
        let less_precise = Row {
            id: broad.into(),
            uncertainty: Some(1),
            ..exact.clone()
        };
        input.rows = vec![exact, less_precise];
        for _ in 0..2 {
            let report = evaluate(&input)?;
            assert_eq!(report.decision, Decision::Clear);
            assert!(
                detail(&report, "stream.current").contains(&format!("up at 10 from {precise}"))
            );
            let selected = Replay::at(&input, input.cut).last.expect("precise support");
            assert_eq!(selected.1.uncertainty, Some(0));
            assert_eq!(selected.1.id, precise);
            input.rows.reverse();
        }
        input.rows.remove(0);
        let limited = evaluate(&input)?;
        assert_eq!(limited.decision, Decision::Hold);
        assert!(detail(&limited, "stream.current").contains("between 9 and 11"));
        input.max_age = 3;
        let qualified = evaluate(&input)?;
        assert_eq!(qualified.decision, Decision::Clear);
        assert!(detail(&qualified, "stream.current").contains("Fresh up between 9 and 11"));
    }
    Ok(())
}

#[test]
fn a_heartbeat_must_be_timely_for_the_earliest_possible_source_time() -> Result<()> {
    let mut input = healthy();
    input.mode = Mode::OnChange;
    input.sample_period = None;
    input.max_age = 10;
    input.cut = Cut { event: 6, known: 6 };
    let mut heartbeat = input.rows[2].clone();
    heartbeat.event = 5;
    heartbeat.known = 6;
    heartbeat.seq = Some(1);
    heartbeat.uncertainty = Some(1);
    input.rows.truncate(1);
    input.rows.push(heartbeat);
    let uncertain = evaluate(&input)?;
    assert_eq!(uncertain.decision, Decision::Hold);
    assert!(has(&uncertain, "stream.liveness"));
    assert!(has(&uncertain, "stream.clock"));
    assert!(!has(&uncertain, "stream.late"));
    assert!(!has(&uncertain, "stream.heartbeat_gap"));
    input.grace = 2;
    let timely = evaluate(&input)?;
    assert_eq!(timely.decision, Decision::Clear);
    assert!(!has(&timely, "stream.liveness"));
    input.grace = 1;
    input.rows[1].uncertainty = Some(0);
    assert_eq!(evaluate(&input)?.decision, Decision::Clear);
    input.rows[1].uncertainty = Some(1);
    input.rows[1].known = 8;
    input.cut.known = 8;
    let late = evaluate(&input)?;
    assert!(has(&late, "stream.liveness"));
    assert!(has(&late, "stream.late"));
    assert!(!has(&late, "stream.clock"));
    Ok(())
}

#[test]
fn a_positive_health_question_and_unknown_cause_survive_both_grades() -> Result<()> {
    for input in [healthy(), incident_signal()?] {
        let report = evaluate(&input)?;
        assert_eq!(
            report.title,
            "Was this signal healthy throughout the review window?"
        );
        assert_eq!(metric(&report, "Cause"), "Unknown");
        assert!(detail(&report, "stream.cause").contains("cause remains unknown"));
        assert_eq!(metric(&report, "Notifications"), "None");
    }
    Ok(())
}

#[test]
fn external_alarm_labels_keep_delimiters_inside_one_identifier() -> Result<()> {
    let mut input = incident_signal()?;
    input.alarms[0].id = "A, B".into();
    let mut other = input.alarms[0].clone();
    other.id = "C".into();
    input.alarms.push(other);
    let pair = evaluate(&input)?;
    assert!(detail(&pair, "stream.alarm_group").contains("\"A, B\", C"));
    assert!(detail(&pair, "stream.alarms").contains("\"A, B\""));
    let mut first = input.alarms[0].clone();
    first.id = "A".into();
    input.alarms[0].id = "B".into();
    input.alarms.push(first);
    let triple = evaluate(&input)?;
    assert!(detail(&triple, "stream.alarm_group").contains("A, B, C"));
    assert_ne!(
        detail(&triple, "stream.alarm_group"),
        detail(&pair, "stream.alarm_group")
    );
    input.alarms.truncate(1);
    input.alarms[0].id = "A\"B\\C".into();
    let separate = evaluate(&input)?;
    assert!(detail(&separate, "stream.alarm_unmatched").contains("\"A\\\"B\\\\C\""));
    input.alarms.push(input.alarms[0].clone());
    assert!(detail(&evaluate(&input)?, "stream.duplicate").contains("\"A\\\"B\\\\C\""));
    Ok(())
}

#[test]
fn maximum_quoted_alarm_groups_fit_the_report_budget_without_truncation() -> Result<()> {
    let mut input = incident_signal()?;
    input.rows.resize(48, input.rows[0].clone());
    input.alarms.resize(24, input.alarms[0].clone());
    for (i, row) in input.rows.iter_mut().enumerate() {
        row.id = format!("{i:064}");
        row.seq = Some(i as u64);
    }
    for (i, alarm) in input.alarms.iter_mut().enumerate() {
        alarm.id = format!("{i:02}{}", "\u{ad}".repeat(31));
        assert_eq!(alarm.id.len(), 64);
    }
    let report = evaluate(&input)?;
    validate_witnesses(&input, &report);
    let group = detail(&report, "stream.alarm_group");
    for alarm in &input.alarms {
        assert!(group.contains(&alarm_label(&alarm.id)));
    }
    for row in &input.rows {
        assert!(group.contains(&row.id));
    }
    assert_eq!(metric(&report, "Down readings"), "48");
    Ok(())
}

#[test]
fn names_containing_times_or_delimiters_do_not_mimic_another_failure() -> Result<()> {
    let mut one = incident_signal()?;
    one.rows[0].id = "east at 9, west".into();
    let single = evaluate(&one)?;
    let mut two = one.clone();
    two.sequenced = false;
    two.rows[0].seq = None;
    two.rows[0].id = "west".into();
    two.rows.push(Row {
        id: "east".into(),
        event: 9,
        ..two.rows[0].clone()
    });
    let pair = evaluate(&two)?;
    assert_eq!(metric(&single, "Down readings"), "1");
    assert_eq!(metric(&pair, "Down readings"), "2");
    assert_ne!(
        detail(&single, "stream.failure"),
        detail(&pair, "stream.failure")
    );
    for field in ["stream.failure", "stream.playback", "stream.current"] {
        assert!(
            detail(&single, field).contains("\"east at 9, west\""),
            "{field}"
        );
    }
    assert!(single.summary.contains("\"east at 9, west\""));
    assert!(detail(&pair, "stream.failure").contains("east at 9, west at 10"));
    one.rows[0].id = "east, west".into();
    one.alarms.push(Alarm {
        id: "other".into(),
        ..one.alarms[0].clone()
    });
    two.alarms = one.alarms.clone();
    let single = evaluate(&one)?;
    let pair = evaluate(&two)?;
    assert!(detail(&single, "stream.alarm_group").contains("\"east, west\""));
    assert!(detail(&pair, "stream.alarm_group").contains("east, west"));
    assert_ne!(
        detail(&single, "stream.alarm_group"),
        detail(&pair, "stream.alarm_group")
    );
    one.rows[0].id = "x\"y\\z".into();
    one.rows.push(one.rows[0].clone());
    let repeated = evaluate(&one)?;
    assert!(detail(&repeated, "stream.duplicate").contains("\"x\\\"y\\\\z\""));
    validate_witnesses(&one, &repeated);
    Ok(())
}

#[test]
fn maximum_escaped_reading_ids_keep_every_source_row() -> Result<()> {
    let mut input = incident_signal()?;
    input.rows.resize(48, input.rows[0].clone());
    input.alarms.resize(24, input.alarms[0].clone());
    for (i, row) in input.rows.iter_mut().enumerate() {
        row.seq = Some(i as u64);
        row.id = format!("{i:02}{}", "\"".repeat(62));
        assert_eq!(row.id.len(), 64);
    }
    for (i, alarm) in input.alarms.iter_mut().enumerate() {
        alarm.id = format!("{i:02}{}", "\u{ad}".repeat(31));
    }
    let raw = crate::encode("stream", &input)?;
    let crate::Product::Review(item) = crate::analyze(&raw, crate::Mode::Inspect, &[])? else {
        panic!()
    };
    item.validate(&raw)?;
    let report = item.assessment;
    validate_witnesses(&input, &report);
    assert_eq!(metric(&report, "Down readings"), "48");
    for row in input.rows {
        let id = reading_label(&row.id);
        assert!(detail(&report, "stream.alarm_group").contains(&id));
        assert!(detail(&report, "stream.failure").contains(&id));
    }
    Ok(())
}
