use super::*;

fn primary(slug: &str) -> Vec<Dispatch> {
    simulate(&example(slug).unwrap(), Leg::Primary).unwrap()
}

fn proof(row: &mut Dispatch) -> &mut Proof {
    let Outcome::Answer { proof, .. } = &mut row.outcome else {
        panic!("expected an answer")
    };
    proof
}

fn finish(row: &mut Dispatch, at: u64) {
    let Outcome::Answer { checked_us, .. } = &mut row.outcome else {
        panic!("expected an answer")
    };
    *checked_us = at;
}

#[test]
fn examples_have_valid_witnesses_and_report_the_adverse_controls() {
    for &(slug, _) in examples() {
        let input = example(slug).unwrap();
        let value = serde_json::to_value(&input).unwrap();
        let study = evaluate(&input).unwrap();
        assert!(
            study.grade == decision(slug == "steady"),
            "unexpected grade for {slug}"
        );
        assert!(study.points.len() <= 20 && study.metrics.len() <= 28);
        for finding in study.findings {
            assert!(!finding.witnesses.is_empty());
            for pointer in finding.witnesses {
                assert!(
                    value.pointer(&pointer).is_some(),
                    "{slug} witness {pointer}"
                );
            }
        }
    }
    assert!(example("never").is_err());
}

#[test]
fn predeclared_successor_is_invariant_under_different_early_counts() {
    let input = example("steady").unwrap();
    let rows_a = primary("steady");
    assert_eq!(rows_a, simulate(&input, Leg::Primary).unwrap());
    let rows_b = simulate(&input, Leg::Comparison).unwrap();
    let a = grade_trace(&rows_a).unwrap();
    let b = grade_trace(&rows_b).unwrap();
    assert_eq!((a.early, b.early), (1_446, 1_246));
    assert_eq!((a.floor.minimum, b.floor.minimum), (94, 80));
    assert_eq!(a.required, b.required);
    assert_eq!(
        a.required.keys().copied().collect::<Vec<_>>(),
        (1..=67).collect::<Vec<_>>()
    );
    for (audit, rows) in [(a, rows_a), (b, rows_b)] {
        assert_eq!(audit.tiers, [250; 4]);
        assert_eq!(audit.carried, 8);
        assert_eq!(audit.carried_ok, audit.carried);
        assert_eq!(audit.drained, 8);
        assert_eq!(audit.jobs, audit.floor.total as usize + 8);
        assert!(audit.wait_us.unwrap() < SWITCH);
        let cut = rows.partition_point(|row| row.start_us < SWITCH);
        assert!(rows[..cut].iter().all(|row| row.root == Root::Old));
        assert!(rows[cut..].iter().all(|row| row.root == Root::Successor));
        assert!(matches!(rows[cut + 67].class, Class::Replacement(_)));
        assert!(
            rows[cut..cut + 67]
                .iter()
                .all(|row| row.outcome.released() <= END)
        );
    }
}

#[test]
fn exact_boundary_clocks_include_arrivals_and_exclude_expiries() {
    let mut times: Vec<_> = (1..=16)
        .flat_map(|i| std::iter::repeat_n(i * WINDOW, 67))
        .collect();
    times.extend([0, END + 1, DRAIN]);
    times.reverse();
    let exact = rolling_floor(&times).unwrap();
    assert_eq!(
        (exact.minimum, exact.total, exact.at_us),
        (67, 1_072, WINDOW)
    );
    for (at, expected) in [(WINDOW - 1, 67), (WINDOW, 67), (WINDOW + 1, 66)] {
        let mut probe = times.clone();
        // Keep the initial timestamp at WINDOW for the equal-clock control.
        // One early timestamp advances expiry one tick before the next group.
        *probe.last_mut().unwrap() = at;
        let check = rolling_floor(&probe).unwrap();
        assert_eq!(check.disjoint[0], expected);
        assert_eq!(check.minimum, if at == WINDOW { 67 } else { 66 });
    }
    let mut above = times;
    above.extend((1..=16).map(|i| i * WINDOW));
    assert_eq!(rolling_floor(&above).unwrap().minimum, 68);
    let mut last = above;
    last.retain(|&x| x != END);
    assert_eq!(rolling_floor(&last).unwrap().at_us, END);
    assert_eq!(rolling_floor(&last).unwrap().minimum, 0);
}

#[test]
fn disjoint_pass_does_not_hide_an_empty_interval_or_a_busy_shortfall() {
    let times: Vec<_> = (1..=16)
        .flat_map(|i| std::iter::repeat_n(if i == 1 { 1 } else { i * WINDOW }, 67))
        .collect();
    let f = rolling_floor(&times).unwrap();
    assert_eq!(f.total, 1_072);
    assert_eq!(f.disjoint, [67; 16]);
    assert_eq!((f.minimum, f.at_us), (0, WINDOW + 1));
    let audit = grade_trace(&primary("window-trap")).unwrap();
    assert!(audit.floor.disjoint.iter().all(|&n| n >= 72));
    assert_eq!((audit.floor.minimum, audit.floor.at_us), (40, 684 * SECOND));
    assert_eq!(audit.failed(), 0);
    assert_eq!(audit.largest_gap_us, 0);
    assert_eq!(audit.originals(), 1_000);
    assert_eq!(audit.required.len(), 67);
}

#[test]
fn every_deadline_includes_validation_and_uses_the_earliest_limit() {
    let all = primary("steady");
    let required_last = all
        .iter()
        .position(|r| r.class == Class::Required(67))
        .unwrap();
    for (index, limit) in [
        (66, WINDOW),
        (required_last, END),
        (all.len() - 1, all.last().unwrap().start_us + WINDOW),
    ] {
        let mut rows = all[..=index].to_vec();
        for t in [limit - 1, limit, limit + 1] {
            finish(&mut rows[index], t);
            let audit = grade_trace(&rows).unwrap();
            assert_eq!(audit.late, u32::from(t > limit));
            assert_eq!(audit.failed(), usize::from(t > limit));
        }
    }
    let mut rows = all;
    let mut wrong_order = rows[0];
    finish(&mut wrong_order, 1);
    rows[0] = wrong_order;
    assert!(grade_trace(&rows).is_err());
}

#[test]
fn refill_limits_are_per_slot_including_an_unfilled_tail() {
    for gap in [REFILL - 1, REFILL, REFILL + 1] {
        let mut input = example("steady").unwrap();
        input.refill_us = gap;
        let a = grade_trace(&simulate(&input, Leg::Primary).unwrap()).unwrap();
        assert_eq!(a.largest_gap_us, gap);
        assert!(evaluate(&input).unwrap().grade == decision(gap <= REFILL));
    }
    let mut rows = primary("steady");
    rows.pop();
    assert!(grade_trace(&rows).unwrap().largest_gap_us > REFILL);
    let mut rows = primary("steady");
    rows[8].slot = 3;
    assert!(grade_trace(&rows).unwrap().overlaps > 0);
    assert_eq!(grade_trace(&[]).unwrap().largest_gap_us, END);
}

#[test]
fn startup_requires_all_eight_slots_in_order_at_zero() {
    let original = primary("steady");
    let nominal = grade_trace(&original).unwrap();
    let prefix = grade_trace(&original[..SLOTS - 1]).unwrap();
    assert_eq!((prefix.wrong_binding, prefix.largest_gap_us), (0, END));
    for delay in [1, REFILL] {
        let mut rows = original.clone();
        rows[SLOTS - 1].start_us = delay;
        let a = grade_trace(&rows).unwrap();
        assert_eq!((a.wrong_binding, a.failed(), a.overlaps), (1, 1, 0));
        assert!(a.largest_gap_us <= REFILL);
        assert_eq!((a.originals(), a.wait_us), (999, None));
        assert!(
            a.first_failure
                .as_deref()
                .unwrap()
                .contains("initial clock")
        );
        assert!(report(&a, &nominal).grade == Grade::Block);
    }
    let mut rows = original.clone();
    for row in &mut rows[..SLOTS] {
        row.start_us = 1;
    }
    let a = grade_trace(&rows).unwrap();
    assert_eq!((a.wrong_binding, a.failed()), (8, 8));

    // Same tier and terminal time. Only the two slot assignments change.
    let mut rows = original;
    rows[0].slot = 4;
    rows[4].slot = 0;
    let a = grade_trace(&rows).unwrap();
    assert_eq!((a.wrong_binding, a.failed(), a.overlaps), (2, 2, 0));
    assert_eq!(a.largest_gap_us, nominal.largest_gap_us);
    assert!(report(&a, &nominal).grade == Grade::Block);
}

#[test]
fn tied_refills_must_follow_slot_order_across_handover() {
    let original = primary("window-trap");
    let cut = original.partition_point(|row| row.start_us < SWITCH);
    for i in [SLOTS, ORIGINALS as usize, cut, cut + 9 * SLOTS] {
        let mut rows = original.clone();
        assert_eq!(rows[i].start_us, rows[i + 1].start_us);
        assert_eq!((rows[i].slot, rows[i + 1].slot), (0, 1));
        rows[i].slot = 1;
        rows[i + 1].slot = 0;
        let a = grade_trace(&rows).unwrap();
        assert_eq!((a.wrong_binding, a.failed(), a.overlaps), (2, 2, 0));
        assert_eq!(a.largest_gap_us, 0);
        assert_eq!(a.required.len(), if i == cut { 65 } else { 67 });
    }
}

#[test]
fn terminal_priority_and_dispatch_ties_are_independent() {
    let mut rows = primary("steady");
    rows.truncate(SLOTS + 2);
    assert_eq!((rows[8].slot, rows[9].slot), (0, 4));
    let first = rows[0].outcome.released();
    assert_eq!(first, rows[4].outcome.released());
    // Slot 4 finishes validation first. Dispatch times still increase, but
    // the first refill skipped the earlier release by one microsecond.
    finish(&mut rows[4], first - 1);
    rows[9].start_us += 1;
    let a = grade_trace(&rows).unwrap();
    assert_eq!((a.wrong_binding, a.failed(), a.overlaps), (1, 1, 0));

    // Give slot 4 priority, then tie the dispatch times. Release order is
    // satisfied but descending slot numbers at one clock still fail.
    rows[8].slot = 4;
    rows[9].slot = 0;
    assert_eq!(grade_trace(&rows).unwrap().failed(), 0);
    rows[9].start_us -= 1;
    let a = grade_trace(&rows).unwrap();
    assert_eq!((a.wrong_binding, a.failed(), a.overlaps), (1, 1, 0));
}

#[test]
fn real_delays_keep_gap_and_deadline_failures_distinct() {
    // A synchronized pause lets the other seven slots overtake the paused
    // replacement. Their answers and the resumed answer still count.
    let mut input = example("slow-refill").unwrap();
    input.stratum_step_us = 0;
    let a = grade_trace(&simulate(&input, Leg::Primary).unwrap()).unwrap();
    assert_eq!(a.largest_gap_us, REFILL + 1);
    assert_eq!((a.wrong_binding, a.failed(), a.late), (0, 0, 0));
    assert!(evaluate(&input).unwrap().grade == Grade::Block);

    input.trial = Trial::Steady;
    input.primary_us = WINDOW;
    input.validation_us = 1;
    let rows = simulate(&input, Leg::Primary).unwrap();
    let first = grade_trace(&rows[..SLOTS]).unwrap();
    assert_eq!((first.wrong_binding, first.failed(), first.late), (0, 8, 8));
    let full = grade_trace(&rows).unwrap();
    assert_eq!(full.wrong_binding, 0);
    assert!(full.late >= 8 && full.first_failure.is_some());
    assert!(evaluate(&input).unwrap().grade == Grade::Block);
}

#[test]
fn trace_grader_rejects_same_volume_substitution_and_wrong_proof() {
    let original = primary("steady");
    for i in 0..10 {
        let mut rows = original.clone();
        let row = &mut rows[1];
        match i {
            0 => row.class = Class::Original(1),
            1 => row.root = Root::Successor,
            2 => row.tier = 0,
            3 => proof(row).answer += 1,
            4 => proof(row).branches.first += 1,
            5 => proof(row).returns.past -= 1,
            6 => proof(row).witnesses.first = u64::MAX,
            7 => proof(row).root = Root::Successor,
            8 => proof(row).frontier = Some(0),
            _ => {
                row.outcome = Outcome::Refused {
                    at_us: row.outcome.released(),
                }
            }
        }
        let a = grade_trace(&rows).unwrap();
        assert_eq!(a.originals(), 999);
        assert_eq!(a.failed(), 1);
        assert!(a.first_failure.is_some());
    }
    let mut rows = original;
    let cut = rows.partition_point(|row| row.start_us < SWITCH);
    let first = rows[cut];
    rows[cut].class = rows[cut + 1].class;
    rows[cut + 1].class = first.class;
    let a = grade_trace(&rows).unwrap();
    assert_eq!((a.wrong_binding, a.required.len()), (2, 65));
}

#[test]
fn timeout_carried_cancellation_and_ungraded_drain_never_earn_credit() {
    let timeout = grade_trace(&primary("timeout")).unwrap();
    assert_eq!((timeout.timeouts, timeout.failed()), (1, 1));
    assert!(timeout.floor.minimum >= 67);
    let lost = grade_trace(&primary("lost-inflight")).unwrap();
    assert_eq!((lost.carried, lost.carried_ok, lost.canceled), (8, 7, 1));
    let pending = grade_trace(&primary("drain")).unwrap();
    let nominal = grade_trace(&primary("steady")).unwrap();
    assert_eq!(pending.floor, nominal.floor);
    assert_eq!(
        (pending.trailing, pending.drained, pending.pending),
        (8, 7, 1)
    );
    assert_eq!(pending.failed(), 1);
}

#[test]
fn controls_without_distinct_counts_or_eligible_targets_are_not_passes() {
    let mut input = example("steady").unwrap();
    input.comparison_us = input.primary_us;
    assert!(evaluate(&input).unwrap().grade == Grade::Hold);
    let mut aligned = example("window-trap").unwrap();
    aligned.primary_us = 25 * SECOND - aligned.validation_us;
    aligned.trial = Trial::LoseInFlight;
    assert!(evaluate(&aligned).unwrap().grade == Grade::Hold);
}

#[test]
fn shape_budgets_and_order_are_enforced() {
    let mut input = example("steady").unwrap();
    input.primary_us = u64::MAX;
    assert!(simulate(&input, Leg::Primary).is_err());
    input.primary_us = 5 * SECOND - 1;
    assert!(evaluate(&input).is_err());
    let mut val = serde_json::to_value(&input).unwrap();
    val["bad"] = true.into();
    assert!(serde_json::from_value::<Input>(val).is_err());
    let mut rows = primary("steady");
    let json = serde_json::to_string(&rows[0]).unwrap();
    assert_eq!(serde_json::from_str::<Dispatch>(&json).unwrap(), rows[0]);
    rows.swap(0, 9);
    assert!(grade_trace(&rows).is_err());
    assert!(grade_trace(&vec![rows[1]; MAX_ROWS + 1]).is_err());
    assert!(rolling_floor(&[u64::MAX]).is_err());

    let mut rows = primary("steady");
    rows[SLOTS].slot = u8::MAX;
    assert!(grade_trace(&rows).is_err());
}
