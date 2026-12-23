use super::*;
use Outcome::*;

fn fixture(name: &str) -> Input {
    example(name).unwrap()
}

fn run(x: &Input) -> Report {
    let report = evaluate(x).unwrap();
    assert_eq!(report.actual_delivery, Delivery::Unknown);
    assert_eq!(report.path.len(), usize::from(report.transitions) + 1);
    assert!(report.transitions <= report.max_transitions);
    assert_eq!(report.terminal.is_some(), report.outcome == ModeledTerminal);
    for (index, pair) in report.path.windows(2).enumerate() {
        let edge = &report.steps[index];
        let route = edge.route.as_ref().unwrap();
        let observation = edge.adjacency.as_ref().unwrap();
        assert_eq!(edge.transition, Some(index as u16 + 1));
        assert_eq!(edge.observer, pair[0]);
        assert_eq!(edge.policy.as_ref().unwrap().action, Action::Permit);
        assert_eq!(route.next_hop, observation.next_hop);
        assert_eq!(observation.peer, pair[1]);
        assert_eq!(route.egress, observation.egress);
        assert_eq!(observation.observer, pair[0]);
        assert_eq!(observation.scope, x.scope);
    }
    report
}

#[test]
fn removing_only_the_middle_observation_retains_the_route_decision_and_prefix() {
    let mut present = fixture("adjacency-present");
    let absent = fixture("adjacency-absent");
    let supported = run(&present);
    let gap = run(&absent);

    assert_eq!(present.adjacencies.remove(1).id, "adj-B");
    assert_eq!(present, absent);
    assert_eq!(supported.outcome, ModeledTerminal);
    assert_eq!(supported.path, ["A", "B", "C", "D"]);
    assert_eq!(supported.steps[1].adjacency_ids, ["adj-B"]);
    assert_eq!(gap.outcome, AdjacencyUnsupported);
    assert_eq!(gap.decision, Verdict::Hold);
    assert_eq!(gap.path, ["A", "B"]);
    assert_eq!(gap.steps.len(), 2);
    assert_eq!(gap.steps[0], supported.steps[0]);
    assert_eq!(gap.destination, supported.destination);
    let mut b = supported.steps[1].clone();
    assert_eq!(b.route.as_ref().unwrap().id, "route-B");
    b.adjacency = None;
    b.adjacency_ids.clear();
    b.transition = None;
    assert_eq!(gap.steps[1], b);
    assert!(gap.findings.iter().any(|row| {
        row.subject == "B" && row.stage == "Selected route" && row.verdict == Verdict::Clear
    }));
    assert!(gap.findings.iter().any(|row| {
        row.subject == "B" && row.stage == "Adjacency resolution" && row.verdict == Verdict::Hold
    }));
}

#[test]
fn each_edge_consumes_one_unit_and_the_bound_does_not_disclose_the_suffix() {
    let mut two = fixture("bound-2");
    let three = fixture("bound-3");
    let short = run(&two);
    let full = run(&three);
    two.max_transitions = 3;
    assert_eq!(two, three);
    assert_eq!(short.evidence_revision, full.evidence_revision);
    assert_eq!(short.path, ["A", "B", "C"]);
    assert_eq!(short.transitions, 2);
    assert_eq!(short.outcome, BoundReached);
    assert_eq!(short.decision, Verdict::Hold);
    assert_eq!(short.steps, full.steps[..2]);
    assert!(short.terminal_ids.is_empty());
    assert!(
        short
            .findings
            .iter()
            .flat_map(|f| &f.witnesses)
            .all(|id| { !matches!(id.as_str(), "policy-C" | "route-C" | "adj-C" | "local-D") })
    );
    assert_eq!(full.path, ["A", "B", "C", "D"]);
    assert_eq!(full.transitions, 3);
    assert_eq!(full.outcome, ModeledTerminal);
    assert_eq!(full.decision, Verdict::Clear);
    assert_eq!(full.terminal.unwrap().id, "local-D");
}

#[test]
fn unseen_outbound_denial_and_missing_terminal_do_not_change_the_bounded_result() {
    let mut x = fixture("bound-2");
    let reference = run(&x);
    x.policies[2].action = Action::Deny;
    x.terminals.clear();
    let mut changed = run(&x);
    assert_ne!(changed.evidence_revision, reference.evidence_revision);
    changed
        .evidence_revision
        .clone_from(&reference.evidence_revision);
    assert_eq!(changed, reference);
    x.max_transitions = 3;
    assert_eq!(run(&x).outcome, PolicyDenied);
}

#[test]
fn zero_edges_still_permit_a_local_terminal_but_no_outbound_lookups() {
    let mut x = fixture("policy-denied");
    x.start = "B".into();
    x.max_transitions = 0;
    let result = run(&x);
    assert_eq!(result.outcome, BoundReached);
    assert_eq!(result.path, ["B"]);
    assert!(result.steps.is_empty());
    x.start = "D".into();
    let result = run(&x);
    assert_eq!(result.outcome, ModeledTerminal);
    assert_eq!(result.transitions, 0);
    assert!(result.steps.is_empty());
}

#[test]
fn adjacency_cannot_be_borrowed_from_any_other_lookup_key() {
    let mut x = fixture("adjacency-absent");
    let observation = fixture("adjacency-present").adjacencies.remove(1);
    for i in 0..6 {
        let mut foreign = observation.clone();
        foreign.id = format!("foreign-{i}");
        match i {
            0 => foreign.scope.vrf = "red".into(),
            1 => foreign.scope.realm = "other".into(),
            2 => foreign.scope.snapshot = "cut-2".into(),
            3 => foreign.observer = "Z".into(),
            4 => foreign.egress = "port-2".into(),
            _ => foreign.next_hop = Ipv4Addr::new(192, 0, 2, 7),
        }
        x.adjacencies.push(foreign);
    }
    let gap = run(&x);
    assert_eq!(gap.outcome, AdjacencyUnsupported);
    assert!(gap.steps[1].adjacency_ids.is_empty());
    x.adjacencies.push(observation);
    let resolved = run(&x);
    assert_eq!(resolved.outcome, ModeledTerminal);
    assert_eq!(resolved.steps[1].adjacency_ids, ["adj-B"]);
}

#[test]
fn most_specific_route_then_lowest_preference_wins_without_adjacency_fallback() {
    let mut x = fixture("adjacency-present");
    let narrow = Route {
        id: "specific".into(),
        prefix: Prefix {
            network: x.destination,
            length: 32,
        },
        preference: 500,
        next_hop: Ipv4Addr::new(192, 0, 2, 99),
        ..x.routes[0].clone()
    };
    x.routes.push(narrow.clone());
    let gap = run(&x);
    assert_eq!(gap.path, ["A"]);
    assert_eq!(gap.outcome, AdjacencyUnsupported);
    assert_eq!(gap.steps[0].route, Some(narrow.clone()));
    x.routes.push(Route {
        id: "preferred".into(),
        preference: 100,
        next_hop: x.adjacencies[0].next_hop,
        ..narrow.clone()
    });
    x.routes.push(Route {
        id: "other-destination".into(),
        preference: 0,
        prefix: Prefix {
            network: Ipv4Addr::new(203, 0, 113, 18),
            length: 32,
        },
        ..narrow
    });
    let report = run(&x);
    assert_eq!(report.outcome, ModeledTerminal);
    assert_eq!(report.steps[0].route_ids, ["preferred"]);
}

#[test]
fn tied_routes_and_conflicting_peer_claims_are_distinct_stops() {
    let routes = run(&fixture("ambiguous-route"));
    assert_eq!(routes.outcome, RouteAmbiguous);
    assert_eq!(routes.steps[1].route_ids, ["alternate-B", "route-B"]);
    assert!(routes.steps[1].route.is_none());
    assert!(routes.steps[1].adjacency_ids.is_empty());

    let peers = run(&fixture("ambiguous-adjacency"));
    assert_eq!(peers.outcome, AdjacencyAmbiguous);
    assert_eq!(peers.steps[1].adjacency_ids, ["adj-B", "other-B"]);
    assert!(peers.steps[1].route.is_some());
    assert!(peers.steps[1].adjacency.is_none());
    for result in [routes, peers] {
        assert_eq!(result.path, ["A", "B"]);
        assert_eq!(result.decision, Verdict::Hold);
        assert_eq!(result.steps[1].transition, None);
    }
}

#[test]
fn corroborating_observations_preserve_all_witnesses_without_adding_edges() {
    let mut x = fixture("ambiguous-adjacency");
    x.adjacencies[3].peer = "C".into();
    x.routes.push(Route {
        id: "second-B".into(),
        ..x.routes[1].clone()
    });
    x.terminals.push(Terminal {
        id: "other-D".into(),
        ..x.terminals[0].clone()
    });
    let r = run(&x);
    assert_eq!(r.transitions, 3);
    assert_eq!(r.steps[1].route_ids, ["route-B", "second-B"]);
    assert_eq!(r.steps[1].adjacency_ids, ["adj-B", "other-B"]);
    assert_eq!(r.terminal_ids, ["local-D", "other-D"]);
}

#[test]
fn missing_and_conflicting_policy_are_separate_from_explicit_denial() {
    let mut x = fixture("policy-denied");
    let denied = run(&x);
    assert_eq!(denied.outcome, PolicyDenied);
    assert_eq!(denied.decision, Verdict::Block);
    assert!(denied.steps[1].route.is_none());
    x.policies.push(Policy {
        id: "permit-B".into(),
        action: Action::Permit,
        ..x.policies[1].clone()
    });
    assert_eq!(run(&x).outcome, PolicyAmbiguous);
    x.policies[1].scope.vrf = "another".into();
    x.policies[3].destination = Ipv4Addr::new(203, 0, 113, 19);
    assert_eq!(run(&x).outcome, PolicyUnsupported);
}

#[test]
fn out_of_scope_routes_and_endpoints_cannot_resolve_a_gap() {
    let mut x = fixture("adjacency-present");
    x.routes[1].scope.snapshot = "other".into();
    let result = run(&x);
    assert_eq!(result.outcome, RouteUnsupported);
    assert_eq!(result.path, ["A", "B"]);
    x.routes[1].scope = x.scope.clone();
    x.terminals[0].scope.realm = "another".into();
    let result = run(&x);
    assert_eq!(result.path, ["A", "B", "C", "D"]);
    assert_eq!(result.outcome, PolicyUnsupported);
    assert!(result.terminal.is_none());
}

#[test]
fn loop_counts_the_return_edge_and_stops_before_another_lookup() {
    let mut x = fixture("loop");
    let r = run(&x);
    assert_eq!(r.outcome, Loop);
    assert_eq!(r.decision, Verdict::Block);
    assert_eq!(r.path, ["A", "B", "C", "B"]);
    assert_eq!(r.transitions, 3);
    assert_eq!(r.steps.len(), 3);
    x.max_transitions = 2;
    assert_eq!(run(&x).outcome, BoundReached);
    x.adjacencies[0].peer = "A".into();
    assert_eq!(run(&x).path, ["A", "A"]);
}

#[test]
fn all_examples_round_trip_reorder_and_support_shared_review_projections() {
    assert!(example("unrecognized").is_err());
    for name in CASES {
        let mut x = fixture(name);
        let r = run(&x);
        let input_bytes = serde_json::to_vec(&x).unwrap();
        assert_eq!(serde_json::from_slice::<Input>(&input_bytes).unwrap(), x);
        let report_bytes = serde_json::to_vec(&r).unwrap();
        assert_eq!(serde_json::from_slice::<Report>(&report_bytes).unwrap(), r);
        x.policies.reverse();
        x.routes.reverse();
        x.adjacencies.reverse();
        x.terminals.reverse();
        assert_eq!(run(&x), r);
        crate::guide::for_review(&r.findings, &r.evidence_revision).unwrap();
        let query = crate::query::from_findings(&r.findings).unwrap();
        crate::query::evaluate(&query).unwrap();
    }
}

#[test]
fn invalid_and_over_budget_inputs_are_refused_before_lookup() {
    let base = fixture("bound-2");
    for i in 0..12 {
        let mut x = base.clone();
        match i {
            0 => x.max_transitions = MAX_TRANSITIONS + 1,
            1 => x.adjacencies[0].id = x.routes[0].id.clone(),
            2 => x.scope.vrf.clear(),
            3 => x.destination = Ipv4Addr::LOCALHOST,
            4 => x.routes[0].prefix.length = 33,
            5 => x.routes[0].prefix.network = x.destination,
            6 => x.routes[0].prefix.length = 23,
            7 => x.policies[0].action = Action::Log,
            8 => x.adjacencies[0].next_hop = Ipv4Addr::UNSPECIFIED,
            9 => x.adjacencies[0].peer = "x".repeat(65),
            10 => x.routes = vec![base.routes[0].clone(); MAX_RECORDS + 1],
            _ => x.terminals[0].observer = "not an id".into(),
        }
        assert!(evaluate(&x).is_err(), "invalid input {i} accepted");
    }
    let mut json = serde_json::to_value(&base).unwrap();
    json["routes"][0]["peer"] = "invented".into();
    assert!(serde_json::from_value::<Input>(json).is_err());
}

#[test]
fn arbitrary_observers_can_share_an_address_and_reach_the_exact_maximum() {
    let base = fixture("adjacency-present");
    let mut x = Input {
        start: "node-0".into(),
        max_transitions: MAX_TRANSITIONS,
        policies: vec![],
        routes: vec![],
        adjacencies: vec![],
        terminals: vec![Terminal {
            observer: format!("node-{MAX_TRANSITIONS}"),
            ..base.terminals[0].clone()
        }],
        ..base.clone()
    };
    for i in 0..MAX_TRANSITIONS {
        let observer = format!("node-{i}");
        x.policies.push(Policy {
            observer: observer.clone(),
            id: format!("policy-{i}"),
            ..base.policies[0].clone()
        });
        x.routes.push(Route {
            observer: observer.clone(),
            id: format!("route-{i}"),
            ..base.routes[0].clone()
        });
        x.adjacencies.push(Adjacency {
            observer,
            id: format!("adjacency-{i}"),
            peer: format!("node-{}", i + 1),
            ..base.adjacencies[0].clone()
        });
    }
    let long = run(&x);
    assert_eq!(long.outcome, ModeledTerminal);
    assert_eq!(long.transitions, MAX_TRANSITIONS);
    x.max_transitions -= 1;
    let short = run(&x);
    assert_eq!(short.outcome, BoundReached);
    assert_eq!(short.path, long.path[..usize::from(MAX_TRANSITIONS)]);
    assert_eq!(short.steps, long.steps[..usize::from(MAX_TRANSITIONS) - 1]);
}
