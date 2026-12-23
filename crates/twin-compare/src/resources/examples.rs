use super::*;
use anyhow::bail;

pub const CASES: &[&str] = &[
    "baseline",
    "open-census",
    "address-conflict",
    "address-pair",
    "shared-capacity",
    "unknown-capacity",
    "stale-generation",
    "shared-domain",
    "shared-deletion",
    "reverse-gap",
    "missing-reservation",
    "known-free-open",
    "known-free-closed",
    "ordinary-path",
    "required-ha",
    "open-ha",
    "possible-duplicate",
    "adjacent-endpoints",
];

fn span(first: &str, last: &str) -> Result<AddressRange> {
    Ok(AddressRange {
        first: first.parse()?,
        last: last.parse()?,
    })
}

fn pool(
    id: &str,
    realm: &str,
    network: &str,
    prefix_len: u8,
    usable: AddressRange,
) -> Result<Pool> {
    Ok(Pool {
        id: id.into(),
        realm: realm.into(),
        network: network.parse()?,
        prefix_len,
        usable: vec![usable],
    })
}

fn resource(id: &str, domain: &str, consumers: &[&str]) -> Resource {
    Resource {
        id: id.into(),
        owner: Some("infrastructure".into()),
        generation: 3,
        window: Window { start: 0, end: 100 },
        limits: vec![
            Limit {
                dimension: Dimension::Watts,
                total: 120,
                reserve: 20,
            },
            Limit {
                dimension: Dimension::EgressMbps,
                total: 1000,
                reserve: 100,
            },
        ],
        reservation_census: Census::Closed,
        domains: vec![domain.into()],
        domain_census: Census::Closed,
        consumers: consumers.iter().map(|s| (*s).to_owned()).collect(),
        consumer_census: Census::Closed,
    }
}

fn obligation(id: &str, tenant: &str, claim: &str) -> Obligation {
    Obligation {
        id: id.into(),
        tenant: tenant.into(),
        owner: Some(format!("{tenant}-services")),
        mandatory: true,
        survive_one_failure: true,
        path_census: Census::Closed,
        paths: vec![
            Path {
                id: "east".into(),
                resources: vec!["unit-a".into()],
            },
            Path {
                id: "west".into(),
                resources: vec!["unit-b".into()],
            },
        ],
        reservations: vec![claim.into()],
    }
}

fn reservation(o: &Obligation, start: u32, end: u32) -> Reservation {
    Reservation {
        id: o.reservations[0].clone(),
        tenant: o.tenant.clone(),
        alias: format!("{}-supply", o.tenant),
        obligation: o.id.clone(),
        resource: "unit-a".into(),
        generation: 3,
        window: Window { start, end },
        charges: vec![
            Charge {
                dimension: Dimension::Watts,
                amount: 60,
            },
            Charge {
                dimension: Dimension::EgressMbps,
                amount: 400,
            },
        ],
    }
}

pub fn example(name: &str) -> Result<Input> {
    let window = Window { start: 0, end: 100 };
    let order = obligation("orders", "north", "claim-a");
    let audit = obligation("audit", "south", "claim-b");
    let first = reservation(&order, 10, 30);
    let second = reservation(&audit, 30, 50);
    let mut input = Input {
        as_of: 15,
        scopes: [
            ("blue", Family::V4),
            ("amber", Family::V4),
            ("blue", Family::V6),
        ]
        .into_iter()
        .map(|(realm, family)| AddressScope {
            realm: realm.into(),
            family,
            prefixes: Census::Closed,
            occupancy: Census::Closed,
        })
        .collect(),
        pools: vec![
            pool(
                "blue-main",
                "blue",
                "192.0.2.0",
                24,
                span("192.0.2.1", "192.0.2.254")?,
            )?,
            pool(
                "blue-child",
                "blue",
                "192.0.2.0",
                26,
                span("192.0.2.1", "192.0.2.62")?,
            )?,
            pool(
                "amber-main",
                "amber",
                "192.0.2.0",
                24,
                span("192.0.2.1", "192.0.2.254")?,
            )?,
            pool(
                "blue-six",
                "blue",
                "2001:db8::",
                32,
                span("2001:db8::", "2001:db8:ffff:ffff:ffff:ffff:ffff:ffff")?,
            )?,
        ],
        occupancies: vec![
            Occupancy {
                id: "delegated".into(),
                realm: "blue".into(),
                kind: OccupancyKind::Delegation,
                range: span("192.0.2.0", "192.0.2.15")?,
                window,
            },
            Occupancy {
                id: "desk-a".into(),
                realm: "blue".into(),
                kind: OccupancyKind::Endpoint,
                range: span("192.0.2.8", "192.0.2.8")?,
                window,
            },
            Occupancy {
                id: "desk-b".into(),
                realm: "amber".into(),
                kind: OccupancyKind::Endpoint,
                range: span("192.0.2.8", "192.0.2.8")?,
                window,
            },
            Occupancy {
                id: "lease".into(),
                realm: "blue".into(),
                kind: OccupancyKind::Reservation,
                range: span("192.0.2.12", "192.0.2.18")?,
                window,
            },
            Occupancy {
                id: "lease-six".into(),
                realm: "blue".into(),
                kind: OccupancyKind::Reservation,
                range: span("2001:db8::", "2001:db8::ff")?,
                window,
            },
        ],
        free_evidence: Vec::new(),
        requests: vec![Allocation {
            id: "proposal-a".into(),
            pool: "blue-child".into(),
            range: span("192.0.2.30", "192.0.2.35")?,
            window: Window { start: 20, end: 40 },
        }],
        resources: vec![
            resource("unit-a", "feed-a", &["orders", "audit"]),
            resource("unit-b", "feed-b", &["orders", "audit"]),
            resource("unit-c", "feed-c", &[]),
        ],
        reservations: vec![first.clone(), first, second],
        obligations: vec![order, audit],
        retirements: vec![Retirement {
            resource: "unit-c".into(),
            generation: 3,
        }],
    };
    match name {
        "baseline" => {}
        "open-census" => input.scopes[0].occupancy = Census::Open,
        "known-free-open" | "known-free-closed" => {
            if name == "known-free-open" {
                input.scopes[0].occupancy = Census::Open;
            }
            input.free_evidence.push(FreeEvidence {
                id: "free-survey".into(),
                realm: "blue".into(),
                range: span("192.0.2.30", "192.0.2.39")?,
                window: Window { start: 10, end: 25 },
            });
        }
        "ordinary-path" | "required-ha" | "open-ha" => {
            let order = &mut input.obligations[0];
            order.paths.truncate(1);
            order.survive_one_failure = name != "ordinary-path";
            if name == "open-ha" {
                order.path_census = Census::Open;
            }
            input.resources[1].consumers = vec!["audit".into()];
        }
        "possible-duplicate" | "adjacent-endpoints" => {
            let mut next = input.occupancies[1].clone();
            next.id = "desk-c".into();
            next.window = Window { start: 15, end: 30 };
            if name == "adjacent-endpoints" {
                input.occupancies[1].window.end = next.window.start;
            }
            input.occupancies.push(next);
        }
        "address-conflict" => input.requests[0].range = span("192.0.2.17", "192.0.2.20")?,
        "address-pair" => input.requests.push(Allocation {
            id: "proposal-b".into(),
            pool: "blue-main".into(),
            range: span("192.0.2.34", "192.0.2.36")?,
            window: Window { start: 39, end: 60 },
        }),
        "shared-capacity" => input.reservations[2].window.start = 25,
        "unknown-capacity" => input.resources[0].reservation_census = Census::Open,
        "stale-generation" => input.resources[0].generation += 1,
        "shared-domain" => input.resources[1].domains = vec!["feed-a".into()],
        "shared-deletion" => input.retirements[0].resource = "unit-a".into(),
        "reverse-gap" => input.resources[2].consumer_census = Census::Open,
        "missing-reservation" => input.reservations.truncate(2),
        _ => bail!("unknown resources example"),
    }
    Ok(input)
}
