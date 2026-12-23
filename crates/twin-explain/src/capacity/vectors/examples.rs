use super::*;

pub(in crate::capacity) fn declared_example(name: &str, mut i: Input) -> Result<Input> {
    use Position::{Reject, Server};
    let (a, b) = (Server(0), Server(1));
    i.selector = Selector::Declared;
    let mut policy = Implementation {
        id: "coupled".into(),
        permitted: vec![vec![a, a, b], vec![a, b, b], vec![b, a, a]],
        complete: true,
    };
    if name == "possible-pair" {
        policy.permitted = vec![vec![a, a], vec![a, b], vec![b, a], vec![b, b]];
    } else {
        let mut third = i.requests[0].clone();
        third.id = "third".into();
        third.amount = 33;
        i.requests[0].amount = 58;
        i.requests[1].amount = 46;
        i.requests.push(third);
    }
    let mut scope = Scope {
        objective: Objective::Compliance,
        authority: "slot-ledger".into(),
        at: 8,
        source_ids: vec![],
        implementations: vec![],
        installed: vec![policy.id.clone()],
        guarantee: vec![],
        alternatives: vec![],
        before: None,
    };
    let past = Snapshot {
        authority: scope.authority.clone(),
        generation: i.generation - 1,
        at: 3,
        servers: i.servers.clone(),
    };
    match name {
        "coupled" => {}
        "single-vector" => policy.permitted = vec![vec![a, b, a]],
        "supply-change" => {
            scope.before = Some(past);
            i.servers[0].capacity = 110;
        }
        "supply-uncertain" => {
            let mut other = Snapshot {
                authority: scope.authority.clone(),
                generation: i.generation,
                at: scope.at,
                servers: i.servers.clone(),
            };
            other.servers[0].capacity = 110;
            scope.alternatives = vec![past, other];
        }
        "repeated-report" => {
            i.requests.push(i.requests[0].clone());
            for vector in &mut policy.permitted {
                vector.push(vector[0]);
            }
        }
        "partial-rejection" => policy.permitted = vec![vec![a, b, Reject], vec![a, b, b]],
        "aliased-pool" => {
            i.servers[1] = i.servers[0].clone();
            i.requests[1].tenant = "meadow".into();
            i.requests[2].tenant = "harbor".into();
            for (r, amount) in i.requests.iter_mut().zip([58, 42]) {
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
        "selector-guarantee" => {
            let alternate = Implementation {
                id: "rotating".into(),
                permitted: vec![vec![a, b, b], vec![b, a, a]],
                complete: true,
            };
            scope.installed.push(alternate.id.clone());
            scope.guarantee = scope.installed.clone();
            scope.implementations.push(alternate);
        }
        "possible-pair" | "possible-vector" => {
            scope.objective = Objective::Existence;
            scope.installed.clear();
        }
        _ => bail!("unsupported synthetic capacity example"),
    }
    scope.implementations.insert(0, policy);
    scope.source_ids = (0..i.requests.len())
        .map(|n| format!("report-{n}"))
        .collect();
    i.scope = Some(scope);
    Ok(i)
}
