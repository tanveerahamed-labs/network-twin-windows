//! Finite isolation review for one symbolic subject and an ordered chain of gates.
//!
//! Tick 0 is the opening checkpoint. At most one effective update occurs per
//! integer tick, before the gate checks at that tick. An update can write more
//! than one gate only with matching atomic evidence. Every update in a family
//! occurs exactly once. Failures, retries, compensation and alternative effects
//! must be explicit in the admitted families. No controller behavior is inferred.
//!
//! The continuous contract requires both a closed gate at each cut and no
//! feasible passage through all gates by the closing checkpoint. Actual delivery
//! is a different question and has no observation channel in this model.

use crate::{Finding, Verdict};
use anyhow::Result;
use serde::{Deserialize, Serialize};

mod examples;
mod model;
#[cfg(test)]
mod tests;

pub use examples::{CASES, example};
pub use model::evaluate;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub subject: String,
    pub revision: String,
    pub requirement: Requirement,
    /// Both verified checkpoints name the same gates in traversal order.
    pub initial: Vec<Rule>,
    pub terminal: Vec<Rule>,
    pub horizon: i16,
    /// Evidence that the supplied families cover the required alternatives.
    pub exhaustive: bool,
    pub families: Vec<Family>,
    pub traffic: Traffic,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Requirement {
    Checkpoints,
    Continuous,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub gate: String,
    pub permit: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Family {
    pub id: String,
    pub basis: Basis,
    pub updates: Vec<Update>,
    pub atomic: Vec<Atomic>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Basis {
    /// Every order consistent with the declared windows and edges is feasible.
    Admitted,
    Guessed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Update {
    pub id: String,
    pub kind: Effect,
    /// Strict predecessors in this family. All other orders remain eligible.
    pub after: Vec<String>,
    pub earliest: i16,
    pub latest: i16,
    pub writes: Vec<Rule>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Install,
    Temporary,
    Failover,
    Retry,
    Deferred,
    Compensate,
}

/// Supplied effective-cut evidence. Equality binds the writes, order edges,
/// timing and effect. Separate updates still interleave independently.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Atomic {
    pub subject: String,
    pub revision: String,
    pub family: String,
    pub update: Update,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Traffic {
    /// Exact independent integer ranges for adjacent gates. None means unknown.
    pub delays: Option<Vec<Delay>>,
    /// Feasible, already crossed prefixes at the opening boundary.
    /// Some([]) means verified empty. None means unknown.
    pub boundary: Option<Vec<Vec<Passage>>>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delay {
    pub min: i16,
    pub max: i16,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Passage {
    pub gate: String,
    pub tick: i16,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub subject: String,
    pub revision: String,
    pub requirement: Requirement,
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    pub initial: Verdict,
    pub terminal: Verdict,
    pub checkpoints: Verdict,
    pub static_cuts: Verdict,
    pub in_flight: Verdict,
    pub continuous: Verdict,
    pub actual_delivery: Verdict,
    pub coverage: Coverage,
    /// One admitted timeline, preferring a decisive witness. Empty when no
    /// complete schedule was used. The remaining schedules are counted below.
    pub timeline: Vec<Step>,
    pub witness: Option<Witness>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub families: usize,
    pub schedules: usize,
    pub cuts: usize,
    /// Complete arrival opportunities checked, including denied attempts.
    pub histories: usize,
    pub search_nodes: usize,
    pub schedules_exhausted: bool,
    pub histories_exhausted: bool,
    pub gaps: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub family: String,
    pub tick: i16,
    pub event: String,
    pub effect: Option<Effect>,
    pub permits: Vec<String>,
    pub isolated: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Violation {
    Checkpoint,
    StaticCut,
    InFlight,
    BoundaryInFlight,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Witness {
    pub kind: Violation,
    pub family: Option<String>,
    pub tick: i16,
    pub passages: Vec<Passage>,
}
