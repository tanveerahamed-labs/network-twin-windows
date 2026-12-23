//! Synthetic, single-day service observations for §§23–24A, 36B and R118.
//! Times and coverage intervals are closed UTC seconds in the same day.
//! The input profile and observer registry are scenario assumptions. No trust
//! decision here authenticates an export or establishes a live service fact.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::Verdict;
use Verdict::{Block, Clear, Hold};

mod business;
pub mod dispatch;
mod eligibility;
pub(crate) mod payload;
mod replies;
mod scenarios;

pub use business::{Coverage, Delivery, PartitionCoverage, TimeRange, Transaction};
pub use eligibility::EligibilityWindow;
pub use replies::ResponseOrigin;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Input {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dispatch_windows: Vec<dispatch::Window>,
    pub cutoff: u32,
    pub profile: Profile,
    pub requests: Vec<Request>,
    pub members: Vec<Member>,
    pub observers: Vec<Observer>,
    pub events: Vec<Event>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub tenant: String,
    pub service: String,
    pub environment: String,
    pub cohort: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_authority: Option<dispatch::Authority>,
    pub scope: Scope,
    pub listener: String,
    pub rule: String,
    pub pool: String,
    pub supports_connection_reuse: bool,
    pub journal_partitions: Vec<String>,
    pub queue: String,
    pub owner: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub id: String,
    /// Optional synthetic identity only. The operation key never supplies it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_payload_id: Option<String>,
    pub operation: String,
    pub idempotency_scope: String,
    pub principal: String,
    pub account: String,
    pub target: String,
    /// Last admissible commit second, independently of retry and fulfillment.
    pub deadline: u32,
    pub retry_until: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconcile_until: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fulfillment_deadline: Option<u32>,
    pub attempts: Vec<Attempt>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Attempt {
    pub id: String,
    pub client_incarnation: String,
    pub frontend_connection: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frontend_generation: Option<String>,
    pub stream: String,
    pub start: u32,
    pub finish: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct AttemptKey {
    pub request: String,
    pub operation: String,
    pub idempotency_scope: String,
    pub attempt: String,
    pub client_incarnation: String,
    pub frontend_connection: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frontend_generation: Option<String>,
    pub stream: String,
}

impl Request {
    fn key(&self, a: &Attempt) -> AttemptKey {
        AttemptKey {
            request: self.id.clone(),
            operation: self.operation.clone(),
            idempotency_scope: self.idempotency_scope.clone(),
            attempt: a.id.clone(),
            client_incarnation: a.client_incarnation.clone(),
            frontend_connection: a.frontend_connection.clone(),
            frontend_generation: a.frontend_generation.clone(),
            stream: a.stream.clone(),
        }
    }
}

// A modeled candidate is never an observation of an actual dispatch.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub scope: Scope,
    pub identity: Identity,
    pub pool: String,
    pub rule: String,
    pub from: u32,
    pub through: u32,
    pub known_at: u32,
    pub enabled: bool,
    pub healthy: bool,
    pub draining: bool,
    pub policy_permits: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub member: String,
    pub incarnation: String,
    pub principal: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct Peer {
    pub identity: Identity,
    pub connection: String,
    /// Legacy records use a generation-specific connection name. An explicit
    /// generation never aliases a legacy record or another incarnation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generation: Option<String>,
    pub translated_tuple: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Frontend,
    Identity,
    Dispatch,
    Exchange,
    Cache,
    BackendCache,
    Reply,
    Timeout,
    Commit,
    Coverage,
    Fulfillment,
    FulfillmentCoverage,
    Acceptance,
    Availability,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Direct,
    Forwarded,
    Prediction,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Observer {
    pub id: String,
    pub family: String,
    pub acquisition: String,
    pub failure_domain: String,
    pub origin: Origin,
    pub scope: Scope,
    pub roles: Vec<Role>,
    pub from: u32,
    pub through: u32,
    pub known_at: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReplySource {
    Frontend,
    Upstream,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Gap {
    Denied,
    Missing,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub id: String,
    pub observer: String,
    pub scope: Scope,
    // Closed interval expressing uncertainty in event time, in UTC day seconds.
    pub at: u32,
    pub latest: u32,
    pub known_at: u32,
    pub fact: Fact,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Fact {
    Accepted {
        key: AttemptKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payload_id: Option<String>,
        listener: String,
        retry_of: Option<String>,
    },
    Identity {
        identity: Identity,
        from: u32,
        through: u32,
    },
    Bridge {
        key: AttemptKey,
        listener: String,
        rule: String,
        exchange: String,
        peer: Peer,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stream: Option<String>,
    },
    Exchange {
        exchange: String,
        peer: Peer,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stream: Option<String>,
    },
    CacheOnly {
        key: AttemptKey,
        status: u16,
    },
    /// A backend-side cache hit, independent of the frontend status and
    /// independent of whether the referenced transaction actually committed.
    BackendCache {
        key: AttemptKey,
        peer: Peer,
        exchange: String,
        stream: String,
        transaction: String,
        status: u16,
    },
    Reply {
        key: AttemptKey,
        source: ReplySource,
        status: u16,
    },
    Timeout {
        key: AttemptKey,
    },
    Unavailable {
        key: AttemptKey,
        role: Role,
        cause: Gap,
    },
    Commit {
        key: AttemptKey,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        payload_id: Option<String>,
        principal: String,
        account: String,
        target: String,
        partition: String,
        transaction: String,
        /// Only a direct journal observation can identify the effect producer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        producer: Option<Identity>,
    },
    Seal {
        operation: String,
        idempotency_scope: String,
        principal: String,
        account: String,
        target: String,
        partition: String,
        from: u32,
        through: u32,
    },
    Fulfilled {
        operation: String,
        idempotency_scope: String,
        principal: String,
        account: String,
        queue: String,
        transaction: String,
    },
    FulfillmentSeal {
        operation: String,
        idempotency_scope: String,
        principal: String,
        account: String,
        target: String,
        queue: String,
        from: u32,
        through: u32,
    },
    AcceptedByOwner {
        operation: String,
        idempotency_scope: String,
        owner: String,
    },
}

impl Fact {
    fn operation(&self) -> Option<(&str, &str)> {
        if let Some(key) = self.key() {
            return Some((&key.operation, &key.idempotency_scope));
        }
        match self {
            Self::Seal {
                operation,
                idempotency_scope,
                ..
            }
            | Self::Fulfilled {
                operation,
                idempotency_scope,
                ..
            }
            | Self::FulfillmentSeal {
                operation,
                idempotency_scope,
                ..
            }
            | Self::AcceptedByOwner {
                operation,
                idempotency_scope,
                ..
            } => Some((operation, idempotency_scope)),
            _ => None,
        }
    }

    fn role(&self) -> Role {
        match self {
            Self::Accepted { .. } => Role::Frontend,
            Self::Identity { .. } => Role::Identity,
            Self::Bridge { .. } => Role::Dispatch,
            Self::Exchange { .. } => Role::Exchange,
            Self::CacheOnly { .. } => Role::Cache,
            Self::BackendCache { .. } => Role::BackendCache,
            Self::Reply { .. } => Role::Reply,
            Self::Timeout { .. } => Role::Timeout,
            Self::Commit { .. } => Role::Commit,
            Self::Seal { .. } => Role::Coverage,
            Self::Fulfilled { .. } => Role::Fulfillment,
            Self::FulfillmentSeal { .. } => Role::FulfillmentCoverage,
            Self::AcceptedByOwner { .. } => Role::Acceptance,
            Self::Unavailable { .. } => Role::Availability,
        }
    }

    fn key(&self) -> Option<&AttemptKey> {
        match self {
            Self::Accepted { key, .. }
            | Self::Bridge { key, .. }
            | Self::CacheOnly { key, .. }
            | Self::BackendCache { key, .. }
            | Self::Reply { key, .. }
            | Self::Timeout { key }
            | Self::Commit { key, .. }
            | Self::Unavailable { key, .. } => Some(key),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Report {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dispatch_windows: Vec<dispatch::Report>,
    pub cutoff: u32,
    pub scope: Scope,
    /// Only qualified as-of events. Each claim references these event IDs.
    pub observations: Vec<Observation>,
    pub requests: Vec<RequestOutcome>,
    pub backend_connections: Vec<ConnectionUse>,
    pub unassigned_exchanges: Vec<String>,
    pub excluded: Vec<Exclusion>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub event: Event,
    /// An operation-scoped observation can only join this request. Untied
    /// identities and exchanges still require a supporting causal bridge.
    pub request: Option<String>,
    pub family: String,
    pub acquisition: String,
    pub failure_domain: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ConnectionUse {
    pub peer: Peer,
    pub exchanges: Vec<String>,
    pub attempts: Vec<String>,
    pub bindings: Vec<StreamBinding>,
    pub witnesses: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(deny_unknown_fields)]
pub struct StreamBinding {
    pub exchange: String,
    pub stream: Option<String>,
    pub attempt: Option<AttemptKey>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Exclusion {
    pub id: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub verdict: Verdict,
    pub reason: String,
    pub witnesses: Vec<String>,
    pub next_action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RequestOutcome {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_payload_id: Option<String>,
    /// Equality for the recorded attempts and effects, independent of closure.
    #[serde(default = "payload::unasked")]
    pub payload_identity: Claim,
    /// The operation's effect and the separate payload requirement.
    #[serde(default = "payload::hold")]
    pub payload_bound_effect: Verdict,
    pub operation: String,
    pub idempotency_scope: String,
    pub principal: String,
    pub account: String,
    pub target: String,
    pub deadline: u32,
    pub retry_until: u32,
    pub reconcile_until: Option<u32>,
    pub fulfillment_deadline: Option<u32>,
    pub operation_evidence: Vec<String>,
    pub eligible: Vec<String>,
    pub eligible_basis: String,
    pub eligible_possible: Vec<String>,
    pub attempts: Vec<AttemptOutcome>,
    pub server_effect: Claim,
    /// Existential matches stay independent of wrong effects and uniqueness.
    pub matching_effect: Claim,
    pub matching_by_deadline: Claim,
    pub effect: Claim,
    pub journal: Claim,
    pub journal_coverage: Coverage,
    pub deadline_coverage: Coverage,
    pub exactly_once: Claim,
    pub distinct_commits: Vec<String>,
    pub duplicate_reports: usize,
    pub transactions: Vec<Transaction>,
    pub deliveries: Vec<Delivery>,
    pub fulfillment_observed: Claim,
    pub fulfillment_coverage: Option<Coverage>,
    pub fulfillment: Claim,
    pub owner_acceptance: Claim,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AttemptOutcome {
    pub id: String,
    pub key: AttemptKey,
    pub start: u32,
    pub finish: u32,
    pub eligible: Vec<String>,
    pub eligible_basis: String,
    pub eligible_possible: Vec<String>,
    pub eligible_whole_window: Vec<String>,
    pub eligibility_windows: Vec<EligibilityWindow>,
    pub dispatch_window: Option<TimeRange>,
    pub eligible_at_dispatch: Option<Vec<String>>,
    pub dispatch_membership: Claim,
    pub dispatch: Claim,
    pub corroboration: Claim,
    pub member: Option<String>,
    pub connection: Option<String>,
    pub exchange: Option<String>,
    pub backend_stream: Option<String>,
    pub peer: Option<Peer>,
    pub response: Claim,
    pub reply_observed: Claim,
    pub response_origin: Option<ResponseOrigin>,
    pub backend_cache: Claim,
    pub cached_transaction: Option<String>,
    pub cached_effect_link: Claim,
    pub producer: Option<String>,
    pub status: Option<u16>,
    pub timeout: Claim,
    pub retry: Claim,
    pub retry_of: Option<String>,
    pub principal: Claim,
    pub account: Claim,
    pub server_effect: Claim,
}

fn sorted<T: Ord>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    items
        .into_iter()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn claim(verdict: Verdict, reason: &str, events: &[&Event], action: &str) -> Claim {
    Claim {
        verdict,
        reason: reason.into(),
        witnesses: sorted(events.iter().map(|e| e.id.clone())),
        next_action: action.into(),
    }
}

fn present(values: &[&str]) -> bool {
    values.iter().all(|s| !s.trim().is_empty())
}

fn valid_identity(i: &Identity) -> bool {
    present(&[&i.member, &i.incarnation, &i.principal])
}

fn validate(input: &Input) -> Result<()> {
    payload::bounds(input)?;
    let p = &input.profile;
    let s = &p.scope;
    ensure!(
        input.cutoff < 86_400,
        "cutoff must be a second in the UTC day"
    );
    ensure!(
        present(&[
            &s.tenant,
            &s.service,
            &s.environment,
            &s.cohort,
            &p.listener,
            &p.rule,
            &p.pool,
            &p.queue,
            &p.owner
        ]),
        "incomplete service scope"
    );
    let unique = |ids: Vec<&str>| present(&ids) && ids.len() == sorted(ids.iter()).len();
    ensure!(
        !p.journal_partitions.is_empty()
            && unique(p.journal_partitions.iter().map(String::as_str).collect()),
        "invalid journal partitions"
    );
    ensure!(
        unique(input.events.iter().map(|e| e.id.as_str()).collect()),
        "invalid event IDs"
    );
    ensure!(
        unique(input.observers.iter().map(|o| o.id.as_str()).collect()),
        "invalid observer IDs"
    );
    ensure!(
        !input.requests.is_empty()
            && unique(input.requests.iter().map(|r| r.id.as_str()).collect()),
        "invalid request IDs"
    );
    ensure!(
        input.requests.len() <= 32
            && input.events.len() <= 512
            && input.members.len() <= 128
            && input.observers.len() <= 128
            && input
                .requests
                .iter()
                .map(|r| r.attempts.len())
                .sum::<usize>()
                <= 512
            && p.journal_partitions.len() <= 128,
        "service scope too large"
    );
    let mut operations = BTreeSet::new();
    for r in &input.requests {
        ensure!(
            unique(r.attempts.iter().map(|a| a.id.as_str()).collect()),
            "attempt IDs must be unique within each operation"
        );
        ensure!(
            operations.insert((&r.operation, &r.idempotency_scope)),
            "each operation must group all of its attempts"
        );
        ensure!(
            present(&[
                &r.operation,
                &r.idempotency_scope,
                &r.principal,
                &r.account,
                &r.target
            ]) && !r.attempts.is_empty(),
            "incomplete operation"
        );
        ensure!(
            r.deadline < 86_400
                && r.retry_until < 86_400
                && r.reconcile_until
                    .is_none_or(|t| t < 86_400 && t >= r.retry_until)
                && r.fulfillment_deadline
                    .is_none_or(|t| t < 86_400 && r.attempts.iter().any(|a| a.start <= t)),
            "invalid operation horizon"
        );
        for a in &r.attempts {
            ensure!(
                present(&[&a.client_incarnation, &a.frontend_connection, &a.stream])
                    && a.frontend_generation
                        .as_deref()
                        .is_none_or(|s| present(&[s]))
                    && a.start <= a.finish
                    && a.finish <= r.retry_until,
                "invalid attempt window"
            );
        }
        ensure!(
            r.attempts.iter().any(|a| a.start <= r.deadline),
            "deadline precedes operation"
        );
    }
    Ok(())
}

fn exclusion(input: &Input, e: &Event) -> Option<&'static str> {
    let p = &input.profile;
    let Some(o) = input.observers.iter().find(|o| o.id == e.observer) else {
        return Some("unknown observer");
    };
    if e.scope != p.scope || o.scope != p.scope {
        return Some("outside the service scope");
    }
    if e.at > e.latest
        || e.latest > e.known_at
        || e.known_at > input.cutoff
        || o.known_at > input.cutoff
        || o.from > e.at
        || o.through < e.latest
        || o.through >= 86_400
    {
        return Some("outside the event, observer or knowledge window");
    }
    if !present(&[&o.family, &o.acquisition, &o.failure_domain])
        || !o.roles.contains(&e.fact.role())
    {
        return Some("observer lacks qualification for this fact");
    }
    match o.origin {
        Origin::Prediction => return Some("a prediction cannot witness a service event"),
        Origin::Forwarded => return Some("forwarded copy requires its original family record"),
        Origin::Direct => {}
    }
    if let Some(key) = e.fact.key() {
        let Some(r) = input.requests.iter().find(|r| r.id == key.request) else {
            return Some("unrelated request");
        };
        let Some(a) = r.attempts.iter().find(|a| &r.key(a) == key) else {
            return Some("unrelated attempt or operation");
        };
        // An effect can occur after the client gives up. Its deadline is tested
        // independently, and a late second effect still violates uniqueness.
        if e.at < a.start || (e.latest > a.finish && !matches!(e.fact, Fact::Commit { .. })) {
            return Some("outside the bound attempt interval");
        }
    }
    match &e.fact {
        Fact::Accepted { listener, .. } if listener != &p.listener => Some("unexpected listener"),
        Fact::Bridge { listener, rule, .. } if listener != &p.listener || rule != &p.rule => {
            Some("wrong listener or routing rule")
        }
        Fact::Bridge {
            exchange,
            peer,
            stream,
            ..
        }
        | Fact::Exchange {
            exchange,
            peer,
            stream,
        } if !valid_identity(&peer.identity)
            || !present(&[exchange, &peer.connection, &peer.translated_tuple])
            || !match (&peer.generation, stream) {
                (Some(g), Some(s)) => present(&[g, s]),
                (None, None) => true,
                _ => false,
            } =>
        {
            Some("incomplete exchange identity")
        }
        Fact::Identity {
            identity,
            from,
            through,
        } if !valid_identity(identity) || from > through || *through >= 86_400 => {
            Some("invalid identity interval")
        }
        Fact::Reply { status, .. }
        | Fact::CacheOnly { status, .. }
        | Fact::BackendCache { status, .. }
            if !(100..=599).contains(status) =>
        {
            Some("invalid reply status")
        }
        Fact::BackendCache {
            peer,
            exchange,
            stream,
            transaction,
            ..
        } if !valid_identity(&peer.identity)
            || !present(&[
                exchange,
                &peer.connection,
                &peer.translated_tuple,
                peer.generation.as_deref().unwrap_or_default(),
                stream,
                transaction,
            ]) =>
        {
            Some("incomplete backend cache identity")
        }
        Fact::Commit {
            principal,
            account,
            target,
            partition,
            transaction,
            producer,
            ..
        } if !present(&[principal, account, target, transaction])
            || producer.as_ref().is_some_and(|p| !valid_identity(p))
            || !p.journal_partitions.contains(partition) =>
        {
            Some("unqualified journal receipt")
        }
        Fact::Seal {
            partition,
            from,
            through,
            ..
        } if from > through
            || *through > e.at
            || *from < o.from
            || !p.journal_partitions.contains(partition) =>
        {
            Some("invalid journal coverage")
        }
        Fact::FulfillmentSeal { from, through, .. }
            if from > through || *through > e.at || *from < o.from =>
        {
            Some("invalid fulfillment coverage")
        }
        Fact::Fulfilled { transaction, .. } if !present(&[transaction]) => {
            Some("invalid fulfillment transaction")
        }
        _ => None,
    }
}

fn independent(input: &Input, a: &Event, b: &Event) -> bool {
    let observer = |e: &Event| input.observers.iter().find(|o| o.id == e.observer);
    match (observer(a), observer(b)) {
        (Some(x), Some(y)) => {
            x.family != y.family
                && x.acquisition != y.acquisition
                && x.failure_domain != y.failure_domain
                && a.at <= b.latest
                && b.at <= a.latest
        }
        _ => false,
    }
}

// Several observations of one event constrain the same instant. The
// intersection, not the union or the earliest report, bounds that instant.
fn intersection(records: &[&Event]) -> Option<(u32, u32)> {
    let lo = records.iter().map(|e| e.at).max()?;
    let hi = records.iter().map(|e| e.latest).min()?;
    (lo <= hi).then_some((lo, hi))
}

// Greedy earliest placement checks the whole chain, including ties. A caller
// must separately require each stage necessary to establish its predicate.
fn feasible(stages: &[&[&Event]]) -> bool {
    let mut earliest = 0;
    for records in stages {
        if records.is_empty() {
            continue;
        }
        let Some((lo, hi)) = intersection(records) else {
            return false;
        };
        earliest = earliest.max(lo);
        if earliest > hi {
            return false;
        }
    }
    true
}

struct Dispatch {
    base: Claim,
    stronger: Claim,
    window: Option<TimeRange>,
    peer: Option<Peer>,
    exchange: Option<String>,
    stream: Option<String>,
}

// Exchange and stream names are local to a transport generation. The same
// names on a later generation are neither corroboration nor a contradiction.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct BackendRef<'a> {
    exchange: &'a str,
    peer: &'a Peer,
    stream: Option<&'a str>,
}

impl Fact {
    fn backend(&self) -> Option<BackendRef<'_>> {
        match self {
            Self::Bridge {
                exchange,
                peer,
                stream,
                ..
            }
            | Self::Exchange {
                exchange,
                peer,
                stream,
            } => Some(BackendRef {
                exchange,
                peer,
                stream: stream.as_deref(),
            }),
            // A backend hit constrains the observed generation and stream,
            // but cannot replace a dispatch bridge or an exchange witness.
            Self::BackendCache {
                exchange,
                peer,
                stream,
                ..
            } => Some(BackendRef {
                exchange,
                peer,
                stream: Some(stream),
            }),
            _ => None,
        }
    }
}

impl Peer {
    /// This profile has one immutable tuple and backend principal per
    /// transport generation, even when the connection serves several streams.
    fn transport(&self) -> (&str, Option<&str>) {
        (&self.connection, self.generation.as_deref())
    }
}

impl BackendRef<'_> {
    fn overlaps(self, other: Self) -> bool {
        self.peer.transport() == other.peer.transport()
            && (self.exchange == other.exchange
                || (self.stream.is_some() && self.stream == other.stream))
    }
}

fn dispatch(input: &Input, all: &[&Event], local: &[&Event]) -> Dispatch {
    let accepted: Vec<_> = local
        .iter()
        .copied()
        .filter(|e| matches!(e.fact, Fact::Accepted { .. }))
        .collect();
    let mut exchanges = Vec::new();
    let mut bridges = Vec::new();
    let mut identity_evidence = Vec::new();
    let mut caches = Vec::new();
    let mut gaps = Vec::new();
    let mut links = BTreeSet::new();
    let mut conflict = false;
    let mut unbound = false;
    let mut peer_conflict = false;
    let mut window = None;
    let mut denied = false;
    for &e in local {
        match &e.fact {
            Fact::CacheOnly { .. } => caches.push(e),
            Fact::Unavailable {
                role: Role::Dispatch,
                cause,
                ..
            } => {
                denied |= *cause == Gap::Denied;
                gaps.push(e);
            }
            Fact::Bridge { .. } | Fact::BackendCache { .. } => {
                let link = e.fact.backend().unwrap();
                let is_bridge = matches!(e.fact, Fact::Bridge { .. });
                for &other in all {
                    if let Some(observed) = other.fact.backend() {
                        if link.peer.transport() == observed.peer.transport()
                            && link.peer != observed.peer
                        {
                            peer_conflict = true;
                            identity_evidence.push(e);
                            identity_evidence.push(other);
                            continue;
                        }
                        if !link.overlaps(observed) {
                            continue;
                        }
                        if link != observed
                            || other
                                .fact
                                .key()
                                .is_some_and(|key| Some(key) != e.fact.key())
                        {
                            conflict = true;
                            identity_evidence.push(e);
                            identity_evidence.push(other);
                        } else if is_bridge && matches!(other.fact, Fact::Exchange { .. }) {
                            exchanges.push(other);
                        }
                    }
                }
                if is_bridge {
                    links.insert(link);
                    bridges.push(e);
                }
            }
            _ => {}
        }
    }
    // Multiple reports of the same bridge constrain one dispatch instant.
    // A wider compatible clock must not introduce an expired owner.
    if links.len() == 1
        && let Some((mut at, mut latest)) = intersection(&bridges)
    {
        let peer = links.first().unwrap().peer;
        if feasible(&[&accepted, &bridges, &exchanges]) {
            if let Some((lower, _)) = intersection(&accepted) {
                at = at.max(lower);
            }
            if let Some((_, upper)) = intersection(&exchanges) {
                latest = latest.min(upper);
            }
            window = Some(TimeRange {
                from: at,
                through: latest,
            });
        }
        let mut valid = Vec::new();
        for &other in all {
            if let Fact::Identity {
                identity,
                from,
                through,
            } = &other.fact
                && identity.member == peer.identity.member
                && identity.incarnation == peer.identity.incarnation
                && *from <= latest
                && at <= *through
            {
                identity_evidence.push(other);
                if identity == &peer.identity {
                    valid.push((*from, *through));
                } else {
                    conflict = true;
                }
            }
        }
        valid.sort_unstable();
        let mut needed = at;
        for (from, through) in valid {
            if from > needed {
                break;
            }
            needed = needed.max(through + 1);
        }
        unbound = needed <= latest;
    }
    let mut evidence = bridges.clone();
    evidence.extend(identity_evidence);
    evidence.extend_from_slice(&accepted);
    evidence.extend_from_slice(&exchanges);
    evidence.extend(&caches);
    let upstream: Vec<_> = local
        .iter()
        .copied()
        .filter(|e| {
            matches!(
                e.fact,
                Fact::BackendCache { .. }
                    | Fact::Reply {
                        source: ReplySource::Upstream,
                        ..
                    }
            )
        })
        .collect();
    let no_link = |base: Claim| Dispatch {
        stronger: claim(
            Hold,
            "No consistent dispatch to corroborate",
            &evidence,
            "Resolve the request-level dispatch first",
        ),
        base,
        window: None,
        peer: None,
        exchange: None,
        stream: None,
    };
    if !caches.is_empty() && (!bridges.is_empty() || !upstream.is_empty()) {
        let mut disputed = caches.clone();
        disputed.extend_from_slice(&bridges);
        disputed.extend(upstream);
        return no_link(claim(
            Hold,
            "Conflicting cache-only and upstream records for the same attempt",
            &disputed,
            "Reconcile the frontend cache assertion and upstream attempt witnesses",
        ));
    }
    if peer_conflict {
        return no_link(claim(
            Hold,
            "Conflicting peers for one backend transport generation",
            &evidence,
            "Reconcile the connection generation, translated tuple and member identity",
        ));
    }
    if conflict || links.len() > 1 {
        return no_link(claim(
            Hold,
            "Conflicting evidence for this dispatch attempt",
            &evidence,
            "Reconcile the original same-attempt records",
        ));
    }
    if !caches.is_empty() {
        if !feasible(&[&accepted, &caches]) {
            return no_link(claim(
                Hold,
                "Cache-only event is incompatible with the frontend clock",
                &evidence,
                "Reconcile the cache and acceptance times",
            ));
        }
        return no_link(claim(
            Block,
            "Authoritative cache-only reply excludes dispatch",
            &caches,
            "Use the frontend cache as the reply producer",
        ));
    }
    let Some(BackendRef {
        exchange,
        peer,
        stream,
    }) = links.into_iter().next()
    else {
        return no_link(claim(
            Hold,
            if denied {
                "Dispatch observation denied"
            } else {
                "Missing request-to-exchange bridge"
            },
            &gaps,
            "Obtain an authoritative bridge for this attempt",
        ));
    };
    if unbound {
        return no_link(claim(
            Hold,
            "Backend principal lacks event-time identity evidence",
            &evidence,
            "Obtain the member incarnation and principal interval",
        ));
    }
    let other_uses: Vec<_> = all
        .iter()
        .copied()
        .filter(|e| {
            e.fact.backend().is_some_and(|other| {
                other.peer.transport() == peer.transport() && other.exchange != exchange
            })
        })
        .collect();
    if !input.profile.supports_connection_reuse && !other_uses.is_empty() {
        let mut proof = evidence.clone();
        proof.extend(other_uses);
        return no_link(claim(
            Hold,
            "Connection reuse outside the declared profile",
            &proof,
            "Establish connection reuse support",
        ));
    }
    // A bridge can establish dispatch on its own. A contradictory known
    // acceptance or server exchange cannot be ignored to salvage that link.
    if !feasible(&[&accepted, &bridges, &exchanges]) {
        return no_link(claim(
            Hold,
            "Incompatible acceptance, dispatch and exchange times",
            &evidence,
            "Reconcile the frontend and backend event intervals",
        ));
    }
    let pair = bridges.iter().enumerate().any(|(i, &a)| {
        bridges[i + 1..]
            .iter()
            .any(|&b| independent(input, a, b) && feasible(&[&accepted, &[a, b], &exchanges]))
    });
    let stronger = if pair {
        claim(
            Clear,
            "Independent time-compatible dispatch observations",
            &evidence,
            "",
        )
    } else {
        claim(
            Hold,
            "A second independent dispatch family is missing",
            &evidence,
            "Obtain a time-compatible record from an independent acquisition and failure domain",
        )
    };
    Dispatch {
        base: claim(
            Clear,
            "Request bound to the observed backend principal",
            &evidence,
            "",
        ),
        stronger,
        window,
        peer: Some(peer.clone()),
        exchange: Some(exchange.to_owned()),
        stream: stream.map(str::to_owned),
    }
}

// Follow the whole witnessed predecessor chain. Time comparisons alone
// cannot distinguish a cycle from consecutive attempts at the same second.
fn retry_lineage<'a>(r: &'a Request, a: &'a Attempt, all: &[&Event]) -> (Claim, Option<String>) {
    let mut path = BTreeSet::new();
    let mut proof = Vec::new();
    let mut current = a;
    let mut predecessor = None;
    loop {
        if !path.insert(current.id.as_str()) {
            return (
                claim(
                    Hold,
                    "Cyclic retry lineage",
                    &proof,
                    "Reconcile the frontend predecessor records",
                ),
                None,
            );
        }
        let mut parents = BTreeSet::new();
        let mut observations = Vec::new();
        for &e in all {
            if let Fact::Accepted { key, retry_of, .. } = &e.fact
                && key.request == r.id
                && key.attempt == current.id
            {
                proof.push(e);
                observations.push(e);
                parents.insert(retry_of.as_deref());
            }
        }
        if parents.len() != 1 || intersection(&observations).is_none() {
            return (
                claim(
                    Hold,
                    "Missing or conflicting attempt lineage",
                    &proof,
                    "Obtain the frontend retry identifier",
                ),
                None,
            );
        }
        let Some(parent_id) = parents.into_iter().next().unwrap() else {
            return if predecessor.is_some() {
                (
                    claim(
                        Clear,
                        "Retry linked to the prior attempt of this operation",
                        &proof,
                        "",
                    ),
                    predecessor,
                )
            } else {
                (
                    claim(Block, "Frontend identified an initial attempt", &proof, ""),
                    None,
                )
            };
        };
        let Some(parent) = r
            .attempts
            .iter()
            .find(|p| p.id == parent_id && p.finish <= current.start)
        else {
            return (
                claim(
                    Hold,
                    "Retry predecessor is incompatible",
                    &proof,
                    "Check the predecessor identity and event order",
                ),
                None,
            );
        };
        if predecessor.is_none() {
            predecessor = Some(parent_id.to_owned());
        }
        current = parent;
    }
}

fn attempt(
    input: &Input,
    r: &Request,
    a: &Attempt,
    all: &[&Event],
    transactions: &[Transaction],
) -> AttemptOutcome {
    let key = r.key(a);
    let local: Vec<_> = all
        .iter()
        .copied()
        .filter(|e| e.fact.key() == Some(&key))
        .collect();
    let d = dispatch(input, all, &local);
    let membership = eligibility::project(input, a, &d);
    let reply = replies::evaluate(&d, &local, all, transactions);
    let (retry, retry_of) = retry_lineage(r, a, all);
    let timeouts: Vec<_> = local
        .iter()
        .copied()
        .filter(|e| matches!(e.fact, Fact::Timeout { .. }))
        .collect();
    // Establish this attempt's transaction links first. The effect identity
    // then depends on every report of that transaction in this operation,
    // not just on reports carrying this attempt's frontend key.
    let named: BTreeSet<_> = local
        .iter()
        .filter_map(|e| match &e.fact {
            Fact::Commit { transaction, .. } => Some(transaction.as_str()),
            _ => None,
        })
        .collect();
    let mut linked = BTreeSet::new();
    let mut disputed = BTreeSet::new();
    for tx in transactions
        .iter()
        .filter(|t| named.contains(t.transaction.as_str()))
    {
        let ids = if tx.attempts.contains(&key) {
            &mut linked
        } else {
            &mut disputed
        };
        ids.extend(tx.reports.iter().map(String::as_str));
    }
    let mut receipts = Vec::new();
    let mut incompatible = Vec::new();
    let mut identity_proof = Vec::new();
    let mut principals = BTreeMap::<&str, BTreeSet<&str>>::new();
    let mut accounts = BTreeMap::<&str, BTreeSet<&str>>::new();
    for &e in all {
        if disputed.contains(e.id.as_str()) {
            incompatible.push(e);
        } else if linked.contains(e.id.as_str())
            && let Fact::Commit {
                key: source,
                principal,
                account,
                transaction,
                ..
            } = &e.fact
        {
            if source == &key {
                receipts.push(e);
            }
            principals.entry(transaction).or_default().insert(principal);
            accounts.entry(transaction).or_default().insert(account);
            identity_proof.push(e);
        }
    }
    let timeout = if timeouts.is_empty() {
        claim(
            Hold,
            "No witnessed frontend timeout",
            &[],
            "Check the frontend timeline",
        )
    } else {
        claim(Clear, "Frontend timeout observed", &timeouts, "")
    };
    let server_effect = if receipts.is_empty() && !incompatible.is_empty() {
        incompatible.extend(
            local
                .iter()
                .copied()
                .filter(|e| matches!(e.fact, Fact::Accepted { .. })),
        );
        claim(
            Hold,
            "Transaction time is incompatible with this attempt's acceptance",
            &incompatible,
            "Reconcile the journal attempt reference and frontend clock",
        )
    } else {
        observed_effect(&receipts)
    };
    let identity = |fields: &BTreeMap<&str, BTreeSet<&str>>, required: &str, name| {
        if receipts.is_empty() && !incompatible.is_empty() {
            server_effect.clone()
        } else if receipts.is_empty() {
            claim(
                Hold,
                "No linked transaction record",
                &[],
                "Obtain an authoritative receipt",
            )
        } else if fields.values().any(|values| !values.contains(required)) {
            claim(
                Block,
                name,
                &identity_proof,
                "Investigate the misdirected effect",
            )
        } else if fields.values().any(|values| values.len() > 1) {
            claim(
                Hold,
                "Conflicting identity reports for the same transaction",
                &identity_proof,
                "Reconcile the original journal records",
            )
        } else {
            claim(
                Clear,
                "Transaction identity matches the operation",
                &identity_proof,
                "",
            )
        }
    };
    AttemptOutcome {
        id: a.id.clone(),
        key,
        start: a.start,
        finish: a.finish,
        eligible: membership.legacy,
        eligible_basis: "One qualifying roster row covers the entire inclusive attempt. The time-specific lists reconcile overlapping rows by identity. Missing roster evidence is not a denial.".into(),
        eligible_possible: membership.possible,
        eligible_whole_window: membership.whole,
        eligibility_windows: membership.windows,
        dispatch_window: d.window,
        eligible_at_dispatch: membership.at_dispatch,
        dispatch_membership: membership.finding,
        dispatch: d.base,
        corroboration: d.stronger,
        member: d.peer.as_ref().map(|p| p.identity.member.clone()),
        connection: d.peer.as_ref().map(|p| p.connection.clone()),
        exchange: d.exchange,
        backend_stream: d.stream,
        peer: d.peer,
        response: reply.response,
        reply_observed: reply.observed,
        response_origin: reply.origin,
        backend_cache: reply.cache,
        cached_transaction: reply.transaction,
        cached_effect_link: reply.effect_link,
        status: reply.status,
        producer: reply.producer,
        retry,
        retry_of,
        timeout,
        principal: identity(
            &principals,
            &r.principal,
            "Linked transaction has the wrong principal",
        ),
        account: identity(
            &accounts,
            &r.account,
            "Linked transaction has the wrong account",
        ),
        server_effect,
    }
}

fn observed_effect(receipts: &[&Event]) -> Claim {
    if receipts.is_empty() {
        claim(
            Hold,
            "No observed server transaction",
            &[],
            "Inspect the owner journal",
        )
    } else {
        claim(Clear, "Linked server transaction observed", receipts, "")
    }
}

fn request(input: &Input, r: &Request, all: &[&Event]) -> RequestOutcome {
    let start = r.attempts.iter().map(|a| a.start).min().unwrap();
    let mut horizon = r.reconcile_until.unwrap_or(r.retry_until).max(r.deadline);
    let mut receipts = Vec::new();
    let mut groups: BTreeMap<&str, Vec<&Event>> = BTreeMap::new();
    let mut operation_evidence = Vec::new();
    for &e in all {
        if let Some(subject) = e.fact.operation() {
            if subject == (r.operation.as_str(), r.idempotency_scope.as_str()) {
                operation_evidence.push(e.id.clone());
            } else {
                continue;
            }
        }
        if let Fact::Commit {
            key, transaction, ..
        } = &e.fact
            && key.request == r.id
        {
            receipts.push(e);
            groups.entry(transaction.as_str()).or_default().push(e);
        }
    }
    operation_evidence.sort();
    let transactions: Vec<_> = groups
        .iter()
        .map(|(tx, reports)| business::transaction(r, tx, reports, all))
        .collect();
    // Compatible reports describe one instant. Incompatible reports leave
    // their union unresolved and cannot shrink the reconciliation window.
    for tx in &transactions {
        let latest = tx.time.map(|t| t.through).unwrap_or_else(|| {
            groups[tx.transaction.as_str()]
                .iter()
                .map(|e| e.latest)
                .max()
                .unwrap()
        });
        horizon = horizon.max(latest);
    }
    let mut attempts: Vec<_> = r
        .attempts
        .iter()
        .map(|a| attempt(input, r, a, all, &transactions))
        .collect();
    attempts.sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
    let eligible = sorted(attempts.iter().flat_map(|a| a.eligible.iter().cloned()));
    let eligible_possible = sorted(
        attempts
            .iter()
            .flat_map(|a| a.eligible_possible.iter().cloned()),
    );
    let deadline_coverage =
        business::coverage(input, r, all, r.deadline, business::Ledger::Journal);
    let journal_coverage = business::coverage(input, r, all, horizon, business::Ledger::Journal);
    let journal = journal_coverage.finding.clone();
    let duplicate_reports = transactions.iter().map(|tx| tx.duplicate_reports).sum();
    let wrong = transactions.iter().any(|tx| tx.identity.verdict == Block);
    let identity_conflict = transactions.iter().any(|tx| tx.identity.verdict == Hold);
    let time_conflict = transactions.iter().any(|tx| tx.time.is_none());
    let timely = transactions
        .iter()
        .any(|tx| tx.identity.verdict == Clear && tx.timeliness.verdict == Clear);
    let uncertain_time = transactions.iter().any(|tx| tx.timeliness.verdict == Hold);
    let distinct_commits = transactions
        .iter()
        .map(|tx| tx.transaction.clone())
        .collect::<Vec<_>>();
    let server_effect = observed_effect(&receipts);
    let mut with_coverage = receipts.clone();
    with_coverage.extend(
        all.iter()
            .copied()
            .filter(|e| journal.witnesses.contains(&e.id)),
    );
    let mut by_deadline = receipts.clone();
    by_deadline.extend(
        all.iter()
            .copied()
            .filter(|e| deadline_coverage.finding.witnesses.contains(&e.id)),
    );
    let effect = if wrong {
        claim(
            Block,
            "Linked effect violates the intended principal, account or target",
            &receipts,
            "Investigate the linked identity mismatch",
        )
    } else if deadline_coverage.finding.verdict == Clear
        && transactions.iter().all(|tx| {
            tx.timeliness.verdict == Block
                || groups[tx.transaction.as_str()]
                    .iter()
                    .all(|e| e.at > r.deadline)
        })
    {
        claim(
            Block,
            "Closed journal lacks the required effect by the deadline",
            &by_deadline,
            "Investigate the missed operation deadline",
        )
    } else if identity_conflict {
        claim(
            Hold,
            "Conflicting identities for the same transaction",
            &receipts,
            "Reconcile the original journal identities",
        )
    } else if timely {
        claim(
            Clear,
            "Authorized effect observed by the deadline",
            &receipts,
            "",
        )
    } else if time_conflict {
        claim(
            Hold,
            "Conflicting event times for the same transaction",
            &receipts,
            "Reconcile the original transaction timestamps",
        )
    } else if uncertain_time {
        claim(
            Hold,
            "Effect time overlaps the deadline",
            &receipts,
            "Narrow the transaction time interval",
        )
    } else {
        claim(
            Hold,
            "No timely authorized receipt in an open journal",
            &by_deadline,
            "Obtain the receipt or complete journal coverage through the deadline",
        )
    };
    let exactly_once = if distinct_commits.len() > 1 {
        claim(
            Block,
            "Distinct transactions violate exactly-once execution",
            &receipts,
            "Reconcile repeated commits under the same idempotency scope",
        )
    } else if wrong {
        claim(
            Block,
            "An observed commit violates the required identity",
            &receipts,
            "Investigate the unintended commit",
        )
    } else if identity_conflict {
        claim(
            Hold,
            "Conflicting identities prevent a unique authorized effect proof",
            &receipts,
            "Reconcile the transaction identity conflict",
        )
    } else if time_conflict {
        claim(
            Hold,
            "Conflicting transaction times prevent a unique effect proof",
            &receipts,
            "Resolve the transaction time conflict",
        )
    } else if journal.verdict != Clear {
        claim(
            Hold,
            "The journal cannot yet exclude other commits",
            &with_coverage,
            "Close every partition through the deadline, retries, reconciliation and latest commit",
        )
    } else if distinct_commits.is_empty() {
        claim(
            Block,
            "The closed journal contains no required commit",
            &with_coverage,
            "Investigate the missing commit",
        )
    } else {
        claim(
            Clear,
            "One distinct authorized commit in the closed journal",
            &with_coverage,
            "",
        )
    };

    let downstream = business::downstream(input, r, all, &transactions);
    let matching_effect =
        business::matching(r, &transactions, &groups, &journal, &with_coverage, false);
    let matching_by_deadline = business::matching(
        r,
        &transactions,
        &groups,
        &deadline_coverage.finding,
        &by_deadline,
        true,
    );
    let mut approvals = Vec::new();
    let mut early_approvals = Vec::new();
    for &e in all {
        if let Fact::AcceptedByOwner {
            operation,
            idempotency_scope,
            owner,
        } = &e.fact
            && operation == &r.operation
            && idempotency_scope == &r.idempotency_scope
            && owner == &input.profile.owner
        {
            if e.at >= start {
                approvals.push(e);
            } else {
                early_approvals.push(e);
            }
        }
    }
    let owner_acceptance = if !approvals.is_empty() {
        claim(Clear, "Owner accepted this operation", &approvals, "")
    } else if !early_approvals.is_empty() {
        claim(
            Hold,
            "Owner decision predates the operation",
            &early_approvals,
            "Obtain an owner decision made after this operation began",
        )
    } else {
        claim(
            Hold,
            "Owner acceptance unobserved",
            &[],
            "Obtain the owner's operation decision",
        )
    };
    let payload_identity = payload::evaluate(r, &attempts, &transactions, &groups, all);
    RequestOutcome {
        id: r.id.clone(),
        expected_payload_id: r.expected_payload_id.clone(),
        payload_bound_effect: payload::bound(
            r.expected_payload_id.as_deref(),
            effect.verdict,
            &payload_identity,
        ),
        payload_identity,
        operation: r.operation.clone(),
        idempotency_scope: r.idempotency_scope.clone(),
        principal: r.principal.clone(),
        account: r.account.clone(),
        target: r.target.clone(),
        deadline: r.deadline,
        retry_until: r.retry_until,
        reconcile_until: r.reconcile_until,
        fulfillment_deadline: r.fulfillment_deadline,
        operation_evidence,
        eligible,
        eligible_basis: "Union of the attempts' eligible labels. Each label has one qualifying roster row covering at least one entire attempt. The possible list includes support during part of an attempt.".into(),
        eligible_possible,
        attempts,
        server_effect,
        matching_effect,
        matching_by_deadline,
        effect,
        journal,
        deadline_coverage,
        journal_coverage,
        exactly_once,
        distinct_commits,
        duplicate_reports,
        transactions,
        deliveries: downstream.deliveries,
        fulfillment_observed: downstream.observed,
        fulfillment_coverage: downstream.coverage,
        fulfillment: downstream.fulfillment,
        owner_acceptance,
    }
}

fn connection_usage(
    requests: &[RequestOutcome],
    all: &[&Event],
) -> (Vec<ConnectionUse>, Vec<String>) {
    let mut uses = BTreeMap::new();
    let mut observed = BTreeSet::new();
    let mut unassigned = BTreeSet::new();
    // Preserve the raw observations and their unassigned exchange names.
    // There is no defensible single Peer to place in a disputed connection row.
    let mut owners = BTreeMap::new();
    let mut disputed = BTreeSet::new();
    for link in all.iter().filter_map(|e| e.fact.backend()) {
        let transport = link.peer.transport();
        if owners
            .insert(transport, link.peer)
            .is_some_and(|prior| prior != link.peer)
        {
            disputed.insert(transport);
        }
    }
    let empty = |peer: &Peer| ConnectionUse {
        peer: peer.clone(),
        exchanges: Vec::new(),
        attempts: Vec::new(),
        bindings: Vec::new(),
        witnesses: Vec::new(),
    };
    for &e in all {
        if let Fact::Exchange {
            exchange,
            peer,
            stream,
        } = &e.fact
        {
            if disputed.contains(&peer.transport()) {
                unassigned.insert(exchange.clone());
                continue;
            }
            let usage = uses.entry(peer.clone()).or_insert_with(|| empty(peer));
            usage.witnesses.push(e.id.clone());
            usage.exchanges.push(exchange.clone());
            observed.insert((peer, exchange, stream));
        }
    }
    for a in requests.iter().flat_map(|r| &r.attempts) {
        if let (Some(peer), Some(x)) = (&a.peer, &a.exchange) {
            let usage = uses.entry(peer.clone()).or_insert_with(|| empty(peer));
            usage.exchanges.push(x.clone());
            usage.attempts.push(a.id.clone());
            usage.witnesses.extend(a.dispatch.witnesses.iter().cloned());
            usage.bindings.push(StreamBinding {
                exchange: x.clone(),
                stream: a.backend_stream.clone(),
                attempt: Some(a.key.clone()),
            });
            observed.remove(&(peer, x, &a.backend_stream));
        }
    }
    for (peer, x, stream) in observed {
        unassigned.insert(x.clone());
        uses.get_mut(peer).unwrap().bindings.push(StreamBinding {
            exchange: x.clone(),
            stream: stream.clone(),
            attempt: None,
        });
    }
    for usage in uses.values_mut() {
        usage.witnesses.sort();
        usage.witnesses.dedup();
        usage.exchanges.sort();
        usage.exchanges.dedup();
        usage.attempts.sort();
        usage.bindings.sort();
    }
    (
        uses.into_values().collect(),
        unassigned.into_iter().collect(),
    )
}

pub fn evaluate(input: &Input) -> Result<Report> {
    dispatch::bounds(input)?;
    // Cut the input before ID checks and exclusions. Even a future record
    // reusing a visible ID must leave this as-of report byte-for-byte unchanged.
    let mut visible = input.clone();
    let cutoff = input.cutoff;
    visible
        .events
        .retain(|e| e.known_at <= cutoff && e.at <= cutoff && e.latest <= cutoff);
    visible.observers.retain(|o| o.known_at <= cutoff);
    visible.members.retain(|m| m.known_at <= cutoff);
    let input = &visible;
    validate(input)?;
    let mut all = Vec::new();
    let mut excluded = Vec::new();
    for e in &input.events {
        if let Some(reason) = exclusion(input, e) {
            excluded.push(Exclusion {
                id: e.id.clone(),
                reason: reason.into(),
            });
        } else {
            all.push(e);
        }
    }
    excluded.sort_by(|a, b| a.id.cmp(&b.id));
    all.sort_by_key(|e| &e.id);
    let observations = all
        .iter()
        .map(|e| {
            // Every visible observation already passed authority and scope checks.
            let observer = input.observers.iter().find(|o| o.id == e.observer).unwrap();
            let request = e.fact.operation().and_then(|op| {
                input
                    .requests
                    .iter()
                    .find(|r| op == (r.operation.as_str(), r.idempotency_scope.as_str()))
                    .map(|r| r.id.clone())
            });
            Observation {
                event: (*e).clone(),
                request,
                family: observer.family.clone(),
                acquisition: observer.acquisition.clone(),
                failure_domain: observer.failure_domain.clone(),
            }
        })
        .collect();
    let mut requests: Vec<_> = input
        .requests
        .iter()
        .map(|r| request(input, r, &all))
        .collect();
    requests.sort_by(|a, b| a.id.cmp(&b.id));
    let (backend_connections, unassigned_exchanges) = connection_usage(&requests, &all);
    let dispatch_windows = dispatch::evaluate(input, &all, &requests)?;
    Ok(Report {
        dispatch_windows,
        cutoff: input.cutoff,
        scope: input.profile.scope.clone(),
        observations,
        requests,
        backend_connections,
        unassigned_exchanges,
        excluded,
    })
}

// Only the example factory knows scenario names. Evaluation consumes the same
// typed records for a supplied input and for a built-in synthetic example.
pub fn example(name: &str) -> Result<Input> {
    match name {
        "payload-match" | "payload-mismatch" | "payload-conflict" => return payload::example(name),
        "dispatch-window" | "dispatch-unbridged" | "dispatch-conflict" => {
            return dispatch::example(name);
        }
        "backend-cache" | "journal-complete" | "journal-partial" | "journal-absent"
        | "stream-conflict" | "stream-reused" | "multiple-effects" => {
            return scenarios::example(name);
        }
        "shared" | "missing" | "cache" | "conflict" | "unrelated" | "wrong-account" | "retry"
        | "duplicate" | "double" | "closed" | "copies" | "corroborated" => {}
        _ => bail!("unknown synthetic service example"),
    }
    let scope = Scope {
        tenant: "test-tenant".into(),
        service: "test-service".into(),
        environment: "synthetic".into(),
        cohort: "test-cohort".into(),
    };
    let profile = Profile {
        dispatch_authority: None,
        scope: scope.clone(),
        listener: "L".into(),
        rule: "rule-1".into(),
        pool: "pool-1".into(),
        supports_connection_reuse: true,
        journal_partitions: vec!["P".into(), "Q".into()],
        queue: "queue-1".into(),
        owner: "owner-1".into(),
    };
    let observer = |id: &str, family: &str, origin: Origin, roles: Vec<Role>| Observer {
        id: id.into(),
        family: family.into(),
        origin,
        roles,
        scope: scope.clone(),
        acquisition: format!("capture-{family}"),
        failure_domain: format!("domain-{family}"),
        from: 0,
        through: 300,
        known_at: 1,
    };
    let observers = vec![
        observer(
            "front",
            "frontend",
            Origin::Direct,
            vec![
                Role::Frontend,
                Role::Reply,
                Role::Timeout,
                Role::Cache,
                Role::Availability,
            ],
        ),
        observer(
            "selector",
            "dispatch-1",
            Origin::Direct,
            vec![Role::Dispatch],
        ),
        observer(
            "forward-1",
            "dispatch-1",
            Origin::Forwarded,
            vec![Role::Dispatch],
        ),
        observer(
            "forward-2",
            "dispatch-1",
            Origin::Forwarded,
            vec![Role::Dispatch],
        ),
        observer(
            "independent",
            "dispatch-2",
            Origin::Direct,
            vec![Role::Dispatch],
        ),
        observer("backend", "workload", Origin::Direct, vec![Role::Exchange]),
        observer(
            "directory",
            "ownership",
            Origin::Direct,
            vec![Role::Identity],
        ),
        observer(
            "journal",
            "database",
            Origin::Direct,
            vec![Role::Commit, Role::Coverage],
        ),
        observer(
            "queue",
            "fulfillment",
            Origin::Direct,
            vec![Role::Fulfillment],
        ),
        observer("owner-1", "owner", Origin::Direct, vec![Role::Acceptance]),
    ];
    let members: Vec<_> = ["A", "B"]
        .iter()
        .map(|id| Member {
            scope: scope.clone(),
            identity: Identity {
                member: (*id).into(),
                incarnation: format!("{id}-1"),
                principal: format!("worker-{id}"),
            },
            pool: profile.pool.clone(),
            rule: profile.rule.clone(),
            from: 50,
            through: 250,
            known_at: 60,
            enabled: true,
            healthy: true,
            draining: false,
            policy_permits: true,
        })
        .collect();
    // Connection names identify individual generations in this synthetic day.
    let peer = Peer {
        identity: members[0].identity.clone(),
        connection: "U".into(),
        generation: None,
        translated_tuple: "proxy-1/port-1 to worker-A/port-2".into(),
    };
    let make_attempt = |id: &str, n: u32, start: u32| Attempt {
        id: format!("{id}.{n}"),
        client_incarnation: format!("client-{id}-1"),
        frontend_connection: format!("connection-{id}-1"),
        frontend_generation: None,
        stream: format!("stream-{n}"),
        start,
        finish: start + 10,
    };
    let make_request = |id: &str, start: u32| Request {
        id: id.into(),
        expected_payload_id: None,
        operation: format!("operation-{id}"),
        idempotency_scope: format!("scope-{id}"),
        principal: format!("principal-{id}"),
        account: format!("account-{id}"),
        target: "store-1".into(),
        deadline: 140,
        retry_until: 150,
        reconcile_until: None,
        fulfillment_deadline: None,
        attempts: vec![make_attempt(id, 1, start)],
    };
    let mut requests = vec![make_request("T7", 100), make_request("T8", 102)];
    if matches!(name, "retry" | "double") {
        requests[0].attempts.push(make_attempt("T7", 2, 120));
    }
    let mut events = Vec::new();
    let mut emit = |id: &str, observer: &str, at: u32, fact: Fact| {
        events.push(Event {
            id: id.into(),
            observer: observer.into(),
            scope: scope.clone(),
            at,
            latest: at,
            known_at: at + 1,
            fact,
        });
    };
    for member in &members {
        emit(
            &format!("identity-{}", member.identity.member),
            "directory",
            70,
            Fact::Identity {
                identity: member.identity.clone(),
                from: 50,
                through: 250,
            },
        );
    }
    for r in &requests {
        let t7 = r.id == "T7";
        for (index, a) in r.attempts.iter().enumerate() {
            let key = r.key(a);
            let first = t7 && index == 0;
            let x = if first {
                "X7"
            } else if t7 {
                "X7-retry"
            } else {
                "X8"
            };
            let id = |kind: &str| format!("{kind}-{}", a.id);
            emit(
                &id("accepted"),
                "front",
                a.start,
                Fact::Accepted {
                    key: key.clone(),
                    payload_id: None,
                    listener: profile.listener.clone(),
                    retry_of: index.checked_sub(1).map(|i| r.attempts[i].id.clone()),
                },
            );
            if !(first && name == "cache") {
                emit(
                    &id("exchange"),
                    "backend",
                    a.start + 3,
                    Fact::Exchange {
                        exchange: x.into(),
                        peer: peer.clone(),
                        stream: None,
                    },
                );
            }
            if !(first && matches!(name, "missing" | "cache")) {
                let bridge = Fact::Bridge {
                    key: key.clone(),
                    listener: profile.listener.clone(),
                    rule: profile.rule.clone(),
                    exchange: x.into(),
                    peer: peer.clone(),
                    stream: None,
                };
                emit(&id("bridge"), "selector", a.start + 2, bridge.clone());
                if first && matches!(name, "copies" | "corroborated") {
                    emit(&id("copy-1"), "forward-1", a.start + 2, bridge.clone());
                    emit(&id("copy-2"), "forward-2", a.start + 2, bridge.clone());
                    if name == "corroborated" {
                        emit(&id("corroboration"), "independent", a.start + 2, bridge);
                    }
                }
            }
            if first && matches!(name, "cache" | "conflict") {
                emit(
                    &id("cache"),
                    "front",
                    a.start + 4,
                    Fact::CacheOnly {
                        key: key.clone(),
                        status: 200,
                    },
                );
            }
            if first {
                if name != "cache" {
                    emit(
                        &id("timeout"),
                        "front",
                        a.finish,
                        Fact::Timeout { key: key.clone() },
                    );
                }
            } else {
                emit(
                    &id("reply"),
                    "front",
                    a.finish,
                    Fact::Reply {
                        key: key.clone(),
                        source: ReplySource::Upstream,
                        status: 200,
                    },
                );
            }
            if (first && matches!(name, "cache" | "closed")) || (index > 0 && name != "double") {
                continue;
            }
            let mut binding = key;
            if first && name == "unrelated" {
                binding.operation = "other-operation".into();
            }
            let transaction = format!("tx-{}", a.id);
            let receipt = Fact::Commit {
                key: binding,
                payload_id: None,
                principal: r.principal.clone(),
                account: if first && matches!(name, "wrong-account" | "unrelated") {
                    "other-account".into()
                } else {
                    r.account.clone()
                },
                target: r.target.clone(),
                partition: "P".into(),
                transaction: transaction.clone(),
                producer: None,
            };
            emit(&id("receipt"), "journal", a.start + 7, receipt.clone());
            if first && matches!(name, "duplicate" | "double") {
                emit(&id("duplicate"), "journal", a.start + 7, receipt);
            }
            if !t7 {
                emit(
                    &id("queue"),
                    "queue",
                    116,
                    Fact::Fulfilled {
                        operation: r.operation.clone(),
                        idempotency_scope: r.idempotency_scope.clone(),
                        principal: r.principal.clone(),
                        account: r.account.clone(),
                        queue: profile.queue.clone(),
                        transaction,
                    },
                );
            }
        }
        if name == "closed" {
            for partition in &profile.journal_partitions {
                emit(
                    &format!("seal-{}-{partition}", r.id),
                    "journal",
                    151,
                    Fact::Seal {
                        operation: r.operation.clone(),
                        idempotency_scope: r.idempotency_scope.clone(),
                        principal: r.principal.clone(),
                        account: r.account.clone(),
                        target: r.target.clone(),
                        partition: partition.clone(),
                        from: 90,
                        through: 150,
                    },
                );
            }
            if !t7 {
                emit(
                    "owner-T8",
                    "owner-1",
                    154,
                    Fact::AcceptedByOwner {
                        operation: r.operation.clone(),
                        idempotency_scope: r.idempotency_scope.clone(),
                        owner: profile.owner.clone(),
                    },
                );
            }
        }
    }
    Ok(Input {
        dispatch_windows: Vec::new(),
        cutoff: 160,
        profile,
        requests,
        members,
        observers,
        events,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(name: &str) -> Report {
        evaluate(&example(name).unwrap()).unwrap()
    }

    #[test]
    fn shared_connection_does_not_fill_a_deleted_bridge() {
        let shared = run("shared");
        assert_eq!(shared.requests.len(), 2);
        assert_eq!(shared.backend_connections.len(), 1);
        let u = &shared.backend_connections[0];
        assert_eq!(u.peer.connection, "U");
        assert_eq!(u.exchanges, ["X7", "X8"]);
        assert_eq!(u.attempts, ["T7.1", "T8.1"]);
        for r in &shared.requests {
            let a = &r.attempts[0];
            assert_eq!(a.member.as_deref(), Some("A"));
            assert_eq!(a.dispatch.verdict, Clear);
            assert_eq!(a.eligible, ["A", "B"]);
            assert!(a.dispatch.witnesses.contains(&format!("bridge-{}", a.id)));
        }
        let missing = run("missing");
        let t7 = &missing.requests[0];
        assert_eq!(t7.attempts[0].dispatch.verdict, Hold);
        assert_eq!(t7.attempts[0].member, None);
        assert_eq!(t7.attempts[0].timeout.verdict, Clear);
        assert_eq!(missing.unassigned_exchanges, ["X7"]);
        assert_eq!(missing.backend_connections[0].attempts, ["T8.1"]);
        assert_eq!(t7.eligible, shared.requests[0].eligible);
        assert_eq!(t7.effect, shared.requests[0].effect);
        assert_eq!(missing.requests[1], shared.requests[1]);
    }

    #[test]
    fn explicit_denial_is_not_negative_dispatch_evidence() {
        let mut i = example("missing").unwrap();
        let mut denial = i
            .events
            .iter()
            .find(|e| e.id == "accepted-T7.1")
            .unwrap()
            .clone();
        denial.id = "denied".into();
        denial.fact = Fact::Unavailable {
            key: i.requests[0].key(&i.requests[0].attempts[0]),
            role: Role::Dispatch,
            cause: Gap::Denied,
        };
        i.events.push(denial);
        let out = evaluate(&i).unwrap();
        assert_eq!(out.requests[0].attempts[0].dispatch.verdict, Hold);
        assert_eq!(out.requests[0].attempts[0].dispatch.witnesses, ["denied"]);
        assert_eq!(out.requests[1], run("shared").requests[1]);
    }

    #[test]
    fn cache_only_and_same_attempt_conflict_are_distinct() {
        let cache = run("cache");
        let a = &cache.requests[0].attempts[0];
        assert_eq!(a.dispatch.verdict, Block);
        assert_eq!(a.response.verdict, Clear);
        assert_eq!(a.producer.as_deref(), Some("frontend_cache"));
        assert_eq!(a.member, None);
        let conflict = run("conflict");
        let b = &conflict.requests[0].attempts[0];
        assert_eq!(b.dispatch.verdict, Hold);
        assert!(b.dispatch.reason.contains("Conflicting"));
        assert!(b.dispatch.witnesses.contains(&"cache-T7.1".into()));
        assert!(b.dispatch.witnesses.contains(&"bridge-T7.1".into()));
        assert_eq!(b.member, None);
        assert_eq!(conflict.requests[1], cache.requests[1]);
    }

    #[test]
    fn different_attempt_on_same_operation_cannot_contradict_the_first() {
        let mut i = example("retry").unwrap();
        i.events.retain(|e| e.id != "bridge-T7.2");
        let e = i.events.iter_mut().find(|e| e.id == "reply-T7.2").unwrap();
        e.fact = Fact::CacheOnly {
            key: e.fact.key().unwrap().clone(),
            status: 200,
        };
        let out = evaluate(&i).unwrap();
        let a = &out.requests[0].attempts;
        assert_eq!(a[0].dispatch.verdict, Clear);
        assert_eq!(a[1].dispatch.verdict, Block);
        assert_eq!(a[1].retry.verdict, Clear);
    }

    #[test]
    fn operation_identity_distinguishes_unrelated_and_linked_mismatches() {
        let unrelated = run("unrelated");
        let wrong = run("wrong-account");
        let a = &unrelated.requests[0];
        let b = &wrong.requests[0];
        assert_eq!(a.effect.verdict, Hold);
        assert!(a.distinct_commits.is_empty());
        assert_eq!(b.server_effect.verdict, Clear);
        assert_eq!(b.attempts[0].account.verdict, Block);
        assert_eq!(b.attempts[0].principal.verdict, Clear);
        assert_eq!(b.effect.verdict, Block);
        assert_eq!(a.attempts[0].dispatch, b.attempts[0].dispatch);
    }

    #[test]
    fn retry_preserves_timeout_and_open_uniqueness() {
        let out = run("retry");
        let r = &out.requests[0];
        assert_eq!(r.attempts.len(), 2);
        assert_eq!(r.attempts[0].timeout.verdict, Clear);
        assert_eq!(r.attempts[1].retry_of.as_deref(), Some("T7.1"));
        assert_eq!(r.attempts[1].status, Some(200));
        assert_eq!(r.attempts[1].producer.as_deref(), Some("A"));
        assert_eq!(r.distinct_commits.len(), 1);
        assert_eq!(r.effect.verdict, Clear);
        assert_eq!(r.exactly_once.verdict, Hold);
        assert_eq!(r.fulfillment.verdict, Hold);
        assert_eq!(r.owner_acceptance.verdict, Hold);
    }

    #[test]
    fn duplicate_reports_do_not_create_transactions() {
        let duplicate = run("duplicate");
        let double = run("double");
        assert_eq!(duplicate.requests[0].duplicate_reports, 1);
        assert_eq!(duplicate.requests[0].distinct_commits.len(), 1);
        assert_eq!(duplicate.requests[0].exactly_once.verdict, Hold);
        assert_eq!(double.requests[0].duplicate_reports, 1);
        assert_eq!(double.requests[0].distinct_commits.len(), 2);
        assert_eq!(double.requests[0].exactly_once.verdict, Block);
    }

    #[test]
    fn absence_requires_full_coverage_after_deadline_and_retry_horizon() {
        let mut i = example("closed").unwrap();
        let out = evaluate(&i).unwrap();
        assert_eq!(out.requests[0].effect.verdict, Block);
        assert_eq!(out.requests[0].exactly_once.verdict, Block);
        assert_eq!(out.requests[1].exactly_once.verdict, Clear);
        assert_eq!(out.requests[1].fulfillment.verdict, Clear);
        assert_eq!(out.requests[1].owner_acceptance.verdict, Clear);
        i.cutoff = 150;
        let earlier = evaluate(&i).unwrap();
        assert_eq!(earlier.requests[0].effect.verdict, Hold);
        assert_eq!(earlier.requests[1].exactly_once.verdict, Hold);
        assert_eq!(earlier.requests[1].fulfillment.verdict, Clear);
        assert_eq!(earlier.requests[1].owner_acceptance.verdict, Hold);
        i.cutoff = 160;
        i.events.retain(|e| e.id != "seal-T7-Q");
        let partial = evaluate(&i).unwrap();
        assert_eq!(partial.requests[0].effect.verdict, Hold);
        assert_eq!(partial.requests[1], out.requests[1]);
    }

    #[test]
    fn copies_and_incompatible_observers_do_not_corroborate() {
        let copies = run("copies");
        assert_eq!(copies.requests[0].attempts[0].dispatch.verdict, Clear);
        assert_eq!(copies.requests[0].attempts[0].corroboration.verdict, Hold);
        let mut i = example("corroborated").unwrap();
        assert_eq!(
            evaluate(&i).unwrap().requests[0].attempts[0]
                .corroboration
                .verdict,
            Clear
        );
        let other = i
            .events
            .iter_mut()
            .find(|e| e.observer == "independent")
            .unwrap();
        other.at += 1;
        other.latest += 1;
        assert_eq!(
            evaluate(&i).unwrap().requests[0].attempts[0]
                .corroboration
                .verdict,
            Hold
        );
        let mut i = example("corroborated").unwrap();
        let o = i
            .observers
            .iter_mut()
            .find(|o| o.id == "independent")
            .unwrap();
        o.failure_domain = "domain-dispatch-1".into();
        assert_eq!(
            evaluate(&i).unwrap().requests[0].attempts[0]
                .corroboration
                .verdict,
            Hold
        );
    }

    #[test]
    fn scope_time_and_authority_failures_cannot_promote_a_bridge() {
        for case in 0..5 {
            let mut i = example("shared").unwrap();
            let e = i.events.iter_mut().find(|e| e.id == "bridge-T7.1").unwrap();
            match case {
                0 => e.scope.tenant = "other-tenant".into(),
                1 => e.known_at = 161,
                2 => e.observer = "journal".into(),
                3 => e.at = 99,
                _ => e.observer = "unregistered".into(),
            }
            let out = evaluate(&i).unwrap();
            assert_eq!(out.requests[0].attempts[0].dispatch.verdict, Hold);
            assert_eq!(out.requests[1].attempts[0].dispatch.verdict, Clear);
        }
        let mut i = example("shared").unwrap();
        let e = i.events.iter_mut().find(|e| e.id == "identity-A").unwrap();
        if let Fact::Identity { from, .. } = &mut e.fact {
            *from = 103;
        }
        let out = evaluate(&i).unwrap();
        assert_eq!(out.requests[0].attempts[0].dispatch.verdict, Hold);
        assert_eq!(out.requests[1].attempts[0].dispatch.verdict, Clear);
    }

    #[test]
    fn strict_typed_input_rejects_injected_answers_and_duplicate_ids() {
        let mut i = example("shared").unwrap();
        let mut value = serde_json::to_value(&i).unwrap();
        value["events"][0]["fact"]["verdict"] = serde_json::json!("clear");
        assert!(serde_json::from_value::<Input>(value).is_err());
        i.events.push(i.events[0].clone());
        assert!(evaluate(&i).is_err());
        assert!(example("invalid").is_err());
    }

    fn set_window(input: &mut Input, id: &str, at: u32, latest: u32) {
        let e = input.events.iter_mut().find(|e| e.id == id).unwrap();
        e.at = at;
        e.latest = latest;
        e.known_at = latest + 1;
    }

    #[test]
    fn late_commit_requires_coverage_beyond_the_retry_horizon() {
        let mut i = example("closed").unwrap();
        set_window(&mut i, "receipt-T8.1", 155, 155);
        let out = evaluate(&i).unwrap();
        let t8 = &out.requests[1];
        assert_eq!(t8.server_effect.verdict, Clear);
        assert_eq!(t8.distinct_commits, ["tx-T8.1"]);
        assert_eq!(t8.effect.verdict, Block);
        assert_eq!(t8.journal.verdict, Hold);
        assert_eq!(t8.exactly_once.verdict, Hold);
        assert_eq!(t8.fulfillment.verdict, Hold);
        for (id, expected) in [("seal-T8-P", Hold), ("seal-T8-Q", Clear)] {
            set_window(&mut i, id, 156, 156);
            let seal = i.events.iter_mut().find(|e| e.id == id).unwrap();
            if let Fact::Seal { through, .. } = &mut seal.fact {
                *through = 155;
            }
            let amended = evaluate(&i).unwrap();
            assert_eq!(amended.requests[1].exactly_once.verdict, expected);
            assert_eq!(amended.requests[1].effect.verdict, Block);
        }
    }

    #[test]
    fn impossible_upstream_orders_do_not_identify_a_producer() {
        let baseline = run("retry");
        let good = &baseline.requests[0].attempts[1];
        assert_eq!(good.response.verdict, Clear);
        assert_eq!(
            good.response.witnesses,
            [
                "accepted-T7.2",
                "bridge-T7.2",
                "exchange-T7.2",
                "identity-A",
                "reply-T7.2",
            ]
        );
        for (id, at, dispatch) in [
            ("reply-T7.2", 121, Clear),
            ("accepted-T7.2", 125, Hold),
            ("exchange-T7.2", 121, Hold),
        ] {
            let mut i = example("retry").unwrap();
            set_window(&mut i, id, at, at);
            let out = evaluate(&i).unwrap();
            let a = &out.requests[0].attempts;
            assert_eq!(a[0].timeout.verdict, Clear);
            assert_eq!(a[1].dispatch.verdict, dispatch);
            assert_eq!(a[1].status, Some(200));
            assert_eq!(a[1].producer, None);
            assert_eq!(a[1].response.verdict, Hold);
            assert_eq!(a[1].response.witnesses, good.response.witnesses);
            assert_eq!(out.requests[1], baseline.requests[1]);
        }
        for id in ["accepted-T7.2", "exchange-T7.2"] {
            let mut i = example("retry").unwrap();
            i.events.retain(|e| e.id != id);
            let out = evaluate(&i).unwrap();
            assert_eq!(out.requests[0].attempts[1].producer, None);
        }
    }

    #[test]
    fn feasible_intervals_must_share_one_order_across_the_whole_chain() {
        let mut i = example("retry").unwrap();
        set_window(&mut i, "accepted-T7.2", 124, 124);
        set_window(&mut i, "bridge-T7.2", 122, 125);
        set_window(&mut i, "exchange-T7.2", 123, 124);
        set_window(&mut i, "reply-T7.2", 123, 123);
        // Adjacent pairs are compatible, but the first stage forces 124 or later.
        let denied = evaluate(&i).unwrap();
        assert_eq!(denied.requests[0].attempts[1].producer, None);
        set_window(&mut i, "reply-T7.2", 123, 124);
        let tied = evaluate(&i).unwrap();
        assert_eq!(tied.requests[0].attempts[1].producer.as_deref(), Some("A"));
    }

    #[test]
    fn same_transaction_requires_a_common_time_before_counting_or_linking() {
        let mut i = example("closed").unwrap();
        let mut copy = i
            .events
            .iter()
            .find(|e| e.id == "receipt-T8.1")
            .unwrap()
            .clone();
        copy.id = "receipt-T8-copy".into();
        i.events.push(copy);
        set_window(&mut i, "receipt-T8-copy", 145, 145);
        let out = evaluate(&i).unwrap();
        let t8 = &out.requests[1];
        assert_eq!(t8.distinct_commits, ["tx-T8.1"]);
        assert_eq!(t8.duplicate_reports, 0);
        assert_eq!(t8.server_effect.verdict, Clear);
        assert_eq!(t8.effect.verdict, Hold);
        assert_eq!(t8.exactly_once.verdict, Hold);
        assert_eq!(t8.fulfillment.verdict, Hold);
        assert_eq!(t8.effect.witnesses, ["receipt-T8-copy", "receipt-T8.1"]);
        i.events.reverse();
        assert_eq!(evaluate(&i).unwrap(), out);
        set_window(&mut i, "receipt-T8.1", 107, 147);
        set_window(&mut i, "receipt-T8-copy", 120, 140);
        let after_queue = evaluate(&i).unwrap();
        let t8 = &after_queue.requests[1];
        assert_eq!(t8.duplicate_reports, 1);
        assert_eq!(t8.effect.verdict, Clear);
        assert_eq!(t8.fulfillment.verdict, Hold);
        set_window(&mut i, "receipt-T8-copy", 109, 112);
        let resolved = evaluate(&i).unwrap();
        assert_eq!(resolved.requests[1].fulfillment.verdict, Clear);
        assert_eq!(resolved.requests[1].exactly_once.verdict, Clear);
    }

    #[test]
    fn owner_decision_before_the_operation_cannot_accept_it() {
        let mut i = example("closed").unwrap();
        set_window(&mut i, "owner-T8", 90, 90);
        let out = evaluate(&i).unwrap();
        let t8 = &out.requests[1];
        assert_eq!(t8.owner_acceptance.verdict, Hold);
        assert_eq!(t8.owner_acceptance.witnesses, ["owner-T8"]);
        assert_eq!(t8.exactly_once.verdict, Clear);
        assert_eq!(t8.fulfillment.verdict, Clear);
    }

    #[test]
    fn retry_graph_rejects_cycles_even_when_all_times_are_tied() {
        let mut i = example("retry").unwrap();
        for a in &mut i.requests[0].attempts {
            a.start = 120;
            a.finish = 120;
        }
        set_window(&mut i, "accepted-T7.1", 120, 120);
        set_window(&mut i, "accepted-T7.2", 120, 120);
        let set_first_parent = |i: &mut Input, parent: Option<String>| {
            let e = i
                .events
                .iter_mut()
                .find(|e| e.id == "accepted-T7.1")
                .unwrap();
            if let Fact::Accepted { retry_of, .. } = &mut e.fact {
                *retry_of = parent;
            }
        };
        set_first_parent(&mut i, Some("T7.2".into()));
        let cycle = evaluate(&i).unwrap();
        for a in &cycle.requests[0].attempts {
            assert_eq!(a.retry.verdict, Hold);
            assert_eq!(a.retry_of, None);
            assert_eq!(a.retry.witnesses, ["accepted-T7.1", "accepted-T7.2"]);
        }
        set_first_parent(&mut i, None);
        let rooted = evaluate(&i).unwrap();
        assert_eq!(rooted.requests[0].attempts[1].retry.verdict, Clear);
    }

    #[test]
    fn future_evidence_cannot_change_prior_report_bytes_or_exclusions() {
        let mut i = example("shared").unwrap();
        let baseline = evaluate(&i).unwrap();
        let mut cache = example("conflict")
            .unwrap()
            .events
            .into_iter()
            .find(|e| e.id == "cache-T7.1")
            .unwrap();
        cache.known_at = i.cutoff + 1;
        i.events.push(cache);
        let mut duplicate = i.events[0].clone();
        duplicate.known_at = i.cutoff + 2;
        i.events.push(duplicate);
        let mut future = i.events[0].clone();
        future.id = "future-unknown-source".into();
        future.observer = "unknown".into();
        future.at = 170;
        future.latest = 170;
        future.known_at = 171;
        i.events.push(future);
        i.events.reverse();
        let prior = evaluate(&i).unwrap();
        assert_eq!(prior.excluded, baseline.excluded);
        assert_eq!(
            serde_json::to_vec(&prior).unwrap(),
            serde_json::to_vec(&baseline).unwrap()
        );
        i.cutoff += 1;
        let current = evaluate(&i).unwrap();
        assert_eq!(current.requests[0].attempts[0].dispatch.verdict, Hold);
        assert_eq!(current.requests[1], baseline.requests[1]);
    }

    #[test]
    fn every_example_is_order_invariant_and_round_trips() {
        for name in [
            "shared",
            "missing",
            "cache",
            "conflict",
            "unrelated",
            "wrong-account",
            "retry",
            "duplicate",
            "double",
            "closed",
            "copies",
            "corroborated",
        ] {
            let mut i = example(name).unwrap();
            let expected = evaluate(&i).unwrap();
            let json = serde_json::to_string(&i).unwrap();
            assert_eq!(i, serde_json::from_str::<Input>(&json).unwrap());
            i.events.reverse();
            i.requests.reverse();
            i.observers.reverse();
            i.members.reverse();
            i.profile.journal_partitions.reverse();
            for r in &mut i.requests {
                r.attempts.reverse();
            }
            assert_eq!(expected, evaluate(&i).unwrap(), "{name}");
        }
    }
}

#[cfg(test)]
mod evidence_tests;
