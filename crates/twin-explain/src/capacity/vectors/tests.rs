use super::*;
mod projection;

#[test]
fn declared_reports_round_trip_without_exposing_clearance_on_an_existence_query() -> Result<()> {
    for name in [
        "possible-pair",
        "possible-vector",
        "coupled",
        "single-vector",
        "supply-change",
        "supply-uncertain",
        "repeated-report",
        "partial-rejection",
        "aliased-pool",
        "selector-guarantee",
    ] {
        let i = example(name)?;
        let input: Input = serde_json::from_slice(&serde_json::to_vec(&i)?)?;
        assert_eq!(input, i);
        let r = evaluate(&input)?;
        let wire = serde_json::to_value(&r)?;
        let replay: Report = serde_json::from_value(wire.clone())?;
        assert_eq!(replay, r);
        if r.possibility_only() {
            for key in ["current", "robust", "existence", "individual", "worlds"] {
                assert!(wire.get(key).is_none());
            }
            let body = serde_json::to_string(&wire)?;
            for forbidden in [
                "\"clear\"",
                "\"hold\"",
                "\"block\"",
                "\"installed\"",
                "\"guarantee\"",
                "\"universal\"",
            ] {
                assert!(!body.contains(forbidden), "{body}");
            }
        }
    }
    Ok(())
}

use Position::{Reject, Server};
const A: Position = Server(0);
const B: Position = Server(1);

fn scope(i: &mut Input) -> &mut Scope {
    i.scope.as_mut().unwrap()
}

fn rows(i: &mut Input) -> &mut Vec<Vec<Position>> {
    &mut scope(i).implementations[0].permitted
}

fn review(i: &Input) -> VectorReview {
    evaluate(i).unwrap().review.unwrap()
}

#[test]
fn installed_order_preserves_unfit_and_rejected_choices_and_all_subjects() -> Result<()> {
    let mut i = example("coupled")?;
    let r = evaluate(&i)?;
    assert_eq!((r.current, r.existence), (Block, Clear));
    let v = r.review.unwrap();
    let world = &v.worlds[0];
    assert_eq!(world.selections.len(), 3);
    assert_eq!(
        world
            .selections
            .iter()
            .map(|s| s.positions.clone())
            .collect::<Vec<_>>(),
        *rows(&mut i)
    );
    let overloaded = &world.selections[0];
    assert_eq!(
        (overloaded.capacity, overloaded.delivery),
        (Check::Fail, Check::Pass)
    );
    assert_eq!(
        (overloaded.loads[0].peak, overloaded.loads[0].usable),
        (104, Some(100))
    );
    assert_eq!(overloaded.loads[0].contributors, [0, 1]);
    assert_eq!(world.selections[1].loads[1].contributors, [1, 2]);
    let mut i = example("partial-rejection")?;
    let v = review(&i);
    let declined = &v.worlds[0].selections[0];
    assert_eq!(declined.rejected, [2]);
    assert_eq!(declined.positions, [A, B, Reject]);
    assert_eq!(
        (declined.delivery, declined.capacity),
        (Check::Fail, Check::Pass)
    );
    assert_eq!(declined.loads[1].peak, 46);
    i.acceptance_generation += 1;
    let r = evaluate(&i)?;
    assert_eq!((r.current, r.existence), (Block, Hold));
    assert_eq!(
        r.review.unwrap().worlds[0].selections[0].capacity,
        Check::Unknown
    );
    Ok(())
}

#[test]
fn an_explicit_subset_is_not_crossed_and_incomplete_evidence_only_limits_proof() -> Result<()> {
    let mut i = example("single-vector")?;
    let r = evaluate(&i)?;
    assert_eq!(r.current, Clear);
    let v = r.review.unwrap();
    assert_eq!(v.coverage.selection_checks, 1);
    assert_eq!(v.worlds[0].selections[0].positions, [A, B, A]);
    scope(&mut i).implementations[0].complete = false;
    let r = evaluate(&i)?;
    assert_eq!((r.current, r.existence), (Hold, Clear));
    rows(&mut i).push(vec![A, A, A]);
    assert_eq!(evaluate(&i)?.current, Block);
    i.aggregate_complete = false;
    assert_eq!(evaluate(&i)?.current, Block);
    rows(&mut i).remove(1);
    assert_eq!(evaluate(&i)?.existence, Hold);
    rows(&mut i).clear();
    assert_eq!(evaluate(&i)?.current, Hold);
    scope(&mut i).implementations[0].complete = true;
    let r = evaluate(&i)?;
    assert_eq!((r.current, r.existence), (Hold, Block));
    assert!(r.reasons.iter().any(|s| s == "empty_selection_domain"));
    i.requests.clear();
    scope(&mut i).source_ids.clear();
    assert!(evaluate(&i).is_err());
    Ok(())
}

#[test]
fn revisions_reuse_every_selection_and_exclude_invalid_present_observations() -> Result<()> {
    let i = example("supply-change")?;
    let r = evaluate(&i)?;
    assert_eq!(r.current, Clear);
    let v = r.review.unwrap();
    assert_eq!(
        (
            v.coverage.worlds,
            v.coverage.historical_worlds,
            v.coverage.selection_checks
        ),
        (1, 1, 6)
    );
    let after = &v.worlds[0];
    let before = &v.worlds[1];
    assert_eq!(
        (before.universal, after.universal),
        (Some(Block), Some(Clear))
    );
    assert_eq!(v.supply[before.evidence].status, SupplyUse::Historical);
    for (b, a) in before.selections.iter().zip(&after.selections) {
        assert_eq!(b.positions, a.positions);
        assert_eq!(b.loads[0].peak, a.loads[0].peak);
        assert_eq!(
            (b.loads[0].usable, a.loads[0].usable),
            (Some(100), Some(110))
        );
        assert_eq!(b.loads[1], a.loads[1]);
    }
    let mut i = example("supply-uncertain")?;
    let r = evaluate(&i)?;
    assert_eq!((r.current, r.existence), (Hold, Clear));
    let v = r.review.unwrap();
    assert_eq!(
        v.supply.iter().map(|x| x.status).collect::<Vec<_>>(),
        [
            SupplyUse::Admitted,
            SupplyUse::StaleGeneration,
            SupplyUse::Admitted
        ]
    );
    assert_eq!(
        v.worlds
            .iter()
            .map(|w| (w.evidence, w.universal))
            .collect::<Vec<_>>(),
        [(0, Some(Block)), (2, Some(Clear))]
    );
    scope(&mut i).alternatives[1].authority = "another-owner".into();
    assert_eq!(evaluate(&i)?.current, Block);
    assert_eq!(review(&i).supply[2].status, SupplyUse::WrongAuthority);
    scope(&mut i).alternatives[1].authority = "slot-ledger".into();
    scope(&mut i).alternatives[1].at += 1;
    assert_eq!(review(&i).supply[2].status, SupplyUse::OutsideCut);
    scope(&mut i).alternatives[1].at -= 1;
    scope(&mut i).alternatives[1].servers[0].physical_id = "replacement".into();
    assert_eq!(review(&i).supply[2].status, SupplyUse::ChangedIdentity);
    i.review_generation += 1;
    assert_eq!(evaluate(&i)?.current, Hold);
    Ok(())
}

#[test]
fn provenance_deduplicates_subjects_without_collapsing_order_or_transferring_tenants() -> Result<()>
{
    let mut i = example("repeated-report")?;
    let v = review(&i);
    assert_eq!(
        (v.coverage.source_count, v.coverage.distinct_demands),
        (4, 3)
    );
    assert_eq!(v.demands[0].sources, [0, 3]);
    assert_eq!(v.worlds[0].selections[0].positions, [A, A, B, A]);
    assert_eq!(v.worlds[0].selections[0].loads[0].peak, 104);
    assert_ne!(v.sources[0].report_id, v.sources[3].report_id);
    assert_eq!(v.sources[0].request_id, v.sources[3].request_id);
    *rows(&mut i) = vec![vec![A, B, B, A]];
    assert_eq!(evaluate(&i)?.current, Clear);
    i.requests[3].tenant = "neighbor".into();
    let v = review(&i);
    assert_eq!(v.coverage.distinct_demands, 4);
    assert_eq!(v.worlds[0].selections[0].loads[0].peak, 116);
    i.requests[3].tenant = i.requests[0].tenant.clone();
    rows(&mut i)[0][3] = B;
    assert_eq!(evaluate(&i)?.current, Hold);
    rows(&mut i)[0][3] = A;
    i.requests[3].amount += 1;
    assert_eq!(evaluate(&i)?.current, Hold);
    i.requests[1].amount = 110;
    assert_eq!(evaluate(&i)?.current, Block);
    i.requests[1].amount = 1;
    rows(&mut i)[0][1] = Reject;
    assert_eq!(evaluate(&i)?.current, Block);
    Ok(())
}

#[test]
fn selector_uncertainty_and_named_guarantees_use_distinct_choice_sets() -> Result<()> {
    let mut i = example("selector-guarantee")?;
    let r = evaluate(&i)?;
    assert_eq!((r.current, r.robust, r.existence), (Hold, Block, Clear));
    scope(&mut i).installed.remove(0);
    let r = evaluate(&i)?;
    assert_eq!((r.current, r.robust), (Clear, Block));
    scope(&mut i).installed = vec!["coupled".into()];
    scope(&mut i).guarantee = vec!["rotating".into()];
    let r = evaluate(&i)?;
    assert_eq!((r.current, r.robust), (Block, Clear));
    let s = scope(&mut i);
    s.installed.clear();
    assert!(evaluate(&i).is_err());
    Ok(())
}

#[test]
fn possibility_requires_one_precommitted_world_independent_vector() -> Result<()> {
    let i = example("possible-pair")?;
    let p = review(&i).possibility.unwrap();
    assert_eq!(
        (p.status, p.witness),
        (Feasibility::Possible, Some(vec![A, B]))
    );
    assert!(restricted(&i).is_err());
    let mut i = example("possible-vector")?;
    let v = review(&i);
    assert_eq!(v.possibility.unwrap().witness, Some(vec![A, B, B]));
    *rows(&mut i) = vec![vec![A, B, B], vec![B, A, A]];
    i.servers[0].capacity = 60;
    let mut alt = Snapshot {
        authority: "slot-ledger".into(),
        generation: i.generation,
        at: 8,
        servers: i.servers.clone(),
    };
    alt.servers[0].capacity = 100;
    alt.servers[1].capacity = 60;
    scope(&mut i).alternatives.push(alt);
    let v = review(&i);
    assert!(
        v.worlds
            .iter()
            .all(|w| w.feasibility == Feasibility::Possible)
    );
    let p = v.possibility.unwrap();
    assert_eq!((p.status, p.witness), (Feasibility::Impossible, None));
    scope(&mut i).implementations[0].complete = false;
    let p = review(&i).possibility.unwrap();
    assert_eq!(
        (p.status, p.frontier),
        (
            Feasibility::Unresolved,
            vec!["selector_incomplete".to_owned()]
        )
    );
    scope(&mut i).implementations[0].complete = true;
    i.acceptance_generation += 1;
    let p = review(&i).possibility.unwrap();
    assert_eq!(p.status, Feasibility::Unresolved);
    assert!(p.frontier.iter().any(|s| s == "stale_generation"));
    Ok(())
}

#[test]
fn aliases_share_one_ledger_and_receipts_exclude_hidden_commitments() -> Result<()> {
    let mut i = example("aliased-pool")?;
    let r = evaluate(&i)?;
    assert_eq!((r.current, r.existence), (Block, Block));
    assert_eq!(
        r.individual.iter().map(|p| p.result).collect::<Vec<_>>(),
        [Clear, Block, Hold]
    );
    let v = r.review.unwrap();
    assert_eq!(v.coverage.distinct_physical_supplies, 1);
    assert_eq!(v.allocations[0].promised_peak, Some(100));
    assert_eq!(v.allocations[0].usable_floor, Some(100));
    for assignment in &v.worlds[0].selections {
        assert_eq!(assignment.loads.len(), 1);
        let shared = &assignment.loads[0];
        assert_eq!((shared.peak, shared.usable), (137, Some(100)));
        assert_eq!(shared.aliases, [0, 1]);
        assert_eq!(shared.contributors, [0, 1, 2]);
    }
    let original = serde_json::to_vec(&restricted(&i)?)?;
    i.aggregate_authorized = false;
    i.requests[1].amount = 0;
    i.requests[1].interval = Interval { start: 30, end: 4 };
    i.requests[2].tenant = "private-canary".into();
    scope(&mut i).source_ids[2] = "unobservable".into();
    rows(&mut i).clear();
    assert_eq!(original, serde_json::to_vec(&restricted(&i)?)?);
    let hidden = serde_json::to_string(&evaluate(&i)?)?;
    for needle in [
        "private-canary",
        "unobservable",
        "meadow",
        "rack-1",
        "slot-ledger",
    ] {
        assert!(!hidden.contains(needle), "exposed {needle}");
    }
    let mut i = example("aliased-pool")?;
    for server in &mut i.servers {
        server.reserve = 1;
    }
    i.requests[1].amount = 1;
    i.requests[2].amount = 1;
    let public = evaluate(&i)?;
    assert_eq!(public.current, Clear);
    assert_eq!(public.individual[0].result, Hold);
    let proof = &public.review.unwrap().allocations[0];
    assert_eq!(
        (proof.promised_peak, proof.usable_floor),
        (Some(100), Some(99))
    );
    assert!(
        proof
            .reasons
            .iter()
            .any(|s| s == "allocation_conflicts_with_supply")
    );
    let denied = restricted(&i)?;
    assert_eq!(denied, neutral());
    i.aggregate_authorized = false;
    assert_eq!(restricted(&i)?, denied);
    Ok(())
}

#[test]
fn authority_uses_a_sweep_for_guarantees_not_pairwise_sums_or_requested_load() -> Result<()> {
    let mut i = example("aliased-pool")?;
    let reservations = [(0, 20, 50), (0, 10, 50), (10, 20, 50)];
    for (r, (start, end, amount)) in i.requests.iter_mut().zip(reservations) {
        r.amount = 10;
        r.interval = Interval { start, end };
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
    let r = evaluate(&i)?;
    assert!(r.individual.iter().all(|c| c.result == Clear));
    let v = r.review.unwrap();
    assert_eq!(v.allocations[0].promised_peak, Some(100));
    assert_eq!(v.allocations[0].contributors, [0, 1]);
    i.requests[2].entitlement.as_mut().unwrap().interval.start = 9;
    let r = evaluate(&i)?;
    assert_eq!(r.current, Clear);
    let proof = &r.review.unwrap().allocations[0];
    assert_eq!((proof.promised_peak, proof.peak_at), (Some(150), Some(9)));
    assert_eq!(restricted(&i)?, neutral());
    i.requests[2].entitlement.as_mut().unwrap().generation += 1;
    assert_eq!(restricted(&i)?.result, Clear);
    i.acceptance_generation += 1;
    assert_eq!(restricted(&i)?, neutral());
    Ok(())
}

#[test]
fn release_bounds_respect_half_open_windows_and_original_timing_alternatives() -> Result<()> {
    let mut i = example("aliased-pool")?;
    i.requests[0].amount = 60;
    i.requests[1].amount = 40;
    i.requests[2].amount = 1;
    i.requests[2].interval = Interval { start: 10, end: 20 };
    let r = evaluate(&i)?;
    assert_eq!(r.current, Clear);
    let v = r.review.unwrap();
    assert_eq!(v.worlds[0].overlaps, [[0, 1]]);
    i.requests[0].release_verified = false;
    assert_eq!(evaluate(&i)?.current, Clear);
    i.requests[1].release_verified = false;
    let r = evaluate(&i)?;
    assert_eq!(r.current, Hold);
    let v = r.review.unwrap();
    assert_eq!(v.worlds.len(), 2);
    assert_eq!(v.worlds[1].retained, [0, 1]);
    let load = &v.worlds[1].selections[0].loads[0];
    assert_eq!((load.peak, load.peak_at), (101, Some(10)));
    i.requests[0].alternate_interval = Some(Interval { start: 0, end: 8 });
    i.requests[1].release_verified = true;
    i.requests[2].interval.start = 9;
    assert_eq!(review(&i).worlds.len(), 3);
    for s in &mut i.servers {
        s.eligible.end = 19;
    }
    let v = review(&i);
    for world in v.worlds {
        assert_eq!(world.selections[0].outside_window, [2]);
    }
    Ok(())
}

#[test]
fn duplicate_alternate_records_remain_a_single_timing_choice() -> Result<()> {
    let mut i = example("repeated-report")?;
    let initial = i.requests[0].interval;
    let later = Interval { start: 10, end: 20 };
    i.requests[0].alternate_interval = Some(later);
    i.requests[3].interval = later;
    i.requests[3].alternate_interval = Some(initial);
    let v = review(&i);
    assert_eq!(v.worlds.len(), 2);
    for w in &v.worlds {
        assert_eq!(w.scheduled[0], w.scheduled[3]);
        assert_eq!(w.intervals[0], w.intervals[3]);
    }
    Ok(())
}

#[test]
fn exact_peak_matches_independent_per_tick_accounting_across_all_three_position_vectors()
-> Result<()> {
    let mut i = example("coupled")?;
    let mut all = vec![];
    for a in [A, B, Reject] {
        for b in [A, B, Reject] {
            for c in [A, B, Reject] {
                all.push(vec![a, b, c]);
            }
        }
    }
    *rows(&mut i) = all;
    for starts in 0..27 {
        for (n, r) in i.requests.iter_mut().enumerate() {
            let start = starts / 3u32.pow(n as u32) % 3;
            r.interval = Interval {
                start,
                end: start + 2,
            };
        }
        for shared in [false, true] {
            i.servers[1].physical_id = if shared { "rack-1" } else { "rack-2" }.into();
            for server in &mut i.servers {
                server.reserve = 9;
            }
            let v = review(&i);
            for a in &v.worlds[0].selections {
                let mut possible = !a.positions.contains(&Reject);
                for load in &a.loads {
                    let mut measured = 0;
                    for t in 0..4 {
                        let mut total = 0;
                        for (choice, r) in a.positions.iter().zip(&i.requests) {
                            if let Server(alias) = choice
                                && i.servers[*alias].physical_id == load.physical_id
                                && (r.interval.start..r.interval.end).contains(&t)
                            {
                                total += u64::from(r.amount);
                            }
                        }
                        measured = measured.max(total);
                    }
                    assert_eq!(load.peak, measured);
                    assert_eq!(load.usable, Some(91));
                    possible &= measured <= 91;
                }
                assert_eq!(a.feasibility == Feasibility::Possible, possible);
            }
        }
    }
    Ok(())
}

#[test]
fn malformed_evidence_and_unbounded_domains_cannot_create_a_pass() -> Result<()> {
    let base = example("coupled")?;
    let mut i = base.clone();
    rows(&mut i)[0].pop();
    assert!(evaluate(&i).is_err());
    let mut i = base.clone();
    rows(&mut i)[0][1] = Server(2);
    assert!(evaluate(&i).is_err());
    let mut i = base.clone();
    scope(&mut i).source_ids[1] = "report-0".into();
    assert!(evaluate(&i).is_err());
    let mut i = base.clone();
    scope(&mut i).installed.push("ghost".into());
    assert!(evaluate(&i).is_err());
    let mut i = base.clone();
    i.servers[0].reserve = 101;
    assert!(evaluate(&i).is_err());
    let mut i = base.clone();
    i.requests[1].interval.end = 0;
    assert!(evaluate(&i).is_err());
    let mut forbidden = serde_json::to_value(base.clone())?;
    forbidden["scope"]["implementations"][0]["decision"] = "clear".into();
    assert!(serde_json::from_value::<Input>(forbidden).is_err());
    let mut i = base;
    i.requests.resize(MAX_REPORTS, i.requests[0].clone());
    for (n, r) in i.requests.iter_mut().enumerate() {
        r.id = format!("demand-{n}");
        r.amount = u32::MAX;
    }
    scope(&mut i).source_ids = (0..MAX_REPORTS).map(|n| format!("record-{n}")).collect();
    *rows(&mut i) = vec![vec![A; MAX_REPORTS]];
    let v = review(&i);
    assert_eq!(
        v.worlds[0].selections[0].loads[0].peak,
        MAX_REPORTS as u64 * u64::from(u32::MAX)
    );
    for r in &mut i.requests {
        r.alternate_interval = Some(Interval { start: 10, end: 20 });
    }
    assert!(evaluate(&i).is_err());
    i.requests.push(i.requests[0].clone());
    assert!(evaluate(&i).is_err());
    Ok(())
}
