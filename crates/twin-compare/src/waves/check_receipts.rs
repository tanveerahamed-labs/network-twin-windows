use super::{proof::Track, *};

impl CheckReceipt {
    /// Arrival metadata varies between deliveries of the same immutable check.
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

    fn known_at(&self, proof: &CheckpointProof) -> u64 {
        self.received_at
            .unwrap_or(self.at)
            .max(proof.received_at.unwrap_or(proof.at))
    }
}

/// Run only on admitted, sorted rows. A retransmission keeps the first
/// delivery. An ID claimed by two distinct events cannot attest either one.
pub(super) fn consolidate(
    input: &mut Input,
    duplicates: &mut BTreeSet<String>,
    repeats: &mut Vec<Delivery>,
    conflicts: &mut BTreeSet<String>,
) -> Result<()> {
    let occupied: BTreeSet<_> = input
        .receipts
        .iter()
        .map(|r| &r.id)
        .chain(input.checkpoints.iter().map(|c| &c.id))
        .chain(input.histories.iter().map(|h| &h.id))
        .chain(input.barriers.iter().map(|b| &b.id))
        .collect();
    for row in std::mem::take(&mut input.check_receipts) {
        let previous = input.check_receipts.last();
        if previous.is_some_and(|r| r.same_event(&row)) {
            duplicates.insert(row.id.clone());
            repeats.push(Delivery {
                id: row.id.clone(),
                at: row.at,
                received_at: row.received_at.unwrap_or(row.at),
                content: row.content()?,
            });
        } else {
            if occupied.contains(&row.id) || previous.is_some_and(|r| r.id == row.id) {
                conflicts.insert(row.id.clone());
            }
            input.check_receipts.push(row);
        }
    }
    Ok(())
}

pub(super) struct CheckEvidence {
    pub failed: BTreeSet<String>,
    pub unresolved: BTreeSet<String>,
    pub known: u64,
}

impl Track<'_> {
    /// Each check refers to a single checkpoint, including its sealed scope,
    /// observer, action and interval. Never use the owner or a successful job
    /// as the check's verdict. Distinct mandatory checks are cumulative.
    pub(super) fn check_evidence(
        &self,
        proofs: &mut [CheckpointProof],
        binding: Verdict,
        issued_after: impl Fn(u64) -> bool,
    ) -> CheckEvidence {
        let mut evidence = CheckEvidence {
            failed: BTreeSet::new(),
            unresolved: BTreeSet::new(),
            known: 0,
        };
        let step = self.step;
        for r in self
            .input
            .check_receipts
            .iter()
            .filter(|r| r.step == step.id)
        {
            let Some(p) = proofs.iter_mut().find(|p| p.id == r.checkpoint) else {
                evidence
                    .unresolved
                    .extend([r.id.clone(), r.checkpoint.clone()]);
                continue;
            };
            // A post-check names a scoped root that completed before the
            // observation. A pre-check names no deployment operation.
            // An independently bound negative is still evidence about its
            // own operation after a later retry has become the current root.
            let original = match (&p.operation, p.phase) {
                (None, Phase::Before) => true,
                (Some(op), Phase::Candidate) => self.reported(op, Action::Install, p.from) == Clear,
                (Some(op), Phase::Recovery) => {
                    self.reported(op, Action::Compensate, p.from) == Clear
                }
                _ => false,
            };
            let exact = binding == Clear
                && !self.conflicts.contains(&p.id)
                && r.scope == step.scope
                && p.scope == step.scope
                && r.phase == p.phase
                && r.operation == p.operation
                && original
                && r.observer == step.service_observer
                && r.observer == p.service_observer
                && p.installation_observer == step.installation_observer
                && r.result == p.result;
            if exact && p.check_receipt_ids.last() != Some(&r.id) {
                p.check_receipt_ids.push(r.id.clone());
            }
            let known = r.known_at(p);
            // An exact failure remains evidence of the original interval even
            // when delivered late. Late delivery can never establish a pass.
            let verdict = if exact && !self.conflicts.contains(&r.id) && r.at >= p.at {
                let timely =
                    known <= step.deadline && (p.phase != Phase::Before || issued_after(known));
                Verdict::all([r.outcome, required(timely && p.reported == Clear)])
            } else {
                Hold
            };
            match verdict {
                Block => {
                    evidence.failed.extend([p.id.clone(), r.id.clone()]);
                    p.failed_workflow_checks.push(r.clone());
                }
                Hold => evidence.unresolved.extend([p.id.clone(), r.id.clone()]),
                Clear => evidence.known = evidence.known.max(known),
            }
            p.check_receipt = Some(Verdict::all([p.check_receipt.unwrap_or(Clear), verdict]));
        }
        for p in proofs {
            if step.require_check_receipts && p.check_receipt.is_none() {
                p.check_receipt = Some(Hold);
                evidence.unresolved.insert(p.id.clone());
            }
            if let (Some(sustained), Some(check)) = (&mut p.sustained, p.check_receipt) {
                *sustained = Verdict::all([*sustained, check]);
            }
        }
        evidence
    }
}

/// Operator detail computed from admitted evidence. It is deliberately outside
/// Report, so neither a saved decision nor its revision depends on these labels.
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Passed,
    Duplicate,
    Failed,
    Missing,
    Conflicting,
    Mismatched,
    Late,
    Unverified,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CheckTiming<'a> {
    Timely,
    NoIssuedWork,
    AfterDeadline,
    AtOrAfterIssue {
        operation: &'a str,
        issued_by: u64,
    },
    OrderUnproven {
        operation: &'a str,
        lower: Option<u64>,
        upper: u64,
    },
}

impl<'a> CheckTiming<'a> {
    fn assess(known: u64, deadline: u64, phase: Phase, issues: &[IssueWindow<'a>]) -> Self {
        if known > deadline {
            return Self::AfterDeadline;
        }
        if phase == Phase::Before {
            if issues.is_empty() {
                return Self::NoIssuedWork;
            }
            // A missing lower bound leaves the order open. Only a consistent
            // upper bound at or before delivery proves the check was late.
            if let Some(w) = issues
                .iter()
                .filter(|w| w.upper <= known && w.lower.is_none_or(|lo| lo <= w.upper))
                .min_by_key(|w| w.upper)
            {
                return Self::AtOrAfterIssue {
                    operation: w.operation,
                    issued_by: w.upper,
                };
            }
            if let Some(w) = issues
                .iter()
                .find(|w| w.lower.is_none_or(|lo| known >= lo || lo > w.upper))
            {
                return Self::OrderUnproven {
                    operation: w.operation,
                    lower: w.lower,
                    upper: w.upper,
                };
            }
        }
        Self::Timely
    }

    fn explain(self, known: u64, deadline: u64) -> String {
        match self {
            Self::Timely => {
                format!("Both records met the applicable timing requirement at tick {known}.")
            }
            Self::NoIssuedWork => "No issued work was visible by this cutoff.".into(),
            Self::AfterDeadline => format!(
                "Both records were available at tick {known}, after the deadline at tick {deadline}."
            ),
            Self::AtOrAfterIssue {
                operation,
                issued_by,
            } => format!(
                "Both records were available at tick {known}. {operation} was issued by tick {issued_by}."
            ),
            Self::OrderUnproven {
                operation,
                lower,
                upper,
            } => {
                let lower = lower.map_or_else(|| "unknown".to_owned(), |tick| tick.to_string());
                format!(
                    "Issue order is unproven for {operation}. Evidence was available at tick {known}. The issue bounds are {lower} to {upper}."
                )
            }
        }
    }
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct CheckDiagnostic<'a> {
    pub step: &'a str,
    pub checkpoint: &'a str,
    /// The receipt's own phase, or the requested phase for a missing receipt.
    pub phase: Phase,
    pub expected_phase: Option<Phase>,
    pub reported_observer: Option<&'a str>,
    pub expected_observer: &'a str,
    pub reported_operation: Option<&'a str>,
    pub expected_operation: Option<&'a str>,
    pub reported_result: Option<&'a str>,
    pub expected_result: Option<&'a str>,
    pub reported_scope: Option<&'a Scope>,
    pub expected_scope: &'a Scope,
    /// Same immutable event identity used for duplicate delivery accounting.
    pub receipt_content: Option<String>,
    pub receipt_id: Option<&'a str>,
    pub receipt_outcome: Option<Verdict>,
    pub at: Option<u64>,
    pub received_at: Option<u64>,
    pub checkpoint_at: Option<u64>,
    pub checkpoint_received_at: Option<u64>,
    pub known_at: Option<u64>,
    pub deadline: u64,
    pub as_of: u64,
    pub timing: Option<CheckTiming<'a>>,
    pub timing_reason: Option<String>,
    pub status: CheckStatus,
    /// This receipt's contribution, independent of the aggregate checkpoint.
    pub verdict: Verdict,
    pub reason: String,
    pub next: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub repeat_received_at: Vec<u64>,
}

impl Report {
    /// Use the replay's binding and failure witnesses. A rejected ID can
    /// never become a failure (or a pass) merely because of its stated outcome.
    pub fn check_diagnostics(&self) -> Vec<CheckDiagnostic<'_>> {
        let mut rows = Vec::new();
        for step in &self.forecast.steps {
            let receipts = self.check_receipts.iter().filter(|r| r.step == step.id);
            if !step.require_check_receipts && receipts.clone().next().is_none() {
                continue;
            }
            let Some(result) = self.steps.iter().find(|s| s.id == step.id) else {
                continue;
            };
            let issues = issue_windows(step, &self.receipts, &self.histories, |key| {
                self.disputed(key)
            });
            for p in &result.checkpoints {
                let first = rows.len();
                for r in receipts.clone().filter(|r| r.checkpoint == p.id) {
                    rows.push(self.describe_check(step, Some(p), r, &issues));
                }
                if step.require_check_receipts && rows.len() == first {
                    rows.push(CheckDiagnostic {
                        step: &step.id,
                        checkpoint: &p.id,
                        phase: p.phase,
                        expected_phase: Some(p.phase),
                        reported_observer: None,
                        expected_observer: &step.service_observer,
                        reported_operation: None,
                        expected_operation: p.operation.as_deref(),
                        reported_result: None,
                        expected_result: Some(&p.result),
                        reported_scope: None,
                        expected_scope: &step.scope,
                        receipt_content: None,
                        receipt_id: None,
                        receipt_outcome: None,
                        at: None,
                        received_at: None,
                        checkpoint_at: Some(p.at),
                        checkpoint_received_at: Some(p.received_at.unwrap_or(p.at)),
                        known_at: None,
                        deadline: step.deadline,
                        as_of: self.as_of,
                        timing: None,
                        timing_reason: None,
                        status: CheckStatus::Missing,
                        verdict: Hold,
                        repeat_received_at: vec![],
                        reason: format!("No required receipt was available by tick {}.", self.as_of),
                        next: "Obtain the service observer’s original receipt for this measurement.",
                    });
                }
            }
            // A reference to an unavailable checkpoint is still admitted evidence.
            for r in receipts.filter(|r| !result.checkpoints.iter().any(|p| p.id == r.checkpoint)) {
                rows.push(self.describe_check(step, None, r, &issues));
            }
        }
        rows
    }

    fn describe_check<'a>(
        &'a self,
        step: &'a Step,
        proof: Option<&'a CheckpointProof>,
        r: &'a CheckReceipt,
        issues: &[IssueWindow<'a>],
    ) -> CheckDiagnostic<'a> {
        let mut row = CheckDiagnostic {
            step: &step.id,
            checkpoint: &r.checkpoint,
            phase: r.phase,
            expected_phase: proof.map(|p| p.phase),
            reported_observer: Some(&r.observer),
            expected_observer: &step.service_observer,
            reported_operation: r.operation.as_deref(),
            expected_operation: proof.and_then(|p| p.operation.as_deref()),
            reported_result: Some(&r.result),
            expected_result: proof.map(|p| p.result.as_str()),
            reported_scope: Some(&r.scope),
            expected_scope: &step.scope,
            receipt_content: r.content().ok(),
            receipt_id: Some(&r.id),
            receipt_outcome: Some(r.outcome),
            at: Some(r.at),
            received_at: Some(r.received_at.unwrap_or(r.at)),
            checkpoint_at: proof.map(|p| p.at),
            checkpoint_received_at: proof.map(|p| p.received_at.unwrap_or(p.at)),
            known_at: proof.map(|p| r.known_at(p)),
            deadline: step.deadline,
            as_of: self.as_of,
            timing: None,
            timing_reason: None,
            status: CheckStatus::Unverified,
            verdict: Hold,
            reason: String::new(),
            next: "Verify the original operation and its completion before the measurement.",
            repeat_received_at: vec![],
        };
        if self.duplicates.contains(&r.id)
            && let Some(content) = row.receipt_content.as_deref()
        {
            row.repeat_received_at = self
                .repeat_deliveries
                .iter()
                .filter(|d| d.id == r.id && d.content == content)
                .map(|d| d.received_at)
                .collect();
        }
        if self.conflicts.contains(&r.id) {
            row.status = CheckStatus::Conflicting;
            let mut arrivals: Vec<_> = self
                .timeline
                .iter()
                .filter(|e| e.id == r.id && !matches!(e.kind, EventKind::Owner(_)))
                .map(|e| e.received_at.unwrap_or(e.at))
                .collect();
            arrivals.sort_unstable();
            let by = arrivals.get(1).copied().unwrap_or(self.as_of);
            // Compare admitted event content, never delivery clocks. Two rows
            // can assert the same outcome at the same tick yet disagree on
            // every other part of the binding.
            let mut fields = BTreeSet::new();
            for other in self.check_receipts.iter().filter(|other| other.id == r.id) {
                for (field, differs) in [
                    ("step", r.step != other.step),
                    ("scope", r.scope != other.scope),
                    ("checkpoint", r.checkpoint != other.checkpoint),
                    ("phase", r.phase != other.phase),
                    ("operation", r.operation != other.operation),
                    ("observer", r.observer != other.observer),
                    ("result key", r.result != other.result),
                    ("outcome", r.outcome != other.outcome),
                    ("event time", r.at != other.at),
                ] {
                    if differs {
                        fields.insert(field);
                    }
                }
            }
            if self.timeline.iter().any(|e| {
                e.id == r.id && !matches!(e.kind, EventKind::CheckReceipt(..) | EventKind::Owner(_))
            }) {
                fields.insert("event type");
            }
            let differences = fields.into_iter().collect::<Vec<_>>().join(", ");
            row.reason = format!(
                "By tick {by}, records sharing this ID disagreed on {differences}. The outcome is disputed."
            );
            row.next =
                "Reconcile the original records sharing this ID before relying on either outcome.";
            return row;
        }
        let Some(p) = proof else {
            row.reason = format!(
                "The named checkpoint was unavailable at tick {}.",
                self.as_of
            );
            row.next = "Verify the checkpoint reference and obtain its original measurement.";
            return row;
        };
        if self.conflicts.contains(&p.id) {
            row.status = CheckStatus::Conflicting;
            row.reason = "The named checkpoint shares its identity with a different event.".into();
            row.next = "Reconcile the checkpoint identity before using this measurement.";
            return row;
        }
        if !p.check_receipt_ids.contains(&r.id) || r.at < p.at {
            let mismatch = if self.binding != Clear {
                "The forecast differs from its sealed review."
            } else if r.scope != step.scope || p.scope != step.scope {
                "The receipt or checkpoint scope differs from the reviewed scope."
            } else if r.phase != p.phase {
                "The receipt names a different phase."
            } else if r.operation != p.operation {
                "The receipt names a different operation."
            } else if r.observer != step.service_observer
                || r.observer != p.service_observer
                || p.installation_observer != step.installation_observer
            {
                "The observer identities do not match the reviewed checkpoint."
            } else if r.result != p.result {
                "The receipt result key differs from the measured result."
            } else if r.at < p.at {
                "The receipt predates the end of the measurement."
            } else {
                row.reason = "Completion of the original operation is unproven.".into();
                return row;
            };
            row.status = CheckStatus::Mismatched;
            row.reason = mismatch.into();
            row.next =
                "Compare the original receipt with the sealed step and the named measurement.";
            return row;
        }
        let known = r.known_at(p);
        let timing = CheckTiming::assess(known, step.deadline, p.phase, issues);
        row.timing = Some(timing);
        let timing_reason = timing.explain(known, step.deadline);
        if p.failed_workflow_checks.contains(r) {
            row.status = CheckStatus::Failed;
            row.verdict = Block;
            row.reason = "A later success cannot clear this verified failure.".into();
            row.next = "Investigate the failed check at its original measurement interval.";
        } else if matches!(timing, CheckTiming::AtOrAfterIssue { .. }) {
            row.status = CheckStatus::Late;
            row.reason.clone_from(&timing_reason);
            row.next = "Verify that both records arrived strictly before the first action.";
        } else if timing == CheckTiming::AfterDeadline {
            row.status = CheckStatus::Late;
            row.reason.clone_from(&timing_reason);
            row.next = "Check the original delivery times against the step deadline.";
        } else if matches!(timing, CheckTiming::OrderUnproven { .. }) {
            row.reason.clone_from(&timing_reason);
            row.next = "Obtain the original issue time or an earlier complete controller history.";
        } else if r.outcome == Hold {
            row.reason = "The observer left this check unresolved.".into();
            row.next = "Obtain a conclusive result from the approved service observer.";
        } else if p.reported != Clear || r.outcome != Clear {
            row.reason = "Completion of the applicable operation is unproven.".into();
        } else {
            row.verdict = Clear;
            row.next = "";
            if row.repeat_received_at.is_empty() {
                row.status = CheckStatus::Passed;
                row.reason = "The receipt matches the measurement.".into();
            } else {
                row.status = CheckStatus::Duplicate;
                row.reason = "The identical receipt counted once at its first delivery.".into();
            }
        }
        if timing == CheckTiming::NoIssuedWork && row.status != CheckStatus::Failed {
            row.reason.push(' ');
            row.reason.push_str(&timing_reason);
        }
        row.timing_reason = Some(timing_reason);
        row
    }
}
