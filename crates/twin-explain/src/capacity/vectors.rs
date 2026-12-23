//! Explicit joint selector model. Positions are zero-based in the original
//! request and server lists. Never infer a Cartesian product of marginals.
use super::*;
use anyhow::Context;
use std::collections::BTreeSet;

mod examples;
mod grants;
mod solver;
#[cfg(test)]
mod tests;

pub(super) use examples::declared_example;
pub(super) use grants::{limited, simultaneous_grants};

pub const MAX_REPORTS: usize = 32;
pub const MAX_ALIASES: usize = 8;
pub const MAX_SELECTORS: usize = 16;
pub const MAX_SELECTIONS: usize = 128;
pub const MAX_ALTERNATIVES: usize = 16;
pub const MAX_WORLDS: usize = 256;
pub const MAX_CHECKS: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Objective {
    Compliance,
    Existence,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Position {
    Server(usize),
    Reject,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Implementation {
    pub id: String,
    /// Known reachable ordered choices, including any rejected components.
    pub permitted: Vec<Vec<Position>>,
    /// Evidence that no other choice is reachable, independently of capacity.
    pub complete: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub authority: String,
    pub generation: u64,
    pub at: u32,
    /// One complete observation, in the original logical server order.
    pub servers: Vec<Supply>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub objective: Objective,
    pub authority: String,
    /// Authority knowledge cut, separate from the reservation schedule.
    pub at: u32,
    pub source_ids: Vec<String>,
    pub implementations: Vec<Implementation>,
    /// Possible actual installations. Uncertainty is not a guarantee request.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub installed: Vec<String>,
    /// A guarantee covers each named implementation at every possible demand
    /// timing and release. Supply observations remain alternative current facts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guarantee: Vec<String>,
    /// Additional supply observations. Only comparable, current observations
    /// are admitted as whole alternatives. No mixing capacities across rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<Snapshot>,
    /// A separately dated historical comparison, never a present alternative.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Snapshot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupplyUse {
    Admitted,
    Historical,
    StaleGeneration,
    WrongAuthority,
    OutsideCut,
    ChangedIdentity,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SupplyEvidence {
    pub snapshot: Snapshot,
    pub status: SupplyUse,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub report_id: String,
    pub tenant: String,
    pub request_id: String,
    pub amount: u32,
    pub interval: Interval,
    pub alternate_interval: Option<Interval>,
    pub release_verified: bool,
    pub allocation: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Membership {
    pub sources: Vec<usize>,
    pub consistent: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    Pass,
    Fail,
    Unknown,
}

impl From<Verdict> for Check {
    fn from(v: Verdict) -> Self {
        match v {
            Clear => Self::Pass,
            Block => Self::Fail,
            Hold => Self::Unknown,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feasibility {
    Possible,
    Impossible,
    Unresolved,
}
impl From<Verdict> for Feasibility {
    fn from(v: Verdict) -> Self {
        match v {
            Clear => Self::Possible,
            Block => Self::Impossible,
            Hold => Self::Unresolved,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Load {
    pub physical_id: String,
    pub aliases: Vec<usize>,
    pub usable: Option<u64>,
    /// Peak of the known distinct active demands, after verified releases.
    pub peak: u64,
    pub peak_at: Option<u32>,
    /// Original positions of the first reports of the contributing subjects.
    pub contributors: Vec<usize>,
    pub within_capacity: Check,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub positions: Vec<Position>,
    pub rejected: Vec<usize>,
    pub outside_window: Vec<usize>,
    pub unresolved: Vec<usize>,
    pub loads: Vec<Load>,
    pub delivery: Check,
    pub capacity: Check,
    pub feasibility: Feasibility,
    pub reasons: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VectorWorld {
    pub implementation: String,
    pub evidence: usize,
    pub scheduled: Vec<Interval>,
    pub intervals: Vec<Interval>,
    pub retained: Vec<usize>,
    pub overlaps: Vec<[usize; 2]>,
    pub selections: Vec<Selection>,
    pub complete: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub universal: Option<Verdict>,
    pub feasibility: Feasibility,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Possibility {
    pub status: Feasibility,
    /// A single permitted choice that satisfies every admitted completion.
    pub witness: Option<Vec<Position>>,
    pub frontier: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    pub source_count: usize,
    pub distinct_demands: usize,
    pub distinct_physical_supplies: usize,
    pub aggregate_complete: bool,
    pub selection_count: usize,
    pub selection_checks: usize,
    pub worlds: usize,
    pub historical_worlds: usize,
    pub selectors_complete: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VectorReview {
    pub objective: Objective,
    pub dimension: String,
    pub sources: Vec<Source>,
    pub demands: Vec<Membership>,
    pub supply: Vec<SupplyEvidence>,
    pub review_generation: u64,
    pub acceptance_generation: u64,
    pub implementations: Vec<Implementation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub installed: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guarantee: Vec<String>,
    pub worlds: Vec<VectorWorld>,
    pub coverage: Coverage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub possibility: Option<Possibility>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allocations: Vec<AllocationProof>,
    pub quantification: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllocationProof {
    pub source: usize,
    pub entitlement: Option<Entitlement>,
    pub promised_peak: Option<u64>,
    pub peak_at: Option<u32>,
    pub usable_floor: Option<u64>,
    pub contributors: Vec<usize>,
    pub reasons: Vec<String>,
}

fn distinct_ids(ids: &[String]) -> bool {
    ids.iter().all(|id| crate::valid_id(id))
        && ids.iter().collect::<BTreeSet<_>>().len() == ids.len()
}

fn validate_servers(servers: &[Supply]) -> Result<()> {
    ensure!(
        (1..=MAX_ALIASES).contains(&servers.len()),
        "invalid server count"
    );
    for s in servers {
        ensure!(
            crate::valid_id(&s.physical_id)
                && s.reserve <= s.capacity
                && s.eligible.start < s.eligible.end,
            "invalid physical supply"
        );
    }
    Ok(())
}

fn validate(i: &Input, scope: &Scope) -> Result<()> {
    ensure!(
        i.selector == Selector::Declared,
        "scope requires a declared selector"
    );
    ensure!(
        (1..=MAX_REPORTS).contains(&i.requests.len()),
        "invalid request count"
    );
    ensure!(
        scope.source_ids.len() == i.requests.len() && distinct_ids(&scope.source_ids),
        "invalid report identities"
    );
    ensure!(
        crate::valid_id(&scope.authority),
        "invalid capacity authority"
    );
    for r in &i.requests {
        r.validate()?;
        ensure!(
            crate::valid_id(&r.tenant) && crate::valid_id(&r.id),
            "invalid demand identity"
        );
    }
    validate_servers(&i.servers)?;
    ensure!(
        scope.alternatives.len() <= MAX_ALTERNATIVES,
        "supply observation limit"
    );
    for observation in scope.alternatives.iter().chain(scope.before.iter()) {
        ensure!(
            crate::valid_id(&observation.authority),
            "invalid capacity authority"
        );
        validate_servers(&observation.servers)?;
    }
    ensure!(
        (1..=MAX_SELECTORS).contains(&scope.implementations.len()),
        "invalid selector count"
    );
    let mut ids = BTreeSet::new();
    for s in &scope.implementations {
        ensure!(
            crate::valid_id(&s.id) && ids.insert(&s.id),
            "invalid selector identity"
        );
        ensure!(s.permitted.len() <= MAX_SELECTIONS, "selector choice limit");
        let mut seen = BTreeSet::new();
        for vector in &s.permitted {
            ensure!(
                vector.len() == i.requests.len() && seen.insert(vector),
                "invalid ordered selection"
            );
            for position in vector {
                if let Position::Server(alias) = position {
                    ensure!(*alias < i.servers.len(), "unknown server alias");
                }
            }
        }
    }
    ensure!(
        distinct_ids(&scope.installed) && distinct_ids(&scope.guarantee),
        "invalid selector roles"
    );
    let roles: BTreeSet<_> = scope.installed.iter().chain(&scope.guarantee).collect();
    match scope.objective {
        Objective::Compliance => ensure!(
            !scope.installed.is_empty() && roles == ids,
            "unbound selector roles"
        ),
        Objective::Existence => ensure!(
            roles.is_empty() && ids.len() == 1 && scope.before.is_none(),
            "possibility needs one eligibility set without installation claims"
        ),
    }
    Ok(())
}

fn classify(i: &Input, scope: &Scope, s: &Snapshot, before: bool) -> SupplyUse {
    if s.authority != scope.authority {
        SupplyUse::WrongAuthority
    } else if s.at > scope.at || (before && s.at == scope.at) {
        SupplyUse::OutsideCut
    } else if !s
        .servers
        .iter()
        .map(|s| &s.physical_id)
        .eq(i.servers.iter().map(|s| &s.physical_id))
    {
        SupplyUse::ChangedIdentity
    } else if before && s.generation < i.generation {
        SupplyUse::Historical
    } else if before
        || s.generation != i.generation
        || i.generation != i.review_generation
        || i.generation != i.acceptance_generation
    {
        SupplyUse::StaleGeneration
    } else {
        SupplyUse::Admitted
    }
}

fn evidence(i: &Input, scope: &Scope) -> Vec<SupplyEvidence> {
    let baseline = Snapshot {
        authority: scope.authority.clone(),
        generation: i.generation,
        at: scope.at,
        servers: i.servers.clone(),
    };
    let mut result = vec![SupplyEvidence {
        status: classify(i, scope, &baseline, false),
        snapshot: baseline,
    }];
    result.extend(scope.alternatives.iter().map(|s| SupplyEvidence {
        status: classify(i, scope, s, false),
        snapshot: s.clone(),
    }));
    if let Some(s) = &scope.before {
        result.push(SupplyEvidence {
            status: classify(i, scope, s, true),
            snapshot: s.clone(),
        });
    }
    result
}

pub(super) fn evaluate_declared(i: &Input) -> Result<Report> {
    if !i.aggregate_authorized {
        let receipt = limited(i)?;
        return Ok(Report {
            current: Hold,
            existence: Hold,
            robust: Hold,
            worlds: vec![],
            review: None,
            individual: vec![receipt],
            reasons: vec!["aggregate_unauthorized".into()],
            limitations: vec!["The receipt concerns only the routed allocation.".into()],
            next_steps: vec!["Request an authorized joint review.".into()],
        });
    }
    let scope = i.scope.as_ref().context("missing selector scope")?;
    validate(i, scope)?;
    let demands = solver::demands(i);
    let supply = evidence(i, scope);
    let worlds = solver::enumerate(i, scope, &demands, &supply)?;
    let historical = |w: &VectorWorld| supply[w.evidence].status == SupplyUse::Historical;
    let current_worlds = || worlds.iter().filter(|w| !historical(w));
    let mut reasons = BTreeSet::new();
    if demands.len() != i.requests.len() {
        reasons.insert("duplicate_observation".into());
    }
    if demands.iter().any(|d| !d.consistent) {
        reasons.insert("conflicting_demand_evidence".into());
    }
    for imp in &scope.implementations {
        if !imp.complete {
            reasons.insert("selector_incomplete".into());
        }
        if imp.permitted.is_empty() {
            reasons.insert("empty_selection_domain".into());
        }
    }
    for world in current_worlds() {
        reasons.extend(
            world
                .selections
                .iter()
                .flat_map(|s| s.reasons.iter().cloned()),
        );
    }

    let coverage = Coverage {
        source_count: i.requests.len(),
        distinct_demands: demands.len(),
        distinct_physical_supplies: i
            .servers
            .iter()
            .map(|s| &s.physical_id)
            .collect::<BTreeSet<_>>()
            .len(),
        aggregate_complete: i.aggregate_complete,
        selection_count: scope
            .implementations
            .iter()
            .map(|s| s.permitted.len())
            .sum(),
        selection_checks: worlds.iter().map(|w| w.selections.len()).sum(),
        worlds: current_worlds().count(),
        historical_worlds: worlds.iter().filter(|w| historical(w)).count(),
        selectors_complete: scope.implementations.iter().all(|s| s.complete),
    };
    let mut report = Report {
        current: Hold, existence: Hold, robust: Hold, worlds: vec![], individual: vec![],
        review: None, reasons: vec![],
        limitations: vec![
            "Only declared synthetic slot demands and selector vectors are evaluated. No queue, retry, substitution or actual reservation.".into(),
            "Delivery checks selector admission. Capacity also has to fit. Execution is unobserved.".into(),
            "Positions are zero-based. Half-open intervals vary independently per distinct demand. An unverified release spans the immediate and latest competing starts.".into(),
            "Each supply alternative is a joint observation under one authority. Historical comparisons never enter the present assessment.".into(),
        ],
        next_steps: vec![],
    };
    let mut allocations = vec![];
    let mut possibility = None;
    let quantification;
    if scope.objective == Objective::Existence {
        let answer = solver::possibility(&scope.implementations[0], &worlds);
        report.next_steps.push(match answer.status {
            Feasibility::Possible => "Use the witness to inspect feasibility. It makes no deployment claim.",
            Feasibility::Impossible => "Inspect the obstruction for each permitted vector, then revise the eligibility set or the inputs.",
            Feasibility::Unresolved => "Resolve the recorded frontier and repeat the search.",
        }.into());
        quantification = "One whole eligible vector must work under every admitted supply and timing completion. Per-world possibilities may use different choices.";
        possibility = Some(answer);
    } else {
        let installed = || current_worlds().filter(|w| scope.installed.contains(&w.implementation));
        report.current = Verdict::across(installed().filter_map(|w| w.universal));
        report.existence = Verdict::across(installed().map(|w| w.feasibility.into()));
        // A single adverse release or selection defeats the guarantee for
        // that supply. Compare the resulting guarantees across observations
        // of the current ledger. Do not treat stale evidence as a scenario.
        let mut guarantees = std::collections::BTreeMap::<usize, Vec<Verdict>>::new();
        for w in current_worlds().filter(|w| scope.guarantee.contains(&w.implementation)) {
            guarantees
                .entry(w.evidence)
                .or_default()
                .push(w.universal.unwrap_or(Hold));
        }
        report.robust = Verdict::across(guarantees.into_values().map(Verdict::all));
        if installed().any(|w| w.universal == Some(Clear))
            && installed().any(|w| w.universal == Some(Block))
        {
            reasons.insert("mixed_current_worlds".into());
        }
        for n in 0..i.requests.len() {
            let (receipt, proof) = grants::adjudicate(i, scope, n);
            reasons.extend(proof.reasons.iter().cloned());
            allocations.push(proof);
            report.individual.push(receipt);
        }
        quantification = "Current compliance compares all possible installations and timings. A guarantee requires every named selector, selection, timing and release to work for each supply observation. Compare these conclusions across possible current supplies. Allocation feasibility is existential per world.";
        report.next_steps.push(match report.current {
            Clear => "Revalidate the observed generation and selector before relying on the scenario.",
            Block => "Inspect each failing selection and its physical supply before changing the scenario.",
            Hold => "Resolve selector coverage, supply generation, timing or contradictory evidence and replay.",
        }.into());
    }
    let sources = i
        .requests
        .iter()
        .zip(&scope.source_ids)
        .map(|(r, id)| Source {
            report_id: id.clone(),
            tenant: r.tenant.clone(),
            request_id: r.id.clone(),
            amount: r.amount,
            interval: r.interval,
            alternate_interval: r.alternate_interval,
            release_verified: r.release_verified,
            allocation: r.allocation.clone(),
        })
        .collect();
    report.reasons = reasons.into_iter().collect();
    report.review = Some(VectorReview {
        objective: scope.objective,
        dimension: "concurrent_slots".into(),
        sources,
        demands,
        supply,
        review_generation: i.review_generation,
        acceptance_generation: i.acceptance_generation,
        implementations: scope.implementations.clone(),
        installed: scope.installed.clone(),
        guarantee: scope.guarantee.clone(),
        worlds,
        coverage,
        possibility,
        allocations,
        quantification: quantification.into(),
    });
    Ok(report)
}
