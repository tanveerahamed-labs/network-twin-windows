//! Offline review of explicitly scoped, synthetic attempt records.
//! Packet notes are metadata. They are never converted into stage outcomes.

use crate::{Assessment, Decision};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

mod examples;
pub use examples::{EXAMPLES, example};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub attempts: Vec<Attempt>,
    pub observations: Vec<Observation>,
    pub packets: Vec<Packet>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub realm: String,
    pub subject: String,
    pub service: String,
    pub vantage: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attempt {
    pub id: String,
    pub kind: Kind,
    pub access: Access,
    pub scope: Scope,
    pub from_us: u64,
    pub until_us: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub id: String,
    pub attempt: String,
    pub scope: Option<Scope>,
    pub stage: Stage,
    pub outcome: Outcome,
    pub observer: Option<String>,
    pub resource: Option<String>,
    pub from_us: Option<u64>,
    pub until_us: Option<u64>,
    pub sent: Option<u32>,
    pub lost: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Packet {
    pub id: String,
    pub attempt: String,
    pub scope: Option<Scope>,
    pub observer: Option<String>,
    pub interface: Option<String>,
    pub format: PacketFormat,
    pub offset: Option<u64>,
    pub at_us: Option<u64>,
    pub resolution_us: Option<u32>,
    pub filter: Option<String>,
    pub original_bytes: Option<u32>,
    pub captured_bytes: Option<u32>,
    pub dropped: Option<u32>,
    pub truncated: Option<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Client,
    Synthetic,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Wired,
    Wireless,
    Wan,
    Unsupported,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Port,
    Authorization,
    Vlan,
    Policy,
    Lease,
    Gateway,
    Ap,
    Association,
    Roam,
    Authentication,
    Segment,
    Egress,
    Path,
    Dns,
    Transport,
    Application,
    Unsupported,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    Fail,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PacketFormat {
    SyntheticV1,
    Unsupported,
}

impl Access {
    fn stages(self) -> &'static [Stage] {
        use Stage::*;
        match self {
            Self::Wired => &[
                Port,
                Authorization,
                Vlan,
                Policy,
                Lease,
                Gateway,
                Dns,
                Transport,
                Application,
            ],
            Self::Wireless => &[
                Ap,
                Association,
                Roam,
                Authentication,
                Segment,
                Dns,
                Transport,
                Application,
            ],
            Self::Wan => &[Egress, Path, Dns, Transport, Application],
            Self::Unsupported => &[],
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Wired => "wired",
            Self::Wireless => "wireless",
            Self::Wan => "WAN",
            Self::Unsupported => "unsupported access",
        }
    }

    fn follow_up(self) -> &'static str {
        match self {
            Self::Wired => {
                "the wired access owner's port authorization event with the assigned VLAN and policy"
            }
            Self::Wireless => {
                "the wireless owner's paired client and controller association, roam and authentication record"
            }
            Self::Wan => "the WAN owner's actual egress and selected path record for this branch",
            Self::Unsupported => "a supported access profile and its scoped stage records",
        }
    }
}

impl Stage {
    fn token(self) -> &'static str {
        match self {
            Self::Port => "port",
            Self::Authorization => "authorization",
            Self::Vlan => "vlan",
            Self::Policy => "policy",
            Self::Lease => "lease",
            Self::Gateway => "gateway",
            Self::Ap => "ap",
            Self::Association => "association",
            Self::Roam => "roam",
            Self::Authentication => "authentication",
            Self::Segment => "segment",
            Self::Egress => "egress",
            Self::Path => "path",
            Self::Dns => "dns",
            Self::Transport => "transport",
            Self::Application => "application",
            Self::Unsupported => "unsupported",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Vlan => "VLAN",
            Self::Ap => "access point",
            Self::Dns => "DNS",
            _ => self.token(),
        }
    }

    fn needs_resource(self) -> bool {
        !matches!(self, Self::Dns | Self::Transport | Self::Application)
    }
}

const MAX_EXACT: u64 = 9_007_199_254_740_991;

pub(crate) fn identifier(value: &str) -> Result<()> {
    ensure!(
        (1..=48).contains(&value.len())
            && value
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_')),
        "Journey identifiers require 1 to 48 ASCII letters, digits, dots, hyphens or underscores and an alphanumeric first character"
    );
    Ok(())
}

fn unique<'a>(ids: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for id in ids {
        identifier(id)?;
        ensure!(
            seen.insert(id),
            "Duplicate journey row ID in the same array"
        );
    }
    Ok(())
}

fn window(start: Option<u64>, end: Option<u64>) -> Result<()> {
    ensure!(
        start.is_none_or(|v| v <= MAX_EXACT) && end.is_none_or(|v| v <= MAX_EXACT),
        "Journey time exceeds the exact integer limit"
    );
    if let (Some(from), Some(until)) = (start, end) {
        ensure!(
            from < until,
            "Journey windows must be nonempty and increasing"
        );
    }
    Ok(())
}

impl Scope {
    pub(crate) fn validate(&self) -> Result<()> {
        for id in [&self.realm, &self.subject, &self.service, &self.vantage] {
            identifier(id)?;
        }
        Ok(())
    }

    fn describe(&self) -> String {
        format!(
            "{} in {} at {} for {}",
            self.subject, self.realm, self.vantage, self.service
        )
    }
}

fn validate(input: &Input) -> Result<()> {
    ensure!(
        input.attempts.len() <= 16 && input.observations.len() <= 192 && input.packets.len() <= 64,
        "Journey limits are 16 attempts, 192 observations and 64 packet descriptors"
    );
    unique(input.attempts.iter().map(|a| a.id.as_str()))?;
    unique(input.observations.iter().map(|r| r.id.as_str()))?;
    unique(input.packets.iter().map(|p| p.id.as_str()))?;
    for a in &input.attempts {
        a.scope.validate()?;
        window(Some(a.from_us), Some(a.until_us))?;
    }
    for r in &input.observations {
        identifier(&r.attempt)?;
        if let Some(scope) = &r.scope {
            scope.validate()?;
        }
        for id in [&r.observer, &r.resource].into_iter().flatten() {
            identifier(id)?;
        }
        window(r.from_us, r.until_us)?;
        if let (Some(lost), Some(sent)) = (r.lost, r.sent) {
            ensure!(lost <= sent, "Lost sample count exceeds sent count");
        }
    }
    for p in &input.packets {
        identifier(&p.attempt)?;
        if let Some(scope) = &p.scope {
            scope.validate()?;
        }
        for id in [&p.observer, &p.interface, &p.filter].into_iter().flatten() {
            identifier(id)?;
        }
        ensure!(
            p.offset.is_none_or(|v| v <= MAX_EXACT) && p.at_us.is_none_or(|v| v <= MAX_EXACT),
            "Packet offset or time exceeds the exact integer limit"
        );
        ensure!(
            p.resolution_us != Some(0) && p.original_bytes != Some(0),
            "Packet resolution and original size must be positive when supplied"
        );
        if let (Some(captured), Some(original)) = (p.captured_bytes, p.original_bytes) {
            ensure!(captured <= original, "Captured size exceeds original size");
        }
    }
    Ok(())
}

// Missing precision is different from a positively disjoint window or identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Binding {
    Exact,
    Uncertain(&'static str),
    Outside(&'static str),
}

impl Binding {
    fn reason(self) -> &'static str {
        match self {
            Self::Exact => "Matches this attempt",
            Self::Uncertain(reason) | Self::Outside(reason) => reason,
        }
    }

    fn applies(self) -> bool {
        !matches!(self, Self::Outside(_))
    }
}

fn bind(
    a: &Attempt,
    scope: Option<&Scope>,
    start: Option<u64>,
    end: Option<u64>,
    observer: Option<&str>,
) -> Binding {
    if scope.is_some_and(|s| *s != a.scope) {
        return Binding::Outside("Different realm, subject, service or vantage");
    }
    if start.is_some_and(|s| s >= a.until_us) || end.is_some_and(|e| e <= a.from_us) {
        return Binding::Outside("Outside the attempt window");
    }
    if scope.is_none() {
        return Binding::Uncertain("Missing scope");
    }
    if observer.is_none() {
        return Binding::Uncertain("Missing observer");
    }
    match (start, end) {
        (Some(s), Some(e)) if s >= a.from_us && e <= a.until_us => Binding::Exact,
        (Some(_), Some(_)) => Binding::Uncertain("Window crosses an attempt boundary"),
        _ => Binding::Uncertain("Incomplete time interval"),
    }
}

impl Observation {
    fn binding(&self, a: &Attempt) -> Binding {
        let bound = bind(
            a,
            self.scope.as_ref(),
            self.from_us,
            self.until_us,
            self.observer.as_deref(),
        );
        if !bound.applies() {
            return bound;
        }
        if self.stage == Stage::Unsupported || a.access == Access::Unsupported {
            return Binding::Uncertain("Unsupported stage or access");
        }
        if !a.access.stages().contains(&self.stage) {
            return Binding::Outside("Stage belongs to a different access profile");
        }
        bound
    }

    fn sampling_complete(&self) -> bool {
        self.sent.is_some_and(|count| count > 0) && self.lost == Some(0)
    }

    fn grade(&self, binding: Binding) -> Decision {
        if binding != Binding::Exact {
            return Decision::Hold;
        }
        match self.outcome {
            Outcome::Fail => Decision::Block,
            Outcome::Pass
                if self.sampling_complete()
                    && (!self.stage.needs_resource() || self.resource.is_some()) =>
            {
                Decision::Clear
            }
            _ => Decision::Hold,
        }
    }
}

impl Packet {
    fn binding(&self, a: &Attempt) -> Binding {
        let end = self
            .at_us
            .zip(self.resolution_us)
            .and_then(|(at, width)| at.checked_add(u64::from(width)));
        bind(
            a,
            self.scope.as_ref(),
            self.at_us,
            end,
            self.observer.as_deref(),
        )
    }

    fn limits(&self) -> Vec<&'static str> {
        let mut limits = Vec::new();
        if self.format == PacketFormat::Unsupported {
            limits.push("unsupported format");
        }
        if self.interface.is_none() || self.offset.is_none() || self.filter.is_none() {
            limits.push("missing interface, offset or filter");
        }
        match (self.original_bytes, self.captured_bytes) {
            (Some(original), Some(captured)) if original > captured => limits.push("short capture"),
            (Some(_), Some(_)) => {}
            _ => limits.push("missing sizes"),
        }
        match self.truncated {
            Some(true) => limits.push("truncated"),
            None => limits.push("unknown truncation"),
            Some(false) => {}
        }
        match self.dropped {
            Some(0) => {}
            Some(_) => limits.push("reported drops"),
            None => limits.push("unknown drops"),
        }
        limits
    }
}

fn display(value: Option<impl ToString>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |v| v.to_string())
}

fn scope_text(scope: Option<&Scope>) -> String {
    scope.map_or_else(|| "scope unknown".to_owned(), Scope::describe)
}

fn row_context<'a>(
    input: &'a Input,
    attempt: &str,
    pointer: &str,
) -> (Option<&'a Attempt>, Vec<String>) {
    let mut witnesses = vec![pointer.to_owned()];
    if let Some((index, a)) = input
        .attempts
        .iter()
        .enumerate()
        .find(|(_, a)| a.id == attempt)
    {
        witnesses.push(format!("/input/attempts/{index}"));
        (Some(a), witnesses)
    } else {
        witnesses.push("/input/attempts".to_owned());
        (None, witnesses)
    }
}

struct Checked<'a, T> {
    record: &'a T,
    pointer: String,
    binding: Binding,
    decision: Decision,
}

fn inspect_observations<'a>(
    input: &'a Input,
    report: &mut Assessment,
) -> Vec<Checked<'a, Observation>> {
    let mut rows: Vec<_> = input.observations.iter().enumerate().collect();
    rows.sort_unstable_by_key(|(_, r)| (&r.attempt, r.from_us, &r.id));
    let mut checked = Vec::with_capacity(rows.len());
    for (index, r) in rows {
        let pointer = format!("/input/observations/{index}");
        let (a, witnesses) = row_context(input, &r.attempt, &pointer);
        let binding = a.map_or(Binding::Outside("No listed attempt"), |a| r.binding(a));
        let decision = r.grade(binding);
        let result = match r.outcome {
            Outcome::Pass => "reported pass",
            Outcome::Fail => "reported failure",
            Outcome::Unknown => "unknown outcome",
        };
        let mut detail = format!(
            "{}. {}. Observer {} at [{}, {}) µs. Lost {} of {} samples.",
            binding.reason(),
            scope_text(r.scope.as_ref()),
            display(r.observer.as_deref()),
            display(r.from_us),
            display(r.until_us),
            display(r.lost),
            display(r.sent)
        );
        if let Some(resource) = &r.resource {
            detail.push_str(&format!(" Resource {resource}."));
        } else if r.stage.needs_resource() {
            detail.push_str(" Resource unknown.");
        }
        if r.sent == Some(0) {
            detail.push_str(" Zero samples give no measured coverage.");
        } else if !r.sampling_complete() {
            detail.push_str(" Sampling is incomplete.");
        }
        if binding != Binding::Exact {
            detail.push_str(" This record cannot establish the stage outcome.");
        } else if decision == Decision::Block && !r.sampling_complete() {
            detail.push_str(" The direct failure remains observed.");
        }
        report.finding(
            format!("journey-observation-{}", r.id),
            decision,
            format!("{} · {} · {} · {result}", r.attempt, r.stage.label(), r.id),
            detail,
            witnesses,
        );
        checked.push(Checked {
            record: r,
            pointer,
            binding,
            decision,
        });
    }
    checked
}

fn inspect_packets<'a>(input: &'a Input, report: &mut Assessment) -> Vec<Checked<'a, Packet>> {
    let mut rows: Vec<_> = input.packets.iter().enumerate().collect();
    rows.sort_unstable_by_key(|(_, p)| (&p.attempt, p.at_us, &p.id));
    let mut checked = Vec::with_capacity(rows.len());
    for (index, p) in rows {
        let pointer = format!("/input/packets/{index}");
        let (a, witnesses) = row_context(input, &p.attempt, &pointer);
        let binding = a.map_or(Binding::Outside("No listed attempt"), |a| p.binding(a));
        let limits = p.limits();
        let decision = if binding == Binding::Exact && limits.is_empty() {
            Decision::Clear
        } else {
            Decision::Hold
        };
        let format = match p.format {
            PacketFormat::SyntheticV1 => "synthetic_v1",
            PacketFormat::Unsupported => "unsupported",
        };
        let quality = if limits.is_empty() {
            "No additional descriptor limits".to_owned()
        } else {
            format!("Limits include {}", limits.join(", "))
        };
        report.finding(
            format!("journey-packet-{}", p.id),
            decision,
            format!("{} · packet descriptor {}", p.attempt, p.id),
            format!(
                "{}. {}. Format {format}. Observer {} on {}. Source offset {} bytes at {} µs with resolution {} µs. Filter {}. Captured {} of {} bytes. Dropped {}. Truncated {}. {quality}. Metadata alone proves neither delivery nor absence.",
                binding.reason(), scope_text(p.scope.as_ref()), display(p.observer.as_deref()),
                display(p.interface.as_deref()), display(p.offset), display(p.at_us),
                display(p.resolution_us), display(p.filter.as_deref()), display(p.captured_bytes),
                display(p.original_bytes), display(p.dropped), display(p.truncated)
            ),
            witnesses,
        );
        checked.push(Checked {
            record: p,
            pointer,
            binding,
            decision,
        });
    }
    checked
}

// One witness for the attempt, then at most 63 row pointers. A large group
// cites its whole original array and still has one separate finding per row.
fn add_group(witnesses: &mut Vec<String>, rows: Vec<&str>, parent: &str) {
    if rows.is_empty() || rows.len() > 63 {
        witnesses.push(parent.to_owned());
    } else {
        witnesses.extend(rows.into_iter().map(str::to_owned));
    }
}

struct StageReview {
    stage: Stage,
    decision: Decision,
    observed: bool,
    inconsistent: bool,
    detail: String,
    witnesses: Vec<String>,
}

fn review_stage(
    stage: Stage,
    attempt_pointer: &str,
    rows: &[&Checked<'_, Observation>],
) -> StageReview {
    let applicable: Vec<_> = rows
        .iter()
        .copied()
        .filter(|o| o.record.stage == stage)
        .collect();
    let mut witnesses = vec![attempt_pointer.to_owned()];
    add_group(
        &mut witnesses,
        applicable.iter().map(|o| o.pointer.as_str()).collect(),
        "/input/observations",
    );
    let mut passes = 0;
    let mut failures = 0;
    let mut uncertain = 0;
    let mut resources = BTreeSet::new();
    for o in &applicable {
        if o.binding != Binding::Exact {
            uncertain += 1;
            continue;
        }
        match o.record.outcome {
            Outcome::Pass => passes += 1,
            Outcome::Fail => failures += 1,
            Outcome::Unknown => uncertain += 1,
        }
        if let Some(resource) = o
            .record
            .resource
            .as_deref()
            .filter(|_| stage.needs_resource())
        {
            resources.insert(resource);
        }
    }
    let disagreement = failures > 0 && passes > 0;
    let inconsistent = disagreement || resources.len() > 1;
    let decision = if failures > 0 {
        Decision::Block
    } else if passes > 0
        && !inconsistent
        && applicable.iter().all(|o| o.decision == Decision::Clear)
    {
        Decision::Clear
    } else {
        Decision::Hold
    };
    let mut detail = if applicable.is_empty() {
        format!(
            "No matching {} observation for this run and window.",
            stage.label()
        )
    } else {
        format!(
            "{passes} reported passes, {failures} observed failures and {uncertain} unresolved records."
        )
    };
    if disagreement {
        detail.push_str(" Conflicting outcomes remain visible. The observed failure stands.");
    }
    if resources.len() > 1 {
        detail.push_str(" Different resources were reported for this stage.");
    }
    if applicable.iter().any(|o| !o.record.sampling_complete()) {
        detail.push_str(" Sampling is incomplete. See each observer's loss denominator.");
    }
    if stage.needs_resource() && applicable.iter().any(|o| o.record.resource.is_none()) {
        detail.push_str(" A resource identity is missing.");
    }
    // Surface the most consequential row in the stage view. All other rows
    // still have individual findings with their own loss denominators.
    if let Some(o) = applicable
        .iter()
        .find(|o| o.decision == decision)
        .or_else(|| applicable.first())
    {
        let r = o.record;
        detail.push_str(&format!(
            " Record {} from {} covers [{}, {}) µs with {} of {} samples lost.",
            r.id,
            display(r.observer.as_deref()),
            display(r.from_us),
            display(r.until_us),
            display(r.lost),
            display(r.sent)
        ));
    }
    StageReview {
        stage,
        decision,
        observed: passes + failures > 0,
        inconsistent,
        detail,
        witnesses,
    }
}

// Only strictly reversed, disjoint windows contradict the declared stage order.
// Overlapping intervals supply no sub-interval ordering.
type Observed<'a> = &'a Checked<'a, Observation>;

fn reversed_pair<'a>(
    stages: &[Stage],
    rows: &[Observed<'a>],
) -> Option<(Observed<'a>, Observed<'a>)> {
    for earlier in rows.iter().copied().filter(|o| o.binding == Binding::Exact) {
        let i = stages.iter().position(|&s| s == earlier.record.stage)?;
        for later in rows.iter().copied().filter(|o| o.binding == Binding::Exact) {
            let j = stages.iter().position(|&s| s == later.record.stage)?;
            if i < j && later.record.until_us <= earlier.record.from_us {
                return Some((earlier, later));
            }
        }
    }
    None
}

struct Review<'a> {
    attempt: &'a Attempt,
    decision: Decision,
    progress: String,
    next: String,
    passed: usize,
    conflicts: usize,
}

fn stage_name(stage: Option<Stage>) -> &'static str {
    stage.map_or("none", Stage::label)
}

fn next_observation(
    a: &Attempt,
    decision: Decision,
    missing: Option<Stage>,
    failure: Option<Stage>,
    limit: Option<&str>,
) -> String {
    if decision == Decision::Clear {
        return "Applies only to this recorded run. Other times and observers remain untested."
            .into();
    }
    let subject = format!(
        "{} · {} in [{}, {}) µs",
        a.id,
        a.scope.describe(),
        a.from_us,
        a.until_us
    );
    let target = if let Some(stage) = missing {
        let source = match stage {
            Stage::Dns => "the resolver result tied to this attempt and its loss denominator",
            Stage::Transport => {
                "the initiating observer's transport result with sample and loss counts"
            }
            Stage::Application => {
                "the initiating observer's operation result with sample and loss counts"
            }
            Stage::Lease => "the wired access owner's lease record for this subject and segment",
            Stage::Gateway => {
                "the wired access owner's gateway result for this subject and segment"
            }
            _ => a.access.follow_up(),
        };
        return format!(
            "Resolve the {} gap for {subject}. Review {source} in the permitted offline evidence.",
            stage.label()
        );
    } else if let Some(limit) = limit {
        return format!("{limit} for {subject} using the permitted offline records.");
    } else if let Some(stage) = failure {
        format!("Check the boundary of the {} failure", stage.label())
    } else {
        "Resolve the unsupported scope".to_owned()
    };
    format!(
        "{target} for {subject}. Review {} from the same interval in the permitted offline evidence.",
        a.access.follow_up()
    )
}

fn review_attempt<'a>(
    index: usize,
    a: &'a Attempt,
    observations: &[Checked<'_, Observation>],
    packets: &[Checked<'_, Packet>],
    report: &mut Assessment,
) -> Review<'a> {
    let pointer = format!("/input/attempts/{index}");
    let rows: Vec<_> = observations
        .iter()
        .filter(|o| o.record.attempt == a.id && o.binding.applies())
        .collect();
    let notes: Vec<_> = packets
        .iter()
        .filter(|p| p.record.attempt == a.id && p.binding.applies())
        .collect();
    let stages: Vec<_> = a
        .access
        .stages()
        .iter()
        .map(|&s| review_stage(s, &pointer, &rows))
        .collect();
    let reversed = reversed_pair(a.access.stages(), &rows);
    let incomplete_packet = notes.iter().any(|p| p.decision == Decision::Hold);
    let unsupported = rows.iter().any(|o| o.record.stage == Stage::Unsupported);
    let mut limits = Vec::new();
    if stages.is_empty() {
        limits.push("Access profile unsupported");
    }
    if unsupported {
        limits.push("An observation uses an unsupported stage");
    }
    if reversed.is_some() {
        limits.push("Stage timing conflicts with the declared sequence");
    }
    if incomplete_packet {
        limits.push("Attached packet evidence is partial or unresolved");
    }

    let first_failure = stages.iter().position(|s| s.decision == Decision::Block);
    let before_failure = first_failure.unwrap_or(stages.len());
    let failure = first_failure.map(|i| stages[i].stage);
    let last_pass = stages[..before_failure]
        .iter()
        .rev()
        .find(|s| s.decision == Decision::Clear)
        .map(|s| s.stage);
    let last_observed = stages.iter().rev().find(|s| s.observed).map(|s| s.stage);
    let missing = if first_failure.is_some() {
        stages[..before_failure]
            .iter()
            .rev()
            .find(|s| s.decision == Decision::Hold)
    } else {
        stages.iter().find(|s| s.decision == Decision::Hold)
    }
    .map(|s| s.stage);
    let passed = stages
        .iter()
        .filter(|s| s.decision == Decision::Clear)
        .count();
    let conflicts = stages.iter().filter(|s| s.inconsistent).count();
    let decision = if failure.is_some() {
        Decision::Block
    } else if passed != stages.len() || !limits.is_empty() {
        Decision::Hold
    } else {
        Decision::Clear
    };
    let next_limit = if reversed.is_some() {
        Some("Reconcile the original observer timestamps and clock uncertainty")
    } else if incomplete_packet {
        Some("Review the permitted complete source descriptor and its drop counts")
    } else if unsupported {
        Some("Identify the unsupported observation's stage profile")
    } else {
        None
    };
    let next = next_observation(a, decision, missing, failure, next_limit);
    let progress = format!(
        "In stage order, last supported pass{} was {}, first observed failure was {} and last observed stage was {}.",
        if failure.is_some() {
            " before failure"
        } else {
            ""
        },
        stage_name(last_pass),
        stage_name(failure),
        stage_name(last_observed)
    );
    let mut detail = format!(
        "{} in [{}, {}) µs. {passed} of {} stages passed with complete support. {progress}",
        a.scope.describe(),
        a.from_us,
        a.until_us,
        stages.len()
    );
    for limit in limits {
        detail.push_str(&format!(" {limit}."));
    }
    if conflicts > 0 {
        detail.push_str(" Conflicting reports require review.");
    }
    if failure.is_some() {
        detail.push_str(" Root cause remains unconfirmed.");
    }
    detail.push(' ');
    detail.push_str(&next);

    let mut witnesses = vec![pointer.clone()];
    if rows.len() + notes.len() <= 62 {
        add_group(
            &mut witnesses,
            rows.iter().map(|r| r.pointer.as_str()).collect(),
            "/input/observations",
        );
        witnesses.extend(notes.iter().map(|p| p.pointer.clone()));
    } else {
        witnesses.push("/input/observations".into());
        witnesses.push("/input/packets".into());
    }
    let kind = match a.kind {
        Kind::Client => "Client",
        Kind::Synthetic => "Synthetic check",
    };
    report.finding(
        format!("journey-attempt-{}", a.id),
        decision,
        format!(
            "{kind} · {} · {} · {}",
            a.id,
            a.access.label(),
            a.scope.vantage
        ),
        detail,
        witnesses,
    );
    if let Some((earlier, later)) = reversed {
        report.finding(
            format!("journey-order-{}", a.id), Decision::Hold,
            format!("{} · inconsistent stage times", a.id),
            format!(
                "{} ({}) ends before or at the start of {} ({}). Their timestamps contradict stage order. Any direct failure remains visible.",
                later.record.stage.label(), later.record.id, earlier.record.stage.label(), earlier.record.id
            ),
            vec![pointer, earlier.pointer.clone(), later.pointer.clone()],
        );
    }
    for s in stages {
        report.finding(
            format!("journey-stage-{}-{}", a.id, s.stage.token()),
            s.decision,
            format!("{} · {}", a.id, s.stage.label()),
            s.detail,
            s.witnesses,
        );
    }
    Review {
        attempt: a,
        decision,
        progress,
        next,
        passed,
        conflicts,
    }
}

pub fn evaluate(input: &Input) -> Result<Assessment> {
    validate(input)?;
    let mut report = Assessment::new(
        Decision::Hold,
        "Did every listed client attempt pass each required stage?",
        "",
        "",
    );
    let observations = inspect_observations(input, &mut report);
    let packets = inspect_packets(input, &mut report);
    let detail_count = report.findings.len();
    let mut attempts: Vec<_> = input.attempts.iter().enumerate().collect();
    attempts.sort_unstable_by_key(|(_, a)| (a.from_us, a.until_us, &a.id));
    let reviews: Vec<_> = attempts
        .into_iter()
        .map(|(i, a)| review_attempt(i, a, &observations, &packets, &mut report))
        .collect();
    let clients: Vec<_> = reviews
        .iter()
        .filter(|r| r.attempt.kind == Kind::Client)
        .collect();
    let synthetic = reviews.len() - clients.len();
    let monitor_passes = reviews
        .iter()
        .filter(|r| r.attempt.kind == Kind::Synthetic && r.decision == Decision::Clear)
        .count();
    let blocked = clients
        .iter()
        .filter(|r| r.decision == Decision::Block)
        .count();
    let held = clients
        .iter()
        .filter(|r| r.decision == Decision::Hold)
        .count();
    let clear = clients.len() - blocked - held;
    report.decision = clients
        .iter()
        .map(|r| r.decision)
        .max()
        .unwrap_or(Decision::Hold);
    if let Some(focus) = clients.iter().find(|r| r.decision == report.decision) {
        report.summary = format!(
            "Client attempts show {blocked} failed, {held} unresolved and {clear} passed. Run {} at {} covers [{}, {}) µs. {}",
            focus.attempt.id,
            focus.attempt.scope.vantage,
            focus.attempt.from_us,
            focus.attempt.until_us,
            focus.progress
        );
        report.next = focus.next.clone();
        if focus.decision == Decision::Block {
            if let Some(retry) = clients.iter().find(|other| {
                other.decision == Decision::Clear
                    && other.attempt.scope == focus.attempt.scope
                    && other.attempt.from_us >= focus.attempt.until_us
            }) {
                report.summary.push_str(&format!(
                    " Later pass {} leaves the earlier failure intact.",
                    retry.attempt.id
                ));
            }
            report.summary.push_str(" The cause is unconfirmed.");
        }
    } else {
        report.summary = "No client attempt was supplied. Client experience is unresolved.".into();
        report.next =
            "Review a permitted, time-bounded client attempt with its observer and stage results."
                .into();
        report.finding(
            "journey-no-client",
            Decision::Hold,
            "Client evidence is missing",
            "A synthetic result or packet descriptor cannot establish a client outcome.",
            vec!["/input/attempts".to_owned()],
        );
    }
    if synthetic > 0 {
        report.summary.push_str(&format!(" Synthetic checks passed in {monitor_passes} of {synthetic} runs and are graded separately."));
        if let Some(monitor) = reviews
            .iter()
            .find(|r| r.attempt.kind == Kind::Synthetic && r.decision == Decision::Clear)
        {
            report.summary.push_str(&format!(
                " Check {} passed at {} in [{}, {}) µs.",
                monitor.attempt.id,
                monitor.attempt.scope.vantage,
                monitor.attempt.from_us,
                monitor.attempt.until_us
            ));
        }
    }
    report.findings.rotate_left(detail_count);
    let client_stages: usize = clients
        .iter()
        .map(|r| r.attempt.access.stages().len())
        .sum();
    let client_passes: usize = clients.iter().map(|r| r.passed).sum();
    let conflicts: usize = reviews.iter().map(|r| r.conflicts).sum();
    report.metric("Client attempts", clients.len());
    report.metric("Client failures", blocked);
    report.metric("Unresolved clients", held);
    report.metric(
        "Supported client stage passes",
        format!("{client_passes} of {client_stages}"),
    );
    report.metric(
        "Synthetic passes",
        format!("{monitor_passes} of {synthetic}"),
    );
    report.metric("Conflicting stages", conflicts);
    report.metric(
        "Matching observations",
        format!(
            "{} of {}",
            observations
                .iter()
                .filter(|o| o.binding == Binding::Exact)
                .count(),
            observations.len()
        ),
    );
    report.metric(
        "Matching records with incomplete sampling",
        observations
            .iter()
            .filter(|o| o.binding == Binding::Exact && !o.record.sampling_complete())
            .count(),
    );
    report.metric(
        "Complete matching packet descriptors",
        format!(
            "{} of {}",
            packets
                .iter()
                .filter(|p| p.decision == Decision::Clear)
                .count(),
            packets.len()
        ),
    );
    Ok(report)
}
