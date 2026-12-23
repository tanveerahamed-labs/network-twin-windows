//! Synthetic replay of one attempt and one return packet at a named control.
//! Ticks are exact on one clock. Sources are stipulated originals for their
//! indicated observation type. Knowledge time never breaks an evidential tie.
use crate::{Finding, Verdict, valid_id};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;

mod examples;
pub use examples::{CASES, example};
#[cfg(test)]
mod tests;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub query: Query,
    pub records: Vec<Record>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub tenant: String,
    pub realm: String,
    pub service: String,
    pub pool: String,
    pub address: Ipv4Addr,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attempt {
    pub request: String,
    pub attempt: u32,
    pub incident_at: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Suspicion {
    ReturnDiscard,
    WrongMember,
    Unspecified,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub scope: Scope,
    pub attempt: Attempt,
    pub control: String,
    pub packet: String,
    pub return_at: u64,
    pub as_of: u64,
    pub initially_suspected: Suspicion,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Member {
    pub name: String,
    pub generation: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub from: u64,
    pub until: u64,
}

impl Window {
    fn contains(&self, tick: u64) -> bool {
        (self.from..self.until).contains(&tick)
    }
}

/// The exchange distinguishes simultaneous requests on a shared connection.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub member: Member,
    pub connection: String,
    pub generation: u32,
    pub exchange: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dispatch {
    pub at: u64,
    pub link: Link,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    Permit,
    Discard,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Enforcement {
    pub rule: String,
    pub action: Action,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Observation {
    Incarnation {
        member: Member,
        valid: Window,
    },
    Membership {
        member: Member,
        valid: Window,
    },
    Dispatch {
        attempt: Attempt,
        selection: Dispatch,
    },
    ReturnControl {
        attempt: Attempt,
        link: Link,
        at: u64,
        packet: String,
        control: String,
        enforcement: Enforcement,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub id: String,
    pub source: String,
    pub scope: Scope,
    pub known_at: u64,
    pub supersedes: Option<String>,
    pub observation: Observation,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Status<T> {
    Proven(T),
    Unknown,
    Conflict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact<T> {
    pub status: Status<T>,
    pub witnesses: Vec<String>,
}

impl<T> Fact<T> {
    fn proven(&self) -> Option<&T> {
        match &self.status {
            Status::Proven(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Facts {
    pub owner_at_arrival: Fact<Member>,
    pub dispatch: Fact<Dispatch>,
    /// Without a dispatch this is a candidate lookup at arrival only.
    pub sampled_at: u64,
    pub incarnation: Fact<Member>,
    pub membership: Fact<Member>,
    pub owner_at_return: Fact<Member>,
    /// Direct event on the exact bridge. This may be disputed even while
    /// membership or incarnation evidence prevents attribution.
    pub packet_observation: Fact<Enforcement>,
    /// Attributed control finding after all required joins.
    pub return_control: Fact<Enforcement>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    pub query: Query,
    pub facts: Facts,
    /// Active observations supporting the displayed facts.
    pub witnesses: Vec<Record>,
    /// Superseded ancestors of the active observations, for replay only.
    pub provenance: Vec<Record>,
    pub open_segments: Vec<String>,
    pub next_evidence: Option<String>,
    pub limits: String,
}

impl Report {
    /// Rebuild this cut using only cited records and their correction history.
    pub fn replay_input(&self) -> Input {
        Input {
            query: self.query.clone(),
            records: self
                .provenance
                .iter()
                .chain(&self.witnesses)
                .cloned()
                .collect(),
        }
    }
}

impl Scope {
    fn valid(&self) -> bool {
        self.address.is_documentation()
            && [&self.tenant, &self.realm, &self.service, &self.pool]
                .into_iter()
                .all(|s| valid_id(s))
    }
}

impl Attempt {
    fn valid(&self) -> bool {
        self.attempt > 0 && valid_id(&self.request)
    }
}

impl Member {
    fn valid(&self) -> bool {
        self.generation > 0 && valid_id(&self.name)
    }
}

impl Link {
    fn valid(&self) -> bool {
        self.member.valid()
            && self.generation > 0
            && valid_id(&self.connection)
            && valid_id(&self.exchange)
    }
}

impl Record {
    fn valid(&self) -> bool {
        use Observation::*;
        if !self.scope.valid() || !valid_id(&self.id) || !valid_id(&self.source) {
            return false;
        }
        match &self.observation {
            Incarnation { member, valid } | Membership { member, valid } => {
                member.valid() && valid.from < valid.until
            }
            Dispatch { attempt, selection } => {
                attempt.valid()
                    && selection.link.valid()
                    && (attempt.incident_at..=self.known_at).contains(&selection.at)
            }
            ReturnControl {
                attempt,
                link,
                at,
                packet,
                control,
                enforcement,
            } => {
                attempt.valid()
                    && link.valid()
                    && (attempt.incident_at..=self.known_at).contains(at)
                    && valid_id(packet)
                    && valid_id(control)
                    && valid_id(&enforcement.rule)
            }
        }
    }

    /// Only a later observation by the same source about the same subject
    /// can replace its predecessor. A competing source stays visible.
    fn revises(&self, old: &Self) -> bool {
        use Observation::*;
        if self.known_at <= old.known_at || self.scope != old.scope || self.source != old.source {
            return false;
        }
        match (&self.observation, &old.observation) {
            (Incarnation { member: a, .. }, Incarnation { member: b, .. })
            | (Membership { member: a, .. }, Membership { member: b, .. }) => a == b,
            (Dispatch { attempt: a, .. }, Dispatch { attempt: b, .. }) => a == b,
            (
                ReturnControl {
                    attempt: a,
                    link: l,
                    at: t,
                    packet: p,
                    control: c,
                    ..
                },
                ReturnControl {
                    attempt: b,
                    link: m,
                    at: u,
                    packet: q,
                    control: d,
                    ..
                },
            ) => (a, l, t, p, c) == (b, m, u, q, d),
            _ => false,
        }
    }
}

struct Snapshot<'a> {
    rows: Vec<&'a Record>,
    retired: BTreeMap<&'a str, &'a Record>,
}

impl Snapshot<'_> {
    fn provenance(&self, witnesses: &[Record]) -> Vec<Record> {
        // All predecessor edges were validated and point strictly backward.
        // Each shared ancestor needs to be visited only once.
        let mut ancestors = BTreeMap::new();
        for witness in witnesses {
            let mut prior = witness.supersedes.as_deref();
            while let Some(record) = prior.and_then(|id| self.retired.get(id)) {
                if ancestors.insert(record.id.as_str(), *record).is_some() {
                    break;
                }
                prior = record.supersedes.as_deref();
            }
        }
        ancestors.into_values().cloned().collect()
    }
}

fn active(input: &Input) -> Result<Snapshot<'_>> {
    let q = &input.query;
    ensure!(
        q.scope.valid() && q.attempt.valid() && valid_id(&q.packet) && valid_id(&q.control),
        "expected scoped synthetic identifiers and an IPv4 documentation address"
    );
    ensure!(
        q.attempt.incident_at <= q.return_at && q.return_at <= q.as_of,
        "invalid incident, return or knowledge time"
    );
    let mut visible = BTreeMap::new();
    for r in input.records.iter().filter(|r| r.known_at <= q.as_of) {
        ensure!(r.valid(), "invalid as-of observation");
        ensure!(
            visible.insert(&r.id, r).is_none(),
            "duplicate as-of record ID"
        );
    }
    let mut retired = BTreeMap::new();
    for r in visible.values() {
        if let Some(id) = &r.supersedes {
            let Some(&old) = visible.get(id) else {
                anyhow::bail!("missing as-of predecessor");
            };
            ensure!(r.revises(old), "invalid as-of supersession");
            retired.insert(id.as_str(), old);
        }
    }
    let rows = visible
        .into_values()
        .filter(|r| r.scope == q.scope && !retired.contains_key(r.id.as_str()))
        .collect();
    Ok(Snapshot { rows, retired })
}

fn resolve<T: Eq>(rows: &[&Record], pick: impl Fn(&Observation) -> Option<T>) -> Fact<T> {
    let mut status = Status::Unknown;
    let mut witnesses = Vec::new();
    for r in rows {
        if let Some(value) = pick(&r.observation) {
            witnesses.push(r.id.clone());
            status = match status {
                Status::Unknown => Status::Proven(value),
                Status::Proven(prior) if prior == value => Status::Proven(prior),
                _ => Status::Conflict,
            };
        }
    }
    Fact { status, witnesses }
}

pub fn evaluate(input: &Input) -> Result<Report> {
    let snapshot = active(input)?;
    let rows = snapshot.rows.as_slice();
    let q = &input.query;
    let arrival = q.attempt.incident_at;
    // An attempt has exactly one dispatch if it was dispatched at all.
    // Resolve contrary reports before testing the requested return time.
    let mut dispatch = resolve(rows, |o| match o {
        Observation::Dispatch { attempt, selection } if attempt == &q.attempt => {
            Some(selection.clone())
        }
        _ => None,
    });
    // A scoped connection may carry many requests. Its exact exchange is
    // the immutable bridge from one dispatch to one attempt. Two claims
    // to that exchange are a conflict for both, independent of row order.
    let aliases = dispatch
        .proven()
        .map(|d| {
            rows.iter()
                .filter_map(|r| match &r.observation {
                    Observation::Dispatch { attempt, selection }
                        if attempt != &q.attempt && selection.link == d.link =>
                    {
                        Some(r.id.clone())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let collision = !aliases.is_empty();
    if collision {
        dispatch.status = Status::Conflict;
        dispatch.witnesses.extend(aliases);
        dispatch.witnesses.sort();
    }
    let too_late = dispatch.proven().is_some_and(|s| s.at > q.return_at);
    if too_late {
        dispatch.status = Status::Unknown;
    }
    let selected = dispatch.proven();
    let sampled_at = selected.map_or(arrival, |s| s.at);
    let member = selected.map(|s| &s.link.member);
    let owner = |tick| {
        resolve(rows, |o| match o {
            Observation::Incarnation { member, valid } if valid.contains(tick) => {
                Some(member.clone())
            }
            _ => None,
        })
    };
    let owner_at_arrival = owner(arrival);
    let incarnation = owner(sampled_at);
    let owner_at_return = owner(q.return_at);
    let membership = resolve(rows, |o| match o {
        Observation::Membership { member, valid } if valid.contains(sampled_at) => {
            Some(member.clone())
        }
        _ => None,
    });

    // Endpoint matches alone cannot bridge a lapse or conflicting owner
    // between selection and the return packet. Adjacent intervals may join.
    let mut lifetime = Vec::new();
    let mut windows = Vec::new();
    let mut competing = false;
    for row in rows {
        if let Observation::Incarnation {
            member: observed,
            valid,
        } = &row.observation
            && valid.until > sampled_at
            && valid.from <= q.return_at
        {
            lifetime.push(row.id.clone());
            if member == Some(observed) {
                windows.push((valid.from, valid.until));
            } else {
                competing = true;
            }
        }
    }
    windows.sort_unstable();
    let mut covered_until = sampled_at;
    for (from, until) in windows {
        if from > covered_until {
            break;
        }
        covered_until = covered_until.max(until);
    }
    let identity_ok = selected.is_some() && !competing && covered_until > q.return_at;
    let membership_ok = selected.is_some() && member == membership.proven();
    let packet_observation = resolve(rows, |o| match o {
        Observation::ReturnControl {
            attempt,
            link,
            at,
            packet,
            control,
            enforcement,
        } if attempt == &q.attempt
            && selected.is_some_and(|s| &s.link == link)
            && *at == q.return_at
            && packet == &q.packet
            && control == &q.control =>
        {
            Some(enforcement.clone())
        }
        _ => None,
    });

    let return_control = if identity_ok && membership_ok {
        packet_observation.clone()
    } else {
        Fact {
            status: Status::Unknown,
            witnesses: Vec::new(),
        }
    };

    let scope = &q.scope;
    let subject = format!(
        "{}/{}/{}/{} / {} / {} / attempt {}",
        scope.tenant,
        scope.realm,
        scope.service,
        scope.pool,
        scope.address,
        q.attempt.request,
        q.attempt.attempt
    );
    let mut findings = Vec::new();
    let mut add = |stage: &str, verdict, reason: String, ids: Vec<String>, next: String| {
        findings.push(Finding::new(
            format!("asof.{stage}"),
            &subject,
            stage,
            verdict,
            reason,
            ids,
            if verdict == Verdict::Hold {
                next
            } else {
                String::new()
            },
        ));
    };
    let required = |ok| if ok { Verdict::Clear } else { Verdict::Hold };
    let dispatch_reason = match &dispatch.status {
        Status::Proven(s) => format!(
            "The attempt was dispatched to {} generation {} at tick {}.",
            s.link.member.name, s.link.member.generation, s.at
        ),
        Status::Conflict if collision => {
            "Different attempts claim the same scoped exchange and connection generation.".into()
        }
        Status::Conflict => "The attempt has incompatible dispatch records.".into(),
        Status::Unknown if too_late => {
            "The only reported dispatch follows the requested return tick.".into()
        }
        Status::Unknown => {
            "No bridge identifies this attempt. Pool membership leaves selection open.".into()
        }
    };
    add(
        "dispatch",
        required(selected.is_some()),
        dispatch_reason,
        dispatch.witnesses.clone(),
        format!(
            "Proxy record linking {subject} at tick {arrival} to an exchange and connection generation."
        ),
    );
    add(
        "incarnation",
        required(identity_ok),
        match selected {
            None => {
                "The dispatch tick is unknown. The arrival lookup supplies candidate context only."
                    .into()
            }
            Some(_) if competing => {
                "An address owner disagrees with the selected generation during the exchange."
                    .into()
            }
            Some(_) if !identity_ok => {
                "The selected generation lacks continuous address evidence through the return tick."
                    .into()
            }
            Some(_) => {
                "The selected generation held the address from dispatch through the return tick."
                    .into()
            }
        },
        lifetime.clone(),
        format!(
            "Address history for {} from tick {} through {} in {}.",
            q.scope.address, sampled_at, q.return_at, q.scope.realm
        ),
    );
    add(
        "membership",
        required(membership_ok),
        match &membership.status {
            Status::Conflict => "Pool membership records disagree at the sampled tick.".into(),
            Status::Unknown => "Pool membership is unknown at the sampled tick.".into(),
            Status::Proven(_) if selected.is_none() => {
                "Arrival membership identifies a candidate only.".into()
            }
            Status::Proven(_) if !membership_ok => {
                "Pool membership identifies another generation at dispatch.".into()
            }
            Status::Proven(_) => format!("Pool membership covers dispatch at tick {sampled_at}."),
        },
        membership.witnesses.clone(),
        format!(
            "Membership interval for pool {} and {} at tick {}.",
            q.scope.pool, q.scope.address, sampled_at
        ),
    );
    let (decision, reason) = match &return_control.status {
        Status::Proven(e) => match e.action {
            Action::Permit => (
                Verdict::Clear,
                format!(
                    "{} permitted packet {} under rule {}.",
                    q.control, q.packet, e.rule
                ),
            ),
            Action::Discard => (
                Verdict::Block,
                format!(
                    "{} discarded packet {} under rule {}.",
                    q.control, q.packet, e.rule
                ),
            ),
        },
        Status::Conflict => (
            Verdict::Hold,
            "Control records disagree for the exact return packet.".into(),
        ),
        Status::Unknown if packet_observation.status == Status::Conflict => (
            Verdict::Hold,
            "The packet records disagree. Attribution through the selected member remains open."
                .into(),
        ),
        Status::Unknown if !identity_ok || !membership_ok => (
            Verdict::Hold,
            "The attempt cannot yet be linked through the selected pool member.".into(),
        ),
        Status::Unknown => (
            Verdict::Hold,
            "No exact return-control record establishes the outcome.".into(),
        ),
    };
    let mut linked = packet_observation.witnesses.clone();
    if !linked.is_empty() {
        linked.extend(lifetime);
        linked.extend_from_slice(&dispatch.witnesses);
        linked.extend_from_slice(&membership.witnesses);
    }
    add(
        "return-control",
        decision,
        reason,
        linked,
        format!(
            "Effective rule and action at {} on packet {} at tick {} for this exchange.",
            q.control, q.packet, q.return_at
        ),
    );
    let open: Vec<_> = findings
        .iter()
        .filter(|f| f.verdict == Verdict::Hold)
        .collect();
    let open_segments = open.iter().map(|f| f.stage.clone()).collect();
    let next_evidence = open.first().map(|f| f.next.clone());
    let mut ids: BTreeSet<_> = findings.iter().flat_map(|f| &f.witnesses).collect();
    ids.extend(&owner_at_arrival.witnesses);
    let witnesses: Vec<_> = rows
        .iter()
        .copied()
        .filter(|r| ids.contains(&r.id))
        .cloned()
        .collect();
    let provenance = snapshot.provenance(&witnesses);
    let facts = Facts {
        owner_at_arrival,
        dispatch,
        sampled_at,
        incarnation,
        membership,
        owner_at_return,
        packet_observation,
        return_control,
    };
    Ok(Report {
        decision: Verdict::all(findings.iter().map(|f| f.verdict)),
        findings,
        query: q.clone(),
        facts,
        witnesses,
        provenance,
        open_segments,
        next_evidence,
        limits: "One packet only. Client delivery, sole cause and business effect remain unknown."
            .into(),
    })
}
