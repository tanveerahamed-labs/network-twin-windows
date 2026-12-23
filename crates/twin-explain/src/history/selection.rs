//! High-resolution selection for the Orders frontend or a separate,
//! explicitly scoped attempt. Eligibility and address ownership are separate
//! predicates. A scoped proxy bridge is the only positive dispatch evidence.
//!
//! The query and each observation declare precision in nanoseconds. A point
//! is exact and an interval gives all possible ticks with its upper endpoint
//! excluded. Precision is source metadata, never a rounding instruction.
//! The inclusive knowledge cutoff pins the legacy ledger to one UTC day.
//! The optional earlier cut is replayed from the same original records.
//! The case, scope and observer role are checked at each cut.
use super::{Attempt, Conflict, Event, Input, Observer, Record, State, TReport};
use crate::{fingerprint, valid_id};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::Ipv4Addr,
};

const SECOND: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * SECOND;
// Intake is bounded independently of workload visibility. Apply the
// smaller profile budget only after the observer, cut, scope and locator.
const MAX_INTAKE: usize = 1024;
const MAX_RECORDS: usize = 96;
const MAX_IDENTITIES: usize = 32;

/// Canonical signed decimal strings keep epoch ticks exact across JSON
/// readers that otherwise round integers beyond 2^53.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Ns(pub i64);
impl From<Ns> for String {
    fn from(ns: Ns) -> Self {
        ns.0.to_string()
    }
}
impl TryFrom<String> for Ns {
    type Error = &'static str;
    fn try_from(raw: String) -> Result<Self, Self::Error> {
        let value = raw
            .parse::<i64>()
            .map_err(|_| "expected a signed UTC nanosecond tick")?;
        if raw == value.to_string() {
            Ok(Self(value))
        } else {
            Err("noncanonical UTC tick")
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interval {
    pub from_ns: Ns,
    pub until_ns: Ns,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Time {
    Point(Ns),
    Interval(Interval),
}
impl Time {
    // A point remains a point, including at a validity boundary. A one-tick
    // interval remains an interval unless intersected with an actual point.
    fn first(self) -> Ns {
        match self {
            Self::Point(t) => t,
            Self::Interval(i) => i.from_ns,
        }
    }
    fn last(self) -> Option<Ns> {
        match self {
            Self::Point(t) => Some(t),
            Self::Interval(i) => (i.from_ns < i.until_ns).then(|| Ns(i.until_ns.0 - 1)),
        }
    }
    fn contains(self, t: Ns) -> bool {
        match self {
            Self::Point(p) => p == t,
            Self::Interval(i) => i.from_ns <= t && t < i.until_ns,
        }
    }
    /// A witness can arrive much later than the event it observed. It
    /// cannot move a dispatch into the future relative to observation.
    fn observed_by(self, at: Ns) -> Option<Self> {
        if self.first() > at {
            return None;
        }
        Some(match self {
            Self::Point(_) => self,
            Self::Interval(i) => Self::Interval(Interval {
                from_ns: i.from_ns,
                until_ns: i.until_ns.min(Ns(at.0.saturating_add(1))),
            }),
        })
    }
    fn intersection(self, other: Self) -> Option<Self> {
        match (self, other) {
            (Self::Point(t), interval) | (interval, Self::Point(t)) => {
                interval.contains(t).then_some(Self::Point(t))
            }
            (Self::Interval(a), Self::Interval(b)) => {
                let from_ns = a.from_ns.max(b.from_ns);
                let until_ns = a.until_ns.min(b.until_ns);
                (from_ns < until_ns).then_some(Self::Interval(Interval { from_ns, until_ns }))
            }
        }
    }
    fn split(self, boundaries: impl Iterator<Item = Interval>) -> Vec<Self> {
        let Self::Interval(i) = self else {
            return vec![self];
        };
        let mut cuts = BTreeSet::from([i.from_ns, i.until_ns]);
        for record in boundaries {
            for tick in [record.from_ns, record.until_ns] {
                if self.contains(tick) {
                    cuts.insert(tick);
                }
            }
        }
        let ticks: Vec<_> = cuts.into_iter().collect();
        ticks
            .windows(2)
            .map(|p| {
                Self::Interval(Interval {
                    from_ns: p[0],
                    until_ns: p[1],
                })
            })
            .collect()
    }
}

/// The issuer owns this namespace. The same tenant or attempt text under
/// a different issuer does not grant a compatible identity.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    pub issuer: String,
    pub tenant: String,
    pub case: String,
    pub service: String,
    pub attempt_namespace: String,
}
impl Context {
    fn valid(&self) -> bool {
        [
            &self.issuer,
            &self.tenant,
            &self.case,
            &self.service,
            &self.attempt_namespace,
        ]
        .into_iter()
        .all(|s| valid_id(s))
    }
}

/// A missing context selects the original case J. A supplied context
/// starts an isolated question with its own frontend and attempt facts.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<Context>,
    pub network: String,
    pub realm: String,
    pub routing_instance: String,
    pub stage: String,
    pub adc: String,
    pub partition: String,
    pub pool: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub issuer: String,
    pub entity: String,
    pub incarnation: String,
}
impl Identity {
    fn valid(&self) -> bool {
        [&self.issuer, &self.entity, &self.incarnation]
            .into_iter()
            .all(|s| valid_id(s))
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub revision: String,
    /// Identity of the previous revision of this predicate. Replacing a
    /// validity slice never erases evidence outside that slice.
    pub supersedes: Option<String>,
    pub valid: Interval,
    pub closed: bool,
    pub identities: Vec<Identity>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Fact {
    Arrival {
        attempt: String,
        at_ns: Ns,
    },
    Timeout {
        attempt: String,
        at_ns: Ns,
    },
    Cancelled {
        attempt: String,
        at_ns: Ns,
    },
    Eligible(Revision),
    Ownership {
        address: Ipv4Addr,
        list: Revision,
    },
    /// A proxy observed the destination. The selection time may be
    /// uncertain even when this event's existence is beyond doubt.
    Dispatch {
        attempt: String,
        time: Time,
        address: Ipv4Addr,
        generation: String,
        stream: String,
        operation: String,
        identity: Option<Identity>,
    },
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub id: String,
    pub family: String,
    pub observer: Observer,
    pub scope: Scope,
    pub observed_ns: Ns,
    pub known_ns: Ns,
    pub precision_ns: u32,
    pub fact: Fact,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub scope: Scope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt: Option<String>,
    pub time: Time,
    pub precision_ns: u32,
    pub cutoff_ns: Ns,
    pub prior_cutoff_ns: Option<Ns>,
    pub records: Vec<Observation>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosedAlternatives {
    /// Union and intersection of the closed claims only. Positive subsets
    /// cannot invalidate an exclusion common to all closed witnesses.
    pub any: Vec<Identity>,
    pub every: Vec<Identity>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slice {
    pub time: Time,
    pub identities: Vec<Identity>,
    pub complete: bool,
    pub witnesses: Vec<String>,
    pub superseded: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disputed_closed: Option<ClosedAlternatives>,
}

impl Slice {
    fn closed_empty(&self) -> bool {
        (self.complete && self.identities.is_empty())
            || self
                .disputed_closed
                .as_ref()
                .is_some_and(|v| v.any.is_empty())
    }
    fn excludes(&self, id: &Identity) -> bool {
        (self.complete && !self.identities.contains(id))
            || self
                .disputed_closed
                .as_ref()
                .is_some_and(|v| !v.any.contains(id))
    }
    fn disputes(&self, id: &Identity) -> bool {
        self.disputed_closed
            .as_ref()
            .is_some_and(|v| v.any.contains(id) && !v.every.contains(id))
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Population {
    pub windows: Vec<Slice>,
    pub possible: Vec<Identity>,
    /// Absent when no universal assertion is justified.
    pub necessary: Option<Vec<Identity>>,
    pub complete: bool,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attribution {
    pub dispatch: State,
    pub bridges: Vec<String>,
    pub time: Option<Time>,
    pub address: Option<Ipv4Addr>,
    pub ownership: Option<Population>,
    /// Explicit claims stay inspectable even when contradicted by a lease
    /// or a closed roster. They are distinct from a verified handler.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reported_identities: Vec<Identity>,
    /// Simultaneous owner and roster slices on which this dispatch is
    /// still possible. The supplied clock bound remains in time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub feasible_windows: Vec<Time>,
    /// Incarnations supported by a bridge, consistent with the owner and
    /// selector evidence during at least one common instant.
    pub candidates: Vec<Identity>,
    pub candidates_complete: bool,
    pub handler: Option<Identity>,
    pub identity_state: State,
    pub witnesses: Vec<String>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub owner: String,
    pub request: String,
    pub stop_when: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub cutoff_ns: Ns,
    pub feasible: Option<Time>,
    pub arrival_ns: Option<Ns>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timeout_ns: Vec<Ns>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub timeout_witnesses: Vec<String>,
    /// Authoritative cancellation or queue limit, excluding the endpoint.
    /// Knowledge time and a client timeout never synthesize such a bound.
    pub selection_until_ns: Option<Ns>,
    pub frontend: Vec<Record>,
    pub observations: Vec<Observation>,
    pub eligible: Population,
    pub no_dispatch_possible: bool,
    pub actual: Attribution,
    pub conflicts: Vec<Conflict>,
    pub next: Option<Request>,
    /// Binds this answer to the evidence visible at this exact knowledge cut.
    pub answer_id: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Analysis {
    pub scope: Scope,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attempt: Option<String>,
    pub time: Time,
    pub precision_ns: u32,
    pub current: Finding,
    pub previous: Option<Finding>,
}

fn valid_precision(p: u32) -> bool {
    (1..=1_000_000_000).contains(&p)
}

impl Observation {
    fn revision(&self, address: Option<Ipv4Addr>) -> Option<&Revision> {
        match &self.fact {
            Fact::Eligible(list) if address.is_none() => Some(list),
            Fact::Ownership { address: a, list } if address == Some(*a) => Some(list),
            _ => None,
        }
    }
    fn authoritative(&self, query: &Query) -> bool {
        let requested = query.attempt.as_deref();
        match (&self.fact, self.observer) {
            (Fact::Eligible(_), Observer::Selector)
            | (Fact::Ownership { .. }, Observer::Identity) => true,
            (
                Fact::Arrival { attempt, .. } | Fact::Timeout { attempt, .. },
                Observer::Client | Observer::Frontend,
            )
            | (Fact::Cancelled { attempt, .. }, Observer::Selector) => {
                requested == Some(attempt.as_str())
            }
            (Fact::Dispatch { attempt, .. }, Observer::Proxy) => {
                requested.unwrap_or("t") == attempt
            }
            _ => false,
        }
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            valid_id(&self.id)
                && valid_id(&self.family)
                && valid_precision(self.precision_ns)
                && self.observed_ns <= self.known_ns,
            "invalid selection observation"
        );
        match &self.fact {
            Fact::Arrival { attempt, at_ns }
            | Fact::Timeout { attempt, at_ns }
            | Fact::Cancelled { attempt, at_ns } => ensure!(
                valid_id(attempt) && *at_ns <= self.observed_ns,
                "invalid scoped frontend event"
            ),
            Fact::Eligible(list) | Fact::Ownership { list, .. } => {
                ensure!(
                    list.valid.from_ns < list.valid.until_ns
                        && valid_id(&list.revision)
                        && list
                            .supersedes
                            .as_ref()
                            .is_none_or(|r| valid_id(r) && *r != list.revision)
                        && list.identities.len() <= MAX_IDENTITIES
                        && list.identities.iter().all(Identity::valid)
                        && list.identities.iter().collect::<BTreeSet<_>>().len()
                            == list.identities.len(),
                    "invalid selection revision"
                );
            }
            Fact::Dispatch {
                time,
                generation,
                stream,
                operation,
                identity,
                ..
            } => {
                ensure!(
                    time.first() <= self.observed_ns
                        && time.last().is_some()
                        && [generation, stream, operation]
                            .into_iter()
                            .all(|s| valid_id(s))
                        && identity.as_ref().is_none_or(Identity::valid),
                    "invalid timed proxy bridge"
                );
            }
        }
        Ok(())
    }
}

/// Resolve a revision chain locally to one predicate and address. Supersession
/// must be explicit. Newer observation or ingestion time alone changes nothing.
fn population(
    observations: &[Observation],
    domain: Option<Time>,
    address: Option<Ipv4Addr>,
    conflicts: &mut Vec<Conflict>,
) -> Result<Population> {
    let lists: Vec<_> = observations
        .iter()
        .filter_map(|o| o.revision(address).map(|r| (o, r)))
        .collect();
    let mut by_revision = BTreeMap::new();
    for (_, r) in &lists {
        if let Some(old) = by_revision.insert(&r.revision, *r) {
            ensure!(
                old.supersedes == r.supersedes,
                "incompatible supersession links"
            );
        }
    }
    for r in by_revision.values() {
        let mut chain = BTreeSet::new();
        let mut parent = r.supersedes.as_ref();
        while let Some(id) = parent {
            ensure!(
                chain.insert(id) && *id != r.revision,
                "cyclic selection revisions"
            );
            parent = by_revision.get(id).and_then(|v| v.supersedes.as_ref());
        }
    }

    let mut windows = Vec::new();
    let mut possible = BTreeSet::new();
    let mut common: Option<BTreeSet<Identity>> = None;
    let mut complete = domain.is_some();
    for time in domain
        .map(|d| d.split(lists.iter().map(|(_, l)| l.valid)))
        .unwrap_or_default()
    {
        let covering: Vec<_> = lists
            .iter()
            .copied()
            .filter(|(_, r)| Time::Interval(r.valid).contains(time.first()))
            .collect();
        // Each replacement edge must be valid on this same slice.
        // If A, B and C all cover it, C -> B and B -> A suppress both
        // predecessors. An expired B cannot extend B -> A into C's era.
        let replaced: BTreeSet<_> = covering
            .iter()
            .filter_map(|(_, r)| r.supersedes.as_ref())
            .collect();
        let mut witnesses = Vec::new();
        let mut superseded = Vec::new();
        let mut known = BTreeSet::new();
        let mut closed = Vec::new();
        for (o, r) in covering {
            if replaced.contains(&r.revision) {
                superseded.push(o.id.clone());
                continue;
            }
            witnesses.push(o.id.clone());
            known.extend(r.identities.iter().cloned());
            if r.closed {
                closed.push(r);
            }
        }
        // A positive subset cannot disprove absence unless there is also
        // an explicit closed list. Two closed lists must agree as sets.
        let disputed = closed.iter().any(|r| r.identities.len() != known.len());
        if disputed {
            conflicts.push(Conflict {
                predicate: if address.is_some() {
                    "t.ownership"
                } else {
                    "t.eligible"
                }
                .into(),
                witnesses: witnesses.clone(),
                detail: "Incompatible claims about the same validity slice.".into(),
            });
        }
        let disputed_closed = disputed.then(|| {
            let any: BTreeSet<_> = closed
                .iter()
                .flat_map(|r| r.identities.iter().cloned())
                .collect();
            let every = any
                .iter()
                .filter(|id| closed.iter().all(|r| r.identities.contains(id)))
                .cloned()
                .collect();
            ClosedAlternatives {
                any: any.into_iter().collect(),
                every,
            }
        });
        let closed = !closed.is_empty() && !disputed;
        complete &= closed;
        possible.extend(known.iter().cloned());
        if let Some(s) = &mut common {
            s.retain(|x| known.contains(x));
        } else {
            common = Some(known.clone());
        }
        windows.push(Slice {
            time,
            identities: known.into_iter().collect(),
            complete: closed,
            witnesses,
            superseded,
            disputed_closed,
        });
    }
    Ok(Population {
        windows,
        possible: possible.into_iter().collect(),
        necessary: common.filter(|_| complete).map(|v| v.into_iter().collect()),
        complete,
    })
}

fn attribution(
    observations: &[Observation],
    feasible: Option<Time>,
    eligible: &Population,
    bound_proof: &[String],
    conflicts: &mut Vec<Conflict>,
) -> Result<Attribution> {
    let mut bridges = Vec::new();
    let mut time = feasible;
    let mut destinations = BTreeSet::new();
    let mut direct = BTreeSet::new();
    for o in observations {
        if let Fact::Dispatch {
            time: t,
            address,
            generation,
            stream,
            operation,
            identity,
            ..
        } = &o.fact
        {
            bridges.push(o.id.clone());
            time = time
                .and_then(|d| d.intersection(*t))
                .and_then(|d| d.observed_by(o.observed_ns));
            destinations.insert((*address, generation, stream, operation));
            direct.extend(identity.iter().cloned());
        }
    }
    let mut actual = Attribution {
        dispatch: State::Unknown,
        witnesses: bridges.clone(),
        bridges,
        time: None,
        address: None,
        ownership: None,
        reported_identities: direct.iter().cloned().collect(),
        feasible_windows: Vec::new(),
        candidates: Vec::new(),
        candidates_complete: false,
        handler: None,
        identity_state: State::Unknown,
    };
    if actual.bridges.is_empty() {
        return Ok(actual);
    }
    if time.is_none() || destinations.len() != 1 {
        if time.is_none() {
            actual.witnesses.extend(bound_proof.iter().cloned());
            actual.witnesses.sort();
        }
        conflicts.push(Conflict {
            predicate: "t.dispatch".into(),
            witnesses: actual.witnesses.clone(),
            detail: "No common dispatch time, address, generation, stream and operation fits the attempt.".into(),
        });
        actual.dispatch = State::Conflict;
        actual.identity_state = State::Conflict;
        return Ok(actual);
    }
    actual.dispatch = State::Observed;
    actual.time = time;
    actual.address = destinations.first().map(|(a, ..)| *a);
    let owners = population(observations, time, actual.address, conflicts)?;
    let direct: Vec<_> = direct.into_iter().collect();
    let mut support = actual.witnesses.into_iter().collect::<BTreeSet<_>>();
    support.extend(bound_proof.iter().cloned());
    let mut admissible = BTreeSet::new();
    let mut undisputed = BTreeSet::new();
    let mut open_ownership = false;
    // Conjoin constraints at a common tick. A closed empty roster removes
    // that slice even when the owner ledger there is absent. Conversely a
    // singleton roster cannot stand in for missing address ownership.
    for w in &owners.windows {
        support.extend(w.witnesses.iter().cloned());
        for roster in &eligible.windows {
            let Some(window) = w.time.intersection(roster.time) else {
                continue;
            };
            if roster.closed_empty() || w.closed_empty() {
                if roster.closed_empty() {
                    support.extend(roster.witnesses.iter().cloned());
                }
                continue;
            }
            let unknown_owner = direct.is_empty() && !w.complete && w.disputed_closed.is_none();
            open_ownership |= unknown_owner;
            let mut admitted = unknown_owner;
            let candidates = if direct.is_empty() {
                &w.identities
            } else {
                &direct
            };
            for candidate in candidates {
                if roster.excludes(candidate) || roster.disputes(candidate) {
                    support.extend(roster.witnesses.iter().cloned());
                }
                if w.excludes(candidate) || roster.excludes(candidate) {
                    continue;
                }
                admitted = true;
                admissible.insert(candidate.clone());
                if !w.disputes(candidate) && !roster.disputes(candidate) {
                    undisputed.insert(candidate.clone());
                }
            }
            if admitted {
                actual.feasible_windows.push(window);
            }
        }
    }
    let disputed = direct.len() > 1
        || actual.feasible_windows.is_empty()
        || (!open_ownership && undisputed.is_empty());
    actual.witnesses = support.into_iter().collect();
    actual.candidates_complete = !open_ownership && !disputed && admissible == undisputed;
    actual.candidates = admissible.into_iter().collect();
    if disputed {
        actual.identity_state = State::Conflict;
        conflicts.push(Conflict {
            predicate: "t.handler".into(),
            witnesses: actual.witnesses.clone(),
            detail: "Reconcile the request bridge with the time-valid incarnation evidence.".into(),
        });
    } else if actual.candidates_complete && actual.candidates.len() == 1 {
        actual.identity_state = State::Observed;
        actual.handler = actual.candidates.first().cloned();
    }
    actual.ownership = Some(owners);
    Ok(actual)
}

fn request(actual: &Attribution, eligible: &Population, conflicts: &[Conflict]) -> Option<Request> {
    let (owner, request, stop_when) = if !conflicts.is_empty() {
        (
            "Evidence owner",
            "Reconcile the incompatible attempt witnesses at the cited times.",
            "Stop until the scoped clocks, identities and coverage agree.",
        )
    } else if actual.dispatch != State::Observed {
        (
            "Selecting proxy",
            "Request the attempt bridge or authoritative proof of no dispatch.",
            "Stop at the evidence request. Eligibility alone cannot identify the handler.",
        )
    } else if actual.handler.is_none() {
        (
            "Selecting proxy and identity owner",
            "Obtain the selected principal or refine its dispatch clock and the scoped address leases.",
            "Stop until one incarnation is supported throughout the remaining dispatch times.",
        )
    } else if !eligible.complete {
        (
            "Selector",
            "Obtain the missing closed eligibility lists for this selection window.",
            "Stop until every selection time has a consistent list.",
        )
    } else {
        return None;
    };
    Some(Request {
        owner: owner.into(),
        request: request.into(),
        stop_when: stop_when.into(),
    })
}

fn as_of(q: &Query, rows: &[&Record], day: i64, cutoff: Ns) -> Result<Finding> {
    let tick = |seconds: u32| Ns(day + i64::from(seconds) * SECOND);
    let mut frontend = Vec::new();
    let mut arrivals = BTreeSet::new();
    let mut selection_until_ns: Option<Ns> = None;
    let mut timeout_records = Vec::new();
    let mut arrival_proof = Vec::new();
    let mut bound_proof = Vec::new();
    let known_rows = super::select(rows, |r| tick(r.known_at) <= cutoff);
    let start = super::arrival(&known_rows, Attempt::T, &mut Vec::new()).start;
    for r in known_rows {
        match &r.event {
            Event::Arrival {
                attempt: Attempt::T,
                ..
            } => {
                arrivals.insert(tick(r.at));
                arrival_proof.push(r.id.clone());
            }
            Event::Timeout {
                attempt: Attempt::T,
            } => timeout_records.push((tick(r.at), r.id.clone())),
            Event::Cancelled {
                attempt: Attempt::T,
            }
            | Event::QueueLimit {
                attempt: Attempt::T,
                ..
            } => {
                let Some(until) = super::selection_end(r, Attempt::T, start) else {
                    continue;
                };
                let end = tick(until);
                selection_until_ns = Some(selection_until_ns.map_or(end, |t| t.min(end)));
                bound_proof.push(r.id.clone());
            }
            Event::Dispatch {
                attempt: Attempt::T,
                ..
            }
            | Event::Members { .. } => {
                anyhow::bail!("use scoped selection records for all T lists and dispatches")
            }
            _ => continue,
        }
        frontend.push(r.clone());
    }
    let mut unique = BTreeMap::new();
    for o in &q.records {
        if o.known_ns > cutoff || o.scope != q.scope || !o.authoritative(q) {
            continue;
        }
        o.validate()?;
        ensure!(
            !rows
                .iter()
                .any(|r| tick(r.known_at) <= cutoff && r.id == o.id),
            "ambiguous selection locator"
        );
        if let Some(old) = unique.insert(&o.id, o) {
            ensure!(old == o, "incompatible records at one selection locator");
        }
        ensure!(
            unique.len() <= MAX_RECORDS,
            "selection visible record limit"
        );
    }
    let mut observations: Vec<_> = unique.into_values().cloned().collect();
    let mut identities = BTreeSet::new();
    for observation in &mut observations {
        if let Fact::Eligible(list) | Fact::Ownership { list, .. } = &mut observation.fact {
            list.identities.sort();
            identities.extend(list.identities.iter().cloned());
        }
    }
    // Limit the amplification from intersecting overlapping snapshots.
    ensure!(identities.len() <= 128, "selection identity limit");
    for o in &observations {
        match o.fact {
            Fact::Arrival { at_ns, .. } => {
                arrivals.insert(at_ns);
                arrival_proof.push(o.id.clone());
            }
            Fact::Timeout { at_ns, .. } => timeout_records.push((at_ns, o.id.clone())),
            Fact::Cancelled { at_ns, .. } => {
                selection_until_ns = Some(selection_until_ns.map_or(at_ns, |t| t.min(at_ns)));
                bound_proof.push(o.id.clone());
            }
            _ => (),
        }
    }
    let mut conflicts = Vec::new();
    if arrivals.len() > 1 {
        conflicts.push(Conflict {
            predicate: "t.arrival".into(),
            witnesses: arrival_proof.clone(),
            detail: "The frontend clocks disagree about this attempt's arrival.".into(),
        });
    }
    let lower = arrivals.last().copied().unwrap_or(Ns(day));
    timeout_records.retain(|(t, _)| *t >= lower);
    let mut timeout_ns: Vec<_> = timeout_records.iter().map(|(at, _)| *at).collect();
    timeout_ns.sort_unstable();
    timeout_ns.dedup();
    let mut timeout_witnesses: Vec<_> = timeout_records.into_iter().map(|(_, id)| id).collect();
    timeout_witnesses.sort();
    let domain = Time::Interval(Interval {
        from_ns: lower,
        until_ns: selection_until_ns.unwrap_or(Ns(cutoff.0 + 1)),
    });
    let feasible = q.time.intersection(domain);
    bound_proof.extend(arrival_proof);
    bound_proof.sort();
    if feasible.is_none() {
        conflicts.push(Conflict {
            predicate: "t.selection_time".into(),
            witnesses: bound_proof.clone(),
            detail: "The requested selection time falls outside the known attempt bounds.".into(),
        });
    }
    let eligible = population(&observations, feasible, None, &mut conflicts)?;
    let actual = attribution(
        &observations,
        feasible,
        &eligible,
        if feasible == Some(q.time) {
            &[]
        } else {
            &bound_proof
        },
        &mut conflicts,
    )?;
    let next = request(&actual, &eligible, &conflicts);
    let mut answer = Finding {
        cutoff_ns: cutoff,
        feasible,
        arrival_ns: arrivals.first().copied().filter(|_| arrivals.len() == 1),
        timeout_ns,
        timeout_witnesses,
        selection_until_ns,
        frontend,
        observations,
        eligible,
        no_dispatch_possible: feasible.is_some() && actual.dispatch == State::Unknown,
        actual,
        conflicts,
        next,
        answer_id: String::new(),
    };
    answer.answer_id = fingerprint(&(&q.scope, &q.attempt, q.time, q.precision_ns, &answer))?;
    Ok(answer)
}

pub(super) fn apply(
    q: &Query,
    cutoff: u32,
    rows: &[&Record],
    t: &mut TReport,
    conflicts: &mut Vec<Conflict>,
) -> Result<()> {
    ensure!(
        match (&q.scope.context, &q.attempt) {
            (None, None) => q.scope.realm == "W",
            (Some(context), Some(attempt)) =>
                context.valid() && valid_id(attempt) && valid_id(&q.scope.realm) && rows.is_empty(),
            _ => false,
        } && [
            &q.scope.network,
            &q.scope.routing_instance,
            &q.scope.stage,
            &q.scope.adc,
            &q.scope.partition,
            &q.scope.pool
        ]
        .into_iter()
        .all(|s| valid_id(s)),
        "invalid selection scope"
    );
    ensure!(
        q.records.len() <= MAX_INTAKE && valid_precision(q.precision_ns),
        "selection limits"
    );
    let day = q
        .cutoff_ns
        .0
        .checked_sub(q.cutoff_ns.0.rem_euclid(DAY))
        .ok_or_else(|| anyhow::anyhow!("UTC day underflow"))?;
    ensure!(
        day.checked_add(DAY).is_some() && (q.cutoff_ns.0 - day) / SECOND == i64::from(cutoff),
        "the knowledge cut must agree with the UTC day and ledger second"
    );
    ensure!(
        q.time.first().0 >= day && q.time.last().is_some_and(|end| end <= q.cutoff_ns),
        "invalid retrospective selection time"
    );
    let previous = if let Some(prior) = q.prior_cutoff_ns {
        ensure!(
            prior < q.cutoff_ns && q.time.last().is_some_and(|end| end <= prior),
            "prior cutoff must follow the question and precede the current cut"
        );
        Some(as_of(q, rows, day, prior)?)
    } else {
        None
    };
    let current = as_of(q, rows, day, q.cutoff_ns)?;
    conflicts.extend(current.conflicts.iter().cloned());
    // The legacy projection has no tick fields. Never round or manufacture
    // a seconds-wide window. Resolve full keys only in the typed analysis.
    t.windows.clear();
    let identities: BTreeSet<_> = current
        .eligible
        .possible
        .iter()
        .chain(&current.actual.candidates)
        .chain(&current.actual.reported_identities)
        .collect();
    let mut counts = BTreeMap::<&str, usize>::new();
    for id in identities {
        *counts.entry(&id.incarnation).or_default() += 1;
    }
    let label = |id: &Identity| {
        if counts.get(id.incarnation.as_str()).is_some_and(|n| *n > 1) {
            format!("{}/{}/{}", id.issuer, id.entity, id.incarnation)
        } else {
            id.incarnation.clone()
        }
    };
    t.candidates = current.eligible.possible.iter().map(&label).collect();
    t.necessary = current
        .eligible
        .necessary
        .iter()
        .flatten()
        .map(&label)
        .collect();
    t.candidates_complete = current.eligible.complete;
    t.no_dispatch_possible = current.no_dispatch_possible;
    t.handler = current.actual.handler.as_ref().map(label);
    if q.scope.context.is_some() {
        t.timeout.witnesses = current.timeout_witnesses.clone();
        if !t.timeout.witnesses.is_empty() {
            t.timeout.state = State::Observed;
            t.timeout.unresolved = None;
        } else {
            t.timeout.unresolved = Some("Obtain the scoped frontend timeout event.".into());
        }
    }
    t.dispatch.state = current.actual.dispatch;
    t.dispatch.witnesses = current.actual.bridges.clone();
    t.dispatch.unresolved = (current.actual.dispatch != State::Observed).then(|| {
        current.next.as_ref().map_or_else(
            || "Obtain the proxy bridge.".to_string(),
            |n| n.request.clone(),
        )
    });
    t.selection = Some(Analysis {
        scope: q.scope.clone(),
        attempt: q.attempt.clone(),
        time: q.time,
        precision_ns: q.precision_ns,
        current,
        previous,
    });
    Ok(())
}

pub(super) const EXAMPLES: &[&str] = &[
    "selection-point",
    "selection-tick",
    "selection-crossing",
    "address-window",
    "address-before",
    "address-after",
];

pub(super) fn example(name: &str) -> Result<Input> {
    let mut input = super::example("queued")?;
    input
        .records
        .retain(|r| !matches!(r.event, Event::Members { .. }));
    if name == "selection-point" {
        input.records.push(Record {
            id: "selector-cancel".into(),
            family: "selection".into(),
            observer: Observer::Selector,
            case: "J".into(),
            realm: "W".into(),
            service: "Orders".into(),
            at: 34201,
            known_at: 34201,
            event: Event::Cancelled {
                attempt: Attempt::T,
            },
        });
    }
    let day = 20_000 * DAY;
    let tick = |second: u32| Ns(day + i64::from(second) * SECOND);
    let prior = tick(input.cutoff);
    let late = matches!(name, "address-before" | "address-after");
    let before = tick(9 * 3600);
    let transition = Ns(tick(9 * 3600 + 30 * 60).0 + 107);
    let after = tick(9 * 3600 + 32 * 60);
    let time = match name {
        "selection-point" => Time::Point(transition),
        "selection-tick" => Time::Interval(Interval {
            from_ns: transition,
            until_ns: Ns(transition.0 + 1),
        }),
        _ => Time::Interval(Interval {
            from_ns: Ns(transition.0 - 2),
            until_ns: Ns(transition.0 + 3),
        }),
    };
    let scope = Scope {
        context: None,
        network: "warehouse".into(),
        realm: "W".into(),
        routing_instance: "orders-vrf".into(),
        stage: "proxy-upstream".into(),
        adc: "adc-1".into(),
        partition: "orders".into(),
        pool: "active".into(),
    };
    let identity = |entity: &str, incarnation: &str| Identity {
        issuer: "workload-owner".into(),
        entity: entity.into(),
        incarnation: incarnation.into(),
    };
    let stable = identity("worker-east", "east-v1");
    let address = Ipv4Addr::new(198, 51, 100, 20);
    let mut records = Vec::new();
    for (suffix, from_ns, until_ns, member) in [
        (
            "before",
            before,
            transition,
            identity("worker-west", "west-v1"),
        ),
        (
            "after",
            transition,
            after,
            identity("worker-west", "west-v2"),
        ),
    ] {
        for (source, observer) in [
            ("roster", Observer::Selector),
            ("leases", Observer::Identity),
        ] {
            let id = format!("{source}-{suffix}");
            let mut list = Revision {
                revision: id.clone(),
                supersedes: (suffix == "after").then(|| format!("{source}-before")),
                valid: Interval { from_ns, until_ns },
                closed: true,
                identities: vec![member.clone()],
            };
            let fact = if observer == Observer::Selector {
                list.identities.insert(0, stable.clone());
                Fact::Eligible(list)
            } else {
                Fact::Ownership { address, list }
            };
            records.push(Observation {
                id,
                family: source.into(),
                observer,
                scope: scope.clone(),
                observed_ns: from_ns,
                known_ns: from_ns,
                precision_ns: 1,
                fact,
            });
        }
    }
    if late || name == "address-window" {
        records.push(Observation {
            id: "proxy-destination".into(),
            family: "request-audit".into(),
            observer: Observer::Proxy,
            scope: scope.clone(),
            observed_ns: after,
            known_ns: if late { Ns(prior.0 + 1) } else { after },
            precision_ns: 1,
            fact: Fact::Dispatch {
                attempt: "t".into(),
                time: if late { Time::Point(transition) } else { time },
                address,
                generation: "tcp-upstream-14".into(),
                stream: "stream-6".into(),
                operation: "order-t".into(),
                identity: None,
            },
        });
    }
    let successor = name == "address-after";
    input.selection = Some(Query {
        scope,
        attempt: None,
        time,
        precision_ns: 1,
        cutoff_ns: if successor { Ns(prior.0 + 1) } else { prior },
        prior_cutoff_ns: successor.then_some(prior),
        records,
    });
    Ok(input)
}

pub(super) fn scoped_example() -> Result<Input> {
    let mut input = example("address-after")?;
    input.records.clear();
    let q = input
        .selection
        .as_mut()
        .ok_or_else(|| anyhow::anyhow!("missing time question"))?;
    let scope = Scope {
        context: Some(Context {
            issuer: "training-authority".into(),
            tenant: "harbor".into(),
            case: "inventory-review".into(),
            service: "Inventory".into(),
            attempt_namespace: "warehouse-requests".into(),
        }),
        network: "inventory-lab".into(),
        realm: "east".into(),
        routing_instance: "blue".into(),
        stage: "proxy-upstream".into(),
        adc: "inventory-adc".into(),
        partition: "inventory".into(),
        pool: "active".into(),
    };
    let attempt = "inventory-request-54".to_string();
    q.scope = scope.clone();
    q.attempt = Some(attempt.clone());
    for o in &mut q.records {
        o.scope = scope.clone();
        if let Fact::Dispatch {
            attempt: target,
            operation,
            ..
        } = &mut o.fact
        {
            target.clone_from(&attempt);
            *operation = "lookup-inventory".into();
        }
    }
    let start = q.time.first().0;
    let mut add = |id: &str, observer, at: i64, fact| {
        q.records.push(Observation {
            id: id.into(),
            family: format!("{id}-source"),
            observer,
            scope: scope.clone(),
            observed_ns: Ns(at),
            known_ns: Ns(at + 17),
            precision_ns: 1,
            fact,
        });
    };
    add(
        "client-arrival",
        Observer::Client,
        start - 500_000_000,
        Fact::Arrival {
            attempt: attempt.clone(),
            at_ns: Ns(start - 500_000_000),
        },
    );
    add(
        "client-timeout",
        Observer::Frontend,
        start - 100_000_000,
        Fact::Timeout {
            attempt: attempt.clone(),
            at_ns: Ns(start - 100_000_000),
        },
    );
    add(
        "selector-stop",
        Observer::Selector,
        start + 500_000_000,
        Fact::Cancelled {
            attempt,
            at_ns: Ns(start + 500_000_000),
        },
    );
    Ok(input)
}
