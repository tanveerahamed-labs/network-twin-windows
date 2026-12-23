//! In-process scheduling of inert local jobs on a virtual UTC clock.
//! Time is Unix milliseconds. Reservations are [start, finish). A tick
//! retires all due jobs, checks redeliveries, then considers every requested
//! job with approvals effective through that tick. Only successful tasks
//! unblock their dependants. Ties use request time, task, then attempt.
//!
//! Outcomes and run times are fixture inputs. Slots, start times, completion
//! records and peak occupancy come from the running executor. Neither an
//! approval nor an outcome authorizes or invokes any external operation.
use crate::{Finding, Verdict};
use anyhow::Result;
use serde::{Deserialize, Serialize};

mod engine;
mod examples;
mod executor;
#[cfg(test)]
mod tests;
mod validate;
pub use engine::run;
pub use examples::{CASES, example};
pub use validate::validate;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub capacity: usize,
    pub jobs: Vec<Job>,
    pub approvals: Vec<Approval>,
    pub redeliveries: Vec<Delivery>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attempt {
    pub task: String,
    /// Consecutive, starting at one. Only a failed attempt allows a retry.
    pub attempt: u32,
}

impl Attempt {
    fn previous(&self) -> Option<Self> {
        (self.attempt > 1).then(|| Self {
            task: self.task.clone(),
            attempt: self.attempt - 1,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub target: Attempt,
    pub requested_ms: u64,
    pub duration_ms: u64,
    pub requires_approval: bool,
    /// Task names, each of which must have an observed success.
    pub depends_on: Vec<String>,
    pub receipt: String,
    pub outcome: Outcome,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Success,
    Failure,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub target: Attempt,
    pub at_ms: u64,
}

/// An additional arrival of a previously issued receipt. Arrival time is
/// allowed to vary. Receipt identity, attempt and outcome must be unchanged.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    pub at_ms: u64,
    pub target: Attempt,
    pub receipt: String,
    pub outcome: Outcome,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    pub capacity: usize,
    pub peak: usize,
    /// Allocator transitions as observed by the synchronous callback.
    pub trace: Vec<Transition>,
    /// Independently recorded inside the running jobs at entry and exit.
    pub runner: Vec<Transition>,
    pub decisions: Vec<Decision>,
    pub completed: Vec<Completion>,
    pub duplicates: Vec<Delivery>,
}

/// The readiness snapshot precedes dispatch. Occupants and capacity waits
/// describe the same instant after dispatch. A waiting job is still eligible.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub at_ms: u64,
    pub eligible: Vec<Attempt>,
    pub blocked: Vec<Blocked>,
    pub started: Vec<Attempt>,
    pub waiting: Vec<Attempt>,
    pub occupants: Vec<Occupant>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Blocked {
    pub target: Attempt,
    pub awaiting_approval: bool,
    pub awaiting_failure_of: Option<Attempt>,
    pub awaiting_success_of: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Occupant {
    /// Zero-based slot number.
    pub slot: usize,
    pub target: Attempt,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Start,
    Release,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub at_ms: u64,
    pub slot: usize,
    pub target: Attempt,
    pub action: Action,
    /// Observed number of occupied slots immediately after this transition.
    pub occupied: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Completion {
    pub target: Attempt,
    pub receipt: String,
    pub outcome: Outcome,
    pub slot: usize,
    pub requested_ms: u64,
    pub started_ms: u64,
    pub finished_ms: u64,
    /// Result of the local work, distinct from the scripted outcome.
    pub digest: String,
}

pub fn evaluate(input: &Input) -> Result<Report> {
    run(input, |_| {})
}
