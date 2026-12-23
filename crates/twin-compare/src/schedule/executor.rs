//! A bounded local executor. Each reservation owns one live digest operation
//! from dispatch to its timer callback. Input redeliveries have no access to
//! the pool. The probe reconstructs ownership independently from transitions.
use super::*;
use anyhow::{Context, ensure};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct RunnerLog {
    live: BTreeSet<Attempt>,
    events: Vec<Transition>,
}

struct Work<'a> {
    job: &'a Job,
    started: u64,
    wake: u64,
    digest: Sha256,
}

impl Work<'_> {
    fn begin(&mut self, slot: usize, log: &mut RunnerLog) -> Result<()> {
        ensure!(
            log.live.insert(self.job.target.clone()),
            "job entered twice"
        );
        log.events.push(Transition {
            at_ms: self.started,
            slot,
            target: self.job.target.clone(),
            action: Action::Start,
            occupied: log.live.len(),
        });
        self.digest.update(b"local-schedule/1\0");
        self.digest.update(serde_json::to_vec(&(
            &self.job.target,
            self.job.requested_ms,
            self.started,
            self.job.duration_ms,
        ))?);
        Ok(())
    }

    fn finish(mut self, slot: usize, now: u64, log: &mut RunnerLog) -> Result<Completion> {
        ensure!(now == self.wake, "wrong timer for local job");
        self.digest.update(serde_json::to_vec(&(
            &self.job.receipt,
            self.job.outcome,
            now,
        ))?);
        let digest = hex::encode(self.digest.finalize());
        ensure!(
            log.live.remove(&self.job.target),
            "job exited without entry"
        );
        log.events.push(Transition {
            at_ms: now,
            slot,
            target: self.job.target.clone(),
            action: Action::Release,
            occupied: log.live.len(),
        });
        Ok(Completion {
            target: self.job.target.clone(),
            receipt: self.job.receipt.clone(),
            outcome: self.job.outcome,
            slot,
            requested_ms: self.job.requested_ms,
            started_ms: self.started,
            finished_ms: now,
            digest,
        })
    }
}

struct Probe<F> {
    owners: BTreeMap<usize, Attempt>,
    peak: usize,
    trace: Vec<Transition>,
    observe: F,
}

impl<F: FnMut(&Transition)> Probe<F> {
    fn record(&mut self, event: Transition) -> Result<()> {
        match event.action {
            Action::Start => {
                ensure!(
                    !self.owners.values().any(|owner| owner == &event.target),
                    "attempt already running"
                );
                ensure!(
                    self.owners
                        .insert(event.slot, event.target.clone())
                        .is_none(),
                    "slot already occupied"
                );
            }
            Action::Release => {
                ensure!(
                    self.owners.remove(&event.slot).as_ref() == Some(&event.target),
                    "wrong attempt released"
                );
            }
        }
        ensure!(
            self.owners.len() == event.occupied,
            "observed occupancy mismatch"
        );
        self.peak = self.peak.max(self.owners.len());
        (self.observe)(&event);
        self.trace.push(event);
        Ok(())
    }
}

pub(super) struct Pool<'a, F> {
    slots: Vec<Option<Work<'a>>>,
    probe: Probe<F>,
    runner: RunnerLog,
}

impl<'a, F: FnMut(&Transition)> Pool<'a, F> {
    pub(super) fn new(capacity: usize, observe: F) -> Self {
        Self {
            slots: (0..capacity).map(|_| None).collect(),
            runner: RunnerLog::default(),
            probe: Probe {
                owners: BTreeMap::new(),
                peak: 0,
                trace: Vec::new(),
                observe,
            },
        }
    }

    fn signal(&mut self, at_ms: u64, slot: usize, target: &Attempt, action: Action) -> Result<()> {
        self.probe.record(Transition {
            at_ms,
            slot,
            target: target.clone(),
            action,
            occupied: self.slots.iter().flatten().count(),
        })
    }

    pub(super) fn start(&mut self, now: u64, job: &'a Job) -> Result<Option<u64>> {
        let Some(slot) = self.slots.iter().position(Option::is_none) else {
            return Ok(None);
        };
        let wake = validate::finish_at(now, job.duration_ms)?;
        self.slots[slot] = Some(Work {
            job,
            started: now,
            wake,
            digest: Sha256::new(),
        });
        self.signal(now, slot, &job.target, Action::Start)?;
        self.slots[slot]
            .as_mut()
            .context("missing local job")?
            .begin(slot, &mut self.runner)?;
        Ok(Some(wake))
    }

    pub(super) fn retire(&mut self, now: u64) -> Result<Vec<Completion>> {
        let mut done = Vec::new();
        for slot in 0..self.slots.len() {
            if let Some(work) = self.slots[slot].take_if(|work| work.wake == now) {
                let result = work.finish(slot, now, &mut self.runner)?;
                self.signal(now, slot, &result.target, Action::Release)?;
                done.push(result);
            }
        }
        Ok(done)
    }

    pub(super) fn occupants(&self) -> Vec<Occupant> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(slot, work)| {
                work.as_ref().map(|w| Occupant {
                    slot,
                    target: w.job.target.clone(),
                })
            })
            .collect()
    }

    pub(super) fn observations(self) -> Result<(usize, Vec<Transition>, Vec<Transition>)> {
        ensure!(
            self.probe.owners.is_empty() && self.slots.iter().all(Option::is_none),
            "live jobs remain after clock stopped"
        );
        ensure!(
            self.runner.live.is_empty() && self.runner.events == self.probe.trace,
            "local runner and allocator transitions disagree"
        );
        Ok((self.probe.peak, self.probe.trace, self.runner.events))
    }
}
