//! Public examples are evidence inputs only. Any field can be inspected
//! and edited before a new forecast is evaluated.
use super::*;
pub(super) fn base(name: &str) -> Option<&'static str> {
    Some(match name {
        "first-uncertain" | "missing-guest" | "large-b" | "lost-b" | "recovered-b"
        | "unknown-recovery" | "phase-deny" | "separate-sockets" | "renamed-control" => "narrow",
        "unplaced" => "narrow-first",
        "independent-stages" | "linked-stages" => "broad",
        "named-winner" => "opaque-same",
        "shared-stage" => "shared-gap",
        "retry-uncertain" | "alternate-effect" => "baseline",
        _ => return None,
    })
}
pub(super) fn adjust(input: &mut Input, name: &str) -> Result<()> {
    use Act::*;
    use Pattern::*;
    let c = &mut input.card;
    let h = input
        .policies
        .iter_mut()
        .find(|p| p.realm == Realm::W && p.hook == Hook::ReturnEgress)
        .context("missing return profile")?;
    match name {
        "independent-stages" | "linked-stages" => {
            input.support.dnat = Presence::Unknown;
            input.support.path_x = Presence::Unknown;
            c.support_choices = vec![
                SupportChoice {
                    stage: Prerequisite::Dnat,
                    variable: "map".into(),
                    available_when: true,
                    source: "frontend-mapping".into(),
                },
                SupportChoice {
                    stage: Prerequisite::PathX,
                    variable: if name == "linked-stages" {
                        "map"
                    } else {
                        "adjacency"
                    }
                    .into(),
                    available_when: true,
                    source: "sender-path".into(),
                },
            ];
        }
        "phase-deny" => {
            let mut r = rule("H-data", 1, Database, Deny);
            r.phase = Some(Phase::Response);
            h.rules.push(r);
        }
        "unplaced" => {
            c.unknown_prefix = Some(Unplaced {
                hook: h.hook,
                revision: h.revision.clone(),
                rule: "H-narrow".into(),
                variable: "insert".into(),
            })
        }
        "first-uncertain" => {
            c.variants.push(Variant {
                variable: "precedence".into(),
                hook: h.hook,
                revision: h.revision.clone(),
                original_id: "H-narrow".into(),
                alternative: rule("H-narrow", 15, Database, Permit),
            });
        }
        "named-winner" => c.requirements.push(Enforcement {
            subject: Subject::B,
            hook: h.hook,
            phase: Phase::SynAck,
            rule: "H-narrow".into(),
            action: Permit,
        }),
        "renamed-control" => {
            c.guest_rule = "visitor-deny".into();
            let p = input
                .policies
                .iter_mut()
                .find(|p| p.realm == Realm::W && p.hook == Hook::Ingress)
                .context("missing ingress profile")?;
            p.rules[0].id.clone_from(&c.guest_rule);
        }
        "missing-guest" => c.unknown_guest_control = true,
        "shared-stage" => c.unknown_shared_path = Some("common-transit".into()),
        "retry-uncertain" => {
            c.b.transport = Some(Transport {
                early_data: false,
                retry: Presence::Unknown,
                alternate_path: Presence::Absent,
                connection: "db-B-fresh".into(),
                generation: 1,
            })
        }
        "large-b" | "lost-b" | "recovered-b" | "unknown-recovery" => {
            c.b.response = Some(Payload {
                bytes: 1480,
                overhead: 48,
                mtu: 1500,
                fragments: if name == "large-b" {
                    Fragments::Unsupported
                } else {
                    Fragments::Loss
                },
                stream: "B-db-response".into(),
                set: "reply-42".into(),
                required_fragment: "part-2".into(),
                recovery: match name {
                    "recovered-b" => Presence::Known,
                    "unknown-recovery" => Presence::Unknown,
                    _ => Presence::Absent,
                },
                witness: "response-profile-B".into(),
            });
        }
        "alternate-effect" => {
            h.rules.push(rule("H-unknown", 1, Database, Deny));
            c.variants.push(Variant {
                variable: "instruction-1".into(),
                hook: h.hook,
                revision: h.revision.clone(),
                original_id: "H-unknown".into(),
                alternative: rule("H-unknown", 1, Returns, Permit),
            });
        }
        "separate-sockets" => {
            c.warehouse = hdr([203, 0, 113, 91], 45001, [203, 0, 113, 190], 9443);
            c.guest = hdr([203, 0, 113, 92], 45002, c.warehouse.dst, c.warehouse.dport);
            c.translated = hdr(c.warehouse.src, c.warehouse.sport, [192, 0, 2, 57], 8443);
            c.a.upstream = hdr([192, 0, 2, 60], 43101, [198, 51, 100, 11], 9080);
            c.b.upstream = hdr([192, 0, 2, 61], 43102, [198, 51, 100, 21], 9081);
            c.a.database = hdr([198, 51, 100, 12], 51888, [192, 0, 2, 10], 5432);
            c.b.database = hdr([198, 51, 100, 22], 51999, [192, 0, 2, 10], 5432);
            c.control = hdr([192, 0, 2, 33], 5432, c.b.database.src, c.b.database.sport);
            c.interface = "orders-2.db-rx".into();
        }
        _ => anyhow::bail!("unrecognized evidence profile"),
    }
    Ok(())
}
