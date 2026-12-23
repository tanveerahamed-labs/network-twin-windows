use super::*;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Path {
    pub id: String,
    /// All physical prerequisites of this alternative, including shared services.
    pub resources: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Obligation {
    pub id: String,
    pub tenant: String,
    pub owner: Option<String>,
    pub mandatory: bool,
    pub survive_one_failure: bool,
    pub path_census: Census,
    pub paths: Vec<Path>,
    pub reservations: Vec<String>,
}

impl Obligation {
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            valid_id(&self.id) && valid_id(&self.tenant),
            "invalid obligation identity"
        );
        validate_owner(&self.owner)?;
        identifiers(&self.reservations, 64)?;
        for path in unique(&self.paths, 16, |p| p.id.as_str())?.values() {
            ensure!(
                valid_id(&path.id) && !path.resources.is_empty(),
                "invalid or empty dependency path"
            );
            identifiers(&path.resources, 16)?;
        }
        Ok(())
    }
}

/// The resource and all consumers are assessed as supplied. This review never
/// interprets an alternate path or an owner's name as permission to release.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Retirement {
    pub resource: String,
    pub generation: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Fault {
    Physical(String),
    Shared(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathProof {
    pub path: String,
    pub failures: Vec<Fault>,
    pub incomplete_resources: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObligationProof {
    pub obligation: String,
    pub tenant: String,
    pub owner: Option<String>,
    pub mandatory: bool,
    pub survive_one_failure: bool,
    pub path_census: Census,
    pub paths: Vec<PathProof>,
    pub single_points_of_failure: Vec<Fault>,
    /// Single-fault independence of the path set at the review time. None
    /// means no such assurance was requested. Capacity is assessed separately.
    #[serde(default)]
    pub ha_decision: Option<Verdict>,
    pub expected_reservations: Vec<String>,
    pub missing: Vec<String>,
    pub unexpected: Vec<String>,
    pub blocked: Vec<String>,
    pub unverified: Vec<String>,
    pub decision: Verdict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceProof {
    pub resource: String,
    pub owner: Option<String>,
    pub consumer_census: Census,
    pub forward: Vec<String>,
    pub reverse: Vec<String>,
    pub missing_forward: Vec<String>,
    pub missing_reverse: Vec<String>,
    pub unresolved_owners: Vec<String>,
    /// Ended at or before the review tick. The reason for ending is unspecified.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ended_reservations: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unverified_reservations: Vec<String>,
    pub decision: Verdict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetirementProof {
    pub request: Retirement,
    pub current_generation: Option<u32>,
    pub surviving_mandatory: Vec<String>,
    pub other_consumers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ended_reservations: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unverified_reservations: Vec<String>,
    pub complete: bool,
    pub decision: Verdict,
}

// A reservation can identify a consumer only when the current physical
// binding and the obligation's own tenant and reservation list agree.
// Capacity uncertainty does not undo an independently confirmed binding.
fn confirms_consumer(proof: &ReservationProof) -> bool {
    !proof.issues.iter().any(|issue| {
        matches!(
            issue,
            BindingIssue::MissingResource
                | BindingIssue::StaleGeneration
                | BindingIssue::AmbiguousAlias
                | BindingIssue::MissingObligation
                | BindingIssue::UnconfirmedBinding
                | BindingIssue::TenantMismatch
        )
    })
}

pub(super) fn review(
    input: &Input,
    ledger: &capacity::Ledger<'_>,
    reservations: &[ReservationProof],
    findings: &mut Vec<Finding>,
) -> Result<(
    Vec<ObligationProof>,
    Vec<ReferenceProof>,
    Vec<RetirementProof>,
)> {
    let mut obligations = Vec::new();
    let mut forward: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for o in ledger.obligations.values() {
        for id in o.paths.iter().flat_map(|p| &p.resources) {
            forward.entry(id).or_default().insert(o.id.clone());
        }
        obligations.push(assess(o, input.as_of, ledger, reservations, findings));
    }
    // Reuse the authority binding established by the capacity review. A stale
    // or unbound claim keeps retirement open without proving a current user.
    // Direct paths and the current reverse inventory remain independent facts.
    let mut pending: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut ended: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for proof in reservations {
        let r = &proof.reservation;
        if r.window.end <= input.as_of {
            ended.entry(&r.resource).or_default().push(r.id.clone());
            continue;
        }
        // Retirement can strand both live and scheduled commitments. Only
        // the remaining interval is relevant here, unlike capacity history.
        let remaining = Window {
            start: r.window.start.max(input.as_of),
            end: r.window.end,
        };
        let covered = ledger
            .resources
            .get(r.resource.as_str())
            .is_some_and(|s| s.window.intersection(remaining) == Some(remaining));
        if !covered || !confirms_consumer(proof) {
            pending.entry(&r.resource).or_default().insert(r.id.clone());
        } else {
            forward
                .entry(&r.resource)
                .or_default()
                .insert(r.obligation.clone());
        }
    }
    let empty = BTreeSet::new();
    let mut references = BTreeMap::new();
    for (&id, &resource) in &ledger.resources {
        let consumers = forward.get(id).unwrap_or(&empty);
        let unverified = pending.get(id).unwrap_or(&empty);
        let reverse = identifiers(&resource.consumers, 64)?;
        let missing_forward: Vec<_> = reverse.difference(consumers).cloned().collect();
        let missing_reverse: Vec<_> = consumers.difference(&reverse).cloned().collect();
        let unresolved_owners: Vec<_> = consumers
            .union(&reverse)
            .filter(|c| {
                ledger
                    .obligations
                    .get(c.as_str())
                    .is_none_or(|o| o.owner.is_none())
            })
            .cloned()
            .collect();
        let current = resource.window.contains(input.as_of);
        let complete = current
            && resource.owner.is_some()
            && resource.consumer_census == Census::Closed
            && unverified.is_empty()
            && unresolved_owners.is_empty()
            && missing_forward.is_empty()
            && missing_reverse.is_empty();
        let (decision, reason, next) = if !current {
            (
                Verdict::Hold,
                "The resource inventory does not cover the review time.",
                "Obtain current resource and consumer evidence.",
            )
        } else if complete {
            (
                Verdict::Clear,
                "Forward dependencies and closed reverse references agree.",
                "Keep both sets with the resource revision.",
            )
        } else {
            (
                Verdict::Hold,
                "Consumer ownership, coverage or reference reconciliation remains open.",
                "Check both reference directions and all affected owners.",
            )
        };
        findings.push(finding(
            "references",
            id,
            decision,
            reason,
            consumers
                .union(&reverse)
                .chain(unverified)
                .cloned()
                .collect(),
            next,
        ));
        references.insert(
            id,
            ReferenceProof {
                resource: id.to_owned(),
                owner: resource.owner.clone(),
                consumer_census: resource.consumer_census,
                forward: consumers.iter().cloned().collect(),
                reverse: reverse.into_iter().collect(),
                missing_forward,
                missing_reverse,
                unresolved_owners,
                ended_reservations: ended.get(id).cloned().unwrap_or_default(),
                unverified_reservations: unverified.iter().cloned().collect(),
                decision,
            },
        );
    }

    let mut retirements = Vec::new();
    for (id, request) in unique(&input.retirements, 64, |r| r.resource.as_str())? {
        ensure!(valid_id(id), "invalid retirement identity");
        let resource = ledger.resources.get(id);
        let current_generation = resource.map(|r| r.generation);
        let unverified = pending.get(id).unwrap_or(&empty);
        let complete = current_generation == Some(request.generation)
            && resource.is_some_and(|r| r.reservation_census == Census::Closed)
            && references
                .get(id)
                .is_some_and(|r| r.decision == Verdict::Clear);
        let mut consumers = forward.get(id).cloned().unwrap_or_default();
        if let Some(r) = resource.filter(|r| r.window.contains(input.as_of)) {
            consumers.extend(r.consumers.iter().cloned());
        }
        let (surviving_mandatory, other_consumers): (Vec<_>, Vec<_>) =
            consumers.iter().cloned().partition(|c| {
                ledger
                    .obligations
                    .get(c.as_str())
                    .is_some_and(|o| o.mandatory)
            });
        let (decision, reason, next) = if !surviving_mandatory.is_empty() {
            (
                Verdict::Block,
                "A mandatory consumer still depends on the proposed retirement.",
                "Verify a reviewed replacement or withdrawal for every surviving consumer.",
            )
        } else if resource.is_some_and(|r| !r.window.contains(input.as_of)) {
            (
                Verdict::Hold,
                "The resource window does not cover the proposed retirement.",
                "Obtain current supply and consumer records for this generation.",
            )
        } else if !complete || !other_consumers.is_empty() {
            (
                Verdict::Hold,
                "The retirement lacks complete release evidence.",
                "Reconcile the generation, open references, owners and outstanding consumers.",
            )
        } else {
            (
                Verdict::Clear,
                "The current closed reference sets show no remaining consumers.",
                "Keep the review with the proposal.",
            )
        };
        findings.push(finding(
            "retirement",
            id,
            decision,
            reason,
            consumers
                .into_iter()
                .chain(unverified.iter().cloned())
                .collect(),
            next,
        ));
        retirements.push(RetirementProof {
            request: request.clone(),
            current_generation,
            surviving_mandatory,
            other_consumers,
            ended_reservations: ended.get(id).cloned().unwrap_or_default(),
            unverified_reservations: unverified.iter().cloned().collect(),
            complete,
            decision,
        });
    }
    Ok((obligations, references.into_values().collect(), retirements))
}

fn assess(
    o: &Obligation,
    as_of: u32,
    ledger: &capacity::Ledger<'_>,
    reservations: &[ReservationProof],
    findings: &mut Vec<Finding>,
) -> ObligationProof {
    let mut paths = Vec::new();
    let mut common: Option<BTreeSet<Fault>> = None;
    let mut gaps = BTreeSet::new();
    let mut outside_window = false;
    let mut declared = BTreeSet::new();
    let mut ordered: Vec<_> = o.paths.iter().collect();
    ordered.sort_by_key(|p| &p.id);
    ordered.dedup();
    for path in ordered {
        let mut failures = BTreeSet::new();
        let mut incomplete = BTreeSet::new();
        for id in &path.resources {
            declared.insert(id.as_str());
            if let Some(resource) = ledger.resources.get(id.as_str()) {
                // Every prerequisite must cover the same snapshot. Keep a gap
                // in the path denominator without inventing current faults from
                // another window, or discarding proven faults on other members.
                if !resource.window.contains(as_of) {
                    incomplete.insert(id.clone());
                    outside_window = true;
                    continue;
                }
                failures.insert(Fault::Physical(id.clone()));
                failures.extend(resource.domains.iter().cloned().map(Fault::Shared));
                if o.survive_one_failure && resource.domain_census == Census::Open {
                    incomplete.insert(id.clone());
                }
            } else {
                incomplete.insert(id.clone());
            }
        }
        gaps.extend(incomplete.iter().cloned());
        if let Some(previous) = &mut common {
            previous.retain(|fault| failures.contains(fault));
        } else {
            common = Some(failures.clone());
        }
        paths.push(PathProof {
            path: path.id.clone(),
            failures: failures.into_iter().collect(),
            incomplete_resources: incomplete.into_iter().collect(),
        });
    }
    let single_points_of_failure: Vec<_> = common.unwrap_or_default().into_iter().collect();
    // A fault observed on every known alternative is conclusive only for a
    // closed path census. Ordinary reachability never implies survivability.
    let ha_decision = if !o.survive_one_failure {
        None
    } else if o.path_census == Census::Open {
        Some(Verdict::Hold)
    } else if paths.is_empty() || !single_points_of_failure.is_empty() {
        Some(Verdict::Block)
    } else if !gaps.is_empty() {
        Some(Verdict::Hold)
    } else {
        Some(Verdict::Clear)
    };
    let expected: BTreeSet<_> = o.reservations.iter().cloned().collect();
    let mut seen = BTreeSet::new();
    let mut blocked = Vec::new();
    let mut unverified = Vec::new();
    for proof in reservations
        .iter()
        .filter(|p| p.reservation.obligation == o.id)
    {
        let reservation = &proof.reservation;
        seen.insert(reservation.id.clone());
        let confirmed = confirms_consumer(proof);
        if confirmed && proof.decision == Verdict::Block {
            blocked.push(reservation.id.clone());
        }
        if !confirmed
            || proof.decision == Verdict::Hold
            || (reservation.window.end > as_of && !declared.contains(reservation.resource.as_str()))
        {
            unverified.push(reservation.id.clone());
        }
    }
    let missing: Vec<_> = expected.difference(&seen).cloned().collect();
    let unexpected: Vec<_> = seen.difference(&expected).cloned().collect();
    let mut witnesses: Vec<_> = gaps
        .iter()
        .chain(&missing)
        .chain(&unexpected)
        .chain(&blocked)
        .chain(&unverified)
        .cloned()
        .collect();
    if o.survive_one_failure {
        witnesses.extend(single_points_of_failure.iter().map(|f| match f {
            Fault::Physical(id) | Fault::Shared(id) => id.clone(),
        }));
    }
    let (decision, reason, next) = if !blocked.is_empty() {
        (
            Verdict::Block,
            "A bound reservation fails a resource constraint.",
            "Inspect every failing reservation for this obligation.",
        )
    } else if o.path_census == Census::Closed && paths.is_empty() {
        (
            Verdict::Block,
            "The closed dependency inventory has no supporting path.",
            "Review the missing service path.",
        )
    } else if ha_decision == Some(Verdict::Block) {
        (
            Verdict::Block,
            "A single fault can remove every declared path.",
            "Check each shared physical resource and failure domain.",
        )
    } else if outside_window {
        (
            Verdict::Hold,
            "A dependency window does not cover the review time.",
            "Verify contemporaneous support for every incomplete path.",
        )
    } else if o.path_census == Census::Open
        || !gaps.is_empty()
        || o.owner.is_none()
        || !missing.is_empty()
        || !unexpected.is_empty()
        || !unverified.is_empty()
    {
        (
            Verdict::Hold,
            "The obligation has unresolved dependencies, ownership or capacity evidence.",
            "Complete its path and reservation inventory.",
        )
    } else {
        (
            Verdict::Clear,
            "The supplied bindings meet the stated dependency requirement.",
            "Preserve every declared path and reservation.",
        )
    };
    findings.push(finding(
        "obligation",
        &o.id,
        decision,
        reason,
        witnesses,
        next,
    ));
    ObligationProof {
        obligation: o.id.clone(),
        tenant: o.tenant.clone(),
        owner: o.owner.clone(),
        mandatory: o.mandatory,
        survive_one_failure: o.survive_one_failure,
        path_census: o.path_census,
        paths,
        single_points_of_failure,
        ha_decision,
        expected_reservations: expected.into_iter().collect(),
        missing,
        unexpected,
        blocked,
        unverified,
        decision,
    }
}
