use super::executor::Pool;
use super::*;
use anyhow::{Context, ensure};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct History {
    completed: Vec<Completion>,
    successful: BTreeSet<String>,
    failed: BTreeSet<Attempt>,
    duplicates: Vec<Delivery>,
}

impl History {
    fn finish(&mut self, done: Completion) {
        match done.outcome {
            Outcome::Success => {
                self.successful.insert(done.target.task.clone());
            }
            Outcome::Failure => {
                self.failed.insert(done.target.clone());
            }
        }
        self.completed.push(done);
    }

    fn replay(&mut self, arrival: &Delivery) -> Result<()> {
        // Structural validation already bound identity, attempt and outcome.
        // Contention or an outstanding approval can delay actual issuance.
        ensure!(
            self.completed.iter().any(|c| c.receipt == arrival.receipt
                && c.target == arrival.target
                && c.outcome == arrival.outcome),
            "redelivery precedes the original completion"
        );
        self.duplicates.push(arrival.clone());
        Ok(())
    }

    fn obstruction(&self, job: &Job, approved: &BTreeSet<&Attempt>) -> Option<Blocked> {
        let awaiting_approval = job.requires_approval && !approved.contains(&job.target);
        let awaiting_failure_of = job
            .target
            .previous()
            .filter(|prior| !self.failed.contains(prior));
        let mut awaiting_success_of: Vec<_> = job
            .depends_on
            .iter()
            .filter(|task| !self.successful.contains(*task))
            .cloned()
            .collect();
        awaiting_success_of.sort();
        (awaiting_approval || awaiting_failure_of.is_some() || !awaiting_success_of.is_empty())
            .then(|| Blocked {
                target: job.target.clone(),
                awaiting_approval,
                awaiting_failure_of,
                awaiting_success_of,
            })
    }
}

/// Run until all clock events drain. Jobs still blocked at that point never
/// acquire slots. The callback runs synchronously at each acquisition and
/// release, before the tick's decision is assembled. On a run-time error
/// callbacks already observed are a partial trace, never a completed report.
pub fn run(input: &Input, observe: impl FnMut(&Transition)) -> Result<Report> {
    validate(input)?;
    let mut pending: Vec<_> = input.jobs.iter().collect();
    pending.sort_by_key(|job| (job.requested_ms, &job.target));
    let mut arrivals: Vec<_> = input.redeliveries.iter().collect();
    arrivals.sort();
    let mut clock: BTreeSet<_> = pending
        .iter()
        .map(|job| job.requested_ms)
        .chain(input.approvals.iter().map(|a| a.at_ms))
        .chain(arrivals.iter().map(|d| d.at_ms))
        .collect();

    let mut pool = Pool::new(input.capacity, observe);
    let mut decisions = Vec::new();
    let mut history = History::default();
    let mut approved = BTreeSet::new();
    while let Some(now) = clock.pop_first() {
        // A single tick includes every release before any new acquisition.
        for done in pool.retire(now)? {
            history.finish(done);
        }
        for delivery in arrivals.iter().filter(|d| d.at_ms == now) {
            history.replay(delivery)?;
        }
        for approval in input.approvals.iter().filter(|a| a.at_ms == now) {
            approved.insert(&approval.target);
        }

        let mut ready = Vec::new();
        let mut blocked = Vec::new();
        for &job in pending.iter().take_while(|j| j.requested_ms <= now) {
            match history.obstruction(job, &approved) {
                Some(reason) => blocked.push(reason),
                None => ready.push(job),
            }
        }
        let eligible = ready.iter().map(|job| job.target.clone()).collect();
        let mut started = Vec::new();
        let mut waiting = Vec::new();
        for job in ready {
            if let Some(wake) = pool.start(now, job)? {
                clock.insert(wake);
                started.push(job.target.clone());
            } else {
                waiting.push(job.target.clone());
            }
        }
        pending.retain(|job| !started.contains(&job.target));
        decisions.push(Decision {
            at_ms: now,
            eligible,
            blocked,
            started,
            waiting,
            occupants: pool.occupants(),
        });
    }
    let (peak, trace, runner) = pool.observations()?;
    let last = decisions.last().context("no job requests")?;
    ensure!(
        last.waiting.is_empty() && last.blocked.len() == pending.len(),
        "scheduler stopped with unaccounted requests"
    );
    let (decision, findings) = summarize(&input.jobs, &history.completed, &last.blocked)?;
    Ok(Report {
        decision,
        findings,
        capacity: input.capacity,
        peak,
        trace,
        runner,
        decisions,
        completed: history.completed,
        duplicates: history.duplicates,
    })
}

fn summarize(
    jobs: &[Job],
    completed: &[Completion],
    blocked: &[Blocked],
) -> Result<(Verdict, Vec<Finding>)> {
    let mut tasks = BTreeMap::<&str, u32>::new();
    for job in jobs {
        let n = tasks.entry(&job.target.task).or_default();
        *n = (*n).max(job.target.attempt);
    }
    let mut decision = Verdict::Clear;
    let mut findings = Vec::new();
    for (task, attempt) in tasks {
        let key = Attempt {
            task: task.into(),
            attempt,
        };
        let mut receipts: Vec<_> = completed
            .iter()
            .filter(|c| c.target.task == task)
            .map(|c| format!("receipt:{}", c.receipt))
            .collect();
        let (status, reason, next) = if let Some(done) = completed.iter().find(|c| c.target == key)
        {
            let (status, label, next) = match done.outcome {
                Outcome::Success => (Verdict::Clear, "succeeded", ""),
                Outcome::Failure => (Verdict::Block, "failed", "Review the failed local attempt."),
            };
            let reason = format!(
                "Attempt {attempt} {label} on slot {} after waiting {} ms. It ran from {} to {} UTC ms.",
                done.slot,
                done.started_ms - done.requested_ms,
                done.started_ms,
                done.finished_ms
            );
            (status, reason, next)
        } else {
            let hold = blocked
                .iter()
                .find(|b| b.target == key)
                .context("missing blocked attempt")?;
            let mut needs = Vec::new();
            if hold.awaiting_approval {
                needs.push("approval".to_string());
            }
            if let Some(prior) = &hold.awaiting_failure_of {
                needs.push(format!("failure of attempt {}", prior.attempt));
            }
            if !hold.awaiting_success_of.is_empty() {
                needs.push(format!(
                    "success of {}",
                    hold.awaiting_success_of.join(", ")
                ));
                receipts.extend(
                    hold.awaiting_success_of
                        .iter()
                        .map(|t| format!("prerequisite:{t}")),
                );
            }
            (
                Verdict::Hold,
                format!("Attempt {attempt} awaits {}.", needs.join(" and ")),
                "Check the pending approvals and prerequisite attempts.",
            )
        };
        if status == Verdict::Block || decision == Verdict::Clear {
            decision = status;
        }
        findings.push(Finding::new(
            format!("schedule-{task}"),
            task,
            "Local schedule",
            status,
            reason,
            receipts,
            next,
        ));
    }
    Ok((decision, findings))
}
