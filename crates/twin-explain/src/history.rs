//! Historical evidence for Orders case J, realm W, or one separately
//! scoped selection investigation with no inherited Orders observations.
//! Legacy events are exact UTC seconds of a day. An optional selection
//! question pins that day to UTC and retains signed nanosecond precision.
//! Intervals are half-open except explicitly inclusive journal coverage.
//! This module has no access to a proposed or installed forecast policy.
use crate::Verdict;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod clock_tests;
pub mod selection;
pub mod transport;

const DAY: u32 = 86_400;
const FIRST: u32 = 1000;
const END: u32 = 1400;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub cutoff: u32,
    pub records: Vec<Record>,
    /// In legacy J the frontend stays in the event ledger. An explicitly
    /// scoped selection uses isolated precise observations and an empty ledger.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<selection::Query>,
}
impl Input {
    /// The combined Orders incident must never inherit a standalone case,
    /// even if every display label happens to match the Orders namespace.
    pub fn incident_compatible(&self) -> bool {
        self.selection.as_ref().is_none_or(|q| {
            q.scope.context.is_none() && q.attempt.is_none() && q.scope.realm == "W"
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Record {
    /// Original event locator. A family identifies the acquisition boundary,
    /// so forwarding an event under another locator is not corroboration.
    pub id: String,
    pub family: String,
    pub observer: Observer,
    pub case: String,
    pub realm: String,
    pub service: String,
    pub at: u32,
    pub known_at: u32,
    pub event: Event,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Observer {
    Client,
    Frontend,
    Selector,
    Identity,
    Proxy,
    Transport,
    Database,
    Enforcer,
    Receiver,
    Queue,
    Journal,
    Contract,
    Monitor,
    Derived,
}

/// J has one attempt per order, without automatic retry. TCP retransmission
/// stays inside an existing generation and does not create another order.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Attempt {
    T,
    R,
    S,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub name: String,
    pub address: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Exchange {
    pub member: String,
    pub generation: String,
    pub stream: String,
    pub operation: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct ByteRange {
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Request,
    Response,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Deny,
    Permit,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    Arrival {
        attempt: Attempt,
        account: String,
        fallback: bool,
    },
    Terms {
        attempt: Attempt,
        response_by: Option<u32>,
        commit_by: Option<u32>,
    },
    Timeout {
        attempt: Attempt,
    },
    Cancelled {
        attempt: Attempt,
    },
    QueueLimit {
        attempt: Attempt,
        until: u32,
    },
    /// A complete list throughout [at, until).
    Members {
        until: u32,
        members: Vec<Member>,
    },
    /// A request-level proxy bridge to the specific database operation.
    Dispatch {
        attempt: Attempt,
        exchange: Exchange,
        output_stream: String,
    },
    Established {
        member: String,
        generation: String,
    },
    DatabaseReceipt {
        exchange: Exchange,
    },
    /// A connection-specific return path, valid throughout [at, until).
    ReturnPath {
        member: String,
        generation: String,
        path: String,
        control: transport::Control,
        until: u32,
    },
    /// An installed rule on the named path, separate from the legacy H class.
    ReturnRule {
        path: String,
        control: String,
        revision: String,
        action: Action,
        until: u32,
    },
    /// Actual H revision for the B-bound database response class only.
    HRule {
        until: u32,
        revision: String,
        action: Action,
    },
    Discard {
        exchange: Exchange,
        direction: Direction,
        bytes: ByteRange,
        revision: String,
    },
    /// crossed_at binds the received bytes to their actual H traversal.
    /// None in bytes is a pure ACK, with no application payload.
    Received {
        exchange: Exchange,
        direction: Direction,
        bytes: Option<ByteRange>,
        crossed_at: u32,
    },
    Ready {
        exchange: Exchange,
        output_stream: String,
    },
    /// Measured interval [at, until) of blocked output on one stream.
    Stall {
        output_stream: String,
        until: u32,
    },
    Effect {
        attempt: Attempt,
        effect: String,
        account: String,
    },
    JournalClosed {
        attempt: Attempt,
        from: u32,
        through: u32,
    },
    Monitor {
        member: String,
        healthy: bool,
    },
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Observed,
    Failed,
    Unknown,
    Conflict,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    Unresolved,
    StallPreventedDeadline,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub state: State,
    pub start: Option<u32>,
    pub finish: Option<u32>,
    pub deadline: Option<u32>,
    pub witnesses: Vec<String>,
    pub owner: String,
    pub unresolved: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Conflict {
    pub predicate: String,
    pub witnesses: Vec<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub from: u32,
    pub until: u32,
    pub members: Vec<Member>,
    pub complete: bool,
    pub witnesses: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TReport {
    pub start: Option<u32>,
    pub end_exclusive: Option<u32>,
    pub windows: Vec<Window>,
    pub candidates: Vec<String>,
    pub candidates_complete: bool,
    /// Eligibility throughout a closed nonempty selection domain, never
    /// evidence of an actual dispatch.
    #[serde(default)]
    pub necessary: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<selection::Analysis>,
    pub no_dispatch_possible: bool,
    pub handler: Option<String>,
    pub dispatch: Stage,
    pub timeout: Stage,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RReport {
    #[serde(skip)]
    outside_scope: bool,
    pub handler: Option<String>,
    pub connection: Option<String>,
    pub pre_existing: Option<bool>,
    pub establishment: Stage,
    pub dispatch: Stage,
    pub corroborated_dispatch: Stage,
    pub database_receipt: Stage,
    pub drop: Stage,
    pub delivery: Stage,
    pub received: Vec<ByteRange>,
    pub missing: Vec<ByteRange>,
    pub timeout: Stage,
    pub ready: Stage,
    pub stall: Stage,
    pub deadline_breach: Stage,
    pub cause: Cause,
    pub cause_witnesses: Vec<String>,
    pub commit: Stage,
    /// The observed effect and satisfaction of its deadline are separate facts.
    pub commit_timeliness: Stage,
    pub account: Stage,
    pub exactly_once: Stage,
}

impl RReport {
    /// Standalone selection has no second order, database path or journal.
    /// Keep the original typed access for J and omit the unrelated object
    /// entirely from standalone serialized reports.
    pub fn applicable(&self) -> bool {
        !self.outside_scope
    }
    fn unasked(&self) -> bool {
        self.outside_scope
    }
    fn outside() -> Self {
        let mut r = investigate_r(&[], &mut Vec::new()).0;
        r.outside_scope = true;
        r
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub cutoff: u32,
    pub t: TReport,
    #[serde(default = "RReport::outside", skip_serializing_if = "RReport::unasked")]
    pub r: RReport,
    /// Selection-only work cannot confer a technical service clearance.
    pub service: Verdict,
    pub witnesses: Vec<Record>,
    pub conflicts: Vec<Conflict>,
    pub next_steps: Vec<String>,
    /// Kept independent of any particular order's attribution.
    #[serde(default)]
    pub transports: Vec<transport::Report>,
}

/// This type deliberately has no private identifiers, provenance or metadata.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub timeout_observed: bool,
}

fn in_scope(r: &Record, cutoff: u32) -> bool {
    r.case == "J"
        && r.realm == "W"
        && r.service == "Orders"
        && r.known_at <= cutoff
        && r.at <= r.known_at
        && !r.id.trim().is_empty()
        && !r.family.trim().is_empty()
}

fn authorized(r: &Record) -> bool {
    use Event::*;
    match &r.event {
        Arrival { .. } | Timeout { .. } => {
            matches!(r.observer, Observer::Client | Observer::Frontend)
        }
        Cancelled { .. } | QueueLimit { .. } | Members { .. } => r.observer == Observer::Selector,
        Terms { .. } => r.observer == Observer::Contract,
        Dispatch { .. } | Ready { .. } => r.observer == Observer::Proxy,
        Established { .. } | ReturnPath { .. } => r.observer == Observer::Transport,
        DatabaseReceipt { .. } => r.observer == Observer::Database,
        HRule { .. } | ReturnRule { .. } | Discard { .. } => r.observer == Observer::Enforcer,
        Received { .. } => r.observer == Observer::Receiver,
        Stall { .. } => r.observer == Observer::Queue,
        Effect { .. } | JournalClosed { .. } => r.observer == Observer::Journal,
        Monitor { .. } => r.observer == Observer::Monitor,
    }
}

pub fn restricted(input: &Input) -> Result<Receipt> {
    ensure!(
        input.incident_compatible(),
        "the restricted timeout receipt is defined only for Orders J"
    );
    ensure!(input.cutoff < DAY, "cutoff must be inside the UTC day");
    // The recipient can use this client's invocation time as a lower bound.
    // No account, policy, route, journal, actor or dispatch evidence is read.
    let client: Rows<'_> = input
        .records
        .iter()
        .filter(|r| {
            matches!(
                &r.event,
                Event::Timeout {
                    attempt: Attempt::R
                } | Event::Arrival {
                    attempt: Attempt::R,
                    ..
                }
            ) && in_scope(r, input.cutoff)
                && authorized(r)
        })
        .collect();
    let timeout_observed = !timeout(&client, Attempt::R).is_empty();
    Ok(Receipt { timeout_observed })
}

fn validate(r: &Record) -> Result<()> {
    use Event::*;
    let nonempty = |s: &str| !s.trim().is_empty();
    let valid_exchange = |x: &Exchange| {
        [&x.member, &x.generation, &x.stream, &x.operation]
            .iter()
            .all(|s| nonempty(s))
    };
    let valid = match &r.event {
        Arrival { account, .. } => nonempty(account),
        Terms {
            response_by,
            commit_by,
            ..
        } => response_by.iter().chain(commit_by.iter()).all(|d| *d < DAY),
        Timeout { .. } | Cancelled { .. } => true,
        QueueLimit { until, .. } => r.at < *until && *until <= DAY,
        Members { until, members } => {
            r.at < *until
                && *until <= DAY
                && members
                    .iter()
                    .all(|m| nonempty(&m.name) && nonempty(&m.address))
        }
        Dispatch {
            exchange,
            output_stream,
            ..
        }
        | Ready {
            exchange,
            output_stream,
        } => valid_exchange(exchange) && nonempty(output_stream),
        Established { member, generation } => nonempty(member) && nonempty(generation),
        DatabaseReceipt { exchange } => valid_exchange(exchange),
        ReturnPath {
            member,
            generation,
            path,
            control,
            until,
        } => {
            r.at < *until
                && *until <= DAY
                && [member, generation, path].into_iter().all(|s| nonempty(s))
                && match control {
                    transport::Control::H => member == "B",
                    transport::Control::Named(id) => nonempty(id),
                }
        }
        ReturnRule {
            path,
            control,
            revision,
            until,
            ..
        } => {
            r.at < *until
                && *until <= DAY
                && [path, control, revision].into_iter().all(|s| nonempty(s))
        }
        HRule {
            until, revision, ..
        } => r.at < *until && *until <= DAY && nonempty(revision),
        Discard {
            exchange,
            bytes,
            revision,
            ..
        } => valid_exchange(exchange) && bytes.start < bytes.end && nonempty(revision),
        Received {
            exchange,
            bytes,
            crossed_at,
            ..
        } => {
            valid_exchange(exchange)
                && *crossed_at <= r.at
                && bytes.as_ref().is_none_or(|b| b.start < b.end)
        }
        Stall {
            output_stream,
            until,
        } => nonempty(output_stream) && r.at < *until && *until <= r.known_at,
        Effect {
            effect, account, ..
        } => nonempty(effect) && nonempty(account),
        JournalClosed { from, through, .. } => from <= through && *through <= r.at,
        Monitor { member, .. } => nonempty(member),
    };
    ensure!(valid, "invalid historical event {}", r.id);
    Ok(())
}

type Rows<'a> = Vec<&'a Record>;

fn select<'a>(rows: &[&'a Record], f: impl Fn(&Record) -> bool) -> Rows<'a> {
    rows.iter().copied().filter(|r| f(r)).collect()
}

fn ids(rows: &[&Record]) -> Vec<String> {
    rows.iter()
        .map(|r| r.id.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn stage(rows: &[&Record], owner: &str, open: &str, deadline: Option<u32>) -> Stage {
    Stage {
        state: if rows.is_empty() {
            State::Unknown
        } else {
            State::Observed
        },
        start: rows.iter().map(|r| r.at).min(),
        finish: rows.iter().map(|r| r.at).max(),
        deadline,
        witnesses: ids(rows),
        owner: owner.into(),
        unresolved: rows.is_empty().then(|| open.into()),
    }
}

fn mark(stage: &mut Stage, state: State, why: &str) {
    stage.state = state;
    stage.unresolved = Some(why.into());
}

fn conflict(list: &mut Vec<Conflict>, predicate: &str, rows: &[&Record], detail: &str) {
    list.push(Conflict {
        predicate: predicate.into(),
        witnesses: ids(rows),
        detail: detail.into(),
    });
}

fn timeout<'a>(rows: &[&'a Record], attempt: Attempt) -> Rows<'a> {
    // Check the same permitted projection on both sides of the release
    // boundary. Conflicting account or fallback values cannot alter it.
    let lower = rows
        .iter()
        .filter(|r| {
            matches!(&r.event,
        Event::Arrival { attempt:a, .. } if *a == attempt)
        })
        .map(|r| r.at)
        .max();
    select(rows, |r| {
        lower.is_none_or(|at| r.at >= at)
            && matches!(&r.event, Event::Timeout { attempt: a } if *a == attempt)
    })
}

/// A dispute about one arrival attribute cannot erase independent clock,
/// account or fallback evidence. The latest claimed start is also a safe
/// lower bound for accepting a later event when exact clocks disagree.
struct Arrival<'a> {
    records: Rows<'a>,
    start: Option<u32>,
    lower: Option<u32>,
    account: Option<&'a Record>,
    no_fallback: Option<&'a Record>,
}

fn arrival<'a>(
    rows: &[&'a Record],
    attempt: Attempt,
    conflicts: &mut Vec<Conflict>,
) -> Arrival<'a> {
    let records = select(
        rows,
        |r| matches!(&r.event, Event::Arrival { attempt:a, .. } if *a == attempt),
    );
    let first = records.first().copied();
    let lower = records.iter().map(|r| r.at).max();
    let start = lower.filter(|t| records.iter().all(|r| r.at == *t));
    let mut accounts = BTreeSet::new();
    let mut fallbacks = BTreeSet::new();
    for record in &records {
        if let Event::Arrival {
            account, fallback, ..
        } = &record.event
        {
            accounts.insert(account);
            fallbacks.insert(*fallback);
        }
    }
    if !records.is_empty() && (start.is_none() || accounts.len() > 1 || fallbacks.len() > 1) {
        conflict(
            conflicts,
            if attempt == Attempt::T {
                "t.arrival"
            } else {
                "r.arrival"
            },
            &records,
            "The arrival records disagree about the time, account or fallback.",
        );
    }
    let account = first.filter(|_| start.is_some() && accounts.len() == 1);
    let no_fallback =
        first.filter(|_| start.is_some() && fallbacks.len() == 1 && fallbacks.contains(&false));
    Arrival {
        records,
        start,
        lower,
        account,
        no_fallback,
    }
}

/// A queue policy applies only if its half-open validity covers arrival.
/// Cancellation is an authoritative upper bound specific to this attempt.
fn selection_end(record: &Record, attempt: Attempt, start: Option<u32>) -> Option<u32> {
    match record.event {
        Event::Cancelled { attempt: a } if a == attempt && start.is_none_or(|s| record.at >= s) => {
            Some(record.at)
        }
        Event::QueueLimit { attempt: a, until }
            if a == attempt && start.is_some_and(|s| record.at <= s && s < until) =>
        {
            Some(until)
        }
        _ => None,
    }
}

fn investigate_t(rows: &[&Record], cutoff: u32, conflicts: &mut Vec<Conflict>) -> TReport {
    let arrival = arrival(rows, Attempt::T, conflicts);
    let start = arrival.start;
    let end_exclusive = rows
        .iter()
        .filter_map(|r| selection_end(r, Attempt::T, start))
        .min();
    let mut windows = Vec::new();
    let mut candidates = BTreeSet::new();
    let end = end_exclusive.unwrap_or(cutoff + 1).min(cutoff + 1);
    if let Some(begin) = start {
        let mut cuts = BTreeSet::from([begin, end]);
        for r in rows {
            if let Event::Members { until, .. } = &r.event {
                if begin < r.at && r.at < end {
                    cuts.insert(r.at);
                }
                if begin < *until && *until < end {
                    cuts.insert(*until);
                }
            }
        }
        let cuts: Vec<_> = cuts.into_iter().collect();
        for pair in cuts.windows(2) {
            let (from, until) = (pair[0], pair[1]);
            let sets = select(rows, |r| {
                r.at <= from
                    && matches!(&r.event, Event::Members { until:stop, .. } if *stop >= until)
            });
            let variants: BTreeSet<_> = sets
                .iter()
                .filter_map(|r| match &r.event {
                    Event::Members { members, .. } => {
                        Some(members.iter().cloned().collect::<BTreeSet<_>>())
                    }
                    _ => None,
                })
                .collect();
            if variants.len() > 1 {
                conflict(
                    conflicts,
                    "t.members",
                    &sets,
                    "The closed lists disagree during selection.",
                );
            }
            let complete = variants.len() == 1;
            let members: Vec<_> = variants
                .into_iter()
                .flatten()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            candidates.extend(members.iter().map(|m| m.name.clone()));
            windows.push(Window {
                from,
                until,
                members,
                complete,
                witnesses: ids(&sets),
            });
        }
    }
    let dispatches = select(rows, |r| {
        matches!(
            &r.event,
            Event::Dispatch {
                attempt: Attempt::T,
                ..
            }
        )
    });
    let mut dispatch = stage(
        &dispatches,
        "Proxy",
        "Find the attempt-level dispatch for T.",
        None,
    );
    let mut handler = None;
    for r in &dispatches {
        if let Event::Dispatch { exchange, .. } = &r.event {
            let incompatible = arrival.lower.is_some_and(|s| r.at < s)
                || end_exclusive.is_some_and(|s| r.at >= s)
                || windows.iter().any(|w| {
                    !w.witnesses.is_empty()
                        && w.from <= r.at
                        && r.at < w.until
                        && !w.members.iter().any(|m| m.name == exchange.member)
                })
                || dispatches
                    .iter()
                    .any(|other| other.at != r.at || other.event != r.event);
            if incompatible {
                let mut evidence = select(rows, |e| {
                    matches!(
                        &e.event,
                        Event::Arrival {
                            attempt: Attempt::T,
                            ..
                        } | Event::Cancelled {
                            attempt: Attempt::T
                        } | Event::QueueLimit {
                            attempt: Attempt::T,
                            ..
                        } | Event::Members { .. }
                    )
                });
                evidence.extend(dispatches.iter().copied());
                conflict(
                    conflicts,
                    "t.dispatch",
                    &evidence,
                    "The dispatch disagrees with the selection evidence.",
                );
                dispatch.witnesses = ids(&evidence);
                mark(
                    &mut dispatch,
                    State::Conflict,
                    "Reconcile T's selection records.",
                );
                handler = None;
                break;
            }
            handler = Some(exchange.member.clone());
        }
    }
    let candidates_complete = start.is_some()
        && end_exclusive.is_some_and(|t| t <= cutoff + 1)
        && windows.iter().all(|w| w.complete);
    let necessary = candidates
        .iter()
        .filter(|name| {
            candidates_complete
                && windows
                    .iter()
                    .all(|w| w.members.iter().any(|m| &m.name == *name))
        })
        .cloned()
        .collect();
    TReport {
        start,
        end_exclusive,
        candidates: candidates.into_iter().collect(),
        candidates_complete,
        necessary,
        selection: None,
        windows,
        no_dispatch_possible: dispatches.is_empty(),
        handler,
        dispatch,
        timeout: stage(
            &timeout(rows, Attempt::T),
            "Client",
            "Find T's timeout event.",
            None,
        ),
    }
}

fn clip(bytes: ByteRange) -> Option<ByteRange> {
    let start = bytes.start.max(FIRST);
    let end = bytes.end.min(END);
    (start < end).then_some(ByteRange { start, end })
}

fn union(mut ranges: Vec<ByteRange>) -> Vec<ByteRange> {
    ranges.sort();
    let mut merged: Vec<ByteRange> = Vec::new();
    for bytes in ranges {
        if let Some(last) = merged.last_mut()
            && bytes.start <= last.end
        {
            last.end = last.end.max(bytes.end);
            continue;
        }
        merged.push(bytes);
    }
    merged
}

fn gaps(merged: &[ByteRange]) -> Vec<ByteRange> {
    let mut missing = Vec::new();
    let mut cursor = FIRST;
    for bytes in merged {
        if cursor < bytes.start {
            missing.push(ByteRange {
                start: cursor,
                end: bytes.start,
            });
        }
        cursor = bytes.end;
    }
    if cursor < END {
        missing.push(ByteRange {
            start: cursor,
            end: END,
        });
    }
    missing
}

/// Test a whole family of equivalent bridges for each dependent witness.
/// A forwarded copy can add a locator, never invalidate a distinct source.
fn independent(bridges: &[&Record], witness: &Record) -> bool {
    bridges.iter().any(|d| d.family != witness.family)
}

fn support<'a>(bridges: &[&'a Record], witness: &'a Record) -> Rows<'a> {
    let mut proof = select(bridges, |d| d.family != witness.family);
    proof.push(witness);
    proof
}

/// A contradiction must name the exact prerequisites of the affected stage.
/// Missing upstream telemetry is different from an impossible ordering.
struct Timeline<'a> {
    bridges: Rows<'a>,
    exchange: &'a Exchange,
    floor: u32,
    prerequisites: Rows<'a>,
    consistent: bool,
}

impl<'a> Timeline<'a> {
    fn permits(&self, at: u32) -> bool {
        self.consistent && at >= self.floor
    }

    fn ordering_conflict(
        &self,
        events: &[&'a Record],
        conflicts: &mut Vec<Conflict>,
        predicate: &str,
    ) {
        let mut evidence = self.prerequisites.clone();
        evidence.extend(events.iter().copied());
        conflict(
            conflicts,
            predicate,
            &evidence,
            "A response requires a feasible connection, dispatch and database receipt before its traversal or readiness.",
        );
    }
}

fn business<'a>(
    rows: &[&'a Record],
    arrival: Option<&'a Record>,
    deadline: Option<u32>,
    terms: &[&'a Record],
    conflicts: &mut Vec<Conflict>,
) -> (Stage, Stage, Stage, Stage) {
    let account = arrival.and_then(|r| match &r.event {
        Event::Arrival { account, .. } => Some(account.as_str()),
        _ => None,
    });
    let effects = select(rows, |r| {
        arrival.is_none_or(|a| r.at >= a.at)
            && matches!(
                &r.event,
                Event::Effect {
                    attempt: Attempt::R,
                    ..
                }
            )
    });
    let mut grouped = BTreeMap::<&str, BTreeSet<&str>>::new();
    for r in &effects {
        if let Event::Effect {
            effect, account, ..
        } = &r.event
        {
            grouped
                .entry(effect.as_str())
                .or_default()
                .insert(account.as_str());
        }
    }
    // A journal may close the deadline interval even while later effects
    // remain outside its coverage. Uniqueness requires the broader interval.
    let closed_by_deadline = select(rows, |r| {
        matches!((&r.event, arrival, deadline),
        (Event::JournalClosed { attempt:Attempt::R, from, through }, Some(a), Some(by))
            if *from <= a.at && *through >= by)
    });
    let last_effect = effects.iter().map(|e| e.at).max();
    let close = select(&closed_by_deadline, |r| {
        matches!(&r.event,
        Event::JournalClosed { through, .. } if last_effect.is_none_or(|t| *through >= t))
    });
    let mut evidence = effects.clone();
    evidence.extend(close.iter().copied());
    if let Some(a) = arrival {
        evidence.push(a);
    }
    let mut commit = stage(
        &effects,
        "Orders journal",
        "Obtain R's effect on its intended account.",
        deadline,
    );
    let mut identity = stage(
        &effects,
        "Orders journal",
        "Verify the intended account for R.",
        deadline,
    );
    let mut once = stage(
        &effects,
        "Orders journal",
        "Close the journal over the operation and retry scope.",
        deadline,
    );
    for s in [&mut commit, &mut identity, &mut once] {
        s.witnesses = ids(&evidence);
    }
    let ambiguous = grouped.values().any(|accounts| accounts.len() > 1);
    let right = grouped
        .values()
        .any(|accounts| accounts.len() == 1 && account.is_some_and(|a| accounts.contains(a)));
    let wrong = grouped
        .values()
        .any(|accounts| accounts.len() == 1 && account.is_some_and(|a| !accounts.contains(a)));
    if ambiguous {
        conflict(
            conflicts,
            "r.account",
            &effects,
            "One effect identifier names incompatible accounts.",
        );
    }
    if account.is_none() {
        mark(
            &mut commit,
            State::Unknown,
            "Find the original order's account binding.",
        );
        mark(
            &mut identity,
            State::Unknown,
            "Find the original order's account binding.",
        );
    } else {
        if !right {
            if ambiguous {
                mark(
                    &mut commit,
                    State::Conflict,
                    "Reconcile conflicting account records.",
                );
            } else if wrong {
                mark(
                    &mut commit,
                    State::Failed,
                    "The linked effect used the wrong account.",
                );
            } else if !close.is_empty() {
                mark(
                    &mut commit,
                    State::Failed,
                    "The closed journal lacks the required effect by deadline.",
                );
            }
        }
        if wrong {
            mark(
                &mut identity,
                State::Failed,
                "The linked account differs from R's intended account.",
            );
        } else if ambiguous {
            mark(
                &mut identity,
                State::Conflict,
                "Reconcile conflicting account records.",
            );
        }
    }
    if grouped.len() > 1 {
        mark(
            &mut once,
            State::Failed,
            "Distinct effects were committed for one order.",
        );
    } else if wrong || commit.state == State::Failed {
        mark(
            &mut once,
            State::Failed,
            "The required intended-account effect was not satisfied.",
        );
    } else if ambiguous {
        mark(
            &mut once,
            State::Conflict,
            "Reconcile the effect's account first.",
        );
    } else if !right || close.is_empty() {
        mark(
            &mut once,
            State::Unknown,
            "Obtain a closed journal covering R and all retries.",
        );
    }
    // Count one operation effect once. If reports for the same effect place
    // it on opposite sides of the deadline, neither copy decides timeliness.
    let mut observed_times = BTreeMap::<&str, BTreeSet<u32>>::new();
    let mut intended = Vec::new();
    for r in &effects {
        if let Event::Effect {
            effect,
            account: actual,
            ..
        } = &r.event
            && Some(actual.as_str()) == account
            && grouped
                .get(effect.as_str())
                .is_some_and(|accounts| accounts.len() == 1)
        {
            observed_times
                .entry(effect.as_str())
                .or_default()
                .insert(r.at);
            intended.push(*r);
        }
    }
    if right {
        commit.start = intended.iter().map(|r| r.at).min();
        commit.finish = intended.iter().map(|r| r.at).max();
    }
    let mut timely = stage(
        &[],
        "Orders journal",
        "Bind the intended account and commit deadline, then close coverage through that deadline.",
        deadline,
    );
    timely.start = arrival.map(|a| a.at);
    let mut timing_proof = effects.clone();
    timing_proof.extend(terms.iter().copied());
    timing_proof.extend(closed_by_deadline.iter().copied());
    if let Some(a) = arrival {
        timing_proof.push(a);
    }
    timely.witnesses = ids(&timing_proof);
    if let (Some(_), Some(by)) = (account, deadline) {
        let mut first_on_time: Option<u32> = None;
        let mut disputed_time = false;
        for times in observed_times.values() {
            let before = times.iter().any(|t| *t <= by);
            let after = times.iter().any(|t| *t > by);
            if before && after {
                disputed_time = true;
            } else if before && let Some(&t) = times.iter().next() {
                first_on_time = Some(first_on_time.map_or(t, |prior| prior.min(t)));
            }
        }
        if disputed_time {
            conflict(
                conflicts,
                "r.commit_timeliness",
                &timing_proof,
                "Reports of one effect fall on opposite sides of the commit deadline.",
            );
        }
        if let Some(on_time) = first_on_time {
            timely.state = State::Observed;
            timely.finish = Some(on_time);
            timely.unresolved = None;
        } else if ambiguous || disputed_time {
            mark(
                &mut timely,
                State::Conflict,
                "Reconcile the effect time and account records.",
            );
        } else if !closed_by_deadline.is_empty() {
            mark(
                &mut timely,
                State::Failed,
                "Closed coverage shows no intended-account commit by deadline.",
            );
            timely.finish = Some(by);
        }
    }
    (commit, identity, once, timely)
}

fn investigate_r(
    rows: &[&Record],
    conflicts: &mut Vec<Conflict>,
) -> (RReport, Vec<transport::Report>) {
    let original = arrival(rows, Attempt::R, conflicts);
    let start = original.start;
    let terms = select(rows, |r| {
        start.is_none_or(|at| r.at <= at)
            && matches!(
                &r.event,
                Event::Terms {
                    attempt: Attempt::R,
                    ..
                }
            )
    });
    let mut response_limits = BTreeSet::new();
    let mut commit_limits = BTreeSet::new();
    for r in &terms {
        if let Event::Terms {
            response_by,
            commit_by,
            ..
        } = &r.event
        {
            if let Some(d) = response_by {
                response_limits.insert(*d);
            }
            if let Some(d) = commit_by {
                commit_limits.insert(*d);
            }
        }
    }
    let limit = |limits: &BTreeSet<u32>| {
        limits
            .iter()
            .next()
            .copied()
            .filter(|d| limits.len() == 1 && start.is_none_or(|s| *d >= s))
    };
    let deadline = limit(&response_limits);
    let commit_by = limit(&commit_limits);
    if !response_limits.is_empty() && deadline.is_none() {
        conflict(
            conflicts,
            "r.response_deadline",
            &terms,
            "The response deadline is inconsistent.",
        );
    }
    if !commit_limits.is_empty() && commit_by.is_none() {
        conflict(
            conflicts,
            "r.commit_deadline",
            &terms,
            "The commit deadline is inconsistent.",
        );
    }
    let timed = timeout(rows, Attempt::R);
    let timeout = stage(&timed, "Client", "Obtain R's client event.", deadline);
    let breach = select(&timed, |r| deadline.is_some_and(|d| r.at >= d));
    let mut deadline_breach = stage(
        &breach,
        "Service owner",
        "Bind a response deadline and a timed-out attempt.",
        deadline,
    );
    if !breach.is_empty() {
        let mut proof = breach;
        proof.extend(terms.iter().copied());
        deadline_breach.witnesses = ids(&proof);
        deadline_breach.start = start;
    }
    let selected = select(rows, |r| {
        matches!(
            &r.event,
            Event::Dispatch {
                attempt: Attempt::R,
                ..
            }
        )
    });
    let stops = select(rows, |r| {
        selection_end(r, Attempt::R, start)
            .is_some_and(|end| selected.iter().any(|dispatch| dispatch.at >= end))
    });
    let before_arrival = selected
        .iter()
        .any(|d| original.lower.is_some_and(|at| d.at < at));
    let mut dispatch = stage(
        &selected,
        "Proxy",
        "Obtain the attempt bridge for R.",
        deadline,
    );
    let mut corroborated_dispatch = stage(
        &selected,
        "Proxy",
        "Find two independent dispatch observations.",
        deadline,
    );
    let distinct: BTreeSet<_> = selected.iter().map(|r| &r.family).collect();
    if distinct.len() < 2 {
        mark(
            &mut corroborated_dispatch,
            State::Unknown,
            "Find a second independent dispatch observer.",
        );
    }
    let mut bridge = None;
    let mut output = None;
    if let Some(&first) = selected.first() {
        if before_arrival
            || !stops.is_empty()
            || selected
                .iter()
                .any(|r| r.at != first.at || r.event != first.event)
        {
            let mut proof = selected.clone();
            if before_arrival || !stops.is_empty() {
                proof.extend(original.records.iter().copied());
                proof.extend(stops.iter().copied());
            }
            conflict(
                conflicts,
                "r.dispatch",
                &proof,
                "The request bridges disagree or violate an arrival, cancellation or queue bound.",
            );
            dispatch.witnesses = ids(&proof);
            corroborated_dispatch.witnesses = dispatch.witnesses.clone();
            mark(
                &mut dispatch,
                State::Conflict,
                "Reconcile R's request-level bridges.",
            );
            mark(
                &mut corroborated_dispatch,
                State::Conflict,
                "Reconcile R's request-level bridges.",
            );
        } else if let Event::Dispatch {
            exchange,
            output_stream,
            ..
        } = &first.event
        {
            bridge = Some((first, exchange));
            output = Some(output_stream.as_str());
        }
    }
    let handler = bridge.map(|(_, x)| x.member.clone());
    let connection = bridge.map(|(_, x)| x.generation.clone());
    let opens = select(rows, |r| {
        bridge.is_some_and(|(_, x)|
        matches!(&r.event, Event::Established { member, generation } if *member == x.member && *generation == x.generation))
    });
    let mut establishment = stage(
        &opens,
        "Database transport",
        "Verify the establishment of this generation.",
        None,
    );
    let mut pre_existing = establishment.start.zip(start).map(|(at, s)| at < s);
    let bad_open = establishment.start != establishment.finish
        || bridge.is_some_and(|(d, _)| opens.iter().any(|o| o.at > d.at));
    if bad_open {
        let mut proof = opens.clone();
        proof.extend(selected.iter().copied());
        conflict(
            conflicts,
            "r.establishment",
            &proof,
            "This connection generation must exist at dispatch.",
        );
        mark(
            &mut establishment,
            State::Conflict,
            "Reconcile the connection start.",
        );
        establishment.witnesses = ids(&proof);
        pre_existing = None;
    }
    let db = select(rows, |r| {
        bridge.is_some_and(|(_, x)| {
            independent(&selected, r)
                && matches!(&r.event, Event::DatabaseReceipt { exchange } if exchange == x)
        })
    });
    let mut database_receipt = stage(
        &db,
        "Database",
        "Find an independent receipt for the bridged operation.",
        deadline,
    );
    let mut db_proof = Vec::new();
    for r in &db {
        db_proof.extend(support(&selected, r));
    }
    database_receipt.witnesses = ids(&db_proof);
    let bad_db = database_receipt.start != database_receipt.finish
        || bridge.is_some_and(|(d, _)| db.iter().any(|r| r.at < d.at));
    if !db.is_empty() && (bad_db || bad_open) {
        if bad_open {
            db_proof.extend(opens.iter().copied());
        }
        conflict(
            conflicts,
            "r.database_receipt",
            &db_proof,
            "The database receipt must have one time consistent with dispatch and connection establishment.",
        );
        database_receipt.witnesses = ids(&db_proof);
        mark(
            &mut database_receipt,
            State::Conflict,
            "Reconcile the database and dispatch clocks.",
        );
    }
    let timeline = bridge.map(|(d, x)| {
        let mut prerequisites = selected.clone();
        prerequisites.extend(opens.iter().copied());
        prerequisites.extend(db.iter().copied());
        Timeline {
            bridges: selected.clone(),
            exchange: x,
            floor: database_receipt.finish.unwrap_or(d.at).max(d.at),
            prerequisites,
            consistent: !bad_open && !bad_db,
        }
    });
    let transport::ResultSet {
        drop,
        delivery,
        received,
        missing,
        transports,
    } = transport::evaluate(rows, timeline.as_ref(), deadline, conflicts);
    let candidates = select(rows, |r| {
        bridge.is_some_and(|(_, x)|
        matches!(&r.event, Event::Ready { exchange, output_stream } if exchange == x && Some(output_stream.as_str()) == output))
    });
    let mut ready_rows = Vec::new();
    let mut incompatible = Vec::new();
    if let Some(t) = &timeline {
        for r in &candidates {
            if !t.permits(r.at) {
                t.ordering_conflict(&[*r], conflicts, "r.ready");
                incompatible.push(*r);
            } else {
                ready_rows.push(*r);
            }
        }
    }
    let mut ready = stage(
        &ready_rows,
        "Proxy",
        "Obtain a linked, ready output on the same stream.",
        deadline,
    );
    if !incompatible.is_empty() && ready_rows.is_empty() {
        if let Some(t) = &timeline {
            incompatible.extend(t.prerequisites.iter().copied());
        }
        ready.witnesses = ids(&incompatible);
        mark(
            &mut ready,
            State::Conflict,
            "Reconcile the proxy readiness time with the database response.",
        );
    }
    // Preserve a coincidental stall as its own observation, never as an R link.
    let stalls = select(rows, |r| matches!(&r.event, Event::Stall { .. }));
    let mut stall = stage(
        &stalls,
        "Proxy queue",
        "Find independent queue evidence.",
        deadline,
    );
    stall.finish = stalls
        .iter()
        .filter_map(|r| match &r.event {
            Event::Stall { until, .. } => Some(*until),
            _ => None,
        })
        .max();
    let mut cause = Cause::Unresolved;
    let mut cause_witnesses = Vec::new();
    if let (Some(a), Some(by), Some(_)) = (original.no_fallback, deadline, bridge)
        && matches!(
            &a.event,
            Event::Arrival {
                fallback: false,
                ..
            }
        )
        && deadline_breach.state == State::Observed
        && delivery.state != State::Conflict
    {
        'ready: for response in &ready_rows {
            if response.at > by || delivery.finish.is_some_and(|at| at > response.at) {
                continue;
            }
            for q in &stalls {
                if q.at <= response.at
                    && q.family != response.family
                    && independent(&selected, q)
                    && matches!(&q.event, Event::Stall { output_stream, until }
                            if Some(output_stream.as_str()) == output && *until > by)
                {
                    let mut proof = support(&selected, q);
                    proof.extend([a, *response]);
                    proof.extend(terms.iter().copied());
                    proof.extend(timed.iter().copied());
                    cause_witnesses = ids(&proof);
                    cause = Cause::StallPreventedDeadline;
                    break 'ready;
                }
            }
        }
    }
    let (commit, account, exactly_once, commit_timeliness) =
        business(rows, original.account, commit_by, &terms, conflicts);
    (
        RReport {
            outside_scope: false,
            handler,
            connection,
            pre_existing,
            establishment,
            dispatch,
            corroborated_dispatch,
            database_receipt,
            drop,
            delivery,
            received,
            missing,
            timeout,
            ready,
            stall,
            deadline_breach,
            cause,
            cause_witnesses,
            commit,
            commit_timeliness,
            account,
            exactly_once,
        },
        transports,
    )
}

pub fn evaluate(input: &Input) -> Result<Report> {
    ensure!(input.cutoff < DAY, "cutoff must be inside the UTC day");
    if let Some(q) = &input.selection
        && q.scope.context.is_some()
    {
        // A standalone question cannot consume J's records, including
        // apparently matching frontend IDs, derived outcomes or timestamps.
        ensure!(
            input.records.is_empty(),
            "a scoped selection requires an empty outer ledger"
        );
        let mut conflicts = Vec::new();
        let mut t = investigate_t(&[], input.cutoff, &mut conflicts);
        selection::apply(q, input.cutoff, &[], &mut t, &mut conflicts)?;
        let next_steps = t
            .selection
            .as_ref()
            .and_then(|a| a.current.next.as_ref())
            .map(|s| s.request.clone())
            .into_iter()
            .collect();
        return Ok(Report {
            cutoff: input.cutoff,
            t,
            r: RReport::outside(),
            service: Verdict::Hold,
            witnesses: Vec::new(),
            conflicts,
            next_steps,
            transports: Vec::new(),
        });
    }
    ensure!(
        input.incident_compatible(),
        "legacy history requires its original realm and attempt"
    );
    // Freeze the knowledge cut before validation, joining, sorting or counting.
    let mut unique = BTreeMap::new();
    for r in &input.records {
        if !in_scope(r, input.cutoff) || !authorized(r) {
            continue;
        }
        validate(r)?;
        if let Some(previous) = unique.insert(r.id.as_str(), r) {
            ensure!(
                previous == r,
                "one original locator has incompatible records"
            );
        }
    }
    let mut rows: Vec<_> = unique.into_values().collect();
    rows.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    let mut conflicts = Vec::new();
    let mut t = investigate_t(&rows, input.cutoff, &mut conflicts);
    if let Some(q) = &input.selection {
        selection::apply(q, input.cutoff, &rows, &mut t, &mut conflicts)?;
    }
    let (r, transports) = investigate_r(&rows, &mut conflicts);
    // This incident intake contains no positive end-to-end recovery evidence.
    let service = if r.deadline_breach.state == State::Observed
        || [&r.commit, &r.commit_timeliness, &r.account, &r.exactly_once]
            .iter()
            .any(|s| s.state == State::Failed)
    {
        Verdict::Block
    } else {
        Verdict::Hold
    };
    let mut next_steps = Vec::new();
    if r.dispatch.state != State::Observed {
        next_steps.push(
            "Obtain R's attempt bridge to a member, generation, stream and operation.".into(),
        );
    }
    if r.commit.state == State::Unknown || r.exactly_once.state == State::Unknown {
        next_steps.push(
            "Request R's scoped account journal with complete effect and retry coverage.".into(),
        );
    }
    if r.commit_timeliness.state == State::Failed {
        next_steps.push("Have the Orders owner address the missed commit deadline.".into());
    }
    if r.account.state == State::Failed || r.exactly_once.state == State::Failed {
        next_steps
            .push("Have the Orders owner reconcile the linked account and effect records.".into());
    }
    if !conflicts.is_empty() {
        next_steps.push("Reconcile the incompatible witnesses named in each conflict.".into());
    }
    if r.deadline_breach.deadline.is_none() {
        next_steps.push("Obtain the response deadline that applied to R.".into());
    }
    if r.cause == Cause::Unresolved {
        next_steps.push(
            "Trace R's ready output and any independent queue block through its deadline.".into(),
        );
    }
    if let Some(analysis) = &t.selection {
        if let Some(next) = &analysis.current.next {
            next_steps.push(next.request.clone());
        }
    } else if t.handler.is_none() {
        next_steps
            .push("Request T's selection record or authoritative proof of no dispatch.".into());
    }
    next_steps.push("Verify recovery independently with end-to-end service evidence.".into());
    Ok(Report {
        cutoff: input.cutoff,
        t,
        r,
        service,
        transports,
        witnesses: rows.into_iter().cloned().collect(),
        conflicts,
        next_steps,
    })
}

/// Construct raw synthetic inputs only. Neither evaluator reads a scenario name.
pub fn example(name: &str) -> Result<Input> {
    if name == "scoped-selection" {
        return selection::scoped_example();
    }
    if selection::EXAMPLES.contains(&name) {
        return selection::example(name);
    }
    if name == "independent-path" {
        return transport::example();
    }
    use Attempt::{R, S, T};
    use Event::*;
    use Observer as O;
    ensure!(
        matches!(
            name,
            "base"
                | "queued"
                | "withdrawn"
                | "no-drop"
                | "retry"
                | "half"
                | "ack"
                | "linked"
                | "unlinked"
                | "contradiction"
                | "later"
                | "wrong-account"
                | "unrelated"
                | "no-deadline"
        ),
        "unknown historical example"
    );
    let nine = 9 * 3600;
    let cut = nine + 30 * 60;
    let ten = 10 * 3600;
    let when = ten + 10 * 60;
    let retry = matches!(name, "retry" | "half" | "ack" | "linked" | "unlinked");
    let full = ByteRange {
        start: FIRST,
        end: END,
    };
    let exchange = Exchange {
        member: "B".into(),
        generation: "tcp-17".into(),
        stream: "db-4".into(),
        operation: "op-31".into(),
    };
    let member = |name: &str, address: &str| Member {
        name: name.into(),
        address: address.into(),
    };
    let a = member("A", "198.51.100.10");
    let shared = "198.51.100.20";
    let mut records = Vec::new();
    let mut add =
        |id: &str, family: &str, observer: Observer, at: u32, known_at: u32, event: Event| {
            records.push(Record {
                id: id.into(),
                family: family.into(),
                observer,
                case: "J".into(),
                realm: "W".into(),
                service: "Orders".into(),
                at,
                known_at,
                event,
            });
        };
    add(
        "list-before",
        "selection",
        O::Selector,
        0,
        0,
        Members {
            until: cut,
            members: vec![a.clone(), member("C", shared)],
        },
    );
    add(
        "list-after",
        "selection",
        O::Selector,
        cut,
        cut,
        Members {
            until: DAY,
            members: vec![a, member("B", shared)],
        },
    );
    add(
        "t-arrival",
        "client",
        O::Client,
        nine,
        nine,
        Arrival {
            attempt: T,
            account: "account-t".into(),
            fallback: false,
        },
    );
    if name == "queued" {
        add(
            "t-queue",
            "selection",
            O::Selector,
            nine,
            nine,
            QueueLimit {
                attempt: T,
                until: cut + 120,
            },
        );
    } else {
        add(
            "t-cancel",
            "selection",
            O::Selector,
            nine + 60,
            nine + 60,
            Cancelled { attempt: T },
        );
    }
    add(
        "t-timeout",
        "client",
        O::Client,
        nine + 60,
        nine + 60,
        Timeout { attempt: T },
    );
    add(
        "open-17",
        "transport",
        O::Transport,
        ten - 600,
        ten - 600,
        Established {
            member: "B".into(),
            generation: exchange.generation.clone(),
        },
    );
    if name != "no-drop" {
        add(
            "h-0",
            "h-config",
            O::Enforcer,
            ten,
            ten,
            HRule {
                until: if retry { when + 1 } else { DAY },
                revision: "h0".into(),
                action: Action::Deny,
            },
        );
    }
    add(
        "s-effect",
        "owner",
        O::Journal,
        when - 60,
        when - 60,
        Effect {
            attempt: S,
            effect: "effect-s".into(),
            account: "account-s".into(),
        },
    );
    add(
        "monitor-a",
        "monitor",
        O::Monitor,
        when,
        when,
        Monitor {
            member: "A".into(),
            healthy: true,
        },
    );
    add(
        "r-terms",
        "orders-contract",
        O::Contract,
        ten,
        ten,
        Terms {
            attempt: R,
            response_by: (name != "no-deadline").then_some(when + 5),
            commit_by: Some(when + 5),
        },
    );
    add(
        "r-arrival",
        "client",
        O::Client,
        when,
        when,
        Arrival {
            attempt: R,
            account: "account-r".into(),
            fallback: false,
        },
    );
    if name != "withdrawn" {
        add(
            "proxy-31",
            "selector-proxy",
            O::Proxy,
            when,
            when,
            Dispatch {
                attempt: R,
                exchange: exchange.clone(),
                output_stream: "front-9".into(),
            },
        );
    }
    add(
        "db-31",
        "database",
        O::Database,
        when,
        when,
        DatabaseReceipt {
            exchange: exchange.clone(),
        },
    );
    if name != "no-drop" {
        add(
            "discard-31",
            "h-audit",
            O::Enforcer,
            when,
            when,
            Discard {
                exchange: exchange.clone(),
                direction: Direction::Response,
                bytes: full,
                revision: "h0".into(),
            },
        );
    }
    add(
        "r-timeout",
        "client",
        O::Client,
        when + 5,
        when + 5,
        Timeout { attempt: R },
    );
    if retry {
        add(
            "h-1",
            "h-config",
            O::Enforcer,
            when + 1,
            when + 1,
            HRule {
                until: DAY,
                revision: "h1".into(),
                action: Action::Permit,
            },
        );
    }
    if retry || name == "contradiction" {
        let received = |bytes| Received {
            exchange: exchange.clone(),
            direction: Direction::Response,
            bytes,
            crossed_at: when + 2,
        };
        let first = ByteRange {
            start: FIRST,
            end: 1200,
        };
        if name == "ack" {
            add(
                "ack",
                "receiver",
                O::Receiver,
                when + 2,
                when + 2,
                received(None),
            );
        } else {
            add(
                "segment-1",
                "receiver",
                O::Receiver,
                when + 2,
                when + 2,
                received(Some(first)),
            );
            let next = if name == "half" {
                first
            } else {
                ByteRange {
                    start: 1200,
                    end: END,
                }
            };
            add(
                "segment-2",
                "receiver",
                O::Receiver,
                when + 2,
                when + 2,
                received(Some(next)),
            );
        }
    }
    if matches!(name, "linked" | "unlinked") {
        add(
            "proxy-ready",
            "selector-proxy",
            O::Proxy,
            when + 3,
            when + 3,
            Ready {
                exchange,
                output_stream: "front-9".into(),
            },
        );
        add(
            "stall",
            "queue-telemetry",
            O::Queue,
            when + 3,
            when + 6,
            Stall {
                output_stream: if name == "linked" {
                    "front-9"
                } else {
                    "front-11"
                }
                .into(),
                until: when + 6,
            },
        );
    }
    if name == "later" {
        add(
            "late-journal",
            "owner",
            O::Journal,
            when + 1,
            when + 300,
            Effect {
                attempt: R,
                effect: "effect-31".into(),
                account: "account-r".into(),
            },
        );
    }
    if matches!(name, "wrong-account" | "unrelated") {
        add(
            "other-account",
            "owner",
            O::Journal,
            when + 1,
            when + 1,
            Effect {
                attempt: if name == "wrong-account" { R } else { S },
                effect: "effect-87".into(),
                account: "other".into(),
            },
        );
    }
    Ok(Input {
        cutoff: when + if name == "later" { 300 } else { 10 },
        records,
        selection: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(name: &str) -> Report {
        evaluate(&example(name).unwrap()).unwrap()
    }

    #[test]
    fn selection_is_half_open_and_identity_survives_address_reuse() {
        let t = run("base").t;
        assert_eq!(t.candidates, ["A", "C"]);
        assert!(t.candidates_complete && t.no_dispatch_possible && t.handler.is_none());
        assert_eq!((t.start, t.end_exclusive), (Some(32400), Some(32460)));
        let t = run("queued").t;
        assert_eq!(t.candidates, ["A", "B", "C"]);
        assert_eq!(t.windows.len(), 2);
        assert_eq!(t.windows[0].until, 34200);
        assert_eq!(t.windows[1].from, 34200);
        assert_eq!(t.windows[1].until, 34320);
        assert_eq!(
            t.windows[0].members[1].address,
            t.windows[1].members[1].address
        );
        assert_eq!(t.windows[0].members[1].name, "C");
        assert_eq!(t.windows[1].members[1].name, "B");
        assert!(t.handler.is_none() && t.no_dispatch_possible);
    }

    #[test]
    fn timeout_is_not_cancellation_and_missing_lists_are_not_closed() {
        let mut i = example("base").unwrap();
        i.records
            .retain(|r| r.id != "t-cancel" && r.id != "list-after");
        let t = evaluate(&i).unwrap().t;
        assert_eq!(t.end_exclusive, None);
        assert!(!t.candidates_complete);
        assert!(t.no_dispatch_possible);
    }

    #[test]
    fn historical_receipt_does_not_imply_a_commit_or_a_cause() {
        let report = run("base");
        let r = report.r;
        assert_eq!(r.handler.as_deref(), Some("B"));
        assert_eq!(r.connection.as_deref(), Some("tcp-17"));
        assert_eq!(r.pre_existing, Some(true));
        assert_eq!(r.establishment.start, Some(35400));
        for s in [
            &r.dispatch,
            &r.database_receipt,
            &r.drop,
            &r.timeout,
            &r.deadline_breach,
        ] {
            assert_eq!(s.state, State::Observed);
        }
        assert_eq!(report.service, Verdict::Block);
        assert_eq!(r.cause, Cause::Unresolved);
        for s in [&r.delivery, &r.commit, &r.exactly_once] {
            assert_eq!(s.state, State::Unknown);
        }
        let hidden = run("withdrawn");
        assert_eq!(hidden.r.handler, None);
        assert_eq!(hidden.r.timeout.state, State::Observed);
        for s in [
            &hidden.r.dispatch,
            &hidden.r.database_receipt,
            &hidden.r.drop,
            &hidden.r.commit,
        ] {
            assert_eq!(s.state, State::Unknown);
        }
        assert!(
            hidden.next_steps[0].contains("bridge") && hidden.next_steps[1].contains("journal")
        );
        let no_drop = run("no-drop");
        assert_eq!(no_drop.r.database_receipt.state, State::Observed);
        assert_eq!(no_drop.r.drop.state, State::Unknown);
        assert!(
            !no_drop
                .witnesses
                .iter()
                .any(|r| matches!(&r.event, Event::HRule { .. }))
        );
    }

    #[test]
    fn observer_role_and_family_are_not_replaceable_by_copies() {
        let mut i = example("base").unwrap();
        let mut copy = i
            .records
            .iter()
            .find(|r| r.id == "proxy-31")
            .unwrap()
            .clone();
        for id in ["copy-1", "copy-2"] {
            copy.id = id.into();
            i.records.push(copy.clone());
        }
        let r = evaluate(&i).unwrap().r;
        assert_eq!(r.dispatch.state, State::Observed);
        assert_eq!(r.corroborated_dispatch.state, State::Unknown);
        copy.id = "independent".into();
        copy.family = "independent-proxy".into();
        i.records.push(copy);
        assert_eq!(
            evaluate(&i).unwrap().r.corroborated_dispatch.state,
            State::Observed
        );
        let db = i.records.iter_mut().find(|r| r.id == "db-31").unwrap();
        db.observer = Observer::Proxy;
        assert_eq!(
            evaluate(&i).unwrap().r.database_receipt.state,
            State::Unknown
        );
        let mut i = example("base").unwrap();
        i.records
            .iter_mut()
            .find(|r| r.id == "proxy-31")
            .unwrap()
            .realm = "Z".into();
        assert!(evaluate(&i).unwrap().r.handler.is_none());
    }

    #[test]
    fn packet_union_requires_generation_stream_operation_direction_and_payload() {
        let r = run("retry").r;
        assert_eq!(r.drop.state, State::Observed);
        assert_eq!(r.delivery.state, State::Observed);
        assert_eq!(r.delivery.finish, Some(36602));
        assert_eq!(
            r.received,
            [ByteRange {
                start: 1000,
                end: 1400
            }]
        );
        assert!(r.missing.is_empty());
        assert_eq!(r.cause, Cause::Unresolved);
        assert_eq!(
            run("half").r.missing,
            [ByteRange {
                start: 1200,
                end: 1400
            }]
        );
        assert_eq!(
            run("ack").r.missing,
            [ByteRange {
                start: 1000,
                end: 1400
            }]
        );
        for field in 0..5 {
            let mut i = example("retry").unwrap();
            let packet = i.records.iter_mut().find(|r| r.id == "segment-2").unwrap();
            if let Event::Received {
                exchange,
                direction,
                ..
            } = &mut packet.event
            {
                match field {
                    0 => exchange.generation = "new".into(),
                    1 => exchange.stream = "another".into(),
                    2 => exchange.operation = "other".into(),
                    3 => *direction = Direction::Request,
                    _ => exchange.member = "A".into(),
                }
            }
            assert_eq!(
                evaluate(&i).unwrap().r.missing,
                [ByteRange {
                    start: 1200,
                    end: 1400
                }]
            );
        }
    }

    #[test]
    fn blocking_requires_stream_ready_time_independent_stall_and_no_fallback() {
        let linked = run("linked").r;
        assert_eq!(linked.cause, Cause::StallPreventedDeadline);
        assert_eq!(linked.commit.state, State::Unknown);
        assert!(linked.cause_witnesses.iter().any(|id| id == "stall"));
        let other = run("unlinked").r;
        assert_eq!(other.stall.state, State::Observed);
        assert_eq!(other.cause, Cause::Unresolved);
        for change in 0..5 {
            let mut i = example("linked").unwrap();
            for row in &mut i.records {
                match (&mut row.event, change) {
                    (Event::Stall { until, .. }, 0) => *until = 36605,
                    (Event::Stall { .. }, 1) => row.family = "selector-proxy".into(),
                    (
                        Event::Arrival {
                            attempt: Attempt::R,
                            fallback,
                            ..
                        },
                        2,
                    ) => *fallback = true,
                    (Event::Ready { .. }, 3) => row.observer = Observer::Derived,
                    (Event::Terms { response_by, .. }, 4) => *response_by = None,
                    _ => (),
                }
            }
            assert_eq!(evaluate(&i).unwrap().r.cause, Cause::Unresolved);
        }
        let none = run("no-deadline");
        assert_eq!(none.r.timeout.state, State::Observed);
        assert_eq!(none.r.deadline_breach.state, State::Unknown);
        assert_eq!(none.service, Verdict::Hold);
    }

    #[test]
    fn contradictory_h_is_local_and_does_not_credit_impossible_delivery() {
        let report = run("contradiction");
        assert_eq!(report.r.delivery.state, State::Conflict);
        assert!(report.r.received.is_empty());
        assert_eq!(report.r.drop.state, State::Observed);
        assert_eq!(report.r.database_receipt.state, State::Observed);
        assert_eq!(report.r.timeout.state, State::Observed);
        assert!(
            report
                .conflicts
                .iter()
                .any(|c| c.witnesses.iter().any(|id| id == "h-0")
                    && c.witnesses.iter().any(|id| id == "segment-1"))
        );
        let mut i = example("contradiction").unwrap();
        for row in &mut i.records {
            if let Event::Received { exchange, .. } = &mut row.event {
                exchange.operation = "other".into();
            }
        }
        assert!(evaluate(&i).unwrap().conflicts.is_empty());
    }

    #[test]
    fn knowledge_cut_and_owner_journal_are_independent() {
        let mut i = example("later").unwrap();
        let successor = evaluate(&i).unwrap();
        assert_eq!(successor.r.commit.state, State::Observed);
        assert_eq!(successor.r.exactly_once.state, State::Unknown);
        assert_eq!(successor.service, Verdict::Block);
        let base = example("base").unwrap();
        i.cutoff = base.cutoff;
        assert_eq!(evaluate(&i).unwrap(), evaluate(&base).unwrap());
        i.records
            .iter_mut()
            .find(|r| r.id == "late-journal")
            .unwrap()
            .known_at += 900;
        assert_eq!(evaluate(&i).unwrap(), evaluate(&base).unwrap());
        assert_eq!(restricted(&i).unwrap(), restricted(&base).unwrap());
        let wrong = run("wrong-account").r;
        assert_eq!(wrong.account.state, State::Failed);
        assert_eq!(wrong.commit.state, State::Failed);
        assert_eq!(run("unrelated").r.commit.state, State::Unknown);
        let mut i = example("later").unwrap();
        let mut copy = i
            .records
            .iter()
            .find(|r| r.id == "late-journal")
            .unwrap()
            .clone();
        copy.id = "copy".into();
        i.records.push(copy.clone());
        copy.id = "scope".into();
        copy.at = 36900;
        copy.event = Event::JournalClosed {
            attempt: Attempt::R,
            from: 36600,
            through: 36900,
        };
        i.records.push(copy);
        assert_eq!(evaluate(&i).unwrap().r.exactly_once.state, State::Observed);
        i.records
            .retain(|r| r.id != "late-journal" && r.id != "copy");
        assert_eq!(evaluate(&i).unwrap().r.commit.state, State::Failed);
    }

    #[test]
    fn receipt_is_independent_of_hidden_records_and_replay_order() {
        for name in [
            "base",
            "queued",
            "withdrawn",
            "no-drop",
            "retry",
            "half",
            "ack",
            "linked",
            "unlinked",
            "contradiction",
            "later",
            "wrong-account",
            "unrelated",
            "no-deadline",
        ] {
            let mut i = example(name).unwrap();
            let initial = evaluate(&i).unwrap();
            i.records.reverse();
            assert_eq!(evaluate(&i).unwrap(), initial);
            assert_eq!(
                serde_json::to_string(&restricted(&i).unwrap()).unwrap(),
                r#"{"timeout_observed":true}"#
            );
            i.records.retain(|r| r.id != "r-timeout");
            assert!(!restricted(&i).unwrap().timeout_observed);
        }
    }

    #[test]
    fn strict_input_omits_answer_fields() {
        let mut data = serde_json::to_value(example("base").unwrap()).unwrap();
        data["records"][0]["event"]["members"]["answer"] = true.into();
        assert!(serde_json::from_value::<Input>(data).is_err());
        let mut data = serde_json::to_value(example("base").unwrap()).unwrap();
        data["verdict"] = "clear".into();
        assert!(serde_json::from_value::<Input>(data).is_err());
    }

    fn close_journal(i: &mut Input, through: u32) {
        let mut close = i
            .records
            .iter()
            .find(|r| r.id == "late-journal")
            .unwrap()
            .clone();
        close.id = "closed".into();
        close.at = i.cutoff;
        close.known_at = i.cutoff;
        close.event = Event::JournalClosed {
            attempt: Attempt::R,
            from: 36600,
            through,
        };
        i.records.push(close);
    }

    #[test]
    fn closed_deadline_failure_does_not_erase_the_later_commit() {
        let mut i = example("later").unwrap();
        i.records.retain(|r| r.id != "r-timeout");
        i.records
            .iter_mut()
            .find(|r| r.id == "late-journal")
            .unwrap()
            .at = 36606;
        let open = evaluate(&i).unwrap();
        assert_eq!(open.r.commit.state, State::Observed);
        assert_eq!(open.r.commit_timeliness.state, State::Unknown);
        assert_eq!(open.service, Verdict::Hold);
        let mut partial = i.clone();
        close_journal(&mut partial, 36605);
        let partial = evaluate(&partial).unwrap();
        assert_eq!(partial.r.commit_timeliness.state, State::Failed);
        assert_eq!(partial.r.exactly_once.state, State::Unknown);
        close_journal(&mut i, 36900);
        let late = evaluate(&i).unwrap();
        assert_eq!(late.r.commit.state, State::Observed);
        assert_eq!(late.r.commit.finish, Some(36606));
        assert_eq!(late.r.commit_timeliness.state, State::Failed);
        assert_eq!(late.r.commit_timeliness.deadline, Some(36605));
        assert_eq!(late.r.exactly_once.state, State::Observed);
        assert_eq!(late.r.timeout.state, State::Unknown);
        assert_eq!(late.service, Verdict::Block);
        i.records
            .iter_mut()
            .find(|r| r.id == "late-journal")
            .unwrap()
            .at = 36605;
        let edge = evaluate(&i).unwrap();
        assert_eq!(edge.r.commit_timeliness.state, State::Observed);
        assert_eq!(edge.service, Verdict::Hold);
        let mut copy = i
            .records
            .iter()
            .find(|r| r.id == "late-journal")
            .unwrap()
            .clone();
        copy.id = "divergent-copy".into();
        copy.at = 36606;
        i.records.push(copy);
        let disputed = evaluate(&i).unwrap();
        assert_eq!(disputed.r.commit.state, State::Observed);
        assert_eq!(disputed.r.commit_timeliness.state, State::Conflict);
        assert_eq!(disputed.r.exactly_once.state, State::Observed);
    }

    #[test]
    fn delayed_database_receipt_cannot_support_earlier_response_or_stall() {
        let mut i = example("linked").unwrap();
        let db = i.records.iter_mut().find(|r| r.id == "db-31").unwrap();
        db.at = 36604;
        db.known_at = 36604;
        let report = evaluate(&i).unwrap();
        let r = &report.r;
        assert_eq!(r.dispatch.state, State::Observed);
        assert_eq!(r.timeout.state, State::Observed);
        assert_eq!(r.stall.state, State::Observed);
        for s in [&r.drop, &r.delivery, &r.ready] {
            assert_eq!(s.state, State::Conflict);
            assert!(s.witnesses.iter().any(|id| id == "db-31"));
        }
        assert!(r.received.is_empty());
        assert_eq!(r.cause, Cause::Unresolved);
        assert!(r.cause_witnesses.is_empty());
        assert!(
            report
                .conflicts
                .iter()
                .all(|c| c.witnesses.iter().any(|id| id == "db-31"))
        );
        i.records.reverse();
        assert_eq!(evaluate(&i).unwrap(), report);
    }

    #[test]
    fn impossible_open_or_crossing_time_is_local() {
        let mut i = example("linked").unwrap();
        let open = i.records.iter_mut().find(|r| r.id == "open-17").unwrap();
        open.at = 36601;
        open.known_at = 36601;
        let r = evaluate(&i).unwrap().r;
        assert_eq!(r.establishment.state, State::Conflict);
        assert_eq!(r.database_receipt.state, State::Conflict);
        assert_eq!(r.cause, Cause::Unresolved);
        assert_eq!(r.timeout.state, State::Observed);
        let mut i = example("retry").unwrap();
        for r in &mut i.records {
            if let Event::Received { crossed_at, .. } = &mut r.event {
                *crossed_at = 36599;
            }
        }
        let r = evaluate(&i).unwrap().r;
        assert_eq!(r.delivery.state, State::Conflict);
        assert_eq!(r.drop.state, State::Observed);
        assert_eq!(r.database_receipt.state, State::Observed);
    }

    #[test]
    fn lexical_family_order_cannot_decide_a_join() {
        for family in ["database", "h-audit", "receiver", "queue-telemetry"] {
            for name in ["base", "linked"] {
                for id in ["a", "z"] {
                    let mut i = example(name).unwrap();
                    let mut copy = i
                        .records
                        .iter()
                        .find(|r| r.id == "proxy-31")
                        .unwrap()
                        .clone();
                    copy.id = id.into();
                    copy.family = family.into();
                    i.records.push(copy);
                    let report = evaluate(&i).unwrap();
                    assert_eq!(report.r.database_receipt.state, State::Observed);
                    assert_eq!(report.r.drop.state, State::Observed);
                    if family == "database" {
                        assert!(!report.r.database_receipt.witnesses.iter().any(|w| w == id));
                    }
                    if name == "linked" {
                        assert_eq!(report.r.delivery.state, State::Observed);
                        assert_eq!(report.r.cause, Cause::StallPreventedDeadline);
                    }
                    i.records.reverse();
                    assert_eq!(evaluate(&i).unwrap(), report);
                }
            }
        }
        let mut i = example("base").unwrap();
        i.records
            .iter_mut()
            .find(|r| r.id == "proxy-31")
            .unwrap()
            .family = "database".into();
        assert_eq!(
            evaluate(&i).unwrap().r.database_receipt.state,
            State::Unknown
        );
    }

    #[test]
    fn timeout_uses_the_same_permitted_clock_in_both_views() {
        let mut i = example("base").unwrap();
        i.records
            .iter_mut()
            .find(|r| r.id == "r-timeout")
            .unwrap()
            .at = 36599;
        assert_eq!(evaluate(&i).unwrap().r.timeout.state, State::Unknown);
        assert!(!restricted(&i).unwrap().timeout_observed);
        i.records
            .iter_mut()
            .find(|r| r.id == "r-timeout")
            .unwrap()
            .at = 36600;
        assert_eq!(evaluate(&i).unwrap().r.timeout.state, State::Observed);
        let permitted = restricted(&i).unwrap();
        assert!(permitted.timeout_observed);
        i.records
            .retain(|r| r.id == "r-arrival" || r.id == "r-timeout");
        for r in &mut i.records {
            if let Event::Arrival {
                account, fallback, ..
            } = &mut r.event
            {
                *account = "other".into();
                *fallback = true;
            }
        }
        assert_eq!(restricted(&i).unwrap(), permitted);
        i.records.retain(|r| r.id == "r-timeout");
        assert_eq!(restricted(&i).unwrap(), permitted);
    }
}
