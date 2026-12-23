use super::*;
use crate::valid_id;
use anyhow::{Context, ensure};
use std::collections::{BTreeMap, BTreeSet};

const JOB_LIMIT: usize = 32;
const SLOT_LIMIT: usize = 16;
const MAX_DURATION_MS: u64 = 86_400_000;
const LAST_MS: u64 = 253_402_300_799_999; // 9999-12-31T23:59:59.999Z

pub(super) fn finish_at(start: u64, duration: u64) -> Result<u64> {
    start
        .checked_add(duration)
        .filter(|t| *t <= LAST_MS)
        .context("job would finish outside the UTC range")
}

/// Check structure, identities, attempt chains and dependency graph before
/// running anything. Actual arrival order relative to a queued job's finish
/// and the range of its delayed finish are checked against the virtual clock.
pub fn validate(input: &Input) -> Result<()> {
    ensure!(
        (1..=SLOT_LIMIT).contains(&input.capacity),
        "capacity must be 1 to 16"
    );
    ensure!(
        (1..=JOB_LIMIT).contains(&input.jobs.len()),
        "provide 1 to 32 jobs"
    );
    ensure!(
        input.approvals.len() <= input.jobs.len(),
        "too many approvals"
    );
    ensure!(
        input.redeliveries.len() <= JOB_LIMIT,
        "too many redeliveries"
    );

    let mut jobs = BTreeMap::new();
    let mut receipts = BTreeSet::new();
    let mut graph = BTreeMap::<&str, BTreeSet<&str>>::new();
    for job in &input.jobs {
        let key = &job.target;
        ensure!(valid_id(&key.task) && key.attempt != 0, "invalid attempt");
        ensure!(jobs.insert(key, job).is_none(), "duplicate attempt");
        ensure!(
            valid_id(&job.receipt) && receipts.insert(&job.receipt),
            "invalid or reused receipt"
        );
        ensure!(
            (1..=MAX_DURATION_MS).contains(&job.duration_ms),
            "duration must be 1 ms to 24 hours"
        );
        finish_at(job.requested_ms, job.duration_ms)?;
        ensure!(job.depends_on.len() <= 8, "too many dependencies");
        let mut seen = BTreeSet::new();
        let edges = graph.entry(&key.task).or_default();
        for name in &job.depends_on {
            ensure!(
                valid_id(name) && seen.insert(name),
                "invalid or duplicate dependency"
            );
            edges.insert(name);
        }
    }

    for job in &input.jobs {
        if let Some(key) = job.target.previous() {
            let prior = jobs.get(&key).context("missing preceding attempt")?;
            ensure!(prior.outcome == Outcome::Failure, "cannot retry success");
            ensure!(
                prior.requested_ms <= job.requested_ms,
                "retry requested before preceding attempt"
            );
        }
    }
    ensure!(
        graph
            .values()
            .flatten()
            .all(|name| graph.contains_key(name)),
        "unknown dependency"
    );
    while !graph.is_empty() {
        let (&name, _) = graph
            .iter()
            .find(|(_, deps)| deps.is_empty())
            .context("cyclic task dependencies")?;
        graph.remove(name);
        for deps in graph.values_mut() {
            deps.remove(name);
        }
    }

    let mut approved = BTreeSet::new();
    for approval in &input.approvals {
        ensure!(
            approval.at_ms <= LAST_MS && valid_id(&approval.target.task),
            "invalid approval"
        );
        let job = jobs
            .get(&approval.target)
            .context("unknown approval target")?;
        ensure!(
            job.requires_approval && approved.insert(&approval.target),
            "unexpected or duplicate approval"
        );
        finish_at(approval.at_ms.max(job.requested_ms), job.duration_ms)?;
    }
    for delivery in &input.redeliveries {
        ensure!(
            delivery.at_ms <= LAST_MS
                && valid_id(&delivery.target.task)
                && valid_id(&delivery.receipt),
            "invalid redelivery"
        );
        let job = jobs
            .get(&delivery.target)
            .context("unknown receipt target")?;
        ensure!(
            delivery.receipt == job.receipt && delivery.outcome == job.outcome,
            "conflicting receipt identity, target or outcome"
        );
        ensure!(
            delivery.at_ms >= finish_at(job.requested_ms, job.duration_ms)?,
            "redelivery precedes earliest possible completion"
        );
    }
    Ok(())
}
