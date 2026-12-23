use super::*;

pub const CASES: &[&str] = &[
    "baseline",
    "comparable-scope",
    "typed-path",
    "moving-boundary",
    "missing-controller",
    "verified-empty",
    "invisible",
    "limited",
    "truncated",
    "view-only",
    "role-bay",
    "operational-any",
    "operational-observations",
    "operational-realm",
];

fn subject(realm: &str, object: &str, generation: u64) -> Incarnation {
    Incarnation {
        realm: realm.into(),
        object: object.into(),
        generation,
    }
}

fn fixture(pin: Pin, entities: Vec<Entity>, rows: Vec<Record>) -> Input {
    let coverage = Coverage {
        expected_ids: rows.iter().map(|row| row.id.clone()).collect(),
        first_revision: "scan-4".into(),
        last_revision: "scan-4".into(),
        controller_scope_complete: true,
        hidden_subjects: 0,
    };
    let grant = Grant {
        pin: pin.clone(),
        audience: "review-team".into(),
        access_version: 4,
        expires_at: 240,
        released: true,
        disclose_hidden_count: true,
        allow_export: true,
    };
    let question = Question {
        pin: pin.clone(),
        audience: grant.audience.clone(),
        access_version: grant.access_version,
        expires_at: 220,
        columns: vec![Field::Id, Field::Subject, Field::Site, Field::Speed],
        join: None,
        filter: Filter::AtLeast {
            field: Field::Speed,
            value: Value::Number(1000),
        },
        group_by: vec![Field::Realm],
        unit: Unit::Incarnation,
        order: Order {
            field: Field::Speed,
            descending: true,
        },
        explanation: Explanation::Witness,
        page_size: 2,
        row_limit: MAX_ROWS,
        output_budget: MAX_BYTES,
    };
    Input {
        grant,
        snapshot: Snapshot {
            pin,
            coverage,
            entities,
            rows,
        },
        question,
        now: 180,
    }
}

fn inventory(other: bool) -> Input {
    let pin = Pin {
        root: if other { "east-root-2" } else { "west-root-1" }.into(),
        scope: if other { "east" } else { "west" }.into(),
        dataset: Dataset::InventoryV1,
        effective: Interval {
            start: 100,
            end: 130,
        },
        cutoff: 150,
    };
    let core = subject("blue", "core", 1);
    let switch = subject("blue", "switch", 1);
    let left = subject("blue", "port-1", 1);
    let right = subject("blue", "port-2", 1);
    let replacement = subject("blue", "port-1", 2);
    let overlap = subject("green", "port-1", 1);
    let entities = [
        (core.clone(), Link::End),
        (switch.clone(), Link::Peer(core)),
        (left.clone(), Link::Peer(switch.clone())),
        (right.clone(), Link::Peer(switch)),
        (replacement.clone(), Link::End),
        (overlap.clone(), Link::End),
    ]
    .into_iter()
    .map(|(key, upstream)| Entity {
        key,
        sites: vec![pin.scope.clone()],
        upstream,
    })
    .collect();
    let mut observations = vec![
        ("p1", left.clone(), vec![1000]),
        ("p2", left, vec![1000]),
        ("p3", right, vec![2500]),
        ("p4", replacement, vec![100]),
        ("p5", overlap, vec![10000]),
    ];
    if other {
        observations.push(("p6", subject("blue", "core", 1), vec![]));
        observations.push(("p7", subject("blue", "switch", 1), vec![100, 10000]));
    }
    let rows = observations
        .into_iter()
        .map(|(id, subject, speed_mbps)| Record {
            id: id.into(),
            subject,
            effective: pin.effective,
            known_at: 145,
            data: Data::Inventory {
                speed_mbps,
                roles: vec![],
                bays: vec![],
                operational_states: vec![],
                interface_count: vec![],
                prefixes: vec![Prefix {
                    network: Ipv4Addr::new(192, 0, 2, 0),
                    length: 28,
                }],
            },
        })
        .collect();
    fixture(pin, entities, rows)
}

/// Ask the same pinned inventory question at any inclusive interface threshold.
/// Only the numeric operand depends on the caller's lower bound.
pub fn interface_count_example(lower: u64) -> Result<Input> {
    let pin = Pin {
        root: "west-device-inventory-1".into(),
        scope: "west".into(),
        dataset: Dataset::InventoryV1,
        effective: Interval {
            start: 100,
            end: 130,
        },
        cutoff: 150,
    };
    let mut entities = Vec::new();
    let mut rows = Vec::new();
    for (id, device, interface_count) in [
        ("obs-a", "device-a", vec![2]),
        ("obs-b", "device-b", vec![10]),
        ("obs-c", "device-c", vec![]),
    ] {
        let key = subject("blue", device, 1);
        entities.push(Entity {
            key: key.clone(),
            sites: vec![pin.scope.clone()],
            upstream: Link::Unknown,
        });
        rows.push(Record {
            id: id.into(),
            subject: key,
            effective: pin.effective,
            known_at: 145,
            data: Data::Inventory {
                speed_mbps: vec![],
                prefixes: vec![],
                roles: vec![],
                bays: vec![],
                operational_states: vec![],
                interface_count,
            },
        });
    }
    let mut input = fixture(pin, entities, rows);
    let q = &mut input.question;
    q.columns = vec![Field::Id, Field::Subject, Field::InterfaceCount];
    q.filter = Filter::interface_count_at_least(lower);
    q.unit = Unit::Record;
    q.group_by.clear();
    q.order = Order {
        field: Field::InterfaceCount,
        descending: false,
    };
    validate::normalize(&input)?;
    Ok(input)
}

fn operational(name: &str) -> Input {
    use OperationalState::{Down, Unknown, Unsupported, Up};
    let mut input = inventory(true);
    let s = &mut input.snapshot;
    s.pin.root = "east-operational-4".into();
    input.grant.pin = s.pin.clone();
    for (id, object) in [("p8", "sensor-a"), ("p9", "sensor-b")] {
        let mut entity = s.entities[0].clone();
        entity.key = subject("blue", object, 1);
        let mut row = s.rows[0].clone();
        row.id = id.into();
        row.subject = entity.key.clone();
        s.entities.push(entity);
        s.coverage.expected_ids.push(row.id.clone());
        s.rows.push(row);
    }
    // p1 and p2 are simultaneous observations of the same incarnation.
    // p5 has the same object and generation in a different realm.
    for row in &mut s.rows {
        if let Data::Inventory {
            operational_states, ..
        } = &mut row.data
        {
            *operational_states = match row.id.as_str() {
                "p1" | "p3" | "p4" => vec![Up],
                "p2" | "p5" => vec![Down],
                "p6" => vec![],
                "p7" => vec![Up, Down],
                "p8" => vec![Unknown],
                "p9" => vec![Unsupported],
                _ => unreachable!("fixed operational fixture"),
            };
        }
    }
    let q = &mut input.question;
    q.pin = s.pin.clone();
    q.columns = vec![Field::Id, Field::Subject, Field::OperationalState];
    q.order = Order {
        field: Field::Id,
        descending: false,
    };
    let state = |value| Filter::Eq {
        field: Field::OperationalState,
        value: Value::OperationalState(value),
    };
    q.filter = match name {
        "operational-any" => state(Up),
        "operational-observations" => {
            q.unit = Unit::Record;
            q.group_by = vec![Field::OperationalState];
            Filter::All
        }
        "operational-realm" => Filter::And(vec![
            Filter::Eq {
                field: Field::Realm,
                value: Value::Text("green".into()),
            },
            state(Down),
        ]),
        _ => unreachable!("known operational question"),
    };
    input
}

pub fn example(name: &str) -> Result<Input> {
    let mut input = inventory(matches!(name, "comparable-scope" | "role-bay"));
    let s = &mut input.snapshot;
    match name {
        "operational-any" | "operational-observations" | "operational-realm" => {
            return Ok(operational(name));
        }
        "baseline" | "comparable-scope" => {}
        "role-bay" => {
            s.pin.root = "east-role-bay-3".into();
            input.grant.pin = s.pin.clone();
            let q = &mut input.question;
            q.pin = s.pin.clone();
            q.columns = vec![Field::Id, Field::Subject, Field::Role, Field::Bay];
            q.group_by = vec![Field::Role];
            q.order = Order {
                field: Field::Bay,
                descending: false,
            };
            q.filter = Filter::And(vec![
                Filter::In {
                    field: Field::Role,
                    values: vec![Value::Text("edge".into()), Value::Text("uplink".into())],
                },
                Filter::AtLeast {
                    field: Field::Bay,
                    value: Value::Number(2),
                },
            ]);
            for row in &mut s.rows {
                if let Data::Inventory { roles, bays, .. } = &mut row.data {
                    (*roles, *bays) = match row.id.as_str() {
                        "p1" | "p2" => (vec!["edge".into()], vec![10]),
                        "p3" | "p5" => (vec!["uplink".into()], vec![2]),
                        "p4" => (vec!["edge".into()], vec![2]),
                        "p7" => (vec!["edge".into(), "backup".into()], vec![2, 10]),
                        _ => (vec![], vec![]),
                    };
                }
            }
        }
        "typed-path" => {
            let q = &mut input.question;
            q.join = Some(Join::ScopedUpstreamV1);
            q.columns.push(Field::PeerSite);
            q.filter = Filter::And(vec![
                Filter::Within {
                    field: Field::Prefix,
                    network: Prefix {
                        network: Ipv4Addr::new(192, 0, 2, 0),
                        length: 24,
                    },
                },
                Filter::Overlaps {
                    field: Field::Effective,
                    interval: Interval {
                        start: 120,
                        end: 135,
                    },
                },
                Filter::In {
                    field: Field::Site,
                    values: vec![Value::Text("west".into())],
                },
                Filter::Eq {
                    field: Field::PeerSite,
                    value: Value::Text("west".into()),
                },
                Filter::Related {
                    target: subject("blue", "switch", 1),
                },
                Filter::PathContains {
                    target: subject("blue", "core", 1),
                },
            ]);
        }
        "moving-boundary" => {
            s.coverage.last_revision = "scan-5".into();
            s.rows.pop();
        }
        "missing-controller" => s.coverage.controller_scope_complete = false,
        "verified-empty" | "invisible" => {
            s.entities.clear();
            s.rows.clear();
            s.coverage.expected_ids.clear();
            s.coverage.hidden_subjects = if name == "invisible" { 5 } else { 0 };
        }
        "limited" => {
            input.grant.disclose_hidden_count = false;
            s.coverage.hidden_subjects = 3;
        }
        "truncated" => input.question.row_limit = 3,
        "view-only" => input.grant.allow_export = false,
        _ => anyhow::bail!("unknown query example"),
    }
    Ok(input)
}

/// Bind a caller-supplied set of already released synthetic findings to an
/// immutable snapshot. A finding ID is the counted unit. No source-wide
/// coverage beyond this exact supplied slice is implied.
pub fn from_findings(rows: &[Finding]) -> Result<Input> {
    ensure!(rows.len() <= MAX_ROWS, "too many source findings");
    let mut source: Vec<_> = rows.iter().collect();
    source.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    let pin = Pin {
        root: fingerprint(&source)?,
        scope: "supplied-findings".into(),
        dataset: Dataset::FindingsV1,
        effective: Interval { start: 1, end: 2 },
        cutoff: 2,
    };
    let mut entities = BTreeMap::new();
    let mut records = Vec::new();
    for finding in source {
        ensure!(!finding.subject.is_empty(), "missing finding subject");
        let key = if validate::identifier(&finding.subject) {
            subject("supplied", &finding.subject, 1)
        } else {
            subject("supplied-label", &fingerprint(&finding.subject)?, 1)
        };
        entities.entry(key.clone()).or_insert_with(|| Entity {
            key: key.clone(),
            sites: vec![],
            upstream: Link::End,
        });
        records.push(Record {
            id: finding.id.clone(),
            subject: key,
            effective: pin.effective,
            known_at: 2,
            data: Data::Finding {
                stage: finding.stage.clone(),
                verdict: finding.verdict,
            },
        });
    }
    let mut input = fixture(pin, entities.into_values().collect(), records);
    let q = &mut input.question;
    q.columns = vec![Field::Id, Field::Subject, Field::Stage, Field::Verdict];
    q.filter = Filter::All;
    q.group_by = vec![Field::Verdict];
    q.unit = Unit::Record;
    q.order = Order {
        field: Field::Id,
        descending: false,
    };
    q.page_size = 50;
    q.explanation = Explanation::Summary;
    validate::normalize(&input)?;
    Ok(input)
}
