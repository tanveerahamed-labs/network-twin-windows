//! A local, read-only view of one root installation attempt in a bound
//! measurement. The attempt clock is the receipt event clock. A cancellation
//! takes effect when recorded, independent of notification or display time.
//! Publication ends at the exclusive deadline, distinct from a wave's review
//! deadline. This projection cannot change evidence or authorize an action.
use super::Measured;
use anyhow::{Result, ensure};
use serde::Serialize;
use std::collections::BTreeMap;
use twin_compare::{
    Verdict::{self, Clear, Hold},
    valid_id,
    waves::{Action, Outcome, Phase, Receipt, Report},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Attempt<'a> {
    pub step: &'a str,
    pub operation: &'a str,
    pub number: u32,
    pub deadline: u64,
    /// A local record for this exact attempt, on the same sequence as receipts.
    pub cancelled_at: Option<u64>,
    pub recovery: Option<RecoveryCheck>,
}

/// Independent synthetic inputs for comparing a recovery request with the
/// current state. A match alone cannot establish recovery or permission.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct RecoveryCheck {
    pub current_version: u64,
    pub expected_version: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Unverified,
    Pending,
    Cancelled,
    Completed,
    Failed,
    TimedOut,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct AttemptReplay<'a> {
    pub forecast_revision: &'a str,
    pub step: &'a str,
    pub operation: &'a str,
    pub attempt: u32,
    pub deadline: u64,
    pub as_of: u64,
    /// First publication under the attempt deadline. Later evidence is retained separately.
    pub status: Status,
    pub step_continuation: Verdict,
    pub mandatory_failures: Vec<&'a Receipt>,
    pub checkpoint_acceptance: Verdict,
    pub at: Option<u64>,
    pub known_at: Option<u64>,
    pub receipt: Option<&'a str>,
    pub owner_acceptance: Verdict,
    pub recovery: Option<RecoveryCheck>,
    pub recovery_precondition: Option<Verdict>,
    pub can_execute: bool,
}

/// A notification is a presentation of an already assessed event, not an
/// event in the controller timeline. The displayed action keeps its real ID.
#[derive(Debug, Serialize)]
pub struct AttemptNotice<'a> {
    pub display_name: &'a str,
    pub direction: twin_compare::case::Direction,
    pub notified_at: Option<u64>,
    pub notice_lag: Option<u64>,
    pub assessment: AttemptReplay<'a>,
}
impl<'a> AttemptReplay<'a> {
    pub fn present(
        self,
        label: &'a str,
        direction: twin_compare::case::Direction,
        notified_at: Option<u64>,
    ) -> Result<AttemptNotice<'a>> {
        ensure!(
            !label.trim().is_empty() && label.len() <= 96 && !label.chars().any(char::is_control),
            "invalid action label"
        );
        let notice_lag = if let Some(at) = notified_at {
            let known = self
                .known_at
                .ok_or_else(|| anyhow::anyhow!("no established event to notify"))?;
            Some(
                at.checked_sub(known)
                    .ok_or_else(|| anyhow::anyhow!("notice predates available event evidence"))?,
            )
        } else {
            None
        };
        Ok(AttemptNotice {
            display_name: label,
            direction,
            notified_at,
            notice_lag,
            assessment: self,
        })
    }
}
/// A version comparison is meaningful only for the last known root. A
/// history-only operation has no attempt or parent binding, even when a
/// snapshot calls it settled. A later omission cannot supply that binding.
fn settled_history(report: &Report, root: &Receipt, rows: &[&Receipt], version: u64) -> bool {
    let Some(step) = report.forecast.steps.iter().find(|s| s.id == root.step) else {
        return false;
    };
    if report.has_disputed_support(&root.step) {
        return false;
    }
    let mut histories = report.histories.iter().filter(|h| {
        h.step == step.id && h.scope == step.scope && h.observer == step.controller_observer
    });
    let Some(last) = histories.clone().max_by_key(|h| h.at) else {
        return false;
    };
    if last.state_version != Some(version)
        || !last.complete
        || histories.clone().filter(|h| h.at == last.at).count() != 1
        || rows.iter().any(|r| r.at >= last.at)
    {
        return false;
    }
    // The wave reader has already checked operation uniqueness per snapshot
    // and coherence of issue times for all receipts of each operation.
    let issued: BTreeMap<_, _> = rows
        .iter()
        .map(|r| (r.operation.as_str(), r.issued_at))
        .collect();
    last.operations.len() == issued.len()
        && last
            .operations
            .iter()
            .all(|op| op.terminal == Clear && op.children_settled == Clear)
        && histories.all(|h| {
            h.operations
                .iter()
                .all(|op| issued.get(op.id.as_str()).is_some_and(|&at| at <= h.at))
        })
}

impl Measured {
    /// Replay only the receipts admitted by the original review's knowledge
    /// cut. No delivery to the UI, owner vote or recovery request can publish
    /// a missing completion. A recovery comparison needs a current failed
    /// root, matching version and settled work. It never executes recovery.
    pub fn replay_attempt<'a>(&'a self, query: Attempt<'a>) -> Result<AttemptReplay<'a>> {
        let report = &self.review;
        ensure!(
            valid_id(query.step) && valid_id(query.operation) && query.number > 0,
            "invalid attempt identity"
        );
        ensure!(
            query.deadline > report.forecast.sealed_at,
            "attempt deadline precedes the sealed plan"
        );
        let mut result = AttemptReplay {
            forecast_revision: &self.forecast_revision,
            step: query.step,
            operation: query.operation,
            attempt: query.number,
            deadline: query.deadline,
            as_of: report.as_of,
            status: Status::Unverified,
            step_continuation: Hold,
            mandatory_failures: Vec::new(),
            checkpoint_acceptance: Hold,
            at: None,
            known_at: None,
            receipt: None,
            owner_acceptance: Hold,
            recovery: query.recovery,
            recovery_precondition: query.recovery.map(|_| Hold),
            can_execute: false,
        };
        let Some(step) = report.steps.iter().find(|s| s.id == query.step) else {
            return Ok(result);
        };
        // Failure and publication are separate questions. A conflicting ID
        // elsewhere can prevent publication without erasing a verified stop.
        if report.binding == Clear && step.decision == Verdict::Block {
            result.step_continuation = Verdict::Block;
            result.mandatory_failures =
                report.installation_failures(query.step, query.operation, query.number);
        }
        let Some(rows) = report.coherent_receipts(query.step) else {
            return Ok(result);
        };
        // Lineage validation already established a single issue time, action,
        // parent and attempt number for each operation in this step.
        let roots = rows.iter().copied().filter(|r| {
            r.parent.is_none()
                && r.action == Action::Install
                && r.operation == query.operation
                && r.attempt == query.number
        });
        let Some(root) = roots.clone().min_by_key(|r| r.received_at.unwrap_or(r.at)) else {
            return Ok(result);
        };
        result.step_continuation = step.decision;
        let issued = root.issued_at;
        let first_known = root.received_at.unwrap_or(root.at);
        ensure!(issued < query.deadline, "attempt issued outside its window");
        let mut events = Vec::new();
        for r in roots {
            let known = r.received_at.unwrap_or(r.at);
            ensure!(
                issued <= r.at && r.at <= known && known <= report.as_of,
                "receipt clock outside the admitted attempt"
            );
            if r.at >= query.deadline {
                continue;
            }
            let status = match r.outcome {
                Outcome::Completed => Status::Completed,
                Outcome::Failed => Status::Failed,
                Outcome::TimedOut => Status::TimedOut,
                Outcome::Queued | Outcome::Acknowledged | Outcome::EffectObserved => continue,
            };
            events.push((r.at, known, Some(r.id.as_str()), status));
        }
        if let Some(at) = query.cancelled_at.filter(|&at| at <= report.as_of) {
            ensure!(at >= issued, "cancellation precedes the attempt");
            if at < query.deadline {
                events.push((at, at.max(first_known), None, Status::Cancelled));
            }
        }
        if query.deadline <= report.as_of {
            events.push((
                query.deadline,
                query.deadline.max(first_known),
                None,
                Status::TimedOut,
            ));
        }
        // At most one entry per admitted receipt plus cancellation and expiry.
        // Arrival and ID select a reproducible witness only among equal claims.
        events.sort_unstable_by_key(|&(at, known, receipt, _)| (at, known, receipt));
        let Some(&(at, known, receipt, status)) = events.first() else {
            result.status = Status::Pending;
            result.known_at = Some(first_known);
            return Ok(result);
        };
        if events.iter().any(|e| e.0 == at && e.3 != status) {
            return Ok(result);
        }
        result.status = status;
        result.at = Some(at);
        result.known_at = Some(known);
        result.receipt = receipt;
        if status == Status::Completed {
            result.checkpoint_acceptance = Verdict::all(
                step.checkpoints
                    .iter()
                    .filter(|p| {
                        p.phase == Phase::Candidate
                            && p.operation.as_deref() == Some(query.operation)
                            && p.from > at
                            && p.reported == Clear
                    })
                    .map(|p| p.accepted),
            );
            result.owner_acceptance = if result.mandatory_failures.is_empty() {
                result.checkpoint_acceptance
            } else {
                Verdict::all([result.checkpoint_acceptance, Hold])
            };
        }
        if let Some(check) = query.recovery
            && status == Status::Failed
            && check.expected_version == check.current_version
            && self.proposal_eligible == Clear
            && step.paused_by.is_empty()
            && rows.iter().all(|r| {
                r.parent.is_some() || r.operation == query.operation || r.issued_at < issued
            })
            // These receipts already share the exact step, actor and target
            // scope. A child at any depth or an earlier attempt can still
            // affect that target. Later settlement cannot undo an effect.
            && !rows.iter().any(|r| {
                r.at >= at && matches!(r.outcome, Outcome::Completed | Outcome::EffectObserved)
            })
            && settled_history(report, root, &rows, check.current_version)
        {
            result.recovery_precondition = Some(Clear);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests;
