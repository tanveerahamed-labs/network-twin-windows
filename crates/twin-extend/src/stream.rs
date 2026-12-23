//! Playback of one explicitly scoped, synthetic subscription. No live inputs.

use crate::{Assessment, Decision};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod examples;
mod playback;
#[cfg(test)]
mod receipt_tests;
#[cfg(test)]
mod tests;

pub use examples::{EXAMPLES, example};
use playback::{Replay, TickCoverage};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub signal: Signal,
    pub start: u32,
    pub stop: u32,
    pub mode: Mode,
    pub sample_period: Option<u32>,
    pub heartbeat_period: Option<u32>,
    pub grace: u32,
    pub max_age: u32,
    /// Independent receipt-clock error in seconds. Otherwise each record's
    /// uncertainty also bounds its delivery. Only an explicit zero is exact
    /// independently of the source.
    #[serde(default)]
    pub receipt_error_seconds: Option<u32>,
    pub sequenced: bool,
    pub cut: Cut,
    #[serde(default)]
    pub earlier: Vec<Cut>,
    pub rows: Vec<Row>,
    pub alarms: Vec<Alarm>,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Signal {
    pub tenant: String,
    pub source: String,
    pub scope: String,
    pub observer: String,
    pub subscription: String,
    pub generation: u32,
    pub path: String,
    pub filter: String,
    pub service: String,
    pub identity: String,
    pub dependency: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Fixed,
    OnChange,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Cut {
    pub event: u32,
    pub known: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub id: String,
    pub signal: Signal,
    pub kind: Kind,
    pub event: u32,
    pub known: u32,
    pub uncertainty: Option<u32>,
    pub seq: Option<u64>,
    pub state: Option<State>,
    pub counter: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Restart,
    Snapshot,
    Sample,
    Update,
    Heartbeat,
    Sync,
}

impl Kind {
    fn measured(self) -> bool {
        matches!(self, Self::Snapshot | Self::Sample | Self::Update)
    }
    fn in_sequence(self) -> bool {
        !matches!(self, Self::Snapshot | Self::Restart)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Up,
    Down,
}

impl State {
    fn label(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Down => "down",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Alarm {
    pub id: String,
    pub signal: Signal,
    pub start: u32,
    pub end: u32,
    pub known: u32,
    pub uncertainty: Option<u32>,
}

/// Only the already admitted, deduplicated rows in the selected cut may be joined.
pub(crate) fn incident_evidence(input: &Input) -> (Vec<usize>, Vec<usize>) {
    let r = Replay::at(input, input.cut);
    (
        r.failures.iter().map(|(i, _)| *i).collect(),
        r.alarms.iter().map(|(i, _)| *i).collect(),
    )
}

fn text_valid(value: &str, limit: usize) -> bool {
    !value.is_empty()
        && value.len() <= limit
        && value.trim() == value
        && !value.chars().any(char::is_control)
}

impl Signal {
    pub(crate) fn validate(&self) -> Result<()> {
        for value in [
            &self.tenant,
            &self.source,
            &self.scope,
            &self.observer,
            &self.subscription,
            &self.path,
            &self.filter,
            &self.service,
            &self.identity,
            &self.dependency,
        ] {
            ensure!(text_valid(value, 128), "Invalid or oversized signal field");
        }
        Ok(())
    }
}

impl Input {
    pub(crate) fn receipt_window(
        &self,
        known: u32,
        source_error: Option<u32>,
    ) -> Option<(u32, u64)> {
        let error = self.receipt_error_seconds.or(source_error)?;
        // All comparisons use nonnegative seconds. A lower endpoint before
        // zero can never prove lateness. Never clip the upper endpoint.
        Some((
            known.saturating_sub(error),
            u64::from(known) + u64::from(error),
        ))
    }

    fn receipt_settled(&self, cut: Cut, known: u32, source_error: Option<u32>) -> bool {
        self.receipt_window(known, source_error)
            .is_some_and(|(_, last)| last <= u64::from(cut.known))
    }

    fn receipt_label(&self, known: u32, source_error: Option<u32>) -> String {
        let error = optional_number(self.receipt_error_seconds.or(source_error));
        let status = if self.receipt_settled(self.cut, known, source_error) {
            ""
        } else {
            " (unsettled at knowledge cut)"
        };
        format!("known {known} ± {error} s{status}")
    }

    fn receipt_context(&self, mut paths: Vec<String>) -> Vec<String> {
        // Preserve direct record witnesses at the ceiling. The history and
        // receipt ledgers always have room to cite a supplied clock bound.
        if self.receipt_error_seconds.is_some() && paths.len() < 64 {
            paths.push("/input/receipt_error_seconds".into());
        }
        paths
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.rows.len() <= 48 && self.alarms.len() <= 24,
            "Playback accepts at most 48 records and 24 external alarm receipts"
        );
        ensure!(
            self.earlier.len() <= 3,
            "At most three earlier cuts are supported"
        );
        self.signal.validate()?;
        ensure!(
            self.sample_period != Some(0) && self.heartbeat_period != Some(0),
            "A supplied observation period must be positive"
        );
        let mut cuts = BTreeSet::new();
        for cut in std::iter::once(&self.cut).chain(&self.earlier) {
            ensure!(
                self.start <= cut.event && cut.event <= self.stop && cut.event <= cut.known,
                "The event cut must be in the declared lifetime and at or before the knowledge cut"
            );
            ensure!(
                cuts.insert(*cut) && cut.event <= self.cut.event && cut.known <= self.cut.known,
                "Earlier cuts must be distinct and cannot exceed the selected cut"
            );
        }
        for row in &self.rows {
            row.signal.validate()?;
            ensure!(text_valid(&row.id, 64), "Invalid telemetry ID");
            ensure!(
                row.kind.measured() || (row.state.is_none() && row.counter.is_none()),
                "Only a sample, snapshot or update may carry a value"
            );
        }
        for alarm in &self.alarms {
            alarm.signal.validate()?;
            ensure!(text_valid(&alarm.id, 64), "Invalid external alarm ID");
            ensure!(alarm.start <= alarm.end, "Inverted external alarm interval");
        }
        Ok(())
    }
}

fn references(rows: &BTreeSet<usize>, alarms: &BTreeSet<usize>) -> Vec<String> {
    let mut result = vec!["/input/signal".to_owned(), "/input/cut".to_owned()];
    result.extend(rows.iter().map(|i| format!("/input/rows/{i}")));
    if result.len() + alarms.len() > 64 {
        result.push("/input/alarms".to_owned());
    } else {
        result.extend(alarms.iter().map(|i| format!("/input/alarms/{i}")));
    }
    result
}

fn optional_number<T: ToString>(value: Option<T>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |v| v.to_string())
}

// A delimiter, time phrase or quote can be part of an opaque identifier.
// Preserve simple names and render everything else as a bounded JSON string.
fn reading_label(id: &str) -> String {
    if id
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        id.to_owned()
    } else {
        serde_json::Value::String(id.to_owned()).to_string()
    }
}

fn alarm_label(id: &str) -> String {
    if id.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        id.to_owned()
    } else {
        format!("{id:?}")
    }
}

fn describe_tick(report: &mut Assessment, input: &Input, ticks: &TickCoverage, sample: bool) {
    let (name, field, reason) = if sample {
        ("sample", "sample_period", "stream.sample_gap")
    } else {
        ("heartbeat", "heartbeat_period", "stream.heartbeat_gap")
    };
    if let Some(first) = ticks.first_missing {
        let detail = if sample {
            "A zero belongs only to its own tick. Missing samples remain unknown."
        } else {
            "Channel continuity is incomplete. These ticks lack proof of timely receipt. A late receipt cannot meet an earlier heartbeat deadline. Silence cannot establish a state change."
        };
        report.finding(reason, Decision::Hold, format!("Missed {name} obligation"),
            format!("{} of {} due ticks are missing. The first missing {name} was due for event {first}. {detail}",
                ticks.missing, ticks.due),
            input.receipt_context(vec!["/input/rows".into(), "/input/start".into(), "/input/cut".into(),
                "/input/grace".into(), format!("/input/{field}"), "/input/signal".into()]));
    }
}

fn ledgers(report: &mut Assessment, input: &Input, replay: &Replay<'_>) {
    if !replay.receipts.is_empty() {
        let mut indexes = BTreeSet::new();
        let mut lines = Vec::new();
        for &(index, row) in &replay.receipts {
            indexes.insert(index);
            let state = row.state.map_or("unknown", State::label);
            lines.push(format!(
                "{} · {:?} at {} ± {} s · {} · seq {} · state {state} · counter {}",
                reading_label(&row.id),
                row.kind,
                row.event,
                optional_number(row.uncertainty),
                input.receipt_label(row.known, row.uncertainty),
                optional_number(row.seq),
                optional_number(row.counter)
            ));
        }
        report.finding(
            "stream.playback",
            Decision::Clear,
            "Recorded receipts in event order",
            lines.join("\n"),
            input.receipt_context(references(&indexes, &BTreeSet::new())),
        );
    }
    if !replay.alarm_receipts.is_empty() {
        let mut indexes = BTreeSet::new();
        let mut lines = Vec::new();
        for &(index, alert) in &replay.alarm_receipts {
            indexes.insert(index);
            lines.push(format!(
                "{} · {} to {} ± {} s · {}",
                alarm_label(&alert.id),
                alert.start,
                alert.end,
                optional_number(alert.uncertainty),
                input.receipt_label(alert.known, alert.uncertainty)
            ));
        }
        report.finding(
            "stream.alarms",
            Decision::Clear,
            "Original external alarm receipts",
            lines.join("\n"),
            input.receipt_context(references(&BTreeSet::new(), &indexes)),
        );
    }
}

fn alarm_findings(report: &mut Assessment, input: &Input, replay: &Replay<'_>) {
    let mut grouped = BTreeSet::new();
    for (number, group) in replay.groups.iter().enumerate() {
        let id = if number == 0 {
            "stream.alarm_group".into()
        } else {
            format!("stream.alarm_group.{}", number + 1)
        };
        let mut names = Vec::new();
        for &(i, alarm) in &replay.alarms {
            if group.members.contains(&i) {
                names.push(alarm_label(&alarm.id));
                grouped.insert(i);
            }
        }
        let mut failures = Vec::new();
        let mut rows = BTreeSet::new();
        for &(i, row) in &replay.failures {
            let error = row.uncertainty.unwrap_or(u32::MAX);
            if row.event.saturating_sub(error) >= group.start
                && u64::from(row.event) + u64::from(error) <= u64::from(group.end)
            {
                rows.insert(i);
                failures.push(reading_label(&row.id));
            }
        }
        let overlap = if failures.is_empty() {
            "No admitted down reading lies wholly inside this common window.".into()
        } else {
            format!("Observed down in this window at {}.", failures.join(", "))
        };
        report.finding(id, Decision::Clear, "External alarms share an investigation window",
            format!("{} share the same service, incarnation, observer and dependency from {} through {}. {overlap} Cause unknown.",
                names.join(", "), group.start, group.end), input.receipt_context(references(&rows, &group.members)));
    }
    let mut indexes = BTreeSet::new();
    let mut names = Vec::new();
    for &(index, alert) in &replay.alarms {
        if !grouped.contains(&index) {
            indexes.insert(index);
            names.push(alarm_label(&alert.id));
        }
    }
    if !names.is_empty() {
        report.finding(
            "stream.alarm_unmatched",
            Decision::Clear,
            "External alarms kept separate",
            format!(
                "No second compatible alarm shares a proven window with {}.",
                names.join(", ")
            ),
            input.receipt_context(references(&BTreeSet::new(), &indexes)),
        );
    }
}

pub fn evaluate(input: &Input) -> Result<Assessment> {
    input.validate()?;
    let replay = Replay::at(input, input.cut);
    let mut report = Assessment::new(
        replay.decision(),
        "Was this signal healthy throughout the review window?",
        replay.summary(input.cut),
        match replay.decision() {
            Decision::Block => {
                "Review the down readings and independent evidence for the same incarnation. Keep the original cut when adding later observations."
            }
            Decision::Hold => {
                "Supply the missing or conflicting observations for this subscription and replay a successor cut. Preserve the earlier view."
            }
            Decision::Clear => {
                "Keep this synthetic cut for comparison with later evidence. Unmeasured transitions remain possible."
            }
        },
    );
    report.metric("Event cut", input.cut.event);
    report.metric("Knowledge cut", input.cut.known);
    report.metric("Current reading", &replay.current);
    report.metric("History", replay.history());
    report.metric("Accepted records", replay.rows.len());
    report.metric("Down readings", replay.failures.len());
    report.metric("Missing samples", replay.samples.count());
    report.metric("Missing heartbeats", replay.pulses.count());
    report.metric("Measured zeros", replay.measured_zeros);
    report.metric("Alarm groups", replay.groups.len());
    report.metric("Earlier cuts", input.earlier.len());
    report.metric("Cause", "Unknown");
    report.metric("Notifications", "None");

    let receipt_clock = match input.receipt_error_seconds {
        Some(error) => format!("The independent receipt clock has an error bound of ± {error} s."),
        None => "Each record's uncertainty also bounds its receipt time.".to_owned(),
    };
    report.finding("stream.history", if replay.partial { Decision::Hold } else { Decision::Clear },
        format!("History is {}", replay.history()),
        format!("{} accepted records for generation {}. Coverage concerns only declared observations between {} and {}. {receipt_clock} Known times are nominal. The latest possible receipt must be within the knowledge cut. No hardware profile is qualified.",
            replay.rows.len(), input.signal.generation, input.start, input.cut.event),
        input.receipt_context(vec!["/input/signal".into(), "/input/start".into(), "/input/stop".into(),
            "/input/cut".into(), "/input/rows".into(), "/input/mode".into()]));
    let mut current_refs = vec![
        "/input/cut".into(),
        "/input/max_age".into(),
        "/input/signal".into(),
    ];
    if let Some((i, _)) = replay.last {
        current_refs.push(format!("/input/rows/{i}"));
    }
    // Competing and supporting intervals, including restart receipts,
    // bound the current answer even when the leading reading is precise.
    current_refs.push("/input/rows".into());
    report.finding("stream.current", replay.current_decision, "Freshness of the latest state",
        format!("{}. Freshness is measured at event time with a maximum age of {} s. It cannot repair a historical gap.",
            replay.current, input.max_age), input.receipt_context(current_refs));
    if !replay.failures.is_empty() {
        let ids = replay
            .failure_witnesses
            .iter()
            .map(|(_, row)| (row.event, row.id.as_str(), row.observation_time()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|(_, id, time)| format!("{} {time}", reading_label(id)))
            .collect::<Vec<_>>()
            .join(", ");
        let indexes = replay.failure_witnesses.iter().map(|(i, _)| *i).collect();
        report.finding("stream.failure", Decision::Block, "A down reading remains in the history",
            format!("Observed down readings · {ids}. Later health does not erase a failure. Exact outage duration is unknown."),
            input.receipt_context(references(&indexes, &BTreeSet::new())));
    }
    describe_tick(&mut report, input, &replay.samples, true);
    describe_tick(&mut report, input, &replay.pulses, false);
    if replay.samples.pending > 0 || replay.pulses.pending > 0 {
        report.finding(
            "stream.pending",
            Decision::Hold,
            "Delivery windows are still open",
            format!(
                "{} samples and {} heartbeats are pending. Their deadlines have not passed.",
                replay.samples.pending, replay.pulses.pending
            ),
            input.receipt_context(vec![
                "/input/cut".into(),
                "/input/grace".into(),
                "/input/rows".into(),
                "/input/start".into(),
            ]),
        );
    }
    for (issue, note) in &replay.notes {
        let (id, title, explanation) = issue.description();
        let mut refs = references(&note.rows, &note.alarms);
        if note.rows.is_empty() && note.alarms.is_empty() {
            refs.push("/input".into());
        }
        let detail = if note.labels.is_empty() {
            explanation.to_owned()
        } else {
            format!(
                "{explanation} {}",
                note.labels.iter().cloned().collect::<Vec<_>>().join(", ")
            )
        };
        report.finding(
            id,
            issue.decision(),
            title,
            detail,
            input.receipt_context(refs),
        );
    }
    ledgers(&mut report, input, &replay);
    alarm_findings(&mut report, input, &replay);
    report.finding("stream.cause", Decision::Clear, "Cause unknown. No root cause assigned",
        "The cause remains unknown. Coincidence can guide investigation. Alarm reports alone cannot prove a failure or its cause. No notifications are sent.",
        vec!["/input/alarms".into(), "/input/rows".into(), "/input/cut".into()]);
    if !input.earlier.is_empty() {
        let mut earlier = input.earlier.clone();
        earlier.sort();
        let summaries = earlier
            .into_iter()
            .map(|cut| Replay::at(input, cut).summary(cut))
            .collect::<Vec<_>>();
        report.finding(
            "stream.earlier",
            Decision::Clear,
            "Earlier views retained at their own cuts",
            summaries.join("\n"),
            input.receipt_context(vec![
                "/input/earlier".into(),
                "/input/signal".into(),
                "/input/rows".into(),
                "/input/alarms".into(),
            ]),
        );
    }
    Ok(report)
}
