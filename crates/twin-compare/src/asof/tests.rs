use super::*;
#[test]
fn cases_are_deterministic() {
    for &name in CASES {
        let mut input = example(name).unwrap();
        let report = evaluate(&input).unwrap();
        let expected = match name {
            "baseline" | "before-correction" | "simultaneous" | "reuse-boundary" => Verdict::Block,
            "permitted" | "after-correction" => Verdict::Clear,
            _ => Verdict::Hold,
        };
        assert_eq!(report.decision, expected, "{name}");
        assert_eq!(
            report,
            evaluate(&report.replay_input()).unwrap(),
            "replay {name}"
        );
        assert_eq!(report.next_evidence.is_some(), expected == Verdict::Hold);
        let ids: BTreeSet<_> = report.findings.iter().map(|f| &f.id).collect();
        assert_eq!(ids.len(), report.findings.len());
        assert!(ids.into_iter().all(|id| id.is_ascii() && id.len() <= 96));
        input.records.reverse();
        assert_eq!(report, evaluate(&input).unwrap(), "{name}");
    }
    assert!(example("unsupported").is_err());
}

fn row<'a>(input: &'a mut Input, id: &str) -> &'a mut Record {
    input.records.iter_mut().find(|r| r.id == id).unwrap()
}

fn interval<'a>(input: &'a mut Input, id: &str) -> &'a mut Window {
    match &mut row(input, id).observation {
        Observation::Membership { valid, .. } | Observation::Incarnation { valid, .. } => valid,
        _ => unreachable!(),
    }
}

#[test]
fn arrival_and_membership_are_distinct_from_selection() {
    let report = evaluate(&example("reuse-boundary").unwrap()).unwrap();
    assert_eq!(
        report.facts.owner_at_arrival.proven().unwrap().generation,
        1
    );
    assert_eq!(report.facts.incarnation.proven().unwrap().generation, 2);
    assert_eq!(report.facts.sampled_at, 20);
    assert_eq!(report.facts.membership.witnesses, ["pool"]);
    assert_eq!(report.facts.incarnation.witnesses, ["owner"]);

    let mut input = example("baseline").unwrap();
    interval(&mut input, "pool").from = 24;
    assert_eq!(evaluate(&input).unwrap().decision, Verdict::Block);
    *interval(&mut input, "pool") = Window {
        from: 21,
        until: 24,
    };
    let report = evaluate(&input).unwrap();
    assert_eq!(report.open_segments, ["membership", "return-control"]);
    assert!(report.facts.dispatch.proven().is_some());
    assert!(report.next_evidence.unwrap().contains("tick 24"));
}

#[test]
fn membership_cannot_establish_dispatch_or_copy_a_link() {
    let input = example("missing-dispatch").unwrap();
    let report = evaluate(&input).unwrap();
    assert!(report.facts.membership.proven().is_some());
    assert_eq!(report.facts.dispatch.status, Status::Unknown);
    assert_eq!(report.facts.return_control.status, Status::Unknown);
    assert!(!report.witnesses.iter().any(|r| r.id == "packet"));
    assert!(report.next_evidence.unwrap().starts_with("Proxy"));
}

#[test]
fn a_gap_between_matching_endpoints_keeps_attribution_open() {
    let mut input = example("baseline").unwrap();
    interval(&mut input, "owner").until = 26;
    assert_eq!(
        evaluate(&input).unwrap().facts.owner_at_return.status,
        Status::Unknown
    );
    let mut later = row(&mut input, "owner").clone();
    later.id = "later".into();
    input.records.push(later);
    *interval(&mut input, "later") = Window {
        from: 26,
        until: 27,
    };
    assert_eq!(evaluate(&input).unwrap().decision, Verdict::Block);
    interval(&mut input, "owner").until = 25;
    let report = evaluate(&input).unwrap();
    assert_eq!(
        report.facts.owner_at_return.proven(),
        report.facts.incarnation.proven()
    );
    assert_eq!(report.decision, Verdict::Hold);
    assert_eq!(report.open_segments[0], "incarnation");
}

#[test]
fn one_exchange_cannot_select_two_distinct_attempts() {
    let mut i = example("permitted").unwrap();
    let first = evaluate(&i).unwrap();
    let mut selection = row(&mut i, "bridge").clone();
    let mut reply = row(&mut i, "packet").clone();
    let mut second = i.query.attempt.clone();
    second.request = "ticket-8".into();
    selection.id = "rival".into();
    selection.known_at = 38;
    if let Observation::Dispatch { attempt, .. } = &mut selection.observation {
        *attempt = second.clone();
    }
    reply.id = "other-reply".into();
    reply.known_at = 38;
    if let Observation::ReturnControl {
        attempt,
        enforcement,
        ..
    } = &mut reply.observation
    {
        *attempt = second.clone();
        enforcement.action = Action::Discard;
    }
    i.records.extend([selection, reply]);
    assert_eq!(
        evaluate(&i).unwrap(),
        first,
        "the conflicting claim is learned later"
    );
    i.query.as_of = 38;
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Verdict::Hold);
    assert_eq!(r.facts.dispatch.status, Status::Conflict);
    assert_eq!(r.facts.dispatch.witnesses, ["bridge", "rival"]);
    assert_eq!(r, evaluate(&r.replay_input()).unwrap());
    i.records.reverse();
    assert_eq!(r, evaluate(&i).unwrap());
    let original = i.query.attempt.clone();
    i.query.attempt = second;
    assert_eq!(evaluate(&i).unwrap().decision, Verdict::Hold);
    for r in &mut i.records {
        match &mut r.observation {
            Observation::Dispatch { attempt, selection } if *attempt == i.query.attempt => {
                selection.link.exchange = "another-exchange".into()
            }
            Observation::ReturnControl { attempt, link, .. } if *attempt == i.query.attempt => {
                link.exchange = "another-exchange".into()
            }
            _ => {}
        }
    }
    assert_eq!(evaluate(&i).unwrap().decision, Verdict::Block);
    i.query.attempt = original;
    assert_eq!(evaluate(&i).unwrap().decision, Verdict::Clear);
}

#[test]
fn only_the_linked_qualified_packet_counts() {
    for variant in 0..11 {
        let mut input = example("baseline").unwrap();
        let packet = row(&mut input, "packet");
        let Observation::ReturnControl {
            attempt,
            link,
            packet: id,
            control,
            ..
        } = &mut packet.observation
        else {
            unreachable!()
        };
        match variant {
            0 => packet.scope.pool.push('2'),
            1 => packet.scope.service.push('2'),
            2 => packet.scope.tenant.push('2'),
            3 => packet.scope.address = Ipv4Addr::new(192, 0, 2, 42),
            4 => attempt.incident_at += 1,
            5 => link.member.generation += 1,
            6 => link.member.name.push('2'),
            7 => link.connection.push('2'),
            8 => link.exchange.push('2'),
            9 => id.push('2'),
            _ => control.push('2'),
        }
        let report = evaluate(&input).unwrap();
        assert_eq!(report.open_segments, ["return-control"], "{variant}");
        assert!(report.facts.return_control.witnesses.is_empty());
    }
}

#[test]
fn wrong_or_conflicting_bridges_withhold_the_affected_join() {
    for variant in 0..5 {
        let mut input = example("baseline").unwrap();
        let mut other = row(&mut input, "bridge").clone();
        other.id = "second-bridge".into();
        let Observation::Dispatch { attempt, selection } = &mut other.observation else {
            unreachable!()
        };
        match variant {
            0 => attempt.request.push('2'),
            1 => attempt.attempt += 1,
            2 => attempt.incident_at -= 1,
            3 => selection.at = 27,
            _ => selection.link.member.generation += 1,
        }
        if variant != 4 {
            input.records.retain(|r| r.id != "bridge");
        }
        input.records.push(other);
        let report = evaluate(&input).unwrap();
        assert_eq!(report.open_segments[0], "dispatch");
        assert_eq!(
            report.facts.dispatch.status,
            if variant == 4 {
                Status::Conflict
            } else {
                Status::Unknown
            }
        );
        assert_eq!(report.facts.return_control.status, Status::Unknown);
    }
}

#[test]
fn original_answer_survives_a_later_correction() {
    let mut input = example("after-correction").unwrap();
    let after = evaluate(&input).unwrap();
    assert_eq!(after.facts.return_control.witnesses, ["packet-second"]);
    input.query.as_of = 36;
    let before = evaluate(&input).unwrap();
    assert_eq!(before.facts.return_control.witnesses, ["packet"]);
    input.records.retain(|r| r.known_at <= 36);
    assert_eq!(before, evaluate(&input).unwrap());
    input.query.as_of = 32;
    assert_eq!(evaluate(&input).unwrap().open_segments, ["return-control"]);
    input.query.as_of = 33;
    assert_eq!(evaluate(&input).unwrap().decision, Verdict::Block);
    input.query.initially_suspected = Suspicion::WrongMember;
    assert_eq!(before.facts, evaluate(&input).unwrap().facts);
}

#[test]
fn repeated_and_disputed_observations_have_distinct_outcomes() {
    let agreed = evaluate(&example("simultaneous").unwrap()).unwrap();
    assert_eq!(
        agreed.facts.return_control.witnesses,
        ["packet", "packet-second"]
    );
    let mut input = example("conflict").unwrap();
    for tick in [33, 34] {
        row(&mut input, "packet-second").known_at = tick;
        let report = evaluate(&input).unwrap();
        assert_eq!(report.facts.return_control.status, Status::Conflict);
        assert_eq!(
            report.facts.return_control.witnesses,
            ["packet", "packet-second"]
        );
        assert_eq!(report.facts.dispatch, agreed.facts.dispatch);
    }
    let mut input = example("baseline").unwrap();
    let local = input.query.scope.clone();
    row(&mut input, "annex-owner").scope = local;
    let report = evaluate(&input).unwrap();
    assert_eq!(report.facts.incarnation.status, Status::Conflict);
    assert_eq!(report.decision, Verdict::Hold);
}

#[test]
fn malformed_evidence_and_unrelated_corrections_fail_closed() {
    for variant in 0..10 {
        let mut input = example("after-correction").unwrap();
        let revision = row(&mut input, "packet-second");
        match variant {
            0 => revision.source.push('2'),
            1 => revision.known_at = 33,
            2 => revision.supersedes = Some("absent".into()),
            3 => revision.id = "owner".into(),
            4 => revision.scope.realm.push('2'),
            5 => {
                if let Observation::ReturnControl { packet, .. } = &mut revision.observation {
                    packet.push('2');
                }
            }
            6 => input.query.scope.address = Ipv4Addr::UNSPECIFIED,
            7 => input.query.as_of = 25,
            8 => interval(&mut input, "pool").until = 21,
            _ => input.query.attempt.attempt = 0,
        }
        assert!(evaluate(&input).is_err(), "{variant}");
    }
    let input = example("baseline").unwrap();
    let mut value = serde_json::to_value(&input).unwrap();
    assert_eq!(input, serde_json::from_value(value.clone()).unwrap());
    value["records"][0]["observation"]["cached_verdict"] = serde_json::json!("clear");
    assert!(serde_json::from_value::<Input>(value).is_err());
}

#[test]
fn transitive_correction_provenance_replays_without_reviving_retired_votes() {
    let mut input = example("after-correction").unwrap();
    let old = evaluate(&input).unwrap();
    assert_eq!(old.provenance, [row(&mut input, "packet").clone()]);
    let mut third = row(&mut input, "packet-second").clone();
    third.known_at = 38;
    third.supersedes = Some(third.id.clone());
    third.id = "packet-third".into();
    if let Observation::ReturnControl { enforcement, .. } = &mut third.observation {
        enforcement.action = Action::Discard;
    }
    input.records.push(third);
    assert_eq!(old, evaluate(&input).unwrap());
    input.query.as_of = 38;
    let current = evaluate(&input).unwrap();
    assert_eq!(current.decision, Verdict::Block);
    assert_eq!(current.facts.return_control.witnesses, ["packet-third"]);
    assert_eq!(
        current
            .provenance
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ["packet", "packet-second"]
    );
    assert!(
        current
            .provenance
            .iter()
            .all(|r| !current.witnesses.contains(r))
    );
    let mut replay = current.replay_input();
    replay.records.reverse();
    assert_eq!(current, evaluate(&replay).unwrap());
    replay.query.as_of = 37;
    assert_eq!(old, evaluate(&replay).unwrap());
    replay.query.as_of = 36;
    assert_eq!(evaluate(&replay).unwrap().decision, Verdict::Block);
}

#[test]
fn contrary_dispatch_after_return_invalidates_a_prior_clear_only_when_known() {
    let mut input = example("permitted").unwrap();
    let prior = evaluate(&input).unwrap();
    let mut rival = row(&mut input, "bridge").clone();
    rival.id = "contrary".into();
    rival.source = "alternate-selector".into();
    rival.known_at = 38;
    if let Observation::Dispatch { selection, .. } = &mut rival.observation {
        selection.at = 27;
        selection.link.member.name = "other".into();
    }
    input.records.push(rival);
    assert_eq!(prior.decision, Verdict::Clear);
    assert_eq!(prior, evaluate(&input).unwrap());
    input.query.as_of = 38;
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Verdict::Hold);
    assert_eq!(report.facts.dispatch.status, Status::Conflict);
    assert_eq!(report.facts.dispatch.witnesses, ["bridge", "contrary"]);
    assert_eq!(report.facts.return_control.status, Status::Unknown);
    assert_eq!(report, evaluate(&report.replay_input()).unwrap());
    input.records.reverse();
    assert_eq!(report, evaluate(&input).unwrap());
}

#[test]
fn a_membership_gap_preserves_disputed_packet_observations_without_attribution() {
    let mut input = example("conflict").unwrap();
    input.records.retain(|r| r.id != "pool");
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Verdict::Hold);
    assert_eq!(report.facts.membership.status, Status::Unknown);
    assert_eq!(report.facts.return_control.status, Status::Unknown);
    assert!(report.facts.return_control.witnesses.is_empty());
    assert_eq!(report.facts.packet_observation.status, Status::Conflict);
    assert_eq!(
        report.facts.packet_observation.witnesses,
        ["packet", "packet-second"]
    );
    let control = report
        .findings
        .iter()
        .find(|f| f.stage == "return-control")
        .unwrap();
    assert!(control.reason.contains("disagree"));
    for id in &report.facts.packet_observation.witnesses {
        assert!(control.witnesses.contains(id));
        assert!(report.witnesses.iter().any(|r| r.id == *id));
    }
    assert_eq!(report, evaluate(&report.replay_input()).unwrap());
}
