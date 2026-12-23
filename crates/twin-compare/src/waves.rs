//! Inert reconstruction of synthetic change histories. No dispatch, external reads or writes.
//! Event time and delivery time use one frozen tick scale. When no delivery is supplied,
//! the event is available at its end. A sample attests the whole closed interval.
//! All identity and authority claims are supplied fixture data, not authentication.
//!
//! Replay chronology
//!
//! * Only evidence whose event and delivery have both occurred by the inclusive
//!   cut participates. The event clock determines effect order and coverage.
//! * A complete history can settle previously named work only by explicit terminal
//!   and child evidence. The final history and every still-needed earlier settlement
//!   contribute their delivery times. A covering enforced floor is an independent path.
//! * Eligibility starts when the full supporting evidence has arrived, by the step
//!   deadline and strictly before the first action in a dependent wave.
//! * Workflow checks bind the sealed measurement independently of deployment
//!   and owner records. Required checks cover every named checkpoint. Optional
//!   checks still count if supplied. A later pass cannot erase a verified failure.
//! * Seeing work in a history gives an upper bound on issue time. A receipt or an
//!   earlier complete account excluding that work must establish the lower bound.
//!   A settlement by itself says nothing about the order of issue and approval.
//! * Recovery claims cover the closed intersection of installation and workload
//!   intervals. A scoped adverse observation touching even one tick defeats that
//!   interval. A fresh disjoint stable interval may recover, preserving the failure.
use crate::{Finding, Verdict, fingerprint, valid_id};
use Verdict::{Block, Clear, Hold};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod check_receipts;
mod chronology;
mod examples;
mod proof;
mod replay;
mod validate;
pub use check_receipts::{CheckDiagnostic, CheckStatus, CheckTiming};
pub(crate) use chronology::issue_windows;
pub use examples::{CASES, example, template};
pub use replay::{evaluate, evaluate_bound};

/// Inclusive bounds on one operation's issue time from admitted evidence only.
/// A missing lower bound leaves the order unknown. Inverted bounds are conflicting.
pub(crate) struct IssueWindow<'a> {
    pub operation: &'a str,
    pub lower: Option<u64>,
    pub upper: u64,
    pub lower_witness: Option<&'a str>,
    pub upper_witness: &'a str,
    pub known: u64,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub forecast: Forecast,
    pub sealed: String,
    pub as_of: u64,
    pub receipts: Vec<Receipt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check_receipts: Vec<CheckReceipt>,
    pub checkpoints: Vec<Checkpoint>,
    pub histories: Vec<History>,
    pub barriers: Vec<Barrier>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Forecast {
    pub revision: String,
    /// Fingerprint of the separately frozen technical review, including both cohorts.
    pub preflight: String,
    pub sealed_at: u64,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub change: String,
    pub controller: String,
    pub workflow: String,
    pub target: String,
    pub owner: String,
    pub epoch: u64,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub id: String,
    pub scope: Scope,
    pub predicted: Verdict,
    pub dependencies: Vec<String>,
    pub actor: String,
    pub controller_observer: String,
    pub installation_observer: String,
    pub service_observer: String,
    pub peers: Vec<Peer>,
    pub subjects: Vec<Subject>,
    pub deadline: u64,
    pub max_age: u64,
    pub stabilization: u64,
    pub known_incident: bool,
    /// Sealed policy, omitted on legacy plans to preserve their fingerprints.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub require_check_receipts: bool,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Peer {
    pub id: String,
    pub before: String,
    pub candidate: String,
    pub recovery: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subject {
    pub id: String,
    pub original: bool,
    pub candidate: bool,
    pub identity: String,
    pub terminal: String,
    pub latency_ms: u64,
    /// Optional named transaction with phase-specific paths and predictions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transaction: Option<TransactionPlan>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransactionPlan {
    pub operation: String,
    pub before: Prediction,
    pub candidate: Prediction,
    pub recovery: Prediction,
}
impl TransactionPlan {
    pub fn for_phase(&self, phase: Phase) -> &Prediction {
        match phase {
            Phase::Before => &self.before,
            Phase::Candidate => &self.candidate,
            Phase::Recovery => &self.recovery,
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prediction {
    pub path_reference: String,
    pub service: Verdict,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Install,
    Compensate,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Queued,
    Acknowledged,
    Completed,
    TimedOut,
    Failed,
    /// Independently revealed effect of an earlier operation, not a delivery timestamp.
    EffectObserved,
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub id: String,
    pub step: String,
    pub scope: Scope,
    pub actor: String,
    pub operation: String,
    pub parent: Option<String>,
    pub attempt: u32,
    pub action: Action,
    pub issued_at: u64,
    pub at: u64,
    pub outcome: Outcome,
    pub evidence: String,
    /// Delivery metadata stays last so canonical sorting groups identical event content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Before,
    Candidate,
    Recovery,
}

/// A workflow's independent check of the named measurement. The scope binds
/// the workflow, target and epoch. Only the sealed service observer can issue
/// this evidence. Before checks have no deployment operation.
#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckReceipt {
    pub id: String,
    pub step: String,
    pub scope: Scope,
    pub checkpoint: String,
    pub phase: Phase,
    pub operation: Option<String>,
    pub observer: String,
    pub result: String,
    pub outcome: Verdict,
    pub at: u64,
    /// Last for deterministic sorting by immutable content, then first arrival.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_at: Option<u64>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub id: String,
    pub step: String,
    pub scope: Scope,
    pub phase: Phase,
    pub operation: Option<String>,
    pub sample: Sample,
    pub acceptance: Option<Acceptance>,
    /// Delivery of the sample. The owner record has its own clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_at: Option<u64>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    /// The original from/through pair covers installed state and sessions.
    /// A separate workload interval allows a later independent transaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_window: Option<[u64; 2]>,
    pub from: u64,
    pub through: u64,
    pub installation_observer: String,
    pub service_observer: String,
    pub installations: Vec<Installation>,
    pub checks: Vec<Check>,
    pub sessions: Sessions,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Installation {
    pub peer: String,
    pub revision: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub subject: String,
    pub identity: String,
    pub terminal: String,
    pub path: Verdict,
    pub service: Verdict,
    pub isolation: Verdict,
    pub latency_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transaction: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_reference: Option<String>,
}

/// Independent observations of the required handling, including continuing sessions.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sessions {
    pub drain: Verdict,
    pub new_session_policy: Verdict,
    pub continuing: Verdict,
    pub replication: Verdict,
    pub removal: Verdict,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Acceptance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_at: Option<u64>,
    pub owner: String,
    pub at: u64,
    pub result: String,
    pub verdict: Verdict,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct History {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_at: Option<u64>,
    pub id: String,
    pub step: String,
    pub scope: Scope,
    pub observer: String,
    pub at: u64,
    pub complete: bool,
    /// Controller-reported version at this history cut, independent of the
    /// requester's expected version and the epoch of the operation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_version: Option<u64>,
    pub operations: Vec<Operation>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    pub id: String,
    pub terminal: Verdict,
    pub children_settled: Verdict,
}

/// The asserted generation floor is enforced on all named peers by the controller.
/// It must exclude the entire change epoch, including retries and deferred children.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Barrier {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_at: Option<u64>,
    pub id: String,
    pub step: String,
    pub scope: Scope,
    pub observer: String,
    pub at: u64,
    pub enforced_by: String,
    pub enforced: bool,
    pub minimum_epoch: u64,
    pub peers: Vec<String>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    pub forecast: Forecast,
    pub sealed: String,
    pub binding: Verdict,
    pub as_of: u64,
    pub steps: Vec<StepResult>,
    pub receipts: Vec<Receipt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check_receipts: Vec<CheckReceipt>,
    pub histories: Vec<History>,
    pub barriers: Vec<Barrier>,
    pub duplicates: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repeat_deliveries: Vec<Delivery>,
    pub conflicts: Vec<String>,
    pub timeline: Vec<Event>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepResult {
    pub id: String,
    pub target: String,
    pub predicted: Verdict,
    pub reported: Verdict,
    pub installed: Verdict,
    pub measured: Verdict,
    pub accepted: Verdict,
    pub decision: Verdict,
    pub paused_by: Vec<String>,
    pub checkpoints: Vec<CheckpointProof>,
    pub remaining: Vec<String>,
    /// Earliest time this replay had the evidence needed for continuation.
    pub decision_at: Option<u64>,
    pub recovery: Option<Recovery>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Incident {
    Open,
    RecoveredForInterval,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recovery {
    pub checkpoint: String,
    pub configuration: Verdict,
    pub service: Verdict,
    pub observed: Verdict,
    pub sustained: Verdict,
    pub reopened_by: Vec<String>,
    pub known_incident: bool,
    /// Status of a pre-existing incident within this exact scope and interval.
    pub incident: Option<Incident>,
    pub interval: [u64; 2],
    pub joint_interval: Option<[u64; 2]>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckpointProof {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installation_window: Option<[u64; 2]>,
    /// Last effective action or verified barrier preceding the end of this evidence.
    pub last_effect_at: Option<u64>,
    pub installation_usable: bool,
    pub service_usable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_window: Option<[u64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_at: Option<u64>,
    pub id: String,
    pub phase: Phase,
    pub at: u64,
    pub operation: Option<String>,
    pub reported: Verdict,
    pub installed: Verdict,
    pub from: u64,
    pub scope: Scope,
    pub installation_observer: String,
    pub service_observer: String,
    pub session_checks: Sessions,
    pub owner_record: Option<Acceptance>,
    pub unexpected_installations: Vec<Installation>,
    pub unexpected_checks: Vec<Check>,
    pub installations: Vec<PeerProof>,
    pub checks: Vec<CheckProof>,
    pub identity: Verdict,
    pub path: Verdict,
    pub service: Verdict,
    pub isolation: Verdict,
    pub sessions: Verdict,
    pub measured: Verdict,
    pub result: String,
    /// None means the plan did not require a receipt and none was supplied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_receipt: Option<Verdict>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check_receipt_ids: Vec<String>,
    /// Exact scoped negative checks and their independent arrival clocks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_workflow_checks: Vec<CheckReceipt>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contradictory_evidence: Vec<String>,
    pub accepted: Verdict,
    pub effects: Effects,
    pub sustained: Option<Verdict>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerProof {
    pub peer: String,
    pub expected: String,
    pub actual: Option<String>,
    pub verdict: Verdict,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransactionReview {
    pub phase: Phase,
    pub operation: String,
    pub identity: String,
    pub terminal: String,
    pub expected_path: String,
    pub observed_path: Option<String>,
    pub operation_matches: Verdict,
    pub path_matches: Verdict,
    pub forecast: Verdict,
    pub observed: Verdict,
    pub agrees: Verdict,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckProof {
    pub subject: String,
    pub evidence: Option<Check>,
    pub comparison: Option<TransactionReview>,
    pub identity: Verdict,
    pub path: Verdict,
    pub service: Verdict,
    pub isolation: Verdict,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effects {
    pub bounded: Verdict,
    pub witness: Option<String>,
    pub remaining: Vec<String>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Receipt(Outcome),
    CheckReceipt(Phase, Verdict),
    History,
    Barrier,
    Checkpoint(Phase),
    Owner(Verdict),
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub received_at: Option<u64>,
    pub at: u64,
    pub step: String,
    pub id: String,
    pub kind: EventKind,
}

/// An identical redelivery is retained for audit without replaying its effect.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    pub id: String,
    pub at: u64,
    pub received_at: u64,
    pub content: String,
}

impl Receipt {
    /// The immutable event content excludes when this copy reached the review.
    pub fn content(&self) -> Result<String> {
        let mut event = self.clone();
        event.received_at = None;
        fingerprint(&event)
    }

    fn same_event(&self, other: &Self) -> bool {
        let mut event = self.clone();
        event.received_at = other.received_at;
        &event == other
    }
}

fn required(ok: bool) -> Verdict {
    if ok { Clear } else { Hold }
}

/// Construct synthetic fixtures only. Never called during replay or verification.
/// Update only the reference keys of existing synthetic records. No owner or
/// workflow decision, author, delivery time or outcome is created here.
pub fn bind(input: &mut Input, preflight: &str) -> Result<()> {
    ensure!(valid_id(preflight), "invalid preflight reference");
    input.forecast.preflight = preflight.to_owned();
    input.normalize();
    input.sealed = fingerprint(&input.forecast)?;
    for cp in &mut input.checkpoints {
        let token = cp.result(&input.sealed)?;
        for receipt in input.check_receipts.iter_mut().filter(|r| {
            r.checkpoint == cp.id
                && r.step == cp.step
                && r.scope == cp.scope
                && r.phase == cp.phase
                && r.operation == cp.operation
        }) {
            receipt.result.clone_from(&token);
        }
        if let Some(owner) = &mut cp.acceptance {
            owner.result = token;
        }
    }
    Ok(())
}

/// Return canonical checkpoint references for a bound synthetic form, even
/// when neither an owner nor a workflow check has supplied a decision yet.
pub fn measurement_keys(input: &Input) -> Result<BTreeMap<String, String>> {
    let mut keys = BTreeMap::new();
    for cp in &input.checkpoints {
        let mut normalized = cp.clone();
        normalized.sample.canonicalize();
        ensure!(
            keys.insert(cp.id.clone(), normalized.result(&input.sealed)?)
                .is_none(),
            "duplicate checkpoint key"
        );
    }
    Ok(keys)
}

impl Sample {
    fn canonicalize(&mut self) {
        self.installations.sort_by(|a, b| a.peer.cmp(&b.peer));
        self.checks.sort_by(|a, b| a.subject.cmp(&b.subject));
    }
    fn workload(&self) -> [u64; 2] {
        self.service_window.unwrap_or([self.from, self.through])
    }
    fn start(&self) -> u64 {
        self.from.min(self.workload()[0])
    }
    fn end(&self) -> u64 {
        self.through.max(self.workload()[1])
    }
    fn earlier_end(&self) -> u64 {
        self.through.min(self.workload()[1])
    }
    fn overlap(&self) -> Option<[u64; 2]> {
        let from = self.from.max(self.workload()[0]);
        let through = self.earlier_end();
        (from <= through).then_some([from, through])
    }
}

impl Checkpoint {
    fn result(&self, sealed: &str) -> Result<String> {
        fingerprint(&(
            sealed,
            &self.id,
            &self.step,
            &self.scope,
            self.phase,
            &self.operation,
            &self.sample,
        ))
    }
}

#[cfg(test)]
mod tests;
