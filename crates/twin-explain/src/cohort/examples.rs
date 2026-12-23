use super::*;
use capacity::{
    Implementation, Objective,
    Position::{Reject, Server},
    Scope, Selector, Snapshot,
};

pub const CASES: &[&str] = &[
    "forced",
    "independent",
    "overloaded",
    "lost-branch",
    "uncertain",
    "bypass",
    "broad",
    "rejected",
    "shared",
    "correlated",
];

pub fn example(name: &str) -> Result<Input> {
    ensure!(CASES.contains(&name), "unknown joint service exercise");
    let profile = match name {
        "lost-branch" => "lost-b",
        "bypass" => "bypass",
        "broad" => "broad",
        "correlated" => "opaque",
        _ => "narrow",
    };
    let network = flow::example(profile, flow::Profile::Card)?;
    let mut capacity = capacity::example(if name == "shared" {
        "shared"
    } else {
        "independent"
    })?;
    capacity.selector = Selector::Declared;
    let (a, b) = (Server(0), Server(1));
    let policy = |id: &str, permitted| Implementation {
        id: id.into(),
        permitted,
        complete: true,
    };
    let split = policy("split", vec![vec![a, b], vec![b, a]]);
    let independent = policy(
        "independent",
        vec![vec![a, a], vec![a, b], vec![b, a], vec![b, b]],
    );
    let solo = policy("a-only", vec![vec![a, a]]);
    let mut pairing = Pairing::Independent {};
    let mut alternatives = vec![];
    let authority = "orders-ledger".to_owned();
    let at = network.cutoff;
    let implementations = match name {
        "independent" => vec![independent],
        "overloaded" => vec![solo],
        "uncertain" => vec![split, independent],
        "bypass" | "broad" => {
            capacity.servers[0].capacity = 120;
            vec![solo]
        }
        "rejected" => vec![policy("reject-one", vec![vec![a, Reject], vec![a, b]])],
        "correlated" => {
            let mut servers = capacity.servers.clone();
            servers[0].capacity = 120;
            alternatives.push(Snapshot {
                authority: authority.clone(),
                generation: capacity.generation,
                at,
                servers,
            });
            let pair = |earlier, evidence, id: &str| Pair {
                choices: BTreeMap::from([("match/earlier".to_owned(), earlier)]),
                evidence,
                installed: vec![id.into()],
            };
            pairing = Pairing::Linked {
                pairs: vec![pair(false, 0, &split.id), pair(true, 1, &solo.id)],
            };
            vec![split, solo]
        }
        _ => vec![split],
    };
    let installed: Vec<_> = implementations.iter().map(|p| p.id.clone()).collect();
    capacity.scope = Some(Scope {
        objective: Objective::Compliance,
        authority,
        at,
        source_ids: vec!["request-1".into(), "request-2".into()],
        implementations,
        guarantee: installed.clone(),
        installed,
        alternatives,
        before: None,
    });
    let bindings = [&network.card.a, &network.card.b]
        .into_iter()
        .zip(&capacity.servers)
        .map(|(branch, pool)| Binding {
            member: branch.member.clone(),
            physical_id: pool.physical_id.clone(),
        })
        .collect();
    Ok(Input {
        network,
        capacity,
        bindings,
        pairing,
    })
}
