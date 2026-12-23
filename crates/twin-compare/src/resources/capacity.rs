use super::*;

/// Directional rates are independent. No conversion between unlike units.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dimension {
    Watts,
    Ports,
    Connections,
    RequestsPerSecond,
    IngressMbps,
    EgressMbps,
    Licenses,
    TranslationEntries,
    BackendSlots,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    pub dimension: Dimension,
    pub total: u32,
    pub reserve: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Charge {
    pub dimension: Dimension,
    pub amount: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    /// The authority's physical incarnation key across all tenant aliases.
    pub id: String,
    pub generation: u32,
    pub owner: Option<String>,
    pub window: Window,
    pub limits: Vec<Limit>,
    pub reservation_census: Census,
    pub domains: Vec<String>,
    pub domain_census: Census,
    pub consumers: Vec<String>,
    pub consumer_census: Census,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reservation {
    pub id: String,
    pub tenant: String,
    pub alias: String,
    pub obligation: String,
    pub resource: String,
    pub generation: u32,
    pub window: Window,
    pub charges: Vec<Charge>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingIssue {
    MissingResource,
    StaleGeneration,
    StaleCompetition,
    AmbiguousAlias,
    OutsideWindow,
    UnknownDimension,
    OpenCensus,
    MissingObligation,
    UnconfirmedBinding,
    TenantMismatch,
    Overload,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReservationProof {
    pub reservation: Reservation,
    pub issues: Vec<BindingIssue>,
    pub decision: Verdict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapacitySlice {
    pub dimension: Dimension,
    pub window: Window,
    pub reservations: Vec<String>,
    pub available: u32,
    pub demand_lower: u64,
    pub deficit_lower: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapacityProof {
    pub resource: String,
    pub generation: u32,
    pub window: Window,
    pub limits: Vec<Limit>,
    pub reservation_census: Census,
    pub stale: Vec<String>,
    pub unsupported: Vec<String>,
    pub ineligible: Vec<String>,
    pub intervals: Vec<CapacitySlice>,
    pub decision: Verdict,
}

pub(super) struct Ledger<'a> {
    pub(super) resources: Index<'a, Resource>,
    pub(super) reservations: Index<'a, Reservation>,
    pub(super) obligations: Index<'a, Obligation>,
}

impl<'a> Ledger<'a> {
    pub(super) fn new(input: &'a Input) -> Result<Self> {
        let resources = unique(&input.resources, 64, |r| r.id.as_str())?;
        let reservations = unique(&input.reservations, 64, |r| r.id.as_str())?;
        let obligations = unique(&input.obligations, 64, |o| o.id.as_str())?;
        for resource in resources.values() {
            ensure!(valid_id(&resource.id), "invalid resource identity");
            validate_owner(&resource.owner)?;
            resource.window.validate()?;
            identifiers(&resource.domains, 16)?;
            identifiers(&resource.consumers, 64)?;
            for limit in unique(&resource.limits, 16, |l| l.dimension)?.values() {
                ensure!(limit.reserve <= limit.total, "reserve exceeds total supply");
            }
        }
        for r in reservations.values() {
            ensure!(
                [&r.id, &r.tenant, &r.alias, &r.obligation, &r.resource]
                    .iter()
                    .all(|s| valid_id(s)),
                "invalid reservation identity"
            );
            r.window.validate()?;
            ensure!(!r.charges.is_empty(), "a reservation must name its demand");
            for charge in unique(&r.charges, 16, |c| c.dimension)?.values() {
                ensure!(charge.amount > 0, "demand must be positive");
            }
        }
        for obligation in obligations.values() {
            obligation.validate()?;
        }
        Ok(Self {
            resources,
            reservations,
            obligations,
        })
    }

    pub(super) fn review(
        &self,
        findings: &mut Vec<Finding>,
    ) -> (Vec<CapacityProof>, Vec<ReservationProof>) {
        let mut issues = BTreeMap::new();
        let mut reservations = Vec::new();
        for (&id, r) in &self.reservations {
            let mut gaps = BTreeSet::new();
            if self.reservations.values().any(|other| {
                other.tenant == r.tenant
                    && other.alias == r.alias
                    && other.resource != r.resource
                    && r.window.intersection(other.window).is_some()
            }) {
                gaps.insert(BindingIssue::AmbiguousAlias);
            }
            if !self.resources.contains_key(r.resource.as_str()) {
                gaps.insert(BindingIssue::MissingResource);
            }
            if let Some(o) = self.obligations.get(r.obligation.as_str()) {
                if o.tenant != r.tenant {
                    gaps.insert(BindingIssue::TenantMismatch);
                }
                if !o.reservations.contains(&r.id) {
                    gaps.insert(BindingIssue::UnconfirmedBinding);
                }
            } else {
                gaps.insert(BindingIssue::MissingObligation);
            }
            issues.insert(id, gaps);
        }
        let capacity = self
            .resources
            .values()
            .map(|r| self.capacity(r, &mut issues, findings))
            .collect();
        for (&id, &r) in &self.reservations {
            let gaps = &issues[id];
            let (decision, reason, next) = if gaps.contains(&BindingIssue::Overload)
                || gaps.contains(&BindingIssue::OutsideWindow)
            {
                (
                    Verdict::Block,
                    "The reservation exceeds a time or capacity limit.",
                    "Review the failing interval and its competing reservations.",
                )
            } else if gaps.is_empty() {
                (
                    Verdict::Clear,
                    "The current reservation fits its supplied binding.",
                    "Keep the binding and its generation with the proposal.",
                )
            } else {
                (
                    Verdict::Hold,
                    "This reservation has incomplete or inconsistent evidence.",
                    "Reconcile the binding issues and current authority generation.",
                )
            };
            findings.push(finding(
                "reservation",
                id,
                decision,
                reason,
                vec![r.resource.clone(), r.obligation.clone()],
                next,
            ));
            let mut reservation = r.clone();
            reservation.charges.sort_by_key(|c| c.dimension);
            reservation.charges.dedup();
            reservations.push(ReservationProof {
                reservation,
                issues: gaps.iter().copied().collect(),
                decision,
            });
        }
        (capacity, reservations)
    }

    fn capacity(
        &self,
        resource: &Resource,
        issues: &mut BTreeMap<&'a str, BTreeSet<BindingIssue>>,
        findings: &mut Vec<Finding>,
    ) -> CapacityProof {
        let mut limits = resource.limits.clone();
        limits.sort_by_key(|l| l.dimension);
        limits.dedup();
        let mut rows = Vec::new();
        let mut unsupported = Vec::new();
        let mut stale = Vec::new();
        let mut ineligible = Vec::new();
        for (&id, &r) in &self.reservations {
            if r.resource != resource.id {
                continue;
            }
            let gaps = issues.entry(id).or_default();
            if resource.reservation_census == Census::Open {
                gaps.insert(BindingIssue::OpenCensus);
            }
            if r.generation != resource.generation {
                stale.push(r.id.clone());
                gaps.insert(BindingIssue::StaleGeneration);
                continue;
            }
            if r.charges
                .iter()
                .any(|c| !limits.iter().any(|l| l.dimension == c.dimension))
            {
                unsupported.push(r.id.clone());
                gaps.insert(BindingIssue::UnknownDimension);
            }
            let common = resource.window.intersection(r.window);
            if common != Some(r.window) {
                ineligible.push(r.id.clone());
                gaps.insert(BindingIssue::OutsideWindow);
            }
            if let Some(window) = common {
                rows.push((id, r, window));
            }
        }
        // Stale demand cannot prove an overload. It can still make a competing
        // reservation uncertain, scoped to a shared dimension and interval.
        for &(id, current, window) in &rows {
            if stale.iter().any(|old| {
                let other = self.reservations[old.as_str()];
                window.intersection(other.window).is_some()
                    && current
                        .charges
                        .iter()
                        .any(|a| other.charges.iter().any(|b| a.dimension == b.dimension))
            }) {
                issues
                    .entry(id)
                    .or_default()
                    .insert(BindingIssue::StaleCompetition);
            }
        }
        let mut intervals = Vec::new();
        let mut witnesses = Vec::new();
        for limit in &limits {
            let demand: Vec<_> = rows
                .iter()
                .filter_map(|&(id, r, w)| {
                    r.charges
                        .iter()
                        .find(|c| c.dimension == limit.dimension)
                        .map(|c| (id, c.amount, w))
                })
                .collect();
            let boundaries: BTreeSet<_> = demand
                .iter()
                .flat_map(|(_, _, w)| [w.start, w.end])
                .collect();
            let available = limit.total - limit.reserve;
            // The active set is constant between successive half-open endpoints.
            for (&start, &end) in boundaries.iter().zip(boundaries.iter().skip(1)) {
                let mut active = Vec::new();
                let mut demand_lower = 0u64;
                for &(id, amount, w) in &demand {
                    if w.contains(start) {
                        active.push(id);
                        demand_lower += u64::from(amount); // at most 64 independent u32 charges
                    }
                }
                if active.is_empty() {
                    continue;
                }
                let deficit_lower = demand_lower.saturating_sub(u64::from(available));
                if deficit_lower > 0 {
                    for &id in &active {
                        issues.entry(id).or_default().insert(BindingIssue::Overload);
                        witnesses.push(id.to_owned());
                    }
                }
                intervals.push(CapacitySlice {
                    dimension: limit.dimension,
                    window: Window { start, end },
                    reservations: active.into_iter().map(String::from).collect(),
                    available,
                    demand_lower,
                    deficit_lower,
                });
            }
        }
        let (decision, reason, next) = if !witnesses.is_empty() || !ineligible.is_empty() {
            (
                Verdict::Block,
                "Joint reservations exceed usable supply or its eligible period.",
                "Inspect the affected dimensions, intervals and reservations.",
            )
        } else if !stale.is_empty()
            || !unsupported.is_empty()
            || resource.reservation_census == Census::Open
        {
            (
                Verdict::Hold,
                "Current supply or competing demand is incompletely covered.",
                "Obtain the current physical limits and full reservation census.",
            )
        } else {
            (
                Verdict::Clear,
                "Fixed concurrent reservations fit each supplied physical limit.",
                "Keep the joint intervals for revalidation.",
            )
        };
        witnesses.extend(stale.iter().chain(&unsupported).chain(&ineligible).cloned());
        findings.push(finding(
            "capacity",
            &resource.id,
            decision,
            reason,
            witnesses,
            next,
        ));
        CapacityProof {
            resource: resource.id.clone(),
            generation: resource.generation,
            window: resource.window,
            limits,
            reservation_census: resource.reservation_census,
            stale,
            unsupported,
            ineligible,
            intervals,
            decision,
        }
    }
}
