//! Synthetic input factory. No case, event or expected result is special
//! to the evaluator. Open these observations only after freezing the flow.
use super::*;
use assessment::{Kind, Site};
use service::{Fact, Role};
use std::sync::atomic::AtomicBool;

/// Forecast-only entry point. No history, observations or journal is built here.
pub fn forecast() -> Result<flow::Input> {
    flow::example("narrow", flow::Profile::Card)
}

pub fn example() -> Result<(flow::Input, assessment::Evidence, Input)> {
    let model = forecast()?;
    let frozen = case::evaluate(
        &case::Document {
            schema: case::SCHEMA.into(),
            evidence: case::Evidence::Flow(Box::new(model.clone())),
        },
        case::Settings::default(),
        &AtomicBool::new(false),
    )?;
    let mut actual = assessment::scoped_blank(&frozen)?;
    let at = model.at;
    let cutoff = actual.cutoff;
    let card = &model.card;
    let service_scope = service::Scope {
        tenant: card.tenant.clone(),
        service: "orders-api".into(),
        environment: "exercise".into(),
        cohort: "warehouse".into(),
    };
    let key = service::AttemptKey {
        request: "request-51".into(),
        operation: "order-51".into(),
        attempt: "try-51".into(),
        idempotency_scope: "orders-epoch".into(),
        client_incarnation: card.warehouse_id.clone(),
        frontend_connection: model.support.owner.clone(),
        frontend_generation: Some(model.support.session_generation.to_string()),
        stream: "front-3".into(),
    };
    let scope = clock::Scope {
        context: Some(clock::Context {
            issuer: "selector".into(),
            tenant: card.tenant.clone(),
            case: "morning".into(),
            service: service_scope.service.clone(),
            attempt_namespace: "proxy-epoch".into(),
        }),
        network: "lab".into(),
        realm: "W".into(),
        routing_instance: "warehouse".into(),
        stage: "upstream".into(),
        adc: "proxy".into(),
        partition: "orders".into(),
        pool: "active".into(),
    };
    let member = clock::Identity {
        issuer: "directory".into(),
        entity: "worker".into(),
        incarnation: card.a.member.clone(),
    };
    let mut b = Binding {
        forecast: actual.forecast.clone(),
        subject: flow::Subject::A,
        utc_day_ns: clock::Ns(20_000 * DAY),
        scope: scope.clone(),
        service_scope: service_scope.clone(),
        member: member.clone(),
        member_principal: "service-account".into(),
        key: key.clone(),
        principal: "buyer".into(),
        account: "warehouse-account".into(),
        target: "ledger".into(),
        trial: String::new(),
        bridge: "dispatch-51".into(),
        reply: "reply-51".into(),
        receipt: "journal-51".into(),
        transaction: "transaction-51".into(),
    };
    b.trial = b.qualified_trial()?;
    actual.records.retain(|r| {
        r.intended == b.subject
            && r.scope
                .as_ref()
                .is_some_and(|s| matches!(s.site, Site::Dispatch | Site::Client))
    });
    let identity = service::Identity {
        member: member.entity.clone(),
        incarnation: member.incarnation.clone(),
        principal: b.member_principal.clone(),
    };
    let mut transport = None;
    for r in &mut actual.records {
        let s = r.scope.as_mut().context("missing observation scope")?;
        let (id, observer, kind) = if s.site == Site::Dispatch {
            transport = Some(service::Peer {
                identity: identity.clone(),
                connection: s.session.clone().context("missing upstream session")?,
                generation: s.generation.map(|v| v.to_string()),
                translated_tuple: s.header.describe(),
            });
            (&b.bridge, "selector", Kind::Dispatched)
        } else {
            (&b.reply, "client", Kind::Delivered)
        };
        r.id.clone_from(id);
        r.family = observer.into();
        r.trial.clone_from(&b.trial);
        r.actual = Some(b.subject);
        r.known_at = at + 1;
        r.authoritative = true;
        r.linked = true;
        r.kind = kind;
        s.observer = observer.into();
        s.coverage = assessment::Coverage::Event;
    }
    let peer = transport.context("missing upstream evidence")?;
    let stream = "upstream-9".to_owned();
    let exchange = "exchange-51".to_owned();
    let profile = service::Profile {
        dispatch_authority: None,
        scope: service_scope.clone(),
        listener: card.listener_id.clone(),
        rule: "route-orders".into(),
        pool: scope.pool.clone(),
        supports_connection_reuse: true,
        journal_partitions: vec!["shard".into()],
        queue: "warehouse-queue".into(),
        owner: "orders-owner".into(),
    };
    let request = service::Request {
        id: key.request.clone(),
        expected_payload_id: None,
        operation: key.operation.clone(),
        idempotency_scope: key.idempotency_scope.clone(),
        principal: b.principal.clone(),
        account: b.account.clone(),
        target: b.target.clone(),
        deadline: at + 5,
        retry_until: at + 15,
        reconcile_until: Some(at + 30),
        fulfillment_deadline: Some(at + 45),
        attempts: vec![service::Attempt {
            id: key.attempt.clone(),
            client_incarnation: key.client_incarnation.clone(),
            frontend_connection: key.frontend_connection.clone(),
            frontend_generation: key.frontend_generation.clone(),
            stream: key.stream.clone(),
            start: at,
            finish: at + 5,
        }],
    };
    let observers = [
        (
            "client",
            vec![Role::Frontend, Role::Reply, Role::Cache, Role::Timeout],
        ),
        ("selector", vec![Role::Dispatch]),
        ("directory", vec![Role::Identity]),
        ("worker", vec![Role::Exchange, Role::BackendCache]),
        ("ledger", vec![Role::Commit, Role::Coverage]),
    ]
    .into_iter()
    .map(|(name, roles)| service::Observer {
        id: name.into(),
        family: name.into(),
        acquisition: format!("capture-{name}"),
        failure_domain: format!("zone-{name}"),
        origin: service::Origin::Direct,
        scope: service_scope.clone(),
        roles,
        from: 0,
        through: cutoff,
        known_at: at - 60,
    })
    .collect();
    let mut events = Vec::new();
    let mut emit = |id: &str, observer: &str, t: u32, fact| {
        events.push(service::Event {
            id: id.into(),
            observer: observer.into(),
            scope: service_scope.clone(),
            at: t,
            latest: t,
            known_at: t + 1,
            fact,
        })
    };
    emit(
        "directory-51",
        "directory",
        at - 1,
        Fact::Identity {
            identity: identity.clone(),
            from: at - 30,
            through: cutoff,
        },
    );
    emit(
        &b.trial,
        "client",
        at,
        Fact::Accepted {
            key: key.clone(),
            payload_id: None,
            listener: profile.listener.clone(),
            retry_of: None,
        },
    );
    emit(
        &b.bridge,
        "selector",
        at,
        Fact::Bridge {
            key: key.clone(),
            listener: profile.listener.clone(),
            rule: profile.rule.clone(),
            peer: peer.clone(),
            stream: Some(stream.clone()),
            exchange: exchange.clone(),
        },
    );
    emit(
        "server-51",
        "worker",
        at,
        Fact::Exchange {
            peer: peer.clone(),
            stream: Some(stream.clone()),
            exchange,
        },
    );
    emit(
        &b.reply,
        "client",
        at,
        Fact::Reply {
            key: key.clone(),
            source: service::ReplySource::Upstream,
            status: 200,
        },
    );
    emit(
        &b.receipt,
        "ledger",
        at,
        Fact::Commit {
            key: key.clone(),
            payload_id: None,
            principal: b.principal.clone(),
            account: b.account.clone(),
            target: b.target.clone(),
            partition: "shard".into(),
            transaction: b.transaction.clone(),
            producer: Some(identity.clone()),
        },
    );
    emit(
        "closure-51",
        "ledger",
        at + 31,
        Fact::Seal {
            operation: key.operation.clone(),
            idempotency_scope: key.idempotency_scope.clone(),
            principal: b.principal.clone(),
            account: b.account.clone(),
            target: b.target.clone(),
            partition: "shard".into(),
            from: at,
            through: at + 30,
        },
    );
    let members = vec![service::Member {
        scope: service_scope,
        identity,
        pool: profile.pool.clone(),
        rule: profile.rule.clone(),
        from: at - 30,
        through: cutoff,
        known_at: at - 1,
        enabled: true,
        healthy: true,
        draining: false,
        policy_permits: true,
    }];
    let service = service::Input {
        dispatch_windows: Vec::new(),
        cutoff,
        profile,
        requests: vec![request],
        members,
        observers,
        events,
    };
    let ns = |s: u32| clock::Ns(b.utc_day_ns.0 + i64::from(s) * SECOND);
    let selected = clock::Ns(ns(at).0 + 157);
    let valid = clock::Interval {
        from_ns: selected,
        until_ns: ns(cutoff),
    };
    let list = |name: &str| clock::Revision {
        revision: name.into(),
        supersedes: None,
        valid,
        closed: true,
        identities: vec![member.clone()],
    };
    let address = card.a.upstream.dst.into();
    let mut records = Vec::new();
    let mut witness = |id: &str, family: &str, observer, fact| {
        records.push(clock::Observation {
            id: id.into(),
            family: family.into(),
            observer,
            scope: scope.clone(),
            observed_ns: selected,
            known_ns: ns(at + 1),
            precision_ns: 1,
            fact,
        })
    };
    witness(
        "arrival-51",
        "client",
        history::Observer::Client,
        clock::Fact::Arrival {
            attempt: key.attempt.clone(),
            at_ns: ns(at),
        },
    );
    witness(
        "roster-51",
        "selector",
        history::Observer::Selector,
        clock::Fact::Eligible(list("pool-v2")),
    );
    witness(
        "ownership-51",
        "directory",
        history::Observer::Identity,
        clock::Fact::Ownership {
            address,
            list: list("lease-v2"),
        },
    );
    witness(
        &b.bridge,
        "selector",
        history::Observer::Proxy,
        clock::Fact::Dispatch {
            attempt: key.attempt.clone(),
            time: clock::Time::Point(selected),
            address,
            generation: peer.generation.context("missing generation")?,
            stream,
            operation: key.operation,
            identity: None,
        },
    );
    let history = history::Input {
        cutoff,
        records: vec![],
        selection: Some(clock::Query {
            scope,
            attempt: Some(key.attempt),
            time: clock::Time::Interval(clock::Interval {
                from_ns: selected,
                until_ns: clock::Ns(selected.0 + 1),
            }),
            precision_ns: 1,
            cutoff_ns: ns(cutoff),
            prior_cutoff_ns: None,
            records,
        }),
    };
    Ok((
        model,
        actual,
        Input {
            binding: b,
            history,
            service,
            identity_evidence: None,
        },
    ))
}

/// The same measured trial, with synthetic payload IDs on both original records.
pub fn payload_example() -> Result<(flow::Input, assessment::Evidence, Input)> {
    let (model, actual, mut input) = example()?;
    let expected = Some("payload-51".to_owned());
    input.service.requests[0]
        .expected_payload_id
        .clone_from(&expected);
    for event in &mut input.service.events {
        if let Fact::Accepted { payload_id, .. } | Fact::Commit { payload_id, .. } = &mut event.fact
        {
            payload_id.clone_from(&expected);
        }
    }
    Ok((model, actual, input))
}

/// Same frozen flow and measured trial. The historical registry uses its
/// own namespace. Remove identity_evidence to exercise the unresolved case.
pub fn dual_issuer_example() -> Result<(flow::Input, assessment::Evidence, Input)> {
    let (model, actual, mut input) = example()?;
    let b = &input.binding;
    let q = input
        .history
        .selection
        .as_mut()
        .context("missing historical query")?;
    let historical = clock::Identity {
        issuer: "lease-registry".into(),
        entity: "leased-worker".into(),
        incarnation: "lease-51".into(),
    };
    for o in &mut q.records {
        match &mut o.fact {
            clock::Fact::Eligible(list) | clock::Fact::Ownership { list, .. } => {
                list.identities = vec![historical.clone()];
                if o.observer == history::Observer::Identity {
                    o.family.clone_from(&historical.issuer);
                }
            }
            _ => {}
        }
    }
    let at = model.at;
    let ns = |s: u32| clock::Ns(b.utc_day_ns.0 + i64::from(s) * SECOND);
    let observer = service::Observer {
        id: "correspondence-registry".into(),
        family: "registry-exports".into(),
        acquisition: "registry-snapshot".into(),
        failure_domain: "registry-zone".into(),
        origin: service::Origin::Direct,
        scope: b.service_scope.clone(),
        roles: vec![Role::Identity],
        from: at - 30,
        through: input.service.cutoff,
        known_at: at - 30,
    };
    let grant = Grant {
        id: "registry-delegation".into(),
        observer: observer.id.clone(),
        historical_issuer: historical.issuer.clone(),
        service_issuer: b.member.issuer.clone(),
        scope: b.scope.clone(),
        service_scope: b.service_scope.clone(),
        utc_day_ns: b.utc_day_ns,
        known_ns: ns(at - 20),
        valid: clock::Interval {
            from_ns: ns(at - 20),
            until_ns: ns(at + 20),
        },
    };
    let mut mapping = Equivalence {
        id: String::new(),
        grant: grant.id.clone(),
        observer: observer.id.clone(),
        origin: service::Origin::Direct,
        historical,
        service: b.member.clone(),
        service_principal: b.member_principal.clone(),
        trial: b.trial.clone(),
        bridge: b.bridge.clone(),
        key: b.key.clone(),
        address: model.card.a.upstream.dst.into(),
        scope: b.scope.clone(),
        service_scope: b.service_scope.clone(),
        utc_day_ns: b.utc_day_ns,
        observed_ns: ns(at + 1),
        known_ns: ns(at + 2),
        valid: clock::Interval {
            from_ns: ns(at),
            until_ns: ns(at + 1),
        },
    };
    mapping.id = mapping.qualified_id()?;
    input.service.events.push(service::Event {
        id: mapping.id.clone(),
        observer: observer.id.clone(),
        scope: b.service_scope.clone(),
        at: at + 1,
        latest: at + 1,
        known_at: at + 2,
        fact: Fact::Identity {
            identity: service::Identity {
                member: b.member.entity.clone(),
                incarnation: b.member.incarnation.clone(),
                principal: b.member_principal.clone(),
            },
            from: at,
            through: at,
        },
    });
    input.service.observers.push(observer);
    input.identity_evidence = Some(IdentityEvidence {
        grants: vec![grant],
        records: vec![mapping],
    });
    Ok((model, actual, input))
}
