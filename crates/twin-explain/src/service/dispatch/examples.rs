use super::*;
use crate::service;
use clock::{Identity, Interval, Ns, Time};
use std::net::Ipv4Addr;

/// Synthetic observations only. The first attempt times out and a second
/// attempt follows. A roster changes inside the original dispatch second.
/// Reporting a dispatch, omitting both copies, or contradicting the lease
/// leaves the journal, retry, and the other request's bridge intact.
pub fn example(name: &str) -> Result<super::super::Input> {
    ensure!(
        matches!(
            name,
            "dispatch-window" | "dispatch-unbridged" | "dispatch-conflict"
        ),
        "unknown dispatch window example"
    );
    let mut input = service::example("journal-complete")?;
    let request = &input.requests[0];
    let key = request.key(&request.attempts[0]);
    let unbridged = name == "dispatch-unbridged";
    if unbridged {
        input
            .events
            .retain(|e| !matches!(&e.fact, Fact::Bridge { key: k, .. } if *k == key));
    }
    for event in &mut input.events {
        if let Fact::Bridge { peer, .. }
        | Fact::Exchange { peer, .. }
        | Fact::BackendCache { peer, .. } = &mut event.fact
        {
            peer.translated_tuple = if peer.identity.member == "A" {
                "192.0.2.1:50000 → 198.51.100.10:443"
            } else {
                "192.0.2.1:50001 → 198.51.100.20:443"
            }
            .into();
        }
    }
    let profile = &input.profile;
    let scope = clock::Scope {
        context: Some(clock::Context {
            issuer: "selector".into(),
            tenant: profile.scope.tenant.clone(),
            service: profile.scope.service.clone(),
            case: "service-window".into(),
            attempt_namespace: "proxy-epoch-4".into(),
        }),
        network: "synthetic-lab".into(),
        realm: "east".into(),
        routing_instance: "blue".into(),
        stage: "upstream".into(),
        adc: "proxy-1".into(),
        partition: "applications".into(),
        pool: profile.pool.clone(),
    };
    let authority = Authority {
        utc_day_ns: Ns(20_000 * DAY),
        scope: scope.clone(),
        identity_issuer: "directory".into(),
    };
    let tick = |ns| Ns(authority.tick(102).0 + ns);
    let interval = Interval {
        from_ns: tick(100),
        until_ns: tick(300),
    };
    let witness = Witness {
        id: "selector-bound-7".into(),
        observer: "selector".into(),
        service_scope: profile.scope.clone(),
        listener: profile.listener.clone(),
        rule: profile.rule.clone(),
        interval,
        precision_ns: 1,
        observed_ns: tick(450),
        known_ns: authority.tick(103),
    };
    let member = |id: &str| Identity {
        issuer: "directory".into(),
        entity: id.into(),
        incarnation: format!("{id}-1"),
    };
    let revision = |id: &str, start, end, identities| clock::Revision {
        revision: id.into(),
        supersedes: None,
        valid: Interval {
            from_ns: tick(start),
            until_ns: tick(end),
        },
        closed: true,
        identities,
    };
    let address = Ipv4Addr::new(198, 51, 100, 10);
    let mut records = Vec::new();
    let mut add = |id: &str, family: &str, observer, fact| {
        records.push(clock::Observation {
            id: id.into(),
            family: family.into(),
            observer,
            scope: scope.clone(),
            observed_ns: tick(400),
            known_ns: authority.tick(103),
            precision_ns: 1,
            fact,
        })
    };
    add(
        "arrival-7",
        "frontend",
        history::Observer::Frontend,
        clock::Fact::Arrival {
            attempt: key.attempt.clone(),
            at_ns: authority.tick(100),
        },
    );
    add(
        "before",
        "dispatch-1",
        history::Observer::Selector,
        clock::Fact::Eligible(revision("v1", 100, 200, vec![member("A"), member("C")])),
    );
    add(
        "after",
        "dispatch-1",
        history::Observer::Selector,
        clock::Fact::Eligible(revision("v2", 200, 300, vec![member("A"), member("B")])),
    );
    add(
        "lease",
        "ownership",
        history::Observer::Identity,
        clock::Fact::Ownership {
            address,
            list: revision("lease-v1", 100, 300, vec![member("A")]),
        },
    );
    if !unbridged {
        add(
            "bridge-T7.1",
            "dispatch-1",
            history::Observer::Proxy,
            clock::Fact::Dispatch {
                attempt: key.attempt.clone(),
                time: Time::Point(tick(200)),
                address,
                generation: "first".into(),
                stream: "1".into(),
                operation: key.operation.clone(),
                identity: (name == "dispatch-conflict").then(|| member("B")),
            },
        );
    }
    let selection = clock::Query {
        scope,
        attempt: Some(key.attempt.clone()),
        time: Time::Interval(interval),
        precision_ns: 1,
        cutoff_ns: authority.tick(input.cutoff),
        prior_cutoff_ns: None,
        records,
    };
    input.profile.dispatch_authority = Some(authority);
    input.dispatch_windows.push(Window {
        key,
        witness,
        history: history::Input {
            cutoff: input.cutoff,
            records: vec![],
            selection: Some(selection),
        },
    });
    Ok(input)
}
