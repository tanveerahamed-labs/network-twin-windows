use super::*;

fn trial(input: &Input) -> Score {
    score(simulate(input).unwrap()).unwrap()
}

fn display(q: Request, elapsed_us: u64) -> Record {
    Record {
        id: q.id,
        client: q.client,
        requested_root: q.root,
        outcome: Outcome::Display {
            at_us: q.arrival_us + elapsed_us,
            answer: q.reference(),
        },
    }
}

#[test]
fn every_second_rotates_twenty_clients_and_preserves_the_frozen_mix() {
    let rows: Vec<_> = schedule().collect();
    assert_eq!(rows.len(), 96_000);
    let mut totals = [[0_usize; 3]; 3];
    let mut clients = [[0; 3]; 20];
    let mut revisions = [[false; 30]; 3];
    let mut controls = [[false; 5]; 201];
    for (second, chunk) in rows.as_chunks::<20>().0.iter().enumerate() {
        let mut mix = [0; 3];
        let mut seen = [false; 20];
        let phase = usize::from(second >= 3_600) + usize::from(second >= 4_500);
        for (offset, &q) in chunk.iter().enumerate() {
            let id = second * 20 + offset + 1;
            assert_eq!(q.id as usize, id);
            assert_eq!(q.arrival_us, (id as u64 - 1) * 50_000);
            assert_eq!(q.phase as usize, phase);
            assert_eq!(q.root == Root::Successor, second >= 4_500);
            let client = usize::from(q.client) - 1;
            assert!(!seen[client]);
            seen[client] = true;
            mix[q.class as usize] += 1;
            clients[client][q.class as usize] += 1;
            totals[phase][q.class as usize] += 1;
            assert_eq!(q.ordinal, totals[phase][q.class as usize]);
            if let Some(probe) = q.probe {
                assert_eq!(phase, 2);
                let i = match probe.service {
                    Service::Orders => {
                        assert!((1..=200).contains(&probe.heavy_subject));
                        usize::from(probe.heavy_subject) - 1
                    }
                    Service::Billing => {
                        assert_eq!(probe.heavy_subject, 1);
                        200
                    }
                };
                let slot = &mut controls[i][probe.witness as usize];
                assert!(!*slot);
                *slot = true;
            }
            match q.reference().result {
                Payload::Inventory { rows, .. } => assert_eq!(rows, 100),
                Payload::ExactFlow { transitions, .. } => {
                    assert!((1..=20).contains(&transitions));
                    if q.probe.is_some() {
                        assert_eq!(transitions, 20);
                    }
                }
                Payload::History {
                    revision, anchor, ..
                } => {
                    assert_eq!(anchor, q.root);
                    revisions[phase][usize::from(revision) - 1] = true;
                }
            }
        }
        assert_eq!(mix, [12, 5, 3]);
    }
    assert_eq!(clients, [[2_880, 1_200, 720]; 20]);
    assert_eq!(
        totals,
        [
            [43_200, 18_000, 10_800],
            [10_800, 4_500, 2_700],
            [3_600, 1_500, 900]
        ]
    );
    assert_eq!(revisions, [[true; 30]; 3]);
    assert_eq!(controls, [[true; 5]; 201]);
}

#[test]
fn supplied_records_use_frozen_arrivals_even_across_cuts_and_drain() {
    let ordered = score(schedule().map(|q| display(q, 100_000))).unwrap();
    assert!(ordered.passes());
    let reversed = score(schedule().rev().map(|q| display(q, 100_000))).unwrap();
    assert_eq!(ordered, reversed);
    let mut rows: Vec<_> = schedule().map(|q| display(q, 1)).collect();
    // The final exact flow arrives at 79:59.950, so even 80:12 is too late.
    let last = schedule().next_back().unwrap();
    assert_eq!(last.id, 96_000);
    rows[95_999] = display(last, 12_000_000);
    assert!(score(rows.iter().copied()).unwrap().passes());
    rows[95_999] = display(last, 12_000_001);
    let result = score(rows).unwrap();
    assert_eq!(
        result.cells[7].first_failed_probe,
        Some((96_000, Issue::Late))
    );
    assert!(!result.passes());
}

#[test]
fn deadlines_are_inclusive_with_exact_microseconds_for_every_class() {
    let result = score(schedule().map(|q| {
        let deadline = [5_000_000, 12_000_000, 10_000_000][q.class as usize];
        let delay = match q.ordinal {
            1 => deadline - 1,
            2 => deadline,
            3 => deadline + 1,
            _ => 1,
        };
        display(q, delay)
    }))
    .unwrap();
    for cell in result.cells {
        assert_eq!(cell.misses, 1);
        assert_eq!(cell.first_miss.unwrap().1, Issue::Late);
    }
}

#[test]
fn strict_nearest_rank_boundaries_hold_in_all_nine_groups() {
    for (percent, thresholds) in [(95, [1, 3, 2]), (99, [3, 8, 6])] {
        for delta in [-1_i64, 0, 1] {
            let result = score(schedule().map(|q| {
                let n = q.phase.count(q.class);
                let slow = n * (100 - percent) / 100 + 1;
                let limit = thresholds[q.class as usize] * SECOND;
                display(
                    q,
                    if q.ordinal <= slow {
                        limit.checked_add_signed(delta).unwrap()
                    } else {
                        0
                    },
                )
            }))
            .unwrap();
            assert_eq!(result.passes(), delta < 0);
            for cell in result.cells {
                assert_eq!(cell.misses, 0);
                assert_eq!(cell.passes(), delta < 0);
                let observed = if percent == 95 { cell.p95 } else { cell.p99 };
                assert_eq!(
                    observed,
                    Latency::Micros(
                        (thresholds[cell.class as usize] * SECOND)
                            .checked_add_signed(delta)
                            .unwrap()
                    )
                );
            }
        }
    }
}

#[test]
fn infinity_stays_in_the_correct_percentile_denominator() {
    let mut input = example("percentile").unwrap();
    for (misses, inf95, inf99) in [
        (108, false, false),
        (109, false, true),
        (540, false, true),
        (541, true, true),
    ] {
        input.edits[0].count = misses;
        input.edits[0].effect = Effect::Rejected {};
        let result = trial(&input);
        let cell = &result.cells[3];
        assert_eq!(cell.p95 == Latency::Infinity, inf95);
        assert_eq!(cell.p99 == Latency::Infinity, inf99);
        assert_eq!(cell.misses, misses);
        assert_eq!(cell.hard_errors, 0);
    }
}

#[test]
fn no_aggregate_can_hide_an_excess_miss_in_any_class() {
    let expected = [43, 18, 10, 10, 4, 2, 3, 1, 0];
    for extra in [0, 1] {
        let result = score(schedule().map(|q| {
            let mut r = display(q, 0);
            // Skip the first three continuation controls before using any budget.
            let count = expected[q.phase.index(q.class)] + extra;
            let first = if q.phase != Phase::Continuation {
                1
            } else {
                [4, 1, 2][q.class as usize]
            };
            if (first..first + count).contains(&q.ordinal) {
                r.outcome = Outcome::Timeout {};
            }
            r
        }))
        .unwrap();
        for (i, cell) in result.cells.iter().enumerate() {
            assert_eq!(cell.budget(), expected[i]);
            assert_eq!(cell.misses, expected[i] + extra);
            assert_eq!(cell.failed_probes, 0);
            assert_eq!(cell.passes(), extra == 0);
        }
        assert_eq!(result.passes(), extra == 0);
    }
}

#[test]
fn a_mandatory_failure_blocks_even_with_two_inventory_misses_left() {
    let mut input = example("mandatory").unwrap();
    let result = trial(&input);
    assert_eq!(result.cells[6].misses, 1);
    assert_eq!(result.cells[6].budget(), 3);
    assert_eq!(
        result.cells[6].first_failed_probe,
        Some((90_001, Issue::Late))
    );
    assert_eq!(result.cells[6].hard_errors, 0);
    assert!(!result.passes());
    input.edits[0].first = 4;
    assert!(trial(&input).passes());
}

#[test]
fn a_blackout_holds_pending_displays_without_changing_arrivals() {
    let result = trial(&example("blackout").unwrap());
    // Three inventory replies due at or after 60:00 originated before the cut.
    assert_eq!(result.cells[0].misses, 3);
    assert_eq!(result.cells[3].misses, 480);
    assert_eq!(result.cells[4].misses, 165);
    assert_eq!(result.cells[5].misses, 105);
    assert_eq!(result.cells[3].first_miss, Some((72_001, Issue::Late)));
    assert_eq!(result.records, 96_000);
    assert!(!result.passes());
}

#[test]
fn wrong_results_bindings_and_proofs_are_hard_even_when_late() {
    let result = score(schedule().map(|q| {
        let mut row = display(q, 0);
        if q.ordinal == 1 {
            let Outcome::Display {
                ref mut answer,
                ref mut at_us,
            } = row.outcome
            else {
                unreachable!()
            };
            match q.phase.index(q.class) {
                0 => row.requested_root = Root::Successor,
                1 => row.client = 0,
                2 => *at_us = 0,
                3 => answer.cursor_id += 1,
                4 => answer.proof_id += 1,
                5 => answer.root = Root::Successor,
                6 => answer.probe = None,
                7 => {
                    *at_us = u64::MAX;
                    answer.result = Payload::Inventory {
                        first_row: 1,
                        rows: 1,
                    };
                }
                _ => answer.proof_root = Root::Previous,
            }
        }
        row
    }))
    .unwrap();
    let wanted = [
        Issue::WrongRoot,
        Issue::WrongClient,
        Issue::BeforeArrival,
        Issue::MisboundCursor,
        Issue::StaleProof,
        Issue::WrongRoot,
        Issue::Incorrect,
        Issue::Incorrect,
        Issue::StaleProof,
    ];
    for (cell, issue) in result.cells.iter().zip(wanted) {
        assert_eq!(cell.first_hard.unwrap().1, issue);
        assert_eq!(cell.hard_errors, 1);
        assert!(!cell.passes());
    }
    let mut input = example("stale-root").unwrap();
    input.edits[0].effect = Effect::WrongHistoryAnchor {};
    assert_eq!(
        trial(&input).cells[8].first_hard.unwrap().1,
        Issue::Incorrect
    );
}

#[test]
fn repeated_records_and_foreign_ids_cannot_replace_missing_ids() {
    let mut rows: Vec<_> = schedule().map(|q| display(q, 0)).collect();
    rows[1] = rows[0];
    rows[2].id = 0;
    rows[3].id = u32::MAX;
    let a = score(rows.iter().copied()).unwrap();
    let b = score(rows.into_iter().rev()).unwrap();
    assert_eq!(a, b);
    assert_eq!(
        (a.records, a.duplicates, a.unknown_ids, a.missing_ids),
        (96_000, 1, 2, 3)
    );
    assert_eq!(a.cells[0].first_hard, Some((1, Issue::DuplicateId)));
    assert_eq!(a.cells[1].first_hard, Some((2, Issue::MissingId)));
    assert!(!a.passes());
    let empty = score([]).unwrap();
    assert_eq!(empty.missing_ids, 96_000);
    assert!(empty.cells.iter().all(|cell| cell.p95 == Latency::Infinity));
    let row = display(schedule().next().unwrap(), 0);
    assert!(score(std::iter::repeat_n(row, 192_001)).is_err());
}

#[test]
fn recorded_failures_each_cost_one_miss_but_do_not_invent_wrong_answers() {
    let mut input = example("steady").unwrap();
    for (i, effect) in [
        Effect::Refused {},
        Effect::Rejected {},
        Effect::Canceled {},
        Effect::Timeout {},
        Effect::Incomplete {},
    ]
    .into_iter()
    .enumerate()
    {
        input.edits.push(Edit {
            phase: Phase::FirstHour,
            class: Class::Inventory,
            first: i + 1,
            count: 1,
            effect,
        });
    }
    let result = trial(&input);
    assert!(result.passes());
    assert_eq!(result.cells[0].misses, 5);
    assert_eq!(result.cells[0].hard_errors, 0);
}

#[test]
fn refuse_ambiguous_or_out_of_bounds_edits_and_unknown_fields() {
    assert!(example("not-an-example").is_err());
    let valid = example("deadline").unwrap();
    let mut changed = valid.clone();
    changed.edits[1].first = 1;
    assert!(simulate(&changed).is_err());
    for (first, count) in [(0, 1), (1, 0), (10_800, 2), (usize::MAX, 2)] {
        let mut bad = valid.clone();
        bad.edits[0].first = first;
        bad.edits[0].count = count;
        assert!(simulate(&bad).is_err());
    }
    let mut bad = valid.clone();
    bad.edits[0].effect = Effect::WrongHistoryAnchor {};
    assert!(simulate(&bad).is_err());
    bad = valid.clone();
    bad.edits[0].effect = Effect::DisplayAfter {
        elapsed_us: u64::MAX,
    };
    assert!(simulate(&bad).is_err());
    bad = valid.clone();
    bad.blackout_duration_us = u64::MAX;
    assert!(simulate(&bad).is_err());
    bad = valid.clone();
    bad.history_us = DRAIN_US + 1;
    assert!(simulate(&bad).is_err());
    bad = valid.clone();
    bad.edits = vec![valid.edits[0].clone(); 257];
    assert!(simulate(&bad).is_err());
    for ptr in ["", "/edits/0", "/edits/0/effect"] {
        let mut json = serde_json::to_value(&valid).unwrap();
        json.pointer_mut(ptr).unwrap()["claimed_pass"] = true.into();
        assert!(serde_json::from_value::<Input>(json).is_err());
    }
}

#[test]
fn examples_recompute_and_witnesses_resolve_to_input_fields() {
    for &(slug, _) in examples() {
        let input = example(slug).unwrap();
        let value = serde_json::to_value(&input).unwrap();
        let output = evaluate(&serde_json::from_value(value.clone()).unwrap()).unwrap();
        assert_eq!(
            output.grade == Grade::Clear,
            matches!(slug, "steady" | "deadline"),
            "{slug}"
        );
        assert_eq!(output.points.len(), 9);
        assert_eq!(output.findings.len(), 11);
        for item in output.findings {
            for path in item.witnesses {
                assert!(value.pointer(&path).is_some(), "{slug} {path}");
            }
        }
    }
}
