use super::super::{evaluate, example, examples};
use super::*;

fn metric<'a>(study: &'a Study, name: &str) -> &'a str {
    study
        .metrics
        .iter()
        .find(|m| m.label == name)
        .expect("missing metric")
        .value
        .as_str()
}

fn checked(input: &Input) -> Study {
    let study = evaluate(input).unwrap();
    let value = serde_json::to_value(input).unwrap();
    assert!(study.metrics.len() <= 28);
    assert_eq!(study.points.len(), 16);
    for finding in &study.findings {
        assert!(!finding.witnesses.is_empty());
        for address in &finding.witnesses {
            assert!(value.pointer(address).is_some(), "{address}");
        }
    }
    study
}

#[test]
fn every_example_round_trips_and_invalid_shapes_fail_closed() {
    for &(slug, _) in examples() {
        let input = example(slug).unwrap();
        let json = serde_json::to_value(&input).unwrap();
        serde_json::from_value::<Input>(json.clone())
            .unwrap()
            .validate()
            .unwrap();
        let mut extra = json;
        extra["extra"] = true.into();
        assert!(serde_json::from_value::<Input>(extra).is_err());
    }
    assert!(example("unknown").is_err());
    let mut input = example("uniform").unwrap();
    input.fault = Fault::LostAuthority;
    assert!(evaluate(&input).is_err());
    input.fault = Fault::None;
    input.burst_slots = 0;
    assert!(evaluate(&input).is_err());
    input.burst_slots = 9;
    assert!(evaluate(&input).is_err());
    input.burst_slots = 8;
    input.rows_per_s = 0;
    assert!(evaluate(&input).is_err());
}

#[test]
fn full_schedules_match_independent_device_loop_vectors() {
    // Independent oracle iterated by device, accumulated start times and packed
    // integer words using Python struct.pack("<6I", ...). No Rust output seeded it.
    for (slug, expected) in [
        (
            "uniform",
            "466bf547c8ecb753df28c69cfe580a54c6ffaaaa9286dc3d166e0ed68ba63216",
        ),
        (
            "heavy-late",
            "119cfd99c45455fcebbcfc324c47eb49a096f812ab211cfa913776617536939c",
        ),
        (
            "withheld",
            "40e9d20c8e54632ee461fc476fe9a7383f7b91728a04c0c780e493474e2638bc",
        ),
        (
            "active-crash",
            "67c40a50d5851a5f7d607708c9f975fe46fff7b0c38a2ed8af80a496f0e53c04",
        ),
    ] {
        let study = checked(&example(slug).unwrap());
        assert!(study.grade == Grade::Clear, "{slug}");
        assert_eq!(metric(&study, "Scheduled ledger SHA-256"), expected);
        assert_eq!(metric(&study, "Covered ledger SHA-256"), expected);
        assert_eq!(
            metric(&study, "Day 30 reference SHA-256"),
            "4b2221e1d6c7bbb19f130edd9362eb79bdc70cb91cba3181294093ef2fbfb405"
        );
        assert_eq!(metric(&study, "Settled history positions"), "15000000");
        assert_eq!(metric(&study, "Unique covered IDs"), "500000");
        assert_eq!(metric(&study, "Heavy IDs covered"), "10000");
        assert_eq!(metric(&study, "Covered route rows"), "209800000");
        assert_eq!(metric(&study, "Covered source bytes"), "52441520000");
        assert_eq!(metric(&study, "Modeled successor count"), "1");
        if slug == "active-crash" {
            assert_eq!(metric(&study, "Suffix present at cut"), "375008");
            assert_eq!(metric(&study, "Lost acks / resolved / staged"), "8 / 8 / 8");
            assert_eq!(metric(&study, "Source bytes charged"), "52441879544");
            assert_eq!(metric(&study, "Reads from 60:00 in bytes"), "35587520454");
            assert_eq!(metric(&study, "Writer recovery"), "45000000 µs");
            assert_eq!(
                metric(&study, "Checked root time"),
                "4455800000 µs (44200000 µs left)"
            );
        } else if slug == "withheld" {
            assert_eq!(metric(&study, "Suffix present at cut"), "375000");
            assert_eq!(metric(&study, "Reads from 60:00 in bytes"), "35587880000");
            assert_eq!(metric(&study, "Writer recovery"), "44999200 µs");
            assert_eq!(
                metric(&study, "Checked root time"),
                "4455811700 µs (44188300 µs left)"
            );
        }
    }
}

#[test]
fn six_cap_and_single_item_hot_partition_fail_for_different_reasons() {
    let six = checked(&example("six-cap").unwrap());
    assert!(six.grade == Grade::Block);
    assert_eq!(metric(&six, "Unfinished at 75:00"), "0");
    assert_eq!(
        metric(&six, "Checked root time"),
        "4520924200 µs (20924200 µs late)"
    );
    let serial = checked(&example("serial-hot").unwrap());
    assert!(serial.grade == Grade::Block);
    assert_eq!(metric(&serial, "Unfinished at 75:00"), "5000");
    assert_eq!(metric(&serial, "Max burst age"), "950120000 µs");
    assert_eq!(metric(&serial, "Final covered receipt at µs"), "4550000000");
}

#[test]
fn suspension_never_resolves_acks_or_starts_the_rest_of_the_burst() {
    let frozen = freeze(Profile::ActiveCrash).unwrap();
    for fault in [
        Fault::LostAuthority,
        Fault::StaleCheckpoint,
        Fault::MissingSuffix,
        Fault::OpenTransfer,
        Fault::LaggingStandby,
        Fault::EarlyRelease,
    ] {
        let mut input = example("active-crash").unwrap();
        input.fault = fault;
        let mut replay = Replay::new(&input);
        replay.drive(&frozen);
        let cut = replay.cut.as_ref().unwrap();
        assert!(cut.reason.is_some());
        assert!(cut.elapsed.is_none());
        assert_eq!(cut.resolved, 0);
        assert_eq!(cut.lost_acks, 8);
        assert_eq!(replay.after_reads, 0);
        assert!(replay.covered[FIRST_LATE + 8..].iter().all(|at| *at == 0));
        assert_eq!(replay.duplicates, 0);
    }
}

#[test]
fn equal_weight_duplicate_cannot_hide_a_missing_heavy_id() {
    let result = checked(&example("duplicate-for-loss").unwrap());
    assert!(result.grade == Grade::Block);
    assert_eq!(metric(&result, "Source bytes charged"), "52441520000");
    assert_eq!(metric(&result, "Attempts including staging"), "500000");
    assert_eq!(metric(&result, "Unique covered IDs"), "499999");
    assert_eq!(metric(&result, "Covered route rows"), "209780000");
    assert_eq!(metric(&result, "Duplicates suppressed"), "1");
    assert_eq!(metric(&result, "Max burst age"), "infinite (1 unfinished)");
    assert_eq!(metric(&result, "Modeled successor count"), "0");
    assert_ne!(
        metric(&result, "Scheduled ledger SHA-256"),
        metric(&result, "Covered ledger SHA-256")
    );
}

#[test]
fn retries_charge_time_and_bytes_without_repeating_effects() {
    let frozen = freeze(Profile::Withheld).unwrap();
    for (slug, attempts, repeats, conflicts) in [
        ("exact-retry", 500_001, 1, 0),
        ("abort-once", 500_008, 0, 1),
    ] {
        let input = example(slug).unwrap();
        let mut replay = Replay::new(&input);
        replay.drive(&frozen);
        assert_eq!(replay.attempts, attempts);
        assert_eq!(replay.duplicates, repeats);
        assert_eq!(replay.conflicts, conflicts);
        assert_eq!(replay.free_at, CUT + 44_999_200 + 195_312_500 + 12_500);
        assert!(replay.reads > TOTAL_BYTES);
        assert!(replay.covered.iter().all(|at| *at > 0));
    }
}

#[test]
fn precise_age_and_early_boundaries_never_reset_at_release() {
    let input = example("withheld").unwrap();
    let mut replay = Replay::new(&input);
    for i in 0..3 {
        let early = FIRST_LATE - 3 + i;
        replay.covered[i] = 120 * S + i as u64 - 1;
        replay.covered[early] = BURST + S + i as u64 - 1;
        replay.covered[FIRST_LATE + i] = BURST + 900 * S + i as u64 - 1;
    }
    let a = audit(&replay).unwrap();
    assert_eq!((a.regular.late, a.early_late, a.burst.late), (1, 1, 1));
    assert_eq!(a.burst.max, 900 * S + 1);
    assert_eq!(a.regular.missing + a.burst.missing, 499_991);
}

#[test]
fn independent_recovery_validation_and_root_deadlines_are_inclusive() {
    // Make the three independently graded times exactly equal to their limits,
    // then shift them together, compensating for the other two in the drain.
    for delta in 0..=2 {
        let mut input = example("withheld").unwrap();
        input.fence_and_reopen_us = 7_499_999 + delta;
        input.validation_work_us = 89_999_999 + delta;
        input.drain_us = 45_187_501 - delta;
        let study = checked(&input);
        for id in ["recovery", "validation", "publication"] {
            let finding = study.findings.iter().find(|f| f.id == id).unwrap();
            assert!(
                finding.grade
                    == if delta == 2 {
                        Grade::Block
                    } else {
                        Grade::Clear
                    }
            );
        }
    }
}

#[test]
fn flush_is_eligibility_and_a_read_floor_limits_service() {
    let mut input = example("heavy-late").unwrap();
    input.cycle_us = 1;
    input.read_bytes_per_s = 1_000_000_000_000;
    let mut replay = Replay::new(&input);
    replay.segment(0, 100, 8, None);
    assert_eq!(replay.covered[7], 1);
    assert_eq!(replay.covered[49], 75_001);
    assert_eq!(replay.covered[50], 440_001);
    let mut input = example("heavy-late").unwrap();
    input.read_bytes_per_s = 1_000_000;
    let mut replay = Replay::new(&input);
    replay.segment(FIRST_HEAVY, FIRST_HEAVY + 8, 8, None);
    assert_eq!(
        replay.covered[FIRST_HEAVY] - replay.slot(FIRST_HEAVY).released,
        24_335_546
    );
}

#[test]
fn crossing_a_staging_read_at_the_active_cut_charges_without_earning_the_slot() {
    let mut input = example("active-crash").unwrap();
    input.cycle_us = 76_797;
    input.read_bytes_per_s = 5_000_000;
    let mut simulation = Replay::new(&input);
    simulation.drive(&freeze(input.profile).unwrap());
    let cut = simulation.cut.as_ref().unwrap();
    assert_eq!((cut.lost_acks, cut.staged), (8, 7));
    assert!(cut.reason.is_some());
    assert_eq!(simulation.attempts, 375_016);
    // 7,500 complete light devices, then the first 16 slots of the next.
    assert_eq!(simulation.reads, 375_016 * 44_943 + 7_501 * 2);
    assert_eq!((simulation.free_at, simulation.after_reads), (CUT, 0));
}

#[test]
fn r4_active_group() {
    let mut input = example("active-crash").unwrap();
    input.burst_slots = 6;
    assert_eq!(input.regular_slots, 8);
    let mut replay = Replay::new(&input);
    replay.drive(&freeze(input.profile).unwrap());
    let cut = replay.cut.as_ref().unwrap();
    // Separate completion times witness the split even when all eight IDs are present.
    let lost = &replay.covered[FIRST_LATE..FIRST_LATE + 8];
    assert_eq!((cut.lost_acks, cut.staged, cut.suffix), (8, 8, 375_008));
    assert!(lost[..6].iter().all(|&t| t == lost[0]));
    assert!(lost[6..].iter().all(|&t| t == lost[6]));
    assert!(ACTIVE <= lost[0] && lost[0] < lost[6] && lost[6] <= CUT);
    if cut.reason.is_none() {
        assert_eq!(cut.resolved, 8);
        panic!("R4_R119_GROUP");
    }
    assert_eq!(cut.resolved, 0);
    assert!(cut.elapsed.is_none());
    assert_eq!((replay.after_attempts, replay.after_reads), (0, 0));
    assert!(replay.covered[FIRST_LATE + 8..].iter().all(|&t| t == 0));
    assert_eq!(replay.duplicates, 0);
}

#[test]
fn r4_active_control() {
    let mut input = example("active-crash").unwrap();
    let frozen = freeze(input.profile).unwrap();
    for fault in [Fault::None, Fault::LostAuthority] {
        input.fault = fault;
        let mut replay = Replay::new(&input);
        replay.drive(&frozen);
        let cut = replay.cut.as_ref().unwrap();
        assert_eq!((cut.lost_acks, cut.staged, cut.suffix), (8, 8, 375_008));
        assert_eq!(replay.duplicates, 0);
        assert_eq!(replay.covered.len(), 500_000);
        let burst = &replay.covered[FIRST_LATE..];
        assert_eq!(burst.len(), 125_000);
        assert!((ACTIVE..=CUT).contains(&burst[0]));
        assert!(burst[..8].iter().all(|&t| t == burst[0]));
        for id in FIRST_LATE..FIRST_LATE + 16 {
            assert_eq!(replay.slot(id).released, ACTIVE);
        }
        assert_eq!(replay.slot(FIRST_LATE + 16).released, CUT);
        if fault == Fault::LostAuthority {
            assert!(cut.reason.is_some());
            assert_eq!((cut.resolved, cut.elapsed), (0, None));
            assert_eq!((replay.after_attempts, replay.after_reads), (0, 0));
            assert!(burst[8..].iter().all(|&t| t == 0));
        } else {
            assert!(cut.reason.is_none());
            assert_eq!((cut.resolved, cut.elapsed), (8, Some(45 * S)));
            assert_eq!(replay.after_attempts, 124_992);
            assert_eq!(replay.attempts, 500_008);
            assert!(burst[8..].iter().all(|&t| t > CUT));
            assert!(burst[8..16].iter().all(|&t| t == burst[8]));
            assert!(replay.covered.iter().all(|&t| t != 0));
        }
    }
}
