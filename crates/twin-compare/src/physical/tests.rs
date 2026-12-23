use super::*;

#[test]
fn built_in_cases() {
    for name in CASES {
        let i = example(name).unwrap();
        let src = serde_json::to_vec_pretty(&i).unwrap();
        let report = evaluate(&i).unwrap();
        let out = serde_json::to_vec_pretty(&report).unwrap();
        println!(
            "{name} input {} report {} {:?}",
            src.len(),
            out.len(),
            report.decision
        );
        let expected = match *name {
            "baseline"
            | "reversal"
            | "limited"
            | "observed-move"
            | "observed-only"
            | "observed-reverse"
            | "permitted-multihoming" => Clear,
            "broken-trace" | "missing-reading" | "unknown-capacity" | "reversal-open"
            | "stale-field-test" | "stale-attachment" | "uncertain-clock" => Hold,
            _ => Block,
        };
        assert_eq!(report.decision, expected, "{name}");
        assert!(src.len() <= 512 * 1024 && out.len() <= 8 * 1024 * 1024);
        assert_eq!(i, serde_json::from_slice(&src).unwrap());
        assert_eq!(report, serde_json::from_slice(&out).unwrap());
    }
}

fn run(name: &str) -> Report {
    evaluate(&example(name).unwrap()).unwrap()
}

#[test]
fn one_socket_row_per_binding_and_separate_children() {
    let i = example("baseline").unwrap();
    let r = evaluate(&i).unwrap();
    let full = project(&i, &r, false).unwrap();
    let encoded = serde_json::to_vec(&full).unwrap();
    let reopened: Projection = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(full, reopened);
    assert_eq!(full.sockets.len(), 144);
    assert_eq!(
        full.sockets
            .iter()
            .map(|v| &v[0])
            .collect::<BTreeSet<_>>()
            .len(),
        144
    );
    assert_eq!(full.observations.len(), i.observations.len());
    assert!(full.sockets.iter().all(|v| v.len() == SOCKET_COLUMNS.len()));
    assert!(
        full.observations
            .iter()
            .all(|v| v.len() == OBSERVATION_COLUMNS.len())
    );
    assert_eq!(&full.sockets[0][1], "Direct");
    assert_eq!(&full.sockets[0][3], "2");
    assert_eq!(&full.sockets[2][1], "Empty");
    assert_eq!(&full.sockets[3][1], "Unobserved");
    assert_eq!(&full.sockets[4][1], "Transit");
    let children: Vec<_> = full
        .observations
        .iter()
        .filter(|o| o[0] == "port-001")
        .collect();
    assert_eq!(children.len(), 2);
    assert_eq!(children[0][6], "Phone");
    assert_eq!(children[1][6], "Downstream");
    assert_eq!(children[1][8], children[0][7]);
    assert_eq!(children[1][9], "unknown");
    assert!(r.sockets[4].phase_states[0].direct.is_empty());
    assert_eq!(r.sockets[4].phase_states[0].transit, ["phone-v1"]);
    for (socket, review) in full.sockets.iter().zip(&r.sockets) {
        assert_eq!(socket[0], review.port.socket);
        assert_eq!(socket[13], review.port.location.chassis);
        for (n, snap) in review.phase_states.iter().enumerate() {
            assert_eq!(socket[3 + n * 3], snap.observations.len().to_string());
        }
    }
}

#[test]
fn limited_view_recomputes_visibility_and_excludes_private_fields() {
    let mut i = example("limited").unwrap();
    let original = evaluate(&i).unwrap();
    let visible = project(&i, &original, true).unwrap();
    let private = project(&i, &original, false).unwrap();
    let redacted = serde_json::to_string(&visible).unwrap();
    let raw = serde_json::to_string(&private).unwrap();
    for private in [
        "hidden-owner-canary",
        "PRIVATE-LABEL",
        "198.51.100.99",
        "phone-v1",
        "port-001",
        "rack-north",
        "move-1",
        "proof-obs-1",
        "Clear",
    ] {
        assert!(raw.contains(private), "{private}");
        assert!(!redacted.contains(private), "{private}");
    }
    assert_eq!(visible.sockets.len(), 7);
    assert_eq!(visible.observations.len(), 4);
    assert_eq!(visible.sockets[0][3], "1");
    assert!(
        visible
            .sockets
            .iter()
            .all(|r| r[10..].iter().all(String::is_empty))
    );
    assert!(
        visible
            .observations
            .iter()
            .all(|r| r[7..].iter().all(String::is_empty))
    );
    for row in &visible.observations {
        assert!(visible.sockets.iter().any(|s| s[0] == row[0]));
        assert!(!row[3].is_empty() && !row[4].is_empty());
    }
    i.sockets.reverse();
    i.readings.reverse();
    i.observations.reverse();
    i.sockets[0].label = None;
    i.moves[0].owner = "new-private-owner".into();
    i.observations[0].address = Some("203.0.113.42".into());
    i.field_tests[0].passed = Some(false);
    let new = evaluate(&i).unwrap();
    assert_eq!(new.decision, Block);
    assert_eq!(visible, project(&i, &new, true).unwrap());
    assert!(project(&i, &original, true).is_err());
    i.permits.sockets.remove(0);
    let smaller = project(&i, &evaluate(&i).unwrap(), true).unwrap();
    assert_eq!(smaller.sockets, visible.sockets[1..]);
    assert!(smaller.observations.iter().all(|r| r[0] != "S0001"));
}

#[test]
fn input_and_review_are_bound_even_when_only_a_private_field_changed() {
    let mut i = example("baseline").unwrap();
    let mut r = evaluate(&i).unwrap();
    i.sockets[0].label = None;
    assert!(project(&i, &r, false).is_err());
    r = evaluate(&i).unwrap();
    r.sockets[0].phase_states[0].observations.clear();
    assert!(project(&i, &r, false).is_err());
}

#[test]
fn certified_empty_is_distinct_from_partial_transit_and_missing() {
    let mut i = example("baseline").unwrap();
    let new = i
        .readings
        .iter_mut()
        .find(|r| r.id == "read-49-Before")
        .unwrap();
    new.coverage = Coverage::Partial;
    assert_eq!(evaluate(&i).unwrap().moves[0].before.new.decision, Hold);
    let mut i = example("baseline").unwrap();
    i.observations[0].role = Role::Transit;
    assert_eq!(evaluate(&i).unwrap().moves[0].before.old.decision, Hold);
    let r = run("missing-reading");
    assert_eq!(r.moves[0].after.old.decision, Hold);
    assert_eq!(r.moves[0].after.new.decision, Clear);
}

#[test]
fn exact_sets_detect_permutation_without_count_change() {
    let r = run("equal-count-swap");
    for m in &r.moves {
        assert_eq!(m.after.new.observed.len(), m.after.new.expected.len());
        assert_eq!(m.after.new.missing.len(), 1);
        assert_eq!(m.after.new.unexpected.len(), 1);
        assert_eq!(m.after.new.decision, Block);
        assert_eq!(m.before.decision, Clear);
    }
    assert_eq!(r.moves[0].after.new.missing, ["terminal-v1"]);
    assert_eq!(r.moves[0].after.new.unexpected, ["meter-v3"]);
}

#[test]
fn overlap_requires_time_and_independent_authority() {
    let mut i = example("overlapping-identity").unwrap();
    let r = evaluate(&i).unwrap();
    assert_eq!(r.overlaps.len(), 1);
    assert_eq!(r.overlaps[0].decision, Block);
    i.exclusive.retain(|s| s != "phone-v1");
    assert_eq!(evaluate(&i).unwrap().decision, Hold);
    i.multihoming.push(Multihoming {
        endpoint: "phone-v1".into(),
        ports: vec![i.sockets[0].binding(), i.sockets[7].binding()],
        valid: Window {
            start: 80,
            end: 110,
        },
        witness: "explicit".into(),
    });
    assert_eq!(evaluate(&i).unwrap().decision, Clear);
    i.multihoming.clear();
    i.exclusive.push("phone-v1".into());
    let r = i
        .readings
        .iter_mut()
        .find(|r| r.id == "read-8-Before")
        .unwrap();
    r.valid = Window { start: 60, end: 80 };
    assert_eq!(evaluate(&i).unwrap().decision, Clear);
    i.readings
        .iter_mut()
        .find(|r| r.id == "read-8-Before")
        .unwrap()
        .skew = 1;
    assert_eq!(evaluate(&i).unwrap().decision, Hold);
}

#[test]
fn stale_or_wrong_identity_and_neighbor_test_never_close_the_move() {
    let mut i = example("baseline").unwrap();
    i.readings
        .iter_mut()
        .find(|r| r.id == "read-49-After")
        .unwrap()
        .valid
        .start = 119;
    assert_eq!(evaluate(&i).unwrap().moves[0].after.new.decision, Hold);
    let mut i = example("baseline").unwrap();
    i.readings[0].port.location.card = "changed".into();
    assert_eq!(evaluate(&i).unwrap().moves[0].before.old.decision, Block);
    let mut i = example("baseline").unwrap();
    i.sockets[0].member_verified = None;
    assert_eq!(evaluate(&i).unwrap().moves[0].resources, Hold);
    assert_eq!(run("wrong-field-test").moves[0].after.far, Block);
    assert_eq!(run("stale-field-test").moves[0].after.far, Hold);
}

#[test]
fn field_test_is_bound_to_measured_far_end_tester_authorization_and_skew() {
    for n in 0..7 {
        let mut i = example("baseline").unwrap();
        let t = &mut i.field_tests[3];
        match n {
            0 => t.measured_far = Some("wrong-end".into()),
            1 => t.expected_far = "wrong-end".into(),
            2 => t.port.location.chassis = "replaced".into(),
            3 => t.tester = "other".into(),
            4 => t.authorization = "other".into(),
            5 => t.skew = 5,
            _ => t.passed = Some(false),
        }
        assert_eq!(
            evaluate(&i).unwrap().moves[0].after.far,
            if n == 5 { Hold } else { Block }
        );
    }
}

#[test]
fn passive_trace_requires_complete_ordered_panel_and_circuit() {
    assert_eq!(run("broken-trace").moves[0].after.continuity, Hold);
    for n in 0..6 {
        let mut i = example("baseline").unwrap();
        let segments = &mut i.traces[1].segments;
        match n {
            0 => segments[1].to.jack = 2,
            1 => segments[2].circuit = "unrelated".into(),
            2 => segments[2].to.name = "another".into(),
            3 => segments.swap(0, 2),
            4 => segments[2].id = segments[0].id.clone(),
            _ => segments[1].valid.end = 130,
        }
        assert_ne!(evaluate(&i).unwrap().moves[0].after.continuity, Clear);
    }
}

#[test]
fn reversal_needs_fresh_identity_both_passive_ends_and_service() {
    let open = run("reversal-open");
    let step = open.moves[0].reversal.as_ref().unwrap();
    assert_eq!(step.far, Hold);
    assert_eq!(step.new.decision, Hold);
    assert_eq!(step.service, Some(Hold));
    for n in 0..5 {
        let mut i = example("reversal").unwrap();
        match n {
            0 => {
                i.readings
                    .iter_mut()
                    .find(|r| r.id == "read-1-Reversed")
                    .unwrap()
                    .valid
                    .start = 160
            }
            1 => {
                i.field_tests
                    .iter_mut()
                    .find(|r| r.id == "test-trace-move-1-Reversed-Near")
                    .unwrap()
                    .at = 122
            }
            2 => {
                i.field_tests
                    .iter_mut()
                    .find(|r| r.id == "test-trace-move-1-Reversed-Far")
                    .unwrap()
                    .at = 122
            }
            3 => {
                i.service_tests
                    .iter_mut()
                    .find(|s| s.phase == Phase::Reversed)
                    .unwrap()
                    .at = 130
            }
            _ => i.readings.retain(|r| r.id != "read-49-Reversed"),
        }
        assert_eq!(
            evaluate(&i).unwrap().moves[0]
                .reversal
                .as_ref()
                .unwrap()
                .decision,
            Hold
        );
    }
    let mut i = example("reversal").unwrap();
    i.service_tests[0].passed = Some(false);
    let r = evaluate(&i).unwrap();
    assert_eq!(r.moves[0].after.decision, Block);
    assert_eq!(r.moves[0].reversal.as_ref().unwrap().decision, Clear);
    assert_eq!(r.decision, Block);
}

#[test]
fn old_and_new_are_reserved_and_endpoints_of_intervals_are_half_open() {
    let mut i = example("shared-reservation").unwrap();
    let r = evaluate(&i).unwrap();
    assert_eq!(r.reservations[1].conflicting, ["other-competing"]);
    assert_eq!(r.reservations[5].conflicting, ["new-move-1"]);
    i.commitments[1].port = i.sockets[0].binding();
    assert_eq!(
        evaluate(&i).unwrap().reservations[0].conflicting,
        ["other-competing"]
    );
    i.commitments[1].valid = Window {
        start: 141,
        end: 156,
    };
    assert_eq!(evaluate(&i).unwrap().decision, Clear);
    i.commitments[1].valid.start = 140;
    assert_eq!(evaluate(&i).unwrap().decision, Block);
}

#[test]
fn candidate_limits_and_shared_domain_remain_separately_visible() {
    let r = run("replacement-limits");
    assert_eq!(r.reservations.len(), 5);
    assert_eq!(r.reservations[1].watt_deficit, Some(30));
    assert_eq!(r.reservations[3].watt_deficit, Some(20));
    assert_eq!(r.reservations[3].mbps_deficit, Some(9000));
    assert!(r.reservations[3].issues.iter().any(|s| s.contains("Optic")));
    assert!(
        r.reservations[3]
            .issues
            .iter()
            .any(|s| s.contains("Medium"))
    );
    assert_eq!(r.sockets[48].impacted_moves, ["move-1"]);
    assert_eq!(r.sockets[49].impacted_moves, ["move-2"]);
    let p = r
        .power
        .iter()
        .find(|p| p.pool == "candidate-supply")
        .unwrap();
    assert_eq!(p.affected_moves, ["move-1", "move-2"]);
    assert_eq!(p.affected_reservations.len(), 3);
    let peak = p.windows.iter().find(|w| w.decision == Block).unwrap();
    assert_eq!(peak.known_demand_w, 70);
    assert_eq!(peak.deficit_w, Some(25));
    assert_eq!(
        peak.owners,
        ["private-owner-1", "private-owner-2", "private-owner-3"]
    );
    assert_eq!(p.windows.first().unwrap().decision, Clear);
    assert_eq!(p.windows.last().unwrap().decision, Clear);
}

#[test]
fn unknown_load_never_creates_spare_capacity_or_hides_a_known_excess() {
    let mut i = example("baseline").unwrap();
    i.commitments[0].demand.watts = None;
    assert_eq!(evaluate(&i).unwrap().moves[0].resources, Hold);
    i.pools[3].watts = Some(49);
    assert_eq!(evaluate(&i).unwrap().moves[0].resources, Block);
    let mut i = example("baseline").unwrap();
    i.profiles[0].available = None;
    assert_eq!(evaluate(&i).unwrap().decision, Hold);
    i.profiles[0].available = Some(false);
    assert_eq!(evaluate(&i).unwrap().decision, Block);
}

#[test]
fn input_rejects_duplicate_physical_lanes_grants_and_unknown_fields() {
    let mut i = example("baseline").unwrap();
    i.sockets[1].location = i.sockets[0].location.clone();
    assert!(evaluate(&i).is_err());
    let mut i = example("baseline").unwrap();
    i.permits.sockets[1].public_ref = 1;
    assert!(evaluate(&i).is_err());
    let mut v = serde_json::to_value(example("baseline").unwrap()).unwrap();
    v["field_tests"][0]["trusted"] = serde_json::Value::Bool(true);
    assert!(serde_json::from_value::<Input>(v).is_err());
}

#[test]
fn invalid_evidence_cannot_publish_empty_or_timestamps() {
    for n in 0..7 {
        let mut i = example("baseline").unwrap();
        let r = i
            .readings
            .iter_mut()
            .find(|r| r.id == "read-3-Before")
            .unwrap();
        match n {
            0 => r.port.location = i.sockets[1].location.clone(),
            1 => i.sockets[2].member_verified = None,
            2 => r.witness.clear(),
            3 => r.skew = 16,
            4 => i.observations.push(Observation {
                id: "private-child".into(),
                reading: r.id.clone(),
                endpoint: "private-device".into(),
                role: Role::Direct,
                behind: None,
                address: None,
                witness: "private-proof".into(),
            }),
            5 => {
                r.coverage = Coverage::Partial;
                r.witness.clear();
            }
            _ => r.valid.end = 500,
        }
        let report = evaluate(&i).unwrap();
        assert_eq!(
            report.sockets[2].phase_states[0].occupancy,
            Occupancy::Disputed
        );
        let projection = project(&i, &report, true).unwrap();
        assert_eq!(&projection.sockets[2][1..4], ["Unobserved", "", "0"]);
        assert!(!projection.observations.iter().any(|v| v[0] == "S0003"));
    }
    let i = example("baseline").unwrap();
    let v = project(&i, &evaluate(&i).unwrap(), true).unwrap();
    assert_eq!(v.sockets[1][1], "Unobserved");
    assert_eq!(v.sockets[2][1], "Empty");
}

#[test]
fn simultaneous_empty_and_occupied_readings_invalidate_both_phases() {
    for (end, skew, expected) in [(150, 0, Block), (120, 1, Hold), (120, 0, Clear)] {
        let mut i = example("baseline").unwrap();
        let reading = i
            .readings
            .iter_mut()
            .find(|r| r.id == "read-49-Before")
            .unwrap();
        reading.valid.end = end;
        reading.skew = skew;
        let r = evaluate(&i).unwrap();
        assert_eq!(r.moves[0].before.new.decision, expected);
        assert_eq!(r.moves[0].after.new.decision, expected);
        assert_eq!(r.decision, expected);
        if expected != Clear {
            assert!(
                r.findings
                    .iter()
                    .any(|f| f.id == "ph-coverage-port-049" && f.verdict == expected)
            );
            let v = project(&i, &r, true).unwrap();
            assert_eq!(
                &v.sockets[5][1..7],
                ["Unobserved", "", "0", "Unobserved", "", "0"]
            );
        }
    }
}

#[test]
fn partial_power_evidence_preserves_a_known_shortfall_and_unobserved_tail() {
    let mut i = example("baseline").unwrap();
    i.pools[3].valid = Window {
        start: 100,
        end: 110,
    };
    i.pools[3].watts = Some(60);
    let r = evaluate(&i).unwrap();
    let p = r
        .power
        .iter()
        .find(|p| p.pool == "candidate-supply")
        .unwrap();
    assert_eq!(p.decision, Block);
    assert!(p.windows.iter().any(|w| w.valid.start == 100
        && w.valid.end == 110
        && w.deficit_w == Some(10)
        && w.decision == Block));
    assert!(p.windows.iter().any(|w| w.valid.start == 110
        && w.valid.end == 141
        && w.deficit_w.is_none()
        && w.decision == Hold));
    let mut i = example("baseline").unwrap();
    i.profiles[0].valid = Window {
        start: 100,
        end: 110,
    };
    i.profiles[0].watts = Some(10);
    let r = evaluate(&i).unwrap();
    assert_eq!(r.reservations[0].watt_deficit, Some(20));
    assert_eq!(r.reservations[0].decision, Block);
    assert!(
        r.reservations[0]
            .issues
            .iter()
            .any(|s| s.contains("interval"))
    );
}

#[test]
fn repeated_jack_or_simultaneously_reused_cable_blocks_continuity() {
    let mut i = example("baseline").unwrap();
    let segs = &mut i.traces[0].segments;
    let mut loopback = segs[1].clone();
    loopback.id = "loopback".into();
    loopback.link = Link::Cable;
    std::mem::swap(&mut loopback.from, &mut loopback.to);
    let mut repeat = segs[1].clone();
    repeat.id = "repeat".into();
    segs.insert(2, loopback);
    segs.insert(3, repeat);
    assert_eq!(evaluate(&i).unwrap().moves[0].before.continuity, Block);
    let mut i = example("baseline").unwrap();
    i.traces[2].segments[0].id = i.traces[0].segments[0].id.clone();
    let r = evaluate(&i).unwrap();
    assert_eq!(r.moves[0].before.continuity, Block);
    assert_eq!(r.moves[1].before.continuity, Block);
    let mut i = example("baseline").unwrap();
    i.traces[3].segments[0].id = i.traces[0].segments[0].id.clone();
    assert_eq!(evaluate(&i).unwrap().decision, Clear);
}

#[test]
fn incompatible_parent_incarnations_and_blank_optics_cannot_pass() {
    let mut i = example("baseline").unwrap();
    i.sockets[5].location.chassis = "other-chassis".into();
    assert!(evaluate(&i).is_err());
    i.sockets[5].location.chassis = i.sockets[0].location.chassis.clone();
    i.sockets[5].location.card = "other-card".into();
    assert!(evaluate(&i).is_err());
    i.sockets[5].valid = Window {
        start: 400,
        end: 410,
    };
    assert!(evaluate(&i).is_ok());
    let mut i = example("baseline").unwrap();
    i.profiles[0].optics = Some(vec![String::new()]);
    i.moves[1].demand.optic = Some(String::new());
    assert_eq!(evaluate(&i).unwrap().moves[1].resources, Hold);
}

fn sighting<'a>(r: &'a Report, id: &str) -> &'a AttachmentReview {
    r.attachments
        .iter()
        .find(|a| a.evidence.observation == id)
        .unwrap()
}

#[test]
fn observed_direction_uses_intervals_even_without_plans_or_with_reversed_rows() {
    for (name, from, to) in [
        ("observed-move", "port-002", "port-050"),
        ("observed-reverse", "port-050", "port-002"),
    ] {
        let mut i = example(name).unwrap();
        let r = evaluate(&i).unwrap();
        assert!(r.moves.is_empty());
        assert_eq!(r.attachments.len(), i.observations.len());
        assert_eq!(r.observed_moves.len(), 3);
        let m = r
            .observed_moves
            .iter()
            .find(|m| m.endpoint == "meter-v3")
            .unwrap();
        assert_eq!((&*m.from.port.socket, &*m.to.port.socket), (from, to));
        assert!(m.from.possible.end <= m.to.possible.start);
        assert_ne!(m.from.witnesses, m.to.witnesses);
        assert_eq!(m.from.witnesses.len(), 2);
        assert_eq!(m.from.confirmed, Some(m.from.valid));
        assert_eq!(m.from, sighting(&r, &m.from.observation).evidence);
        i.observations.reverse();
        i.readings.reverse();
        let reversed = evaluate(&i).unwrap();
        assert_eq!(r.observed_moves, reversed.observed_moves);
        assert_eq!(r.attachments, reversed.attachments);
    }
    assert_eq!(
        run("observed-move").observed_moves,
        run("wrong-field-test").observed_moves
    );
    let restored = run("reversal");
    let phone: Vec<_> = restored
        .observed_moves
        .iter()
        .filter(|m| m.endpoint == "phone-v1")
        .collect();
    assert_eq!(phone.len(), 2);
    assert_eq!(phone[0].from.port, phone[1].to.port);
    assert_eq!(phone[0].to.port, phone[1].from.port);
}

#[test]
fn transit_hops_only_prompt_forwarding_followup() {
    let mut i = example("observed-move").unwrap();
    let mut o = i
        .observations
        .iter()
        .find(|o| o.id == "obs-5-Before-0")
        .unwrap()
        .clone();
    o.id = "second-hop".into();
    o.witness = "second-hop-proof".into();
    o.reading = "read-8-Before".into();
    i.readings
        .iter_mut()
        .find(|r| r.id == o.reading)
        .unwrap()
        .coverage = Coverage::Enumerated;
    i.observations.push(o);
    let report = evaluate(&i).unwrap();
    for id in ["obs-5-Before-0", "second-hop"] {
        let a = sighting(&report, id);
        assert_eq!(a.status, AttachmentStatus::TransitCandidate);
        assert!(a.next.contains("forwarding domain"));
        assert!(
            !report
                .observed_moves
                .iter()
                .any(|m| m.from.observation == id || m.to.observation == id)
        );
    }
    assert_eq!(report.observed_moves.len(), 3);
    for o in &mut i.observations {
        if o.endpoint == "meter-v3" {
            o.role = Role::Transit;
        }
    }
    assert!(
        !evaluate(&i)
            .unwrap()
            .observed_moves
            .iter()
            .any(|m| m.endpoint == "meter-v3")
    );
}

#[test]
fn shared_phone_requires_independent_child_and_parent_evidence() {
    let r = run("observed-move");
    let phone = r
        .observed_moves
        .iter()
        .find(|m| m.role == Role::Phone)
        .unwrap();
    let child = r
        .observed_moves
        .iter()
        .find(|m| m.role == Role::Downstream)
        .unwrap();
    assert_eq!(child.behind.as_ref(), Some(&phone.endpoint));
    assert_eq!(child.from.port, phone.from.port);
    assert_eq!(child.to.port, phone.to.port);
    assert_ne!(child.from.observation, phone.from.observation);
    assert_eq!(child.from.witnesses.len(), 3);
    let r = run("overlapping-identity");
    assert_eq!(
        sighting(&r, "obs-1-Before-0").status,
        AttachmentStatus::ExclusiveConflict
    );
    assert_eq!(
        sighting(&r, "obs-1-Before-1").status,
        AttachmentStatus::CompetingRows
    );
    assert!(r.observed_moves.iter().all(|m| m.endpoint == "meter-v3"));
    let mut i = example("observed-move").unwrap();
    i.exclusive.retain(|id| id != "phone-v1");
    assert!(
        evaluate(&i)
            .unwrap()
            .observed_moves
            .iter()
            .all(|m| m.endpoint == "meter-v3")
    );
}

#[test]
fn possible_overlap_stale_clock_and_permitted_multihoming_have_distinct_outcomes() {
    use AttachmentStatus::*;
    for (name, status) in [
        ("uncertain-clock", PossibleOverlap),
        ("stale-attachment", StaleEvidence),
        ("permitted-multihoming", PermittedMultihoming),
    ] {
        let r = run(name);
        assert_eq!(sighting(&r, "obs-2-Before-0").status, status);
        assert!(!r.observed_moves.iter().any(|m| m.endpoint == "meter-v3"));
        assert!(r.observed_moves.iter().any(|m| m.endpoint == "phone-v1"));
    }
    let r = run("permitted-multihoming");
    assert!(
        sighting(&r, "obs-2-Before-0")
            .related
            .iter()
            .any(|s| s == "multi-meter-permit")
    );
    let mut i = example("permitted-multihoming").unwrap();
    i.sockets[7].member_verified = None;
    let r = evaluate(&i).unwrap();
    assert_eq!(r.overlaps[0].decision, Hold);
    assert_eq!(sighting(&r, "obs-8-Before-0").status, UnverifiedBinding);
    let mut i = example("observed-move").unwrap();
    i.readings
        .iter_mut()
        .find(|r| r.id == "read-2-Before")
        .unwrap()
        .skew = 15;
    let r = evaluate(&i).unwrap();
    let invalid = sighting(&r, "obs-2-Before-0");
    assert_eq!(invalid.status, UncertainClock);
    assert_eq!(invalid.evidence.confirmed, None);
    assert!(!r.observed_moves.iter().any(|m| m.endpoint == "meter-v3"));
}

#[test]
fn two_ordered_sightings_do_not_require_an_exclusive_attachment_claim() {
    let mut i = example("observed-only").unwrap();
    let r = evaluate(&i).unwrap();
    assert_eq!(r.observed_changes.len(), 3);
    assert!(r.observed_moves.is_empty());
    assert!(r.observed_changes.iter().all(|m| m.exclusive_move == Hold
        && m.from.possible.end <= m.to.possible.start
        && m.role != Role::Transit));
    let pair = r
        .observed_changes
        .iter()
        .find(|m| m.endpoint == "meter-v3")
        .unwrap();
    assert_eq!(pair.from.port.socket, "port-002");
    assert_eq!(pair.to.port.socket, "port-050");
    assert_eq!(pair.from.observation, "obs-2-Before-0");
    assert_eq!(pair.to.observation, "obs-50-After-0");
    i.observations.reverse();
    i.readings.reverse();
    assert_eq!(evaluate(&i).unwrap().observed_changes, r.observed_changes);
    i.exclusive.push("meter-v3".into());
    let declared = evaluate(&i).unwrap();
    assert_eq!(declared.observed_moves.len(), 1);
    assert_eq!(declared.observed_changes.len(), 3);
    assert_eq!(declared.observed_moves[0].endpoint, "meter-v3");
    for name in [
        "uncertain-clock",
        "stale-attachment",
        "permitted-multihoming",
    ] {
        let mut varied = example(name).unwrap();
        varied.exclusive.clear();
        assert!(
            evaluate(&varied)
                .unwrap()
                .observed_changes
                .iter()
                .all(|m| m.endpoint != "meter-v3"),
            "{name}"
        );
    }
}

#[test]
fn move_needs_exclusive_identity_consistent_role_and_independent_complete_readings() {
    use AttachmentStatus::*;
    for (k, expected) in [
        (0, MissingAuthority),
        (1, RoleChange),
        (2, UnverifiedBinding),
        (3, IncompleteCoverage),
        (4, CompetingRows),
        (5, UnverifiedBinding),
    ] {
        let mut i = example("observed-move").unwrap();
        let o = i
            .observations
            .iter_mut()
            .find(|o| o.id == "obs-2-Before-0")
            .unwrap();
        let r = i
            .readings
            .iter_mut()
            .find(|r| r.id == "read-2-Before")
            .unwrap();
        match k {
            0 => i.exclusive.retain(|s| s != "meter-v3"),
            1 => o.role = Role::Phone,
            2 => o.witness.clear(),
            3 => r.coverage = Coverage::Partial,
            4 => r.witness = "source-read-50-After".into(),
            _ => r.port.location.lane = 9,
        }
        let report = evaluate(&i).unwrap();
        assert_eq!(sighting(&report, "obs-2-Before-0").status, expected);
        assert!(
            !report
                .observed_moves
                .iter()
                .any(|m| m.endpoint == "meter-v3")
        );
    }
}

#[test]
fn adjacent_history_never_skips_an_intermediate_or_competing_reading() {
    let mut i = example("observed-move").unwrap();
    let mut r = i
        .readings
        .iter()
        .find(|r| r.id == "read-2-Before")
        .unwrap()
        .clone();
    r.id = "intermediate".into();
    r.witness = "middle-reading".into();
    r.port = i.sockets[7].binding();
    r.phase = Phase::After;
    r.valid = Window {
        start: 112,
        end: 115,
    };
    let mut o = i
        .observations
        .iter()
        .find(|o| o.id == "obs-2-Before-0")
        .unwrap()
        .clone();
    o.reading = r.id.clone();
    o.id = "middle".into();
    o.witness = "middle-device".into();
    i.observations.push(o);
    i.readings.push(r);
    let report = evaluate(&i).unwrap();
    let rows: Vec<_> = report
        .observed_moves
        .iter()
        .filter(|m| m.endpoint == "meter-v3")
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].to.port.socket, "port-008");
    assert_eq!(rows[1].from.port.socket, "port-008");
    i.readings.last_mut().unwrap().coverage = Coverage::Partial;
    assert!(
        !evaluate(&i)
            .unwrap()
            .observed_moves
            .iter()
            .any(|m| m.endpoint == "meter-v3")
    );
    let r = i.readings.last_mut().unwrap();
    r.coverage = Coverage::Enumerated;
    r.valid = Window {
        start: 125,
        end: 135,
    };
    let report = evaluate(&i).unwrap();
    assert!(
        !report
            .observed_moves
            .iter()
            .any(|m| m.endpoint == "meter-v3")
    );
    assert_eq!(
        sighting(&report, "middle").status,
        AttachmentStatus::ExclusiveConflict
    );
}
