use super::*;
use Verdict::{Block, Clear, Hold};

fn study(name: &str) -> Input {
    example(name).unwrap()
}
fn run(x: &Input) -> Report {
    evaluate(x).unwrap()
}
fn table<'a>(x: &'a mut Input, id: &str) -> &'a mut Policy {
    x.policies.iter_mut().find(|p| p.stage == id).unwrap()
}
fn instructions(t: &Trace) -> Vec<&Instruction> {
    t.steps
        .iter()
        .filter_map(|s| match &s.detail {
            Event::Instruction { instruction } => Some(instruction.as_ref()),
            _ => None,
        })
        .collect()
}
fn lookups(t: &Trace) -> Vec<&Lookup> {
    t.steps
        .iter()
        .filter_map(|s| match &s.detail {
            Event::Translation { lookup } => Some(lookup.as_ref()),
            _ => None,
        })
        .collect()
}
fn rule(x: &mut Input, stage: &str) -> Rule {
    table(x, stage).rules[0].clone()
}
fn control() -> Control {
    Control {
        direction: Direction::Forward,
        phase: None,
        stage: "out-exit".into(),
        rule: "out-exit-pass".into(),
        version: Some("v1".into()),
        action: Action::Permit,
        scope: Scope::Stage,
    }
}

#[test]
fn public_records_and_reports_round_trip_without_fixtures() {
    for name in CASES {
        let input = study(name);
        let raw = serde_json::to_vec(&input).unwrap();
        let json: Input = serde_json::from_slice(&raw).unwrap();
        assert_eq!(json, input);
        let report = run(&json);
        let restored: Report =
            serde_json::from_slice(&serde_json::to_vec(&report).unwrap()).unwrap();
        assert_eq!(report, restored);
        assert_eq!(report.revision, fingerprint(&input).unwrap());
        assert!(report.units > 0 && !report.worlds.is_empty());
    }
    assert!(example("unknown").is_err());
}

#[test]
fn both_transformations_change_both_ports_and_their_inverses() {
    for name in ["baseline", "paired"] {
        let x = study(name);
        let r = run(&x);
        assert_eq!(
            (r.forward.verdict, r.reverse.verdict, r.decision),
            (Clear, Clear, Clear)
        );
        assert_eq!(r.forward.actual_object.as_deref(), Some("worker"));
        assert_eq!(r.reverse.actual_object.as_deref(), Some("origin"));
        let w = &r.worlds[0];
        assert_eq!(w.forward.original, x.original);
        assert_eq!(w.forward.current, x.translated);
        assert_eq!(w.reverse.original, inverse(x.translated));
        assert_eq!(w.reverse.current, inverse(x.original));
        assert_eq!(
            w.reverse.sender.as_ref(),
            Some(&x.forward.terminal.required)
        );
        for t in [&w.forward, &w.reverse] {
            assert_eq!(lookups(t).len(), x.bindings.len());
            for l in lookups(t) {
                assert_eq!(
                    l.selected.as_ref().unwrap().generation,
                    l.required_generation
                );
                assert_eq!(l.verdict, Clear);
            }
            for pair in t.steps.windows(2) {
                assert_eq!(pair[0].after, pair[1].before);
            }
        }
        if name == "baseline" {
            let middle = Header {
                dst: x.translated.dst,
                dport: x.translated.dport,
                ..x.original
            };
            assert_eq!(
                w.forward
                    .steps
                    .iter()
                    .find(|s| s.stage == "out-first")
                    .unwrap()
                    .after,
                middle
            );
            assert_eq!(
                w.reverse
                    .steps
                    .iter()
                    .find(|s| s.stage == "back-first")
                    .unwrap()
                    .after,
                inverse(middle)
            );
        }
    }
}

#[test]
fn substitute_entirely_new_session_and_endpoints() {
    let mut x = study("paired");
    x.original = Header {
        src: [203, 0, 113, 73],
        sport: 53,
        dst: [192, 0, 2, 100],
        dport: 7001,
    };
    x.translated = Header {
        src: [192, 0, 2, 70],
        sport: 8080,
        dst: [198, 51, 100, 28],
        dport: 7050,
    };
    x.realm = "separate".into();
    x.session = "another".into();
    x.generation = 19;
    let state = &mut x.reverse.peer.inventory.as_mut().unwrap().records[0];
    state.original = x.original;
    state.translated = x.translated;
    state.session = x.session.clone();
    state.session_generation = x.generation;
    let endpoint = x.forward.terminal.endpoint.as_mut().unwrap();
    endpoint.address = x.translated.dst;
    endpoint.port = x.translated.dport;
    let endpoint = x.reverse.terminal.endpoint.as_mut().unwrap();
    endpoint.address = x.original.src;
    endpoint.port = x.original.sport;
    assert_eq!(run(&x).decision, Block);
    table(&mut x, "out-exit").rules[0].conditions.clear();
    let r = run(&x);
    assert_eq!(r.decision, Clear);
    assert_eq!(r.reverse.header, inverse(x.original));
    assert_eq!((r.session.as_str(), r.generation), ("another", 19));
}

#[test]
fn literal_matches_present_the_declared_coordinate_at_each_instruction() {
    let mut x = study("baseline");
    let r = run(&x);
    let w = &r.worlds[0];
    let i = instructions(&w.forward).pop().unwrap();
    assert_eq!(i.predicates[0].presented, x.original);
    assert_eq!(i.predicates[1].presented, x.translated);
    assert!(i.predicates.iter().all(|p| p.matched));
    table(&mut x, "out-exit").rules[0].conditions[1].basis = Basis::Original;
    let r = run(&x);
    let t = &r.worlds[0].forward;
    assert_eq!(r.forward.verdict, Block);
    assert!(!instructions(t).last().unwrap().matched);
    assert!(matches!(
        t.steps.last().unwrap().detail,
        Event::Default {
            action: Some(Action::Deny)
        }
    ));
    assert!(!r.worlds[0].reverse.started);
}

#[test]
fn reverse_current_header_changes_only_at_inverse_hooks() {
    let mut x = study("baseline");
    let before = inverse(x.translated);
    let after = inverse(x.original);
    for (stage, h) in [("back-entry", before), ("back-exit", after)] {
        table(&mut x, stage).rules[0].conditions = vec![Condition {
            basis: Basis::Current,
            src: Some(h.src),
            sport: Some(h.sport),
            dst: Some(h.dst),
            dport: Some(h.dport),
        }];
    }
    assert_eq!(run(&x).decision, Clear);
    table(&mut x, "back-exit").rules[0].conditions[0].basis = Basis::Original;
    let r = run(&x);
    assert_eq!(r.forward.verdict, Clear);
    assert_eq!(r.reverse.verdict, Block);
    let last = instructions(&r.worlds[0].reverse).pop().unwrap();
    assert_eq!(last.predicates[0].presented, before);
    assert!(!last.matched);
}

#[test]
fn sparse_call_log_return_and_known_parent_winner() {
    let x = study("child");
    let r = run(&x);
    let t = &r.worlds[0].forward;
    let ops = instructions(t);
    assert_eq!(
        ops.iter().map(|i| i.action).collect::<Vec<_>>(),
        vec![
            Action::Permit,
            Action::Call,
            Action::Log,
            Action::Return,
            Action::Deny
        ]
    );
    let caller = Pointer {
        chain: "main".into(),
        order: Some(90),
    };
    assert_eq!(ops[1].return_address.as_ref(), Some(&caller));
    assert_eq!(ops[2].stack, vec![caller.clone()]);
    assert_eq!(ops[3].continuation.as_ref(), Some(&caller));
    assert_eq!(ops[4].pointer, caller);
    assert!(ops[4].winner);
    assert_eq!(t.current, x.translated);
    assert_eq!(t.frontier.as_ref().unwrap().stop, Stop::Denied);
    assert_eq!(r.decision, Block);
}

#[test]
fn local_terminal_scope_and_independent_egress() {
    let mut x = study("local-allow");
    x.required_control = Some(Control {
        rule: "resume".into(),
        ..control()
    });
    let r = run(&x);
    assert_eq!(
        (r.packet, r.control, r.decision),
        (Block, Some(Clear), Block)
    );
    let t = &r.worlds[0].forward;
    assert_eq!(t.frontier.as_ref().unwrap().stage, "independent-exit");
    assert_eq!(
        instructions(t)
            .iter()
            .filter(|i| i.winner)
            .map(|i| i.identity.id.as_str())
            .collect::<Vec<_>>(),
        ["out-entry-pass", "resume", "egress-stop"]
    );
    let p = table(&mut x, "out-exit");
    p.rules
        .iter_mut()
        .find(|r| r.identity.id == "resume")
        .unwrap()
        .scope = Some(Scope::Chain);
    let r = run(&x);
    assert!(
        instructions(&r.worlds[0].forward)
            .iter()
            .any(|i| i.identity.id == "out-exit-pass")
    );
    assert_eq!(r.control, Some(Block));
}

#[test]
fn unavailable_nested_continuation_preserves_pending_suffix() {
    let mut x = study("recursion");
    x.required_control = Some(control());
    let r = run(&x);
    let t = &r.worlds[0].forward;
    assert_eq!((r.packet, r.control), (Hold, Some(Hold)));
    let f = t.frontier.as_ref().unwrap();
    assert_eq!(f.stop, Stop::Unsupported);
    assert_eq!(
        f.pending[0],
        Pointer {
            chain: "main".into(),
            order: Some(90)
        }
    );
    assert!(instructions(t).iter().any(|i| i.action == Action::Log));
    assert!(
        !instructions(t)
            .iter()
            .any(|i| i.identity.id == "out-exit-pass")
    );
}

#[test]
fn equivalent_branches_preserve_packet_and_differ_on_named_control() {
    let mut x = study("possible-match");
    let early = table(&mut x, "out-exit")
        .rules
        .iter_mut()
        .find(|r| r.order == 11)
        .unwrap();
    early.action = Action::Permit;
    early.scope = Some(Scope::Stage);
    let r = run(&x);
    assert_eq!(r.worlds.len(), 2);
    assert_eq!((r.packet, r.control, r.decision), (Clear, Some(Hold), Hold));
    let first = r.first_divergence.unwrap();
    assert_eq!(first.keys, ["in-group"]);
    assert_eq!(first.stage, "out-exit");
    assert_eq!(r.worlds[0].control, Some(Clear));
    assert_eq!(r.worlds[1].control, Some(Block));
    assert_eq!(
        r.worlds[1].control_proof.as_ref().unwrap().winners[0].id,
        "candidate"
    );
    assert!(first.last_common_step.is_some());
}

#[test]
fn independent_identity_and_predicate_choices_never_coalesce_winners() {
    let mut x = study("ambiguous-control");
    let r = run(&x);
    assert_eq!((r.packet, r.control, r.decision), (Clear, Some(Hold), Hold));
    assert_eq!(r.worlds.len(), 2);
    assert!(r.first_divergence.unwrap().next.contains("identity"));
    for w in &r.worlds {
        assert!(instructions(&w.forward).last().unwrap().matched);
        assert_eq!(w.reverse.verdict, Clear);
    }
    table(&mut x, "out-exit").rules[0].match_if = Some(Choice {
        key: "member".into(),
        value: true,
    });
    let r = run(&x);
    assert_eq!(r.worlds.len(), 4);
    assert_eq!(r.worlds.iter().filter(|w| w.decision == Clear).count(), 1);
    assert_eq!(r.worlds.iter().filter(|w| w.packet == Clear).count(), 2);
}

#[test]
fn common_choice_can_refute_a_joint_claim_while_each_predicate_varies() {
    let mut x = study("ambiguous-control");
    table(&mut x, "back-exit").rules[0].match_if = Some(Choice {
        key: "installed-version".into(),
        value: true,
    });
    let r = run(&x);
    assert_eq!(r.worlds.len(), 2);
    assert_eq!((r.packet, r.control, r.decision), (Hold, Some(Hold), Block));
    assert!(r.worlds.iter().all(|w| w.decision == Block));
}

#[test]
fn unknown_before_a_decisive_rule_is_forked_and_logs_remain_conditional() {
    let mut x = study("possible-match");
    let r = run(&x);
    assert_eq!(r.packet, Hold);
    assert_eq!(r.worlds[0].packet, Clear);
    assert_eq!(r.worlds[1].packet, Block);
    let earlier = table(&mut x, "out-exit")
        .rules
        .iter_mut()
        .find(|r| r.order == 11)
        .unwrap();
    earlier.action = Action::Log;
    earlier.scope = None;
    let r = run(&x);
    assert_eq!(r.packet, Clear);
    assert_eq!(r.control, Some(Clear));
    for w in &r.worlds {
        let logged = instructions(&w.forward)
            .iter()
            .any(|i| i.action == Action::Log && i.matched);
        assert_eq!(logged, w.choices["in-group"]);
    }
}

#[test]
fn outgoing_never_stands_in_for_an_incoming_table() {
    let r = run(&study("opposite"));
    assert_eq!(r.decision, Clear);
    let first = r.worlds[0].reverse.steps.first().unwrap();
    assert_eq!(first.location.attachment, Attachment::Incoming);
    assert!(
        matches!(&first.detail, Event::Attachment{applicable,excluded}
        if applicable == &["back-entry-table"] && excluded == &["opposite-table"])
    );
    let r = run(&study("missing-return"));
    assert_eq!((r.forward.verdict, r.reverse.verdict), (Clear, Hold));
    let f = r.worlds[0].reverse.frontier.as_ref().unwrap();
    assert_eq!(f.stage, "back-entry");
    assert!(f.next.contains("Incoming") && f.next.contains("default") && f.next.contains("right"));
    assert!(f.remaining_stages.contains(&"back-first".to_owned()));
    assert!(lookups(&r.worlds[0].reverse).is_empty());
}

#[test]
fn known_prefix_restricts_the_unknown_suffix_and_missing_default() {
    let mut x = study("baseline");
    let p = table(&mut x, "back-entry");
    p.complete = false;
    p.default = None;
    assert_eq!(run(&x).decision, Clear);
    table(&mut x, "back-entry").rules[0].phase = Some(Phase::Response);
    let r = run(&x);
    assert_eq!(r.decision, Hold);
    assert!(r.worlds[0].reverse.reason.contains("suffix"));
    table(&mut x, "back-entry").complete = true;
    let r = run(&x);
    assert!(r.worlds[0].reverse.reason.contains("default"));
    table(&mut x, "back-entry").default = Some(Action::Reject);
    let r = run(&x);
    assert_eq!(
        r.worlds[0].reverse.frontier.as_ref().unwrap().stop,
        Stop::Rejected
    );
}

#[test]
fn causal_takeover_requires_right_peer_policy_timeout_and_journal_order() {
    let x = study("takeover");
    let r = run(&x);
    assert_eq!(r.decision, Clear);
    let t = &r.worlds[0].reverse;
    for l in lookups(t) {
        assert_eq!(l.peer, "coral");
        assert_eq!(l.selection, Selection::Replica);
        assert_eq!(l.transfers.iter().filter(|c| c.usable).count(), 1);
        assert_eq!(l.selected.as_ref().unwrap().origin, "amber");
    }
    for (time, expected) in [
        (Some(99), Block),
        (Some(100), Hold),
        (Some(101), Clear),
        (Some(104), Hold),
        (Some(105), Block),
        (None, Hold),
    ] {
        let mut variant = x.clone();
        let event = &mut variant.transfers.as_mut().unwrap().records[0];
        event.at = time;
        event.learned = 106;
        let r = run(&variant);
        assert_eq!(
            (r.forward.verdict, r.reverse.verdict),
            (Clear, expected),
            "{time:?}"
        );
    }
    let mut absent = x.clone();
    absent.transfers = None;
    assert_eq!(run(&absent).decision, Hold);
    let mut incomplete = x.clone();
    let ledger = incomplete.transfers.as_mut().unwrap();
    ledger.complete = false;
    ledger.records.clear();
    assert_eq!(run(&incomplete).decision, Hold);
    let mut missing_owner = x.clone();
    missing_owner.reverse.peer.ownership = None;
    assert_eq!(run(&missing_owner).decision, Hold);
    let mut stale_revision = x.clone();
    stale_revision
        .reverse
        .peer
        .installed
        .as_mut()
        .unwrap()
        .revision = "v0".into();
    assert_eq!(run(&stale_revision).decision, Block);
    let mut elapsed = x;
    elapsed.bindings[0].expires = elapsed.reverse.at;
    assert_eq!(run(&elapsed).decision, Block);
}

#[test]
fn corresponding_generation_alone_never_establishes_transfer() {
    for variant in 0..7 {
        let mut x = study("takeover");
        let t = &mut x.transfers.as_mut().unwrap().records[1];
        match variant {
            0 => t.session_generation += 1,
            1 => t.generation += 1,
            2 => t.policy = "different".into(),
            3 => t.from = "another".into(),
            4 => t.to = "other".into(),
            5 => t.session = "foreign".into(),
            _ => t.binding = "independent".into(),
        }
        let r = run(&x);
        assert_eq!((r.forward.verdict, r.reverse.verdict), (Clear, Block));
        assert_eq!(r.worlds[0].reverse.current, inverse(x.translated));
        assert!(
            lookups(&r.worlds[0].reverse)[0]
                .transfers
                .iter()
                .all(|t| !t.usable)
        );
    }
}

#[test]
fn second_epoch_is_independent_and_an_earlier_inverse_can_survive() {
    let mut x = study("baseline");
    let mismatch = study("second-generation");
    x.reverse.peer.inventory.as_mut().unwrap().records[1].generation -= 1;
    assert_eq!(x, mismatch);
    let r = run(&mismatch);
    assert_eq!((r.forward.verdict, r.reverse.verdict), (Clear, Block));
    let first = &lookups(&r.worlds[0].reverse)[0];
    assert_eq!(first.binding, "two");
    assert!(first.complete && first.selected.is_none());
    let mut late = study("baseline");
    late.reverse.peer.inventory.as_mut().unwrap().records[0].generation += 1;
    let r = run(&late);
    let t = &r.worlds[0].reverse;
    assert_eq!(
        lookups(t).iter().map(|l| l.verdict).collect::<Vec<_>>(),
        [Clear, Block]
    );
    assert_eq!(t.frontier.as_ref().unwrap().stage, "back-second");
    assert_eq!(
        t.current,
        Header {
            dst: late.original.src,
            dport: late.original.sport,
            ..inverse(late.translated)
        }
    );
    late.reverse.peer.inventory.as_mut().unwrap().complete = false;
    assert_eq!(run(&late).decision, Hold);
    late.reverse.peer.inventory.as_mut().unwrap().complete = true;
    late.reverse.fallback = None;
    assert_eq!(run(&late).decision, Hold);
}

#[test]
fn witnessed_fallback_changes_owner_without_borrowing_state() {
    let mut x = study("fallback");
    let r = run(&x);
    assert_eq!(r.decision, Clear);
    let lookups = lookups(&r.worlds[0].reverse);
    assert_eq!(
        lookups.iter().map(|l| l.peer.as_str()).collect::<Vec<_>>(),
        ["coral", "amber", "amber"]
    );
    assert_eq!(lookups[0].verdict, Block);
    assert_eq!(lookups[1].selection, Selection::Fallback);
    x.reverse
        .fallback
        .as_mut()
        .unwrap()
        .peer
        .as_mut()
        .unwrap()
        .inventory = None;
    assert_eq!(run(&x).decision, Hold);
}

#[test]
fn existing_requires_an_active_epoch_even_with_valid_configuration() {
    let mut x = study("existing");
    let r = run(&x);
    assert_eq!(r.forward.verdict, Hold);
    assert!(!r.worlds[0].reverse.started);
    assert_eq!(r.worlds[0].forward.current, x.original);
    assert!(
        r.next_steps
            .iter()
            .any(|n| n.contains("generation 7") && n.contains("amber"))
    );
    x.forward.peer.inventory.as_mut().unwrap().complete = true;
    assert_eq!(run(&x).decision, Block);
    for s in &mut x.reverse.peer.inventory.as_mut().unwrap().records {
        s.created = 50;
    }
    let records = x.reverse.peer.inventory.as_ref().unwrap().records.clone();
    x.forward.peer.inventory.as_mut().unwrap().records = records;
    x.bindings.iter_mut().for_each(|b| b.configured = None);
    let r = run(&x);
    assert_eq!(r.decision, Clear);
    assert_eq!(
        (r.forward.phase, r.reverse.phase),
        (Phase::Request, Phase::Response)
    );
    x.forward.phase = Phase::Ack;
    table(&mut x, "out-entry").rules[0].phase = Some(Phase::Request);
    assert_eq!(run(&x).decision, Block);
}

#[test]
fn address_traversal_terminal_identity_and_substitution_are_independent() {
    let mut x = study("replacement");
    let r = run(&x);
    assert_eq!(
        (
            r.forward.traversal,
            r.forward.identity,
            r.reverse.verdict,
            r.packet
        ),
        (Clear, Block, Clear, Block)
    );
    assert_eq!(
        r.worlds[0].reverse.sender.as_ref().unwrap().incarnation,
        "worker.2"
    );
    let alternate = x
        .forward
        .terminal
        .endpoint
        .as_ref()
        .unwrap()
        .identity
        .clone()
        .unwrap();
    x.forward.terminal.substitutes.push(Identity {
        object: "unrelated".into(),
        ..alternate.clone()
    });
    assert_eq!(run(&x).decision, Block);
    x.forward.terminal.substitutes.push(alternate);
    assert_eq!(run(&x).decision, Clear);
    x.forward.terminal.endpoint.as_mut().unwrap().identity = None;
    let r = run(&x);
    assert_eq!(
        (r.forward.traversal, r.forward.identity, r.decision),
        (Clear, Hold, Hold)
    );
    assert!(!r.worlds[0].reverse.started);
    x.forward.terminal.endpoint.as_mut().unwrap().port += 1;
    assert_eq!(run(&x).forward.traversal, Block);
}

#[test]
fn only_highest_supported_witnesses_affect_their_leg() {
    let mut x = study("baseline");
    let boundary = x.reverse.at;
    x.reverse.peer.inventory.as_mut().unwrap().evidence.until = boundary;
    let r = run(&x);
    assert_eq!((r.forward.verdict, r.reverse.verdict), (Clear, Hold));
    x.reverse.peer.inventory.as_mut().unwrap().evidence.until += 1;
    assert_eq!(run(&x).decision, Clear);
    let cutoff = x.cutoff;
    let table = table(&mut x, "back-entry");
    table.evidence.learned = cutoff + 1;
    let r = run(&x);
    assert_eq!((r.forward.verdict, r.reverse.verdict), (Clear, Hold));
    x.cutoff += 1;
    assert_eq!(run(&x).decision, Clear);
    x.reverse.terminal.endpoint.as_mut().unwrap().evidence.from = boundary + 1;
    assert_eq!(run(&x).reverse.traversal, Hold);
}

#[test]
fn incompatible_records_hold_only_the_affected_execution() {
    let mut x = study("baseline");
    let i = x.reverse.peer.inventory.as_mut().unwrap();
    let mut other = i.records[1].clone();
    other.source = "another-state".into();
    other.translated.dport += 1;
    i.records.push(other);
    let r = run(&x);
    assert_eq!((r.forward.verdict, r.reverse.verdict), (Clear, Hold));
    assert_eq!(
        r.worlds[0].reverse.frontier.as_ref().unwrap().stop,
        Stop::Conflict
    );
    let mut x = study("baseline");
    let mut other = table(&mut x, "back-exit").clone();
    other.evidence.source = "contradiction".into();
    other.default = Some(Action::Permit);
    x.policies.push(other);
    let r = run(&x);
    assert_eq!(
        r.worlds[0].reverse.frontier.as_ref().unwrap().stop,
        Stop::Conflict
    );
    assert_eq!(lookups(&r.worlds[0].reverse).len(), 2);
    assert_eq!(r.forward.verdict, Clear);
}

#[test]
fn earlier_control_remains_known_across_an_unrelated_later_gap() {
    let mut x = study("missing-return");
    x.required_control = Some(control());
    let r = run(&x);
    assert_eq!((r.packet, r.control, r.decision), (Hold, Some(Clear), Hold));
    x.required_control.as_mut().unwrap().rule = "missing".into();
    let r = run(&x);
    assert_eq!(
        (r.packet, r.control, r.decision),
        (Hold, Some(Block), Block)
    );
    x.required_control = Some(Control {
        direction: Direction::Reverse,
        stage: "back-exit".into(),
        rule: "back-exit-pass".into(),
        ..control()
    });
    assert_eq!(run(&x).control, Some(Hold));
}

#[test]
fn reordering_independent_records_preserves_all_output_and_digests() {
    for name in CASES {
        let mut x = study(name);
        let r = run(&x);
        x.bindings.reverse();
        x.policies.reverse();
        x.policies.iter_mut().for_each(|p| p.rules.reverse());
        if let Some(j) = &mut x.transfers {
            j.records.reverse();
        }
        for leg in [&mut x.forward, &mut x.reverse] {
            leg.stages.reverse();
            leg.terminal.substitutes.reverse();
            if let Some(i) = &mut leg.peer.inventory {
                i.records.reverse();
            }
        }
        assert_eq!(run(&x), r, "case {name}");
    }
}

#[test]
fn catchall_input_keys_invalid_profiles_and_ambiguous_order_rejected() {
    for path in [
        "",
        "/forward",
        "/policies/0/rules/0",
        "/forward/terminal/endpoint",
        "/bindings/0",
    ] {
        let mut raw = serde_json::to_value(study("baseline")).unwrap();
        let item = raw.pointer_mut(path).unwrap().as_object_mut().unwrap();
        item.insert("outcome".into(), serde_json::Value::Bool(true));
        assert!(serde_json::from_value::<Input>(raw).is_err(), "{path}");
    }
    for mutation in 0..15 {
        let mut x = study("baseline");
        match mutation {
            0 => x.original.src = [10, 1, 2, 3],
            1 => x.translated.sport = 0,
            2 => x.session = "non id".into(),
            3 => x.bindings.clear(),
            4 => x.forward.stages.clear(),
            5 => x.reverse.at = x.forward.at - 1,
            6 => x.cutoff = 86_400,
            7 => x.forward.stages[1].order = x.forward.stages[0].order,
            8 => x.forward.stages[1].binding = Some("absent".into()),
            9 => x.forward.stages[1].location.device = "elsewhere".into(),
            10 => x.forward.phase = Phase::Response,
            11 => x.policies[0].rules[0].scope = Some(Scope::Path),
            12 => x.policies[0].rules[0].target = Some("child".into()),
            13 => {
                let duplicate = rule(&mut x, "out-entry");
                table(&mut x, "out-entry").rules.push(duplicate);
            }
            _ => {
                x.policies[0].rules[0].conditions.push(Condition {
                    basis: Basis::Original,
                    src: None,
                    dst: None,
                    sport: None,
                    dport: None,
                });
            }
        }
        assert!(evaluate(&x).is_err(), "mutation {mutation}");
    }
}

#[test]
fn finite_world_limit_is_checked_before_evaluation() {
    let mut x = study("baseline");
    for i in 0..5 {
        let mut next = rule(&mut x, "out-entry");
        next.identity.id = format!("extra-{i}");
        next.order = i;
        next.action = Action::Log;
        next.scope = None;
        next.match_if = Some(Choice {
            key: format!("choice-{i}"),
            value: true,
        });
        table(&mut x, "out-entry").rules.push(next);
    }
    assert!(evaluate(&x).is_err());
    table(&mut x, "out-entry").rules.pop();
    let r = run(&x);
    assert_eq!(r.worlds.len(), 16);
    assert!(r.worlds.iter().all(|w| w.packet == Clear));
}

#[test]
fn caller_resume_after_implicit_end_and_tail_jump() {
    let mut x = study("child");
    let p = table(&mut x, "out-exit");
    p.rules.retain(|r| r.action != Action::Return);
    let r = run(&x);
    assert_eq!(r.decision, Block);
    assert!(r.worlds[0].forward.steps.iter().any(|s| matches!(
        &s.detail,
        Event::ChainEnd {
            continuation: Some(Pointer {
                order: Some(90),
                ..
            }),
            ..
        }
    )));
    let p = table(&mut x, "out-exit");
    p.rules
        .iter_mut()
        .find(|r| r.action == Action::Call)
        .unwrap()
        .action = Action::Jump;
    p.default = Some(Action::Permit);
    let r = run(&x);
    assert_eq!(r.decision, Clear);
    assert!(
        instructions(&r.worlds[0].forward)
            .iter()
            .all(|r| r.action != Action::Deny)
    );
}

#[test]
fn post_cut_evidence_cannot_change_any_previous_report_bytes() {
    let mut x = study("takeover");
    let prior = serde_json::to_vec(&run(&x)).unwrap();
    let mut future = x.policies[0].clone();
    future.evidence.learned = x.cutoff + 1;
    future.rules[0].match_if = Some(Choice {
        key: "invisible".into(),
        value: true,
    });
    x.policies.push(future);
    let j = x.transfers.as_mut().unwrap();
    let mut event = j.records[0].clone();
    event.learned = x.cutoff + 1;
    event.generation += 1;
    j.records.push(event);
    assert_eq!(prior, serde_json::to_vec(&run(&x)).unwrap());
}

#[test]
fn future_placement_and_state_leave_exactly_the_withheld_frontier() {
    let mut later = study("takeover");
    let mut withheld = later.clone();
    let future = later.cutoff + 1;
    later.forward.stages[3].evidence.as_mut().unwrap().learned = future;
    withheld.forward.stages[3].evidence = None;
    withheld.forward.stages[3].reachable = None;
    later
        .reverse
        .terminal
        .endpoint
        .as_mut()
        .unwrap()
        .evidence
        .learned = future;
    withheld.reverse.terminal.endpoint = None;
    later.reverse.peer.ownership.as_mut().unwrap().learned = future;
    withheld.reverse.peer.ownership = None;
    later
        .reverse
        .peer
        .installed
        .as_mut()
        .unwrap()
        .evidence
        .learned = future;
    withheld.reverse.peer.installed = None;
    later
        .reverse
        .peer
        .inventory
        .as_mut()
        .unwrap()
        .evidence
        .learned = future;
    withheld.reverse.peer.inventory = None;
    later.reverse.fallback.as_mut().unwrap().evidence.learned = future;
    withheld.reverse.fallback = None;
    later.transfers.as_mut().unwrap().evidence.learned = future;
    withheld.transfers = None;
    let r = run(&later);
    assert_eq!(r, run(&withheld));
    assert_eq!(
        r.worlds[0].forward.frontier.as_ref().unwrap().stage,
        "out-route"
    );
    assert_eq!(r.decision, Hold);
    later.bindings[0].configured.as_mut().unwrap().learned = future;
    withheld.bindings[0].configured = None;
    assert_eq!(run(&later), run(&withheld));
    later.cutoff = future;
    assert_eq!(run(&later).decision, Clear);
}

#[test]
fn an_expired_epoch_stays_expired_even_if_fallback_is_unobserved() {
    let mut x = study("baseline");
    x.bindings[1].expires = x.reverse.at;
    x.reverse.fallback = None;
    let r = run(&x);
    assert_eq!((r.forward.verdict, r.reverse.verdict), (Clear, Block));
    assert!(r.worlds[0].reverse.reason.contains("expired"));
}

#[test]
fn changing_only_one_endpoint_leaves_the_other_endpoint_intact() {
    for part in [Part::Source, Part::Destination] {
        let mut x = study("paired");
        x.bindings[0].part = part;
        if part == Part::Source {
            x.translated.dst = x.original.dst;
            x.translated.dport = x.original.dport;
            let terminal = x.forward.terminal.endpoint.as_mut().unwrap();
            terminal.address = x.original.dst;
            terminal.port = x.original.dport;
        } else {
            x.translated.src = x.original.src;
            x.translated.sport = x.original.sport;
        }
        table(&mut x, "out-exit").rules[0].conditions.clear();
        x.reverse.peer.inventory.as_mut().unwrap().records[0].translated = x.translated;
        let r = run(&x);
        assert_eq!(r.decision, Clear);
        assert_eq!(r.worlds[0].forward.current, x.translated);
        assert_eq!(r.worlds[0].reverse.current, inverse(x.original));
    }
}

#[test]
fn optional_fresh_sequence_reuses_exact_epochs_without_early_data() {
    let pair = run(&study("baseline"));
    assert!(pair.sequence.is_empty() && pair.establishment.is_none() && pair.exchange.is_none());
    let x = study("exchange");
    let r = run(&x);
    assert_eq!(
        (r.packet, r.establishment, r.exchange, r.decision),
        (Clear, Some(Clear), Some(Clear), Clear)
    );
    assert_eq!(
        r.sequence
            .iter()
            .map(|s| (s.direction, s.phase, s.at))
            .collect::<Vec<_>>(),
        [
            (Direction::Forward, Phase::Ack, 105),
            (Direction::Forward, Phase::Request, 106),
            (Direction::Reverse, Phase::Response, 108),
        ]
    );
    let w = &r.worlds[0];
    assert_eq!(w.traces().count(), 5);
    for t in &w.sequence {
        assert!(t.started);
        assert_eq!(
            t.actual,
            if t.direction == Direction::Forward {
                r.forward.actual.clone()
            } else {
                r.reverse.actual.clone()
            }
        );
        for l in lookups(t) {
            assert_ne!(l.selection, Selection::Create);
            let selected = l.selected.as_ref().unwrap();
            assert_eq!(selected.created, x.forward.at);
            assert_eq!(selected.session_generation, x.generation);
            assert_eq!(selected.session, x.session);
            assert_eq!(selected.generation, l.required_generation);
        }
    }
}

#[test]
fn every_terminal_failure_prevents_later_packets_and_preserves_earlier_phases() {
    for (n, phase) in [
        Phase::Syn,
        Phase::SynAck,
        Phase::Ack,
        Phase::Request,
        Phase::Response,
    ]
    .into_iter()
    .enumerate()
    {
        let mut x = study("exchange");
        let table_id = if matches!(phase, Phase::SynAck | Phase::Response) {
            "back-entry"
        } else {
            "out-entry"
        };
        let mut guard = rule(&mut x, table_id);
        guard.identity.id = "phase-stop".into();
        guard.identity.source = "phase-stop-source".into();
        guard.order = 8;
        guard.phase = Some(phase);
        guard.action = Action::Deny;
        guard.scope = Some(Scope::Path);
        table(&mut x, table_id).rules.push(guard);
        let r = run(&x);
        let w = &r.worlds[0];
        for (i, t) in w.traces().enumerate() {
            assert_eq!(t.started, i <= n);
            assert_eq!(t.traversal, if i < n { Clear } else { Block });
            if i > n {
                assert!(t.steps.is_empty());
                assert_eq!(t.frontier.as_ref().unwrap().stop, Stop::Dependent);
            }
        }
        assert_eq!(r.establishment, Some(if n < 3 { Block } else { Clear }));
        assert_eq!(r.packet, if n < 2 { Block } else { Clear });
        assert_eq!(r.exchange, Some(Block));
    }
}

#[test]
fn named_obligation_targets_one_selected_phase_only() {
    let mut x = study("response-policy");
    let r = run(&x);
    assert_eq!(
        (r.packet, r.control, r.establishment, r.exchange, r.decision),
        (Clear, Some(Clear), Some(Clear), Some(Block), Block)
    );
    assert_eq!(r.sequence[1].verdict, Clear);
    assert_eq!(r.sequence[2].verdict, Block);
    let t = &r.worlds[0].sequence[2];
    assert_eq!(t.current, inverse(x.original));
    assert_eq!(
        instructions(t).last().unwrap().identity.id,
        "response-guard"
    );
    x.required_control.as_mut().unwrap().phase = None;
    assert_eq!(run(&x).control, Some(Block));
    x.required_control.as_mut().unwrap().phase = Some(Phase::Request);
    assert!(evaluate(&x).is_err());
}

#[test]
fn later_revision_unknown_forks_only_after_an_established_handshake() {
    let mut x = study("exchange");
    let at = x.sequence.as_ref().unwrap().response_at;
    let mut replacement = table(&mut x, "back-exit").clone();
    table(&mut x, "back-exit").evidence.until = at;
    replacement.revision = "later".into();
    replacement.evidence.from = at;
    replacement.evidence.source = "later-source".into();
    replacement.rules[0].match_if = Some(Choice {
        key: "later-condition".into(),
        value: true,
    });
    x.policies.push(replacement);
    let r = run(&x);
    assert_eq!(r.worlds.len(), 2);
    assert_eq!(
        (r.packet, r.establishment, r.exchange),
        (Clear, Some(Clear), Some(Hold))
    );
    let d = r.first_divergence.unwrap();
    assert_eq!(
        (d.packet_index, d.phase, d.direction),
        (4, Phase::Response, Direction::Reverse)
    );
    assert_eq!(d.keys, ["later-condition"]);
    assert_eq!(r.worlds[0].sequence[1], r.worlds[1].sequence[1]);
    assert_eq!(r.worlds[0].sequence[2].verdict, Block);
    assert_eq!(r.worlds[1].sequence[2].verdict, Clear);
}

#[test]
fn later_generation_mismatch_is_local_and_no_binding_is_recreated() {
    let mut x = study("exchange");
    x.sequence
        .as_mut()
        .unwrap()
        .reverse_peer
        .inventory
        .as_mut()
        .unwrap()
        .records[0]
        .generation += 1;
    let r = run(&x);
    assert_eq!(
        (r.packet, r.establishment, r.exchange),
        (Clear, Some(Clear), Some(Block))
    );
    let w = &r.worlds[0];
    assert_eq!(
        w.sequence[2].frontier.as_ref().unwrap().stage,
        "back-second"
    );
    assert_eq!(w.sequence[1].verdict, Clear);
    x.sequence.as_mut().unwrap().forward_peer.inventory = None;
    let r = run(&x);
    assert_eq!(
        (r.packet, r.establishment, r.exchange),
        (Clear, Some(Hold), Some(Hold))
    );
    assert!(!r.worlds[0].sequence[1].started);
}

#[test]
fn tied_packet_clocks_preserve_protocol_order_but_reversed_or_foreign_inputs_fail() {
    let mut x = study("exchange");
    x.reverse.at = x.forward.at;
    let q = x.sequence.as_mut().unwrap();
    q.ack_at = x.forward.at;
    q.request_at = x.forward.at;
    q.response_at = x.forward.at;
    let r = run(&x);
    assert_eq!(r.exchange, Some(Clear));
    assert!(r.worlds[0].traces().all(|t| t.at == x.forward.at));
    let q = x.sequence.as_mut().unwrap();
    q.ack_at += 1;
    assert!(evaluate(&x).is_err());
    let mut y = study("exchange");
    y.sequence.as_mut().unwrap().forward_peer.id = "alien".into();
    assert!(evaluate(&y).is_err());
    let mut existing = study("existing");
    existing.sequence = study("exchange").sequence;
    assert!(evaluate(&existing).is_err());
}

#[test]
fn public_paired_exchange_shape_carries_one_live_epoch_through_all_five_phases() {
    let example = study("paired-exchange");
    let mut json = serde_json::to_value(study("paired")).unwrap();
    let mut active = json["forward"]["peer"].clone();
    active["inventory"] = json["reverse"]["peer"]["inventory"].clone();
    json["sequence"] = serde_json::json!({
        "ack_at": 105,
        "request_at": 106,
        "response_at": 108,
        "forward_peer": active,
        "reverse_peer": json["reverse"]["peer"].clone(),
    });
    let manual: Input = serde_json::from_value(json).unwrap();
    for x in [example, manual] {
        let r = run(&x);
        assert_eq!(r.exchange, Some(Clear));
        assert_eq!(r.sequence.len(), 3);
        assert_eq!(x.bindings.len(), 1);
        assert_eq!(x.bindings[0].part, Part::Both);
        for t in r.worlds[0].traces() {
            let l = lookups(t);
            assert_eq!(l.len(), 1);
            let state = l[0].selected.as_ref().unwrap();
            assert_eq!(state.generation, x.bindings[0].generation);
            assert_eq!(state.created, x.forward.at);
            assert_eq!(state.session_generation, x.generation);
        }
    }
}

#[test]
fn delivery_substitution_is_not_an_endpoint_transport_state_bridge() {
    let mut x = study("exchange");
    let alternate = Identity {
        object: "origin".into(),
        incarnation: "origin.2".into(),
    };
    x.reverse.terminal.endpoint.as_mut().unwrap().identity = Some(alternate.clone());
    x.reverse.terminal.substitutes.push(alternate);
    let r = run(&x);
    assert_eq!(r.reverse.actual.as_deref(), Some("origin.2"));
    assert_eq!(
        (
            r.reverse.identity,
            r.packet,
            r.establishment,
            r.exchange,
            r.decision
        ),
        (Clear, Clear, Some(Hold), Some(Hold), Hold)
    );
    assert!(
        r.worlds[0]
            .sequence
            .iter()
            .all(|t| !t.started && t.steps.is_empty() && t.sender.is_none())
    );
    let f = r.worlds[0].sequence[0].frontier.as_ref().unwrap();
    assert_eq!(f.boundary, Boundary::Sender);
    assert!(f.reason.contains("continuity"));
    // A substituted worker receives the *first* segment of a fresh
    // connection and remains the same responder in all later phases.
    let mut x = study("exchange");
    let replacement = Identity {
        object: "worker".into(),
        incarnation: "worker.2".into(),
    };
    x.forward.terminal.endpoint.as_mut().unwrap().identity = Some(replacement.clone());
    x.forward.terminal.substitutes.push(replacement.clone());
    let r = run(&x);
    assert_eq!(r.exchange, Some(Clear));
    assert_eq!(r.worlds[0].reverse.sender.as_ref(), Some(&replacement));
    assert_eq!(r.worlds[0].sequence[2].sender.as_ref(), Some(&replacement));
}

#[test]
fn receiver_lease_cannot_be_borrowed_for_a_later_transmission() {
    let mut x = study("baseline");
    x.forward.terminal.endpoint.as_mut().unwrap().evidence.until = 102;
    let r = run(&x);
    assert_eq!((r.forward.verdict, r.reverse.verdict), (Clear, Hold));
    assert!(!r.worlds[0].reverse.started);
    assert!(r.worlds[0].reverse.reason.contains("transmission"));
    for (until, first_unstarted) in [(105, 0), (106, 1)] {
        let mut y = study("exchange");
        y.reverse.terminal.endpoint.as_mut().unwrap().evidence.until = until;
        let r = run(&y);
        assert_eq!(r.packet, Clear);
        assert!(
            r.worlds[0].sequence[..first_unstarted]
                .iter()
                .all(|t| t.started)
        );
        assert!(
            r.worlds[0].sequence[first_unstarted..]
                .iter()
                .all(|t| !t.started)
        );
        assert_eq!(r.exchange, Some(Hold));
    }
}

#[test]
fn active_state_collision_prevents_duplicate_fresh_epoch_creation() {
    let mut x = study("baseline");
    x.forward.peer.inventory = x.reverse.peer.inventory.clone();
    assert_eq!(run(&x).decision, Clear);
    let i = x.forward.peer.inventory.as_mut().unwrap();
    i.records[0].created = 90;
    i.records[0].translated.dport += 1;
    let r = run(&x);
    assert_eq!(
        (r.forward.verdict, r.reverse.verdict, r.decision),
        (Hold, Hold, Hold)
    );
    assert_eq!(
        r.worlds[0].forward.frontier.as_ref().unwrap().stop,
        Stop::Conflict
    );
    let l = lookups(&r.worlds[0].forward)[0];
    assert_eq!(l.inventory.as_deref(), Some("reverse-inventory"));
    assert!(l.selected.is_none() && l.reason.contains("conflicts"));
    assert_eq!(r.worlds[0].forward.current, x.original);
    assert!(!r.worlds[0].reverse.started);
    x.forward.peer.inventory.as_mut().unwrap().records[0].session_generation += 1;
    assert_eq!(run(&x).decision, Clear);
}

#[test]
fn active_inventory_cannot_be_learned_before_the_epoch_was_created() {
    let mut x = study("baseline");
    x.reverse.peer.inventory.as_mut().unwrap().evidence.learned = 90;
    let r = run(&x);
    assert_eq!(
        (r.forward.verdict, r.reverse.verdict, r.decision),
        (Clear, Hold, Hold)
    );
    let l = lookups(&r.worlds[0].reverse)[0];
    assert_eq!(l.stop, Some(Stop::Conflict));
    assert!(
        l.candidates
            .iter()
            .any(|s| s.reason.contains("learned before"))
    );
    x.reverse.peer.inventory.as_mut().unwrap().evidence.learned = x.forward.at;
    assert_eq!(run(&x).decision, Clear);
}

#[test]
fn control_attribution_cannot_depend_on_user_stage_name_colliding_with_endpoint_label() {
    let mut x = study("ambiguous-control");
    table(&mut x, "out-exit").rules[0].alternative = None;
    x.required_control.as_mut().unwrap().version = Some("v2".into());
    x.forward.terminal.endpoint = None;
    assert_eq!(run(&x).control, Some(Block));
    table(&mut x, "out-exit").stage = "terminal".into();
    x.forward.stages.last_mut().unwrap().id = "terminal".into();
    x.required_control.as_mut().unwrap().stage = "terminal".into();
    let r = run(&x);
    assert_eq!(
        (r.packet, r.control, r.decision),
        (Hold, Some(Block), Block)
    );
    assert_eq!(
        r.worlds[0].forward.frontier.as_ref().unwrap().boundary,
        Boundary::Terminal
    );
}

#[test]
fn existing_binding_can_transfer_between_epoch_creation_and_the_current_packet() {
    let mut x = study("takeover");
    x.transport = Transport::Existing;
    x.forward.phase = Phase::Request;
    x.reverse.phase = Phase::Response;
    for s in &mut x.reverse.peer.inventory.as_mut().unwrap().records {
        s.created = 80;
    }
    x.forward.peer.inventory = x.reverse.peer.inventory.clone();
    for t in &mut x.transfers.as_mut().unwrap().records {
        t.at = Some(95);
    }
    let r = run(&x);
    assert_eq!(r.decision, Clear);
    assert!(
        lookups(&r.worlds[0].reverse)
            .iter()
            .all(|l| l.transfers.iter().any(|t| t.usable))
    );
    x.transfers.as_mut().unwrap().records[0].at = Some(79);
    assert_eq!(run(&x).decision, Block);
}

#[test]
fn logical_translation_device_preserves_independent_physical_peer_evidence() {
    let mut x = study("logical-router");
    let r = run(&x);
    assert_eq!(r.exchange, Some(Clear));
    for t in r.worlds[0].traces() {
        let expected = if t.direction == Direction::Forward {
            "amber"
        } else {
            "coral"
        };
        assert_eq!(t.peer, expected);
        assert!(t.steps.iter().all(|s| s.location.device == "router1"));
        let selected = lookups(t);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].peer, expected);
    }
    assert_eq!(
        lookups(&r.worlds[0].reverse)[0].selection,
        Selection::Replica
    );
    // The transfer still has to reach the physical state peer.
    x.transfers.as_mut().unwrap().records[0].to = "router1".into();
    assert_eq!(run(&x).reverse.verdict, Block);
}

#[test]
fn logical_translation_requires_an_explicit_exact_binding_and_independent_policy_location() {
    let mut x = study("logical-router");
    x.reverse.translation_device = None;
    assert!(evaluate(&x).is_err());
    x.reverse.translation_device = Some("router2".into());
    assert!(evaluate(&x).is_err());
    x.reverse.translation_device = Some("router1".into());
    assert_eq!(run(&x).decision, Clear);
    table(&mut x, "back-entry").location.device = "coral".into();
    assert_eq!(run(&x).reverse.verdict, Hold);
    let mut mismatch = study("baseline");
    mismatch.forward.stages[1].location.device = "router1".into();
    assert!(evaluate(&mismatch).is_err());
    mismatch.forward.translation_device = Some("router1".into());
    assert!(evaluate(&mismatch).is_err());
    mismatch.forward.stages[2].location.device = "router1".into();
    assert_eq!(run(&mismatch).decision, Clear);
}
