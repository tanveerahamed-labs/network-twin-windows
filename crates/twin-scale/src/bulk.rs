//! Twin 3.3 §§32, 32U, 32W, 32Y, 32Z. Two virtual drivers and an outcome grader.
//! No wall clock, solver, persistence, transport or live system is exercised.

use crate::{Grade, Study};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

mod grader;
pub use grader::{Audit, Rolling, grade_trace, rolling_floor};
#[cfg(test)]
mod tests;

const SLOTS: usize = 8;
const SECOND: u64 = 1_000_000;
const WINDOW: u64 = 300 * SECOND;
const SWITCH: u64 = 15 * WINDOW;
const END: u64 = 16 * WINDOW;
const DRAIN: u64 = 17 * WINDOW;
const REFILL: u64 = 100_000;
const ORIGINALS: u32 = 1_000;
const REQUIRED: u32 = 67;
const WIDTH: u64 = 16_384;
// Even the fastest allowed service (5 s) produces at most 960 rows per slot.
// Leave a little space for independent negative controls and early refusals.
const MAX_ROWS: usize = 8_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub primary_us: u64,
    pub comparison_us: u64,
    pub successor_us: u64,
    pub stratum_step_us: u64,
    pub validation_us: u64,
    pub refill_us: u64,
    pub trial: Trial,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trial {
    Steady,
    WindowGap,
    PauseReplacement,
    MissingProof,
    StaleRoot,
    SubstituteClass,
    LoseInFlight,
    Timeout,
    Undrained,
}

pub fn examples() -> &'static [(&'static str, &'static str)] {
    &[
        ("steady", "Two speeds, same 67 successor classes"),
        ("window-trap", "Sixteen good windows can hide a gap"),
        ("slow-refill", "One replacement slot waits too long"),
        ("missing-proof", "The last branch lacks a witness"),
        ("stale-root", "The first successor answer uses the old root"),
        ("substitution", "An extra result replaces a required class"),
        (
            "lost-inflight",
            "A previous request is canceled at handover",
        ),
        ("timeout", "A replacement times out"),
        ("drain", "One trailing job never finishes"),
    ]
}

pub fn example(slug: &str) -> Result<Input> {
    let mut input = Input {
        primary_us: 24 * SECOND,
        comparison_us: 28 * SECOND,
        successor_us: 24 * SECOND,
        stratum_step_us: 500_000,
        validation_us: 50_000,
        refill_us: 10_000,
        trial: Trial::Steady,
    };
    input.trial = match slug {
        "steady" => Trial::Steady,
        "window-trap" => {
            // Synchronized groups of eight every 24 s. Stretch the group
            // dispatched at 504 s without pausing the driver.
            input.primary_us = 24 * SECOND - input.validation_us;
            input.stratum_step_us = 0;
            input.refill_us = 0;
            Trial::WindowGap
        }
        "slow-refill" => Trial::PauseReplacement,
        "missing-proof" => Trial::MissingProof,
        "stale-root" => Trial::StaleRoot,
        "substitution" => Trial::SubstituteClass,
        "lost-inflight" => Trial::LoseInFlight,
        "timeout" => Trial::Timeout,
        "drain" => Trial::Undrained,
        _ => bail!("unknown bulk example"),
    };
    Ok(input)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Leg {
    Primary,
    Comparison,
}

/// Each stream uses a separate one-based ID space. Replacement ordinals
/// continue across the cut. Required ordinals never depend on that counter.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(
    tag = "stream",
    content = "ordinal",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Class {
    Original(u32),
    Replacement(u32),
    Required(u32),
}

impl Class {
    fn number(self) -> u32 {
        match self {
            Self::Original(i) | Self::Replacement(i) | Self::Required(i) => i,
        }
    }

    // Four tiers in rotation. Exactly 250 originals occupy each tier.
    fn tier(self) -> u8 {
        ((self.number() - 1) % 4) as u8
    }

    // Synthetic address spaces are disjoint for the bounded ledger.
    fn key(self, root: Root) -> u64 {
        let stream = match self {
            Self::Original(_) => 0,
            Self::Replacement(_) => 10_000,
            Self::Required(_) => 20_000,
        };
        let version = if root == Root::Old { 0 } else { 30_000 };
        version + stream + u64::from(self.number())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Root {
    Old,
    Successor,
}

/// A half-open run of consecutive synthetic labels, one occurrence each.
/// This compact fixture assumes every modeled branch has a return.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span {
    pub first: u64,
    pub past: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    pub root: Root,
    pub answer: u64,
    pub branches: Span,
    pub returns: Span,
    pub witnesses: Span,
    pub frontier: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case", deny_unknown_fields)]
pub enum Outcome {
    Answer {
        computed_us: u64,
        checked_us: u64,
        proof: Proof,
    },
    Refused {
        at_us: u64,
    },
    TimedOut {
        at_us: u64,
    },
    Canceled {
        at_us: u64,
    },
    Pending,
}

impl Outcome {
    fn released(self) -> u64 {
        match self {
            Self::Answer { checked_us, .. } => checked_us,
            Self::Refused { at_us } | Self::TimedOut { at_us } | Self::Canceled { at_us } => at_us,
            Self::Pending => DRAIN,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dispatch {
    pub slot: u8,
    pub start_us: u64,
    pub class: Class,
    pub root: Root,
    pub tier: u8,
    pub outcome: Outcome,
}

// Synthetic candidate. Encode the four independent eight-way choices and
// four members as one mixed-radix range. Its answer is the sum of its labels.
// The grader checks the endpoint equations independently in grader.rs.
fn produce(class: Class, root: Root) -> Proof {
    let n = 8_u64.pow(4) * 4;
    let base = class.key(root) * n;
    Proof {
        root,
        answer: base * n + n * (n - 1) / 2,
        branches: Span {
            first: base,
            past: base + n,
        },
        returns: Span {
            first: base + (1 << 40),
            past: base + (1 << 40) + n,
        },
        witnesses: Span {
            first: (1 << 42) + base * 4,
            past: (1 << 42) + base * 4 + n * (1 + u64::from(class.tier())),
        },
        frontier: None,
    }
}

fn validate(input: &Input) -> Result<()> {
    for value in [input.primary_us, input.comparison_us, input.successor_us] {
        ensure!(
            (5 * SECOND..=600 * SECOND).contains(&value),
            "bulk service must be 5 to 600 seconds"
        );
    }
    ensure!(
        input.stratum_step_us <= 30 * SECOND,
        "bulk tier step exceeds 30 seconds"
    );
    ensure!(
        input.validation_us <= 60 * SECOND,
        "bulk validation exceeds 60 seconds"
    );
    ensure!(input.refill_us <= WINDOW, "bulk refill exceeds 300 seconds");
    Ok(())
}

/// Generate an event trace in dispatch order. Ties use ascending slot number.
/// The next slot becomes available only after its own terminal event plus refill.
/// All times are integer microseconds. Inputs cap all clock arithmetic below 7e9.
pub fn simulate(input: &Input, leg: Leg) -> Result<Vec<Dispatch>> {
    Ok(generate(input, leg)?.0)
}

fn generate(input: &Input, leg: Leg) -> Result<(Vec<Dispatch>, bool)> {
    validate(input)?;
    let trial = if leg == Leg::Primary {
        input.trial
    } else {
        Trial::Steady
    };
    let early = if leg == Leg::Primary {
        input.primary_us
    } else {
        input.comparison_us
    };
    let mut available = [0_u64; SLOTS];
    let (mut originals, mut replacement, mut required) = (0, 0, 0);
    let mut rows = Vec::new();
    let mut exercised = trial == Trial::Steady;
    while let Some((slot, &start)) = available.iter().enumerate().min_by_key(|&(_, at)| at) {
        if start >= END {
            break;
        }
        ensure!(rows.len() < MAX_ROWS, "bulk trace exceeds the row budget");
        let successor = start >= SWITCH;
        let root = if successor {
            Root::Successor
        } else {
            Root::Old
        };
        let mut class = if successor && required < REQUIRED {
            required += 1;
            Class::Required(required)
        } else if originals < ORIGINALS {
            originals += 1;
            Class::Original(originals)
        } else {
            replacement += 1;
            Class::Replacement(replacement)
        };
        if trial == Trial::SubstituteClass && class == Class::Required(67) {
            // Same tier and service cost but an unreserved, otherwise unused ID.
            class = Class::Replacement(7_999);
            exercised = true;
        }
        let tier = class.tier();
        let service = if successor { input.successor_us } else { early };
        let mut compute = start + service + input.stratum_step_us * u64::from(tier);
        if trial == Trial::WindowGap && (504 * SECOND..520 * SECOND).contains(&start) {
            compute += 168 * SECOND;
            exercised = true;
        }
        let checked = compute + input.validation_us;
        let mut proof = produce(class, root);
        if trial == Trial::MissingProof && class == Class::Original(67) {
            proof.witnesses.past -= 1;
            proof.frontier = Some((WIDTH - 1) as u32);
            exercised = true;
        }
        if trial == Trial::StaleRoot && class == Class::Required(1) {
            proof = produce(class, Root::Old);
            exercised = true;
        }
        let outcome = if trial == Trial::Timeout && class == Class::Replacement(1) {
            exercised = true;
            Outcome::TimedOut {
                at_us: start + WINDOW,
            }
        } else if trial == Trial::LoseInFlight && !exercised && start < SWITCH && checked > SWITCH {
            exercised = true;
            Outcome::Canceled { at_us: SWITCH }
        } else if trial == Trial::Undrained && !exercised && checked > END {
            exercised = true;
            Outcome::Pending
        } else if checked > DRAIN {
            Outcome::Pending
        } else {
            Outcome::Answer {
                computed_us: compute,
                checked_us: checked,
                proof,
            }
        };
        let pause = trial == Trial::PauseReplacement && class == Class::Replacement(1);
        exercised |= pause;
        let refill = if pause {
            input.refill_us.max(REFILL + 1)
        } else {
            input.refill_us
        };
        available[slot] = outcome.released() + refill;
        rows.push(Dispatch {
            slot: slot as u8,
            start_us: start,
            class,
            root,
            tier,
            outcome,
        });
    }
    Ok((rows, exercised))
}

fn decision(pass: bool) -> Grade {
    if pass { Grade::Clear } else { Grade::Block }
}

fn interval(floor: &Rolling) -> String {
    format!(
        "{} in ({}, {}] us",
        floor.minimum,
        floor.at_us - WINDOW,
        floor.at_us
    )
}

fn delay(wait: Option<u64>) -> String {
    wait.map_or_else(|| "undispatched".to_string(), |us| us.to_string())
}

fn report(a: &Audit, b: &Audit) -> Study {
    let mut r = Study::new(
        "bulk",
        "Can eight slots keep every class on time through handover?",
        "Two virtual 80-minute schedules use different early service settings and one fixed successor fixture. A is the selected trial. B uses the comparison setting without the injected fault. Bars show A’s 16 fixed windows and both rolling minima. Values are simulated.",
        "Compare each rolling minimum with 67. Inspect the first failed class or slot gap before adjusting the modeled service time. A live software run would still need independent answers, measured clocks and concurrent workloads.",
    );
    let schedule = || {
        vec![
            "/primary_us".into(),
            "/comparison_us".into(),
            "/successor_us".into(),
            "/stratum_step_us".into(),
            "/validation_us".into(),
            "/refill_us".into(),
            "/trial".into(),
        ]
    };
    let pair = |left: u64, right: u64| format!("{left} / {right}");
    r.metric("Dispatches A / B", pair(a.jobs as u64, b.jobs as u64));
    r.metric(
        "Counted through minute 80 A / B",
        pair(a.floor.total.into(), b.floor.total.into()),
    );
    r.metric("A weakest rolling window", interval(&a.floor));
    r.metric("B weakest rolling window", interval(&b.floor));
    r.metric(
        "Largest empty slot gap, us A / B",
        pair(a.largest_gap_us, b.largest_gap_us),
    );
    r.metric(
        "Originals on time A / B",
        pair(a.originals().into(), b.originals().into()),
    );
    r.metric(
        "Longest original queue wait, us A / B",
        format!("{} / {}", delay(a.wait_us), delay(b.wait_us)),
    );
    r.metric("A original tiers 1 to 4", format!("{:?}", a.tiers));
    r.metric("B original tiers 1 to 4", format!("{:?}", b.tiers));
    r.metric(
        "Completed before minute 75 A / B",
        pair(a.early.into(), b.early.into()),
    );
    r.metric(
        "In flight at handover A / B",
        pair(a.carried.into(), b.carried.into()),
    );
    r.metric(
        "Reserved on time A / B",
        pair(a.required.len() as u64, b.required.len() as u64),
    );
    r.metric(
        "Failed dispatches A / B",
        pair(a.failed() as u64, b.failed() as u64),
    );
    r.metric(
        "Proof mismatches A / B",
        pair(a.failed_proof.into(), b.failed_proof.into()),
    );
    r.metric(
        "Timed out A / B",
        pair(a.timeouts.into(), b.timeouts.into()),
    );
    r.metric(
        "Completed only in drain A / B",
        pair(a.drained.into(), b.drained.into()),
    );
    r.metric(
        "Still pending at minute 85 A / B",
        pair(a.pending.into(), b.pending.into()),
    );
    for (i, &value) in a.floor.disjoint.iter().enumerate() {
        r.point(
            format!("A {}–{} min", i * 5, (i + 1) * 5),
            value.into(),
            REQUIRED.into(),
            decision(value >= REQUIRED),
        );
    }
    for (label, audit) in [("A", a), ("B", b)] {
        let n = audit.floor.minimum;
        r.point(
            format!("{label} rolling minimum"),
            n.into(),
            REQUIRED.into(),
            decision(n >= REQUIRED),
        );
    }
    let both = [a, b];
    let disjoint = |f: &Rolling| f.disjoint.iter().filter(|&&n| n >= REQUIRED).count();
    r.finding(
        "rolling", decision(both.iter().all(|x| x.floor.minimum >= REQUIRED)),
        "R79 · Every moving five-minute interval needs 67 distinct completions",
        format!(
            "A has {} passing fixed windows out of 16 and a minimum of {}. B has {} passing fixed windows and a minimum of {}. The left edge expires exactly as the right edge enters. Sixteen passing windows imply at least 1,072 completions but can hide a gap.",
            disjoint(&a.floor), interval(&a.floor), disjoint(&b.floor), interval(&b.floor)
        ), schedule(),
    );
    r.finding(
        "driver", decision(both.iter().all(|x| x.largest_gap_us <= REFILL && x.overlaps == 0 && x.wrong_binding == 0)),
        "R79 · Refill each slot within 100,000 microseconds",
        format!(
            "Largest uncovered gap A / B is {} us. Overlapping dispatches are {} / {}. Repeated, reordered, misrouted or wrong-cost dispatches are {} / {}. A driver violation invalidates that schedule.",
            pair(a.largest_gap_us, b.largest_gap_us), a.overlaps, b.overlaps, a.wrong_binding, b.wrong_binding,
        ), schedule(),
    );
    r.finding(
        "originals", decision(both.iter().all(|x| x.tiers == [250; 4])),
        "R79 · All 1,000 original deadlines remain fixed from time zero",
        format!(
            "The first 14 windows each assign 67 classes and window 15 assigns 62. A met {} deadlines and B met {}. Each tier needs 250. An early result counts once. Later replacements cannot repair a missed class.",
            a.originals(), b.originals(),
        ), schedule(),
    );
    let evidence = |x: &Audit| {
        format!(
            "{} proof mismatches, {} wrong proof roots, {} open frontiers, {} late answers, {} refusals, {} timeouts, {} cancellations and {} pending. First failed dispatch is {}.",
            x.failed_proof,
            x.stale,
            x.frontier,
            x.late,
            x.refused,
            x.timeouts,
            x.canceled,
            x.pending,
            x.first_failure.as_deref().unwrap_or("absent")
        )
    };
    r.finding(
        "outcomes", decision(both.iter().all(|x| x.failed() == 0)),
        "R79 · Every dispatch needs a complete proof and a timely answer",
        format!(
            "A has {} B has {} The fixture checks 16,384 consecutive branch labels, their returns, tier-specific witnesses and a sum for each class. These are symbolic ranges, without a live path solver. Counts can overlap.",
            evidence(a), evidence(b),
        ), schedule(),
    );
    r.finding(
        "handover", decision(both.iter().all(|x| x.carried == x.carried_ok && x.trailing == x.drained)),
        "R120 · Earlier requests stay bound to their requested root",
        format!(
            "At minute 75, A preserved {} of {} earlier obligations and B preserved {} of {}. At minute 80, A correctly drained {} of {} remaining jobs and B drained {} of {}. Each still has its 300-second limit and any earlier deadline. Drain credit never enters a rolling interval.",
            a.carried_ok, a.carried, b.carried_ok, b.carried, a.drained, a.trailing, b.drained, b.trailing
        ), schedule(),
    );
    let same = a.required.len() == REQUIRED as usize && a.required == b.required;
    r.finding(
        "successor", decision(same),
        "R120 · Compare the same 67 reserved IDs, root and results",
        format!(
            "From minute 75 the first 67 dispatches must be Required(1) through Required(67) on the successor. A completed {} and B completed {} by minute 80. The two complete, independently checked answer sets {}.",
            a.required.len(), b.required.len(), if same { "match" } else { "were not established as equal" },
        ), schedule(),
    );
    let distinct = a.early != b.early;
    r.finding(
        "contrast",
        if distinct { Grade::Clear } else { Grade::Hold },
        "R120 · The replay needs different early counts",
        format!(
            "Valid completions strictly before minute 75 are {} in A and {} in B. {}",
            a.early,
            b.early,
            if distinct {
                "This exercises different prior counts."
            } else {
                "Change comparison_us until the counts differ."
            },
        ),
        schedule(),
    );
    r
}

pub fn evaluate(input: &Input) -> Result<Study> {
    let (primary, exercised) = generate(input, Leg::Primary)?;
    let a = grade_trace(&primary)?;
    let b = grade_trace(&simulate(input, Leg::Comparison)?)?;
    let mut result = report(&a, &b);
    if !exercised {
        result.finding(
            "unreached-control", Grade::Hold, "The selected fault had no target",
            "The edited schedule had no matching dispatch. Restore the example timings to exercise the control.",
            vec!["/trial".into(), "/primary_us".into(), "/successor_us".into()],
        );
    }
    Ok(result)
}
