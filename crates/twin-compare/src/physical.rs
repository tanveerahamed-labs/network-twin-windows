//! Review of supplied physical observations. Times are integer UTC seconds.
//! Validity and reservation intervals include the start and exclude the end.
//! Inputs describe a synthetic census. This module performs no field actions.
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::{Finding, Verdict, valid_id};
use Verdict::{Block, Clear, Hold};

mod attachments;
mod examples;
mod observations;
mod projection;
mod resources;
mod tracing;

pub use examples::{CASES, example};
pub use projection::{OBSERVATION_COLUMNS, Projection, SOCKET_COLUMNS, project};

#[cfg(test)]
mod evidence_tests;
#[cfg(test)]
mod tests;

macro_rules! records {
    ($( $(#[$attr:meta])* $name:ident { $($f:ident : $ty:ty),* $(,)? } )*) => {
        $(
            $(#[$attr])*
            #[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
            #[serde(deny_unknown_fields)]
            pub struct $name { $(pub $f: $ty),* }
        )*
    };
}
macro_rules! choices {
    ($($name:ident { $($variant:ident),+ $(,)? })*) => {
        $(
            #[derive(Debug, Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
            #[serde(rename_all = "kebab-case")]
            pub enum $name { $($variant),+ }
        )*
    };
}
choices! {
    Phase {Before, After, Reversed}
    Coverage {VerifiedEmpty, Enumerated, Partial, Unobserved}
    Occupancy {Empty, Unobserved, Partial, Transit, Direct, Mixed, Disputed}
    Role {Direct, Phone, Downstream, Transit}
    Face {Socket, Front, Rear, Far}
    Link {Cable, Through}
    End {Near, Far}
    Medium {Copper, Fiber}
    ReservationKind {Old, New, Independent}
    AttachmentStatus {
        Verified, TransitCandidate, UnverifiedBinding, IncompleteCoverage,
        StaleEvidence, UncertainClock, PossibleOverlap, PermittedMultihoming,
        ExclusiveConflict, CompetingRows, MissingAuthority, RoleChange,
    }
}

records! {
    #[derive(Copy)]
    Window {start:u64, end:u64}
    Location {
        site:String, rack:String, position:u16, chassis:String, member:u16,
        slot:u16, card:String, socket:u16, lane:u8, breakout:u8,
    }
    Binding {socket:String, location:Location}
    Label {value:String, valid:Window}
    Socket {
        id:String, location:Location, valid:Window, member_verified:Option<bool>,
        label:Option<Label>, aliases:Vec<Label>, profile:String, pool:String,
    }
    Reading {
        id:String, port:Binding, phase:Phase, coverage:Coverage, valid:Window,
        skew:u64, witness:String,
    }
    Observation {
        id:String, reading:String, endpoint:String, role:Role, behind:Option<String>,
        address:Option<String>, witness:String,
    }
    Multihoming {endpoint:String, ports:Vec<Binding>, valid:Window, witness:String}
    Demand {watts:Option<u32>, mbps:u32, medium:Medium, optic:Option<String>}
    Capability {
        id:String, valid:Window, available:Option<bool>, watts:Option<u32>,
        mbps:Option<u32>, media:Option<Vec<Medium>>, optics:Option<Vec<String>>,
    }
    Pool {id:String, valid:Window, watts:Option<u32>, census_complete:bool}
    PortMapping {port:Binding, profile:String, pool:String}
    /// An explicit candidate mapping is required for every affected reservation.
    Replacement {
        id:String, chassis:String, candidate:String, valid:Window, mappings:Vec<PortMapping>,
    }
    Claim {id:String, port:Binding, service:String, owner:String, valid:Window, demand:Demand}
    Target {port:Binding, circuit:String, far:String}
    Reversal {work:Window, verify:u64, checklist:Option<String>}
    Move {
        id:String, old:Target, new:Target, expected:Vec<String>, service:String,
        owner:String, technician:String, authorization:String, demand:Demand,
        before:u64, cutover:Window, after:u64, reversal:Option<Reversal>,
    }
    /// At a socket, 'name' is the bound socket ID. A panel termination uses
    /// the panel ID and jack number. At the far end, 'name' is the jack ID.
    Terminal {face:Face, name:String, jack:u16}
    Segment {
        id:String, link:Link, circuit:String, from:Terminal, to:Terminal, valid:Window,
    }
    Trace {id:String, movement:String, phase:Phase, port:Binding, segments:Vec<Segment>}
    FieldTest {
        id:String, trace:String, end:End, port:Binding, circuit:String,
        expected_far:String, measured_far:Option<String>, at:u64, skew:u64,
        tester:String, authorization:String, passed:Option<bool>,
    }
    ServiceTest {
        id:String, movement:String, phase:Phase, port:Binding, service:String,
        at:u64, skew:u64, tester:String, authorization:String, passed:Option<bool>,
    }
    /// Positive numeric grants determine stable, recipient-local row names.
    Grant {id:String, public_ref:u32}
    Permissions {sockets:Vec<Grant>, observations:Vec<Grant>}
    Input {
        sockets:Vec<Socket>, readings:Vec<Reading>, observations:Vec<Observation>,
        multihoming:Vec<Multihoming>, exclusive:Vec<String>, profiles:Vec<Capability>,
        pools:Vec<Pool>, replacements:Vec<Replacement>, commitments:Vec<Claim>,
        moves:Vec<Move>, traces:Vec<Trace>, field_tests:Vec<FieldTest>,
        service_tests:Vec<ServiceTest>, permits:Permissions,
    }
    SocketReview {
        port:Binding, phase_states:Vec<Snapshot>, reservations:Vec<String>,
        impacted_moves:Vec<String>,
    }
    Snapshot {
        phase:Phase, occupancy:Occupancy, reading:Option<String>, direct:Vec<String>,
        transit:Vec<String>, observations:Vec<String>, unknown_address:Vec<String>,
    }
    IdentityOverlap {
        endpoint:String, first:String, second:String, decision:Verdict, reason:String,
    }
    /// The possible interval expands each boundary by clock error. The
    /// confirmed interval contracts it and may be empty.
    AttachmentEvidence {
        endpoint:String, observation:String, reading:String, port:Binding,
        role:Role, behind:Option<String>, valid:Window, skew:u64, possible:Window,
        confirmed:Option<Window>, witnesses:Vec<String>,
    }
    AttachmentReview {
        evidence:AttachmentEvidence, status:AttachmentStatus, related:Vec<String>,
        reason:String, next:String,
    }
    /// A change between observed intervals only. This does not identify an
    /// exact transition instant or establish that a technician took action.
    ObservedMove {
        endpoint:String, role:Role, behind:Option<String>, from:AttachmentEvidence,
        to:AttachmentEvidence,
    }
    /// A pair of independent access-side observations. This asserts temporal
    /// order and a different socket, independent of any single-link guarantee.
    AttachmentChange {
        endpoint:String, role:Role, behind:Option<String>, from:AttachmentEvidence,
        to:AttachmentEvidence, exclusive_move:Verdict,
    }
    Comparison {
        socket:String, expected:Vec<String>, observed:Vec<String>, missing:Vec<String>,
        unexpected:Vec<String>, decision:Verdict,
    }
    Checkpoint {
        phase:Phase, at:u64, old:Comparison, new:Comparison, continuity:Verdict,
        near:Verdict, far:Verdict, service:Option<Verdict>, decision:Verdict,
    }
    MoveReview {
        id:String, service:String, owner:String, reservations:Vec<String>,
        resources:Verdict, before:Checkpoint, after:Checkpoint, reversal:Option<Checkpoint>,
        decision:Verdict,
    }
    ReservationReview {
        id:String, kind:ReservationKind, movement:Option<String>, claim:Claim,
        replacement:Option<String>, pool:Option<String>, profile:Option<String>,
        conflicting:Vec<String>, watt_deficit:Option<u32>, mbps_deficit:Option<u32>,
        issues:Vec<String>, decision:Verdict,
    }
    PowerWindow {
        valid:Window, reservations:Vec<String>, moves:Vec<String>, owners:Vec<String>,
        known_demand_w:u64, capacity_w:Option<u32>, deficit_w:Option<u64>, decision:Verdict,
    }
    PowerReview {
        pool:String, windows:Vec<PowerWindow>, affected_reservations:Vec<String>,
        affected_moves:Vec<String>, decision:Verdict,
    }
    Report {
        input_digest:String, decision:Verdict, findings:Vec<Finding>, sockets:Vec<SocketReview>,
        moves:Vec<MoveReview>, reservations:Vec<ReservationReview>, power:Vec<PowerReview>,
        overlaps:Vec<IdentityOverlap>, attachments:Vec<AttachmentReview>,
        observed_changes:Vec<AttachmentChange>, observed_moves:Vec<ObservedMove>,
    }
}

impl Window {
    fn valid(self) -> bool {
        self.start < self.end
    }
    fn covers(self, other: Self) -> bool {
        self.start <= other.start && self.end >= other.end
    }
    fn contains(self, at: u64) -> bool {
        self.start <= at && at < self.end
    }
    fn covers_test(self, at: u64, skew: u64) -> bool {
        at.checked_sub(skew).is_some_and(|t| self.contains(t))
            && at.checked_add(skew).is_some_and(|t| self.contains(t))
    }
    fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }
    fn shrink(self, skew: u64) -> Self {
        Self {
            start: self.start.saturating_add(skew),
            end: self.end.saturating_sub(skew),
        }
    }
    fn expand(self, skew: u64) -> Self {
        Self {
            start: self.start.saturating_sub(skew),
            end: self.end.saturating_add(skew),
        }
    }
}

impl Socket {
    fn binding(&self) -> Binding {
        Binding {
            socket: self.id.clone(),
            location: self.location.clone(),
        }
    }
}
impl Move {
    fn reserved(&self) -> Window {
        Window {
            start: self.before,
            end: self.reversal.as_ref().map_or(self.after, |r| r.verify) + 1,
        }
    }
    fn proof(&self, phase: Phase) -> Window {
        match phase {
            Phase::Before => Window {
                start: self.before,
                end: self.cutover.start,
            },
            Phase::After => Window {
                start: self.cutover.end,
                end: self.after + 1,
            },
            Phase::Reversed => self
                .reversal
                .as_ref()
                .map_or(Window { start: 0, end: 0 }, |r| Window {
                    start: r.work.end,
                    end: r.verify + 1,
                }),
        }
    }
}

fn id_set<'a>(ids: impl IntoIterator<Item = &'a String>, kind: &str) -> Result<BTreeSet<&'a str>> {
    let mut distinct = BTreeSet::new();
    for id in ids {
        ensure!(
            valid_id(id) && distinct.insert(id.as_str()),
            "Invalid or repeated {kind} ID"
        );
    }
    Ok(distinct)
}

fn validate(input: &Input) -> Result<()> {
    let ports = id_set(input.sockets.iter().map(|s| &s.id), "socket")?;
    ensure!(!ports.is_empty(), "Empty socket census");
    for (index, port) in input.sockets.iter().enumerate() {
        let loc = &port.location;
        ensure!(
            [&loc.site, &loc.rack, &loc.chassis, &loc.card]
                .into_iter()
                .all(|s| valid_id(s))
                && loc.position > 0
                && loc.member > 0
                && loc.socket > 0
                && loc.lane > 0
                && loc.lane <= loc.breakout,
            "Invalid socket coordinates"
        );
        for previous in &input.sockets[..index] {
            let prior = &previous.location;
            if !port.valid.overlaps(previous.valid)
                || loc.site != prior.site
                || loc.rack != prior.rack
                || loc.position != prior.position
                || loc.member != prior.member
            {
                continue;
            }
            ensure!(
                loc.chassis == prior.chassis,
                "Concurrent chassis conflict at one physical unit"
            );
            if loc.slot != prior.slot {
                continue;
            }
            ensure!(
                loc.card == prior.card,
                "Concurrent card conflict in one chassis slot"
            );
            if loc.socket == prior.socket {
                ensure!(
                    loc.breakout == prior.breakout && loc.lane != prior.lane,
                    "Duplicated physical lane or incompatible breakout"
                );
            }
        }
        ensure!(
            port.valid.valid()
                && port
                    .label
                    .iter()
                    .chain(&port.aliases)
                    .all(|l| l.valid.valid()),
            "Invalid socket or label lifetime"
        );
    }
    let readings = id_set(input.readings.iter().map(|r| &r.id), "reading")?;
    let mut by_phase = BTreeSet::new();
    for r in &input.readings {
        ensure!(
            ports.contains(r.port.socket.as_str())
                && r.valid.valid()
                && by_phase.insert((&r.port.socket, r.phase)),
            "Invalid or repeated socket reading"
        );
    }
    let obs = id_set(input.observations.iter().map(|o| &o.id), "observation")?;
    for o in &input.observations {
        ensure!(
            readings.contains(o.reading.as_str()) && valid_id(&o.endpoint),
            "Unknown reading or missing endpoint identity"
        );
    }
    id_set(input.exclusive.iter(), "exclusive endpoint")?;
    for h in &input.multihoming {
        ensure!(
            h.valid.valid()
                && valid_id(&h.endpoint)
                && h.ports.len() >= 2
                && !input.exclusive.contains(&h.endpoint),
            "Invalid multihoming authority"
        );
    }
    for (grants, allowed) in [
        (&input.permits.sockets, ports),
        (&input.permits.observations, obs),
    ] {
        id_set(grants.iter().map(|g| &g.id), "grant")?;
        let mut refs = BTreeSet::new();
        for g in grants {
            ensure!(
                allowed.contains(g.id.as_str()) && g.public_ref > 0 && refs.insert(g.public_ref),
                "Unknown or repeated projection reference"
            );
        }
    }
    id_set(input.profiles.iter().map(|c| &c.id), "capability")?;
    id_set(input.pools.iter().map(|p| &p.id), "pool")?;
    id_set(input.replacements.iter().map(|r| &r.id), "replacement")?;
    id_set(input.commitments.iter().map(|c| &c.id), "claim")?;
    ensure!(
        input.profiles.iter().all(|c| c.valid.valid())
            && input.pools.iter().all(|p| p.valid.valid())
            && input.commitments.iter().all(|c| c.valid.valid()),
        "Invalid supply or claim interval"
    );
    let mut replaced = BTreeSet::new();
    for r in &input.replacements {
        ensure!(
            r.valid.valid()
                && valid_id(&r.chassis)
                && valid_id(&r.candidate)
                && r.chassis != r.candidate
                && replaced.insert(&r.chassis)
                && input
                    .sockets
                    .iter()
                    .any(|s| s.location.chassis == r.chassis),
            "Invalid replacement"
        );
        id_set(
            r.mappings.iter().map(|m| &m.port.socket),
            "replacement port",
        )?;
        ensure!(
            r.mappings.iter().all(|m| input
                .sockets
                .iter()
                .any(|s| s.id == m.port.socket && s.location.chassis == r.chassis)),
            "Replacement mapping outside its chassis"
        );
    }
    let moves = id_set(input.moves.iter().map(|m| &m.id), "move")?;
    for m in &input.moves {
        id_set(m.expected.iter(), "expected endpoint")?;
        ensure!(
            !m.expected.is_empty()
                && m.before < m.cutover.start
                && m.cutover.valid()
                && m.cutover.end <= m.after
                && m.after < u64::MAX
                && m.reversal.as_ref().is_none_or(|r| r.work.valid()
                    && r.work.start > m.after
                    && r.work.end <= r.verify
                    && r.verify < u64::MAX),
            "Invalid cutover or reversal sequence"
        );
    }
    let planned_phase = |movement: &str, phase: Phase| {
        moves.contains(movement)
            && (phase != Phase::Reversed
                || input
                    .moves
                    .iter()
                    .any(|m| m.id == movement && m.reversal.is_some()))
    };
    let traces = id_set(input.traces.iter().map(|t| &t.id), "trace")?;
    id_set(input.field_tests.iter().map(|t| &t.id), "field test")?;
    id_set(input.service_tests.iter().map(|t| &t.id), "service test")?;
    for trace in &input.traces {
        ensure!(
            planned_phase(&trace.movement, trace.phase)
                && trace.segments.iter().all(|s| s.valid.valid()),
            "Invalid trace reference, phase or interval"
        );
    }
    ensure!(
        input
            .field_tests
            .iter()
            .all(|t| traces.contains(t.trace.as_str()))
            && input
                .service_tests
                .iter()
                .all(|t| planned_phase(&t.movement, t.phase)),
        "Orphan test receipt or unplanned phase"
    );
    Ok(())
}

fn note(
    findings: &mut Vec<Finding>,
    stage: &str,
    key: &str,
    decision: Verdict,
    reason: impl Into<String>,
    witnesses: Vec<String>,
    next: &str,
) {
    findings.push(Finding::new(
        format!("ph-{stage}-{key}"),
        key,
        stage,
        decision,
        reason,
        witnesses,
        if decision == Clear {
            "No additional check for this requirement."
        } else {
            next
        },
    ));
}

pub fn evaluate(input: &Input) -> Result<Report> {
    validate(input)?;
    let mut findings = Vec::new();
    let census = observations::Census::new(input);
    census.note_conflicts(&mut findings);
    let overlaps = census.overlaps(&mut findings);
    let (reservations, power) = resources::review(input, &mut findings);
    let sockets = census.socket_rows(&reservations);
    let (attachments, observed_changes) = attachments::infer(&census, &sockets);
    // Preserve the original, stronger claim separately from the two sightings.
    let observed_moves = observed_changes
        .iter()
        .filter(|m| m.exclusive_move == Clear)
        .map(|m| ObservedMove {
            endpoint: m.endpoint.clone(),
            role: m.role,
            behind: m.behind.clone(),
            from: m.from.clone(),
            to: m.to.clone(),
        })
        .collect();
    let mut moves = Vec::new();
    for m in &input.moves {
        let tied: Vec<_> = reservations
            .iter()
            .filter(|r| r.movement.as_ref() == Some(&m.id))
            .collect();
        let resources = Verdict::all(tied.iter().map(|r| r.decision));
        let mut check = |phase| tracing::checkpoint(&census, m, phase, &overlaps, &mut findings);
        let before = check(Phase::Before);
        let after = check(Phase::After);
        let reversal = m.reversal.as_ref().map(|_| check(Phase::Reversed));
        let decision = Verdict::all(
            [resources, before.decision, after.decision]
                .into_iter()
                .chain(reversal.iter().map(|r| r.decision)),
        );
        moves.push(MoveReview {
            id: m.id.clone(),
            service: m.service.clone(),
            owner: m.owner.clone(),
            reservations: tied.iter().map(|r| r.id.clone()).collect(),
            resources,
            before,
            after,
            reversal,
            decision,
        });
    }
    if input.moves.is_empty() && input.commitments.is_empty() {
        note(
            &mut findings,
            "scope",
            "empty",
            Hold,
            "No service or move obligations were supplied.",
            vec![],
            "Supply the intended service population.",
        );
    }
    let mut unique = BTreeSet::new();
    for f in &findings {
        if !unique.insert(&f.id) || f.id.len() > 96 || !f.id.is_ascii() {
            bail!("Non-unique finding identifier");
        }
    }
    let decision = Verdict::all(findings.iter().map(|f| f.verdict));
    Ok(Report {
        input_digest: crate::fingerprint(input)?,
        decision,
        findings,
        sockets,
        moves,
        reservations,
        power,
        overlaps,
        attachments,
        observed_changes,
        observed_moves,
    })
}
