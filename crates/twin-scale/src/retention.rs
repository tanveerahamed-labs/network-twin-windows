//! Rehearse deletion, exact-version retirement and isolated catalog recovery.
//! The immutable tutorial inventory and this module never contain object bytes.
use crate::{Change, Grade, LocalContext};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod state;
mod study;
#[cfg(test)]
mod team_tests;
#[cfg(test)]
mod tests;

pub use study::{Input, Step, evaluate, example, examples};

const MAX_RECORDS: usize = 512;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Case {
    Primary,
    Held,
    Source,
    Derived,
    Independent,
}

/// Fixed tenant and retention domain. The two source versions belong to
/// one logical object. No lookup ever falls back to the other revision.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Version {
    SharedV1,
    PrivateV1,
    SourceV1,
    DerivedV1,
    SourceV2,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum History {
    Complete,
    Missing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Delete { case: Case },
    Pin { case: Case, pin: u16 },
    Export { case: Case, pin: u16 },
    Unpin { case: Case, pin: u16 },
    Retire { version: Version },
    Reclaim { version: Version },
    Restore { history: History },
    Reconcile { history: History },
    Lose { version: Version },
    LoseManifest { case: Case },
    Inspect { case: Case },
    Retrieve { case: Case, version: Version },
}

impl Action {
    fn validate(self) -> Result<()> {
        if let Self::Pin { pin, .. } | Self::Export { pin, .. } | Self::Unpin { pin, .. } = self {
            ensure!((1..=512).contains(&pin), "Pin must be in 1 through 512");
        }
        Ok(())
    }
}

// One closed list binds each stable external code, grade and mutation bit
// to its explanation. No action accepts a user-provided diagnostic string.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Deleted,
    Pinned,
    Exported,
    Released,
    RetirementRecorded,
    Reclaimed,
    Isolated,
    Reconciled,
    LossRecorded,
    ManifestLost,
    Available,
    AlreadyRecorded,
    PriorExport,
    Held,
    Suppressed,
    Retired,
    NotReferenced,
    Quarantined,
    InventoryGap,
    ActivePin,
    LiveReference,
    NeedRetirement,
    NeedCoverage,
    NeedReplay,
    MissingHistory,
    Uncertain,
    NeedEpoch,
    NoRestore,
    UnknownPin,
    Restart,
    Conflict,
    Stale,
    Cancelled,
}

impl Outcome {
    fn facts(self) -> (&'static str, Grade, bool, &'static str) {
        use Grade::{Block, Clear, Hold};
        match self {
            Self::Deleted => (
                "deleted",
                Clear,
                true,
                "Case suppressed immediately. Other references and pins survive.",
            ),
            Self::Pinned => (
                "pinned",
                Clear,
                true,
                "The exact root is reserved. Cover this pin before simulated export.",
            ),
            Self::Exported => (
                "exported",
                Clear,
                true,
                "One simulated export receipt recorded. Nothing was sent.",
            ),
            Self::Released => (
                "released",
                Clear,
                true,
                "The reader released this pin. A new reader needs a new pin.",
            ),
            Self::RetirementRecorded => (
                "retirement_recorded",
                Clear,
                true,
                "Terminal decision recorded. Cover this exact decision before reclamation.",
            ),
            Self::Reclaimed => (
                "reclaimed",
                Clear,
                true,
                "The covered version is absent from the model. No file was removed.",
            ),
            Self::Isolated => (
                "isolated",
                Clear,
                true,
                "The pre-erasure backup is isolated. All reads and pending exports are disabled.",
            ),
            Self::Reconciled => (
                "reconciled",
                Clear,
                true,
                "Independent receipts replayed in a newer epoch. Restart interrupted readers and cover this replay before use.",
            ),
            Self::LossRecorded => (
                "loss_recorded",
                Clear,
                true,
                "A simulated version is missing. Its dependency closure is quarantined.",
            ),
            Self::ManifestLost => (
                "manifest_lost",
                Clear,
                true,
                "The dependency proof was withdrawn. Its readers and further reclamation are held.",
            ),
            Self::Available => (
                "available",
                Clear,
                false,
                "The modeled root has a complete, eligible dependency closure. No bytes disclosed.",
            ),
            Self::AlreadyRecorded => (
                "already_recorded",
                Clear,
                false,
                "An identical local decision exists. No repeat effect.",
            ),
            Self::PriorExport => (
                "prior_export",
                Clear,
                false,
                "A covered simulated export already exists. No second export.",
            ),
            Self::Held => (
                "held",
                Block,
                false,
                "Hold protects custody. Ordinary access and deletion are prohibited.",
            ),
            Self::Suppressed => (
                "suppressed",
                Block,
                false,
                "An erased case cannot be served or used as a dependency.",
            ),
            Self::Retired => (
                "retired",
                Block,
                false,
                "This exact historical version is retired. No retrieval or replacement.",
            ),
            Self::NotReferenced => (
                "not_referenced",
                Block,
                false,
                "The requested version is outside the direct case manifest.",
            ),
            Self::Quarantined => (
                "quarantined",
                Hold,
                false,
                "Required bytes are unexplained. Quarantine only the dependent roots.",
            ),
            Self::InventoryGap => (
                "inventory_gap",
                Hold,
                false,
                "The necessary dependency inventory is incomplete. Independence is unproved.",
            ),
            Self::ActivePin => (
                "active_pin",
                Hold,
                false,
                "A live reader still pins this version. Finish or release that reader.",
            ),
            Self::LiveReference => (
                "live_reference",
                Hold,
                false,
                "At least one retained root still requires this version.",
            ),
            Self::NeedRetirement => (
                "need_retirement",
                Hold,
                false,
                "No terminal decision exists for this exact version.",
            ),
            Self::NeedCoverage => (
                "need_coverage",
                Hold,
                false,
                "The independent prefix has not reached the required decision.",
            ),
            Self::NeedReplay => (
                "need_replay",
                Hold,
                false,
                "The backup remains isolated pending independent reconciliation.",
            ),
            Self::MissingHistory => (
                "missing_history",
                Hold,
                false,
                "Missing authority history prevents reconstruction. A fresh grant alone cannot repair it.",
            ),
            Self::Uncertain => (
                "uncertain",
                Hold,
                false,
                "The closed prefix excludes earlier work. Late coverage cannot settle that unknown outcome.",
            ),
            Self::NeedEpoch => (
                "need_epoch",
                Hold,
                false,
                "Fence the old writer with a strictly newer epoch before recovery.",
            ),
            Self::NoRestore => (
                "no_restore",
                Block,
                false,
                "There is no isolated backup to reconcile.",
            ),
            Self::UnknownPin => (
                "unknown_pin",
                Hold,
                false,
                "No matching reservation exists. Never infer permission from an unknown outcome.",
            ),
            Self::Restart => (
                "restart",
                Block,
                false,
                "That reservation ended or its fence changed. Start with a fresh pin.",
            ),
            Self::Conflict => (
                "conflict",
                Block,
                false,
                "This pin identity belongs to a different immutable root.",
            ),
            Self::Stale => (
                "stale",
                Block,
                false,
                "The event order, epoch, generation or covered prefix regressed.",
            ),
            Self::Cancelled => (
                "cancelled",
                Block,
                false,
                "This generation is cancelled. No new effect.",
            ),
        }
    }

    fn change(self) -> Change {
        let (code, grade, changed, detail) = self.facts();
        Change::new(code, grade, detail, changed)
    }
}

/// Position zero is the immutable tutorial catalog in state.rs. Later
/// entries contain only accepted changes. The enclosing service fences
/// every request, including reads, denials and idempotent retries.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    inventory: Inventory,
    receipts: Vec<Receipt>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Inventory {
    #[default]
    TutorialV1,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    context: LocalContext,
    operation: Action,
    retirement: Option<Terminal>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Policy {
    TutorialExpiryV1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Reason {
    AllReferencingCasesErased,
}

/// Derive this binding from the exact prefix at decision time. A later
/// restore validates it against that prefix, never against today's roots.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Terminal {
    decision: u64,
    version: Version,
    policy: Policy,
    reason: Reason,
    erasures: Vec<(Case, u64)>,
    settled_pins: Vec<(u16, u64)>,
    retained: Vec<(Case, Version)>,
}

impl Ledger {
    pub fn apply(&mut self, action: &Action, context: &LocalContext) -> Result<Change> {
        Ok(self.apply_local(action, context)?.change())
    }

    /// Team observers confirm journal positions independently of local acceptance.
    pub(crate) fn apply_team(&mut self, action: &Action, context: &LocalContext) -> Result<Change> {
        let outcome = self.apply_local(action, context)?;
        // Only consult receipts after the normal access, recovery and pin checks.
        // A newer unrelated receipt must not hide an already covered decision.
        if matches!(outcome, Outcome::AlreadyRecorded | Outcome::PriorExport)
            && self
                .receipts
                .iter()
                .rfind(|receipt| receipt.operation == *action)
                .is_none_or(|receipt| receipt.context.position > context.covered)
        {
            return Ok(Outcome::NeedCoverage.change());
        }
        let mut change = outcome.change();
        if change.changed {
            // propose requires covered < position for every new decision.
            change.grade = Grade::Hold;
        }
        Ok(change)
    }

    fn apply_local(&mut self, action: &Action, context: &LocalContext) -> Result<Outcome> {
        action.validate()?;
        let view = self.replay()?;
        let (outcome, receipt) = view.propose(*action, *context)?;
        if let Some(receipt) = receipt {
            ensure!(
                self.receipts.len() < MAX_RECORDS,
                "Retention ledger is full"
            );
            self.receipts.push(receipt);
        }
        Ok(outcome)
    }

    pub fn check(&self) -> Result<()> {
        self.replay().map(|_| ())
    }

    /// Unfinished custody obligations. The caller must check coverage of
    /// committed decisions separately, including the latest cleanup receipt.
    pub fn pending(&self) -> bool {
        match self.replay() {
            Ok(view) => view.pending(),
            Err(_) => true,
        }
    }

    pub(crate) fn settlement(&self, epoch: u64) -> Result<u64> {
        Ok(self.replay()?.settlement(epoch))
    }

    pub fn status(&self) -> String {
        match self.replay() {
            Ok(view) => view.status(),
            Err(_) => "Invalid retention history. Keep the catalog isolated.".into(),
        }
    }

    fn replay(&self) -> Result<state::View> {
        ensure!(
            self.receipts.len() <= MAX_RECORDS,
            "Oversized retention history"
        );
        let mut view = state::View::default();
        for (index, record) in self.receipts.iter().enumerate() {
            record.operation.validate()?;
            let (_, expected) = view.propose(record.operation, record.context)?;
            ensure!(
                expected.as_ref() == Some(record),
                "Contradictory retention receipt"
            );
            view.accept(record, &self.receipts[..index]);
        }
        Ok(view)
    }
}
