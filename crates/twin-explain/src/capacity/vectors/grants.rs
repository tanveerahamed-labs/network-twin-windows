//! This authority boundary can withdraw an internally inconsistent grant.
//! Only the subject's receipt crosses it. The authority uses attested totals,
//! not another tenant's requested load, delivery, selector or assessment.
use super::*;
use std::collections::BTreeMap;

fn attested<'a>(input: &Input, r: &'a Request) -> Option<&'a Entitlement> {
    verified_limit(
        r,
        input.generation,
        input.review_generation,
        input.acceptance_generation,
    )?;
    r.entitlement.as_ref()
}

pub(super) fn adjudicate(i: &Input, scope: &Scope, source: usize) -> (Receipt, AllocationProof) {
    let own = &i.requests[source];
    let mut proof = AllocationProof {
        source,
        entitlement: own.entitlement.clone(),
        promised_peak: None,
        peak_at: None,
        usable_floor: None,
        contributors: vec![],
        reasons: vec![],
    };
    let mut authorized = None;
    for claim in i.requests.iter().filter_map(|r| same_claim(own, r)) {
        if claim.amount != own.amount || claim.release_verified != own.release_verified {
            proof.reasons.push("conflicting_individual_evidence".into());
            return (neutral(), proof);
        }
        if let Some(e) = attested(i, claim) {
            if authorized.is_some_and(|prev| prev != e) {
                proof.reasons.push("conflicting_individual_evidence".into());
                return (neutral(), proof);
            }
            authorized = Some(e);
        }
    }
    let Some(grant) = authorized else {
        proof.reasons.push("allocation_unverified".into());
        return (neutral(), proof);
    };
    proof.entitlement = Some(grant.clone());
    let Some((peak, at, contributors)) = simultaneous_grants(i, grant) else {
        proof.reasons.push("conflicting_guarantees".into());
        return (neutral(), proof);
    };
    proof.promised_peak = Some(peak);
    proof.peak_at = at;
    proof.contributors = contributors;
    // Recompute the authority's veto before projection. Merely hiding the
    // joint view must never restore a grant that conflicts with its supply.
    let alternatives = scope
        .alternatives
        .iter()
        .filter(|s| classify(i, scope, s, false) == SupplyUse::Admitted)
        .map(|s| s.servers.as_slice());
    for observed in std::iter::once(i.servers.as_slice()).chain(alternatives) {
        let mut records = observed
            .iter()
            .filter(|s| s.physical_id == grant.physical_id);
        let Some(server) = records.next() else {
            proof.reasons.push("unverified_allocation_supply".into());
            return (neutral(), proof);
        };
        if records.any(|s| s != server) || !server.eligible.covers(grant.interval) {
            proof
                .reasons
                .push("allocation_conflicts_with_supply".into());
            return (neutral(), proof);
        }
        let Some(usable) = server.capacity.checked_sub(server.reserve) else {
            proof
                .reasons
                .push("allocation_conflicts_with_supply".into());
            return (neutral(), proof);
        };
        let usable = u64::from(usable);
        proof.usable_floor = Some(proof.usable_floor.map_or(usable, |old| old.min(usable)));
    }
    if proof.usable_floor.is_none_or(|usable| peak > usable) {
        proof
            .reasons
            .push("allocation_conflicts_with_supply".into());
        return (neutral(), proof);
    }
    let mut bound = own.clone();
    bound.entitlement = Some(grant.clone());
    let (receipt, _) = individual(
        &bound,
        None,
        i.generation,
        i.review_generation,
        i.acceptance_generation,
    );
    (receipt, proof)
}

/// One attested guarantee per subject and physical supply. The authority
/// accounts for each simultaneous guarantee throughout its own window, even
/// when the consumer asks to evaluate a different allocation or uses no slots.
pub(in crate::capacity) fn simultaneous_grants(
    i: &Input,
    grant: &Entitlement,
) -> Option<(u64, Option<u32>, Vec<usize>)> {
    let mut seen = BTreeMap::<_, Vec<&Entitlement>>::new();
    let mut promises = vec![];
    for (n, r) in i.requests.iter().enumerate() {
        let Some(e) = attested_grant(r, grant.generation) else {
            continue;
        };
        if e.physical_id != grant.physical_id {
            continue;
        }
        let intersect = Interval {
            start: grant.interval.start.max(e.interval.start),
            end: grant.interval.end.min(e.interval.end),
        };
        if intersect.start >= intersect.end {
            continue;
        }
        let periods = seen.entry((&e.tenant, &e.request_id)).or_default();
        if periods.contains(&e) {
            continue;
        }
        // Two grants may each overlap the reviewed window without ever
        // applying simultaneously to the same subject.
        if periods.iter().any(|prior| {
            prior.interval.start < e.interval.end && e.interval.start < prior.interval.end
        }) {
            return None;
        }
        periods.push(e);
        promises.push((n, intersect, e.amount));
    }
    Some(solver::peak(&promises))
}

pub(in crate::capacity) fn limited(i: &Input) -> Result<Receipt> {
    let own = i.requests.first().context("missing request")?;
    own.validate()?;
    let scope = i.scope.as_ref().context("missing selector scope")?;
    ensure!(
        crate::valid_id(&scope.authority)
            && crate::valid_id(&own.tenant)
            && crate::valid_id(&own.id)
            && crate::valid_id(&own.allocation)
            && scope
                .source_ids
                .first()
                .is_some_and(|id| crate::valid_id(id)),
        "invalid allocation identity"
    );
    ensure!(
        i.selector == Selector::Declared,
        "scope requires a declared selector"
    );
    ensure!(
        scope.objective == Objective::Compliance,
        "no allocation review was requested"
    );
    Ok(adjudicate(i, scope, 0).0)
}
