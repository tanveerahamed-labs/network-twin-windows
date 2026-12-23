//! Build both the template and the admission constraints from the same
//! frozen topology. No lookup is keyed by an exercise or observation id.
use super::*;

fn reverse(h: Header) -> Header {
    Header {
        src: h.dst,
        sport: h.dport,
        dst: h.src,
        dport: h.sport,
    }
}

pub(super) fn legacy(m: &flow::Report) -> bool {
    m.card == flow::Card::default() && m.actual_b == m.card.b.member
}

pub(super) fn points(subject: Subject) -> Vec<(Site, Phase)> {
    use Phase::*;
    use Site::*;
    match subject {
        Subject::Guest => vec![(Ingress, Syn)],
        Subject::X => vec![
            (ReturnFilter, SynAck),
            (Interface, SynAck),
            (ReturnFilter, Response),
            (Interface, Response),
        ],
        Subject::A | Subject::B => {
            let mut points = vec![
                (Ingress, Syn),
                (Ingress, Ack),
                (Ingress, Request),
                (Listener, Request),
                (Dispatch, Request),
                (Database, Request),
                (Member, SynAck),
                (Member, Response),
                (Backend, Response),
                (Client, Response),
            ];
            if subject == Subject::B {
                for phase in [SynAck, Response] {
                    points.extend([(ReturnFilter, phase), (Interface, phase)]);
                }
            }
            points
        }
    }
}

/// The actor is the exercised branch, never the reviewed label. X names
/// the independent sender and a target incarnation even without a socket.
pub(super) fn route(m: &flow::Report, subject: Subject, site: Site) -> (Scope, String) {
    use Direction::{Forward, Reverse};
    use PortDirection::{Egress as Out, Ingress as In};
    let c = &m.card;
    let branch = if subject == Subject::A { &c.a } else { &c.b };
    let actor = match subject {
        Subject::A => &c.a.member,
        Subject::B => &m.actual_b,
        Subject::Guest => &c.guest_id,
        Subject::X => &c.control_id,
    };
    let ingress = if subject == Subject::Guest {
        c.guest
    } else {
        c.warehouse
    };
    let (return_leg, return_header) = if subject == Subject::X {
        (Leg::Control, c.control)
    } else {
        (Leg::Database, reverse(branch.database))
    };
    let (leg, direction, port_direction, header, target, location) = match site {
        Site::Ingress => (
            Leg::Frontend,
            Forward,
            In,
            ingress,
            c.listener_id.as_str(),
            "edge.client-in",
        ),
        Site::Listener => (
            Leg::Frontend,
            Forward,
            In,
            c.translated,
            c.listener_id.as_str(),
            c.listener_id.as_str(),
        ),
        Site::Dispatch => (
            Leg::Upstream,
            Forward,
            Out,
            branch.upstream,
            actor.as_str(),
            c.listener_id.as_str(),
        ),
        Site::Database => (
            Leg::Database,
            Forward,
            In,
            branch.database,
            "DB.interface",
            "DB.interface",
        ),
        Site::ReturnFilter => (
            return_leg,
            Reverse,
            Out,
            return_header,
            m.actual_b.as_str(),
            "service-router.toward-b",
        ),
        Site::Interface => (
            return_leg,
            Reverse,
            In,
            return_header,
            m.actual_b.as_str(),
            c.interface.as_str(),
        ),
        Site::Member => (
            Leg::Database,
            Reverse,
            In,
            return_header,
            actor.as_str(),
            actor.as_str(),
        ),
        Site::Backend => (
            Leg::Upstream,
            Reverse,
            In,
            reverse(branch.upstream),
            c.listener_id.as_str(),
            "proxy.upstream",
        ),
        Site::Client => (
            Leg::Frontend,
            Reverse,
            In,
            reverse(c.warehouse),
            c.warehouse_id.as_str(),
            c.warehouse_id.as_str(),
        ),
    };
    let member = (subject != Subject::Guest).then(|| branch.member.clone());
    let (session, generation) = match leg {
        Leg::Frontend => (
            Some(m.prerequisites.owner.clone()),
            Some(m.prerequisites.session_generation),
        ),
        Leg::Upstream => (Some(format!("upstream-{}-1", subject.name())), Some(1)),
        Leg::Database => match &branch.transport {
            Some(t) => (Some(t.connection.clone()), Some(t.generation)),
            None => (Some(format!("db-{}-fresh", subject.name())), Some(1)),
        },
        Leg::Control => (None, None),
    };
    (
        Scope {
            member,
            session,
            generation,
            forecast: String::new(),
            observer: "observer".into(),
            tenant: c.tenant.clone(),
            actor: actor.clone(),
            target: target.into(),
            site,
            leg,
            direction,
            port_direction,
            header,
            rule: None,
            coverage: Coverage::Unknown,
            lossy: None,
        },
        location.into(),
    )
}

pub(super) fn blank(m: &flow::Report, detailed: bool) -> Vec<Observation> {
    let old = !detailed && legacy(m);
    let mut records = vec![];
    for item in &m.subjects {
        let intended = item.subject;
        let selected = if old {
            match intended {
                Subject::X => vec![
                    (Site::Interface, Phase::SynAck),
                    (Site::Interface, Phase::Response),
                ],
                Subject::Guest => vec![(Site::Ingress, Phase::Syn)],
                _ => vec![(Site::Client, Phase::Response)],
            }
        } else {
            points(intended)
        };
        for (site, phase) in selected {
            let (scope, location) = route(m, intended, site);
            let id = if old {
                format!("event-{}-{phase:?}", intended.name())
            } else {
                format!("event-{}-{site:?}-{phase:?}", intended.name())
            };
            records.push(Observation {
                id,
                family: "observer".into(),
                origin: "independent".into(),
                realm: "W".into(),
                trial: format!("trial-{}", intended.name()),
                intended,
                actual: None,
                at: m.at,
                known_at: m.at,
                location: if old { "unobserved".into() } else { location },
                kind: Kind::Missing,
                linked: false,
                authoritative: false,
                phase: Some(phase),
                model_revision: Some(m.revision.clone()),
                scope: (!old).then_some(scope),
            });
        }
    }
    records
}

pub(super) fn binding(m: &flow::Report, r: &Observation) -> Result<(), Exclusion> {
    use Exclusion::*;
    let reused = [&m.card.a, &m.card.b].into_iter().any(|b| {
        let witness = b
            .response
            .as_ref()
            .map_or("path.mtu", |p| p.witness.as_str());
        r.id == witness
            || r.family == witness
            || r.scope.as_ref().is_some_and(|s| s.observer == witness)
    });
    if !r.authoritative || r.origin != "independent" || reused {
        return Err(NotIndependent);
    }
    if !r.linked {
        return Err(Unlinked);
    }
    if r.realm != "W" {
        return Err(WrongRealm);
    }
    if r.model_revision.as_ref() != Some(&m.revision) {
        return Err(WrongRevision);
    }
    if r.at != m.at {
        return Err(WrongInstant);
    }
    if r.scope.as_ref().is_some_and(|s| s.tenant != m.card.tenant) {
        return Err(WrongTenant);
    }
    Ok(())
}

/// Check the scope of the execution actually witnessed. The trial join
/// separately checks whether it exercised the prescribed branch.
pub(super) fn point(
    m: &flow::Report,
    r: &Observation,
    actual: Subject,
) -> Result<(Site, Phase), Exclusion> {
    use Exclusion::*;
    let phase = r.phase.ok_or(WrongPhase)?;
    let Some(s) = &r.scope else {
        if !legacy(m) {
            return Err(MissingScope);
        }
        let site = match (actual, r.kind, r.location.as_str(), phase) {
            (Subject::A | Subject::B, Kind::Delivered, "warehouse.client", Phase::Response) => {
                Site::Client
            }
            (
                Subject::A | Subject::B | Subject::X,
                Kind::Discard,
                "only-return",
                Phase::SynAck | Phase::Response,
            ) => Site::ReturnFilter,
            (Subject::X, Kind::Delivered, "B.db-facing", Phase::SynAck | Phase::Response) => {
                Site::Interface
            }
            (Subject::Guest, Kind::NamedDeny, "G", Phase::Syn)
            | (Subject::Guest, Kind::Delivered, "past-G", Phase::Syn) => Site::Ingress,
            (_, Kind::Missing, _, _) => return Err(Missing),
            _ => return Err(UnsupportedEvent),
        };
        return Ok((site, phase));
    };
    if !points(actual).contains(&(s.site, phase)) {
        return Err(WrongPhase);
    }
    let (wanted, location) = route(m, actual, s.site);
    if s.session != wanted.session {
        return Err(WrongSession);
    }
    if s.generation != wanted.generation {
        return Err(WrongGeneration);
    }
    if s.actor != wanted.actor || s.member != wanted.member {
        return Err(WrongActor);
    }
    if s.target != wanted.target {
        return Err(WrongTarget);
    }
    if s.leg != wanted.leg {
        return Err(WrongLeg);
    }
    if s.direction != wanted.direction || s.port_direction != wanted.port_direction {
        return Err(WrongDirection);
    }
    if s.header != wanted.header {
        return Err(WrongHeader);
    }
    if r.location != location {
        return Err(WrongLocation);
    }
    if let Some(reason) = coverage(r.kind, s.coverage, s.lossy) {
        return Err(reason);
    }
    if s.rule.is_some() && !matches!(r.kind, Kind::Allow | Kind::NamedDeny | Kind::Deny) {
        return Err(UnsupportedEvent);
    }
    match (s.site, r.kind) {
        (Site::Ingress | Site::ReturnFilter, Kind::Allow | Kind::Deny) => {}
        (Site::Ingress | Site::ReturnFilter, Kind::NamedDeny) if s.rule.is_some() => {}
        (Site::ReturnFilter, Kind::Discard) | (Site::Dispatch, Kind::Dispatched) => {}
        (
            Site::Listener
            | Site::Database
            | Site::Member
            | Site::Backend
            | Site::Client
            | Site::Interface,
            Kind::Delivered,
        ) => {}
        _ => return Err(UnsupportedEvent),
    }
    Ok((s.site, phase))
}
