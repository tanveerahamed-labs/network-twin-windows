use super::*;

fn supply_case() -> Input {
    let mut i = example("observed-move").unwrap();
    i.profiles[0].watts = Some(60);
    i.replacements[0].valid = Window { start: 20, end: 80 };
    i.commitments[0].id = "first".into();
    i.commitments[0].valid = Window { start: 10, end: 50 };
    i.commitments[0].demand.watts = Some(60);
    i
}

#[test]
fn partial_replacement_keeps_every_active_claim_and_its_stable_id() {
    let mut i = supply_case();
    i.commitments.push(Claim {
        id: "second".into(),
        port: i.sockets[51].binding(),
        valid: Window { start: 30, end: 41 },
        ..i.commitments[0].clone()
    });
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Block);
    assert_eq!(r.reservations.len(), 2);
    assert_eq!(r.reservations[0].claim, i.commitments[0]);
    assert!(r.reservations.iter().all(|v| v.decision == Block));
    let original = r.power.iter().find(|p| p.pool == "supply-2").unwrap();
    assert_eq!(original.windows.len(), 1);
    assert_eq!(original.windows[0].valid, Window { start: 10, end: 20 });
    assert_eq!(original.windows[0].known_demand_w, 60);
    assert_eq!(original.decision, Clear);
    let new = r
        .power
        .iter()
        .find(|p| p.pool == "candidate-supply")
        .unwrap();
    assert_eq!(new.affected_reservations, ["other-first", "other-second"]);
    assert_eq!(new.windows.len(), 3);
    assert_eq!(new.windows[1].valid, i.commitments[1].valid);
    assert_eq!(new.windows[1].reservations, new.affected_reservations);
    assert_eq!(new.windows[1].known_demand_w, 120);
    assert_eq!(new.windows[1].deficit_w, Some(20));
    assert_eq!(new.windows[0].decision, Clear);
    assert_eq!(new.windows[2].decision, Clear);
    i.pools[3].watts = Some(120);
    assert_eq!(evaluate(&i).unwrap().decision, Clear);
}

#[test]
fn touching_replacement_is_irrelevant_and_full_coverage_uses_only_the_candidate() {
    for valid in [Window { start: 10, end: 20 }, Window { start: 80, end: 90 }] {
        let mut i = supply_case();
        i.commitments[0].valid = valid;
        i.replacements[0].mappings.clear();
        let r = evaluate(&i).unwrap();
        i.replacements.clear();
        let unchanged = evaluate(&i).unwrap();
        assert_eq!(r.decision, Clear);
        assert_eq!(r.reservations, unchanged.reservations);
        assert_eq!(r.power, unchanged.power);
    }
    let mut i = supply_case();
    i.commitments[0].valid = i.replacements[0].valid;
    i.pools[1].watts = Some(0);
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Clear);
    assert_eq!(r.power.len(), 1);
    assert_eq!(r.power[0].pool, "candidate-supply");
    assert_eq!(r.power[0].windows[0].valid, i.commitments[0].valid);
}

#[test]
fn missing_middle_mapping_keeps_both_original_tails_and_known_port_limits() {
    let mut i = supply_case();
    i.commitments[0].valid.end = 90;
    i.replacements[0].mappings.clear();
    i.pools[1].watts = Some(59);
    i.profiles[0].watts = Some(45);
    let r = evaluate(&i).unwrap();
    assert_eq!(r.power.len(), 1);
    let original = &r.power[0];
    assert_eq!(original.pool, "supply-2");
    assert_eq!(original.windows.len(), 2);
    assert_eq!(original.windows[0].valid, Window { start: 10, end: 20 });
    assert_eq!(original.windows[1].valid, Window { start: 80, end: 90 });
    assert!(original.windows.iter().all(|w| w.deficit_w == Some(1)));
    assert_eq!(r.reservations[0].decision, Block);
    assert_eq!(r.reservations[0].watt_deficit, Some(15));
    assert!(
        r.reservations[0]
            .issues
            .iter()
            .any(|s| s.contains("unknown"))
    );
    i.pools[1].watts = Some(60);
    i.profiles[0].watts = Some(60);
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Hold);
    assert_eq!(r.reservations[0].watt_deficit, None);
}

fn checkpoint(report: &Report, phase: Phase) -> &Checkpoint {
    let m = &report.moves[0];
    match phase {
        Phase::After => &m.after,
        Phase::Reversed => m.reversal.as_ref().unwrap(),
        Phase::Before => &m.before,
    }
}

#[test]
fn service_skew_must_fit_the_active_reading_and_every_cable_interval() {
    for (phase, reading, earlier, start) in [
        (Phase::After, "read-49-After", "read-49-Before", 120),
        (Phase::Reversed, "read-1-Reversed", "read-1-After", 170),
    ] {
        for late_trace in [false, true] {
            let mut i = example("reversal").unwrap();
            if late_trace {
                let trace = i
                    .traces
                    .iter_mut()
                    .find(|t| t.movement == "move-1" && t.phase == phase)
                    .unwrap();
                trace.segments[1].valid.start = start + 8;
                for test in i.field_tests.iter_mut().filter(|t| t.trace == trace.id) {
                    test.at = start + 10;
                }
            } else {
                let empty = i.readings.iter_mut().find(|r| r.id == earlier).unwrap();
                assert_eq!(empty.coverage, Coverage::VerifiedEmpty);
                empty.valid.end = start + 6;
                let active = i.readings.iter_mut().find(|r| r.id == reading).unwrap();
                active.valid.start = start + 7;
                active.skew = 1;
            }
            let index = i
                .service_tests
                .iter()
                .position(|t| t.movement == "move-1" && t.phase == phase)
                .unwrap();
            for (offset, skew, expected) in
                [(5, 0, Hold), (8, 1, Hold), (8, 0, Clear), (9, 1, Clear)]
            {
                i.service_tests[index].at = start + offset;
                i.service_tests[index].skew = skew;
                let r = evaluate(&i).unwrap();
                let step = checkpoint(&r, phase);
                assert_eq!(
                    [
                        step.old.decision,
                        step.new.decision,
                        step.continuity,
                        step.near,
                        step.far
                    ],
                    [Clear; 5]
                );
                assert_eq!(step.service, Some(expected));
                assert_eq!(r.decision, expected);
            }
        }
    }
}

#[test]
fn a_socket_cannot_have_two_simultaneous_cables_even_across_phases() {
    for (end, different, expected) in [(171, true, Block), (170, true, Clear), (171, false, Clear)]
    {
        let mut i = example("reversal").unwrap();
        for seg in &mut i.traces[0].segments {
            seg.valid.end = end;
        }
        if different {
            i.traces[0].segments[0].id = "temporary-cable".into();
        }
        let r = evaluate(&i).unwrap();
        assert_eq!(r.moves[0].before.continuity, expected);
        assert_eq!(checkpoint(&r, Phase::Reversed).continuity, expected);
        assert_eq!(r.moves[0].after.decision, Clear);
        assert_eq!(r.decision, expected);
    }
}

#[test]
fn a_reversal_trace_or_service_must_belong_to_a_planned_phase() {
    let mut i = example("reversal").unwrap();
    i.moves[0].reversal = None;
    let mut without_service = i.clone();
    without_service
        .service_tests
        .retain(|t| t.phase != Phase::Reversed);
    assert!(evaluate(&without_service).is_err());
    i.traces.retain(|t| t.phase != Phase::Reversed);
    i.field_tests
        .retain(|t| i.traces.iter().any(|r| r.id == t.trace));
    assert!(evaluate(&i).is_err());
    i.service_tests.retain(|t| t.phase != Phase::Reversed);
    // Independent observations can exist without a move plan.
    assert_eq!(evaluate(&i).unwrap().decision, Clear);
}

#[test]
fn optional_before_service_cannot_discard_a_measured_failure() {
    let mut i = example("baseline").unwrap();
    assert_eq!(evaluate(&i).unwrap().moves[0].before.service, None);
    i.service_tests.push(ServiceTest {
        id: "before-service".into(),
        phase: Phase::Before,
        port: i.moves[0].old.port.clone(),
        at: 105,
        ..i.service_tests[0].clone()
    });
    for (passed, expected) in [(Some(true), Clear), (None, Hold), (Some(false), Block)] {
        i.service_tests.last_mut().unwrap().passed = passed;
        let r = evaluate(&i).unwrap();
        assert_eq!(r.moves[0].before.service, Some(expected));
        assert_eq!(r.moves[0].after.decision, Clear);
        assert_eq!(r.decision, expected);
    }
}

#[test]
fn swapped_reading_and_endpoint_witnesses_establish_neither_permission_nor_exclusivity() {
    for (name, port, control) in [
        ("permitted-multihoming", 2, Clear),
        ("overlapping-identity", 1, Block),
    ] {
        let mut i = example(name).unwrap();
        assert_eq!(evaluate(&i).unwrap().overlaps[0].decision, control);
        i.readings
            .iter_mut()
            .find(|r| r.id == "read-8-Before")
            .unwrap()
            .witness = format!("proof-obs-{port}-Before-0");
        i.observations
            .iter_mut()
            .find(|o| o.id == "obs-8-Before-0")
            .unwrap()
            .witness = format!("source-read-{port}-Before");
        let r = evaluate(&i).unwrap();
        assert_eq!(r.overlaps[0].decision, Hold);
        assert_eq!(r.decision, Hold);
        let row = r
            .attachments
            .iter()
            .find(|a| a.evidence.observation == "obs-8-Before-0")
            .unwrap();
        assert_eq!(row.status, AttachmentStatus::CompetingRows);
    }
}

#[test]
fn planned_comparisons_require_distinct_proof_even_across_disjoint_phases() {
    let mut i = example("baseline").unwrap();
    i.readings
        .iter_mut()
        .find(|r| r.id == "read-50-After")
        .unwrap()
        .witness = "proof-obs-2-Before-0".into();
    i.observations
        .iter_mut()
        .find(|o| o.id == "obs-50-After-0")
        .unwrap()
        .witness = "source-read-2-Before".into();
    let r = evaluate(&i).unwrap();
    assert!(r.overlaps.is_empty());
    assert_eq!(r.moves[0].decision, Clear);
    assert_eq!(r.moves[1].before.old.decision, Hold);
    assert_eq!(r.moves[1].after.new.decision, Hold);
    assert_eq!(r.moves[1].after.service, Some(Hold));
    assert!(r.observed_changes.iter().all(|c| c.endpoint != "meter-v3"));
    assert_eq!(r.decision, Hold);
}

#[test]
fn deduplication_cannot_make_incompatible_roles_or_reused_proof_an_exact_match() {
    for (role, witness, expected) in [
        (Role::Phone, "another-proof", Hold),
        (Role::Direct, "source-read-50-After", Hold),
        (Role::Direct, "another-proof", Clear),
    ] {
        let mut i = example("baseline").unwrap();
        let original = i
            .observations
            .iter()
            .find(|o| o.id == "obs-50-After-0")
            .unwrap()
            .clone();
        i.observations.push(Observation {
            id: "corroboration".into(),
            role,
            witness: witness.into(),
            ..original
        });
        let r = evaluate(&i).unwrap();
        let target = &r.moves[1].after.new;
        assert_eq!(target.observed, target.expected);
        assert_eq!(target.decision, expected);
        assert_eq!(r.decision, expected);
        assert_eq!(
            r.sockets[49].phase_states[1].occupancy == Occupancy::Disputed,
            expected == Hold
        );
    }
}

#[test]
fn zero_port_deficit_requires_full_profile_and_socket_coverage() {
    for shorten_socket in [false, true] {
        let mut i = supply_case();
        i.replacements.clear();
        let whole = i.commitments[0].valid;
        i.profiles[0].valid = whole;
        i.sockets[50].valid = whole;
        let exact = evaluate(&i).unwrap();
        assert_eq!(exact.decision, Clear);
        assert_eq!(exact.reservations[0].watt_deficit, Some(0));
        assert_eq!(exact.reservations[0].mbps_deficit, Some(0));
        let middle = Window { start: 20, end: 45 };
        if shorten_socket {
            i.sockets[50].valid = middle;
        } else {
            i.profiles[0].valid = middle;
        }
        for (watts, mbps, watt_gap, mbps_gap, decision) in [
            (60, 1000, None, None, Hold),
            (45, 1000, Some(15), None, Block),
            (60, 900, None, Some(100), Block),
            (45, 900, Some(15), Some(100), Block),
        ] {
            i.profiles[0].watts = Some(watts);
            i.profiles[0].mbps = Some(mbps);
            let r = evaluate(&i).unwrap();
            assert_eq!(r.decision, decision);
            assert_eq!(r.reservations[0].watt_deficit, watt_gap);
            assert_eq!(r.reservations[0].mbps_deficit, mbps_gap);
        }
    }
}

#[test]
fn a_shortfall_requires_joint_socket_and_profile_evidence() {
    let mut i = supply_case();
    i.replacements.clear();
    i.sockets[50].valid = Window { start: 10, end: 30 };
    i.profiles[0].valid = Window { start: 30, end: 50 };
    i.profiles[0].watts = Some(45);
    i.profiles[0].mbps = Some(900);
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Hold);
    assert_eq!(r.reservations[0].watt_deficit, None);
    assert_eq!(r.reservations[0].mbps_deficit, None);
    let windows = &r.power[0].windows;
    assert_eq!(windows.len(), 2);
    assert_eq!(windows[0].known_demand_w, 60);
    assert_eq!(windows[0].deficit_w, Some(0));
    assert_eq!(windows[1].known_demand_w, 0);
    assert_eq!(windows[1].deficit_w, None);
    i.profiles[0].valid.start = 29;
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Block);
    assert_eq!(r.reservations[0].watt_deficit, Some(15));
    assert_eq!(r.reservations[0].mbps_deficit, Some(100));
}

fn disputed_load() -> Input {
    let mut i = supply_case();
    i.replacements.clear();
    for (id, socket, valid) in [
        ("second", 51, Window { start: 30, end: 41 }),
        ("later", 52, Window { start: 50, end: 60 }),
        ("elsewhere", 0, Window { start: 30, end: 41 }),
    ] {
        i.commitments.push(Claim {
            id: id.into(),
            port: i.sockets[socket].binding(),
            valid,
            ..i.commitments[0].clone()
        });
    }
    i.commitments[0].port.location = i.sockets[51].location.clone();
    i
}

#[test]
fn false_coordinates_only_hold_overlapping_competition_on_the_named_pool() {
    let mut i = disputed_load();
    for forged in [51, 0] {
        i.commitments[0].port.location = i.sockets[forged].location.clone();
        let r = evaluate(&i).unwrap();
        let bad = &r.reservations[0];
        assert_eq!(bad.decision, Block);
        assert_eq!(bad.pool, None);
        assert_eq!(bad.profile, None);
        assert_eq!(bad.watt_deficit, None);
        assert_eq!(bad.mbps_deficit, None);
        assert_eq!(r.reservations[1].decision, Hold);
        assert!(r.reservations[1].conflicting.is_empty());
        assert_eq!(r.reservations[2].decision, Clear);
        assert_eq!(r.reservations[3].decision, Clear);
        let pool = r.power.iter().find(|p| p.pool == "supply-2").unwrap();
        assert_eq!(pool.decision, Hold);
        assert_eq!(pool.affected_reservations, ["other-first", "other-second"]);
        let overlapping = pool
            .windows
            .iter()
            .find(|w| w.valid == i.commitments[1].valid)
            .unwrap();
        assert_eq!(overlapping.known_demand_w, 60);
        assert_eq!(overlapping.deficit_w, None);
        assert_eq!(pool.windows.last().unwrap().decision, Clear);
    }
    i.commitments[0].demand.watts = Some(0);
    let r = evaluate(&i).unwrap();
    assert_eq!(r.reservations[0].decision, Block);
    assert_eq!(r.reservations[1].decision, Clear);
}

#[test]
fn confirmed_claims_can_still_prove_a_deficit_beside_an_uncertain_load() {
    let mut i = disputed_load();
    i.commitments.push(Claim {
        id: "third".into(),
        port: i.sockets[53].binding(),
        ..i.commitments[1].clone()
    });
    let r = evaluate(&i).unwrap();
    let pool = r.power.iter().find(|p| p.pool == "supply-2").unwrap();
    let overlap = pool
        .windows
        .iter()
        .find(|w| w.valid == i.commitments[1].valid)
        .unwrap();
    assert_eq!(overlap.known_demand_w, 120);
    assert_eq!(overlap.deficit_w, Some(20));
    assert_eq!(overlap.decision, Block);
    assert_eq!(r.reservations[1].decision, Block);
    assert_eq!(r.reservations[4].decision, Block);
    assert_eq!(r.reservations[2].decision, Clear);
    assert_eq!(r.reservations[3].decision, Clear);
}

#[test]
fn disputed_replacement_mapping_does_not_charge_either_pool_as_verified() {
    let mut i = disputed_load();
    i.replacements = supply_case().replacements;
    // Even two matching claims cannot overrule the census incarnation.
    i.replacements[0].mappings[2].port = i.commitments[0].port.clone();
    i.sockets[0].pool = "supply-2".into();
    let r = evaluate(&i).unwrap();
    assert_eq!(r.reservations[0].decision, Block);
    assert_eq!(r.reservations[0].pool, None);
    assert_eq!(r.reservations[1].decision, Hold);
    assert_eq!(r.reservations[2].decision, Clear);
    assert_eq!(r.reservations[3].decision, Clear);
    let original = r.power.iter().find(|p| p.pool == "supply-2").unwrap();
    assert_eq!(original.windows[0].valid, Window { start: 10, end: 20 });
    assert_eq!(original.windows[0].known_demand_w, 0);
    assert_eq!(original.windows[0].decision, Hold);
    assert_eq!(original.windows[1].valid, i.commitments[3].valid);
    assert_eq!(original.windows[1].decision, Clear);
    let candidate = r
        .power
        .iter()
        .find(|p| p.pool == "candidate-supply")
        .unwrap();
    let overlap = candidate
        .windows
        .iter()
        .find(|w| w.valid == i.commitments[1].valid)
        .unwrap();
    assert_eq!(overlap.known_demand_w, 60);
    assert_eq!(overlap.deficit_w, None);
}
