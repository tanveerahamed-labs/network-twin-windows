//! P42. Pure, offline diagnosis. An observation request is a stopping point.
//! Grants here are synthetic case data, never authority to access a system.
use crate::{Finding, Verdict, fingerprint, valid_id};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod engine;
mod examples;
mod validate;
pub use examples::{CASES, example};
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Input {
    Investigation(Box<Investigation>),
    /// Only computed, already visible rows. No outside scope or grant is inferred.
    Findings {
        rows: Vec<Finding>,
    },
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Investigation {
    pub selected: Scope,
    pub procedure: Procedure,
    pub ticket: Option<Ticket>,
    pub now: u64,
    /// Remaining units for the single next request. Evaluation consumes none.
    pub budget: u32,
    pub permits: Vec<Permit>,
    pub evidence: Vec<Observation>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Procedure {
    pub version: String,
    pub focus: Scope,
    pub symptom: String,
    /// Explicit aliases for opening this case, never permission grants.
    pub ticket_references: Vec<String>,
    /// Optional, independently supplied requirements for a fixed diagnostic
    /// strategy. These do not grant permission to request any observation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_steps: Vec<String>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub tenant: String,
    pub investigation: String,
    pub service: String,
    pub map: String,
    pub element: String,
    pub direction: Direction,
    pub as_of: u64,
    pub result_revision: String,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Forward,
    Reverse,
}

/// A bounded key, never a URI, command, action, or source of authority.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ticket {
    pub reference: String,
    pub focus: Scope,
    pub version: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub id: String,
    pub subject: String,
    pub question: String,
    pub requires: Vec<Condition>,
    /// An explicitly unsupported continuation has no observation plan.
    pub plan: Option<Plan>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub step: String,
    pub when: Answer,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Pass,
    Violation,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub actions: Vec<Action>,
    /// How long the observation is usable at the selected cut, exclusive.
    pub max_age: u64,
    /// A stop on new requests. It does not erase an established result.
    pub deadline: u64,
    pub outcomes: Vec<Outcome>,
    pub exhaustive: bool,
    /// None if the affected population cannot be counted.
    pub mandatory_subjects: Option<Vec<String>>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub signal: String,
    pub answer: Answer,
    /// Known incompatible answers eliminate a possibility. Unknowns never do.
    pub requires: Vec<Condition>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub id: String,
    pub purpose: Purpose,
    pub method: Method,
    pub operation: String,
    pub owner: String,
    pub cost: u32,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Observe,
    ReconcileInstallation,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    StoredSource,
    ScopedFile,
    HumanObservation,
}

/// A grant is scoped to one versioned step and exact action, including cost.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permit {
    pub id: String,
    pub focus: Scope,
    pub version: String,
    pub step: String,
    pub subject: String,
    pub action: Action,
    pub starts: u64,
    pub expires: u64,
    pub revoked: bool,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub id: String,
    pub focus: Scope,
    pub version: String,
    pub step: String,
    pub subject: String,
    pub observer: String,
    pub observed_at: u64,
    pub expires: u64,
    pub signal: String,
    /// Resolution evidence must identify the installation and the entire
    /// currently disputed set. A newer summary never overrides a disagreement.
    pub installation: Option<Installation>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Installation {
    pub installed_revision: String,
    pub resolves: Vec<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Focus {
    Investigation(Scope),
    LocalReview { revision: String },
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Branch {
    Pass,
    Violation,
    Missing,
    Unresolved,
    Expired,
    Conflict,
    PrerequisiteConflict,
    ResolutionConflict,
    Unsupported,
    Waiting,
    NotApplicable,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    Complete,
    AwaitPrerequisite,
    ReviewConflict,
    BranchClosed,
    Unsupported,
    TimeLimit,
    PermissionRequired,
    InsufficientBudget,
    RequestEvidence,
    InspectLocalFinding,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepResult {
    pub step: String,
    pub subject: String,
    pub question: String,
    pub requires: Vec<Condition>,
    pub branch: Branch,
    pub signal: Option<String>,
    pub stop: Stop,
    pub evidence: Vec<String>,
    pub excluded: Vec<Excluded>,
    pub alternatives: Vec<Outcome>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Excluded {
    pub id: String,
    pub reason: Exclusion,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Exclusion {
    WrongContext,
    OutsideCut,
    Expired,
    IncompleteResolution,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub step: String,
    pub focus: Focus,
    pub subject: String,
    pub requires: Vec<Condition>,
    pub operation: String,
    /// None for review confined to already supplied local findings.
    pub owner: Option<String>,
    pub authorization: Option<Authorization>,
    pub local_check: Option<LocalCheck>,
    pub alternatives: Vec<Outcome>,
    pub separates: Option<usize>,
    pub mandatory_split: Option<bool>,
    pub affected_mandatory: Option<usize>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Authorization {
    pub permit: String,
    pub action: String,
    pub purpose: Purpose,
    pub method: Method,
    pub cost: u32,
    pub max_age: u64,
    /// Exclusive bound for this suggestion, including its evidence basis.
    pub request_before: u64,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub ticket: Ticket,
    pub reviewed_at: u64,
    pub decision: Verdict,
    pub next_step: Option<String>,
    /// Local equality check over the scoped input and evaluation. Unsigned.
    pub report_revision: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    pub focus: Focus,
    pub version: String,
    pub symptom: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_steps: Vec<String>,
    pub steps: Vec<StepResult>,
    pub ranked: Vec<Request>,
    pub next: Option<Request>,
    pub receipt: Option<Receipt>,
}

pub fn from_findings(findings: &[Finding]) -> Result<Input> {
    validate::findings(findings)?;
    let mut rows = findings.to_vec();
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(Input::Findings { rows })
}

pub(crate) fn for_review(rows: &[Finding], revision: &str) -> Result<Report> {
    engine::local(rows, Some(revision))
}

pub fn evaluate(input: &Input) -> Result<Report> {
    match input {
        Input::Investigation(case) => engine::investigation(case),
        Input::Findings { rows } => engine::local(rows, None),
    }
}

/// Assess a supplied sequence of distinct, currently eligible requests at
/// one cut. Recheck the full requests, including their actions and permits,
/// even when the count alone exceeds the limit. The limit counts steps
/// independently of the guide's per-request cost budget. This does not
/// predict future eligibility, execute requests or search for another plan.
pub fn assess_step_limit(case: &Investigation, strategy: &[Request], limit: usize) -> Result<bool> {
    let report = engine::investigation(case)?;
    ensure!(
        !strategy.is_empty() && strategy.len() <= report.ranked.len(),
        "expected a nonempty strategy of eligible requests"
    );
    let mut eligible: BTreeMap<_, _> = report
        .ranked
        .iter()
        .map(|request| (request.step.as_str(), request))
        .collect();
    for request in strategy {
        ensure!(
            eligible.remove(request.step.as_str()) == Some(request),
            "ineligible or repeated request"
        );
    }
    ensure!(
        case.procedure
            .required_steps
            .iter()
            .all(|id| strategy.iter().any(|r| r.step == *id)),
        "the selected strategy omits a required step"
    );
    Ok(strategy.len() <= limit)
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalCheck {
    pub stage: String,
    pub references: Vec<String>,
    /// An inert suggestion from the source finding. Never a granted action.
    pub stated_need: String,
}

impl Investigation {
    /// The validated lists are sets keyed by unique IDs or signals. Normalize
    /// those lists without discarding any procedure, grant or observation data.
    fn canonical(&self) -> Self {
        let mut case = self.clone();
        case.procedure.ticket_references.sort();
        case.procedure.required_steps.sort();
        case.procedure.steps.sort_by(|a, b| a.id.cmp(&b.id));
        for step in &mut case.procedure.steps {
            step.requires.sort_by(|a, b| a.step.cmp(&b.step));
            if let Some(plan) = &mut step.plan {
                plan.actions.sort_by(|a, b| a.id.cmp(&b.id));
                plan.outcomes.sort_by(|a, b| a.signal.cmp(&b.signal));
                for outcome in &mut plan.outcomes {
                    outcome.requires.sort_by(|a, b| a.step.cmp(&b.step));
                }
                if let Some(subjects) = &mut plan.mandatory_subjects {
                    subjects.sort();
                }
            }
        }
        case.permits.sort_by(|a, b| a.id.cmp(&b.id));
        case.evidence.sort_by(|a, b| a.id.cmp(&b.id));
        for observation in &mut case.evidence {
            if let Some(installation) = &mut observation.installation {
                installation.resolves.sort();
            }
        }
        case
    }
}

/// Both evaluations are retained. No result or permission is taken from a saved report.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replay {
    pub original: Report,
    pub current: Report,
    pub retained: Vec<String>,
    pub revisited: Vec<String>,
}

pub fn replay(before: &Input, after: &Input) -> Result<Replay> {
    let (Input::Investigation(old), Input::Investigation(new)) = (before, after) else {
        anyhow::bail!("replay requires two scoped investigations");
    };
    ensure!(
        old.selected == new.selected
            && old.procedure.version == new.procedure.version
            && new.now >= old.now,
        "selected investigation unavailable"
    );
    let original = evaluate(before)?;
    let current = evaluate(after)?;
    let old = old.canonical();
    let new = new.canonical();
    // The version alone cannot make a deleted prerequisite an approved change.
    // A different procedure is a separate investigation, outside this replay.
    ensure!(
        old.procedure == new.procedure,
        "procedure changed within the selected version"
    );
    let prior: BTreeMap<_, _> = original.steps.iter().map(|s| (&s.step, s)).collect();
    let steps: BTreeMap<_, _> = new.procedure.steps.iter().map(|s| (&s.id, s)).collect();
    let prior_evidence: BTreeMap<_, _> = old.evidence.iter().map(|e| (&e.id, e)).collect();
    let evidence: BTreeMap<_, _> = new.evidence.iter().map(|e| (&e.id, e)).collect();
    let mut unchanged = BTreeSet::new();
    let mut retained = Vec::new();
    let mut revisited = Vec::new();
    for row in &current.steps {
        let step = steps[&row.step];
        if row.stop == Stop::Complete
            && prior.get(&row.step) == Some(&row)
            && row
                .evidence
                .iter()
                .all(|id| prior_evidence.get(id) == evidence.get(id))
            && validate::dependencies(step).all(|c| unchanged.contains(&c.step))
        {
            unchanged.insert(row.step.clone());
            retained.push(row.step.clone());
        } else {
            revisited.push(row.step.clone());
        }
    }
    Ok(Replay {
        original,
        current,
        retained,
        revisited,
    })
}
