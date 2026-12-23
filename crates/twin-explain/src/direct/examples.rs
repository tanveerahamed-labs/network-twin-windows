use super::*;
use anyhow::bail;

pub const CASES: &[&str] = &[
    "baseline",
    "exchange",
    "response-policy",
    "second-generation",
    "paired",
    "paired-exchange",
    "logical-router",
    "takeover",
    "existing",
    "child",
    "local-allow",
    "possible-match",
    "ambiguous-control",
    "opposite",
    "missing-return",
    "replacement",
    "recursion",
    "fallback",
];

fn witness(source: &str) -> Evidence {
    Evidence {
        source: source.into(),
        from: 0,
        until: 180,
        learned: 105,
    }
}

fn object(name: &str) -> Identity {
    Identity {
        object: name.into(),
        incarnation: format!("{name}.1"),
    }
}

fn leg(forward: bool, target: Header) -> Pipeline {
    let (name, at, phase, prefix) = if forward {
        ("worker", 100, Phase::Syn, "out")
    } else {
        ("origin", 104, Phase::SynAck, "back")
    };
    let mut stages = vec![];
    for (order, label, hook, binding) in [
        (5, "entry", Hook::Policy, None),
        (
            20,
            "first",
            Hook::Translate,
            Some(if forward { "one" } else { "two" }),
        ),
        (
            40,
            "second",
            Hook::Translate,
            Some(if forward { "two" } else { "one" }),
        ),
        (55, "route", Hook::Route, None),
        (80, "exit", Hook::Policy, None),
    ] {
        let inbound = order < 40;
        let left = inbound == forward;
        let id = format!("{prefix}-{label}");
        stages.push(Stage {
            evidence: Some(witness(&format!("{id}-hook"))),
            id,
            order,
            location: Location {
                device: "amber".into(),
                interface: if left { "left" } else { "right" }.into(),
                attachment: if inbound {
                    Attachment::Incoming
                } else {
                    Attachment::Outgoing
                },
                zone: if left { "blue" } else { "green" }.into(),
            },
            hook,
            binding: binding.map(String::from),
            reachable: (hook == Hook::Route).then_some(true),
        });
    }
    Pipeline {
        at,
        phase,
        translation_device: None,
        peer: Peer {
            id: "amber".into(),
            ownership: Some(witness(&format!("{prefix}-owner"))),
            installed: Some(Deployment {
                revision: "map-v1".into(),
                evidence: witness(&format!("{prefix}-install")),
            }),
            inventory: None,
        },
        fallback: Some(Fallback {
            evidence: witness(&format!("{prefix}-fallback")),
            peer: None,
        }),
        stages,
        terminal: Terminal {
            required: object(name),
            substitutes: vec![],
            endpoint: Some(Endpoint {
                address: target.dst,
                port: target.dport,
                identity: Some(object(name)),
                evidence: witness(&format!("{name}-lease")),
            }),
        },
    }
}

fn rule(chain: &str, order: u16, name: &str, action: Action) -> Rule {
    Rule {
        chain: chain.into(),
        order,
        identity: InstalledRule {
            id: name.into(),
            source: format!("{name}-row"),
            version: "v1".into(),
        },
        alternative: None,
        conditions: vec![],
        phase: None,
        match_if: None,
        action,
        target: None,
        scope: match action {
            Action::Permit => Some(Scope::Stage),
            Action::Deny | Action::Reject => Some(Scope::Path),
            _ => None,
        },
    }
}

fn policy(s: &Stage) -> Policy {
    let mut r = rule("main", 90, &format!("{}-pass", s.id), Action::Permit);
    if s.id == "out-exit" {
        r.conditions = vec![
            Condition {
                basis: Basis::Original,
                src: None,
                sport: None,
                dst: None,
                dport: Some(443),
            },
            Condition {
                basis: Basis::Current,
                src: None,
                sport: Some(41_000),
                dst: None,
                dport: Some(9443),
            },
        ];
    }
    Policy {
        stage: s.id.clone(),
        location: s.location.clone(),
        revision: format!("{}-v1", s.id),
        evidence: witness(&format!("{}-table", s.id)),
        entry: "main".into(),
        rules: vec![r],
        complete: true,
        default: Some(Action::Deny),
    }
}

fn exchange() -> Input {
    let original = Header {
        src: [192, 0, 2, 31],
        sport: 41_232,
        dst: [203, 0, 113, 17],
        dport: 443,
    };
    let translated = Header {
        src: [198, 51, 100, 4],
        sport: 41_000,
        dst: [198, 51, 100, 81],
        dport: 9443,
    };
    let forward = leg(true, translated);
    let mut reverse = leg(false, inverse(original));
    let policies = forward
        .stages
        .iter()
        .chain(&reverse.stages)
        .filter(|s| s.hook == Hook::Policy)
        .map(policy)
        .collect();
    let bindings: Vec<_> = [("one", Part::Destination, 7), ("two", Part::Source, 12)]
        .into_iter()
        .map(|(id, part, generation)| Binding {
            id: id.into(),
            part,
            generation,
            policy: "map-v1".into(),
            configured: Some(witness(&format!("config-{id}"))),
            expires: 160,
        })
        .collect();
    reverse.peer.inventory = Some(Inventory {
        evidence: witness("reverse-inventory"),
        complete: true,
        records: bindings
            .iter()
            .map(|b| State {
                source: format!("state-{}", b.id),
                session: "exchange".into(),
                session_generation: 3,
                binding: b.id.clone(),
                generation: b.generation,
                policy: b.policy.clone(),
                origin: forward.peer.id.clone(),
                created: forward.at,
                expires: b.expires,
                original,
                translated,
            })
            .collect(),
    });
    Input {
        realm: "studio".into(),
        session: "exchange".into(),
        generation: 3,
        transport: Transport::New,
        cutoff: 110,
        original,
        translated,
        bindings,
        forward,
        reverse,
        sequence: None,
        transfers: None,
        policies,
        required_control: None,
    }
}

fn child(x: &mut Input, name: &str) {
    let p = &mut x.policies[1];
    let mut call = rule("main", 15, "invoke", Action::Call);
    call.target = Some("detail".into());
    p.rules.push(call);
    p.rules.push(rule("detail", 200, "audit", Action::Log));
    let mut next = rule("detail", 400, "resume", Action::Return);
    match name {
        "recursion" => {
            next.action = Action::Call;
            next.target = Some("detail".into());
        }
        "local-allow" => {
            next.action = Action::Permit;
            next.scope = Some(Scope::Stage);
            let mut exit = x.forward.stages.last().unwrap().clone();
            exit.id = "independent-exit".into();
            exit.evidence = Some(witness("second-exit"));
            exit.order = 100;
            let mut guard = policy(&exit);
            guard.rules = vec![rule("main", 10, "egress-stop", Action::Deny)];
            x.forward.stages.push(exit);
            x.policies.push(guard);
        }
        _ => {
            p.rules[0].action = Action::Deny;
            p.rules[0].scope = Some(Scope::Path);
        }
    }
    x.policies[1].rules.push(next);
}

fn takeover(x: &mut Input, fallback: bool) {
    let local = x.reverse.peer.clone();
    let peer = &mut x.reverse.peer;
    peer.id = "coral".into();
    peer.ownership = Some(witness("coral-owner"));
    peer.installed.as_mut().unwrap().evidence = witness("coral-policy");
    let inventory = peer.inventory.as_mut().unwrap();
    inventory.evidence = witness("coral-inventory");
    for s in &mut x.reverse.stages {
        s.location.device = peer.id.clone();
    }
    for p in &mut x.policies[2..] {
        p.location.device = peer.id.clone();
    }
    if fallback {
        inventory.records.clear();
        x.reverse.fallback.as_mut().unwrap().peer = Some(local);
    } else {
        x.transfers = Some(Journal {
            evidence: witness("copy-ledger"),
            complete: true,
            records: x
                .bindings
                .iter()
                .map(|b| Transfer {
                    source: format!("copy-{}", b.id),
                    from: x.forward.peer.id.clone(),
                    to: peer.id.clone(),
                    session: x.session.clone(),
                    session_generation: x.generation,
                    binding: b.id.clone(),
                    generation: b.generation,
                    policy: b.policy.clone(),
                    at: Some(102),
                    learned: 103,
                })
                .collect(),
        });
    }
}

pub fn example(name: &str) -> Result<Input> {
    let mut x = exchange();
    if matches!(name, "paired" | "paired-exchange" | "logical-router") {
        x.bindings.truncate(1);
        x.bindings[0].part = Part::Both;
        x.reverse
            .peer
            .inventory
            .as_mut()
            .unwrap()
            .records
            .truncate(1);
        for l in [&mut x.forward, &mut x.reverse] {
            l.stages.retain(|s| s.binding.as_deref() != Some("two"));
        }
    }
    match name {
        "baseline" | "paired" => (),
        "exchange" | "paired-exchange" | "logical-router" | "response-policy" => {
            if name == "logical-router" {
                takeover(&mut x, false);
                for leg in [&mut x.forward, &mut x.reverse] {
                    leg.translation_device = Some("router1".into());
                    for stage in &mut leg.stages {
                        stage.location.device = "router1".into();
                    }
                }
                for p in &mut x.policies {
                    p.location.device = "router1".into();
                }
            }
            let mut forward_peer = x.forward.peer.clone();
            forward_peer.inventory = x.reverse.peer.inventory.clone();
            forward_peer.inventory.as_mut().unwrap().evidence = witness("continuing-forward");
            let mut reverse_peer = x.reverse.peer.clone();
            reverse_peer.inventory.as_mut().unwrap().evidence = witness("continuing-reverse");
            x.sequence = Some(Sequence {
                ack_at: 105,
                request_at: 106,
                response_at: 108,
                forward_peer,
                reverse_peer,
            });
            if name == "response-policy" {
                let mut guard = rule("main", 20, "response-guard", Action::Deny);
                guard.phase = Some(Phase::Response);
                x.policies[3].rules.push(guard);
                x.required_control = Some(Control {
                    direction: Direction::Reverse,
                    phase: Some(Phase::Response),
                    stage: "back-exit".into(),
                    rule: "response-guard".into(),
                    version: Some("v1".into()),
                    action: Action::Deny,
                    scope: Scope::Path,
                });
            }
        }
        "second-generation" => {
            x.reverse.peer.inventory.as_mut().unwrap().records[1].generation -= 1
        }
        "takeover" | "fallback" => takeover(&mut x, name == "fallback"),
        "existing" => {
            x.transport = Transport::Existing;
            x.forward.phase = Phase::Request;
            x.reverse.phase = Phase::Response;
            x.forward.peer.inventory = Some(Inventory {
                evidence: witness("existing-inventory"),
                complete: false,
                records: vec![],
            });
        }
        "child" | "local-allow" | "recursion" => child(&mut x, name),
        "possible-match" | "ambiguous-control" => {
            let p = &mut x.policies[1];
            let existing = p.rules[0].identity.clone();
            x.required_control = Some(Control {
                direction: Direction::Forward,
                phase: None,
                stage: p.stage.clone(),
                rule: existing.id,
                version: Some(existing.version),
                action: Action::Permit,
                scope: Scope::Stage,
            });
            if name == "possible-match" {
                let mut earlier = rule("main", 11, "candidate", Action::Deny);
                earlier.match_if = Some(Choice {
                    key: "in-group".into(),
                    value: true,
                });
                p.rules.push(earlier);
            } else {
                p.rules[0].alternative = Some(Alternative {
                    when: Choice {
                        key: "installed-version".into(),
                        value: true,
                    },
                    identity: InstalledRule {
                        id: "alternate".into(),
                        version: "v2".into(),
                        source: "other-row".into(),
                    },
                });
            }
        }
        "opposite" | "missing-return" => {
            let mut opposite = x.policies[2].clone();
            opposite.location.attachment = Attachment::Outgoing;
            opposite.evidence = witness("opposite-table");
            opposite.rules = vec![rule("main", 30, "opposite-deny", Action::Deny)];
            if name == "missing-return" {
                x.policies.remove(2);
            }
            x.policies.push(opposite);
        }
        "replacement" => {
            x.forward.terminal.endpoint.as_mut().unwrap().identity = Some(Identity {
                object: "worker".into(),
                incarnation: "worker.2".into(),
            })
        }
        _ => bail!("unknown direct exercise"),
    }
    x.canonical()
}
