use super::{Attempt, Band, Cap, Check, Count, Demand, Input, Method, Miss, Outcome, Policy};
use anyhow::{Result, bail};

pub const EXAMPLES: &[(&str, &str)] = &[
    ("rare-under-load", "A sample omits the mandatory controller"),
    (
        "reserved-interaction",
        "A reader retains a worker and memory",
    ),
    ("one-retry", "Two attempts cover one check"),
    ("shared-cap", "Two services miss a protected deadline"),
    ("earlier-miss", "A later pass preserves a missed check"),
    (
        "censored-demand",
        "A clipped bucket loses its priority boost",
    ),
    (
        "future-release",
        "Optional work overlaps a later obligation",
    ),
    ("short-window", "The replay ends before the deadline"),
];

fn check(id: &str, service: &str, band: Band) -> Check {
    Check {
        id: id.into(),
        tenant: "west".into(),
        site: "pier".into(),
        service: service.into(),
        band,
        release: 10,
        deadline: Some(12),
        margin: 0,
        criticality: 1,
        uncovered: if band == Band::Mandatory { 1 } else { 0 },
        memory: 3,
        last_verified: Some(5),
        missed: vec![],
        attempts: vec![Attempt {
            duration: 2,
            outcome: Outcome::Pass,
        }],
    }
}

pub fn example(slug: &str) -> Result<Input> {
    let mut input = Input {
        policy: Policy {
            start: 10,
            ticks: 2,
            workers: 2,
            interactive_workers: 1,
            memory: 8,
            interactive_memory: 2,
            retry_gap: 0,
            age_after: 4,
            tenants: vec![Cap {
                id: "west".into(),
                slots: 2,
            }],
            sites: vec![Cap {
                id: "pier".into(),
                slots: 2,
            }],
        },
        checks: vec![check("rare", "controller", Band::Mandatory)],
        demand: Some(Demand {
            method: Method::Sampled,
            probability_ppm: Some(10_000),
            point: Some("meter".into()),
            from: 0,
            until: 10,
            drops: Some(0),
            censored: Some(false),
            counts: vec![Count {
                tenant: "west".into(),
                site: "pier".into(),
                service: "catalog".into(),
                observed: 900,
            }],
        }),
    };
    let mut busy = check("busy", "catalog", Band::Optional);
    busy.memory = 2;
    busy.criticality = 9;
    busy.last_verified = Some(8);
    let earlier = Miss {
        id: "earlier".into(),
        due: 7,
    };
    match slug {
        "rare-under-load" => {
            busy.attempts[0].duration = 1;
            busy.missed.push(earlier);
            input.checks.push(busy);
        }
        "reserved-interaction" => {
            let mut reader = check("read", "lookup", Band::Interactive);
            reader.memory = 2;
            input.checks.push(reader);
        }
        "one-retry" => {
            let rare = &mut input.checks[0];
            rare.attempts = vec![
                Attempt {
                    duration: 1,
                    outcome: Outcome::Fail,
                },
                Attempt {
                    duration: 1,
                    outcome: Outcome::Pass,
                },
            ];
            rare.deadline = Some(13);
            rare.margin = 1;
        }
        "shared-cap" => {
            input.policy.workers = 4;
            input.policy.memory = 12;
            input.policy.tenants[0].slots = 1;
            input.policy.sites[0].slots = 3;
            input.checks.push(check("a", "payroll", Band::Mandatory));
            let mut batch = check("batch", "invoices", Band::Mandatory);
            batch.last_verified = Some(3);
            input.checks.push(batch);
        }
        "earlier-miss" => {
            input.checks[0].missed.push(earlier);
            input.checks[0].last_verified = Some(9);
        }
        "censored-demand" => {
            let mut quiet = check("quiet", "reports", Band::Optional);
            quiet.criticality = 10;
            input.checks = vec![quiet, busy];
            if let Some(d) = &mut input.demand {
                d.censored = Some(true);
                d.drops = Some(3);
                d.counts.push(Count {
                    tenant: "west".into(),
                    site: "pier".into(),
                    service: "reports".into(),
                    observed: 0,
                });
            }
        }
        "future-release" => {
            input.checks[0].release = 11;
            input.checks[0].attempts[0].duration = 1;
            input.checks.push(busy);
        }
        "short-window" => {
            input.policy.ticks = 1;
        }
        _ => bail!("Unknown demand example"),
    }
    Ok(input)
}
