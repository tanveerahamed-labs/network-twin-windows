//! S5 interactive service rehearsal, Twin 3.3 §§32, 32W and 32X–Z.
//! Scoring is independent of the editable delay model. No I/O or wall clock.
mod ledger;
mod scoring;
#[cfg(test)]
mod tests;

pub use ledger::*;
pub use scoring::*;

use crate::{Grade, Study};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub inventory_us: u64,
    pub exact_flow_us: u64,
    pub history_us: u64,
    pub blackout_start_us: u64,
    pub blackout_duration_us: u64,
    pub edits: Vec<Edit>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub phase: Phase,
    pub class: Class,
    /// One-based within the selected phase and class.
    pub first: usize,
    pub count: usize,
    pub effect: Effect,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Effect {
    DisplayAfter { elapsed_us: u64 },
    Timeout {},
    Refused {},
    Rejected {},
    Canceled {},
    Incomplete {},
    WrongRoot {},
    Incorrect {},
    StaleProof {},
    MisboundCursor {},
    WrongHistoryAnchor {},
    MissingId {},
    DuplicateId {},
    UnknownId {},
}

pub fn examples() -> &'static [(&'static str, &'static str)] {
    &[
        ("steady", "Steady responses for 20 clients"),
        ("blackout", "45 seconds without reads"),
        ("deadline", "At the deadline and one microsecond later"),
        ("percentile", "Exactly one second at p95"),
        ("last-history", "One missing history reply after minute 75"),
        ("mandatory", "A late mandatory successor probe"),
        ("stale-root", "Old root after publication"),
        ("wrong-answer", "A fast incorrect flow"),
        ("missing-id", "A lost terminal record"),
        ("duplicate-id", "A duplicate terminal record"),
    ]
}

pub fn example(slug: &str) -> Result<Input> {
    use Class::{ExactFlow, History, Inventory};
    use Phase::{Continuation, FirstHour, Recovery};
    let mut input = Input {
        inventory_us: 220_000,
        exact_flow_us: 760_000,
        history_us: 400_000,
        blackout_start_us: 3_600 * SECOND,
        blackout_duration_us: 0,
        edits: Vec::new(),
    };
    let mut add = |phase, class, first, count, effect| {
        input.edits.push(Edit {
            phase,
            class,
            first,
            count,
            effect,
        });
    };
    let delay = |elapsed_us| Effect::DisplayAfter { elapsed_us };
    match slug {
        "steady" => {}
        "blackout" => input.blackout_duration_us = 45 * SECOND,
        "deadline" => {
            add(Recovery, Inventory, 1, 1, delay(5 * SECOND));
            add(Recovery, Inventory, 2, 1, delay(5 * SECOND + 1));
        }
        "percentile" => add(Recovery, Inventory, 1, 541, delay(SECOND)),
        "last-history" => add(Continuation, History, 2, 1, Effect::Timeout {}),
        "mandatory" => add(Continuation, Inventory, 1, 1, delay(5 * SECOND + 1)),
        "stale-root" => add(Continuation, History, 2, 1, Effect::WrongRoot {}),
        "wrong-answer" => add(FirstHour, ExactFlow, 1, 1, Effect::Incorrect {}),
        "missing-id" => add(FirstHour, Inventory, 1, 1, Effect::MissingId {}),
        "duplicate-id" => add(FirstHour, Inventory, 1, 1, Effect::DuplicateId {}),
        _ => bail!("Unknown interactive example."),
    }
    Ok(input)
}

fn opposite(root: Root) -> Root {
    match root {
        Root::Previous => Root::Successor,
        Root::Successor => Root::Previous,
    }
}

fn simulated(q: Request, effect: Option<Effect>, display_us: u64) -> [Option<Record>; 2] {
    let mut answer = q.reference();
    match effect {
        Some(Effect::MissingId {}) => return [None, None],
        Some(Effect::WrongRoot {}) => answer.root = opposite(q.root),
        Some(Effect::StaleProof {}) => answer.proof_root = opposite(q.root),
        Some(Effect::MisboundCursor {}) => answer.cursor_id = q.id + 1,
        Some(Effect::Incorrect {}) => match &mut answer.result {
            Payload::Inventory { rows, .. } => *rows -= 1,
            Payload::ExactFlow { allowed, .. } => *allowed = !*allowed,
            Payload::History { revision, .. } => *revision = *revision % 30 + 1,
        },
        Some(Effect::WrongHistoryAnchor {}) => {
            if let Payload::History { anchor, .. } = &mut answer.result {
                *anchor = opposite(q.root);
            }
        }
        _ => {}
    }
    let outcome = match effect {
        Some(Effect::Timeout {}) => Outcome::Timeout {},
        Some(Effect::Refused {}) => Outcome::Refused {},
        Some(Effect::Rejected {}) => Outcome::Rejected {},
        Some(Effect::Canceled {}) => Outcome::Canceled {},
        Some(Effect::Incomplete {}) => Outcome::Incomplete {},
        _ => Outcome::Display {
            at_us: display_us,
            answer,
        },
    };
    let row = Record {
        id: if matches!(effect, Some(Effect::UnknownId {})) {
            REQUESTS as u32 + 1
        } else {
            q.id
        },
        client: q.client,
        requested_root: q.root,
        outcome,
    };
    [
        Some(row),
        matches!(effect, Some(Effect::DuplicateId {})).then_some(row),
    ]
}

/// Materialize only the bounded edit map. The caller can modify or replace
/// the generated record stream before calling `score`.
pub fn simulate(input: &Input) -> Result<impl Iterator<Item = Record> + '_> {
    let delays = [input.inventory_us, input.exact_flow_us, input.history_us];
    ensure!(
        delays.iter().all(|&us| us <= DRAIN_US),
        "The interactive base delay exceeds the model horizon."
    );
    let Some(end) = input
        .blackout_start_us
        .checked_add(input.blackout_duration_us)
    else {
        bail!("The blackout interval overflows.");
    };
    ensure!(end <= DRAIN_US, "The blackout exceeds the model horizon.");
    ensure!(input.edits.len() <= 256, "Too many interactive edits.");
    let mut edits: [Vec<Option<Effect>>; 9] =
        std::array::from_fn(|i| vec![None; Phase::ALL[i / 3].count(Class::ALL[i % 3])]);
    for edit in &input.edits {
        ensure!(
            edit.first > 0 && edit.count > 0,
            "Edit ordinals and counts start at one."
        );
        let start = edit.first - 1;
        let Some(stop) = start.checked_add(edit.count) else {
            bail!("The edit interval overflows.");
        };
        let group = &mut edits[edit.phase.index(edit.class)];
        let Some(range) = group.get_mut(start..stop) else {
            bail!("The edit exceeds the selected phase and class.");
        };
        ensure!(
            range.iter().all(Option::is_none),
            "Interactive edits overlap."
        );
        match edit.effect {
            Effect::DisplayAfter { elapsed_us } => {
                ensure!(
                    elapsed_us <= DRAIN_US,
                    "An edited delay exceeds the model horizon."
                );
            }
            Effect::WrongHistoryAnchor {} => {
                ensure!(edit.class == Class::History, "Only history has an anchor.");
            }
            _ => {}
        }
        range.fill(Some(edit.effect));
    }
    Ok(schedule().flat_map(move |q| {
        let effect = edits[q.phase.index(q.class)][q.ordinal - 1];
        let delay = match effect {
            Some(Effect::DisplayAfter { elapsed_us }) => elapsed_us,
            _ => delays[q.class as usize],
        };
        // Both summands are bounded by DRAIN_US. Hold pending displays too.
        let due = q.arrival_us + delay;
        let display = if (input.blackout_start_us..end).contains(&due) {
            end
        } else {
            due
        };
        simulated(q, effect, display).into_iter().flatten()
    }))
}

fn grade(passes: bool) -> Grade {
    if passes { Grade::Clear } else { Grade::Block }
}

fn describe(first: Option<(u32, Issue)>) -> String {
    first.map_or_else(
        || "none".into(),
        |(id, issue)| format!("ID {id} ({})", issue.label()),
    )
}

pub fn evaluate(input: &Input) -> Result<Study> {
    let result = score(simulate(input)?)?;
    let passed = result.cells.iter().filter(|cell| cell.passes()).count();
    let probes: usize = result.cells.iter().map(|c| c.probes).sum();
    let failed_probes: usize = result.cells.iter().map(|c| c.failed_probes).sum();
    let first_probe = result
        .cells
        .iter()
        .filter_map(|c| c.first_failed_probe)
        .min_by_key(|x| x.0);
    let next = if result.passes() {
        "Try the 45-second blackout. Compare the inventory misses on both sides of minute 60. A real qualification still needs independent timed runs under concurrent load."
    } else {
        "Inspect the blocked phase and request IDs. Compare original scheduled arrival with display, then check the requested root, response, proof and mandatory controls."
    };
    let mut r = Study::new(
        "interactive",
        "Would all 20 clients meet their query limits?",
        format!(
            "Modeled arrivals every 50 ms across 80 minutes. {passed} of 9 phase and class checks pass. {failed_probes} of {probes} mandatory successor probes failed. The final 6,000 requests use the successor. This simulation measures no hardware or application performance."
        ),
        next,
    );
    r.metric("Scheduled requests", REQUESTS);
    r.metric("Terminal records", result.records);
    r.metric(
        "Missing / duplicate / unknown IDs",
        format!(
            "{} / {} / {}",
            result.missing_ids, result.duplicates, result.unknown_ids
        ),
    );
    r.metric("Passing phase and class checks", format!("{passed} / 9"));
    r.metric(
        "Mandatory probes passed",
        format!("{} / {probes}", probes - failed_probes),
    );
    r.metric(
        "Schedule",
        "12 inventory, 5 exact flows, 3 history per second",
    );
    r.metric("Deadline horizon", "80:12 from start");
    r.finding(
        "interactive.identity",
        grade(result.missing_ids == 0 && result.duplicates == 0 && result.unknown_ids == 0),
        "Every scheduled ID needs one terminal record",
        format!(
            "§32X–Y. {} records for {REQUESTS} IDs. {} missing, {} duplicates and {} unknown. A recorded timeout uses a miss. A lost record or a repeated ID blocks this rehearsal.",
            result.records, result.missing_ids, result.duplicates, result.unknown_ids
        ),
        vec!["/edits".into()],
    );
    let timing = ["/inventory_us", "/exact_flow_us", "/history_us"];
    let common = || {
        vec![
            "/blackout_start_us".into(),
            "/blackout_duration_us".into(),
            "/edits".into(),
        ]
    };
    let mut controls = common();
    controls.extend(timing.map(String::from));
    r.finding(
        "interactive.probes",
        grade(failed_probes == 0),
        "Mandatory successor probes must all succeed",
        format!(
            "§32Z. {failed_probes} failed among {probes} preset checks across Orders and Billing. First failure {}. These checks cover insertions, closed removals, unchanged rows, deep flows and anchored history. Any failed probe blocks the rehearsal even with unused misses.",
            describe(first_probe)
        ),
        controls,
    );
    for (i, c) in result.cells.iter().enumerate() {
        let label = format!("{} · {}", c.phase.label(), c.class.label());
        let (p95, p99, deadline) = c.class.limits_us();
        let mut paths = common();
        paths.push(timing[c.class as usize].into());
        r.metric(
            format!("{label} p95 / p99"),
            format!("{} / {}", c.p95, c.p99),
        );
        r.point(
            format!("{label} misses"),
            c.misses as u64,
            c.budget() as u64,
            grade(c.misses <= c.budget()),
        );
        r.finding(
            format!("interactive.cell-{}", i + 1),
            grade(c.passes()),
            label,
            format!(
                "§§32, 32X–Z. {} scheduled. {} misses, at most {} allowed. First miss {}. Nearest-rank p95 is {} (must be below {} s). p99 is {} (below {} s). Deadline {} s inclusive from scheduled arrival. All misses have infinite latency. Hard errors {}. First hard error {}. Failed mandatory probes {} of {}.",
                c.scheduled, c.misses, c.budget(), describe(c.first_miss), c.p95, p95 / SECOND, c.p99, p99 / SECOND, deadline / SECOND, c.hard_errors, describe(c.first_hard), c.failed_probes, c.probes,
            ),
            paths,
        );
    }
    Ok(r)
}
