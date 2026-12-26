//! One ordered local exercise. The three authorities are represented by
//! synthetic roles. Independent copies on this PC cannot survive host loss.
use crate::{
    Change, Grade, LocalContext, Study, retention,
    successor::{self, Partition, Root},
    transfer,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
mod flows;
pub use flows::{FLOWS, Input, evaluate, example, examples};
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    Worker,
    Approver,
    Publisher,
    Dispatcher,
    Observer,
    Operator,
    Custodian,
    Analyst,
    Guest,
}
impl Actor {
    pub fn name(self) -> &'static str {
        match self {
            Self::Worker => "Worker",
            Self::Approver => "Approver",
            Self::Publisher => "Publisher",
            Self::Dispatcher => "Dispatcher",
            Self::Observer => "Observer",
            Self::Operator => "Operator",
            Self::Custodian => "Custodian",
            Self::Analyst => "Analyst",
            Self::Guest => "Guest",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    West,
    East,
    Foreign,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Parcel {
    Orders,
    Billing,
}
impl Parcel {
    fn number(self) -> usize {
        match self {
            Self::Orders => 0,
            Self::Billing => 1,
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Orders => "Orders",
            Self::Billing => "Billing",
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Operation {
    Stage { parcel: Parcel, root: Root },
    Accept { parcel: Parcel, root: Root },
    Receipt { parcel: Parcel },
    Reassign,
    Approve { root: Root },
    Publish { parent: Root },
    Cover { through: u64 },
    Cancel,
    Claim { number: u32 },
    Begin { number: u32 },
    Acknowledge { number: u32 },
    Revoke { actor: Actor },
    Takeover,
    Read { root: Root },
    Transfer { request: transfer::Action },
    Retention { request: retention::Action },
}
use Operation::*;
impl Operation {
    pub fn required(&self) -> Actor {
        match self {
            Stage { .. } | Accept { .. } | Receipt { .. } | Transfer { .. } => Actor::Worker,
            Reassign | Revoke { .. } | Cancel | Takeover => Actor::Operator,
            Approve { .. } => Actor::Approver,
            Publish { .. } => Actor::Publisher,
            Cover { .. } => Actor::Observer,
            Claim { .. } | Begin { .. } | Acknowledge { .. } => Actor::Dispatcher,
            Read { .. } => Actor::Analyst,
            Retention { .. } => Actor::Custodian,
        }
    }
    pub fn label(&self) -> String {
        match self {
            Stage { parcel, .. } => format!("Stage {}", parcel.key()),
            Accept { parcel, .. } => format!("Accept {}", parcel.key()),
            Receipt { parcel } => format!("Look up {} receipt", parcel.key()),
            Reassign => "Replace worker".into(),
            Approve { .. } => "Approve successor".into(),
            Publish { .. } => "Commit publication".into(),
            Cover { through } => format!("Cover through {through}"),
            Cancel => "Cancel new work".into(),
            Claim { .. } => "Claim delivery".into(),
            Begin { .. } => "Record simulated departure".into(),
            Acknowledge { .. } => "Record receipt".into(),
            Revoke { actor } => format!("Revoke {}", actor.name()),
            Takeover => "Recover and fence prior writers".into(),
            Read { root } => {
                if *root == Root::Old {
                    "Read prior revision".into()
                } else {
                    "Read successor".into()
                }
            }
            Transfer { request } => match request {
                transfer::Action::Configure { .. } => "Configure transfer lanes",
                transfer::Action::Reserve { .. } => "Reserve transfer credits",
                transfer::Action::Accept { .. } => "Accept child",
                transfer::Action::Abort { .. } => "Abort transfer",
                transfer::Action::Receipt { .. } => "Look up transfer outcome",
                transfer::Action::Finish { .. } => "Settle child",
                transfer::Action::Fail { .. } => "Record failed child",
            }
            .into(),
            Retention { request } => match request {
                retention::Action::Delete { .. } => "Suppress case",
                retention::Action::Pin { .. } => "Pin revision",
                retention::Action::Export { .. } => "Check export",
                retention::Action::Unpin { .. } => "Release pin",
                retention::Action::Retire { .. } => "Retire object",
                retention::Action::Reclaim { .. } => "Check reclamation",
                retention::Action::Restore { .. } => "Import isolated backup",
                retention::Action::Reconcile { .. } => "Reconcile backup",
                retention::Action::Lose { .. } => "Simulate version loss",
                retention::Action::LoseManifest { .. } => "Simulate manifest loss",
                retention::Action::Inspect { .. } => "Check case access",
                retention::Action::Retrieve { .. } => "Check version access",
            }
            .into(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub actor: Actor,
    pub scope: Scope,
    pub procedure: u16,
    pub epoch: u64,
    pub generation: u64,
    pub grant: u64,
    pub earliest: u32,
    pub latest: u32,
    pub authority: bool,
    pub action: Operation,
}
impl Request {
    pub fn new(action: Operation) -> Self {
        Self {
            actor: action.required(),
            scope: Scope::West,
            procedure: 1,
            epoch: 1,
            generation: 1,
            grant: 1,
            earliest: 12,
            latest: 12,
            authority: true,
            action,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct State {
    pub epoch: u64,
    pub generation: u64,
    pub position: u64,
    pub covered: u64,
    pub grant: u64,
    pub cancelled: bool,
    pub reconciling: bool,
    pub(crate) last_clock: u32,
    lease_end: u32,
    assignment_opened: bool,
    cancel_at: Option<u64>,
    revoked: BTreeSet<Actor>,
    staged: [Option<u64>; 2],
    accepted: [Option<u64>; 2],
    pub approval: Option<u64>,
    pub publication: Option<u64>,
    claim: Option<(u32, u64)>,
    started: Option<u64>,
    ack: Option<u64>,
    pub transfers: transfer::Ledger,
    pub retention: retention::Ledger,
}
impl Default for State {
    fn default() -> Self {
        Self {
            epoch: 1,
            generation: 1,
            position: 0,
            covered: 0,
            grant: 1,
            cancelled: false,
            reconciling: false,
            last_clock: 10,
            lease_end: 20,
            assignment_opened: false,
            cancel_at: None,
            revoked: BTreeSet::new(),
            staged: [None; 2],
            accepted: [None; 2],
            approval: None,
            publication: None,
            claim: None,
            started: None,
            ack: None,
            transfers: Default::default(),
            retention: Default::default(),
        }
    }
}
fn denied(code: &str, text: &str) -> Change {
    Change::new(code, Grade::Block, text, false)
}
fn waiting(code: &str, text: &str) -> Change {
    Change::new(code, Grade::Hold, text, false)
}
fn ok(code: &str, text: impl Into<String>) -> Change {
    Change::new(code, Grade::Clear, text, false)
}
fn pending(code: &str, text: impl Into<String>) -> Change {
    Change::new(code, Grade::Hold, text, true)
}
// The source object has a fixed canonical identity even before a work
// assignment exists. It never depends on the time that the worker finishes.
pub(crate) fn fixture() -> Result<successor::Input> {
    successor::example("clean")
}
pub(crate) fn object(parcel: Parcel) -> Result<Vec<u8>> {
    let partition = match parcel {
        Parcel::Orders => Partition::Orders,
        Parcel::Billing => Partition::Billing,
    };
    let part = fixture()?
        .new
        .partitions
        .into_iter()
        .find(|p| p.partition == partition)
        .ok_or_else(|| anyhow::anyhow!("missing exercise partition"))?;
    Ok(serde_json::to_vec(&part)?)
}
impl State {
    pub(crate) fn new_visible(&self) -> bool {
        self.publication.is_some_and(|n| n <= self.covered)
    }
    pub(crate) fn starts(&self) -> u32 {
        u32::from(self.started.is_some())
    }
    pub(crate) fn receipt_count(&self) -> usize {
        self.accepted
            .iter()
            .flatten()
            .filter(|&&v| v <= self.covered)
            .count()
    }
    pub(crate) fn delivery(&self) -> &'static str {
        if let Some(n) = self.ack {
            return if n <= self.covered {
                "Receipt confirmed"
            } else {
                "Receipt pending coverage"
            };
        }
        if self.started.is_some() {
            return "Started · outcome unknown";
        }
        if self.cancelled || self.revoked.contains(&Actor::Dispatcher) {
            return "Further dispatch stopped";
        }
        if let Some((_, n)) = self.claim {
            return if n <= self.covered {
                "Claim covered"
            } else {
                "Claim pending coverage"
            };
        }
        "No claim"
    }
    pub(crate) fn restore_fence(&mut self) -> Result<()> {
        self.epoch = self
            .epoch
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("epoch exhausted"))?;
        if self.publication.is_none() {
            self.approval = None;
        }
        self.reconciling = self.covered != self.position;
        self.check()
    }
    pub(crate) fn check(&self) -> Result<()> {
        ensure!(
            self.position <= 512
                && self.covered <= self.position
                && self.generation > 0
                && self.epoch > 0
                && self.grant > 0,
            "invalid journal boundary"
        );
        let valid = |x: u64| x > 0 && x <= self.position;
        ensure!(
            self.cancelled == self.cancel_at.is_some() && self.cancel_at.is_none_or(valid),
            "cancellation order"
        );
        for n in 0..2 {
            if let Some(t) = self.staged[n] {
                ensure!(valid(t), "staging order")
            }
            if let Some(t) = self.accepted[n] {
                ensure!(
                    valid(t) && self.staged[n].is_some_and(|s| s < t),
                    "acceptance order"
                )
            }
        }
        if let Some(a) = self.approval {
            ensure!(
                valid(a)
                    && self
                        .accepted
                        .iter()
                        .all(|n| n.is_some_and(|k| k < a && k <= self.covered)),
                "approval order"
            )
        }
        if let Some(p) = self.publication {
            ensure!(
                valid(p)
                    && self.approval.is_some_and(|a| a < p && a <= self.covered)
                    && self.transfers.drained()
                    && !self.transfers.failed(),
                "publication order"
            )
        }
        if let Some((id, n)) = self.claim {
            ensure!(
                id > 0 && valid(n) && self.new_visible() && self.publication.is_some_and(|x| x < n),
                "claim order"
            )
        }
        if let Some(n) = self.started {
            ensure!(
                valid(n) && self.claim.is_some_and(|(_, c)| c < n && c <= self.covered),
                "departure order"
            )
        }
        if let Some(n) = self.ack {
            ensure!(
                valid(n) && self.started.is_some_and(|s| s < n && s <= self.covered),
                "acknowledgment order"
            )
        }
        self.transfers.check()?;
        self.retention.check()
    }
    pub(crate) fn gate(&self, q: &Request) -> Option<Change> {
        if !q.authority {
            return Some(waiting(
                "suspended",
                "Authority unavailable. No protected read, new work or delivery.",
            ));
        }
        if q.scope != Scope::West
            || q.procedure != 1
            || q.actor != q.action.required()
            || self.revoked.contains(&q.actor)
            || q.grant != self.grant
        {
            return Some(denied(
                "withheld",
                "The supplied scope, action or grant is not permitted.",
            ));
        }
        if q.epoch != self.epoch || q.generation != self.generation {
            return Some(denied(
                "fenced",
                "The request has a stale or unrecognized generation. Renew authority before use.",
            ));
        }
        if q.earliest < 10 || q.latest >= 30 || q.earliest < self.last_clock {
            return Some(waiting(
                "clock",
                "The entire trusted interval must fit [10, 30) and maintain clock continuity.",
            ));
        }
        None
    }
    pub(crate) fn apply(&mut self, q: &Request) -> Result<Change> {
        ensure!(
            q.earliest <= q.latest
                && q.generation > 0
                && q.grant > 0
                && q.epoch > 0
                && q.procedure > 0,
            "invalid operator interval or version"
        );
        if let Some(c) = self.gate(q) {
            return Ok(c);
        }
        if self.reconciling
            && !matches!(
                q.action,
                Cover { .. }
                    | Cancel
                    | Revoke { .. }
                    | Read { .. }
                    | Receipt { .. }
                    | Acknowledge { .. }
            )
        {
            return Ok(waiting(
                "reconcile-first",
                "The new epoch still has pending decisions. Cover the prefix before admitting more work.",
            ));
        }
        let mut next = self.clone();
        let c = next.reduce(q)?;
        if c.changed {
            ensure!(self.position < 512, "room work limit reached");
            next.position += 1;
            if next.position + next.settlement_budget()? > 512 {
                return Ok(waiting(
                    "settlement-space",
                    "The remaining positions are reserved for active work and its coverage. Settle that work before opening another exercise.",
                ));
            }
            next.last_clock = q.latest;
            next.check()?;
            *self = next;
        } else {
            ensure!(next == *self, "noncommitting action changed state");
            // A verified read advances the trusted time floor, but does not consume work.
            if c.grade == Grade::Clear {
                self.last_clock = q.latest;
            }
        }
        Ok(c)
    }
    // Keep room for a conservative closing sequence under the current
    // grants. A lookup uses no position. An unresolved withdrawal, loss
    // of authority or failed child is still reported independently.
    fn settlement_budget(&self) -> Result<u64> {
        let transfers = self.transfers.settlement()?;
        let custody = self.retention.settlement(self.epoch)?;
        let ack = self.started.is_some() && self.ack.is_none();
        let cancel = !self.cancelled
            && ((self.assignment_opened && self.publication.is_none())
                || (self.claim.is_some() && self.started.is_none()));
        let renew = transfers > 0 && self.lease_end < 30;
        // A replacement lease for a transfer can also establish an open
        // parcel assignment. Reserve one cancel if it could be needed.
        let close_parent = cancel || (renew && !self.cancelled && self.publication.is_none());
        let work =
            transfers + custody + u64::from(ack) + u64::from(close_parent) + u64::from(renew);
        // Each remaining effect can use its own marker. Always reserve
        // one marker for the current uncovered prefix as well.
        Ok(2 * work + u64::from(self.position > self.covered))
    }
    fn covered_receipt(&self, n: Option<u64>) -> Change {
        match n {
            Some(n) if n <= self.covered => ok(
                "prior-receipt",
                format!("The same covered effect is recorded at position {n}. No repeat."),
            ),
            Some(_) => waiting(
                "receipt-pending",
                "The decision is recorded but not yet covered. Do not repeat the effect.",
            ),
            None => waiting(
                "no-receipt",
                "No covered receipt for this assignment. No new work was issued.",
            ),
        }
    }
    fn reduce(&mut self, q: &Request) -> Result<Change> {
        let n = self.position + 1;
        let active = !self.cancelled;
        let context = LocalContext {
            epoch: self.epoch,
            generation: self.generation,
            position: n,
            covered: self.covered,
            cancelled: self.cancelled,
        };
        let closed = || {
            denied(
                "cancelled",
                "Cancellation preceded this request. It cannot create a new effect.",
            )
        };
        let wrong = || {
            denied(
                "different-content",
                "The proposed version differs from the assigned revision.",
            )
        };
        let need = || {
            waiting(
                "pending",
                "A required predecessor is missing or still awaits coverage.",
            )
        };
        let grade = match &q.action {
            Cover { through } => {
                if *through != self.position {
                    return Ok(denied(
                        "coverage-order",
                        "Coverage must name the exact current position in this epoch.",
                    ));
                }
                if self.covered == self.position {
                    return Ok(ok(
                        "current",
                        "The entire current prefix is already covered.",
                    ));
                }
                self.covered = n;
                self.reconciling = false;
                Change::new(
                    "covered",
                    Grade::Clear,
                    format!(
                        "Checked the continuous prefix through {through}. Coverage marker {n} includes its own position."
                    ),
                    true,
                )
            }
            Takeover => {
                if self.covered != self.position {
                    return Ok(waiting(
                        "quarantine",
                        "Do not reopen until every pending decision is reconciled.",
                    ));
                }
                // The operator can fence rivals but cannot certify its own
                // decision. Only a current observer may advance coverage.
                self.epoch += 1;
                self.reconciling = true;
                if self.publication.is_none() {
                    self.approval = None;
                }
                pending(
                    "recovered",
                    format!(
                        "Epoch {} fences earlier writers and observers. A current observer must cover the new position {n}.",
                        self.epoch
                    ),
                )
            }
            Revoke { actor } => {
                if *actor == Actor::Operator || *actor == Actor::Observer || *actor == Actor::Guest
                {
                    return Ok(denied(
                        "outside-grant",
                        "Only exercise grants may be withdrawn.",
                    ));
                }
                if !self.revoked.insert(*actor) {
                    return Ok(ok("already-revoked", "The grant is already withdrawn."));
                }
                self.grant += 1;
                if self.publication.is_none() {
                    self.approval = None;
                }
                pending(
                    "revoked",
                    "The grant is withdrawn immediately. Earlier actions retain their own evidence.",
                )
            }
            Cancel => {
                if self.cancelled {
                    return Ok(self.covered_receipt(self.cancel_at));
                }
                self.cancelled = true;
                self.cancel_at = Some(n);
                let why = if self.started.is_some() {
                    "A delivery already started. Reconcile its outcome. No further starts."
                } else if self.claim.is_some() {
                    "A prior claim survives. A departure that has not begun is now suppressed."
                } else if self.publication.is_some() {
                    "Publication already committed. Coverage still governs visibility. New dispatch is stopped."
                } else {
                    "The cancellation precedes publication. New work and publication are stopped."
                };
                pending("cancel-recorded", why)
            }
            Reassign => {
                // A replacement may still have to settle a reserved transfer
                // or finish a child after cancellation. Never reopen consumed
                // parcels or admit a new start on a cancelled assignment.
                let settlement = !self.transfers.drained();
                if !active && !settlement {
                    return Ok(closed());
                }
                if self.accepted.iter().all(Option::is_some) && !settlement {
                    return Ok(denied(
                        "consumed",
                        "A consumed assignment cannot be reassigned.",
                    ));
                }
                self.assignment_opened = true;
                self.generation += 1;
                for (stage, accepted) in self.staged.iter_mut().zip(self.accepted) {
                    if accepted.is_none() {
                        *stage = None;
                    }
                }
                self.lease_end = (q.latest + 10).min(30);
                pending(
                    "replacement",
                    "The replacement keeps consumed slots. Stage only unaccepted work in the new generation.",
                )
            }
            Stage { parcel, root } | Accept { parcel, root } => {
                let m = parcel.number();
                if *root != Root::New {
                    return Ok(wrong());
                }
                let accept = matches!(q.action, Accept { .. });
                let prior = if accept {
                    self.accepted[m]
                } else {
                    self.staged[m]
                };
                if prior.is_some() {
                    return Ok(self.covered_receipt(prior));
                }
                if !active {
                    return Ok(closed());
                }
                if q.latest >= self.lease_end {
                    return Ok(denied(
                        "lease-ended",
                        "No new effect is permitted after the exclusive lease end.",
                    ));
                }
                if accept {
                    if self.staged[m].is_none() {
                        return Ok(need());
                    }
                    self.accepted[m] = Some(n);
                    pending(
                        "accepted",
                        format!(
                            "The {} slot is consumed once at {n}. A retry must consult this receipt.",
                            parcel.key()
                        ),
                    )
                } else {
                    self.assignment_opened = true;
                    self.staged[m] = Some(n);
                    pending(
                        "staged",
                        format!(
                            "Staged {} version {}. This is not an acceptance.",
                            parcel.key(),
                            &crate::digest(&object(*parcel)?)[..12]
                        ),
                    )
                }
            }
            Receipt { parcel } => self.covered_receipt(self.accepted[parcel.number()]),
            Approve { root } => {
                if *root != Root::New {
                    return Ok(wrong());
                }
                if !active {
                    return Ok(closed());
                }
                if self.approval.is_some() {
                    return Ok(self.covered_receipt(self.approval));
                }
                if self.receipt_count() != 2
                    || self.covered != self.position
                    || !self.transfers.drained()
                    || self.transfers.failed()
                {
                    return Ok(need());
                }
                self.approval = Some(n);
                pending(
                    "approved",
                    "Approval is bound to the exact pair of covered service indexes. It grants no permission to publish.",
                )
            }
            Publish { parent } => {
                if *parent != Root::Old {
                    return Ok(denied(
                        "wrong-parent",
                        "The requested parent is not the previous revision.",
                    ));
                }
                if self.publication.is_some() {
                    return Ok(self.covered_receipt(self.publication));
                }
                if !active {
                    return Ok(closed());
                }
                if !self.transfers.drained() {
                    return Ok(waiting(
                        "outstanding",
                        "A handoff credit or accepted child is still open.",
                    ));
                }
                if self.transfers.failed() {
                    return Ok(denied(
                        "failed-child",
                        "Drained accounting cannot turn a failed child into a complete result.",
                    ));
                }
                if self.covered != self.position
                    || self.approval.is_none()
                    || self.receipt_count() != 2
                {
                    return Ok(need());
                }
                let proof = successor::evaluate(&fixture()?)?;
                ensure!(
                    proof.grade == Grade::Clear,
                    "reference vector is inconsistent"
                );
                self.publication = Some(n);
                pending(
                    "committed",
                    "The complete vector and one publication event are committed. Its new view stays hidden until coverage.",
                )
            }
            Read { root } => {
                if *root == Root::New && !self.new_visible() {
                    return Ok(waiting(
                        "not-visible",
                        "The requested successor is not visible. No substitute was returned.",
                    ));
                }
                ok(
                    "visible",
                    if *root == Root::Old {
                        "The earlier revision resolves to its own evidence."
                    } else {
                        "The exact parent-connected successor is covered and visible."
                    },
                )
            }
            Claim { number } | Begin { number } | Acknowledge { number } => {
                ensure!(*number != 0, "delivery number");
                if self.claim.is_some_and(|(id, _)| id != *number) {
                    return Ok(denied(
                        "different-delivery",
                        "An earlier claim owns this effect. A new ID cannot replace it.",
                    ));
                }
                if self.ack.is_some() {
                    return Ok(self.covered_receipt(match q.action {
                        Claim { .. } => self.claim.map(|p| p.1),
                        Begin { .. } => self.started,
                        _ => self.ack,
                    }));
                }
                if self.started.is_some() {
                    if matches!(q.action, Acknowledge { .. }) {
                        // Resolving an already covered departure is reconciliation.
                        // It cannot initiate another departure or cover a fence.
                        if self.started.is_none_or(|s| s > self.covered) {
                            return Ok(need());
                        }
                        self.ack = Some(n);
                        pending(
                            "acknowledged",
                            "Matched the synthetic recipient receipt to the original departure. No second departure.",
                        )
                    } else {
                        return Ok(waiting(
                            "in-doubt",
                            "An earlier departure is unresolved. Check the immutable delivery record. Never send it twice.",
                        ));
                    }
                } else {
                    if !active {
                        return Ok(closed());
                    }
                    if !self.new_visible() || self.position != self.covered {
                        return Ok(need());
                    }
                    if matches!(q.action, Claim { .. }) {
                        if let Some((_, t)) = self.claim {
                            return Ok(self.covered_receipt(Some(t)));
                        }
                        self.claim = Some((*number, n));
                        pending(
                            "claimed",
                            "One delivery claim is ordered. Coverage and a current grant must precede its release.",
                        )
                    } else if matches!(q.action, Begin { .. }) && self.claim.is_some() {
                        self.started = Some(n);
                        pending(
                            "in-flight",
                            "One simulated departure is recorded. Its outcome needs reconciliation. No network action occurred.",
                        )
                    } else {
                        return Ok(need());
                    }
                }
            }
            Transfer { request } => {
                // Compute without installing. Exact winner lookups do not
                // create new work and keep their original receipt position.
                let mut transfers = self.transfers.clone();
                let outcome = transfers.apply(request, &context)?;
                if !outcome.changed {
                    return Ok(outcome);
                }
                if (self.publication.is_some() || self.approval.is_some())
                    && matches!(
                        request,
                        transfer::Action::Configure { .. } | transfer::Action::Reserve { .. }
                    )
                {
                    return Ok(denied(
                        "sealed",
                        "The published work set cannot gain new children.",
                    ));
                }
                if q.latest >= self.lease_end {
                    return Ok(denied(
                        "lease-ended",
                        "Obtain a current worker lease before changing transfer credits.",
                    ));
                }
                self.transfers = transfers;
                outcome
            }
            Retention { request } => self.retention.apply_team(request, &context)?,
        };
        Ok(grade)
    }
}
