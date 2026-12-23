use super::*;
use capacity::{Objective, Position, Selector, SupplyUse};
use flow::Subject::{self, A, B, Guest, X};
use std::{collections::BTreeSet, io};

// Limit the complete public input before either engine clones facts. Count
// serialized bytes without allocating a second copy of the incoming document.
struct Remaining(usize);
impl io::Write for Remaining {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or_else(|| io::Error::other("cohort input limit"))?;
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn validate(input: &Input) -> Result<Vec<(Subject, String)>> {
    serde_json::to_writer(Remaining(128 * 1024), input)?;
    let slots = &input.capacity;
    let scope = slots.scope.as_ref().context("declare the joint selector")?;
    ensure!(
        slots.selector == Selector::Declared && scope.objective == Objective::Compliance,
        "joint service requires declared compliance selectors"
    );
    ensure!(
        (1..=capacity::MAX_ALIASES).contains(&slots.servers.len())
            && input.bindings.len() == slots.servers.len()
            && (1..=capacity::MAX_REPORTS).contains(&slots.requests.len())
            && (1..=capacity::MAX_SELECTORS).contains(&scope.implementations.len())
            && scope.installed.len() <= scope.implementations.len()
            && scope.guarantee.len() <= scope.implementations.len(),
        "cohort population or binding limit"
    );
    let card = &input.network.card;
    let mut by_member = BTreeMap::new();
    let mut aliases = Vec::with_capacity(slots.servers.len());
    for (binding, server) in input.bindings.iter().zip(&slots.servers) {
        ensure!(
            binding.physical_id == server.physical_id,
            "physical binding changed"
        );
        let subject = if binding.member == card.a.member {
            A
        } else if binding.member == card.b.member {
            B
        } else {
            anyhow::bail!("unbound network incarnation");
        };
        ensure!(
            by_member
                .insert(subject, &binding.physical_id)
                .is_none_or(|prior| prior == &binding.physical_id),
            "a member cannot acquire extra supply through an alias"
        );
        aliases.push((subject, binding.member.clone()));
    }
    // Two reports for a single reservation may use different aliases for
    // exactly the same member and pool. They cannot dispatch it twice.
    let mut seen = BTreeMap::new();
    let mut repeats = vec![];
    for (n, r) in slots.requests.iter().enumerate() {
        if let Some(prior) = seen.insert((&r.tenant, &r.id), n) {
            repeats.push((prior, n));
        }
    }
    for imp in &scope.implementations {
        ensure!(
            imp.permitted.len() <= capacity::MAX_SELECTIONS,
            "selector choice limit"
        );
        for positions in &imp.permitted {
            ensure!(
                positions.len() == slots.requests.len(),
                "missing selector component"
            );
            let target = |n: usize| match positions[n] {
                Position::Reject => Ok(None),
                Position::Server(alias) => input
                    .bindings
                    .get(alias)
                    .map(Some)
                    .context("unknown server alias"),
            };
            for &(a, b) in &repeats {
                ensure!(
                    target(a)? == target(b)?,
                    "one request has incompatible dispatches"
                );
            }
        }
    }
    Ok(aliases)
}

pub(super) fn summarize(network: &flow::Report) -> Vec<NetworkWorld> {
    network
        .worlds
        .iter()
        .map(|world| {
            let trace = |s| world.traces.iter().find(|t| t.subject == s);
            let mandatory = [Guest, X].map(|s| trace(s).map_or(Hold, |t| t.result));
            let named = network.card.requirements.iter().map(|r| {
                trace(r.subject)
                    .and_then(|t| t.attribution.iter().find(|a| &a.requirement == r))
                    .map_or(Hold, |a| a.verdict)
            });
            NetworkWorld {
                choices: world.choices.clone(),
                controls: Verdict::all(mandatory.into_iter().chain(named)),
                all_branches: world.result,
                traces: world
                    .traces
                    .iter()
                    .map(|t| Trace {
                        subject: t.subject,
                        verdict: t.result,
                        packet: t.packet,
                        kind: t.kind,
                        terminal: t.terminal.clone(),
                        reason: t.reason.clone(),
                        boundary: t.boundary.clone(),
                        attributions: t.attribution.clone(),
                    })
                    .collect(),
            }
        })
        .collect()
}

pub(super) struct Work {
    pub flow_world: usize,
    pub ledger_world: usize,
    pub installed: bool,
    pub guaranteed: bool,
    pub first_row: usize,
}
pub(super) struct Plan {
    pub groups: Vec<Work>,
    pub rows: Vec<(usize, usize)>,
}

/// A linked observation binds the actual policy choices to a complete
/// supply snapshot. The relation cannot silently drop a marginal world.
/// An owner guarantee is evaluated in every observation, independently
/// of which selector may actually be installed in that observation.
fn links<'a>(
    pairs: &'a [Pair],
    network: &flow::Report,
    ledger: &capacity::VectorReview,
) -> Result<BTreeMap<(usize, usize), &'a [String]>> {
    ensure!(
        (1..=MAX_GROUPS).contains(&pairs.len()),
        "joint observation limit"
    );
    let mut relation = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut seen_network = BTreeSet::new();
    let mut seen_supply = BTreeSet::new();
    for p in pairs {
        let n = network
            .worlds
            .iter()
            .position(|w| w.choices == p.choices)
            .context("missing or incomplete network choice assignment")?;
        ensure!(
            ledger
                .supply
                .get(p.evidence)
                .is_some_and(|s| s.status == SupplyUse::Admitted),
            "link needs an admitted supply observation"
        );
        ensure!(
            !p.installed.is_empty()
                && p.installed.len() <= ledger.installed.len()
                && p.installed.iter().all(|id| ledger.installed.contains(id))
                && p.installed.iter().collect::<BTreeSet<_>>().len() == p.installed.len(),
            "invalid linked installation"
        );
        ensure!(
            relation
                .insert((n, p.evidence), p.installed.as_slice())
                .is_none(),
            "repeated joint observation"
        );
        seen.extend(p.installed.iter());
        seen_network.insert(n);
        seen_supply.insert(p.evidence);
    }
    ensure!(
        seen.len() == ledger.installed.len()
            && seen_network.len() == network.worlds.len()
            && seen_supply.len()
                == ledger
                    .supply
                    .iter()
                    .filter(|s| s.status == SupplyUse::Admitted)
                    .count(),
        "joint relation omitted a network, supply or installation alternative"
    );
    Ok(relation)
}

pub(super) fn plan(
    input: &Input,
    network: &flow::Report,
    ledger: &capacity::VectorReview,
) -> Result<Plan> {
    let relation = match &input.pairing {
        Pairing::Independent {} => None,
        Pairing::Linked { pairs } => Some(links(pairs, network, ledger)?),
    };
    let mut plan = Plan {
        groups: vec![],
        rows: vec![],
    };
    for flow_world in 0..network.worlds.len() {
        for (ledger_world, world) in ledger.worlds.iter().enumerate() {
            let status = ledger.supply[world.evidence].status;
            // Keep an absent current ceiling as unknown, so independent
            // refusals and network failures remain provable. The engine
            // supplies no usable capacity for a stale primary generation.
            let missing_ceiling = world.evidence == 0 && status == SupplyUse::StaleGeneration;
            if status != SupplyUse::Admitted && !missing_ceiling {
                continue;
            }
            let installed = if let Some(map) = &relation {
                let Some(ids) = map.get(&(flow_world, world.evidence)) else {
                    continue;
                };
                ids.contains(&world.implementation)
            } else {
                ledger.installed.contains(&world.implementation)
            };
            let guaranteed = ledger.guarantee.contains(&world.implementation);
            if !installed && !guaranteed {
                continue;
            }
            let group = plan.groups.len();
            let first_row = plan.rows.len();
            let count = first_row
                .checked_add(world.selections.len())
                .context("row overflow")?;
            ensure!(
                group < MAX_GROUPS
                    && count <= MAX_ROWS
                    && count <= MAX_MEMBERS / ledger.sources.len(),
                "joint evaluation limit"
            );
            plan.groups.push(Work {
                flow_world,
                ledger_world,
                installed,
                guaranteed,
                first_row,
            });
            plan.rows
                .extend((0..world.selections.len()).map(|v| (group, v)));
        }
    }
    ensure!(!plan.groups.is_empty(), "no joint observations");
    Ok(plan)
}

pub(super) fn basis(
    input: &Input,
    network: flow::Report,
    ledger: capacity::VectorReview,
) -> Result<Basis> {
    let scope = input.capacity.scope.as_ref().context("unbound ledger")?;
    Ok(Basis {
        service_tenant: network.card.tenant,
        listener: network.card.listener_id,
        network_revision: network.revision,
        selector_definitions: ledger.implementations,
        at: network.at,
        cutoff: network.cutoff,
        authority: scope.authority.clone(),
        ledger_at: scope.at,
        dimension: ledger.dimension,
        review_generation: ledger.review_generation,
        acceptance_generation: ledger.acceptance_generation,
        aggregate_complete: ledger.coverage.aggregate_complete,
        bindings: input.bindings.clone(),
        pairing: input.pairing.clone(),
        installed: ledger.installed,
        guarantee: ledger.guarantee,
        sources: ledger.sources,
        supply: ledger.supply,
    })
}
