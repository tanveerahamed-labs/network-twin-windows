use super::*;
use crate::Verdict::{Block, Clear, Hold};
use std::collections::BTreeSet;

fn case(name: &str) -> Input {
    example(name).unwrap()
}

fn run(input: &Input) -> Report {
    evaluate(input).unwrap()
}

fn rules(bits: u8, n: usize) -> Vec<Rule> {
    (0..n)
        .map(|i| Rule {
            gate: format!("g{i}"),
            permit: bits & (1 << i) != 0,
        })
        .collect()
}

#[test]
fn examples_are_deterministic_strict_and_stable() {
    let expected = [
        ("baseline", Clear),
        ("temporary-broad", Block),
        ("endpoint-only", Hold),
        ("in-flight", Block),
        ("boundary-in-flight", Block),
        ("unknown-timing", Hold),
        ("atomic-cut", Clear),
        ("async-peer", Block),
        ("checkpoint-only", Clear),
        ("guessed-order", Hold),
        ("unknown-boundary", Hold),
        ("stale-atomic", Hold),
        ("partial-violation", Block),
    ];
    assert_eq!(
        CASES,
        expected.iter().map(|(name, _)| *name).collect::<Vec<_>>()
    );
    assert!(example("typo").is_err());
    for (name, decision) in expected {
        let input = case(name);
        let report = run(&input);
        assert_eq!(report.decision, decision, "{name}");
        assert_eq!(report.checkpoints, Clear);
        assert_eq!(report.actual_delivery, Hold);
        assert_eq!(
            Verdict::all(report.findings.iter().map(|f| f.verdict)),
            decision
        );
        let mut seen = BTreeSet::new();
        for f in &report.findings {
            assert!(seen.insert(&f.id) && f.id.is_ascii() && f.id.len() <= 96);
        }
        let copy: Input = serde_json::from_slice(&serde_json::to_vec(&input).unwrap()).unwrap();
        assert_eq!(input, copy);
        assert_eq!(report, run(&copy));
        let reopened: Report =
            serde_json::from_slice(&serde_json::to_vec(&report).unwrap()).unwrap();
        assert_eq!(report, reopened);
    }
    let mut value = serde_json::to_value(case("atomic-cut")).unwrap();
    value["families"][0]["atomic"][0]["update"]["unexpected"] = true.into();
    assert!(serde_json::from_value::<Input>(value).is_err());
}

#[test]
fn static_and_timed_contracts_are_distinct() {
    let temporary = run(&case("temporary-broad"));
    assert_eq!((temporary.terminal, temporary.continuous), (Clear, Block));
    assert_eq!(
        temporary
            .timeline
            .iter()
            .map(|s| s.isolated)
            .collect::<Vec<_>>(),
        [true, false, true]
    );
    assert_eq!(temporary.timeline[2].effect, Some(Effect::Compensate));
    assert_eq!(temporary.witness.unwrap().kind, Violation::StaticCut);
    let checkpoints = run(&case("checkpoint-only"));
    assert_eq!(
        (checkpoints.decision, checkpoints.continuous),
        (Clear, Block)
    );
    assert_eq!(checkpoints.timeline, temporary.timeline);
    for (name, kind, start) in [
        ("in-flight", Violation::InFlight, 0),
        ("boundary-in-flight", Violation::BoundaryInFlight, -1),
    ] {
        let report = run(&case(name));
        assert_eq!((report.static_cuts, report.in_flight), (Clear, Block));
        assert!(report.coverage.schedules_exhausted);
        assert!(report.timeline.iter().all(|s| s.isolated));
        let witness = report.witness.unwrap();
        assert_eq!(witness.kind, kind);
        assert_eq!(
            witness.passages,
            [
                Passage {
                    gate: "U".into(),
                    tick: start
                },
                Passage {
                    gate: "V".into(),
                    tick: 2
                }
            ]
        );
    }
    let mut short = case("in-flight");
    short.traffic.delays = Some(vec![Delay { min: 1, max: 1 }]);
    assert_eq!(run(&short).continuous, Clear);
    short.traffic.delays = Some(vec![Delay { min: 1, max: 2 }]);
    assert_eq!(run(&short).continuous, Block);
    short.traffic.boundary = None;
    assert_eq!(run(&short).continuous, Block);
}

#[test]
fn all_orders_are_covered_and_the_atomic_peer_is_independent() {
    let mut input = case("baseline");
    let baseline = run(&input);
    assert_eq!(
        (
            baseline.coverage.schedules,
            baseline.coverage.cuts,
            baseline.coverage.histories
        ),
        (3, 12, 15)
    );
    input.families[0].updates[1].after.clear();
    assert_eq!(run(&input).static_cuts, Block);
    let mut peer = case("async-peer");
    let found = run(&peer);
    assert_eq!(found.timeline[1].event, "cutover");
    assert_eq!(found.timeline[2].event, "close-peer");
    // An independently bound edge forces the peer to be closed first.
    peer.families[0].updates[1].after.push("close-peer".into());
    assert_eq!(run(&peer).decision, Hold);
    peer.families[0].atomic[0].update = peer.families[0].updates[1].clone();
    assert_eq!(run(&peer).decision, Clear);
    let mut cut = case("atomic-cut");
    cut.families[0].atomic.clear();
    assert_eq!(run(&cut).decision, Hold);
    let mut wrong = case("atomic-cut");
    wrong.families[0].atomic[0].subject = "Y".into();
    assert_eq!(run(&wrong).decision, Hold);
}

#[test]
fn no_assumed_schedules_unreachable_prefixes_or_guessed_proofs() {
    let mut input = case("baseline");
    input.families[0].updates[0].after.push("open-u".into());
    let report = run(&input);
    assert_eq!(report.continuous, Hold);
    assert_eq!(report.coverage.schedules, 0);
    let mut dead = case("temporary-broad");
    dead.families[0].updates[1].earliest = 1;
    dead.families[0].updates[1].latest = 1;
    let report = run(&dead);
    assert_eq!(report.continuous, Hold);
    assert!(report.witness.is_none());
    let mut unverified = case("temporary-broad");
    unverified.terminal[1].permit = false;
    assert_eq!(run(&unverified).decision, Hold);
    let mut empty = case("baseline");
    empty.families[0].updates.clear();
    assert_eq!(run(&empty).decision, Hold);
    empty.terminal[1].permit = true;
    let report = run(&empty);
    assert_eq!((report.terminal, report.decision), (Block, Block));
    assert_eq!(report.witness.unwrap().kind, Violation::Checkpoint);
    let mut partial = case("baseline");
    partial.exhaustive = false;
    assert_eq!(run(&partial).decision, Hold);
    let mut mixed = case("in-flight");
    let mut guessed = mixed.families[0].clone();
    guessed.id = "guessed".into();
    guessed.basis = Basis::Guessed;
    mixed.families.insert(0, guessed);
    assert_eq!(run(&mixed).decision, Block);
    let mut no_arrival = case("boundary-in-flight");
    no_arrival.traffic.boundary = Some(vec![]);
    assert_eq!(run(&no_arrival).decision, Hold);
}

#[test]
fn malformed_or_unbounded_inputs_are_rejected() {
    let mut invalid = case("baseline");
    invalid.initial.clear();
    assert!(evaluate(&invalid).is_err());
    let mut invalid = case("baseline");
    invalid.horizon = i16::MAX;
    assert!(evaluate(&invalid).is_err());
    let mut invalid = case("baseline");
    invalid.families[0].updates[1].after.push("missing".into());
    assert!(evaluate(&invalid).is_err());
    let mut invalid = case("baseline");
    invalid.families[0].updates[1].writes[0].gate = "other".into();
    assert!(evaluate(&invalid).is_err());
    let mut invalid = case("baseline");
    invalid.families[0].updates[1].id = "close-v".into();
    assert!(evaluate(&invalid).is_err());
    let mut invalid = case("baseline");
    invalid.traffic.delays = Some(vec![Delay {
        min: 0,
        max: i16::MAX,
    }]);
    assert!(evaluate(&invalid).is_err());
    let mut invalid = case("boundary-in-flight");
    invalid.traffic.boundary.as_mut().unwrap()[0][0].tick = 0;
    assert!(evaluate(&invalid).is_err());
}

fn crowded(n: usize, horizon: i16) -> Input {
    let mut input = case("baseline");
    input.horizon = horizon;
    input.initial = rules(0b111110, 6);
    input.terminal = rules(0, 6);
    input.traffic.delays = Some(vec![
        Delay {
            min: 1,
            max: horizon
        };
        5
    ]);
    input.families[0].updates = (0..n)
        .map(|i| Update {
            id: format!("update-{i}"),
            kind: Effect::Install,
            after: vec![],
            earliest: 1,
            latest: horizon,
            writes: vec![input.terminal[1 + i % 5].clone()],
        })
        .collect();
    input
}

#[test]
fn a_large_safe_family_cannot_starve_a_short_admitted_violation() {
    let mut i = crowded(8, 12);
    i.families[0].id = "a-expensive".into();
    let mut short = i.families[0].clone();
    short.id = "z-decisive".into();
    short.updates = (0..7)
        .map(|i| Update {
            id: format!("change-{i}"),
            kind: Effect::Install,
            after: vec![],
            earliest: i as i16 + 1,
            latest: i as i16 + 1,
            writes: vec![if i == 0 {
                rules(0b111111, 6)[0].clone()
            } else {
                rules(0, 6)[i - 1].clone()
            }],
        })
        .collect();
    i.families.push(short);
    let r = run(&i);
    assert_eq!(r.decision, Block);
    let witness = r.witness.as_ref().unwrap();
    assert_eq!(witness.family.as_deref(), Some("z-decisive"));
    assert_eq!(witness.tick, 1);
    assert!(r.coverage.search_nodes <= 32_768);
    i.families.reverse();
    i.families[0].updates.reverse();
    assert_eq!(r, run(&i));
    i.families[0].basis = Basis::Guessed;
    assert_eq!(run(&i).decision, Hold);
}

#[test]
fn search_limits_never_authorize_a_clearance() {
    let crowded_orders = run(&crowded(8, 12));
    assert_eq!(crowded_orders.decision, Hold);
    assert_eq!(crowded_orders.coverage.search_nodes, 32_768);
    assert!(!crowded_orders.coverage.schedules_exhausted);
    let crowded_times = run(&crowded(5, 8));
    assert_eq!(crowded_times.decision, Hold);
    assert_eq!(crowded_times.coverage.histories, 262_144);
    assert!(crowded_times.coverage.schedules_exhausted);
    assert!(!crowded_times.coverage.histories_exhausted);
}

// Independent truth table. Allocate slots directly, reject predecessor inversions,
// and compute each gate's value from its own effective slot. This never invokes
// the production order search, mask updates or passage enumeration.
fn truth_table(
    initial: u8,
    terminal: u8,
    edges: u8,
    first: i16,
    second: i16,
) -> (bool, bool, usize) {
    let mut cut = false;
    let mut crossed = false;
    let mut count = 0;
    for [u, v, w] in [
        [1, 2, 3],
        [1, 3, 2],
        [2, 1, 3],
        [2, 3, 1],
        [3, 1, 2],
        [3, 2, 1],
    ] {
        if (edges & 1 != 0 && u > v) || (edges & 2 != 0 && u > w) || (edges & 4 != 0 && v > w) {
            continue;
        }
        count += 1;
        let allows = |gate: u8, at: i16, slot: i16| {
            let state = if at < slot { initial } else { terminal };
            state & gate != 0
        };
        for t in 0..=3 {
            cut |= allows(1, t, u) && allows(2, t, v) && allows(4, t, w);
            if t + first + second <= 3 {
                crossed |=
                    allows(1, t, u) && allows(2, t + first, v) && allows(4, t + first + second, w);
            }
        }
    }
    (cut, crossed, count)
}

#[test]
fn differential_three_gates_all_1536_small_models() {
    let mut checked = 0;
    for initial in 0..8 {
        for terminal in 0..8 {
            for edges in 0..8 {
                for (first, second) in [(1, 1), (1, 2), (2, 1)] {
                    let mut input = case("baseline");
                    input.initial = rules(initial, 3);
                    input.terminal = rules(terminal, 3);
                    input.traffic.delays =
                        Some([first, second].map(|d| Delay { min: d, max: d }).to_vec());
                    let f = &mut input.families[0];
                    f.updates = input
                        .terminal
                        .iter()
                        .map(|r| Update {
                            id: r.gate.clone(),
                            kind: Effect::Install,
                            after: vec![],
                            earliest: 1,
                            latest: 3,
                            writes: vec![r.clone()],
                        })
                        .collect();
                    if edges & 1 != 0 {
                        f.updates[1].after.push("g0".into());
                    }
                    if edges & 2 != 0 {
                        f.updates[2].after.push("g0".into());
                    }
                    if edges & 4 != 0 {
                        f.updates[2].after.push("g1".into());
                    }
                    let (cut, crossed, count) =
                        truth_table(initial, terminal, edges, first, second);
                    let report = run(&input);
                    assert_eq!(report.static_cuts, if cut { Block } else { Clear });
                    assert_eq!(
                        report.continuous,
                        if cut || crossed { Block } else { Clear }
                    );
                    if !cut {
                        assert_eq!(report.coverage.schedules, count);
                        assert_eq!(report.in_flight, if crossed { Block } else { Clear });
                    }
                    checked += 1;
                }
            }
        }
    }
    assert_eq!(checked, 1536);
}

// All four-tick two-gate trajectories, the six contiguous positive delay
// ranges ending by tick three, and a known-empty or pre-crossed boundary.
// The oracle directly pairs admission and exit ticks from the truth table.
#[test]
fn differential_3072_timed_and_boundary_models() {
    let mut checked = 0;
    for pattern in 0u16..256 {
        let at = |tick: usize| ((pattern >> (2 * tick)) & 3) as u8;
        let mut input = case("baseline");
        input.initial = rules(at(0), 2);
        input.terminal = rules(at(3), 2);
        let f = &mut input.families[0];
        f.updates.clear();
        for tick in 1..=3 {
            let update = Update {
                id: format!("step-{tick}"),
                kind: Effect::Install,
                after: vec![],
                earliest: tick as i16,
                latest: tick as i16,
                writes: rules(at(tick), 2),
            };
            f.atomic.push(Atomic {
                subject: input.subject.clone(),
                revision: input.revision.clone(),
                family: f.id.clone(),
                update: update.clone(),
            });
            f.updates.push(update);
        }
        let static_open = (0..=3).any(|t| at(t) == 3);
        for min in 1..=3 {
            for max in min..=3 {
                input.traffic.delays = Some(vec![Delay { min, max }]);
                for resident in [true, false] {
                    input.traffic.boundary = Some(if resident {
                        vec![vec![Passage {
                            gate: "g0".into(),
                            tick: -1,
                        }]]
                    } else {
                        vec![]
                    });
                    let mut through = false;
                    for exit in 0..=3 {
                        if at(exit as usize) & 2 == 0 {
                            continue;
                        }
                        for enter in -1..exit {
                            let feasible = if enter == -1 {
                                resident
                            } else {
                                at(enter as usize) & 1 == 1
                            };
                            through |= feasible && (min..=max).contains(&(exit - enter));
                        }
                    }
                    let report = run(&input);
                    assert_eq!(
                        report.decision,
                        if static_open || through { Block } else { Clear }
                    );
                    if !static_open && through {
                        let witness = report.witness.unwrap();
                        let [entry, exit] = &witness.passages[..] else {
                            panic!("Missing passage")
                        };
                        assert!(if entry.tick < 0 {
                            resident && entry.tick == -1
                        } else {
                            at(entry.tick as usize) & 1 == 1
                        });
                        assert_eq!(at(exit.tick as usize) & 2, 2);
                        assert!((min..=max).contains(&(exit.tick - entry.tick)));
                    }
                    checked += 1;
                }
            }
        }
    }
    assert_eq!(checked, 3072);
}

#[test]
fn coverage_counts_only_inspected_cuts_and_distinct_prefixes() {
    let report = run(&case("temporary-broad"));
    assert_eq!(report.coverage.cuts, 2);
    assert_eq!(report.timeline.len(), 3);
    let mut repeated = case("boundary-in-flight");
    let boundary = repeated.traffic.boundary.as_mut().unwrap();
    boundary.push(boundary[0].clone());
    assert!(evaluate(&repeated).is_err());
}
