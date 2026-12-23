use super::*;

pub const CASES: &[&str] = &[
    "baseline",
    "shared-reservation",
    "broken-trace",
    "wrong-field-test",
    "equal-count-swap",
    "missing-reading",
    "replacement-limits",
    "unknown-capacity",
    "reversal",
    "reversal-open",
    "overlapping-identity",
    "stale-field-test",
    "limited",
    "observed-move",
    "observed-reverse",
    "observed-only",
    "uncertain-clock",
    "permitted-multihoming",
    "stale-attachment",
];

const LIFE: Window = Window { start: 1, end: 400 };
fn valid(phase: Phase) -> Window {
    match phase {
        Phase::Before => Window {
            start: 80,
            end: 110,
        },
        Phase::After => Window {
            start: 120,
            end: 150,
        },
        Phase::Reversed => Window {
            start: 170,
            end: 200,
        },
    }
}
fn port(n: u16) -> Socket {
    let group = (n - 1) / 48 + 1;
    let number = (n - 1) % 48 + 1;
    let location = Location {
        site: "mock-campus".into(),
        rack: "rack-north".into(),
        position: group,
        chassis: format!("unit-{group}-v1"),
        member: group,
        slot: 1,
        card: format!("line-{group}"),
        socket: number,
        lane: 1,
        breakout: 1,
    };
    Socket {
        id: format!("port-{n:03}"),
        location,
        valid: LIFE,
        member_verified: Some(true),
        label: Some(Label {
            value: format!("Private room {n}"),
            valid: LIFE,
        }),
        aliases: vec![Label {
            value: format!("Ethernet{group}/{number}"),
            valid: Window {
                start: 30,
                end: 300,
            },
        }],
        profile: "standard".into(),
        pool: format!("supply-{group}"),
    }
}
fn demand(n: u16) -> Demand {
    if n == 2 {
        Demand {
            watts: Some(20),
            mbps: 10000,
            medium: Medium::Fiber,
            optic: Some("optic-X".into()),
        }
    } else {
        Demand {
            watts: Some(30),
            mbps: 1000,
            medium: Medium::Copper,
            optic: None,
        }
    }
}
fn target(n: u16) -> Target {
    Target {
        port: port(n).binding(),
        circuit: format!("circuit-{n}"),
        far: format!("jack-{n}"),
    }
}
fn movement(n: u16) -> Move {
    let expected = if n == 1 {
        vec!["phone-v1".into(), "terminal-v1".into()]
    } else {
        vec!["meter-v3".into()]
    };
    Move {
        id: format!("move-{n}"),
        old: target(n),
        new: target(n + 48),
        expected,
        service: format!("service-{n}"),
        owner: format!("private-owner-{n}"),
        technician: format!("tech-{n}"),
        authorization: format!("permit-{n}"),
        demand: demand(n),
        before: 100,
        cutover: Window {
            start: 110,
            end: 120,
        },
        after: 140,
        reversal: None,
    }
}
fn observed(i: &mut Input, n: u16, phase: Phase, items: &[(&str, Role)]) {
    let port = port(n).binding();
    let id = format!("read-{n}-{phase:?}");
    let coverage = if items.is_empty() {
        Coverage::VerifiedEmpty
    } else {
        Coverage::Enumerated
    };
    i.readings.push(Reading {
        id: id.clone(),
        port,
        phase,
        coverage,
        valid: valid(phase),
        skew: 0,
        witness: format!("source-{id}"),
    });
    for (k, (endpoint, role)) in items.iter().enumerate() {
        let obs = format!("obs-{n}-{phase:?}-{k}");
        i.observations.push(Observation {
            id: obs.clone(),
            reading: id.clone(),
            endpoint: (*endpoint).into(),
            role: *role,
            behind: (*role == Role::Downstream).then(|| "phone-v1".to_owned()),
            address: (*endpoint != "terminal-v1").then(|| format!("192.0.2.{}", n + 1)),
            witness: format!("proof-{obs}"),
        });
    }
}

fn terminal(face: Face, name: &str, jack: u16) -> Terminal {
    Terminal {
        face,
        name: name.into(),
        jack,
    }
}
fn proof(i: &mut Input, m: &Move, phase: Phase) {
    let target = if phase == Phase::After {
        &m.new
    } else {
        &m.old
    };
    let id = format!("trace-{}-{phase:?}", m.id);
    let panel = format!("panel-{}", target.port.socket);
    let ends = [
        terminal(Face::Socket, &target.port.socket, 0),
        terminal(Face::Front, &panel, 1),
        terminal(Face::Rear, &panel, 1),
        terminal(Face::Far, &target.far, 0),
    ];
    let segments = ends
        .windows(2)
        .enumerate()
        .map(|(k, w)| Segment {
            id: format!("path-{}-{k}", target.port.socket),
            link: if k == 1 { Link::Through } else { Link::Cable },
            circuit: target.circuit.clone(),
            from: w[0].clone(),
            to: w[1].clone(),
            valid: valid(phase),
        })
        .collect();
    i.traces.push(Trace {
        id: id.clone(),
        movement: m.id.clone(),
        phase,
        port: target.port.clone(),
        segments,
    });
    let at = m.proof(phase).start + 2;
    for end in [End::Near, End::Far] {
        i.field_tests.push(FieldTest {
            id: format!("test-{id}-{end:?}"),
            trace: id.clone(),
            end,
            port: target.port.clone(),
            circuit: target.circuit.clone(),
            expected_far: target.far.clone(),
            measured_far: Some(target.far.clone()),
            at: at + u64::from(end == End::Far),
            skew: 0,
            tester: m.technician.clone(),
            authorization: m.authorization.clone(),
            passed: Some(true),
        });
    }
    if phase != Phase::Before {
        i.service_tests.push(ServiceTest {
            id: format!("service-{id}"),
            movement: m.id.clone(),
            phase,
            port: target.port.clone(),
            service: m.service.clone(),
            at: at + 3,
            skew: 0,
            tester: m.technician.clone(),
            authorization: m.authorization.clone(),
            passed: Some(true),
        });
    }
}
const TEAM: &[(&str, Role)] = &[("phone-v1", Role::Phone), ("terminal-v1", Role::Downstream)];
const METER: &[(&str, Role)] = &[("meter-v3", Role::Direct)];
fn baseline() -> Input {
    let cap = Capability {
        id: "standard".into(),
        valid: LIFE,
        available: Some(true),
        watts: Some(45),
        mbps: Some(10000),
        media: Some(vec![Medium::Copper, Medium::Fiber]),
        optics: Some(vec!["optic-X".into()]),
    };
    let replacement = Replacement {
        id: "swap-b".into(),
        chassis: "unit-2-v1".into(),
        candidate: "unit-2-v2".into(),
        valid: LIFE,
        mappings: (49..=96)
            .map(|n| PortMapping {
                port: port(n).binding(),
                profile: cap.id.clone(),
                pool: "candidate-supply".into(),
            })
            .collect(),
    };
    let existing = Claim {
        id: "other-service".into(),
        port: port(51).binding(),
        service: "service-3".into(),
        owner: "private-owner-3".into(),
        valid: Window {
            start: 60,
            end: 250,
        },
        demand: Demand {
            watts: Some(20),
            ..demand(1)
        },
    };
    let permissions = Permissions {
        sockets: [1, 2, 3, 4, 5, 49, 50]
            .into_iter()
            .enumerate()
            .map(|(k, n)| Grant {
                id: port(n).id,
                public_ref: k as u32 + 1,
            })
            .collect(),
        observations: [
            "obs-1-Before-0",
            "obs-1-Before-1",
            "obs-49-After-0",
            "obs-49-After-1",
            "obs-5-Before-0",
        ]
        .into_iter()
        .enumerate()
        .map(|(k, id)| Grant {
            id: id.into(),
            public_ref: k as u32 + 1,
        })
        .collect(),
    };
    let mut i = Input {
        sockets: (1..=144).map(port).collect(),
        readings: Vec::new(),
        observations: Vec::new(),
        multihoming: Vec::new(),
        exclusive: vec!["phone-v1".into(), "terminal-v1".into(), "meter-v3".into()],
        profiles: vec![cap],
        pools: ["supply-1", "supply-2", "supply-3", "candidate-supply"]
            .into_iter()
            .map(|id| Pool {
                id: id.into(),
                valid: LIFE,
                watts: Some(100),
                census_complete: true,
            })
            .collect(),
        replacements: vec![replacement],
        commitments: vec![existing],
        moves: Vec::new(),
        traces: Vec::new(),
        field_tests: Vec::new(),
        service_tests: Vec::new(),
        permits: permissions,
    };
    for n in 1..=144 {
        match n {
            1 => observed(&mut i, n, Phase::Before, TEAM),
            2 => observed(&mut i, n, Phase::Before, METER),
            4 => {}
            5 => observed(&mut i, n, Phase::Before, &[("phone-v1", Role::Transit)]),
            51 => observed(&mut i, n, Phase::Before, &[("active-v8", Role::Direct)]),
            _ => observed(&mut i, n, Phase::Before, &[]),
        }
    }
    for n in 1..=2 {
        let m = movement(n);
        proof(&mut i, &m, Phase::Before);
        proof(&mut i, &m, Phase::After);
        observed(&mut i, n, Phase::After, &[]);
        observed(
            &mut i,
            n + 48,
            Phase::After,
            if n == 1 { TEAM } else { METER },
        );
        i.moves.push(m);
    }
    i
}

pub fn example(name: &str) -> Result<Input> {
    let mut i = baseline();
    match name {
        "baseline" => {}
        "shared-reservation" => i.commitments.push(Claim {
            id: "competing".into(),
            port: port(49).binding(),
            valid: Window {
                start: 109,
                end: 125,
            },
            demand: Demand {
                watts: Some(5),
                ..demand(1)
            },
            ..i.commitments[0].clone()
        }),
        "broken-trace" => {
            i.traces[1].segments.remove(1);
        }
        "wrong-field-test" => {
            i.field_tests[3].port = port(50).binding();
        }
        "equal-count-swap" => {
            for o in &mut i.observations {
                match o.id.as_str() {
                    "obs-49-After-1" => o.endpoint = "meter-v3".into(),
                    "obs-50-After-0" => o.endpoint = "terminal-v1".into(),
                    _ => {}
                }
            }
        }
        "missing-reading" => i.readings.retain(|r| r.id != "read-1-After"),
        "replacement-limits" => {
            i.profiles.push(Capability {
                id: "unpowered".into(),
                watts: Some(0),
                mbps: Some(1000),
                media: Some(vec![Medium::Copper]),
                optics: Some(vec![]),
                ..i.profiles[0].clone()
            });
            for map in &mut i.replacements[0].mappings[..2] {
                map.profile = "unpowered".into();
            }
            i.pools[3].watts = Some(45);
        }
        "unknown-capacity" => {
            i.replacements[0].mappings.remove(0);
            i.pools[3].census_complete = false;
        }
        "reversal" | "reversal-open" => {
            i.moves[0].reversal = Some(Reversal {
                work: Window {
                    start: 160,
                    end: 170,
                },
                verify: 190,
                checklist: Some("work-complete".into()),
            });
            let m = i.moves[0].clone();
            observed(&mut i, 1, Phase::Reversed, TEAM);
            observed(&mut i, 49, Phase::Reversed, &[]);
            proof(&mut i, &m, Phase::Reversed);
            if name == "reversal-open" {
                i.readings.retain(|r| r.id != "read-49-Reversed");
                i.field_tests
                    .retain(|t| t.id != "test-trace-move-1-Reversed-Far");
                i.service_tests.retain(|t| t.phase != Phase::Reversed);
            }
        }
        "overlapping-identity" => {
            i.readings.retain(|r| r.id != "read-8-Before");
            observed(&mut i, 8, Phase::Before, &[("phone-v1", Role::Phone)]);
        }
        "stale-field-test" => i.field_tests[3].at = 102,
        "limited" => {
            i.moves[0].owner = "hidden-owner-canary".into();
            i.sockets[0].label = Some(Label {
                value: "=PRIVATE-LABEL()".into(),
                valid: LIFE,
            });
            i.observations[0].address = Some("198.51.100.99".into());
            i.permits.observations.retain(|g| g.public_ref != 2);
        }
        "observed-move"
        | "observed-only"
        | "observed-reverse"
        | "uncertain-clock"
        | "permitted-multihoming" => {
            // Remove all plan and work receipts. Only the independent service
            // load and supplied attachment observations remain.
            i.moves.clear();
            i.traces.clear();
            i.field_tests.clear();
            i.service_tests.clear();
            match name {
                "observed-only" => i.exclusive.clear(),
                "observed-reverse" => {
                    for r in &mut i.readings {
                        r.valid = valid(if r.phase == Phase::Before {
                            Phase::After
                        } else {
                            Phase::Before
                        });
                    }
                }
                "uncertain-clock" => {
                    for r in &mut i.readings {
                        if r.id == "read-2-Before" {
                            r.skew = 6;
                        }
                        if r.id == "read-50-After" {
                            r.skew = 5;
                        }
                    }
                }
                "permitted-multihoming" => {
                    i.exclusive.retain(|e| e != "meter-v3");
                    i.readings.retain(|r| r.id != "read-8-Before");
                    observed(&mut i, 8, Phase::Before, METER);
                    i.multihoming.push(Multihoming {
                        endpoint: "meter-v3".into(),
                        ports: vec![port(2).binding(), port(8).binding()],
                        valid: valid(Phase::Before),
                        witness: "multi-meter-permit".into(),
                    });
                }
                _ => {}
            }
        }
        "stale-attachment" => {
            i.sockets[1].valid = Window {
                start: 111,
                end: 400,
            };
        }
        _ => bail!("Unknown physical example"),
    }
    Ok(i)
}
