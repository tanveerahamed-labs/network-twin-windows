//! Optional selector evidence for a single service attempt. The profile pins
//! the authoritative namespace and UTC day independently of the supplied
//! question. A selector can bound *when* dispatch was possible without
//! claiming that it occurred. Only the history solver interprets revisions,
//! uncertain dispatch times and address ownership.
//!
//! A joined handler additionally requires an original bridge in both ledgers,
//! an exact generation and stream, and an issuer-qualified principal at event
//! time. These checks cannot change a service receipt or a journal verdict.
use super::{
    AttemptKey, AttemptOutcome, Event, Fact, Input, Observer, Origin, RequestOutcome, Role,
};
use crate::{
    Verdict,
    history::{self, selection as clock},
    valid_id,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod examples;
mod join;
pub use examples::example;
#[cfg(test)]
mod tests;

const SECOND: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * SECOND;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Authority {
    pub utc_day_ns: clock::Ns,
    /// Its context issuer names the service's direct selector observer.
    pub scope: clock::Scope,
    /// Direct observer authorized to bind member incarnations to principals.
    pub identity_issuer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Witness {
    /// Original locator of the time bound, distinct from a proxy bridge.
    pub id: String,
    pub observer: String,
    pub service_scope: super::Scope,
    pub listener: String,
    pub rule: String,
    pub interval: clock::Interval,
    pub precision_ns: u32,
    pub observed_ns: clock::Ns,
    pub known_ns: clock::Ns,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub key: AttemptKey,
    pub witness: Witness,
    /// Standalone selection only. The legacy incident ledger must be empty.
    pub history: history::Input,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Attributed,
    NoDispatch,
    Unresolved,
    Conflict,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Issue {
    SelectionConflict,
    CacheConflict,
    ClockConflict,
    BridgeConflict,
    IdentityConflict,
    UnverifiedAcceptance,
    MissingPreciseBridge,
    MissingServiceBridge,
    UnresolvedServiceDispatch,
    MissingCommonLocator,
    UnknownIncarnation,
    UnverifiedIssuer,
    UnverifiedTuple,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub key: AttemptKey,
    pub authority: Authority,
    pub witness: Witness,
    /// Standalone selector findings, including any original, earlier cut.
    /// Its attribution is local to that ledger, independent of the join below.
    pub selection: clock::Analysis,
    pub status: Status,
    pub no_dispatch_possible: bool,
    pub handler: Option<clock::Identity>,
    pub issues: Vec<Issue>,
    /// Service evidence only. Selector locators stay in the typed analysis.
    pub service_witnesses: Vec<String>,
}

/// Bound total intake before cloning, matching, or replay at either cut.
/// Visibility, deduplication and per-query identity limits stay in history.
pub fn bounds(input: &Input) -> Result<()> {
    ensure!(input.dispatch_windows.len() <= 16, "dispatch window limit");
    let mut records = 0;
    for window in &input.dispatch_windows {
        ensure!(
            window.history.records.is_empty(),
            "dispatch requires a standalone selection"
        );
        if let Some(query) = &window.history.selection {
            ensure!(query.records.len() <= 96, "dispatch observation limit");
            records += query.records.len();
            ensure!(records <= 192, "aggregate dispatch observation limit");
            for observation in &query.records {
                if let clock::Fact::Eligible(list) | clock::Fact::Ownership { list, .. } =
                    &observation.fact
                {
                    ensure!(list.identities.len() <= 32, "dispatch revision limit");
                }
            }
        }
    }
    Ok(())
}

impl Authority {
    // The checked, day-aligned origin and validated service seconds keep
    // arithmetic in range, including the exclusive end of the final second.
    fn tick(&self, second: u32) -> clock::Ns {
        clock::Ns(self.utc_day_ns.0 + i64::from(second) * SECOND)
    }

    fn validate(&self, input: &Input) -> Result<&clock::Context> {
        let context = self
            .scope
            .context
            .as_ref()
            .context("dispatch requires an explicit issuer and case")?;
        let profile = &input.profile;
        ensure!(
            self.utc_day_ns.0.rem_euclid(DAY) == 0
                && self.utc_day_ns.0.checked_add(DAY).is_some()
                && context.tenant == profile.scope.tenant
                && context.service == profile.scope.service
                && self.scope.pool == profile.pool
                && valid_id(&self.identity_issuer),
            "dispatch authority does not bind this UTC day and service"
        );
        Ok(context)
    }

    fn covers(&self, observer: &Observer, interval: clock::Interval) -> bool {
        observer.from <= observer.through
            && observer.through < 86_400
            && self.tick(observer.from) <= interval.from_ns
            && interval.until_ns <= self.tick(observer.through + 1)
    }

    fn active(&self, observer: &Observer, instant: clock::Ns) -> bool {
        observer.from <= observer.through
            && observer.through < 86_400
            && self.tick(observer.from) <= instant
            && instant < self.tick(observer.through + 1)
    }
}

fn direct(source: &Observer, input: &Input, role: Role) -> bool {
    source.scope == input.profile.scope
        && source.origin == Origin::Direct
        && source.roles.contains(&role)
        && super::present(&[&source.family, &source.acquisition, &source.failure_domain])
}

impl Window {
    /// The authority for each source is limited to *its* event times.
    /// Acquisition and knowledge times can be later. The selector's window
    /// cannot lend its authority to a cancellation or a frontend timeout.
    fn admitted(
        &self,
        input: &Input,
        authority: &Authority,
        o: &clock::Observation,
        cutoff: clock::Ns,
    ) -> bool {
        if o.known_ns > cutoff || o.scope != authority.scope {
            return false;
        }
        let selector = self.witness.observer.as_str();
        let (observer, role) = match &o.fact {
            clock::Fact::Eligible(_)
            | clock::Fact::Cancelled { .. }
            | clock::Fact::Dispatch { .. } => (Some(selector), Role::Dispatch),
            clock::Fact::Ownership { .. } => {
                (Some(authority.identity_issuer.as_str()), Role::Identity)
            }
            clock::Fact::Arrival { .. } => (None, Role::Frontend),
            clock::Fact::Timeout { .. } => (None, Role::Timeout),
        };
        input.observers.iter().any(|source| {
            observer.is_none_or(|id| id == source.id)
                && o.family == source.family
                && direct(source, input, role)
                && authority.tick(source.known_at) <= cutoff
                && match &o.fact {
                    clock::Fact::Arrival { at_ns, .. }
                    | clock::Fact::Timeout { at_ns, .. }
                    | clock::Fact::Cancelled { at_ns, .. } => authority.active(source, *at_ns),
                    clock::Fact::Dispatch { time, .. } => match time {
                        clock::Time::Point(at) => authority.active(source, *at),
                        clock::Time::Interval(i) => authority.covers(source, *i),
                    },
                    clock::Fact::Eligible(list) | clock::Fact::Ownership { list, .. } => {
                        // Keep the original revision intact. Never stretch a
                        // source's authority by clipping its clocks in place.
                        let span = clock::Interval {
                            from_ns: self.witness.interval.from_ns.max(list.valid.from_ns),
                            until_ns: self.witness.interval.until_ns.min(list.valid.until_ns),
                        };
                        span.from_ns < span.until_ns && authority.covers(source, span)
                    }
                }
        })
    }

    fn replay<'a>(
        &self,
        input: &Input,
        authority: &Authority,
        issuer: &str,
        requests: &'a [RequestOutcome],
    ) -> Result<(&'a AttemptOutcome, clock::Analysis)> {
        let w = &self.witness;
        let q = self
            .history
            .selection
            .as_ref()
            .context("missing dispatch time question")?;
        let attempt = requests
            .iter()
            .flat_map(|r| &r.attempts)
            .find(|a| a.key == self.key)
            .context("dispatch key does not identify a service attempt")?;
        // A clock record carries the attempt name within its issuer namespace.
        // If two service operations reuse that name, a guessed join is unsafe.
        ensure!(
            requests
                .iter()
                .flat_map(|r| &r.attempts)
                .filter(|a| a.id == self.key.attempt)
                .count()
                == 1,
            "ambiguous dispatch attempt in this namespace"
        );
        ensure!(
            w.service_scope == input.profile.scope
                && w.listener == input.profile.listener
                && w.rule == input.profile.rule
                && w.observer == issuer
                && valid_id(&w.id)
                && q.scope == authority.scope
                && q.attempt.as_ref() == Some(&self.key.attempt),
            "dispatch witness, authority, and attempt scope disagree"
        );
        ensure!(
            self.history.cutoff == input.cutoff
                && q.cutoff_ns == authority.tick(input.cutoff)
                && q.time == clock::Time::Interval(w.interval)
                && q.precision_ns == w.precision_ns
                && w.interval.from_ns < w.interval.until_ns
                && authority.tick(attempt.start) <= w.interval.from_ns
                && w.interval.until_ns <= authority.tick(attempt.finish + 1)
                && authority.utc_day_ns <= w.observed_ns
                && w.observed_ns <= w.known_ns
                && w.known_ns <= q.prior_cutoff_ns.unwrap_or(q.cutoff_ns),
            "dispatch interval or clock outside the bound service attempt"
        );
        let selector = input
            .observers
            .iter()
            .find(|o| o.id == issuer)
            .context("missing dispatch authority")?;
        ensure!(
            direct(selector, input, Role::Dispatch)
                && authority.covers(selector, w.interval)
                && authority.active(selector, w.observed_ns)
                && authority.tick(selector.known_at) <= q.prior_cutoff_ns.unwrap_or(q.cutoff_ns),
            "unqualified dispatch authority"
        );
        // Filter before interpreting revisions, cancellation or identity.
        // The native solver still checks observer roles, attempt and clock
        // semantics. Replay the earlier cut with its own authority registry.
        let solve = |cutoff, prior| -> Result<clock::Analysis> {
            let mut filtered = q.clone();
            filtered.prior_cutoff_ns = prior;
            filtered
                .records
                .retain(|o| self.admitted(input, authority, o, cutoff));
            history::evaluate(&history::Input {
                cutoff: input.cutoff,
                records: vec![],
                selection: Some(filtered),
            })?
            .t
            .selection
            .context("missing selection analysis")
        };
        let mut selection = solve(q.cutoff_ns, None)?;
        if let Some(prior) = q.prior_cutoff_ns {
            selection.previous = solve(prior, Some(prior))?.previous;
        }
        Ok((attempt, selection))
    }
}

pub(super) fn evaluate(
    input: &Input,
    all: &[&Event],
    requests: &[RequestOutcome],
) -> Result<Vec<Report>> {
    if input.dispatch_windows.is_empty() {
        return Ok(Vec::new());
    }
    let authority = input
        .profile
        .dispatch_authority
        .as_ref()
        .context("missing dispatch authority profile")?;
    let context = authority.validate(input)?;
    let mut seen = BTreeSet::new();
    let mut ids = BTreeSet::new();
    let mut observations = BTreeMap::new();
    let mut reports = Vec::new();
    for window in &input.dispatch_windows {
        // A different day is a malformed envelope, not a late observation
        // from the current service day. Reject rebasing before cutting.
        ensure!(
            authority.utc_day_ns <= window.witness.known_ns
                && window.witness.known_ns < authority.tick(86_400),
            "dispatch witness belongs to a different UTC day"
        );
        if window.witness.known_ns > authority.tick(input.cutoff) {
            continue;
        }
        ensure!(
            seen.insert(&window.key)
                && ids.insert(&window.witness.id)
                && !input.events.iter().any(|e| e.id == window.witness.id),
            "duplicate dispatch attempt or witness"
        );
        let (attempt, selection) = window.replay(input, authority, &context.issuer, requests)?;
        for record in &selection.current.observations {
            if let Some(previous) = observations.insert(record.id.clone(), record.clone()) {
                ensure!(
                    previous == *record,
                    "incompatible records at one dispatch locator"
                );
            }
        }
        reports.push(join::reconcile(window, authority, attempt, selection, all));
    }
    ensure!(
        ids.iter().all(|id| !observations.contains_key(*id)),
        "dispatch witness aliases a selector record"
    );
    reports.sort_by(|a, b| a.key.cmp(&b.key));
    Ok(reports)
}
