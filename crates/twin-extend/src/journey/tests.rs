use super::*;
use serde_json::json;

fn detail<'a>(report: &'a Assessment, id: &str) -> Result<&'a str> {
    report
        .findings
        .iter()
        .find(|f| f.id == id)
        .map(|f| f.detail.as_str())
        .ok_or_else(|| anyhow::anyhow!("Missing journey finding {id}"))
}

fn observation<'a>(input: &'a mut Input, id: &str) -> Result<&'a mut Observation> {
    input
        .observations
        .iter_mut()
        .find(|r| r.id == id)
        .ok_or_else(|| anyhow::anyhow!("Missing example observation {id}"))
}

fn verify_witnesses(input: &Input, report: &Assessment) {
    let document = json!({"format":"ntwin-extend/1","kind":"journey","input":input});
    assert!(report.findings.len() <= 512 && report.metrics.len() <= 20);
    let mut ids = BTreeSet::new();
    for f in &report.findings {
        assert!(ids.insert(&f.id));
        assert!((1..=64).contains(&f.witnesses.len()));
        for pointer in &f.witnesses {
            assert!(
                document.pointer(pointer).is_some(),
                "Missing witness {pointer}"
            );
        }
    }
}

#[test]
fn examples_grade_separately_and_round_trip() -> Result<()> {
    for (slug, _) in EXAMPLES {
        let input = example(slug)?;
        let serialized = serde_json::to_string(&input)?;
        let decoded: Input = serde_json::from_str(&serialized)?;
        let report = evaluate(&decoded)?;
        let expected = match *slug {
            "earlier-failure" | "wireless-retry" | "wan-path" => Decision::Block,
            "wired-pass" => Decision::Clear,
            _ => Decision::Hold,
        };
        assert_eq!(report.decision, expected, "{slug}");
        verify_witnesses(&input, &report);
    }
    assert!(example("unknown").is_err());
    Ok(())
}

#[test]
fn failure_survives_a_healthy_probe_and_later_client_success() -> Result<()> {
    let input = example("earlier-failure")?;
    let report = evaluate(&input)?;
    for (id, decision) in [
        ("morning", Decision::Block),
        ("monitor", Decision::Clear),
        ("retry", Decision::Clear),
    ] {
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.id == format!("journey-attempt-{id}") && f.decision == decision)
        );
    }
    assert!(report.summary.contains("Later pass retry"));
    assert!(report.summary.contains("before failure was transport"));
    assert!(
        report
            .summary
            .contains("first observed failure was application")
    );
    assert!(
        report
            .summary
            .contains("last observed stage was application")
    );
    assert!(report.next.contains("egress") && report.next.contains("branch-a"));
    assert!(detail(&report, "journey-attempt-monitor")?.contains("branch-b"));
    Ok(())
}

#[test]
fn monitor_failure_cannot_be_attributed_to_a_client() -> Result<()> {
    let mut input = example("earlier-failure")?;
    observation(&mut input, "morning-application")?.outcome = Outcome::Pass;
    observation(&mut input, "monitor-application")?.outcome = Outcome::Fail;
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Clear);
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.id == "journey-attempt-monitor" && f.decision == Decision::Block)
    );
    input.attempts.retain(|a| a.kind == Kind::Synthetic);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Hold);
    assert!(detail(&report, "journey-no-client")?.contains("synthetic"));
    Ok(())
}

#[test]
fn matching_attempt_requires_identity_observer_and_a_contained_interval() -> Result<()> {
    for dimension in 0..10 {
        let mut input = example("earlier-failure")?;
        let r = observation(&mut input, "morning-application")?;
        match dimension {
            0 => r.scope = None,
            1 => r.observer = None,
            2 => r.from_us = None,
            3 => r.until_us = Some(2001),
            4 => r.attempt = "orphan".into(),
            5 => {
                r.from_us = Some(900);
                r.until_us = Some(1000);
            }
            _ => {
                let scope = r
                    .scope
                    .as_mut()
                    .ok_or_else(|| anyhow::anyhow!("Missing scope"))?;
                match dimension {
                    6 => scope.realm = "other-tenant".into(),
                    7 => scope.subject = "desk-4-v3".into(),
                    8 => scope.service = "orders-write-v1".into(),
                    _ => scope.vantage = "branch-b".into(),
                }
            }
        }
        let report = evaluate(&input)?;
        assert_eq!(report.decision, Decision::Hold, "dimension {dimension}");
        assert!(report.next.contains("application"));
    }
    Ok(())
}

#[test]
fn contradictory_outcomes_and_missing_earlier_samples_retain_direct_failure() -> Result<()> {
    let mut input = example("earlier-failure")?;
    input.observations.retain(|r| r.id != "morning-transport");
    let direct = observation(&mut input, "morning-application")?;
    direct.sent = None;
    direct.lost = None;
    let mut contrary = direct.clone();
    contrary.id = "other".into();
    contrary.observer = Some("alternate".into());
    contrary.outcome = Outcome::Pass;
    contrary.sent = Some(10);
    contrary.lost = Some(0);
    input.observations.push(contrary);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Block);
    assert!(detail(&report, "journey-stage-morning-application")?.contains("Conflicting"));
    assert!(report.summary.contains("before failure was DNS"));
    assert!(report.next.contains("transport"));
    Ok(())
}

#[test]
fn nearest_gap_and_next_observation_are_access_specific() -> Result<()> {
    for (slug, missing, source) in [
        ("wired-assignment", "authorization", "VLAN"),
        ("wireless-retry", "authentication", "controller"),
        ("wan-path", "path", "egress"),
    ] {
        let report = evaluate(&example(slug)?)?;
        assert!(
            report.next.contains(missing) && report.next.contains(source),
            "{slug} {}",
            report.next
        );
    }
    let mut wired = example("wired-pass")?;
    observation(&mut wired, "desk-policy")?.outcome = Outcome::Fail;
    let report = evaluate(&wired)?;
    assert_eq!(report.decision, Decision::Block);
    assert!(report.next.contains("authorization"));
    assert!(report.summary.contains("before failure was VLAN"));
    assert!(
        report
            .summary
            .contains("last observed stage was application")
    );
    Ok(())
}

#[test]
fn unrelated_rows_cannot_supply_or_contradict_a_result() -> Result<()> {
    let mut input = example("wired-pass")?;
    let mut extraneous = observation(&mut input, "desk-transport")?.clone();
    extraneous.id = "unrelated".into();
    extraneous.outcome = Outcome::Fail;
    extraneous.stage = Stage::Roam;
    input.observations.push(extraneous);
    let mut note = example("short-capture")?.packets.remove(0);
    note.attempt = "desk".into();
    note.at_us = Some(2000);
    input.packets.push(note);
    assert_eq!(evaluate(&input)?.decision, Decision::Clear);
    input.observations.retain(|r| r.id != "desk-transport");
    assert_eq!(evaluate(&input)?.decision, Decision::Hold);
    Ok(())
}

#[test]
fn packets_never_fill_stage_gaps_and_limits_remain_visible() -> Result<()> {
    let mut input = example("short-capture")?;
    let report = evaluate(&input)?;
    let note = detail(&report, "journey-packet-note-3")?;
    for value in [
        "1248",
        "10 µs",
        "orders-only",
        "archived-view",
        "branch-link-1",
        "Dropped 0",
        "32 of 96",
        "truncated",
    ] {
        assert!(note.contains(value), "{value}");
    }
    input.packets[0].captured_bytes = Some(96);
    assert_eq!(evaluate(&input)?.decision, Decision::Hold);
    input.packets[0].truncated = Some(false);
    assert_eq!(evaluate(&input)?.decision, Decision::Clear);
    for variation in 0..14 {
        let mut partial = input.clone();
        let p = &mut partial.packets[0];
        match variation {
            0 => p.resolution_us = None,
            1 => p.dropped = Some(1),
            2 => p.dropped = None,
            3 => p.filter = None,
            4 => p.offset = None,
            5 => p.at_us = Some(1991),
            6 => p.interface = None,
            7 => p.format = PacketFormat::Unsupported,
            8 => p.scope = None,
            9 => p.observer = None,
            10 => p.captured_bytes = Some(10),
            11 => p.truncated = None,
            12 => p.original_bytes = None,
            _ => p.at_us = None,
        }
        assert_eq!(
            evaluate(&partial)?.decision,
            Decision::Hold,
            "variation {variation}"
        );
    }
    input.observations.clear();
    assert_eq!(evaluate(&input)?.decision, Decision::Hold);
    Ok(())
}

#[test]
fn loss_figures_are_independent_and_zero_does_not_mean_measured() -> Result<()> {
    let mut input = example("sampling-loss")?;
    let report = evaluate(&input)?;
    assert!(detail(&report, "journey-observation-branch-transport")?.contains("Lost 2 of 5"));
    assert!(detail(&report, "journey-observation-branch-application")?.contains("Zero samples"));
    observation(&mut input, "branch-transport")?.lost = Some(0);
    for (sent, lost) in [
        (None, None),
        (Some(1), None),
        (None, Some(0)),
        (Some(0), Some(0)),
    ] {
        let r = observation(&mut input, "branch-application")?;
        r.sent = sent;
        r.lost = lost;
        assert_eq!(evaluate(&input)?.decision, Decision::Hold);
    }
    let r = observation(&mut input, "branch-application")?;
    r.sent = Some(u32::MAX);
    r.lost = Some(0);
    assert_eq!(evaluate(&input)?.decision, Decision::Clear);
    Ok(())
}

#[test]
fn reversed_sequence_is_held_without_erasing_independent_failure() -> Result<()> {
    let mut input = example("wired-pass")?;
    let r = observation(&mut input, "desk-application")?;
    r.from_us = Some(1000);
    r.until_us = Some(1010);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Hold);
    assert!(detail(&report, "journey-order-desk")?.contains("contradict"));
    observation(&mut input, "desk-application")?.outcome = Outcome::Fail;
    assert_eq!(evaluate(&input)?.decision, Decision::Block);
    Ok(())
}

#[test]
fn malformed_fields_and_oversize_groups_are_refused() -> Result<()> {
    let base = example("earlier-failure")?;
    for variant in 0..12 {
        let mut input = base.clone();
        match variant {
            0 => input.attempts[0].id = "../bad".into(),
            1 => input.observations[1].id = input.observations[0].id.clone(),
            2 => input.observations[0].lost = Some(6),
            3 => input.observations[0].until_us = input.observations[0].from_us,
            4 => input.packets[0].captured_bytes = Some(1000),
            5 => input.packets[0].resolution_us = Some(0),
            6 => input.packets[0].offset = Some(MAX_EXACT + 1),
            7 => input.attempts[0].until_us = u64::MAX,
            8 => input.attempts = vec![input.attempts[0].clone(); 17],
            9 => input.observations = vec![input.observations[0].clone(); 193],
            10 => input.packets = vec![input.packets[0].clone(); 65],
            _ => input.packets[0].filter = Some("x".repeat(49)),
        }
        assert!(evaluate(&input).is_err(), "{variant}");
    }
    let mut value = serde_json::to_value(&base)?;
    assert_eq!(value["packets"][0]["format"], "synthetic_v1");
    value["packets"][0]["payload"] = json!([1, 2, 3]);
    assert!(serde_json::from_value::<Input>(value).is_err());
    Ok(())
}

#[test]
fn limits_edge_and_large_witness_groups_stay_bounded() -> Result<()> {
    let mut input = example("wired-pass")?;
    let source = observation(&mut input, "desk-transport")?.clone();
    while input.observations.len() < 192 {
        let mut r = source.clone();
        r.id = format!("transport-{}", input.observations.len());
        input.observations.push(r);
    }
    let mut note = example("earlier-failure")?.packets.remove(0);
    note.attempt = "desk".into();
    note.offset = Some(MAX_EXACT);
    note.at_us = Some(1990);
    for i in 0..64 {
        note.id = format!("note-{i}");
        input.packets.push(note.clone());
    }
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Clear);
    verify_witnesses(&input, &report);
    Ok(())
}

#[test]
fn unsupported_access_and_unrecognized_stage_are_explicit() -> Result<()> {
    let mut input = example("wired-pass")?;
    observation(&mut input, "desk-application")?.stage = Stage::Unsupported;
    assert_eq!(evaluate(&input)?.decision, Decision::Hold);
    input.attempts[0].access = Access::Unsupported;
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Decision::Hold);
    assert!(detail(&report, "journey-attempt-desk")?.contains("unsupported"));
    Ok(())
}

#[test]
fn reordering_only_moves_source_pointers() -> Result<()> {
    fn normalize(input: &Input) -> Result<Assessment> {
        let mut report = evaluate(input)?;
        verify_witnesses(input, &report);
        let document = json!({"input":input});
        for f in &mut report.findings {
            for p in &mut f.witnesses {
                if let Some(id) = document
                    .pointer(p)
                    .and_then(|v| v.get("id"))
                    .and_then(|v| v.as_str())
                {
                    *p = id.to_owned();
                }
            }
        }
        Ok(report)
    }
    let mut input = example("earlier-failure")?;
    let mut p = input.packets[0].clone();
    p.id = "partial".into();
    p.dropped = Some(9);
    input.packets.push(p);
    let before = normalize(&input)?;
    input.attempts.reverse();
    input.observations.reverse();
    input.packets.reverse();
    assert_eq!(before, normalize(&input)?);
    Ok(())
}
