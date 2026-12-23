//! Evidence accumulates in delivery order for each service and technical record.
//! Action times are checked against the named review. A new delivery belongs
//! strictly after the preceding cut, even if the action itself was earlier.
use super::*;

struct Cut {
    event: String,
    review: change::Report,
    eligibility: Verdict,
    changed: bool,
}

#[derive(Default)]
pub(super) struct Series<'a> {
    cuts: Vec<Cut>,
    previous: Option<&'a Observation>,
}

impl<'a> Series<'a> {
    pub(super) fn advance(
        &mut self,
        row: &mut Row,
        review: change::Report,
        item: Option<&'a Observation>,
    ) -> Result<()> {
        if self
            .cuts
            .last()
            .is_some_and(|cut| cut.review.record != row.record)
        {
            self.cuts.clear();
            self.previous = None;
        }
        if let Some(o) = item {
            ensure!(
                o.record == row.record
                    && self
                        .previous
                        .is_none_or(|p| p.reviewed_event == o.reviewed_event),
                "observation names another record or replaces its original review"
            );
            let index = self
                .cuts
                .iter()
                .position(|cut| cut.event == o.reviewed_event)
                .context("observation needs an earlier review of this service and record")?;
            let anchor = &self.cuts[index];
            let last = self.cuts.last().context("missing preceding cut")?;
            check_extension(
                &o.facts,
                self.previous.map(|p| &p.facts),
                anchor.review.reviewed_at,
                last.review.reviewed_at,
                row.at,
            )?;
            let continuous = self.cuts[index + 1..]
                .iter()
                .all(|cut| !cut.changed && cut.eligibility == Clear)
                && row.changed.is_empty();
            record(row, anchor, continuous, o)?;
            self.previous = Some(o);
        }
        if let Some(observed) = row.observation {
            row.decision = Verdict::all([
                row.eligibility,
                observed,
                if row.reusable { Clear } else { Hold },
            ]);
        }
        self.cuts.push(Cut {
            event: row.event.clone(),
            review,
            eligibility: row.eligibility,
            changed: !row.changed.is_empty(),
        });
        Ok(())
    }
}

fn check_extension(
    facts: &waves::Input,
    previous: Option<&waves::Input>,
    review: u64,
    last: u64,
    cut: u64,
) -> Result<()> {
    ensure!(
        facts.as_of == cut,
        "observation must name the exact current cut"
    );
    let visible = |end: u64, received: Option<u64>| {
        let known = received.unwrap_or(end);
        review < end && end <= known && last < known && known <= cut
    };
    let mut added_owner = false;
    let (receipts, histories, barriers, checkpoints) = if let Some(old) = previous {
        ensure!(
            facts.forecast == old.forecast
                && facts.sealed == old.sealed
                && facts.receipts.starts_with(&old.receipts)
                && facts.check_receipts.starts_with(&old.check_receipts)
                && facts.histories.starts_with(&old.histories)
                && facts.barriers.starts_with(&old.barriers)
                && facts.checkpoints.len() >= old.checkpoints.len(),
            "a cumulative observation cannot omit, reorder or replace prior facts"
        );
        for (then, now) in old.checkpoints.iter().zip(&facts.checkpoints) {
            if then == now {
                continue;
            }
            // Owner evidence has its own delivery clock. Only the first such
            // record may be added to a previously supplied sample.
            let mut sample = now.clone();
            let owner = sample.acceptance.take().context("owner evidence removed")?;
            ensure!(
                &sample == then && visible(owner.at, owner.received_at),
                "checkpoint or owner record changed, or owner delivery outside this cut"
            );
            added_owner = true;
        }
        (
            old.receipts.len(),
            old.histories.len(),
            old.barriers.len(),
            old.checkpoints.len(),
        )
    } else {
        (0, 0, 0, 0)
    };
    let check_receipts = &facts.check_receipts[previous.map_or(0, |p| p.check_receipts.len())..];
    let receipts = &facts.receipts[receipts..];
    let histories = &facts.histories[histories..];
    let barriers = &facts.barriers[barriers..];
    let checkpoints = &facts.checkpoints[checkpoints..];
    ensure!(
        previous.is_none()
            || added_owner
            || !receipts.is_empty()
            || !check_receipts.is_empty()
            || !histories.is_empty()
            || !barriers.is_empty()
            || !checkpoints.is_empty(),
        "no new observation evidence"
    );
    ensure!(
        receipts
            .iter()
            .all(|r| review < r.issued_at && visible(r.at, r.received_at))
            && check_receipts.iter().all(|r| visible(r.at, r.received_at))
            && histories.iter().all(|h| visible(h.at, h.received_at))
            && barriers.iter().all(|b| visible(b.at, b.received_at))
            && checkpoints.iter().all(|c| {
                let w = c
                    .sample
                    .service_window
                    .unwrap_or([c.sample.from, c.sample.through]);
                review < c.sample.from.min(w[0])
                    && visible(c.sample.through.max(w[1]), c.received_at)
                    && c.acceptance
                        .as_ref()
                        .is_none_or(|a| visible(a.at, a.received_at))
            }),
        "action predates its review or a new delivery falls outside this cut"
    );
    Ok(())
}

fn diagnostic(
    step: &waves::StepResult,
    cp: Option<&waves::CheckpointProof>,
    policy: &waves::Step,
    report: &waves::Report,
) -> StepEvidence {
    let receipt = report
        .receipts
        .iter()
        .filter(|r| r.step == step.id && r.scope == policy.scope && r.actor == policy.actor)
        .max_by_key(|r| {
            (
                r.outcome == waves::Outcome::Failed,
                step.remaining.contains(&r.id) || step.remaining.contains(&r.operation),
                r.at,
            )
        })
        .map(|r| ReceiptEvidence {
            id: r.id.clone(),
            operation: r.operation.clone(),
            outcome: r.outcome,
            issued_at: r.issued_at,
            at: r.at,
            received_at: r.received_at.unwrap_or(r.at),
        });
    let transaction = step
        .checkpoints
        .iter()
        .flat_map(|p| {
            p.checks.iter().filter_map(move |check| {
                let t = check.comparison.as_ref()?;
                let status = Verdict::all([
                    check.identity,
                    t.operation_matches,
                    t.path_matches,
                    check.path,
                    check.service,
                ]);
                (status != Clear).then_some((status, p, check, t))
            })
        })
        .max_by_key(|(status, p, _, _)| (*status == Block, p.at))
        .map(|(_, p, check, t)| TransactionEvidence {
            checkpoint: p.id.clone(),
            subject: check.subject.clone(),
            operation: t.operation.clone(),
            observed_operation: check.evidence.as_ref().and_then(|c| c.transaction.clone()),
            identity: check.identity,
            operation_matches: t.operation_matches,
            path_matches: t.path_matches,
            path: check.path,
            service: check.service,
        });
    StepEvidence {
        step: step.id.clone(),
        decision: step.decision,
        reported: step.reported,
        checkpoint: cp.map(|p| p.id.clone()),
        operation: cp.and_then(|p| p.operation.clone()),
        installed: step.installed,
        service: cp.map_or(Hold, |p| p.service),
        measured: step.measured,
        owner_verdict: cp.and_then(|p| p.owner_record.as_ref().map(|o| o.verdict)),
        failed_workflow_checks: step
            .checkpoints
            .iter()
            .flat_map(|p| p.failed_workflow_checks.iter().cloned())
            .collect(),
        accepted: step.accepted,
        receipt,
        transaction,
    }
}

fn record(row: &mut Row, anchor: &Cut, continuous: bool, o: &Observation) -> Result<()> {
    let measured = change::measure(&anchor.review, &o.facts)?;
    let result = fingerprint(&measured)?;
    let mut checkpoints = vec![];
    let mut steps = vec![];
    let mut supported_through = u64::MAX;
    for step in &measured.steps {
        let policy = measured
            .forecast
            .steps
            .iter()
            .find(|s| s.id == step.id)
            .context("measurement step outside reviewed plan")?;
        let cp = step
            .checkpoints
            .iter()
            .rev()
            .find(|p| p.phase != waves::Phase::Before);
        steps.push(diagnostic(step, cp, policy, &measured));
        if let Some(cp) = cp
            && cp.phase == waves::Phase::Candidate
            && step.decision == Clear
            && step.accepted == Clear
            && cp.accepted == Clear
            && cp.measured == Clear
            && cp.installed == Clear
            && cp
                .owner_record
                .as_ref()
                .is_some_and(|a| a.result == cp.result && a.verdict == Clear)
            && step.decision_at.is_some_and(|t| t <= row.at)
        {
            let installed = cp
                .installation_window
                .context("missing installation interval")?;
            let service = cp.service_window.context("missing service interval")?;
            supported_through =
                supported_through.min(installed[1].min(service[1]).saturating_add(policy.max_age));
            checkpoints.push(cp.result.clone());
        }
    }
    let complete = !checkpoints.is_empty()
        && checkpoints.len() == measured.steps.len()
        && measured.binding == Clear
        && continuous;
    let status = Verdict::all([
        measured.decision,
        anchor.eligibility,
        row.eligibility,
        if complete { Clear } else { Hold },
        if row.observation == Some(Block) {
            Block
        } else {
            Clear
        },
    ]);
    row.observation = Some(status);
    row.observation_result = Some(result.clone());
    row.history.push(Measurement {
        event: row.event.clone(),
        at: row.at,
        record: o.record.clone(),
        result: result.clone(),
        verdict: status,
        steps,
    });
    // Supplemental evidence can complete a pending result. It cannot replace
    // a completed result, extend its freshness or restore withdrawn reuse.
    if status != Clear {
        row.reusable = false;
    } else if row.completion.is_none() {
        row.completion = Some(Completion {
            event: row.event.clone(),
            record: o.record.clone(),
            observed_at: row.at,
            supported_through,
            result,
            checkpoints,
        });
        row.reusable = true;
    }
    Ok(())
}
