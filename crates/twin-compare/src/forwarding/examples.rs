use super::*;

pub const CASES: &[&str] = &[
    "adjacency-present",
    "adjacency-absent",
    "bound-2",
    "bound-3",
    "ambiguous-route",
    "ambiguous-adjacency",
    "loop",
    "policy-denied",
];

pub fn example(name: &str) -> Result<Input> {
    let scope = Scope {
        realm: "training".into(),
        vrf: "blue".into(),
        snapshot: "cut-1".into(),
    };
    let destination = Ipv4Addr::new(203, 0, 113, 17);
    let mut input = Input {
        scope: scope.clone(),
        start: "A".into(),
        destination,
        max_transitions: 4,
        policies: vec![],
        routes: vec![],
        adjacencies: vec![],
        terminals: vec![Terminal {
            id: "local-D".into(),
            scope: scope.clone(),
            observer: "D".into(),
            destination,
        }],
    };

    for (observer, peer, last) in [("A", "B", 2), ("B", "C", 3), ("C", "D", 4)] {
        let next_hop = Ipv4Addr::new(192, 0, 2, last);
        input.policies.push(Policy {
            id: format!("policy-{observer}"),
            scope: scope.clone(),
            observer: observer.into(),
            destination,
            action: Action::Permit,
        });
        input.routes.push(Route {
            id: format!("route-{observer}"),
            scope: scope.clone(),
            observer: observer.into(),
            prefix: Prefix {
                network: Ipv4Addr::new(203, 0, 113, 0),
                length: 24,
            },
            preference: 10,
            egress: "port-1".into(),
            next_hop,
        });
        input.adjacencies.push(Adjacency {
            id: format!("adj-{observer}"),
            scope: scope.clone(),
            observer: observer.into(),
            egress: "port-1".into(),
            next_hop,
            peer: peer.into(),
        });
    }
    match name {
        "adjacency-present" => {}
        "adjacency-absent" => input.adjacencies.retain(|a| a.observer != "B"),
        "bound-2" => input.max_transitions = 2,
        "bound-3" => input.max_transitions = 3,
        "ambiguous-route" => input.routes.push(Route {
            id: "alternate-B".into(),
            next_hop: Ipv4Addr::new(192, 0, 2, 44),
            ..input.routes[1].clone()
        }),
        "ambiguous-adjacency" => input.adjacencies.push(Adjacency {
            id: "other-B".into(),
            peer: "E".into(),
            ..input.adjacencies[1].clone()
        }),
        "loop" => input.adjacencies[2].peer = "B".into(),
        "policy-denied" => input.policies[1].action = Action::Deny,
        _ => anyhow::bail!("unknown forwarding example"),
    }
    Ok(input)
}
