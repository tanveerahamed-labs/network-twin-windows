use super::*;

pub const SOCKET_COLUMNS: &[&str] = &[
    "socket_ref",
    "before",
    "before_interval",
    "before_children",
    "after",
    "after_interval",
    "after_children",
    "reversed",
    "reversed_interval",
    "reversed_children",
    "site",
    "rack",
    "position",
    "chassis",
    "member",
    "member_verified",
    "slot",
    "card",
    "socket",
    "lane",
    "breakout",
    "lifetime",
    "aliases",
    "label",
    "profile",
    "pool",
    "reservations",
    "services",
    "owners",
    "review",
    "moves",
];
pub const OBSERVATION_COLUMNS: &[&str] = &[
    "socket_ref",
    "observation_ref",
    "phase",
    "start",
    "end_exclusive",
    "clock_uncertainty",
    "role",
    "endpoint",
    "behind",
    "address_state",
    "address",
    "reading",
    "witness",
    "binding",
];

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Projection {
    pub sockets: Vec<Vec<String>>,
    pub observations: Vec<Vec<String>>,
}

fn grants(permits: &[Grant]) -> BTreeMap<&str, u32> {
    permits
        .iter()
        .map(|g| (g.id.as_str(), g.public_ref))
        .collect()
}

fn filtered(reading: Option<&Reading>, visible: &[&Observation]) -> Occupancy {
    match reading.map(|r| r.coverage) {
        Some(Coverage::VerifiedEmpty) if visible.is_empty() => Occupancy::Empty,
        Some(Coverage::Partial) => Occupancy::Partial,
        Some(Coverage::Enumerated) if !visible.is_empty() => {
            match (
                visible.iter().any(|o| o.role == Role::Transit),
                visible.iter().any(|o| o.role != Role::Transit),
            ) {
                (true, true) => Occupancy::Mixed,
                (true, false) => Occupancy::Transit,
                _ => Occupancy::Direct,
            }
        }
        _ => Occupancy::Unobserved,
    }
}

/// A grant discloses a recipient alias, phase coverage, observation time bounds
/// and the roles of independently allowed children. All private text, raw keys,
/// resource assessments and global results are omitted in that view.
pub fn project(input: &Input, report: &Report, limited: bool) -> Result<Projection> {
    ensure!(
        &evaluate(input)? == report,
        "The case and the supplied review differ"
    );
    let census = observations::Census::new(input);
    let sockets = grants(&input.permits.sockets);
    let observations = grants(&input.permits.observations);
    let mut rows = Projection {
        sockets: vec![],
        observations: vec![],
    };
    for review in &report.sockets {
        let id = review.port.socket.as_str();
        let socket_ref = if limited {
            let Some(n) = sockets.get(id) else {
                continue;
            };
            format!("S{n:04}")
        } else {
            id.to_string()
        };
        let mut row = vec![socket_ref.clone()];
        for snapshot in &review.phase_states {
            let reading = census
                .readings
                .get(&(id, snapshot.phase))
                .copied()
                .filter(|r| {
                    !limited
                        || (r.port == review.port
                            && !matches!(
                                snapshot.occupancy,
                                Occupancy::Disputed | Occupancy::Unobserved
                            ))
                });
            let visible: Vec<_> = reading
                .into_iter()
                .flat_map(|r| census.children.get(r.id.as_str()))
                .flatten()
                .copied()
                .filter(|o| !limited || observations.contains_key(o.id.as_str()))
                .collect();
            let state = if limited {
                filtered(reading, &visible)
            } else {
                snapshot.occupancy
            };
            let interval = reading.map_or_else(String::new, |r| {
                format!("[{}, {}) +/- {}", r.valid.start, r.valid.end, r.skew)
            });
            row.extend([format!("{state:?}"), interval, visible.len().to_string()]);
            for o in visible {
                let r = census.by_id[o.reading.as_str()];
                let observation_ref = if limited {
                    format!("O{:04}", observations[o.id.as_str()])
                } else {
                    o.id.clone()
                };
                let mut child = vec![
                    socket_ref.clone(),
                    observation_ref,
                    format!("{:?}", r.phase),
                    r.valid.start.to_string(),
                    r.valid.end.to_string(),
                    r.skew.to_string(),
                    format!("{:?}", o.role),
                ];
                if !limited {
                    child.extend([
                        o.endpoint.clone(),
                        o.behind.clone().unwrap_or_default(),
                        if o.address.as_ref().is_none_or(|a| a.trim().is_empty()) {
                            "unknown".to_owned()
                        } else {
                            "observed".to_owned()
                        },
                        o.address.clone().unwrap_or_default(),
                        r.id.clone(),
                        o.witness.clone(),
                        serde_json::to_string(&r.port.location)?,
                    ]);
                }
                child.resize(OBSERVATION_COLUMNS.len(), String::new());
                rows.observations.push(child);
            }
        }
        if !limited {
            let s = census.sockets[id];
            let l = &s.location;
            let claims: Vec<_> = report
                .reservations
                .iter()
                .filter(|r| r.claim.port.socket == id)
                .collect();
            let moves: Vec<_> = report
                .moves
                .iter()
                .filter(|m| {
                    m.reservations
                        .iter()
                        .any(|r| review.reservations.contains(r))
                })
                .collect();
            let decision = if claims.is_empty() {
                String::new()
            } else {
                Verdict::all(
                    claims
                        .iter()
                        .map(|r| r.decision)
                        .chain(moves.iter().map(|m| m.decision)),
                )
                .label()
                .to_string()
            };
            row.extend([
                l.site.clone(),
                l.rack.clone(),
                l.position.to_string(),
                l.chassis.clone(),
                l.member.to_string(),
                s.member_verified
                    .map_or_else(String::new, |v| v.to_string()),
                l.slot.to_string(),
                l.card.clone(),
                l.socket.to_string(),
                l.lane.to_string(),
                l.breakout.to_string(),
                serde_json::to_string(&s.valid)?,
                serde_json::to_string(&s.aliases)?,
                serde_json::to_string(&s.label)?,
                s.profile.clone(),
                s.pool.clone(),
                serde_json::to_string(&review.reservations)?,
                serde_json::to_string(
                    &claims.iter().map(|r| &r.claim.service).collect::<Vec<_>>(),
                )?,
                serde_json::to_string(&claims.iter().map(|r| &r.claim.owner).collect::<Vec<_>>())?,
                decision,
                serde_json::to_string(&moves.iter().map(|m| &m.id).collect::<Vec<_>>())?,
            ]);
        }
        row.resize(SOCKET_COLUMNS.len(), String::new());
        rows.sockets.push(row);
    }
    rows.sockets.sort();
    rows.observations.sort();
    Ok(rows)
}
