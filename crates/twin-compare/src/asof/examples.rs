use super::*;

pub const CASES: &[&str] = &[
    "baseline",
    "permitted",
    "before-correction",
    "after-correction",
    "missing-membership",
    "missing-dispatch",
    "missing-control",
    "other-realm",
    "wrong-request",
    "wrong-attempt",
    "wrong-generation",
    "wrong-time",
    "conflict",
    "simultaneous",
    "reuse-boundary",
];

pub fn example(name: &str) -> Result<Input> {
    ensure!(CASES.contains(&name), "unknown as-of example");
    let boundary = name == "reuse-boundary";
    let attempt = Attempt {
        request: "ticket-7".into(),
        attempt: 2,
        incident_at: if boundary { 19 } else { 21 },
    };
    let q = Query {
        scope: Scope {
            tenant: "museum".into(),
            realm: "gallery".into(),
            service: "catalog".into(),
            pool: "index".into(),
            address: Ipv4Addr::new(192, 0, 2, 41),
        },
        attempt: attempt.clone(),
        packet: "reply-9".into(),
        control: "gate-blue".into(),
        return_at: 26,
        as_of: if name == "before-correction" { 36 } else { 37 },
        initially_suspected: Suspicion::ReturnDiscard,
    };
    let member = Member {
        name: "indexer".into(),
        generation: 2,
    };
    let previous = Member {
        generation: 1,
        ..member.clone()
    };
    let link = Link {
        member: member.clone(),
        connection: "channel-1".into(),
        generation: 4,
        exchange: "lookup-6".into(),
    };
    let record = |id: &str, source: &str, known_at, observation| Record {
        id: id.into(),
        source: source.into(),
        scope: q.scope.clone(),
        known_at,
        supersedes: None,
        observation,
    };
    let old = Window { from: 0, until: 20 };
    let mut records = vec![
        record(
            "prior",
            "register",
            20,
            Observation::Incarnation {
                member: previous.clone(),
                valid: old.clone(),
            },
        ),
        record(
            "prior-pool",
            "roster",
            20,
            Observation::Membership {
                member: previous,
                valid: old,
            },
        ),
        record(
            "owner",
            "register",
            27,
            Observation::Incarnation {
                member: member.clone(),
                valid: Window {
                    from: 20,
                    until: 40,
                },
            },
        ),
        record(
            "pool",
            "roster",
            28,
            Observation::Membership {
                member,
                valid: Window {
                    from: if boundary { 20 } else { 21 },
                    until: 25,
                },
            },
        ),
        record(
            "bridge",
            "selector",
            31,
            Observation::Dispatch {
                attempt: attempt.clone(),
                selection: Dispatch {
                    at: if boundary { 20 } else { 24 },
                    link: link.clone(),
                },
            },
        ),
    ];
    let mut remote = records[2].clone();
    remote.scope.realm = "annex".into();
    remote.id = "annex-owner".into();
    if let Observation::Incarnation { member, .. } = &mut remote.observation {
        member.generation = 11;
    }
    records.push(remote);
    let mut receipt = record(
        "packet",
        "gate-ledger",
        33,
        Observation::ReturnControl {
            attempt,
            link,
            at: q.return_at,
            packet: q.packet.clone(),
            control: q.control.clone(),
            enforcement: Enforcement {
                rule: "local-7".into(),
                action: Action::Discard,
            },
        },
    );
    if let Observation::ReturnControl {
        attempt,
        link,
        at,
        enforcement,
        ..
    } = &mut receipt.observation
    {
        match name {
            "permitted" => enforcement.action = Action::Permit,
            "wrong-attempt" => attempt.attempt += 1,
            "wrong-request" => attempt.request = "ticket-8".into(),
            "wrong-generation" => link.generation += 1,
            "wrong-time" => *at += 1,
            "other-realm" => receipt.scope.realm = "annex".into(),
            _ => (),
        }
    }
    if matches!(
        name,
        "before-correction" | "after-correction" | "conflict" | "simultaneous"
    ) {
        let mut other = receipt.clone();
        other.id = "packet-second".into();
        if matches!(name, "before-correction" | "after-correction") {
            other.supersedes = Some(receipt.id.clone());
            other.known_at = 37;
        } else {
            other.source = "gate-mirror".into();
        }
        if name != "simultaneous"
            && let Observation::ReturnControl { enforcement, .. } = &mut other.observation
        {
            enforcement.action = Action::Permit;
        }
        records.push(other);
    }
    records.push(receipt);
    match name {
        "missing-membership" => records.retain(|r| r.id != "pool"),
        "missing-dispatch" => records.retain(|r| r.id != "bridge"),
        "missing-control" => records.retain(|r| r.id != "packet"),
        _ => (),
    }
    Ok(Input { query: q, records })
}
