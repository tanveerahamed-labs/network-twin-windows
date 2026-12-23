//! Synthetic, finite workload replay for P44 R35. The checks are the population.
//! Traffic can influence optional rank only. A simulated pass never updates history.

use crate::{Assessment, Decision};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

mod examples;
mod replay;
#[cfg(test)]
mod tests;

pub use examples::{EXAMPLES, example};
use replay::{Job, MissReason, Status};

const MAX_CHECKS: usize = 128;
const MAX_CAPS: usize = 128;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub policy: Policy,
    pub checks: Vec<Check>,
    pub demand: Option<Demand>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub start: u32,
    pub ticks: u16,
    pub workers: u16,
    pub interactive_workers: u16,
    pub memory: u16,
    pub interactive_memory: u16,
    pub retry_gap: u16,
    pub age_after: u16,
    pub tenants: Vec<Cap>,
    pub sites: Vec<Cap>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cap {
    pub id: String,
    pub slots: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub id: String,
    pub tenant: String,
    pub site: String,
    pub service: String,
    pub band: Band,
    pub release: u32,
    pub deadline: Option<u32>,
    pub margin: u16,
    pub criticality: u8,
    pub uncovered: u16,
    pub memory: u16,
    pub last_verified: Option<u32>,
    pub missed: Vec<Miss>,
    pub attempts: Vec<Attempt>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Band {
    Mandatory,
    Interactive,
    Optional,
}

impl Band {
    fn label(self) -> &'static str {
        match self {
            Self::Mandatory => "Mandatory",
            Self::Interactive => "Interactive",
            Self::Optional => "Optional",
        }
    }

    fn loss(self) -> Decision {
        if self == Self::Optional {
            Decision::Hold
        } else {
            Decision::Block
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Miss {
    pub id: String,
    pub due: u32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attempt {
    pub duration: u16,
    pub outcome: Outcome,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    Fail,
    Unknown,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Demand {
    pub method: Method,
    pub probability_ppm: Option<u32>,
    pub point: Option<String>,
    pub from: u32,
    pub until: u32,
    pub drops: Option<u32>,
    pub censored: Option<bool>,
    pub counts: Vec<Count>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    Census,
    Sampled,
    Unsupported,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Count {
    pub tenant: String,
    pub site: String,
    pub service: String,
    pub observed: u32,
}

// Only the schema path and byte length may appear in an identifier refusal.
fn field_token(path: impl std::fmt::Display, value: &str) -> Result<()> {
    ensure!(
        (1..=48).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')),
        "{path} contains {} bytes. {}",
        value.len(),
        crate::guidance::NAME_RULE
    );
    Ok(())
}

fn validate_caps(group: &str, caps: &[Cap]) -> Result<()> {
    ensure!(caps.len() <= MAX_CAPS, "Too many capacity limits");
    let mut seen = BTreeSet::new();
    for (index, cap) in caps.iter().enumerate() {
        field_token(format_args!("/input/policy/{group}/{index}/id"), &cap.id)?;
        ensure!(cap.slots <= 64, "A capacity limit cannot exceed 64 workers");
        ensure!(
            seen.insert(&cap.id),
            "Duplicate capacity limit for {}",
            cap.id
        );
    }
    Ok(())
}

impl Check {
    fn validate(&self, start: u32, index: usize) -> Result<()> {
        for (name, value) in [
            ("id", &self.id),
            ("tenant", &self.tenant),
            ("site", &self.site),
            ("service", &self.service),
        ] {
            field_token(format_args!("/input/checks/{index}/{name}"), value)?;
        }
        ensure!(
            self.memory > 0,
            "Check {} requires positive memory",
            self.id
        );
        ensure!(
            self.band == Band::Mandatory || self.uncovered == 0,
            "Only mandatory checks have uncovered scope"
        );
        ensure!(
            self.last_verified.is_none_or(|t| t <= start),
            "Check {} has a future verification",
            self.id
        );
        ensure!(
            self.missed.len() <= 8 && self.attempts.len() <= 8,
            "Check {} exceeds the history or retry bound",
            self.id
        );
        let mut ids = BTreeSet::new();
        for (prior, miss) in self.missed.iter().enumerate() {
            field_token(
                format_args!("/input/checks/{index}/missed/{prior}/id"),
                &miss.id,
            )?;
            ensure!(ids.insert(&miss.id), "Duplicate prior miss for {}", self.id);
            ensure!(
                miss.due <= start,
                "Check {} has a future historical miss",
                self.id
            );
        }
        for (i, attempt) in self.attempts.iter().enumerate() {
            ensure!(
                attempt.duration > 0,
                "Check {} needs a positive duration",
                self.id
            );
            ensure!(
                attempt.outcome == Outcome::Fail || i + 1 == self.attempts.len(),
                "Only a failed attempt can precede a retry for {}",
                self.id
            );
        }
        Ok(())
    }
}

impl Demand {
    fn validate(&self, start: u32) -> Result<()> {
        ensure!(
            self.from < self.until && self.until <= start,
            "Demand must describe a nonempty bucket ending by the replay start"
        );
        if let Some(ppm) = self.probability_ppm {
            ensure!(
                (1..=1_000_000).contains(&ppm),
                "Invalid sampling probability"
            );
            ensure!(
                self.method != Method::Census || ppm == 1_000_000,
                "A census cannot have a fractional sampling probability"
            );
        }
        if let Some(point) = self.point.as_deref() {
            field_token("/input/demand/point", point)?;
        }
        ensure!(self.counts.len() <= 256, "Too many demand counts");
        let mut scopes = BTreeSet::new();
        for (index, count) in self.counts.iter().enumerate() {
            for (name, value) in [
                ("tenant", &count.tenant),
                ("site", &count.site),
                ("service", &count.service),
            ] {
                field_token(format_args!("/input/demand/counts/{index}/{name}"), value)?;
            }
            ensure!(
                scopes.insert((&count.tenant, &count.site, &count.service)),
                "Duplicate scoped demand count"
            );
        }
        Ok(())
    }

    fn usable(&self) -> bool {
        self.method != Method::Unsupported
            && self.probability_ppm.is_some()
            && self.point.is_some()
            && self.drops == Some(0)
            && self.censored == Some(false)
    }

    fn observed(&self, check: &Check) -> Option<u32> {
        self.counts
            .iter()
            .find(|count| {
                count.tenant == check.tenant
                    && count.site == check.site
                    && count.service == check.service
            })
            .map(|c| c.observed)
    }
}

impl Input {
    fn validate(&self) -> Result<u32> {
        let p = &self.policy;
        ensure!((1..=256).contains(&p.ticks), "Replay needs 1 to 256 ticks");
        let end = p
            .start
            .checked_add(u32::from(p.ticks))
            .ok_or_else(|| anyhow::anyhow!("Replay end exceeds the time axis"))?;
        ensure!(
            (1..=64).contains(&p.workers) && (1..=p.workers).contains(&p.interactive_workers),
            "Reserve at least one interactive worker within a pool of 1 to 64"
        );
        ensure!(
            (1..=p.memory).contains(&p.interactive_memory),
            "Reserve positive interactive memory within the host budget"
        );
        ensure!(p.age_after > 0, "Optional ageing needs a positive interval");
        validate_caps("tenants", &p.tenants)?;
        validate_caps("sites", &p.sites)?;
        ensure!(self.checks.len() <= MAX_CHECKS, "Too many checks");
        let mut ids = BTreeSet::new();
        for (index, check) in self.checks.iter().enumerate() {
            check.validate(p.start, index)?;
            ensure!(ids.insert(&check.id), "Duplicate check {}", check.id);
        }
        if let Some(bucket) = &self.demand {
            bucket.validate(p.start)?;
        }
        Ok(end)
    }
}

fn known(value: Option<impl ToString>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |v| v.to_string())
}

fn report_demand(input: &Input, report: &mut Assessment) {
    let optional = input
        .checks
        .iter()
        .any(|check| check.band == Band::Optional);
    let Some(d) = input.demand.as_ref() else {
        report.finding("demand", if optional { Decision::Hold } else { Decision::Clear },
            "No demand bucket supplied",
            "No measured priority was applied. Mandatory and interactive checks retain their declared priority.",
            vec!["/input".into()]);
        return;
    };
    let method = match d.method {
        Method::Sampled => "Sampled",
        Method::Census => "Census",
        Method::Unsupported => "Unsupported",
    };
    let use_note = if d.usable() {
        "Only positive counts can raise optional priority. An omitted service has no observed count."
    } else {
        "Quality is incomplete or impaired. Counts are visible but do not affect priority."
    };
    report.finding("demand", if d.usable() { Decision::Clear } else { Decision::Hold },
        format!("{method} demand at {}", d.point.as_deref().unwrap_or("an unknown capture point")),
        format!("Bucket [{}, {}) contains {} scoped counts. Probability {} ppm. Drops {}. Censored {}. {use_note} No extrapolation or inference of absence.",
            d.from, d.until, d.counts.len(), known(d.probability_ppm), known(d.drops), known(d.censored)),
        vec!["/input/demand".into()]);
}

fn report_history(job: &Job<'_>, report: &mut Assessment) {
    let c = job.check;
    if c.missed.is_empty() {
        return;
    }
    let mut history: Vec<_> = c.missed.iter().collect();
    history.sort_unstable_by_key(|&m| (m.due, &m.id));
    let prior = history
        .iter()
        .map(|m| format!("{} due {}", m.id, m.due))
        .collect::<Vec<_>>()
        .join(", ");
    report.finding(format!("history-{}", c.id), c.band.loss(),
        format!("Earlier misses for {} at {}/{}", c.service, c.tenant, c.site),
        format!("{} check {} retains its missed history. {prior}. Original last verification {}. A replay cannot clear that history.",
            c.band.label(), c.id, known(c.last_verified)),
        vec![format!("/input/checks/{}", job.index)]);
}

fn intervals(job: &Job<'_>) -> String {
    if job.runs.is_empty() {
        return "No attempt was replayed.".into();
    }
    job.runs
        .iter()
        .enumerate()
        .map(|(i, run)| {
            let outcome = match run.outcome {
                Outcome::Pass => "pass",
                Outcome::Fail => "fail",
                Outcome::Unknown => "unknown outcome",
            };
            format!(
                "Attempt {} [{}, {}) in the {} band gave {outcome}.",
                i + 1,
                run.start,
                run.end,
                run.priority
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn report_check(job: &Job<'_>, status: Status, input: &Input, report: &mut Assessment) {
    let c = job.check;
    let gaps = job.gaps();
    let (verdict, mut decision) = match status {
        Status::Covered => ("passed in replay", Decision::Clear),
        Status::Missed(reason) => {
            let title = match reason {
                MissReason::Timing { .. } => {
                    "cannot meet its safe deadline even with immediate capacity"
                }
                MissReason::FixedLimit => {
                    "was excluded by fixed limits and cannot meet its safe deadline"
                }
                MissReason::Contention => "was displaced and cannot meet its safe deadline",
                MissReason::Unattributed => "cannot meet its safe deadline",
            };
            (title, c.band.loss())
        }
        Status::Failed => ("exhausted its attempts", c.band.loss()),
        Status::Unknown => ("has unresolved evidence", Decision::Hold),
        Status::Horizon => ("extends beyond the replay", Decision::Hold),
    };
    let mut witnesses = vec![
        format!("/input/checks/{}", job.index),
        "/input/policy".into(),
        if input.demand.is_some() {
            "/input/demand".into()
        } else {
            "/input".into()
        },
    ];
    let signal = job.observed.map_or_else(
        || "no observed count".to_owned(),
        |n| format!("{n} observed"),
    );
    let safe = if c.deadline.is_some_and(|d| d < u32::from(c.margin)) {
        "before tick zero".to_owned()
    } else {
        known(job.safe)
    };
    let mut detail = format!(
        "{} check {} for {}/{} released at {}. Deadline {} with margin {} gives safe finish {}. Criticality {} and uncovered scope {}. Original last verification {}. Demand has {signal}. {}",
        c.band.label(),
        c.id,
        c.tenant,
        c.site,
        c.release,
        known(c.deadline),
        c.margin,
        safe,
        c.criticality,
        c.uncovered,
        known(c.last_verified),
        intervals(job)
    );
    if c.attempts.is_empty() && job.safe.is_some() {
        detail.push_str(&format!(" Any attempt would need at least one tick starting no earlier than {}. Even this minimum cannot finish before tick {}. This timing bound reserves no capacity.",
            job.earliest(), job.earliest_finish()));
    } else if (matches!(status, Status::Missed(_) | Status::Horizon)
        || (status == Status::Unknown && !job.denials.is_empty()))
        && let Some(next) = c.attempts.get(job.runs.len())
    {
        detail.push_str(&format!(" The next attempt needs {} ticks starting no earlier than {}. The remaining sequence cannot finish before tick {}.",
            next.duration, job.earliest(), job.earliest_finish()));
    }
    if let Status::Missed(MissReason::Timing { earliest }) = status {
        let start = input.policy.start.max(c.release);
        detail.push_str(&format!(" Even with immediate capacity from tick {start}, timing alone rules out a finish before tick {earliest}."));
        if c.attempts.len() > 1 {
            let gap = input.policy.retry_gap;
            let unit = if gap == 1 { "tick" } else { "ticks" };
            detail.push_str(&format!(" This bound includes all {} attempt durations and the retry gap of {gap} {unit} between attempts.", c.attempts.len()));
        }
    }
    if let Some(reservation) = &job.reservation {
        detail.push_str(&format!(" Capacity held in [{}, {}) for a possible attempt ending at {} beyond the replay. This reservation earns no attempt or coverage credit.",
            reservation.start, reservation.end, reservation.required_finish));
    }
    if !job.denials.is_empty() {
        let limits = job
            .denials
            .iter()
            .map(|(resource, t)| format!("{resource} at {t}"))
            .collect::<Vec<_>>()
            .join(", ");
        detail.push_str(&format!(" Replay limits included {limits}."));
    }
    if job.competing_gap {
        detail.push_str(" A competing interval depends on missing capacity evidence. No uncertain start counts as an attempt or a reservation.");
    }
    if !job.denials.is_empty() || job.competing_gap {
        witnesses.push("/input/checks".into());
    }
    if !job.exclusions.is_empty() {
        detail.push_str(&format!(
            " Fixed limits exclude this check throughout the replay window in the {}.",
            job.exclusions.join(", ")
        ));
    }
    if !gaps.is_empty() {
        detail.push_str(&format!(" Missing evidence includes {}.", gaps.join(", ")));
        decision = decision.max(Decision::Hold);
    }
    report.finding(
        format!("check-{}", c.id),
        decision,
        format!("{} at {}/{} {verdict}", c.service, c.tenant, c.site),
        detail,
        witnesses,
    );
}

pub fn evaluate(input: &Input) -> Result<Assessment> {
    let end = input.validate()?;
    let jobs = replay::simulate(input, end);
    let p = &input.policy;
    let mut report = Assessment::new(
        Decision::Clear,
        "Does the evidence support complete coverage of the declared checks?",
        "",
        "",
    );
    if jobs.is_empty() {
        report.finding(
            "population",
            Decision::Hold,
            "No checks were declared",
            "Traffic counts alone cannot establish a service population.",
            vec!["/input/checks".into()],
        );
    }
    report_demand(input, &mut report);
    let mut covered = [0usize; 3];
    let mut total = [0usize; 3];
    let (mut missed, mut timing, mut excluded, mut displaced) = (0usize, 0usize, 0usize, 0usize);
    let (mut failed, mut unresolved) = (0usize, 0usize);
    let (mut attempts, mut retries, mut prior) = (0usize, 0usize, 0usize);
    for job in &jobs {
        let group = match job.check.band {
            Band::Mandatory => 0,
            Band::Interactive => 1,
            Band::Optional => 2,
        };
        total[group] += 1;
        let status = job.status(end);
        match status {
            Status::Covered => covered[group] += 1,
            Status::Missed(reason) => {
                missed += 1;
                match reason {
                    MissReason::Timing { .. } => timing += 1,
                    MissReason::FixedLimit => excluded += 1,
                    MissReason::Contention => displaced += 1,
                    MissReason::Unattributed => {}
                }
            }
            Status::Failed => failed += 1,
            Status::Unknown | Status::Horizon => unresolved += 1,
        }
        attempts += job.runs.len();
        retries += job.runs.len().saturating_sub(1);
        prior += job.check.missed.len();
        report_check(job, status, input, &mut report);
        report_history(job, &mut report);
    }
    report.decision = report
        .findings
        .iter()
        .map(|f| f.decision)
        .max()
        .unwrap_or(Decision::Hold);
    let coverage = |band: usize| {
        if total[band] == 0 {
            "none declared".to_owned()
        } else {
            format!("{} of {} covered", covered[band], total[band])
        }
    };
    report.summary = format!(
        "Mandatory · {}. Interactive · {}. Optional · {}. Current deadline misses total {missed} ({timing} from timing alone, {excluded} from fixed limits, {displaced} displaced by confirmed bookings). Replay totals include {failed} failed and {unresolved} unresolved. Earlier missed checks total {prior}. Sampled demand can affect priority but cannot verify a check.",
        coverage(0),
        coverage(1),
        coverage(2)
    );
    report.next = match report.decision {
        Decision::Clear => "Compare another synthetic workload to test the limits. Replay cannot establish live verification or optimality.",
        Decision::Hold => "Review missing evidence, optional losses and the replay horizon. Compare a revised offline case. Replay cannot establish live verification or optimality.",
        Decision::Block => "Inspect each protected loss and its original verification time before comparing another offline case. A new replay cannot repair past misses or establish live verification or optimality.",
    }.into();
    for (i, name) in [
        "Mandatory covered",
        "Interactive covered",
        "Optional covered",
    ]
    .iter()
    .enumerate()
    {
        report.metric(*name, format!("{} of {}", covered[i], total[i]));
    }
    report.metric("Missed deadlines", missed);
    report.metric("Misses from timing", timing);
    report.metric("Misses from fixed limits", excluded);
    report.metric("Displaced checks", displaced);
    report.metric("Failed checks", failed);
    report.metric("Unresolved checks", unresolved);
    report.metric("Earlier missed checks", prior);
    report.metric("Attempts replayed", attempts);
    report.metric("Retries replayed", retries);
    report.metric(
        "Reservations at replay end",
        jobs.iter().filter(|j| j.reservation.is_some()).count(),
    );
    report.metric("Replay interval", format!("[{}, {end})", p.start));
    report.metric(
        "Interactive workers reserved",
        format!("{} of {}", p.interactive_workers, p.workers),
    );
    report.metric(
        "Interactive memory reserved",
        format!("{} of {}", p.interactive_memory, p.memory),
    );
    Ok(report)
}
