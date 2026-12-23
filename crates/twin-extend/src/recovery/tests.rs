use super::*;
use serde_json::json;

fn case(slug: &str) -> Input {
    example(slug).expect("public example")
}

fn grade(input: &Input) -> Assessment {
    evaluate(input).expect("well-formed trial")
}

fn metric<'a>(report: &'a Assessment, label: &str) -> &'a str {
    &report
        .metrics
        .iter()
        .find(|m| m.label == label)
        .expect("named metric")
        .value
}

fn has(report: &Assessment, id: &str) -> bool {
    report.findings.iter().any(|finding| finding.id == id)
}

#[test]
fn exact_recovery_examples_have_independent_clocks_and_fixed_denominators() {
    for (slug, decision, first, guaranteed, missing, failed) in [
        (
            "late-recovery",
            Decision::Block,
            "12000 ms",
            "12000 ms",
            "0",
            "9",
        ),
        (
            "deadline-recovery",
            Decision::Clear,
            "10000 ms",
            "10000 ms",
            "0",
            "7",
        ),
        (
            "missing-nine",
            Decision::Hold,
            "10000 ms",
            "12000 ms",
            "10",
            "7",
        ),
    ] {
        let report = grade(&case(slug));
        assert_eq!(report.decision, decision);
        assert_eq!(metric(&report, "Route return"), "3000 ms");
        assert_eq!(metric(&report, "First possible"), first);
        assert_eq!(metric(&report, "Guaranteed by"), guaranteed);
        assert_eq!(metric(&report, "Scheduled transactions"), "120");
        assert_eq!(metric(&report, "Unresolved slots"), missing);
        assert_eq!(metric(&report, "Confirmed failed"), failed);
        assert!(has(&report, "bucket-9"));
    }
}

#[test]
fn the_later_streak_bounds_recovery_without_repairing_the_missing_ninth_bucket() {
    for (later, earliest_bound) in [
        (None, "12000 ms"),
        (Some(11), "none in horizon"),
        (Some(12), "none in horizon"),
    ] {
        let mut input = case("missing-nine");
        input.buckets.retain(|row| Some(row.second) != later);
        for (deadline, expected) in [
            (9999, Decision::Block),
            (10_000, Decision::Hold),
            (11_999, Decision::Hold),
            (
                12_000,
                if later.is_none() {
                    Decision::Clear
                } else {
                    Decision::Hold
                },
            ),
        ] {
            input.deadline_ms = deadline;
            let result = grade(&input);
            assert_eq!(result.decision, expected);
            assert_eq!(metric(&result, "First possible"), "10000 ms");
            assert_eq!(metric(&result, "Guaranteed by"), earliest_bound);
        }
    }
}

#[test]
fn every_public_example_round_trips_and_all_witnesses_resolve() {
    assert!(example("unknown").is_err());
    let mut names = BTreeSet::new();
    for &(slug, _) in EXAMPLES {
        assert!(names.insert(slug));
        let wire = json!({"format":"ntwin-extend/1","kind":"recovery","input":case(slug)});
        let input: Input = serde_json::from_value(wire["input"].clone()).expect("typed example");
        let report = grade(&input);
        assert_eq!(report, grade(&input));
        assert!(report.metrics.len() <= 20);
        assert!(report.findings.len() <= 512);
        let mut reasons = BTreeSet::new();
        for finding in report.findings {
            assert!(reasons.insert(finding.id));
            assert!((1..=64).contains(&finding.witnesses.len()));
            for pointer in finding.witnesses {
                assert!(
                    wire.pointer(&pointer).is_some(),
                    "Unresolved {pointer} for {slug}"
                );
            }
        }
    }
}

#[test]
fn possible_is_not_a_guarantee_and_a_gap_outside_a_proven_window_is_local() {
    let mut input = case("deadline-recovery");
    input.buckets.remove(7);
    let report = grade(&input);
    assert_eq!(report.decision, Decision::Hold);
    assert_eq!(metric(&report, "First possible"), "10000 ms");
    assert_eq!(metric(&report, "Guaranteed by"), "11000 ms");
    input.deadline_ms = 10999;
    assert_eq!(grade(&input).decision, Decision::Hold);
    input.deadline_ms = 11000;
    assert_eq!(grade(&input).decision, Decision::Clear);
    input.deadline_ms = 9999;
    assert_eq!(grade(&input).decision, Decision::Block);
}

#[test]
fn unresolved_evidence_cannot_erase_a_confirmed_breach() {
    let mut input = case("late-recovery");
    input.buckets.remove(3);
    input.buckets[7].complete = Some(false);
    input.buckets[7].offered = None;
    input.buckets[7].attempts.truncate(1);
    input.route = None;
    let report = grade(&input);
    assert_eq!(report.decision, Decision::Block);
    assert!(has(&report, "route-open"));
    assert!(has(&report, "deadline-missed"));
    assert_eq!(metric(&report, "Unresolved slots"), "19");
    assert_eq!(metric(&report, "First possible"), "12000 ms");
}

#[test]
fn event_time_knowledge_time_and_bucket_control_apply_separately() {
    let mut input = case("later-knowledge");
    let held = grade(&input);
    assert_eq!(held.decision, Decision::Hold);
    assert_eq!(metric(&held, "Reports after cutoff"), "1");
    input.as_of_ms = 13001;
    assert_eq!(grade(&input).decision, Decision::Clear);
    input.buckets[9].known_ms = Some(9999);
    assert_eq!(grade(&input).decision, Decision::Hold);
    input.buckets[9].known_ms = Some(13002);
    assert_eq!(grade(&input).decision, Decision::Hold);
    input.buckets[9].known_ms = None;
    assert_eq!(grade(&input).decision, Decision::Hold);

    let mut input = case("clock-boundary");
    assert_eq!(grade(&input).decision, Decision::Hold);
    input.buckets[9].attempts[0].time = Some(Time {
        earliest_ms: 9990,
        latest_ms: 10000,
        known_ms: 11000,
    });
    assert_eq!(grade(&input).decision, Decision::Clear);
    input.buckets[9].attempts[0].time = Some(Time {
        earliest_ms: 8999,
        latest_ms: 9001,
        known_ms: 9100,
    });
    assert_eq!(grade(&input).decision, Decision::Hold);
    input.buckets[9].attempts[0].time = Some(Time {
        earliest_ms: 9990,
        latest_ms: 10000,
        known_ms: 9999,
    });
    assert_eq!(grade(&input).decision, Decision::Hold);
    let late = grade(&case("late-effect"));
    assert_eq!(late.decision, Decision::Block);
    assert_eq!(metric(&late, "Confirmed late"), "1");
    assert_eq!(metric(&late, "First possible"), "none in horizon");
}

#[test]
fn a_complete_row_count_does_not_prove_the_declared_load() {
    let mut input = case("load-gap");
    assert_eq!(grade(&input).decision, Decision::Hold);
    for offered in [None, Some(0), Some(11), Some(u16::MAX)] {
        input.buckets[8].offered = offered;
        assert_eq!(grade(&input).decision, Decision::Hold);
    }
    input.buckets[8].offered = Some(10);
    for complete in [None, Some(false)] {
        input.buckets[8].complete = complete;
        assert_eq!(grade(&input).decision, Decision::Hold);
    }
    input.buckets[8].complete = Some(true);
    input.buckets[8].attempts.clear();
    assert_eq!(grade(&input).decision, Decision::Hold);
}

#[test]
fn replay_is_counted_once_and_ambiguous_or_reused_identities_do_not_close_slots() {
    let mut input = case("deadline-recovery");
    let repeated = input.buckets[8].attempts[0];
    input.buckets[8].attempts.push(repeated);
    let report = grade(&input);
    assert_eq!(report.decision, Decision::Clear);
    assert_eq!(metric(&report, "Independent attempts"), "120");
    assert_eq!(metric(&report, "Supplied reports"), "121");
    input.buckets[8].attempts[10].outcome = Outcome::Failed;
    assert_eq!(grade(&input).decision, Decision::Hold);
    input.buckets[8].attempts.reverse();
    assert_eq!(grade(&input).decision, Decision::Hold);

    let report = grade(&case("reused-effect"));
    assert_eq!(report.decision, Decision::Hold);
    assert_eq!(metric(&report, "Unresolved slots"), "2");
    let mut input = case("deadline-recovery");
    input.buckets[11].attempts[0].attempt_id = 81;
    assert_eq!(grade(&input).decision, Decision::Hold);
    // The same conflicting report arriving in the future cannot alter the cut.
    input.buckets[11].attempts[0]
        .time
        .as_mut()
        .expect("time")
        .known_ms = 13001;
    assert_eq!(grade(&input).decision, Decision::Clear);

    let mut input = case("deadline-recovery");
    input.buckets[8].attempts[0].effect_id = None;
    assert_eq!(grade(&input).decision, Decision::Hold);
    input.buckets[8].attempts[0].outcome = Outcome::Unknown;
    assert_eq!(grade(&input).decision, Decision::Hold);
    input.buckets[8].attempts[0].time = None;
    assert_eq!(grade(&input).decision, Decision::Hold);
}

#[test]
fn independent_route_or_opinion_results_cannot_flip_the_effect_grade() {
    let mut input = case("late-recovery");
    let report = grade(&input);
    assert!(has(&report, "opinion-agrees"));
    assert_eq!(report.decision, Decision::Block);
    input.route = Some(Time {
        earliest_ms: 2000,
        latest_ms: 3000,
        known_ms: 3500,
    });
    assert_eq!(metric(&grade(&input), "Route return"), "2000–3000 ms");
    input.route.as_mut().expect("route").known_ms = u32::MAX;
    assert!(has(&grade(&input), "route-open"));
    assert_eq!(grade(&input).decision, Decision::Block);
    let mut input = case("model-disagreement");
    input.route = None;
    let report = grade(&input);
    assert!(has(&report, "opinion-disagrees"));
    assert!(has(&report, "route-open"));
    assert_eq!(report.decision, Decision::Clear);
    let report = grade(&case("different-population"));
    assert!(has(&report, "opinion-incomparable"));
    assert_eq!(report.decision, Decision::Clear);
}

#[test]
fn changing_any_pinned_question_dimension_breaks_comparability() {
    let base = json!(case("late-recovery"));
    for field in [
        "scope",
        "population",
        "ingress",
        "boundary",
        "terminal",
        "mode",
        "assumptions",
        "exclusions",
        "predicate",
        "branch",
        "quantifier",
        "tool",
        "version",
        "input_id",
        "at_ms",
    ] {
        let mut changed = base.clone();
        changed["comparison"]["external"][field] = if field == "at_ms" {
            json!(3001)
        } else {
            json!("other")
        };
        let input: Input = serde_json::from_value(changed).expect("changed reference");
        let report = grade(&input);
        assert!(has(&report, "opinion-incomparable"), "{field}");
        assert_eq!(report.decision, Decision::Block);
    }
    for field in ["scope", "version", "witness", "answer", "at_ms"] {
        let mut absent = base.clone();
        absent["comparison"]["external"][field] = json!(null);
        let input: Input = serde_json::from_value(absent).expect("missing claim field");
        assert!(has(&grade(&input), "opinion-open"));
    }
}

#[test]
fn data_order_does_not_change_findings_and_original_positions_are_preserved() {
    let mut input = case("late-recovery");
    let expected = grade(&input);
    input.buckets.reverse();
    for bucket in &mut input.buckets {
        bucket.attempts.reverse();
    }
    let actual = grade(&input);
    assert_eq!(expected.metrics, actual.metrics);
    assert_eq!(expected.summary, actual.summary);
    assert_eq!(expected.findings.len(), actual.findings.len());
    for (a, b) in expected.findings.iter().zip(&actual.findings) {
        assert_eq!(
            (&a.id, a.decision, &a.detail),
            (&b.id, b.decision, &b.detail)
        );
    }
    let ninth = actual
        .findings
        .iter()
        .find(|f| f.id == "bucket-9")
        .expect("ninth bucket");
    assert!(
        ninth
            .witnesses
            .iter()
            .any(|path| path == "/input/buckets/3")
    );
}

#[test]
fn invalid_shapes_fail_before_grading() {
    let base = json!(case("late-recovery"));
    for (pointer, value) in [
        ("/seconds", json!(49)),
        ("/load", json!(0)),
        ("/deadline_ms", json!(12001)),
        ("/route/earliest_ms", json!(3001)),
        ("/buckets/0/second", json!(2)),
        ("/buckets/0/attempts/0/slot", json!(11)),
        ("/buckets/0/attempts/0/attempt_id", json!(0)),
        ("/buckets/0/attempts/0/effect_id", json!(0)),
        ("/buckets/0/attempts/0/time/latest_ms", json!(0)),
        ("/comparison/reference/tool", json!("a".repeat(97))),
    ] {
        let mut wire = base.clone();
        *wire.pointer_mut(pointer).expect("test pointer") = value;
        let input: Input = serde_json::from_value(wire).expect("syntactically typed");
        assert!(evaluate(&input).is_err(), "{pointer}");
    }
    let mut wire = base.clone();
    wire["buckets"][0]["attempts"][0]["outcome"] = json!("probably");
    assert!(serde_json::from_value::<Input>(wire).is_err());
    let mut wire = base;
    wire["buckets"][0]["expected"] = json!("clear");
    assert!(serde_json::from_value::<Input>(wire).is_err());
    let mut input = case("deadline-recovery");
    let record = input.buckets[0].attempts[0];
    input.buckets[0].attempts.resize(65, record);
    assert!(evaluate(&input).is_err());
}

#[test]
fn maximum_schedule_keeps_shared_identity_and_missing_evidence_bounded() {
    let mut input = Input {
        seconds: 48,
        load: 32,
        deadline_ms: 48000,
        as_of_ms: u32::MAX,
        route: None,
        buckets: Vec::new(),
        comparison: None,
    };
    let missing = grade(&input);
    assert_eq!(missing.decision, Decision::Hold);
    assert_eq!(metric(&missing, "Unresolved slots"), "1536");
    for second in 1..=input.seconds {
        let end = end_ms(second);
        let mut attempts = Vec::new();
        for slot in 1..=input.load {
            let row = Attempt {
                slot,
                attempt_id: u32::MAX,
                effect_id: Some(u32::MAX),
                outcome: Outcome::Correct,
                time: Some(Time {
                    earliest_ms: end,
                    latest_ms: end,
                    known_ms: u32::MAX,
                }),
            };
            attempts.extend([row, row]);
        }
        input.buckets.push(Bucket {
            second,
            complete: Some(true),
            offered: Some(32),
            known_ms: Some(end),
            attempts,
        });
    }
    let report = grade(&input);
    assert_eq!(report.decision, Decision::Hold);
    assert_eq!(metric(&report, "Supplied reports"), "3072");
    assert_eq!(metric(&report, "Independent attempts"), "0");
    assert_eq!(metric(&report, "Unresolved slots"), "1536");
    assert!(
        report
            .findings
            .iter()
            .all(|finding| finding.witnesses.len() <= 64)
    );
}

#[test]
fn verify_bounds_against_every_completion_of_all_six_bucket_traces() {
    // Independent oracle enumerates terminal worlds without using the run counters.
    for code in 0u32..3u32.pow(6) {
        let mut digits = code;
        let mut runs = Runs::default();
        let mut trace = Vec::new();
        for second in 1..=6 {
            let state = [Decision::Clear, Decision::Hold, Decision::Block][(digits % 3) as usize];
            digits /= 3;
            trace.push(state);
            runs.advance(second, state);
        }
        let mut completions = Vec::new();
        for mask in 0u32..64 {
            let successful = |i: usize| mask & (1 << i) != 0;
            if trace.iter().enumerate().any(|(i, state)| match state {
                Decision::Clear => !successful(i),
                Decision::Block => successful(i),
                Decision::Hold => false,
            }) {
                continue;
            }
            let first = (2usize..6)
                .find(|&i| successful(i) && successful(i - 1) && successful(i - 2))
                .map(|i| (i as u32 + 1) * 1000);
            completions.push(first);
        }
        let possible = completions.iter().flatten().copied().min();
        let guaranteed = if completions.contains(&None) {
            None
        } else {
            completions.iter().flatten().copied().max()
        };
        assert_eq!(
            (runs.first_possible, runs.guaranteed_by),
            (possible, guaranteed),
            "{trace:?}"
        );
        for deadline in [3000, 3999, 4000, 5000, 5999, 6000] {
            let mut verdicts = completions
                .iter()
                .map(|end| end.is_some_and(|ms| ms <= deadline));
            let expected = if verdicts.clone().all(|met| met) {
                Decision::Clear
            } else if verdicts.any(|met| met) {
                Decision::Hold
            } else {
                Decision::Block
            };
            assert_eq!(runs.grade(deadline), expected, "{trace:?} by {deadline}");
        }
    }
}

#[test]
fn later_receipt_of_one_event_cannot_erase_a_breach_or_a_success() {
    for (slug, decision, late, correct, known) in [
        ("late-effect", Decision::Block, "1", "112", 10_001),
        ("deadline-recovery", Decision::Clear, "0", "113", 10_000),
    ] {
        let mut input = case(slug);
        let original = grade(&input);
        let mut repeat = input.buckets[9].attempts[0];
        repeat.time.as_mut().expect("event time").known_ms = 12_500;
        input.buckets[9].attempts.push(repeat);
        let repeated = grade(&input);
        assert_eq!(repeated.decision, decision);
        assert_eq!(repeated.summary, original.summary);
        assert_eq!(metric(&repeated, "Supplied reports"), "121");
        assert_eq!(metric(&repeated, "Independent attempts"), "120");
        assert_eq!(metric(&repeated, "Correct by bucket end"), correct);
        assert_eq!(metric(&repeated, "Confirmed late"), late);
        assert_eq!(metric(&repeated, "Unresolved slots"), "0");
        let bucket = repeated
            .findings
            .iter()
            .find(|f| f.id == "bucket-10")
            .expect("second 10");
        assert!(
            bucket
                .detail
                .contains(&format!("Earliest receipt at {known} ms"))
        );
        input.buckets[9].attempts.reverse();
        assert_eq!(grade(&input), repeated);
    }
}

#[test]
fn corroboration_respects_the_cutoff_and_never_repairs_invalid_timing() {
    let mut input = case("late-effect");
    let mut copy = input.buckets[9].attempts[0];
    copy.time.as_mut().expect("event time").known_ms = 13_000;
    input.buckets[9].attempts.push(copy);
    for (cutoff, expected, withheld) in [
        (10_000, Decision::Hold, "22"),
        (12_999, Decision::Block, "1"),
        (13_000, Decision::Block, "0"),
    ] {
        input.as_of_ms = cutoff;
        let result = grade(&input);
        assert_eq!(result.decision, expected);
        assert_eq!(metric(&result, "Reports after cutoff"), withheld);
    }
    // A receipt predating the end of its event interval stays unresolved,
    // even with another valid receipt for the same effect.
    input.buckets[9].attempts[10]
        .time
        .as_mut()
        .expect("event time")
        .known_ms = 10_000;
    let result = grade(&input);
    assert_eq!(result.decision, Decision::Hold);
    assert_eq!(metric(&result, "Confirmed late"), "0");
    input.buckets[9].attempts.reverse();
    assert_eq!(grade(&input), result);
}

#[test]
fn corroboration_keeps_conflicting_reports_and_shared_ids_unresolved() {
    let mut input = case("deadline-recovery");
    let mut copy = input.buckets[9].attempts[0];
    copy.time.as_mut().expect("event time").known_ms = 12_500;
    input.buckets[9].attempts.push(copy);
    for change in [
        "attempt",
        "effect",
        "outcome",
        "start",
        "end",
        "missing time",
    ] {
        let mut variant = input.clone();
        let row = &mut variant.buckets[9].attempts[10];
        match change {
            "attempt" => row.attempt_id = 901,
            "effect" => row.effect_id = Some(902),
            "outcome" => row.outcome = Outcome::Failed,
            "start" => row.time.as_mut().expect("event time").earliest_ms -= 1,
            "end" => row.time.as_mut().expect("event time").latest_ms += 1,
            _ => row.time = None,
        }
        let result = grade(&variant);
        assert_eq!(result.decision, Decision::Hold, "{change}");
        assert_eq!(metric(&result, "Unresolved slots"), "1", "{change}");
        variant.buckets[9].attempts.reverse();
        assert_eq!(grade(&variant), result);
    }
    for shared_attempt in [false, true] {
        let mut variant = input.clone();
        let row = &mut variant.buckets[11].attempts[0];
        if shared_attempt {
            row.attempt_id = copy.attempt_id;
        } else {
            row.effect_id = copy.effect_id;
        }
        let result = grade(&variant);
        assert_eq!(result.decision, Decision::Hold);
        assert_eq!(metric(&result, "Unresolved slots"), "2");
        assert_eq!(metric(&result, "Independent attempts"), "118");
    }
}

// Three successes through the deadline, a gap, and an unopened fifth bucket.
fn five_second_trial() -> Input {
    let mut buckets = Vec::new();
    for second in [1, 2, 3, 5] {
        let end = end_ms(second);
        buckets.push(Bucket {
            second,
            complete: Some(true),
            offered: Some(1),
            known_ms: Some(end),
            attempts: vec![Attempt {
                slot: 1,
                attempt_id: u32::from(second),
                effect_id: Some(10 + u32::from(second)),
                outcome: Outcome::Correct,
                time: Some(Time {
                    earliest_ms: end,
                    latest_ms: end,
                    known_ms: end,
                }),
            }],
        });
    }
    Input {
        seconds: 5,
        load: 1,
        deadline_ms: 3000,
        as_of_ms: 3999,
        route: None,
        buckets,
        comparison: None,
    }
}

#[test]
fn dated_reuse_is_visible_from_receipt_even_before_the_slot_opens() {
    let collisions = [(1, 15, "shares attempt 1"), (5, 11, "shares effect 11")];
    for (attempt, effect, reason) in collisions {
        let mut input = five_second_trial();
        let row = &mut input.buckets[3].attempts[0];
        row.attempt_id = attempt;
        row.effect_id = Some(effect);
        row.time = Some(Time {
            earliest_ms: 4000,
            latest_ms: 5000,
            known_ms: 1000,
        });
        for cutoff in [3000, 3999, 4000, 5000] {
            input.as_of_ms = cutoff;
            let report = grade(&input);
            assert_eq!(report.decision, Decision::Hold);
            assert_eq!(metric(&report, "Reports after cutoff"), "0");
            assert_eq!(metric(&report, "Independent attempts"), "2");
            assert_eq!(metric(&report, "Guaranteed by"), "none in horizon");
            for id in ["bucket-1", "bucket-5"] {
                let finding = report.findings.iter().find(|f| f.id == id).expect("bucket");
                assert_eq!(finding.decision, Decision::Hold);
                assert!(finding.detail.contains(reason));
                for pointer in ["/input/buckets/0", "/input/buckets/3"] {
                    assert!(finding.witnesses.iter().any(|p| p == pointer));
                }
            }
        }
        input.buckets[3].attempts[0]
            .time
            .as_mut()
            .expect("event time")
            .known_ms = 3500;
        let cuts = [(3499, Decision::Clear, "1"), (3500, Decision::Hold, "0")];
        for (cutoff, expected, withheld) in cuts {
            input.as_of_ms = cutoff;
            let report = grade(&input);
            assert_eq!(report.decision, expected);
            assert_eq!(metric(&report, "Reports after cutoff"), withheld);
        }
    }
}

#[test]
fn early_receipt_cannot_prove_an_impossible_effect_or_a_bucket_control() {
    let mut input = five_second_trial();
    for outcome in [Outcome::Failed, Outcome::Correct] {
        let row = &mut input.buckets[3].attempts[0];
        row.outcome = outcome;
        row.time = Some(Time {
            earliest_ms: 1000,
            latest_ms: 1000,
            known_ms: 1000,
        });
        for cutoff in [3999, 4000, 5000] {
            input.as_of_ms = cutoff;
            let report = grade(&input);
            assert_eq!(report.decision, Decision::Clear);
            assert_eq!(metric(&report, "Reports after cutoff"), "0");
            assert_eq!(metric(&report, "Independent attempts"), "3");
            assert_eq!(metric(&report, "Confirmed failed"), "0");
            assert_eq!(metric(&report, "Successful buckets"), "3");
        }
    }
    // A real on-time effect at opening still needs the bucket's closing control.
    input.buckets[3].attempts[0].time = Some(Time {
        earliest_ms: 4000,
        latest_ms: 4000,
        known_ms: 4000,
    });
    for (cutoff, successes) in [(4000, "3"), (4999, "3"), (5000, "4")] {
        input.as_of_ms = cutoff;
        let report = grade(&input);
        assert_eq!(metric(&report, "Correct by bucket end"), "4");
        assert_eq!(metric(&report, "Successful buckets"), successes);
    }
}

#[test]
fn undated_future_reports_cannot_reopen_earlier_attribution() {
    for (second, control, shared_attempt) in [
        (12_usize, Some(12_000), true),
        (12, Some(12_000), false),
        (12, None, true),
        (11, Some(11_000), false),
    ] {
        let mut input = case("deadline-recovery");
        input.as_of_ms = 10_000;
        let original = grade(&input);
        let future = &mut input.buckets[second - 1];
        future.known_ms = control;
        future.attempts[0].time = None;
        if shared_attempt {
            future.attempts[0].attempt_id = 81;
        } else {
            future.attempts[0].effect_id = Some(82);
        }
        let report = grade(&input);
        assert_eq!(report.decision, Decision::Clear);
        assert_eq!(report.metrics, original.metrics);
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.detail.contains("undated report"))
        );
        assert_eq!(metric(&report, "Reports after cutoff"), "20");
        assert_eq!(metric(&report, "Independent attempts"), "100");
        assert_eq!(metric(&report, "Guaranteed by"), "10000 ms");
        input.buckets.reverse();
        assert_eq!(grade(&input).metrics, report.metrics);
    }
}

#[test]
fn undated_visible_slots_stay_open_and_independent_failure_needs_no_control_clock() {
    for control in [None, Some(10_000), Some(13_001)] {
        let mut input = case("deadline-recovery");
        input.buckets[9].known_ms = control;
        input.buckets[9].attempts[0].time = None;
        let unresolved = grade(&input);
        assert_eq!(unresolved.decision, Decision::Hold);
        assert_eq!(metric(&unresolved, "Unresolved slots"), "1");
        let mut late = case("late-effect");
        late.buckets[9].known_ms = control;
        let blocked = grade(&late);
        assert_eq!(blocked.decision, Decision::Block);
        assert_eq!(metric(&blocked, "Confirmed late"), "1");
    }
}

#[test]
fn the_highlighted_window_tracks_the_grade_without_moving_the_deadline() {
    for (name, expected) in [
        ("deadline-recovery", Decision::Clear),
        ("missing-nine", Decision::Hold),
        ("late-recovery", Decision::Block),
    ] {
        let mut x = example(name).unwrap();
        let r = evaluate(&x).unwrap();
        assert_eq!(r.decision, expected);
        assert_eq!(metric(&r, "Window ending second"), "10");
        assert_eq!(metric(&r, "Last eligible second"), "10");
        if name == "missing-nine" {
            assert!(r.summary.contains("Second 9 is missing."));
        }
        x.deadline_ms = 9999;
        let first = evaluate(&x).unwrap();
        assert_eq!(first.decision, Decision::Block);
        assert_eq!(metric(&first, "Last eligible second"), "9");
        assert_eq!(metric(&first, "Window ending second"), "9");
        x.deadline_ms = 12000;
        let later = evaluate(&x).unwrap();
        assert_eq!(later.decision, Decision::Clear);
        assert_eq!(
            metric(&later, "Window ending second"),
            if name == "deadline-recovery" {
                "10"
            } else {
                "12"
            }
        );
        assert_eq!(metric(&later, "Last eligible second"), "12");
    }
}
