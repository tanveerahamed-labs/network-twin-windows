use super::*;

#[test]
fn compact_and_declared_views_cannot_resurrect_a_disputed_grant() -> Result<()> {
    for name in ["entitled", "aliased-pool"] {
        let mut i = example(name)?;
        for supply in &mut i.servers {
            supply.reserve = 1;
        }
        let prior = restricted(&i)?;
        assert_eq!(prior, neutral());
        assert_eq!(evaluate(&i)?.individual[0], prior);
        i.aggregate_authorized = false;
        // A continuing guaranteed allocation is independent of actual use.
        i.requests[1].amount = 1;
        i.requests[1].interval = Interval { start: 10, end: 20 };
        assert_eq!(restricted(&i)?, prior);
        assert_eq!(evaluate(&i)?.individual[0], prior);
        i.requests[1].entitlement.as_mut().unwrap().enforceable = false;
        assert_eq!(restricted(&i)?.result, Clear);
    }
    Ok(())
}

#[test]
fn incompatible_duplicate_admissions_do_not_substitute_for_a_proven_rejection() -> Result<()> {
    let mut i = example("repeated-report")?;
    *rows(&mut i) = vec![vec![A, B, B, Reject]];
    let r = evaluate(&i)?;
    assert_eq!(r.current, Hold);
    let v = r.review.unwrap();
    let row = &v.worlds[0].selections[0];
    assert_eq!(row.delivery, Check::Unknown);
    assert_eq!(row.loads[0].within_capacity, Check::Unknown);
    assert_eq!(row.unresolved, [0, 3]);
    rows(&mut i)[0][1] = Reject;
    assert_eq!(evaluate(&i)?.current, Block);
    rows(&mut i)[0] = vec![Reject, B, B, Reject];
    assert_eq!(evaluate(&i)?.current, Block);
    Ok(())
}

#[test]
fn typed_case_intake_digest_and_projection_use_the_same_declared_evidence() -> Result<()> {
    use crate::case::{self, Document, Evidence, Settings};
    use std::sync::atomic::AtomicBool;
    let cancel = AtomicBool::new(false);
    for name in [
        "possible-vector",
        "selector-guarantee",
        "aliased-pool",
        "supply-uncertain",
    ] {
        let i = example(name)?;
        let doc = Document {
            schema: case::SCHEMA.into(),
            evidence: Evidence::Capacity(Box::new(i.clone())),
        };
        let input = serde_json::to_vec(&doc)?;
        let admitted = crate::receive(&input, false)?;
        let normalized = Document::parse(&admitted.data)?;
        let output = case::evaluate(&normalized, Settings::default(), &cancel)?;
        assert!(
            output.complete
                && output.synthetic_only
                && !output.installation_observed
                && !output.change_authorized
        );
        assert_eq!(
            output.result_digest,
            Some(crate::fingerprint(&output.analysis)?)
        );
        let bytes = serde_json::to_vec(&output)?;
        assert_eq!(serde_json::from_slice::<case::Output>(&bytes)?, output);
        assert_eq!(output, case::evaluate(&doc, Settings::default(), &cancel)?);
        let case::Answer::Capacity(report) = output.analysis else {
            panic!("wrong response kind")
        };
        if report.possibility_only() {
            assert!(case::restricted(&doc).is_err());
        } else {
            assert_eq!(
                case::restricted(&doc)?,
                case::Limited::Allocation(report.individual[0].clone())
            );
        }
    }
    Ok(())
}

#[test]
fn one_and_many_aliases_work_at_both_sides_of_the_declared_bound() -> Result<()> {
    let mut i = example("coupled")?;
    i.requests.truncate(1);
    i.servers.truncate(1);
    scope(&mut i).source_ids.truncate(1);
    *rows(&mut i) = vec![vec![A]];
    assert_eq!(evaluate(&i)?.current, Clear);
    for j in 1..MAX_ALIASES {
        let mut next = i.servers[0].clone();
        next.physical_id = format!("extra-{j}");
        i.servers.push(next);
        rows(&mut i).push(vec![Server(j)]);
    }
    let v = review(&i);
    assert_eq!(v.coverage.distinct_physical_supplies, MAX_ALIASES);
    for choice in &v.worlds[0].selections {
        assert_eq!(choice.loads.iter().filter(|l| l.peak == 58).count(), 1);
    }
    i.servers.push(i.servers[0].clone());
    assert!(evaluate(&i).is_err());
    Ok(())
}

#[test]
fn review_guarantee_spans_all_releases_inside_each_supply_observation() -> Result<()> {
    let mut i = example("coupled")?;
    i.requests.truncate(2);
    i.servers.truncate(1);
    let s = scope(&mut i);
    s.source_ids.truncate(2);
    s.guarantee = s.installed.clone();
    *rows(&mut i) = vec![vec![A, A]];
    for (n, r) in i.requests.iter_mut().enumerate() {
        r.amount = 60;
        r.interval = Interval {
            start: n as u32,
            end: n as u32 + 1,
        };
    }
    let confirmed = evaluate(&i)?;
    assert_eq!((confirmed.current, confirmed.robust), (Clear, Clear));
    i.requests[0].release_verified = false;
    let mixed = evaluate(&i)?;
    assert_eq!((mixed.current, mixed.robust), (Hold, Block));
    let v = mixed.review.unwrap();
    assert_eq!(v.worlds[1].retained, [0]);
    assert_eq!(v.worlds[1].selections[0].loads[0].peak, 120);
    i.requests[0].release_verified = true;
    i.requests[1].alternate_interval = Some(i.requests[0].interval);
    let mixed = evaluate(&i)?;
    assert_eq!((mixed.current, mixed.robust), (Hold, Block));
    let mut alternate = v.supply[0].snapshot.clone();
    alternate.servers[0].capacity = 120;
    scope(&mut i).alternatives.push(alternate);
    let uncertain = evaluate(&i)?;
    assert_eq!((uncertain.current, uncertain.robust), (Hold, Hold));
    scope(&mut i).alternatives[0].servers[0].capacity = 110;
    assert_eq!(evaluate(&i)?.robust, Block);
    Ok(())
}

#[test]
fn review_personal_allocation_scope_cannot_remove_joint_demand() -> Result<()> {
    let mut i = example("coupled")?;
    i.requests[1] = i.requests[0].clone();
    i.requests[1].allocation = i.servers[1].physical_id.clone();
    *rows(&mut i) = vec![vec![A, A, A]];
    for (r, amount) in i.requests.iter_mut().zip([60, 40, 0]) {
        r.amount = 60;
        if amount > 0 {
            r.entitlement = Some(Entitlement {
                tenant: r.tenant.clone(),
                request_id: r.id.clone(),
                physical_id: r.allocation.clone(),
                amount,
                interval: r.interval,
                generation: i.generation,
                enforceable: true,
                totals_verified: true,
            });
        }
    }
    for _ in 0..2 {
        let r = evaluate(&i)?;
        assert_eq!(r.current, Block);
        let v = r.review.unwrap();
        assert_eq!(v.coverage.distinct_demands, 2);
        assert_eq!(v.demands[0].sources, [0, 1]);
        assert!(v.demands[0].consistent);
        let a = &v.worlds[0].selections[0];
        assert_eq!(
            (a.loads[0].peak, &a.loads[0].contributors),
            (120, &vec![0, 2])
        );
        assert_eq!(r.individual[0], restricted(&i)?);
        assert_ne!(r.individual[0].result, r.individual[1].result);
        assert_ne!(r.individual[0].result, Hold);
        assert_ne!(r.individual[1].result, Hold);
        i.requests.swap(0, 1);
    }
    Ok(())
}

#[test]
fn review_an_excluded_supply_snapshot_cannot_decide_a_grant() -> Result<()> {
    let mut i = example("coupled")?;
    i.requests.truncate(1);
    scope(&mut i).source_ids.truncate(1);
    *rows(&mut i) = vec![vec![A]];
    let r = &mut i.requests[0];
    r.amount = 60;
    r.entitlement = Some(Entitlement {
        tenant: r.tenant.clone(),
        request_id: r.id.clone(),
        physical_id: r.allocation.clone(),
        amount: 60,
        interval: r.interval,
        generation: i.generation,
        enforceable: true,
        totals_verified: true,
    });
    let original = restricted(&i)?;
    assert_eq!(original.result, Clear);
    let mut invalid = review(&i).supply[0].snapshot.clone();
    invalid.servers[0].capacity = 20;
    invalid.servers[1].physical_id = "replacement".into();
    scope(&mut i).alternatives.push(invalid);
    let full = evaluate(&i)?;
    assert_eq!(full.current, Clear);
    assert_eq!(
        full.review.unwrap().supply[1].status,
        SupplyUse::ChangedIdentity
    );
    assert_eq!(full.individual[0], original);
    i.aggregate_authorized = false;
    assert_eq!(restricted(&i)?, original);
    scope(&mut i).alternatives[0].servers[1].physical_id = i.servers[1].physical_id.clone();
    assert_eq!(restricted(&i)?, neutral());
    Ok(())
}

#[test]
fn review_contradictory_overlapping_grants_with_distinct_request_times_are_neutral() -> Result<()> {
    for name in ["entitled", "aliased-pool"] {
        let mut i = example(name)?;
        i.requests[1] = i.requests[0].clone();
        for (n, r) in i.requests.iter_mut().take(2).enumerate() {
            r.amount = 60;
            r.interval = Interval {
                start: n as u32,
                end: n as u32 + 1,
            };
            let grant = r.entitlement.as_mut().unwrap();
            grant.interval = Interval { start: 0, end: 2 };
            grant.amount = if n == 0 { 60 } else { 40 };
        }
        for _ in 0..2 {
            let r = evaluate(&i)?;
            assert_eq!(r.individual[0], neutral());
            assert_eq!(r.individual[1], neutral());
            i.aggregate_authorized = false;
            assert_eq!(restricted(&i)?, neutral());
            i.aggregate_authorized = true;
            i.requests.swap(0, 1);
        }
    }
    Ok(())
}

#[test]
fn review_changing_an_unrelated_personal_question_does_not_retire_an_active_grant() -> Result<()> {
    for name in ["entitled", "aliased-pool"] {
        let mut i = example(name)?;
        i.servers[1].physical_id = "rack-2".into();
        i.requests[1].amount = 1;
        for r in i.requests.iter_mut().take(2) {
            r.entitlement.as_mut().unwrap().amount = 60;
        }
        let prior = restricted(&i)?;
        assert_eq!(prior, neutral());
        i.requests[1].allocation = "rack-2".into();
        assert_eq!(restricted(&i)?, prior);
        let r = evaluate(&i)?;
        assert_eq!(r.individual[0], prior);
        assert_eq!(r.individual[1], neutral());
        if let Some(v) = r.review {
            assert_eq!(v.allocations[0].promised_peak, Some(120));
        }
        i.aggregate_authorized = false;
        assert_eq!(restricted(&i)?, prior);
        i.requests[1].entitlement.as_mut().unwrap().generation += 1;
        assert_eq!(restricted(&i)?.result, Clear);
    }
    Ok(())
}

#[test]
fn review_only_the_routed_principal_requires_valid_allocation_identity() -> Result<()> {
    let mut i = example("aliased-pool")?;
    i.aggregate_authorized = false;
    let before = restricted(&i)?;
    assert_eq!(before.result, Clear);
    i.requests[2].id = "hidden !".into();
    i.requests[2].allocation.clear();
    scope(&mut i).source_ids[2].clear();
    assert_eq!(restricted(&i)?, before);
    for n in 0..5 {
        let mut invalid = i.clone();
        match n {
            0 => scope(&mut invalid).authority.clear(),
            1 => invalid.requests[0].tenant = "malformed !".into(),
            2 => invalid.requests[0].id = "malformed !".into(),
            3 => invalid.requests[0].allocation = "malformed !".into(),
            _ => scope(&mut invalid).source_ids[0].clear(),
        }
        assert!(restricted(&invalid).is_err());
    }
    Ok(())
}

#[test]
fn adjacent_grants_for_one_other_subject_have_separate_effective_periods() -> Result<()> {
    let mut i = example("aliased-pool")?;
    i.requests[0].amount = 60;
    let own = i.requests[0].entitlement.as_mut().unwrap();
    own.amount = 60;
    own.interval = Interval { start: 0, end: 20 };
    i.requests[1].amount = 1;
    i.requests[1].entitlement.as_mut().unwrap().amount = 40;
    i.requests[2] = i.requests[1].clone();
    i.requests[2].entitlement.as_mut().unwrap().interval = Interval { start: 10, end: 20 };
    // Reports may describe one reservation and different grant periods.
    // The authority accounts for those periods independently of demand.
    for _ in 0..2 {
        let r = evaluate(&i)?;
        assert_eq!(r.current, Clear);
        assert_eq!(restricted(&i)?.result, Clear);
        let v = r.review.unwrap();
        assert_eq!(v.allocations[0].promised_peak, Some(100));
        i.requests.swap(1, 2);
    }
    i.requests[2].entitlement.as_mut().unwrap().amount = 41;
    let v = review(&i);
    assert_eq!(
        (v.allocations[0].promised_peak, v.allocations[0].peak_at),
        (Some(101), Some(10))
    );
    assert_eq!(restricted(&i)?, neutral());
    i.requests[2].entitlement.as_mut().unwrap().interval.start = 9;
    let v = review(&i);
    assert!(
        v.allocations[0]
            .reasons
            .iter()
            .any(|r| r == "conflicting_guarantees")
    );
    assert_eq!(restricted(&i)?, neutral());
    Ok(())
}
