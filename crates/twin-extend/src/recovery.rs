//! Timed recovery of a frozen, synthetic transaction population.
//! Route return and agreement between supplied models are separate observations.

use crate::{Assessment, Decision};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod cases;
mod opinion;
mod slots;

pub use cases::{EXAMPLES, example};
pub use opinion::{Answer, Claim, Comparison};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub seconds: u8,
    pub load: u8,
    pub deadline_ms: u32,
    pub as_of_ms: u32,
    pub route: Option<Time>,
    pub buckets: Vec<Bucket>,
    pub comparison: Option<Comparison>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bucket {
    pub second: u8,
    pub complete: Option<bool>,
    pub offered: Option<u16>,
    pub known_ms: Option<u32>,
    pub attempts: Vec<Attempt>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attempt {
    pub slot: u8,
    pub attempt_id: u32,
    pub effect_id: Option<u32>,
    pub outcome: Outcome,
    pub time: Option<Time>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Correct,
    Failed,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Time {
    pub earliest_ms: u32,
    pub latest_ms: u32,
    pub known_ms: u32,
}

impl Time {
    fn validate(self) -> Result<()> {
        ensure!(
            self.earliest_ms <= self.latest_ms,
            "Event bounds are reversed"
        );
        Ok(())
    }

    fn interval(self) -> String {
        if self.earliest_ms == self.latest_ms {
            format!("{} ms", self.latest_ms)
        } else {
            format!("{}–{} ms", self.earliest_ms, self.latest_ms)
        }
    }
}

fn end_ms(second: u8) -> u32 {
    u32::from(second) * 1000
}

// Store input positions alongside the ordered schedule. Original JSON pointers
// must not change to the sorted positions used for the recovery calculation.
type Schedule<'a> = BTreeMap<u8, (usize, &'a Bucket)>;

fn validate(input: &Input) -> Result<Schedule<'_>> {
    ensure!(
        (3..=48).contains(&input.seconds),
        "Expected 3 to 48 seconds"
    );
    ensure!(
        (1..=32).contains(&input.load),
        "Expected 1 to 32 scheduled transactions per second"
    );
    ensure!(
        (3000..=end_ms(input.seconds)).contains(&input.deadline_ms),
        "Deadline is outside the supported trial"
    );
    ensure!(
        input.buckets.len() <= usize::from(input.seconds),
        "Too many buckets for the schedule"
    );
    if let Some(route) = input.route {
        route.validate()?;
    }
    if let Some(comparison) = &input.comparison {
        comparison.validate()?;
    }
    let mut schedule = Schedule::new();
    for (index, bucket) in input.buckets.iter().enumerate() {
        ensure!(
            (1..=input.seconds).contains(&bucket.second),
            "Bucket is outside the schedule"
        );
        ensure!(
            schedule.insert(bucket.second, (index, bucket)).is_none(),
            "Duplicate second in schedule"
        );
        ensure!(
            bucket.attempts.len() <= 64,
            "More than 64 reports in one bucket"
        );
        for record in &bucket.attempts {
            ensure!(
                (1..=input.load).contains(&record.slot),
                "Slot is outside the declared load"
            );
            ensure!(
                record.attempt_id != 0 && record.effect_id != Some(0),
                "Attempt and effect IDs must be nonzero"
            );
            if let Some(time) = record.time {
                time.validate()?;
            }
        }
    }
    Ok(schedule)
}

#[derive(Clone, Copy, Debug, Default)]
struct Runs {
    possible: u8,
    guaranteed: u8,
    first_possible: Option<u32>,
    guaranteed_by: Option<u32>,
}

impl Runs {
    fn advance(&mut self, second: u8, state: Decision) {
        // A miss cuts both runs. A gap cuts only the guaranteed run.
        self.possible = if state == Decision::Block {
            0
        } else {
            self.possible + 1
        };
        self.guaranteed = if state == Decision::Clear {
            self.guaranteed + 1
        } else {
            0
        };
        if self.possible == 3 {
            self.first_possible.get_or_insert(end_ms(second));
        }
        if self.guaranteed == 3 {
            self.guaranteed_by.get_or_insert(end_ms(second));
        }
    }

    fn grade(self, deadline_ms: u32) -> Decision {
        if self.guaranteed_by.is_some_and(|end| end <= deadline_ms) {
            Decision::Clear
        } else if self.first_possible.is_none_or(|end| end > deadline_ms) {
            Decision::Block
        } else {
            Decision::Hold
        }
    }
}

fn bound_text(value: Option<u32>) -> String {
    value.map_or_else(|| "none in horizon".into(), |ms| format!("{ms} ms"))
}

fn bucket_pointer(index: usize) -> String {
    format!("/input/buckets/{index}")
}

fn route_finding(input: &Input, report: &mut Assessment) {
    let mut pointers = vec!["/input/as_of_ms".to_string()];
    let (id, decision, label, detail) = if let Some(time) = input.route {
        pointers.push("/input/route".into());
        if time.known_ms > input.as_of_ms {
            (
                "route-open",
                Decision::Hold,
                "unknown".into(),
                format!(
                    "The route report became known at {} ms, after the cutoff.",
                    time.known_ms
                ),
            )
        } else if time.latest_ms > time.known_ms {
            (
                "route-open",
                Decision::Hold,
                "unknown".into(),
                format!(
                    "The route interval {} extends beyond its knowledge time of {} ms.",
                    time.interval(),
                    time.known_ms
                ),
            )
        } else {
            (
                "route-return",
                Decision::Clear,
                time.interval(),
                format!(
                    "Route return was reported at {}, known at {} ms. It provides no transaction effect.",
                    time.interval(),
                    time.known_ms
                ),
            )
        }
    } else {
        pointers.push("/input".into());
        (
            "route-open",
            Decision::Hold,
            "unknown".into(),
            "There is no route return report.".into(),
        )
    };
    report.metric("Route return", label);
    report.finding(id, decision, "Separate route clock", detail, pointers);
}

pub fn evaluate(input: &Input) -> Result<Assessment> {
    let schedule = validate(input)?;
    let identities = slots::Identities::index(&schedule, input.as_of_ms);
    let mut runs = Runs::default();
    let mut counts = slots::Counts::default();
    let mut successful = 0u8;
    let mut broken = 0u8;
    let mut transitions = Vec::with_capacity(usize::from(input.seconds));
    let mut evidence = vec![
        "/input/seconds".to_string(),
        "/input/load".into(),
        "/input/deadline_ms".into(),
        "/input/as_of_ms".into(),
    ];
    if schedule.len() < usize::from(input.seconds) {
        evidence.push("/input/buckets".into());
    }
    for second in 1..=input.seconds {
        let mut witnesses = BTreeSet::new();
        let (state, detail) = if let Some(&(index, bucket)) = schedule.get(&second) {
            evidence.push(bucket_pointer(index));
            witnesses.insert(bucket_pointer(index));
            slots::grade(input, bucket, &identities, &mut counts, &mut witnesses)
        } else {
            witnesses.insert("/input/buckets".into());
            witnesses.insert("/input/seconds".into());
            (
                Decision::Hold,
                format!(
                    "Bucket absent. All {} scheduled slots remain unresolved.",
                    input.load
                ),
            )
        };
        witnesses.insert("/input/load".into());
        witnesses.insert("/input/as_of_ms".into());
        let status = match state {
            Decision::Clear => {
                successful += 1;
                "all scheduled effects on time"
            }
            Decision::Block => {
                broken += 1;
                "confirmed miss"
            }
            Decision::Hold => "unresolved",
        };
        runs.advance(second, state);
        transitions.push((second, state, status, detail, runs, witnesses));
    }
    let decision = runs.grade(input.deadline_ms);
    let (reason, summary, next) = match decision {
        Decision::Clear => (
            "deadline-met",
            "Three complete successful buckets establish timely recovery.",
            "Keep this result scoped to the synthetic deadline. Owner acceptance and physical service remain unverified.",
        ),
        Decision::Block => (
            "deadline-missed",
            "Every three-bucket window through the deadline contains a confirmed miss.",
            "Inspect the failed or late effects in each blocked window. Later success cannot repair this deadline.",
        ),
        Decision::Hold => (
            "deadline-open",
            "Timely recovery is possible but no successful three-bucket run proves it by the deadline.",
            "Check the unresolved slots and controls in the possible windows. Preserve event intervals and when the evidence became known.",
        ),
    };
    let possible = bound_text(runs.first_possible);
    let guaranteed = bound_text(runs.guaranteed_by);
    let recovery = match (runs.first_possible, runs.guaranteed_by) {
        (Some(a), Some(b)) if a == b => format!("The first recovery is established at {a} ms."),
        (Some(a), Some(b)) => format!(
            "Recovery is possible from {a} ms and guaranteed by {b} ms. Its exact time remains open."
        ),
        (Some(a), None) => {
            format!("Recovery is possible from {a} ms. No run in the trial guarantees it.")
        }
        _ => "No three-bucket run in the trial can satisfy the recovery rule.".into(),
    };
    let bounds = format!(
        "{recovery} The inclusive deadline is {} ms.",
        input.deadline_ms
    );
    // Annotate a witness window without changing the inclusive deadline.
    // A positive claim needs a proven window, an open claim the earliest
    // possible window. For a miss, show the final eligible window as an
    // example. The decision still accounts for every earlier window.
    let last = input.deadline_ms / 1000;
    let window = match decision {
        Decision::Clear => runs.guaranteed_by.map(|v| v / 1000),
        Decision::Hold => runs.first_possible.map(|v| v / 1000),
        Decision::Block => Some(last),
    }
    .context("missing recovery window")?;
    ensure!((3..=last).contains(&window), "invalid recovery window");
    let review_window = match decision {
        Decision::Clear => "First proven window",
        Decision::Hold => "First possible window",
        Decision::Block => "Last eligible window",
    };
    let absent: Vec<_> = (1..=input.seconds)
        .filter(|s| !schedule.contains_key(s))
        .map(|s| s.to_string())
        .collect();
    let missing = match absent.len() {
        0 => String::new(),
        1 => format!("Second {} is missing. ", absent[0]),
        _ => format!("Missing seconds include {}. ", absent.join(", ")),
    };
    let mut report = Assessment::new(
        decision,
        "Did the modeled service recover by its deadline?",
        format!(
            "{missing}{bounds} {review_window} covers seconds {} to {window}.",
            window - 2
        ),
        next,
    );
    report.metric("First possible", &possible);
    report.metric("Guaranteed by", &guaranteed);
    report.metric("Deadline", format!("{} ms inclusive", input.deadline_ms));
    report.metric("Window ending second", window);
    report.metric("Last eligible second", last);
    report.metric("Knowledge cutoff", format!("{} ms", input.as_of_ms));
    report.metric("Successful buckets", successful);
    report.metric("Buckets with a confirmed miss", broken);
    report.metric("Unresolved buckets", input.seconds - successful - broken);
    counts.metrics(input, &mut report);
    report.finding(reason, decision, summary, format!(
        "{bounds} Each one-second bucket requires all {} scheduled transactions to deliver correct distinct effects by its end. The third adjacent success closes the run. The route and opinions are graded separately.",
        input.load,
    ), evidence);
    route_finding(input, &mut report);
    if let Some(comparison) = &input.comparison {
        comparison.assess(input.as_of_ms, &mut report);
    }
    for (second, state, status, detail, run, witnesses) in transitions {
        report.finding(
            format!("bucket-{second}"),
            state,
            format!("Second {second} · {status}"),
            format!(
                "{detail} Consecutive possible buckets {}. Consecutive proven buckets {}.",
                run.possible, run.guaranteed
            ),
            witnesses.into_iter().collect(),
        );
    }
    Ok(report)
}

#[cfg(test)]
mod tests;
