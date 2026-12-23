//! Exclusive worker and memory pools, shared tenant and site caps. Replay all
//! protected intervals before fitting optional intervals around them.

use super::{Attempt, Band, Cap, Check, Demand, Input, MAX_CHECKS, Outcome, Policy};
use std::cmp::Reverse;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MissReason {
    Timing { earliest: u64 },
    FixedLimit,
    Contention,
    Unattributed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Status {
    Covered,
    Missed(MissReason),
    Failed,
    Unknown,
    Horizon,
}

#[derive(Clone, Copy)]
enum Candidate {
    MinimumOnly,
    Attempts(u8),
}

#[derive(Clone, Copy, Debug, Default)]
struct Pool {
    workers: u16,
    // The sum of *possible* users may exceed the physical budget.
    memory: u32,
}

impl Policy {
    fn pool(&self, band: Band) -> Pool {
        if band == Band::Interactive {
            Pool {
                workers: self.interactive_workers,
                memory: u32::from(self.interactive_memory),
            }
        } else {
            Pool {
                workers: self.workers - self.interactive_workers,
                memory: u32::from(self.memory - self.interactive_memory),
            }
        }
    }
}

#[derive(Clone)]
struct Load {
    pools: [Pool; 2],
    tenants: [u16; MAX_CHECKS],
    sites: [u16; MAX_CHECKS],
}

impl Load {
    fn empty() -> Self {
        Self {
            pools: [Pool::default(); 2],
            tenants: [0; MAX_CHECKS],
            sites: [0; MAX_CHECKS],
        }
    }

    fn charge(&mut self, job: &Job<'_>) {
        let pool = &mut self.pools[job.lane()];
        pool.workers += 1;
        pool.memory += u32::from(job.check.memory);
        self.tenants[job.tenant.index] += 1;
        self.sites[job.site.index] += 1;
    }

    fn limits(&self, job: &Job<'_>, already_counted: bool) -> [(&'static str, bool); 4] {
        // A job cannot overlap itself across alternative starts. For an
        // absent cap, zero would refuse every start. Among positive values
        // one is the smallest that could admit the job.
        let own = u16::from(already_counted);
        let pool = self.pools[job.lane()];
        [
            ("worker pool", pool.workers - own >= job.budget.workers),
            (
                "memory pool",
                pool.memory + u32::from(1 - own) * u32::from(job.check.memory) > job.budget.memory,
            ),
            (
                "tenant cap",
                self.tenants[job.tenant.index] - own >= job.tenant.slots.unwrap_or(1),
            ),
            (
                "site cap",
                self.sites[job.site.index] - own >= job.site.slots.unwrap_or(1),
            ),
        ]
    }
}

#[derive(Clone)]
struct Slot {
    booked: Load,
    possible: Load,
    // One bit per input check, bounded by MAX_CHECKS. Several possible
    // starts of the same job contribute at most one user at any tick.
    tentative: u128,
}

impl Slot {
    fn empty() -> Self {
        Self {
            booked: Load::empty(),
            possible: Load::empty(),
            tentative: 0,
        }
    }

    fn may_conflict(&self, job: &Job<'_>) -> bool {
        self.tentative != 0
            && self
                .possible
                .limits(job, self.tentative & job.bit() != 0)
                .iter()
                .any(|(_, full)| *full)
    }

    fn mark_possible(&mut self, job: &Job<'_>) {
        if self.tentative & job.bit() == 0 {
            self.tentative |= job.bit();
            self.possible.charge(job);
        }
    }
}

#[derive(Clone, Copy)]
struct Quota {
    index: usize,
    slots: Option<u16>,
}

fn quota(caps: &[Cap], checks: &[Check], index: usize, key: fn(&Check) -> &str) -> Quota {
    // Index by first user so identical unlisted names share a counter too.
    let id = key(&checks[index]);
    Quota {
        index: checks[..index]
            .iter()
            .position(|c| key(c) == id)
            .unwrap_or(index),
        slots: caps.iter().find(|cap| cap.id == id).map(|cap| cap.slots),
    }
}

#[derive(Debug)]
pub(super) struct Run {
    pub start: u32,
    pub end: u32,
    pub outcome: Outcome,
    pub priority: &'static str,
}

// This holds capacity only inside the replay. No outcome or attempt credit is
// assigned when the full interval cannot be checked inside the window.
pub(super) struct Reservation {
    pub start: u32,
    pub end: u32,
    pub required_finish: u32,
}

pub(super) struct Job<'a> {
    pub index: usize,
    pub check: &'a Check,
    pub observed: Option<u32>,
    pub safe: Option<u32>,
    pub runs: Vec<Run>,
    pub reservation: Option<Reservation>,
    pub denials: BTreeMap<&'static str, u32>,
    pub exclusions: Vec<&'static str>,
    tenant: Quota,
    site: Quota,
    budget: Pool,
    boosted: bool,
    replay_start: u32,
    retry_gap: u16,
    // A retry may become eligible beyond u32::MAX. Never wrap it back into view.
    ready_at: u64,
    // After the first uncertain admission, each tick has at most eight
    // possible next attempt indices. None of them earns replay credit.
    paths: Option<Vec<u8>>,
    pub competing_gap: bool,
    finish_floor: u64,
}

impl<'a> Job<'a> {
    fn new(index: usize, check: &'a Check, input: &Input, end: u32) -> Self {
        let bucket = input.demand.as_ref();
        let observed = bucket.and_then(|d| d.observed(check));
        let tenant = quota(&input.policy.tenants, &input.checks, index, |c| &c.tenant);
        let site = quota(&input.policy.sites, &input.checks, index, |c| &c.site);
        let budget = input.policy.pool(check.band);
        let mut exclusions = Vec::new();
        if budget.workers == 0 {
            exclusions.push("worker pool");
        }
        if budget.memory < u32::from(check.memory) {
            exclusions.push("memory pool");
        }
        if tenant.slots == Some(0) {
            exclusions.push("tenant cap");
        }
        if site.slots == Some(0) {
            exclusions.push("site cap");
        }
        // Fixed exclusions apply for the entire observed window. They do not
        // justify assuming the same resource limits beyond the replay.
        let earliest = if exclusions.is_empty() {
            input.policy.start
        } else {
            end
        };
        Self {
            index,
            check,
            observed,
            safe: check
                .deadline
                .map(|d| d.saturating_sub(u32::from(check.margin))),
            runs: Vec::new(),
            reservation: None,
            denials: BTreeMap::new(),
            exclusions,
            tenant,
            site,
            budget,
            boosted: check.band == Band::Optional
                && bucket.is_some_and(Demand::usable)
                && observed.is_some_and(|count| count > 0),
            replay_start: input.policy.start,
            retry_gap: input.policy.retry_gap,
            ready_at: u64::from(check.release.max(earliest)),
            paths: None,
            competing_gap: false,
            finish_floor: 0,
        }
    }

    fn lane(&self) -> usize {
        usize::from(self.check.band == Band::Interactive)
    }

    fn bit(&self) -> u128 {
        1u128 << self.index
    }

    fn missing_cap(&self) -> bool {
        self.tenant.slots.is_none() || self.site.slots.is_none()
    }

    pub fn gaps(&self) -> Vec<&'static str> {
        let mut gaps = Vec::new();
        if self.tenant.slots.is_none() {
            gaps.push("tenant cap");
        }
        if self.site.slots.is_none() {
            gaps.push("site cap");
        }
        if self.safe.is_none() {
            gaps.push("deadline");
        }
        if self.check.attempts.is_empty() {
            gaps.push("attempts");
        }
        if self.check.last_verified.is_none() {
            gaps.push("last verification");
        }
        if self.check.band == Band::Optional && self.observed.is_none() {
            gaps.push("optional demand count");
        }
        gaps
    }

    fn next_attempt(&self) -> Option<Attempt> {
        self.check.attempts.get(self.runs.len()).copied()
    }

    // Every nonterminal supplied attempt is a known failure. The remaining
    // durations and intervening backoffs form a lower bound, never a result.
    fn remaining_ticks(&self, index: usize) -> u64 {
        let pending = &self.check.attempts[index..];
        if pending.is_empty() {
            return 1;
        }
        pending.iter().map(|a| u64::from(a.duration)).sum::<u64>()
            + (pending.len() - 1) as u64 * u64::from(self.retry_gap)
    }

    pub fn earliest_finish(&self) -> u64 {
        self.finish_floor
            .max(self.ready_at + self.remaining_ticks(self.runs.len()))
    }

    fn deadline_miss(&self, safe: u32) -> Status {
        // Compare the full sequence with an unconstrained replay, including
        // any failures already observed. A denial can coexist with a deadline
        // that was impossible even before the first scheduling decision.
        let earliest =
            u64::from(self.replay_start.max(self.check.release)) + self.remaining_ticks(0);
        let reason = if earliest > u64::from(safe) {
            MissReason::Timing { earliest }
        } else if !self.exclusions.is_empty() {
            MissReason::FixedLimit
        } else if !self.denials.is_empty() {
            MissReason::Contention
        } else {
            // A miss alone supplies no evidence of competing bookings.
            MissReason::Unattributed
        };
        Status::Missed(reason)
    }

    pub fn status(&self, end: u32) -> Status {
        match self.runs.last().map(|r| r.outcome) {
            Some(Outcome::Pass) => return Status::Covered,
            Some(Outcome::Unknown) => return Status::Unknown,
            Some(Outcome::Fail) if self.next_attempt().is_none() => return Status::Failed,
            _ => {}
        }
        let Some(safe) = self.safe else {
            return Status::Unknown;
        };
        // Releases, backoffs, fixed limits and proved contention can exhaust
        // all safe starts even when the deadline lies beyond the horizon.
        if self.earliest_finish() > u64::from(safe) {
            return self.deadline_miss(safe);
        }
        if self.missing_cap() || self.paths.is_some() || self.next_attempt().is_none() {
            return Status::Unknown;
        }
        if safe > end {
            Status::Horizon
        } else {
            self.deadline_miss(safe)
        }
    }

    pub fn earliest(&self) -> u64 {
        self.ready_at
    }

    fn eligible(&self, index: usize, now: u32, end: u32) -> bool {
        let (Some(safe), Some(attempt)) = (self.safe, self.check.attempts.get(index)) else {
            return false;
        };
        if u32::from(attempt.duration) > safe.saturating_sub(now) {
            return false;
        }
        if u32::from(attempt.duration) <= end - now {
            return true;
        }
        // A crossing attempt cannot earn credit. Protect its in-window demand
        // before any optional work. Optional demand itself can defer when its
        // whole sequence still has a legal start at the horizon.
        let remaining = self.remaining_ticks(index);
        u64::from(now) + remaining <= u64::from(safe)
            && (self.check.band != Band::Optional || u64::from(end) + remaining > u64::from(safe))
    }

    fn candidate(&self, now: u32, p: &Policy, end: u32) -> Option<Candidate> {
        if self.check.attempts.is_empty() {
            // Recheck only after a definite denial. Once a start is open at
            // this priority, a later booking cannot erase that opportunity.
            return (self.ready_at == u64::from(now) && self.safe.is_some_and(|safe| now < safe))
                .then_some(Candidate::MinimumOnly);
        }
        if let Some(paths) = &self.paths {
            let mask = paths[(now - p.start) as usize];
            return (mask != 0).then_some(Candidate::Attempts(mask));
        }
        if self.reservation.is_some()
            || !self.exclusions.is_empty()
            || self.ready_at > u64::from(now)
            || !self.eligible(self.runs.len(), now, end)
        {
            return None;
        }
        Some(Candidate::Attempts(1 << self.runs.len()))
    }

    fn probe_minimum(&mut self, now: u32, slot: &Slot) {
        // Positive durations require at least one tick. Inspect only the
        // confirmed load here. No supplied attempt means no possible booking.
        if self
            .conflict(now, std::slice::from_ref(slot), true)
            .is_some()
        {
            self.ready_at = u64::from(now) + 1;
        }
    }

    fn band(&self, now: u32, p: &Policy) -> (u8, &'static str) {
        if self.check.band != Band::Optional {
            (0, "protected")
        } else if now.saturating_sub(self.check.release) >= u32::from(p.age_after) {
            (1, "aged")
        } else if self.boosted {
            (2, "measured")
        } else {
            (3, "ordinary")
        }
    }

    fn conflict(&mut self, now: u32, window: &[Slot], record: bool) -> Option<u32> {
        for (delta, slot) in window.iter().enumerate() {
            let tick = now + delta as u32;
            let mut denied = false;
            for (resource, full) in slot.booked.limits(self, false) {
                if full {
                    if !record {
                        return Some(tick);
                    }
                    self.denials
                        .entry(resource)
                        .and_modify(|t| *t = (*t).min(tick))
                        .or_insert(tick);
                    denied = true;
                }
            }
            if denied {
                return Some(tick);
            }
        }
        None
    }

    fn reserve(&mut self, index: usize, now: u32, p: &Policy, slots: &mut [Slot]) {
        let end = p.start + u32::from(p.ticks);
        if self.paths.is_some() && !self.eligible(index, now, end) {
            return;
        }
        let attempt = self.check.attempts[index];
        let offset = (now - p.start) as usize;
        let finish_offset = offset + usize::from(attempt.duration);
        let limit = finish_offset.min(slots.len());
        let window = &mut slots[offset..limit];
        if let Some(tick) = self.conflict(now, window, self.paths.is_none()) {
            // Every start through this tick would include the same conflict.
            if let Some(paths) = &mut self.paths {
                if tick + 1 < end {
                    paths[(tick + 1 - p.start) as usize] |= 1 << index;
                }
            } else {
                self.ready_at = u64::from(tick) + 1;
            }
            return;
        }
        let contested = window.iter().any(|slot| slot.may_conflict(self));
        if self.paths.is_some() || self.missing_cap() || contested {
            // A missing quota never authorizes a booking. Carry forward the
            // possible effects of admission and, if another check could deny
            // this start, of waiting. A zero quota cannot turn positive later.
            self.competing_gap |= contested;
            let paths = self
                .paths
                .get_or_insert_with(|| vec![0; usize::from(p.ticks)]);
            if contested && offset + 1 < paths.len() {
                paths[offset + 1] |= 1 << index;
            }
            let retry = finish_offset + usize::from(self.retry_gap);
            if index + 1 < self.check.attempts.len() && retry < paths.len() {
                paths[retry] |= 1 << (index + 1);
            }
            for slot in window {
                slot.mark_possible(self);
            }
            return;
        }
        for slot in window {
            slot.booked.charge(self);
            slot.possible.charge(self);
        }
        let finish = now + u32::from(attempt.duration);
        if finish_offset > usize::from(p.ticks) {
            self.reservation = Some(Reservation {
                start: now,
                end,
                required_finish: finish,
            });
            return;
        }
        self.runs.push(Run {
            start: now,
            end: finish,
            outcome: attempt.outcome,
            priority: self.band(now, p).1,
        });
        self.ready_at = u64::from(finish) + u64::from(p.retry_gap);
    }

    // Find an optimistic finish using only definite bookings. Greedily taking
    // the first open interval can only make the following retry ready earlier.
    // No capacity or outcome is assumed outside the observed prefix.
    fn refine_bound(&mut self, p: &Policy, slots: &[Slot]) {
        if self.reservation.is_some()
            || self.next_attempt().is_none()
            || (self.paths.is_none() && self.denials.is_empty())
        {
            return;
        }
        let mut cursor = self.ready_at;
        let end = u64::from(p.start) + u64::from(p.ticks);
        for index in self.runs.len()..self.check.attempts.len() {
            let duration = self.check.attempts[index].duration;
            if index != self.runs.len() {
                cursor += u64::from(self.retry_gap);
            }
            while cursor < end {
                let offset = (cursor - u64::from(p.start)) as usize;
                let limit = (offset + usize::from(duration)).min(slots.len());
                let Some(tick) = self.conflict(cursor as u32, &slots[offset..limit], true) else {
                    break;
                };
                cursor = u64::from(tick) + 1;
            }
            if index == self.runs.len() {
                self.ready_at = cursor;
            }
            cursor += u64::from(duration);
        }
        self.finish_floor = cursor;
    }
}

pub(super) fn simulate(input: &Input, end: u32) -> Vec<Job<'_>> {
    let p = &input.policy;
    let mut jobs: Vec<_> = input
        .checks
        .iter()
        .enumerate()
        .map(|(index, check)| Job::new(index, check, input, end))
        .collect();
    jobs.sort_unstable_by(|a, b| a.check.id.cmp(&b.check.id));
    let mut slots = vec![Slot::empty(); usize::from(p.ticks)];
    let mut ready = Vec::with_capacity(jobs.len());
    for optional in [false, true] {
        for now in p.start..end {
            ready.clear();
            for (index, job) in jobs.iter().enumerate() {
                if (job.check.band == Band::Optional) == optional
                    && let Some(candidate) = job.candidate(now, p, end)
                {
                    ready.push((index, candidate));
                }
            }
            ready.sort_unstable_by_key(|&(i, _)| {
                let job = &jobs[i];
                // Earlier release means older work at a common decision tick.
                (
                    job.band(now, p).0,
                    job.safe,
                    Reverse(job.check.criticality),
                    Reverse(job.check.uncovered),
                    job.check.release,
                    job.check.id.as_str(),
                )
            });
            for &(index, candidate) in &ready {
                let Candidate::Attempts(mut mask) = candidate else {
                    jobs[index].probe_minimum(now, &slots[(now - p.start) as usize]);
                    continue;
                };
                while mask != 0 {
                    let attempt = mask.trailing_zeros() as usize;
                    mask &= mask - 1;
                    jobs[index].reserve(attempt, now, p, &mut slots);
                }
            }
        }
        // Optional work must never supply a reason to block protected work.
        for job in &mut jobs {
            if (job.check.band == Band::Optional) == optional {
                job.refine_bound(p, &slots);
            }
        }
    }
    jobs
}
