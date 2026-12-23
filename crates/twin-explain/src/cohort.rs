//! Joint synthetic service check. Dispatch is an ordered vector and all
//! requests in it share a single network completion and reservation ledger.
//! Nothing here observes a transaction or infers its business outcome.
use crate::{
    Verdict::{self, Block, Clear, Hold},
    capacity, flow, schedule,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
};

mod examples;
mod model;
mod solve;
#[cfg(test)]
mod tests;
pub use examples::{CASES, example};

const MAX_ROWS: usize = 256;
const MAX_GROUPS: usize = 256;
const MAX_MEMBERS: usize = 4096;

macro_rules! record {
    ($name:ident { $($(#[$attr:meta])* $key:ident: $ty:ty),* $(,)? }) => {
        #[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $($(#[$attr])* pub $key: $ty,)*
        }
    }
}

record!(Input {
    network: flow::Input,
    capacity: capacity::Input,
    /// One binding in each original server position. Name the incarnation
    /// explicitly, even when two different members share a physical pool.
    bindings: Vec<Binding>,
    pairing: Pairing,
});
record!(Binding {
    member: String,
    physical_id: String
});

/// Independence must be declared. Alternatively, specify the complete
/// relation using actual choice names, supply record and installation IDs.
/// Timing alternatives vary independently within every such observation.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum Pairing {
    Independent {},
    Linked { pairs: Vec<Pair> },
}
record!(Pair {
    choices: BTreeMap<String, bool>,
    /// Zero denotes the primary supply. Additional observations start at one.
    evidence: usize,
    installed: Vec<String>,
});

record!(Basis {
    service_tenant: String,
    listener: String,
    network_revision: String,
    selector_definitions: Vec<capacity::Implementation>,
    at: u32,
    cutoff: u32,
    authority: String,
    ledger_at: u32,
    dimension: String,
    review_generation: u64,
    acceptance_generation: u64,
    aggregate_complete: bool,
    bindings: Vec<Binding>,
    pairing: Pairing,
    installed: Vec<String>,
    guarantee: Vec<String>,
    sources: Vec<capacity::Source>,
    supply: Vec<capacity::SupplyEvidence>,
});

record!(Trace {
    subject: flow::Subject,
    verdict: Verdict,
    packet: Verdict,
    kind: flow::ResultKind,
    terminal: String,
    reason: String,
    boundary: Option<flow::Step>,
    attributions: Vec<flow::Attribution>,
});

record!(NetworkWorld {
    choices: BTreeMap<String, bool>,
    traces: Vec<Trace>,
    controls: Verdict,
    all_branches: Verdict,
});

record!(Member {
    source: usize,
    request_id: String,
    tenant: String,
    subject: Option<flow::Subject>,
    member: Option<String>,
    physical_id: Option<String>,
    verdict: Verdict,
});
record!(Row {
    implementation: String,
    flow_world: usize,
    evidence: usize,
    group: usize,
    vector: usize,
    members: Vec<Member>,
    /// Unmodified joint admission, physical peaks, contributors and failures.
    selection: capacity::Selection,
    /// Only the selected members' network paths. Admission is separate.
    network: Verdict,
    controls: Verdict,
    delivery: Verdict,
    result: Verdict,
});

record!(Group {
    flow_world: usize,
    evidence: usize,
    implementation: String,
    installed: bool,
    guaranteed: bool,
    scheduled: Vec<capacity::Interval>,
    intervals: Vec<capacity::Interval>,
    retained: Vec<usize>,
    selector_complete: bool,
    declared_rows: usize,
    first_row: usize,
    evaluated_rows: usize,
    delivery: Verdict,
    universal: Verdict,
    existence: Verdict,
    prescribed: Verdict,
});

record!(Report {
    /// All allowed dispatches of the possible installations, with controls.
    current: Verdict,
    /// Explicit guarantee over named selectors and timing alternatives.
    robust: Verdict,
    /// Per-world existence. The winning vector can depend on the world.
    existence: Verdict,
    /// Universal selected delivery before the independent controls.
    delivery: Verdict,
    /// Guest deny, X isolation and any explicit named controls.
    controls: Verdict,
    /// The separate network-only A + B + G + X predicate.
    all_branches: Verdict,
    /// Joint service with A and B mandatory even when never selected.
    prescribed: Verdict,
    basis: Option<Basis>,
    network_worlds: Vec<NetworkWorld>,
    groups: Vec<Group>,
    rows: Vec<Row>,
    total_rows: usize,
    /// Execution completeness. Evidence gaps can remain after a full run.
    complete: bool,
    units: usize,
    limitations: Vec<String>,
    next_steps: Vec<String>,
});

impl Report {
    fn pending(reason: &str, next: &str) -> Self {
        Self {
            current: Hold,
            robust: Hold,
            existence: Hold,
            delivery: Hold,
            controls: Hold,
            all_branches: Hold,
            prescribed: Hold,
            basis: None,
            network_worlds: vec![],
            groups: vec![],
            rows: vec![],
            total_rows: 0,
            complete: false,
            units: 0,
            limitations: vec![reason.into()],
            next_steps: vec![next.into()],
        }
    }
}

/// Charge one unit per flow trajectory, one bounded capacity review and
/// one unit per joined row. A truncated prefix never makes a missing row pass.
pub fn evaluate(input: &Input, options: schedule::Options, stop: &AtomicBool) -> Result<Report> {
    options.validate()?;
    // Never validate, echo, fingerprint or derive even counts from a ledger
    // outside the aggregate boundary. A personal allocation is another study.
    if !input.capacity.aggregate_authorized {
        return Ok(Report::pending(
            "Joint review is restricted.",
            "Request an authorized aggregate review.",
        ));
    }
    let budget = options
        .budget
        .min(options.interrupt_after.unwrap_or(usize::MAX));
    let mut report = Report::pending(
        "Joint evaluation stopped before all declared work completed.",
        "Replay with sufficient work budget.",
    );
    if budget == 0 || stop.load(Ordering::Acquire) {
        return Ok(report);
    }
    let aliases = model::validate(input)?;
    let network = flow::evaluate(&input.network, None, options, stop)?;
    report.units = network.units as usize;
    report.all_branches = network.decision;
    report.network_worlds = model::summarize(&network);
    report.controls = Verdict::across(report.network_worlds.iter().map(|w| w.controls));
    if !network.remaining.is_empty() || report.units >= budget || stop.load(Ordering::Acquire) {
        // Failure of a required control is independent of any remaining
        // placement. A missing member alone only refutes the stricter query.
        if let Some(scope) = &input.capacity.scope {
            if !scope.installed.is_empty() {
                if report.controls == Block {
                    report.current = Block;
                    report.existence = Block;
                }
                if report.all_branches == Block {
                    report.prescribed = Block;
                }
            }
            if !scope.guarantee.is_empty() && report.controls == Block {
                report.robust = Block;
            }
        }
        return Ok(report);
    }
    let ledger = capacity::evaluate(&input.capacity)?
        .review
        .context("missing aggregate review")?;
    report.units += 1;
    let plan = model::plan(input, &network, &ledger)?;
    report.total_rows = plan.rows.len();
    let remaining = schedule::Options {
        budget: budget - report.units,
        interrupt_after: None,
        ..options
    };
    report.rows = schedule::map(plan.rows.len(), remaining, stop, |n| {
        let (group, vector) = plan.rows[n];
        solve::row(
            &report.network_worlds,
            &ledger,
            &aliases,
            &plan.groups[group],
            group,
            vector,
        )
    })?;
    report.units += report.rows.len();
    report.complete = report.rows.len() == report.total_rows;
    if report.complete {
        report.limitations.clear();
        report.next_steps.clear();
    }
    solve::reduce(&mut report, &plan, &ledger);
    report.basis = Some(model::basis(input, network, ledger)?);
    Ok(report)
}
