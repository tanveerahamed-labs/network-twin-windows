//! One exclusive Orders attempt. A state is one consistent assignment to
//! the shared factors. The chosen action stays fixed throughout an execution.
//! Each listed outcome of that action is an uncontrollable continuation.
//! Finite input bounds are checked before enumeration. No adaptive retry,
//! observation of an actual installation, or authorization is inferred.
use crate::Verdict;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod domain;
mod examples;
mod solve;
#[cfg(test)]
mod tests;
pub use examples::{CASES, example};

macro_rules! record {
    ($name:ident { $($(#[$attr:meta])* $key:ident: $ty:ty),* $(,)? }) => {
        #[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $($(#[$attr])* pub $key: $ty,)*
        }
    }
}
macro_rules! labels {
    ($name:ident { $($label:ident),* $(,)? }) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($label),* }
    }
}

labels!(Mode {
    Fixed,
    Robustness,
    Possibility,
    Strategy,
    Attempt
});
labels!(Possibility {
    Possible,
    Impossible,
    Unknown
});
labels!(Applicability {
    Always,
    Sometimes,
    Never,
    Unresolved
});
labels!(Grade {
    Satisfied,
    Violated,
    Unknown,
    Inapplicable
});
labels!(Domain {
    Consistent,
    Partial,
    Conflict
});
labels!(Availability {
    Available,
    Unavailable,
    Unknown,
    NotRequired
});
labels!(Information {
    Visible,
    Late,
    Unresolved
});

pub type Values = BTreeMap<String, String>;
record!(Source {
    source: String,
    locator: String
});
record!(Bounds {
    population: Option<Source>,
    states: Option<Source>,
    actions: Option<Source>,
});
record!(Subject {
    id: String,
    scope: String,
    evidence: Source
});
record!(Factor { id: String, values: Vec<String> });
/// Plain textual identities retain exact spelling. An explicitly numeric
/// reading is normalized at intake, before the model joins it to any history.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "WireTest")]
pub struct Test {
    pub field: String,
    pub equals: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WireTest {
    field: String,
    equals: Equality,
}
#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum Equality {
    Literal(String),
    Numeric { unsigned_decimal: String },
}
impl TryFrom<WireTest> for Test {
    type Error = anyhow::Error;
    fn try_from(raw: WireTest) -> Result<Self> {
        match raw.equals {
            Equality::Literal(equals) => Ok(Self {
                field: raw.field,
                equals,
            }),
            Equality::Numeric { unsigned_decimal } => {
                Self::unsigned_decimal(&raw.field, &unsigned_decimal)
            }
        }
    }
}
impl Test {
    /// Build an equality for an explicitly numeric factor whose domain uses
    /// canonical unsigned decimals. Opaque identities retain exact spelling.
    pub fn unsigned_decimal(field: &str, raw: &str) -> Result<Self> {
        anyhow::ensure!(
            crate::valid_id(field)
                && (1..=64).contains(&raw.len())
                && raw.bytes().all(|b| b.is_ascii_digit()),
            "invalid decimal factor or reading"
        );
        Ok(Self {
            field: field.into(),
            equals: raw.parse::<u64>()?.to_string(),
        })
    }
}
// A row is a conjunction of equalities. A list of rows is a disjunction.
// Only a 'when' guard may be empty (unconditional). Hard constraints use
// factor names. Goals may additionally use $action, $outcome and $scenario.
pub type Row = Vec<Test>;
pub type Predicate = Vec<Row>;
record!(Constraint {
    id: String,
    evidence: Source,
    allowed: Predicate
});
record!(Reading {
    value: String,
    when: Row
});
record!(Signal {
    id: String, evidence: Source, acquired_at: u32, available_at: u32, mapping: Vec<Reading>,
});
record!(Action { id: String, when: Row, outcomes: Vec<String> });
record!(Installed {
    action: String,
    evidence: Source
});
record!(Requirement {
    id: String,
    scope: String,
    mandatory: bool,
    when: Row,
    satisfies: Predicate,
});
record!(Input {
    attempt: String,
    mode: Mode,
    horizon: u8,
    choose_at: u32,
    bounds: Bounds,
    subjects: Vec<Subject>,
    minimum_subjects: Option<u16>,
    factors: Vec<Factor>,
    constraints: Vec<Constraint>,
    signals: Vec<Signal>,
    actions: Vec<Action>,
    installed: Option<Installed>,
    scenarios: Vec<String>,
    requirements: Vec<Requirement>,
});

record!(Conflict {
    factors: Vec<String>,
    observations: Vec<Constraint>,
    affected_requirements: Vec<String>,
    independent_requirements: Vec<String>,
});
record!(SignalUse {
    id: String,
    evidence: Source,
    acquired_at: u32,
    available_at: u32,
    information: Information,
    observed_symbols: Vec<Option<String>>,
});
record!(Coverage {
    bounds: Bounds, subjects: Vec<Subject>, subject_count: usize,
    minimum_subjects: Option<u16>, cardinality: Grade,
    raw_assignments: usize, consistent_assignments: usize,
    projected_assignments: usize, domain: Domain,
    uncertain_factors: Vec<String>, constraints: Vec<Constraint>, actions: Vec<String>,
    scenarios: Vec<String>, remaining_scenarios: Vec<String>, unresolved_scenarios: Vec<String>, conditional_scenarios: Vec<String>,
    executions: usize,
});
record!(Finding {
    requirement: String, scope: String, mandatory: bool, subjects: Vec<String>,
    applicability: Applicability, grade_when_applicable: Grade,
});
record!(Execution {
    outcome: String, predicates: BTreeMap<String, Grade>, joint: Grade,
});
record!(Trial {
    action: String, eligible: Grade, executions: Vec<Execution>, joint: Grade,
});
// A necessary-condition proof for an open choice set. No feasible
// execution is inferred from a satisfying logical pattern.
record!(ChoiceProof {
    predicates: BTreeMap<String, Grade>,
    joint_obstruction: Vec<String>,
});
record!(Scenario {
    choice_proof: Option<ChoiceProof>,
    name: Option<String>, applicable: BTreeMap<String, Grade>,
    availability: Availability, trials: Vec<Trial>, satisfying_actions: Vec<String>, joint: Grade,
});
record!(World {
    state: Values, history: Values, scenarios: Vec<Scenario>, joint: Grade,
});
record!(Alternative { action: String, refuted_by: Vec<usize>, unresolved_in: Vec<usize> });
record!(Obstruction {
    history: Values, worlds: Vec<usize>, alternatives: Vec<Alternative>,
});
record!(PolicyClass {
    obstruction: Option<Obstruction>,
    history: Values, worlds: Vec<usize>, alternatives: Vec<Alternative>, chosen: Option<String>,
});
record!(Search {
    some_world: Possibility, each_world: Possibility, possible_worlds: Vec<usize>,
    impossible_worlds: Vec<usize>, unresolved_worlds: Vec<usize>,
});
record!(Report {
    attempt: String, mode: Mode, choose_at: u32, horizon: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    decision: Option<Verdict>,
    #[serde(skip_serializing_if = "Option::is_none")]
    possibility: Option<Search>,
    reason: String, reads: Vec<String>, installed: Option<Installed>,
    coverage: Coverage, conflicts: Vec<Conflict>, signals: Vec<SignalUse>,
    findings: Vec<Finding>, worlds: Vec<World>, policy: Vec<PolicyClass>,
    open_state_proof: Option<World>,
});
impl Report {
    pub fn label(&self) -> &'static str {
        match (
            self.decision,
            self.possibility.as_ref().map(|p| p.each_world),
        ) {
            (Some(v), _) => v.label(),
            (_, Some(Possibility::Possible)) if self.coverage.domain == Domain::Conflict => {
                "Possible in each independent projection"
            }
            (_, Some(Possibility::Impossible)) if self.coverage.domain == Domain::Conflict => {
                "Impossible in at least one independent projection"
            }
            (_, Some(Possibility::Possible)) => "Possible in each world",
            (_, Some(Possibility::Impossible)) => "Impossible in at least one world",
            _ => "Unknown",
        }
    }
}

pub fn evaluate(input: &Input) -> Result<Report> {
    let input = domain::canonical(input)?;
    solve::evaluate(&input)
}
