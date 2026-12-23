use super::*;

fn record_paths(finding: &Finding) -> Vec<&str> {
    finding
        .witnesses
        .iter()
        .map(String::as_str)
        .filter(|p| p.contains("/rows/") || p.contains("/alarms/"))
        .collect()
}

// The small incident guide's two unsequenced updates, with edge-down set to up.
fn overlapping_updates() -> Result<incident::Input> {
    let mut card = incident::example("shared-window")?;
    let x = &mut card.stream;
    x.sequenced = false;
    x.heartbeat_period = None;
    x.receipt_error_seconds = None;
    x.cut = Cut {
        event: 12,
        known: 13,
    };
    x.earlier.clear();
    x.alarms.truncate(1);
    let mut down = x.rows[1].clone();
    down.seq = None;
    let up = Row {
        id: "edge-down".into(),
        uncertainty: Some(1),
        state: Some(State::Up),
        counter: None,
        ..down.clone()
    };
    x.rows = vec![down, up];
    Ok(card)
}

#[test]
fn equal_nominal_times_preserve_a_proven_link_and_an_unresolved_latest_state() -> Result<()> {
    let mut card = overlapping_updates()?;
    let group = "incident.group.morning-application";
    for down_index in [0, 1] {
        let wire = serde_json::from_slice(&crate::encode("incident", &card)?)?;
        let r = inspect_wire(&wire)?.assessment;
        assert_eq!(r.decision, Decision::Block);
        assert_eq!(metric(&r, "Signal decision"), "Block");
        for label in [
            "Down readings",
            "Linked client observations",
            "Linked down readings",
            "Linked external alarms",
        ] {
            assert_eq!(metric(&r, label), "1");
        }
        assert_eq!(finding(&r, "stream.current").decision, Decision::Hold);
        assert!(!has(&r, "stream.conflict"));
        assert!(!has(&r, "incident.uncertain.morning-application"));
        assert_eq!(
            record_paths(finding(&r, "stream.clock")),
            ["/input/stream/rows/0", "/input/stream/rows/1"]
        );
        let down = format!("/input/stream/rows/{down_index}");
        assert_eq!(record_paths(finding(&r, "stream.failure")), [down.as_str()]);
        assert_eq!(
            record_paths(finding(&r, group)),
            [down.as_str(), "/input/stream/alarms/0"]
        );
        card.stream.rows.reverse();
    }

    // Before the shared clock settles, the up cannot dispute the exact down.
    card.stream.cut.known = 12;
    let earlier = evaluate(&card.stream)?;
    assert_eq!(earlier.decision, Decision::Block);
    assert_eq!(metric(&earlier, "Accepted records"), "1");
    assert_eq!(finding(&earlier, "stream.current").decision, Decision::Hold);
    card.stream.earlier.push(card.stream.cut);
    card.stream.cut.known = 13;
    let both = evaluate(&card.stream)?;
    assert_eq!(finding(&both, "stream.earlier").detail, earlier.summary);
    assert_eq!(metric(&both, "Accepted records"), "2");
    assert_eq!(metric(&both, "Measured zeros"), "1");

    let later = Row {
        id: "recovered".into(),
        event: 12,
        uncertainty: Some(0),
        ..card.stream.rows[1].clone()
    };
    card.stream.rows.push(later);
    let recovered = incident::evaluate(&card)?;
    assert_eq!(
        finding(&recovered, "stream.current").decision,
        Decision::Clear
    );
    assert_eq!(metric(&recovered, "Signal decision"), "Block");
    assert_eq!(metric(&recovered, "Linked down readings"), "1");
    Ok(())
}

#[test]
fn proven_simultaneity_and_disputed_ids_or_slots_still_quarantine_the_down() -> Result<()> {
    for dispute in ["exact", "id", "slot"] {
        let mut card = overlapping_updates()?;
        let [down, up] = card.stream.rows.as_mut_slice() else {
            anyhow::bail!("Expected the two guide readings")
        };
        match dispute {
            "exact" => up.uncertainty = Some(0),
            "id" => up.id.clone_from(&down.id),
            _ => {
                down.seq = Some(1);
                up.seq = Some(1);
            }
        }
        let r = incident::evaluate(&card)?;
        assert_eq!(r.decision, Decision::Block);
        assert_eq!(metric(&r, "Signal decision"), "Hold");
        assert_eq!(metric(&r, "Down readings"), "0");
        assert_eq!(metric(&r, "Linked down readings"), "0");
        assert_eq!(metric(&r, "Linked external alarms"), "0");
        assert!(!has(&r, "stream.failure"));
        assert_eq!(
            record_paths(finding(&r, "stream.conflict")),
            ["/input/stream/rows/0", "/input/stream/rows/1"]
        );
    }
    Ok(())
}

#[test]
fn an_independent_counter_at_the_same_nominal_time_cannot_hide_a_decrease() -> Result<()> {
    let mut x = overlapping_updates()?.stream;
    x.alarms.clear();
    x.rows[0].state = Some(State::Up);
    x.rows[0].counter = Some(9);
    x.rows[1].counter = Some(0);
    x.rows.push(Row {
        id: "later".into(),
        event: 12,
        counter: Some(5),
        ..x.rows[0].clone()
    });
    for _ in 0..2 {
        let r = evaluate(&x)?;
        assert!(!has(&r, "stream.conflict"));
        assert!(has(&r, "stream.clock"));
        assert_eq!(metric(&r, "Measured zeros"), "1");
        assert_eq!(
            record_paths(finding(&r, "stream.counter_reset")),
            ["/input/rows/0", "/input/rows/2"]
        );
        x.rows.reverse();
    }
    Ok(())
}

fn add_edge(x: &mut Input, alarm: bool, uncertainty: Option<u32>) {
    if alarm {
        x.alarms.push(Alarm {
            id: "edge".into(),
            signal: x.signal.clone(),
            start: 9,
            end: 21,
            known: 23,
            uncertainty,
        });
    } else {
        x.rows.push(Row {
            id: "edge".into(),
            event: 21,
            known: 23,
            uncertainty,
            state: Some(State::Down),
            ..x.rows[0].clone()
        });
    }
}

#[test]
fn losing_the_source_bound_cannot_turn_a_visible_clock_gap_into_clear() -> Result<()> {
    for alarm in [false, true] {
        let mut x = example("measured-zero")?;
        let (field, index, path, ledger) = if alarm {
            ("alarms", 0, "/input/alarms/0", "stream.alarms")
        } else {
            ("rows", 6, "/input/rows/6", "stream.playback")
        };
        let before = Cut {
            event: 20,
            known: 22,
        };
        let clean = Replay::at(&x, before).summary(before);
        x.earlier.push(before);
        let baseline = evaluate(&x)?;
        assert_eq!(baseline.decision, Decision::Clear);
        add_edge(&mut x, alarm, Some(0));
        assert_eq!(evaluate(&x)?, baseline);
        let mut wire: Value = serde_json::from_slice(&crate::encode("stream", &x)?)?;
        for bound in [Some(json!(1)), Some(Value::Null), None] {
            let item = &mut wire["input"][field][index];
            if let Some(value) = bound {
                item["uncertainty"] = value;
            } else {
                item.as_object_mut().unwrap().remove("uncertainty");
            }
            let r = inspect_wire(&wire)?.assessment;
            assert_eq!(r.decision, Decision::Hold);
            assert_eq!(metric(&r, "History"), "partial");
            assert_eq!(metric(&r, "Accepted records"), "6");
            assert_eq!(metric(&r, "Down readings"), "0");
            assert_eq!(metric(&r, "Measured zeros"), "1");
            assert_eq!(metric(&r, "Alarm groups"), "0");
            assert_eq!(finding(&r, "stream.earlier").detail, clean);
            assert_eq!(record_paths(finding(&r, "stream.clock")), [path]);
            assert!(record_paths(finding(&r, ledger)).contains(&path));
            assert_eq!(
                finding(&r, "stream.current").decision,
                if alarm {
                    Decision::Clear
                } else {
                    Decision::Hold
                }
            );
            assert!(!has(&r, "stream.failure"));
            assert!(!has(&r, "stream.alarm_unmatched"));
        }
        wire["input"][field][index]["known"] = json!(25);
        assert_eq!(inspect_wire(&wire)?.assessment, baseline);
        wire["input"][field][index]["known"] = json!(23);
        wire["input"][field][index]["signal"]["generation"] = json!(2);
        assert_eq!(inspect_wire(&wire)?.assessment, baseline);
    }
    Ok(())
}

#[test]
fn unbounded_boundary_receipts_neither_link_nor_erase_an_independent_link() -> Result<()> {
    let mut card = incident::example("shared-window")?;
    card.stream.alarms.truncate(1);
    add_edge(&mut card.stream, false, None);
    add_edge(&mut card.stream, true, None);
    let r = incident::evaluate(&card)?;
    assert_eq!(metric(&r, "Signal decision"), "Block");
    assert_eq!(metric(&r, "Down readings"), "1");
    assert_eq!(metric(&r, "Linked down readings"), "1");
    assert_eq!(metric(&r, "Linked external alarms"), "1");
    assert_eq!(
        record_paths(finding(&r, "stream.clock")),
        ["/input/stream/rows/5", "/input/stream/alarms/1"]
    );
    assert_eq!(
        record_paths(finding(&r, "incident.group.morning-application")),
        ["/input/stream/rows/1", "/input/stream/alarms/0"]
    );
    card.stream.alarms.remove(0);
    let r = incident::evaluate(&card)?;
    assert_eq!(metric(&r, "Linked down readings"), "1");
    assert_eq!(metric(&r, "Linked external alarms"), "0");
    card.stream.rows.remove(1);
    let r = incident::evaluate(&card)?;
    assert_eq!(r.decision, Decision::Block);
    assert_eq!(metric(&r, "Signal decision"), "Hold");
    assert_eq!(metric(&r, "Down readings"), "0");
    assert_eq!(metric(&r, "Linked client observations"), "0");
    assert!(!has(&r, "incident.uncertain.morning-application"));
    Ok(())
}

fn restart_at_boundary() -> Result<Input> {
    let mut x = example("measured-zero")?;
    x.start = 10;
    x.stop = 30;
    x.mode = Mode::OnChange;
    x.sample_period = None;
    x.cut.known = 22;
    let snapshot = Row {
        event: 10,
        known: 10,
        counter: Some(9),
        ..x.rows[0].clone()
    };
    let restart = Row {
        id: "restart".into(),
        kind: Kind::Restart,
        event: 11,
        known: 13,
        uncertainty: Some(2),
        counter: None,
        state: None,
        ..snapshot.clone()
    };
    let update = Row {
        kind: Kind::Update,
        seq: Some(1),
        ..x.rows[3].clone()
    };
    let heartbeat = Row {
        seq: Some(2),
        ..x.rows[4].clone()
    };
    x.rows = vec![snapshot, restart, update, heartbeat];
    Ok(x)
}

#[test]
fn widening_a_restart_across_start_cannot_restore_a_baseline_or_prove_a_drop() -> Result<()> {
    for bound in [Some(1), Some(2), None] {
        let mut x = restart_at_boundary()?;
        x.rows[1].uncertainty = bound;
        let wire = serde_json::from_slice(&crate::encode("stream", &x)?)?;
        let r = inspect_wire(&wire)?.assessment;
        assert_eq!(r.decision, Decision::Hold);
        assert_eq!(finding(&r, "stream.current").decision, Decision::Hold);
        assert_eq!(has(&r, "stream.restart"), bound == Some(1));
        assert_eq!(has(&r, "stream.liveness"), bound.is_none());
        assert_eq!(metric(&r, "Missing heartbeats"), "0 of 1 due");
        assert!(!has(&r, "stream.counter_reset"));
        assert_eq!(
            record_paths(finding(&r, "stream.clock")),
            ["/input/rows/0", "/input/rows/1", "/input/rows/2"]
        );
        x.rows.reverse();
        let reversed = evaluate(&x)?;
        assert_eq!(reversed.metrics, r.metrics);
        assert_eq!(reversed.summary, r.summary);
    }
    Ok(())
}

#[test]
fn a_possible_restart_limits_only_the_counter_pairs_and_baselines_it_can_reach() -> Result<()> {
    let mut x = restart_at_boundary()?;
    x.rows.push(Row {
        id: "baseline".into(),
        event: 13,
        known: 14,
        counter: Some(7),
        ..x.rows[0].clone()
    });
    let touching = evaluate(&x)?;
    assert_eq!(
        finding(&touching, "stream.current").decision,
        Decision::Hold
    );
    assert!(!has(&touching, "stream.counter_reset"));
    x.rows[4].event = 14;
    let after = evaluate(&x)?;
    assert_eq!(finding(&after, "stream.current").decision, Decision::Clear);
    assert_eq!(
        record_paths(finding(&after, "stream.counter_reset")),
        ["/input/rows/2", "/input/rows/4"]
    );

    // This marker could coincide with the pulse even though the tick arrived.
    x.rows.push(Row {
        id: "later".into(),
        event: 21,
        known: 22,
        uncertainty: Some(1),
        ..x.rows[1].clone()
    });
    let late = evaluate(&x)?;
    assert_eq!(finding(&late, "stream.current").decision, Decision::Hold);
    assert_eq!(
        record_paths(finding(&late, "stream.liveness")),
        ["/input/rows/3", "/input/rows/5"]
    );
    assert_eq!(metric(&late, "Missing heartbeats"), "0 of 1 due");
    assert!(!has(&late, "stream.restart"));
    assert!(!has(&late, "stream.counter_reset"));
    Ok(())
}

#[test]
fn a_restart_cannot_reach_back_through_the_knowledge_cut_or_across_signals() -> Result<()> {
    let mut x = restart_at_boundary()?;
    x.rows[1].known = 23;
    let before = evaluate(&x)?;
    assert_eq!(finding(&before, "stream.current").decision, Decision::Clear);
    assert!(has(&before, "stream.counter_reset"));
    assert!(!has(&before, "stream.clock"));
    x.earlier.push(x.cut);
    x.cut.known = 23;
    let visible = evaluate(&x)?;
    assert_eq!(finding(&visible, "stream.earlier").detail, before.summary);
    assert_eq!(finding(&visible, "stream.current").decision, Decision::Hold);
    assert!(!has(&visible, "stream.counter_reset"));
    x.rows[1].signal.generation += 1;
    let foreign = evaluate(&x)?;
    assert!(has(&foreign, "stream.excluded"));
    assert!(has(&foreign, "stream.counter_reset"));
    assert_eq!(
        finding(&foreign, "stream.current").decision,
        Decision::Clear
    );
    x.rows[1].signal = x.signal.clone();
    x.rows[1].event = 7;
    x.rows[1].known = 22;
    x.cut = x.earlier.remove(0);
    assert_eq!(evaluate(&x)?, before);
    Ok(())
}

#[test]
fn an_unsettled_restart_cannot_certify_a_split_or_discard_an_earlier_failure() -> Result<()> {
    let mut card = incident::example("shared-window")?;
    let mut x = restart_at_boundary()?;
    x.signal = card.stream.signal.clone();
    for row in &mut x.rows {
        row.signal.clone_from(&x.signal);
    }
    x.rows[0].state = Some(State::Down);
    x.rows[1].event = 15;
    x.rows[1].known = 23;
    x.rows[1].uncertainty = Some(1);
    x.receipt_error_seconds = None;
    card.stream = x;
    for known in [23, 24] {
        card.stream.cut.known = known;
        let r = incident::evaluate(&card)?;
        assert_eq!(metric(&r, "Signal decision"), "Block");
        assert_eq!(metric(&r, "Down readings"), "1");
        assert_eq!(metric(&r, "Linked down readings"), "1");
        assert_eq!(finding(&r, "stream.current").decision, Decision::Hold);
        assert_eq!(has(&r, "stream.restart"), known == 24);
        assert_eq!(has(&r, "stream.clock"), known == 23);
        assert!(!has(&r, "stream.counter_reset"));
        assert!(!has(&r, "stream.liveness"));
        assert_eq!(
            record_paths(finding(&r, "stream.failure")),
            ["/input/stream/rows/0"]
        );
    }
    Ok(())
}

#[test]
fn failure_times_keep_the_admitted_source_interval_at_each_cut() -> Result<()> {
    let mut x = example("brief-outage")?;
    let exact = evaluate(&x)?;
    assert!(exact.summary.contains("Observed down at 10 from outage"));
    assert!(
        finding(&exact, "stream.failure")
            .detail
            .contains("outage at 10")
    );

    x.rows[1].uncertainty = Some(1);
    let wire = serde_json::from_slice(&crate::encode("stream", &x)?)?;
    let r = inspect_wire(&wire)?.assessment;
    assert_eq!(r.decision, Decision::Block);
    let observation = "Observed down in [9, 11] s from outage";
    assert!(r.summary.contains(observation));
    assert!(!r.summary.contains("Observed down at 10"));
    let failure = finding(&r, "stream.failure");
    assert!(failure.detail.contains("outage in [9, 11] s"));
    assert!(!failure.detail.contains("outage at 10"));
    assert_eq!(record_paths(failure), ["/input/rows/1"]);
    assert!(!finding(&r, "stream.earlier").detail.contains("outage"));

    x.earlier.push(Cut {
        event: 11,
        known: 12,
    });
    let later = evaluate(&x)?;
    let earlier = &finding(&later, "stream.earlier").detail;
    assert_eq!(earlier.matches(observation).count(), 1);
    assert!(!earlier.contains("Observed down at 10"));
    Ok(())
}

fn agreeing_snapshots() -> Result<Input> {
    let mut x = example("measured-zero")?;
    x.receipt_error_seconds = Some(1);
    x.heartbeat_period = None;
    x.sequenced = false;
    x.cut = Cut { event: 2, known: 3 };
    let a = Row {
        id: "A".into(),
        event: 1,
        known: 2,
        ..x.rows[0].clone()
    };
    let b = Row {
        id: "B".into(),
        event: 2,
        known: 3,
        ..a.clone()
    };
    x.rows = vec![a, b];
    Ok(x)
}

#[test]
fn an_unsettled_agreement_neither_ages_nor_refreshes_the_admitted_state() -> Result<()> {
    let mut x = agreeing_snapshots()?;
    let r = evaluate(&x)?;
    assert_eq!(r.decision, Decision::Hold);
    assert_eq!(finding(&r, "stream.history").decision, Decision::Hold);
    assert_eq!(metric(&r, "Accepted records"), "1");
    assert_eq!(metric(&r, "Current reading"), "Fresh up at 1 from A");
    assert_eq!(finding(&r, "stream.current").decision, Decision::Clear);
    assert_eq!(
        record_paths(finding(&r, "stream.current")),
        ["/input/rows/0"]
    );
    assert_eq!(record_paths(finding(&r, "stream.clock")), ["/input/rows/1"]);

    x.rows.reverse();
    assert_eq!(evaluate(&x)?.metrics, r.metrics);
    x.rows.reverse();
    x.earlier.push(x.cut);
    x.cut.known = 4;
    let settled = evaluate(&x)?;
    assert_eq!(settled.decision, Decision::Clear);
    assert_eq!(metric(&settled, "Current reading"), "Fresh up at 2 from B");
    assert_eq!(finding(&settled, "stream.earlier").detail, r.summary);

    x.cut = x.earlier.remove(0);
    x.max_age = 0;
    let stale = evaluate(&x)?;
    assert_eq!(finding(&stale, "stream.current").decision, Decision::Hold);
    assert!(metric(&stale, "Current reading").contains("Stale"));
    x.rows.remove(0);
    assert_eq!(metric(&evaluate(&x)?, "Current reading"), "Unknown state");
    Ok(())
}

#[test]
fn an_unsettled_opposite_state_or_restart_can_still_limit_freshness() -> Result<()> {
    for bound in [Some(0), Some(1), None] {
        let mut x = agreeing_snapshots()?;
        x.rows[1].uncertainty = bound;
        let agreement = evaluate(&x)?;
        assert_eq!(
            metric(&agreement, "Current reading"),
            "Fresh up at 1 from A"
        );
        assert_eq!(agreement.decision, Decision::Hold);

        x.rows[1].state = Some(State::Down);
        let opposite = evaluate(&x)?;
        assert_eq!(
            finding(&opposite, "stream.current").decision,
            Decision::Hold
        );
        assert_eq!(metric(&opposite, "Down readings"), "0");
        assert!(!has(&opposite, "stream.failure"));

        x.rows[1].kind = Kind::Restart;
        x.rows[1].state = None;
        let possible_restart = evaluate(&x)?;
        assert_eq!(
            finding(&possible_restart, "stream.current").decision,
            Decision::Hold
        );
        assert!(!has(&possible_restart, "stream.restart"));
    }

    let mut x = agreeing_snapshots()?;
    x.rows[1].state = Some(State::Down);
    x.rows[1].event = 0;
    let earlier = evaluate(&x)?;
    assert_eq!(
        finding(&earlier, "stream.current").decision,
        Decision::Clear
    );
    x.rows[1].uncertainty = Some(1);
    let touching = evaluate(&x)?;
    assert_eq!(
        finding(&touching, "stream.current").decision,
        Decision::Hold
    );
    x.rows[0].state = Some(State::Down);
    let same_down = evaluate(&x)?;
    assert_eq!(
        finding(&same_down, "stream.current").decision,
        Decision::Block
    );
    assert_eq!(metric(&same_down, "Down readings"), "1");
    assert_eq!(
        record_paths(finding(&same_down, "stream.failure")),
        ["/input/rows/0"]
    );
    Ok(())
}
