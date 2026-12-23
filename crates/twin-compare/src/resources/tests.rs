use super::*;

#[test]
fn examples() -> Result<()> {
    for &name in CASES {
        let input = example(name)?;
        let report = evaluate(&input)?;
        let expected = match name {
            "baseline" | "known-free-closed" | "ordinary-path" | "adjacent-endpoints" => {
                Verdict::Clear
            }
            "open-census"
            | "known-free-open"
            | "possible-duplicate"
            | "open-ha"
            | "unknown-capacity"
            | "stale-generation"
            | "reverse-gap"
            | "missing-reservation" => Verdict::Hold,
            _ => Verdict::Block,
        };
        assert_eq!(report.decision, expected, "{name}");
        assert_eq!(
            report,
            serde_json::from_slice::<Report>(&serde_json::to_vec(&report)?)?
        );
        assert_eq!(
            input,
            serde_json::from_slice::<Input>(&serde_json::to_vec(&input)?)?
        );
        assert!(
            report
                .findings
                .iter()
                .all(|f| f.id.is_ascii() && f.id.len() <= 96)
        );
        assert!(report.findings.windows(2).all(|w| w[0].id < w[1].id));
    }
    Ok(())
}

fn usage<'a>(report: &'a Report, id: &str) -> &'a Utilization {
    report.utilization.iter().find(|u| u.pool == id).unwrap()
}

fn span(a: u8, b: u8) -> AddressRange {
    AddressRange {
        first: [192, 0, 2, a].into(),
        last: [192, 0, 2, b].into(),
    }
}

#[test]
fn independent_address_bitset_reference() -> Result<()> {
    // Exhaust the cross product of six usable intervals and six overlapping
    // occupancy intervals. The reference visits each address individually.
    let mut input = example("baseline")?;
    input.requests.clear();
    input.resources.clear();
    input.reservations.clear();
    input.obligations.clear();
    input.retirements.clear();
    input.scopes.truncate(1);
    input.pools.truncate(1);
    input.pools[0].prefix_len = 29;
    let us = [(0, 0), (1, 2), (2, 3), (5, 6), (7, 7), (3, 6)];
    let oc = [(0, 1), (1, 5), (2, 2), (4, 6), (6, 7), (7, 10)];
    for u in 0..64 {
        input.pools[0].usable = us
            .iter()
            .enumerate()
            .filter(|(i, _)| u & (1 << i) != 0)
            .map(|(_, &(a, b))| span(a, b))
            .collect();
        for v in 0..64 {
            input.occupancies = oc
                .iter()
                .enumerate()
                .filter(|(i, _)| v & (1 << i) != 0)
                .map(|(i, &(a, b))| Occupancy {
                    id: format!("e-{i}"),
                    realm: "blue".into(),
                    kind: OccupancyKind::Reservation,
                    range: span(a, b),
                    window: Window { start: 0, end: 100 },
                })
                .collect();
            let report = evaluate(&input)?;
            let result = &report.utilization[0];
            let mut usable = 0u32;
            let mut occupied = 0u32;
            for address in 0..8 {
                let allowed = us
                    .iter()
                    .enumerate()
                    .any(|(i, &(a, b))| u & (1 << i) != 0 && (a..=b).contains(&address));
                let in_use = oc
                    .iter()
                    .enumerate()
                    .any(|(i, &(a, b))| v & (1 << i) != 0 && (a..=b).contains(&address));
                usable += u32::from(allowed);
                occupied += u32::from(allowed && in_use);
                let point = span(address, address).first;
                assert_eq!(
                    result
                        .occupied
                        .iter()
                        .any(|s| s.first <= point && point <= s.last),
                    allowed && in_use
                );
            }
            assert_eq!(result.usable_count, usable.to_string());
            assert_eq!(result.occupied_lower, occupied.to_string());
            assert_eq!(result.occupied_upper, occupied.to_string());
            assert_eq!(result.free_lower, (usable - occupied).to_string());
        }
    }
    Ok(())
}

#[test]
fn overlapping_realms_prefixes_and_ipv6_exact_counts() -> Result<()> {
    let mut input = example("baseline")?;
    let mut leaf = input.pools[1].clone();
    leaf.id = "leaf".into();
    leaf.prefix_len = 30;
    leaf.usable = vec![span(1, 2)];
    input.pools.push(leaf);
    let report = evaluate(&input)?;
    assert_eq!(usage(&report, "blue-main").children, ["blue-child"]);
    assert_eq!(usage(&report, "blue-child").children, ["leaf"]);
    assert_eq!(usage(&report, "leaf").parent.as_deref(), Some("blue-child"));
    assert_eq!(usage(&report, "blue-main").occupied_lower, "18");
    assert_eq!(usage(&report, "blue-child").occupied_lower, "18");
    assert_eq!(usage(&report, "amber-main").occupied_lower, "1");
    assert_eq!(
        usage(&report, "blue-six").usable_count,
        "79228162514264337593543950336"
    );
    assert_eq!(usage(&report, "blue-six").occupied_lower, "256");
    assert_eq!(
        usage(&report, "blue-six").free_lower,
        "79228162514264337593543950080"
    );
    input.as_of = 100;
    let past = evaluate(&input)?;
    assert!(past.utilization.iter().all(|p| p.occupied_lower == "0"));
    Ok(())
}

#[test]
fn coverage_gap_never_makes_a_known_collision_disappear() -> Result<()> {
    let mut input = example("address-conflict")?;
    input.scopes[0].occupancy = Census::Open;
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Verdict::Block);
    let u = usage(&report, "blue-main");
    assert_eq!(
        (u.occupied_lower.as_str(), u.occupied_upper.as_str()),
        ("18", "254")
    );
    assert_eq!((u.free_lower.as_str(), u.free_upper.as_str()), ("0", "236"));
    assert_eq!(usage(&report, "amber-main").decision, Verdict::Clear);
    assert_eq!(usage(&report, "blue-six").decision, Verdict::Clear);
    let conflict = &report.allocations[0].conflicts[0];
    assert_eq!(conflict.overlap, span(17, 18));
    assert_eq!(
        conflict.source,
        ConflictSource::Recorded(OccupancyKind::Reservation)
    );
    input.requests[0].window = Window {
        start: 100,
        end: 110,
    };
    assert_eq!(evaluate(&input)?.allocations[0].decision, Verdict::Hold);
    input.scopes[0].occupancy = Census::Closed;
    assert_eq!(evaluate(&input)?.allocations[0].decision, Verdict::Clear);
    input.scopes.clear();
    assert_eq!(evaluate(&input)?.allocations[0].decision, Verdict::Hold);
    Ok(())
}

#[test]
fn proposal_conflicts_require_common_context_addresses_and_time() -> Result<()> {
    let mut input = example("address-pair")?;
    let report = evaluate(&input)?;
    assert!(
        report
            .allocations
            .iter()
            .all(|p| p.decision == Verdict::Block)
    );
    let c = &report.allocations[0].conflicts[0];
    assert_eq!(c.overlap, span(34, 35));
    assert_eq!(c.window, Window { start: 39, end: 40 });
    assert_eq!(c.source, ConflictSource::Proposal);
    input.requests[1].pool = "amber-main".into();
    assert_eq!(evaluate(&input)?.decision, Verdict::Clear);
    input.requests[1].pool = "blue-main".into();
    input.requests[1].window.start = 40;
    assert_eq!(evaluate(&input)?.decision, Verdict::Clear);
    input.pools[1].usable = vec![span(1, 31), span(33, 62)];
    let report = evaluate(&input)?;
    assert_eq!(report.allocations[0].inside_usable, Some(false));
    assert_eq!(report.allocations[0].decision, Verdict::Block);
    input.requests[0].pool = "unobserved".into();
    assert_eq!(evaluate(&input)?.allocations[0].decision, Verdict::Hold);
    Ok(())
}

#[test]
fn independent_tick_by_tick_capacity_reference() -> Result<()> {
    let mut input = example("baseline")?;
    input.reservations.remove(0);
    for start_a in 0..5 {
        for end_a in start_a + 1..=5 {
            for start_b in 0..5 {
                for end_b in start_b + 1..=5 {
                    input.reservations[0].window = Window {
                        start: start_a,
                        end: end_a,
                    };
                    input.reservations[1].window = Window {
                        start: start_b,
                        end: end_b,
                    };
                    let report = evaluate(&input)?;
                    let unit = &report.capacity[0];
                    let mut fits = true;
                    for t in 0..5 {
                        let count = u64::from((start_a..end_a).contains(&t))
                            + u64::from((start_b..end_b).contains(&t));
                        for (dimension, amount, available) in [
                            (Dimension::Watts, 60, 100),
                            (Dimension::EgressMbps, 400, 900),
                        ] {
                            let rows: Vec<_> = unit
                                .intervals
                                .iter()
                                .filter(|s| {
                                    s.dimension == dimension
                                        && s.window.start <= t
                                        && t < s.window.end
                                })
                                .collect();
                            if count == 0 {
                                assert!(rows.is_empty());
                                continue;
                            }
                            assert_eq!(rows.len(), 1);
                            assert_eq!(rows[0].demand_lower, count * amount);
                            assert_eq!(rows[0].available, available);
                            assert_eq!(
                                rows[0].deficit_lower,
                                (count * amount).saturating_sub(u64::from(available))
                            );
                            fits &= count * amount <= u64::from(available);
                        }
                    }
                    assert_eq!(
                        report.decision,
                        if fits { Verdict::Clear } else { Verdict::Block }
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn duplicate_evidence_does_not_multiply_supply_or_demand() -> Result<()> {
    let mut input = example("shared-capacity")?;
    let report = evaluate(&input)?;
    assert_eq!(report.reservations.len(), 2);
    let failing: Vec<_> = report.capacity[0]
        .intervals
        .iter()
        .filter(|s| s.deficit_lower > 0)
        .collect();
    assert_eq!(failing.len(), 1);
    assert_eq!(failing[0].dimension, Dimension::Watts);
    assert_eq!(failing[0].window, Window { start: 25, end: 30 });
    assert_eq!(failing[0].demand_lower, 120);
    assert_eq!(failing[0].deficit_lower, 20);
    assert_eq!(failing[0].reservations, ["claim-a", "claim-b"]);
    assert!(
        report
            .independence
            .iter()
            .all(|o| o.decision == Verdict::Block)
    );
    input.reservations.remove(0);
    input.occupancies.push(input.occupancies[0].clone());
    input.obligations.push(input.obligations[0].clone());
    input.resources.push(input.resources[0].clone());
    input.retirements.push(input.retirements[0].clone());
    input.pools.push(input.pools[0].clone());
    input.requests.push(input.requests[0].clone());
    input.scopes.push(input.scopes[0].clone());
    input.scopes.reverse();
    input.pools.reverse();
    input.occupancies.reverse();
    input.requests.reverse();
    input.resources.reverse();
    input.reservations.reverse();
    for r in &mut input.reservations {
        r.charges.reverse();
    }
    for o in &mut input.obligations {
        o.paths.reverse();
    }
    input.obligations.reverse();
    assert_eq!(evaluate(&input)?, report);
    input.resources[0].generation += 1;
    assert!(evaluate(&input).is_err());
    Ok(())
}

#[test]
fn known_overload_dominates_unknown_dimensions_and_open_census() -> Result<()> {
    let mut input = example("shared-capacity")?;
    input.resources[0].reservation_census = Census::Open;
    input.resources[0].limits.truncate(1);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Verdict::Block);
    assert_eq!(report.capacity[0].unsupported, ["claim-a", "claim-b"]);
    assert!(
        report
            .reservations
            .iter()
            .all(|r| r.issues.contains(&BindingIssue::Overload))
    );
    input.resources[0].limits.clear();
    assert_eq!(evaluate(&input)?.decision, Verdict::Hold);
    input.resources[0].window.start = 30;
    assert_eq!(evaluate(&input)?.decision, Verdict::Block);
    Ok(())
}

#[test]
fn stale_generation_does_not_create_a_proven_overload() -> Result<()> {
    let mut input = example("shared-capacity")?;
    input.reservations[2].generation = 2;
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Verdict::Hold);
    assert_eq!(report.capacity[0].stale, ["claim-b"]);
    assert!(
        report.capacity[0]
            .intervals
            .iter()
            .all(|i| i.deficit_lower == 0)
    );
    Ok(())
}

#[test]
fn missing_reservation_stays_in_the_obligation_denominator() -> Result<()> {
    let report = evaluate(&example("missing-reservation")?)?;
    assert_eq!(report.independence.len(), 2);
    let audit = report
        .independence
        .iter()
        .find(|o| o.obligation == "audit")
        .unwrap();
    assert_eq!(audit.expected_reservations, ["claim-b"]);
    assert_eq!(audit.missing, ["claim-b"]);
    assert_eq!(audit.decision, Verdict::Hold);
    Ok(())
}

#[test]
fn single_fault_witness_covers_every_alternative() -> Result<()> {
    let mut input = example("shared-domain")?;
    input.resources[0].domains.push("feed-a".into());
    input.resources[1].domain_census = Census::Open;
    input.obligations[1].path_census = Census::Open;
    let report = evaluate(&input)?;
    assert_eq!(report.independence.len(), 2);
    for obligation in &report.independence {
        assert_eq!(
            obligation.single_points_of_failure,
            [Fault::Shared("feed-a".into())]
        );
        assert_eq!(
            obligation.decision,
            if obligation.path_census == Census::Closed {
                Verdict::Block
            } else {
                Verdict::Hold
            }
        );
    }
    input.resources[1].domains = vec!["feed-b".into()];
    assert_eq!(evaluate(&input)?.decision, Verdict::Hold);
    input.obligations[0].paths[1]
        .resources
        .push("unit-a".into());
    let report = evaluate(&input)?;
    let order = report
        .independence
        .iter()
        .find(|o| o.obligation == "orders")
        .unwrap();
    assert!(
        order
            .single_points_of_failure
            .contains(&Fault::Physical("unit-a".into()))
    );
    assert_eq!(order.decision, Verdict::Block);
    Ok(())
}

#[test]
fn retirement_tracks_both_directions_and_retains_the_last_consumer() -> Result<()> {
    let mut input = example("shared-deletion")?;
    let report = evaluate(&input)?;
    assert_eq!(
        report.retirements[0].surviving_mandatory,
        ["audit", "orders"]
    );
    input.obligations[1].mandatory = false;
    input.resources[0].consumers = vec!["audit".into(), "unresolved".into()];
    input.resources[0].consumer_census = Census::Open;
    let report = evaluate(&input)?;
    assert_eq!(report.retirements[0].surviving_mandatory, ["orders"]);
    assert_eq!(
        report.retirements[0].other_consumers,
        ["audit", "unresolved"]
    );
    assert!(!report.retirements[0].complete);
    assert_eq!(report.retirements[0].decision, Verdict::Block);
    assert_eq!(report.references[0].missing_forward, ["unresolved"]);
    assert_eq!(report.references[0].missing_reverse, ["orders"]);
    assert_eq!(report.references[0].decision, Verdict::Hold);
    input.obligations[0].mandatory = false;
    assert_eq!(evaluate(&input)?.retirements[0].decision, Verdict::Hold);
    Ok(())
}

#[test]
fn empty_references_require_closed_current_ownership() -> Result<()> {
    let mut input = example("baseline")?;
    input.retirements[0].generation += 1;
    assert_eq!(evaluate(&input)?.retirements[0].decision, Verdict::Hold);
    input.retirements[0].generation -= 1;
    input.resources[2].owner = None;
    assert_eq!(evaluate(&input)?.retirements[0].decision, Verdict::Hold);
    input.resources[2].owner = Some("ops".into());
    input.resources[2].reservation_census = Census::Open;
    assert_eq!(evaluate(&input)?.retirements[0].decision, Verdict::Hold);
    input.resources.pop();
    assert_eq!(evaluate(&input)?.retirements[0].decision, Verdict::Hold);
    Ok(())
}

#[test]
fn ambiguous_alias_and_stale_competition_stay_local() -> Result<()> {
    let mut input = example("shared-capacity")?;
    input.reservations[2].generation = 1;
    let report = evaluate(&input)?;
    assert_eq!(
        report.reservations[0].issues,
        [BindingIssue::StaleCompetition]
    );
    assert_eq!(report.reservations[0].decision, Verdict::Hold);
    input.reservations[2].window.start = 30;
    assert_eq!(evaluate(&input)?.reservations[0].decision, Verdict::Clear);
    input.reservations[2].generation = 3;
    input.reservations[2].window.start = 25;
    input.reservations[2].resource = "unit-b".into();
    assert_eq!(evaluate(&input)?.decision, Verdict::Clear);
    input.reservations[2].alias = input.reservations[0].alias.clone();
    input.reservations[2].tenant = input.reservations[0].tenant.clone();
    input.obligations[1].tenant = input.obligations[0].tenant.clone();
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Verdict::Hold);
    assert!(
        report
            .reservations
            .iter()
            .all(|r| r.issues == [BindingIssue::AmbiguousAlias])
    );
    Ok(())
}

#[test]
fn unresolved_overlapping_proposal_and_missing_scope_inventory() -> Result<()> {
    let mut input = example("address-pair")?;
    input.requests[1].pool = "pending".into();
    let report = evaluate(&input)?;
    assert_eq!(report.allocations[0].decision, Verdict::Hold);
    assert_eq!(report.allocations[0].unresolved_peers, ["proposal-b"]);
    input.requests.pop();
    input.scopes[1].prefixes = Census::Open;
    input.pools.remove(2);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Verdict::Hold);
    assert_eq!(report.allocations[0].decision, Verdict::Clear);
    Ok(())
}

#[test]
fn rejects_non_documentation_addresses_bad_prefixes_and_invalid_intervals() -> Result<()> {
    for invalid in [
        "10.0.0.1",
        "127.0.0.1",
        "::1",
        "::ffff:192.0.2.1",
        "2001:db9::1",
    ] {
        let mut input = example("baseline")?;
        input.requests[0].range = AddressRange {
            first: invalid.parse()?,
            last: invalid.parse()?,
        };
        assert!(evaluate(&input).is_err());
    }
    let mut input = example("baseline")?;
    input.pools[0].network = "192.0.2.1".parse()?;
    assert!(evaluate(&input).is_err());
    input.pools[0].network = "192.0.2.0".parse()?;
    input.pools[3].prefix_len = 31;
    assert!(evaluate(&input).is_err());
    input.pools[3].prefix_len = 32;
    input.occupancies[0].range.last = "198.51.100.1".parse()?;
    assert!(evaluate(&input).is_err());
    input.occupancies[0].range = span(12, 11);
    assert!(evaluate(&input).is_err());
    input.occupancies[0].range = span(11, 12);
    input.requests[0].window.end = input.requests[0].window.start;
    assert!(evaluate(&input).is_err());
    Ok(())
}

#[test]
fn rejects_oversized_ambiguous_and_unrecognized_input() -> Result<()> {
    let mut input = example("baseline")?;
    input.requests[0].id = "a".repeat(65);
    assert!(evaluate(&input).is_err());
    input.requests[0].id = "a".repeat(64);
    assert!(evaluate(&input).is_ok());
    input.occupancies = vec![input.occupancies[0].clone(); 257];
    assert!(evaluate(&input).is_err());
    let mut input = example("baseline")?;
    input.reservations[0].charges[0].amount += 1;
    assert!(evaluate(&input).is_err());
    input.reservations.remove(0);
    input.resources[0].limits[0].reserve = u32::MAX;
    assert!(evaluate(&input).is_err());
    let mut value = serde_json::to_value(example("baseline")?)?;
    value["resources"][0]["limits"][0]["unknown"] = true.into();
    assert!(serde_json::from_value::<Input>(value).is_err());
    assert!(example("not-a-case").is_err());
    Ok(())
}

#[test]
fn wide_integer_sums_and_directional_limits() -> Result<()> {
    let mut input = example("shared-capacity")?;
    input.resources[0].limits[0] = Limit {
        dimension: Dimension::IngressMbps,
        total: u32::MAX,
        reserve: 0,
    };
    for reservation in &mut input.reservations {
        reservation.charges[0] = Charge {
            dimension: Dimension::IngressMbps,
            amount: u32::MAX,
        };
    }
    let report = evaluate(&input)?;
    let bad: Vec<_> = report.capacity[0]
        .intervals
        .iter()
        .filter(|s| s.deficit_lower > 0)
        .collect();
    assert_eq!(bad.len(), 1);
    assert_eq!(bad[0].dimension, Dimension::IngressMbps);
    assert_eq!(bad[0].demand_lower, 2 * u64::from(u32::MAX));
    assert_eq!(bad[0].deficit_lower, u64::from(u32::MAX));
    Ok(())
}

fn unresolved_retirement() -> Result<Input> {
    let mut input = example("baseline")?;
    // O's only current path uses S. R at generation 2 reports no consumers.
    input.resources.remove(1);
    input.resources[0].consumers = vec!["orders".into()];
    input.resources[1].generation = 2;
    input.obligations.truncate(1);
    input.obligations[0].paths.truncate(1);
    input.obligations[0].survive_one_failure = false;
    input.retirements[0].generation = 2;
    input.reservations.truncate(1);
    input.reservations[0].resource = "unit-c".into();
    input.reservations[0].generation = 1;
    Ok(input)
}

#[test]
fn stale_only_reservation_cannot_prove_a_retirement_veto_or_release() -> Result<()> {
    let mut input = unresolved_retirement()?;
    let report = evaluate(&input)?;
    assert_eq!(report.retirements[0].decision, Verdict::Hold);
    assert_eq!(report.decision, Verdict::Hold);
    assert!(report.retirements[0].surviving_mandatory.is_empty());
    assert!(!report.retirements[0].complete);
    assert_eq!(report.references[1].decision, Verdict::Hold);
    assert!(report.references[1].forward.is_empty());
    assert_eq!(report.references[1].unverified_reservations, ["claim-a"]);
    assert_eq!(report.retirements[0].unverified_reservations, ["claim-a"]);
    assert_eq!(report.references[0].decision, Verdict::Clear);
    input.reservations[0].obligation = "unobserved".into();
    assert_eq!(evaluate(&input)?.retirements[0].decision, Verdict::Hold);
    input.reservations[0].obligation = "orders".into();
    input.resources.pop();
    let unknown = evaluate(&input)?;
    assert_eq!(unknown.retirements[0].decision, Verdict::Hold);
    assert!(unknown.retirements[0].surviving_mandatory.is_empty());
    assert_eq!(unknown.retirements[0].unverified_reservations, ["claim-a"]);
    Ok(())
}

#[test]
fn confirmed_retirement_veto_survives_an_unrelated_stale_binding() -> Result<()> {
    for source in ["path", "reverse", "reservation"] {
        let mut input = unresolved_retirement()?;
        match source {
            "path" => input.obligations[0].paths[0]
                .resources
                .push("unit-c".into()),
            "reverse" => input.resources[1].consumers.push("orders".into()),
            _ => {
                let mut current = input.reservations[0].clone();
                current.id = "current".into();
                current.generation = 2;
                input.obligations[0].reservations.push(current.id.clone());
                input.reservations.push(current);
            }
        }
        let report = evaluate(&input)?;
        assert_eq!(
            report.retirements[0].surviving_mandatory,
            ["orders"],
            "{source}"
        );
        assert_eq!(report.retirements[0].decision, Verdict::Block, "{source}");
        assert_eq!(report.decision, Verdict::Block, "{source}");
    }
    Ok(())
}

fn timed_paths() -> Result<Input> {
    let mut input = example("baseline")?;
    input.as_of = 5;
    input.reservations.clear();
    input.retirements.clear();
    input.obligations.truncate(1);
    input.obligations[0].reservations.clear();
    input.resources.truncate(2);
    for r in &mut input.resources {
        r.consumers = vec!["orders".into()];
    }
    input.resources[0].window = Window { start: 0, end: 5 };
    input.resources[1].window = Window { start: 5, end: 10 };
    Ok(input)
}

#[test]
fn independent_paths_require_simultaneous_support_at_the_snapshot() -> Result<()> {
    let mut input = timed_paths()?;
    for end in [5, 6] {
        input.resources[0].window.end = end;
        for tick in 0..=10 {
            input.as_of = tick;
            let report = evaluate(&input)?;
            let proof = &report.independence[0];
            for (path, current) in proof
                .paths
                .iter()
                .zip([tick < end, (5..10).contains(&tick)])
            {
                assert_eq!(path.incomplete_resources.is_empty(), current);
                assert_eq!(path.failures.is_empty(), !current);
            }
            let expected = if tick == 5 && end == 6 {
                Verdict::Clear
            } else {
                Verdict::Hold
            };
            assert_eq!(proof.decision, expected, "tick {tick}, end {end}");
            assert_eq!(report.decision, expected);
        }
    }
    Ok(())
}

#[test]
fn all_members_of_one_path_must_cover_the_same_tick() -> Result<()> {
    let mut input = timed_paths()?;
    input.obligations[0].paths.truncate(1);
    input.obligations[0].survive_one_failure = false;
    input.obligations[0].paths[0]
        .resources
        .push("unit-b".into());
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Verdict::Hold);
    assert_eq!(
        report.independence[0].paths[0].incomplete_resources,
        ["unit-a"]
    );
    input.resources[0].window.end = 6;
    assert_eq!(evaluate(&input)?.decision, Verdict::Clear);
    input.obligations[0].paths.clear();
    assert_eq!(evaluate(&input)?.independence[0].decision, Verdict::Block);
    Ok(())
}

#[test]
fn timing_gaps_preserve_proven_failures() -> Result<()> {
    let mut input = timed_paths()?;
    input.obligations[0].paths[0]
        .resources
        .push("unit-b".into());
    let proof = &evaluate(&input)?.independence[0];
    assert_eq!(proof.decision, Verdict::Block);
    assert!(
        proof
            .single_points_of_failure
            .contains(&Fault::Physical("unit-b".into()))
    );
    input.obligations[0].path_census = Census::Open;
    assert_eq!(evaluate(&input)?.decision, Verdict::Hold);
    let mut input = example("shared-capacity")?;
    input.resources[1].window.end = input.as_of;
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Verdict::Block);
    assert!(
        report
            .independence
            .iter()
            .all(|p| p.decision == Verdict::Block)
    );
    Ok(())
}

#[test]
fn active_observations_keep_their_realm_and_family_without_inventory() -> Result<()> {
    let mut input = example("baseline")?;
    let baseline = evaluate(&input)?;
    let mut red = input.occupancies[1].clone();
    red.id = "red-endpoint".into();
    red.realm = "red".into();
    red.range = span(32, 32);
    red.window.start = input.as_of;
    let mut six = input.occupancies[4].clone();
    six.realm = "amber".into();
    six.id = "amber-six".into();
    input.occupancies.extend([red.clone(), six, red]);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Verdict::Hold);
    assert_eq!(report.utilization, baseline.utilization);
    assert_eq!(report.allocations, baseline.allocations);
    for (stage, realm, id) in [
        ("scope-v4", "red", "red-endpoint"),
        ("scope-v6", "amber", "amber-six"),
    ] {
        let finding = report
            .findings
            .iter()
            .find(|f| f.stage == stage && f.subject == realm)
            .unwrap();
        assert_eq!(finding.verdict, Verdict::Hold);
        assert_eq!(finding.witnesses, [id]);
    }
    input.occupancies.reverse();
    assert_eq!(evaluate(&input)?, report);
    for o in input.occupancies.iter_mut().take(3) {
        o.window = Window {
            start: 0,
            end: input.as_of,
        };
    }
    assert_eq!(evaluate(&input)?, baseline);
    Ok(())
}

#[test]
fn prefix_coverage_is_distinct_from_usable_occupancy() -> Result<()> {
    let mut input = example("baseline")?;
    input.occupancies[2].range = span(255, 255);
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Verdict::Clear);
    assert_eq!(usage(&report, "amber-main").occupied_lower, "0");
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.stage == "excluded-v4" && f.subject == "amber" && f.witnesses == ["desk-b"])
    );
    input.pools[2].prefix_len = 25;
    input.pools[2].usable = vec![span(0, 127)];
    input.occupancies[2].kind = OccupancyKind::Delegation;
    input.occupancies[2].range = span(120, 140);
    let partial = evaluate(&input)?;
    assert_eq!(partial.decision, Verdict::Hold);
    assert_eq!(usage(&partial, "amber-main").occupied_lower, "8");
    let mut adjacent = input.pools[2].clone();
    adjacent.id = "amber-other".into();
    adjacent.network = span(128, 128).first;
    adjacent.usable = vec![span(128, 255)];
    input.pools.push(adjacent);
    assert_eq!(evaluate(&input)?.decision, Verdict::Clear);
    input.scopes.remove(1);
    assert_eq!(evaluate(&input)?.decision, Verdict::Hold);
    Ok(())
}

#[test]
fn wrong_family_proposal_cannot_create_a_false_peer_collision() -> Result<()> {
    let mut input = example("address-pair")?;
    input.requests[1].pool = "blue-six".into();
    let report = evaluate(&input)?;
    assert_eq!(report.allocations[0].decision, Verdict::Clear);
    assert_eq!(report.allocations[1].decision, Verdict::Block);
    assert!(report.allocations.iter().all(|a| a.conflicts.is_empty()));
    Ok(())
}

#[test]
fn reservation_only_veto_requires_matching_tenant_and_confirmation() -> Result<()> {
    for (tenant_matches, confirmed) in [(false, false), (false, true), (true, false), (true, true)]
    {
        let mut input = unresolved_retirement()?;
        input.reservations[0].generation = 2;
        if !tenant_matches {
            input.reservations[0].tenant = "foreign".into();
        }
        if !confirmed {
            input.obligations[0].reservations.clear();
        }
        let report = evaluate(&input)?;
        let retirement = &report.retirements[0];
        if tenant_matches && confirmed {
            assert_eq!(retirement.decision, Verdict::Block);
            assert_eq!(retirement.surviving_mandatory, ["orders"]);
            assert!(retirement.unverified_reservations.is_empty());
        } else {
            assert_eq!(report.decision, Verdict::Hold);
            assert_eq!(retirement.decision, Verdict::Hold);
            assert!(retirement.surviving_mandatory.is_empty());
            assert!(!retirement.complete);
            assert_eq!(retirement.unverified_reservations, ["claim-a"]);
            assert_eq!(report.references[1].unverified_reservations, ["claim-a"]);
            assert!(report.references[1].forward.is_empty());
        }
    }
    Ok(())
}

#[test]
fn unsupported_consumer_claim_does_not_erase_physical_or_independent_evidence() -> Result<()> {
    let mut input = unresolved_retirement()?;
    input.reservations[0].generation = 2;
    input.reservations[0].tenant = "foreign".into();
    input.obligations[0].reservations.clear();
    input.reservations[0].charges[0].amount = 101;
    let report = evaluate(&input)?;
    assert_eq!(report.capacity[1].decision, Verdict::Block);
    assert_eq!(report.decision, Verdict::Block);
    assert_eq!(report.independence[0].decision, Verdict::Hold);
    assert!(report.independence[0].blocked.is_empty());
    assert_eq!(report.independence[0].unverified, ["claim-a"]);
    assert_eq!(report.retirements[0].decision, Verdict::Hold);
    for reverse in [false, true] {
        let mut test = input.clone();
        if reverse {
            test.resources[1].consumers.push("orders".into());
        } else {
            test.obligations[0].paths[0].resources.push("unit-c".into());
        }
        let retirement = &evaluate(&test)?.retirements[0];
        assert_eq!(retirement.surviving_mandatory, ["orders"]);
        assert_eq!(retirement.unverified_reservations, ["claim-a"]);
        assert_eq!(retirement.decision, Verdict::Block);
    }
    Ok(())
}

#[test]
fn a_dated_free_witness_bounds_only_its_part_of_an_open_pool() -> Result<()> {
    let mut input = example("known-free-open")?;
    let report = evaluate(&input)?;
    let child = usage(&report, "blue-child");
    assert_eq!(child.occupied, [span(1, 18)]);
    assert_eq!(child.confirmed_free, [span(30, 39)]);
    assert_eq!(child.unknown, [span(19, 29), span(40, 62)]);
    assert_eq!(child.free_evidence, input.free_evidence);
    assert_eq!(child.unknown_count, "34");
    assert_eq!(
        (child.occupied_lower.as_str(), child.occupied_upper.as_str()),
        ("18", "52")
    );
    assert_eq!(
        (child.free_lower.as_str(), child.free_upper.as_str()),
        ("10", "44")
    );
    assert!(usage(&report, "amber-main").free_evidence.is_empty());
    assert!(usage(&report, "blue-six").free_evidence.is_empty());
    assert_eq!(report.allocations[0].decision, Verdict::Hold);
    input.scopes[0].occupancy = Census::Closed;
    assert_eq!(input, example("known-free-closed")?);
    let closed = evaluate(&input)?;
    let child = usage(&closed, "blue-child");
    assert_eq!(child.confirmed_free, [span(19, 62)]);
    assert!(child.unknown.is_empty());
    assert_eq!(child.unknown_count, "0");
    assert_eq!(
        (child.free_lower.as_str(), child.free_upper.as_str()),
        ("44", "44")
    );
    assert_eq!(closed.allocations[0].decision, Verdict::Clear);
    Ok(())
}

#[test]
fn positive_occupancy_overrides_clipped_and_overlapping_free_witnesses() -> Result<()> {
    let mut input = example("known-free-open")?;
    input.free_evidence[0].range = span(10, 35);
    let mut wider = input.free_evidence[0].clone();
    wider.id = "second".into();
    wider.range = span(30, 90);
    input.free_evidence.push(wider.clone());
    let report = evaluate(&input)?;
    let child = usage(&report, "blue-child");
    assert_eq!(child.confirmed_free, [span(19, 62)]);
    assert_eq!(child.occupied, [span(1, 18)]);
    assert_eq!(child.free_lower, "44");
    assert!(child.unknown.is_empty());
    assert_eq!(usage(&report, "blue-main").confirmed_free, [span(19, 90)]);
    assert!(report.findings.iter().any(|f| f.stage == "free-conflict"
        && f.subject == "blue-child"
        && f.witnesses == ["free-survey"]));
    input.free_evidence.push(wider);
    input.free_evidence.reverse();
    assert_eq!(evaluate(&input)?, report);
    input.requests[0].range = span(18, 18);
    assert_eq!(evaluate(&input)?.allocations[0].decision, Verdict::Block);
    Ok(())
}

#[test]
fn free_evidence_is_half_open_validated_and_realm_bound() -> Result<()> {
    let mut input = example("known-free-open")?;
    for tick in [9, 10, 24, 25] {
        input.as_of = tick;
        let report = evaluate(&input)?;
        let child = usage(&report, "blue-child");
        assert_eq!(
            child.free_lower,
            if (10..25).contains(&tick) { "10" } else { "0" }
        );
    }
    input.as_of = 15;
    input.free_evidence[0].realm = "red".into();
    let report = evaluate(&input)?;
    assert_eq!(usage(&report, "blue-child").free_lower, "0");
    assert!(report.findings.iter().any(|f| f.stage == "free-unbound"
        && f.subject == "free-survey"
        && f.verdict == Verdict::Hold));
    input.free_evidence[0].range = span(21, 20);
    assert!(evaluate(&input).is_err());
    input.free_evidence[0].range = span(21, 21);
    input.free_evidence[0].window.end = 10;
    assert!(evaluate(&input).is_err());
    input.free_evidence[0].window.end = 11;
    input.free_evidence.push(input.free_evidence[0].clone());
    input.free_evidence[1].range = span(22, 22);
    assert!(evaluate(&input).is_err());
    Ok(())
}

#[test]
fn ipv6_free_partition_preserves_exact_bounds_without_enumeration() -> Result<()> {
    let mut input = example("known-free-open")?;
    input.scopes[2].occupancy = Census::Open;
    input.free_evidence[0].range = input.pools[3].usable[0];
    let report = evaluate(&input)?;
    let v6 = usage(&report, "blue-six");
    assert_eq!(v6.free_lower, "79228162514264337593543950080");
    assert_eq!(v6.free_lower, v6.free_upper);
    assert_eq!(v6.unknown_count, "0");
    assert_eq!(v6.confirmed_free[0].first.to_string(), "2001:db8::100");
    assert_eq!(v6.confirmed_free[0].last, input.pools[3].usable[0].last);
    assert_eq!(usage(&report, "blue-main").free_lower, "0");
    Ok(())
}

#[test]
fn survival_is_a_separate_scoped_predicate_with_an_explicit_request() -> Result<()> {
    for (name, expected) in [
        ("ordinary-path", None),
        ("required-ha", Some(Verdict::Block)),
        ("open-ha", Some(Verdict::Hold)),
        ("baseline", Some(Verdict::Clear)),
        ("shared-domain", Some(Verdict::Block)),
    ] {
        let report = evaluate(&example(name)?)?;
        let orders = report
            .independence
            .iter()
            .find(|o| o.obligation == "orders")
            .unwrap();
        assert_eq!(orders.ha_decision, expected, "{name}");
        if name == "ordinary-path" {
            assert!(!orders.single_points_of_failure.is_empty());
            assert_eq!(orders.decision, Verdict::Clear);
        }
        if name != "shared-domain" {
            assert_eq!(report.independence[0].ha_decision, Some(Verdict::Clear));
        }
    }
    let mut input = timed_paths()?;
    assert_eq!(
        evaluate(&input)?.independence[0].ha_decision,
        Some(Verdict::Hold)
    );
    input.resources[0].window.end = 6;
    input.obligations[0].path_census = Census::Open;
    assert_eq!(
        evaluate(&input)?.independence[0].ha_decision,
        Some(Verdict::Hold)
    );
    input.obligations[0].path_census = Census::Closed;
    input.resources[0].domain_census = Census::Open;
    assert_eq!(
        evaluate(&input)?.independence[0].ha_decision,
        Some(Verdict::Hold)
    );
    let report = evaluate(&example("shared-capacity")?)?;
    assert_eq!(report.independence[0].ha_decision, Some(Verdict::Clear));
    assert_eq!(report.independence[0].decision, Verdict::Block);
    Ok(())
}

#[test]
fn duplicate_endpoint_signals_are_scoped_and_do_not_inflate_occupancy() -> Result<()> {
    let baseline = evaluate(&example("baseline")?)?;
    assert!(baseline.possible_duplicates.is_empty()); // another realm, delegation and endpoint
    let mut input = example("possible-duplicate")?;
    let report = evaluate(&input)?;
    assert_eq!(report.possible_duplicates.len(), 1);
    let duplicate = &report.possible_duplicates[0];
    assert_eq!(duplicate.realm, "blue");
    assert_eq!(duplicate.address, span(8, 8).first);
    assert_eq!(duplicate.observations, ["desk-a", "desk-c"]);
    assert_eq!(duplicate.window, Window { start: 15, end: 30 });
    assert_eq!(duplicate.decision, Verdict::Hold);
    assert_eq!(report.allocations, baseline.allocations);
    for pool in ["blue-main", "blue-child", "amber-main"] {
        assert_eq!(
            usage(&report, pool).occupied,
            usage(&baseline, pool).occupied
        );
    }
    input.occupancies.push(input.occupancies[1].clone());
    input.occupancies.reverse();
    assert_eq!(evaluate(&input)?, report);
    input.as_of = 30;
    assert!(evaluate(&input)?.possible_duplicates.is_empty());
    let adjacent = evaluate(&example("adjacent-endpoints")?)?;
    assert!(adjacent.possible_duplicates.is_empty());
    Ok(())
}

#[test]
fn legacy_resource_payloads_do_not_infer_new_assurance() -> Result<()> {
    let baseline = example("baseline")?;
    let wire = serde_json::to_value(&baseline)?;
    assert!(wire.get("free_evidence").is_none());
    assert_eq!(serde_json::from_value::<Input>(wire)?, baseline);
    let mut old_report = serde_json::to_value(evaluate(&baseline)?)?;
    for pool in old_report["utilization"].as_array_mut().unwrap() {
        for field in [
            "free_evidence",
            "confirmed_free",
            "unknown",
            "unknown_count",
        ] {
            pool.as_object_mut().unwrap().remove(field);
        }
    }
    for path in old_report["independence"].as_array_mut().unwrap() {
        path.as_object_mut().unwrap().remove("ha_decision");
    }
    let prior = serde_json::from_value::<Report>(old_report)?;
    assert!(prior.independence.iter().all(|o| o.ha_decision.is_none()));
    assert!(prior.possible_duplicates.is_empty());
    Ok(())
}

#[test]
fn retirement_requires_current_inventory_even_with_matching_generation() -> Result<()> {
    let mut input = example("baseline")?;
    input.resources[2].window = Window { start: 10, end: 20 };
    input.as_of = 19;
    assert_eq!(evaluate(&input)?.retirements[0].decision, Verdict::Clear);
    input.as_of = 20;
    let report = evaluate(&input)?;
    assert_eq!(report.decision, Verdict::Hold);
    assert_eq!(report.references[2].decision, Verdict::Hold);
    assert_eq!(report.retirements[0].decision, Verdict::Hold);
    assert!(!report.retirements[0].complete);
    input.resources[2].consumers.push("orders".into());
    let stale = evaluate(&input)?;
    assert_eq!(stale.references[2].reverse, ["orders"]);
    assert_eq!(stale.retirements[0].decision, Verdict::Hold);
    assert!(stale.retirements[0].surviving_mandatory.is_empty());
    input.resources[2].window.end = 21;
    assert_eq!(evaluate(&input)?.retirements[0].decision, Verdict::Block);
    Ok(())
}

#[test]
fn ended_claims_do_not_strand_consumers_but_live_and_future_claims_do() -> Result<()> {
    let mut input = unresolved_retirement()?;
    input.as_of = 20;
    input.reservations[0].generation = 2;
    input.reservations[0].window.end = 20;
    let ended = evaluate(&input)?;
    assert_eq!(ended.references[1].ended_reservations, ["claim-a"]);
    assert!(ended.references[1].forward.is_empty());
    assert_eq!(ended.retirements[0].ended_reservations, ["claim-a"]);
    assert!(ended.retirements[0].unverified_reservations.is_empty());
    assert!(ended.retirements[0].surviving_mandatory.is_empty());
    assert_eq!(ended.retirements[0].decision, Verdict::Clear);
    assert_eq!(ended.decision, Verdict::Clear);
    for start in [10, 20, 25] {
        input.reservations[0].window = Window { start, end: 30 };
        let report = evaluate(&input)?;
        assert_eq!(report.retirements[0].surviving_mandatory, ["orders"]);
        assert_eq!(report.retirements[0].decision, Verdict::Block);
    }
    input.resources[1].window.start = 25;
    assert_eq!(evaluate(&input)?.retirements[0].decision, Verdict::Block);
    Ok(())
}

#[test]
fn uncovered_commitments_stay_pending_without_hiding_independent_use() -> Result<()> {
    let mut input = unresolved_retirement()?;
    input.as_of = 20;
    input.reservations[0].generation = 2;
    input.resources[1].window.end = 30;
    for start in [20, 30] {
        input.reservations[0].window = Window { start, end: 31 };
        let report = evaluate(&input)?;
        assert_eq!(report.capacity[1].decision, Verdict::Block);
        assert_eq!(report.retirements[0].decision, Verdict::Hold);
        assert_eq!(report.retirements[0].unverified_reservations, ["claim-a"]);
        assert!(report.references[1].forward.is_empty());
        assert!(report.retirements[0].surviving_mandatory.is_empty());
        assert!(!report.retirements[0].complete);
    }
    for reverse in [false, true] {
        let mut test = input.clone();
        if reverse {
            test.resources[1].consumers.push("orders".into());
        } else {
            test.obligations[0].paths[0].resources.push("unit-c".into());
        }
        let retirement = &evaluate(&test)?.retirements[0];
        assert_eq!(retirement.unverified_reservations, ["claim-a"]);
        assert_eq!(retirement.surviving_mandatory, ["orders"]);
        assert_eq!(retirement.decision, Verdict::Block);
    }
    Ok(())
}
