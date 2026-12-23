//! Public synthetic inputs. The evaluator never receives a case name.
use super::*;

pub(super) fn example(name: &str) -> Result<Input> {
    let mut input = super::example(if name == "multiple-effects" {
        "double"
    } else {
        "retry"
    })?;
    input.cutoff = 190;
    for request in &mut input.requests {
        request.reconcile_until = Some(160);
        request.fulfillment_deadline = Some(170);
        for (position, attempt) in request.attempts.iter_mut().enumerate() {
            // Reconnects may reuse both the display name and the stream index.
            attempt.frontend_generation = Some(format!("{}-{}", request.id, position + 1));
            attempt.stream = "1".into();
        }
    }
    let order = &input.requests[0];
    let other = &input.requests[1];
    let first = order.key(&order.attempts[0]);
    let retry = order.key(&order.attempts[1]);
    let separate = other.key(&other.attempts[0]);
    let a = input.members[0].identity.clone();
    let b = input.members[1].identity.clone();
    let mut responder = None;
    let mut initial = None;
    let mut original = None;
    for event in &mut input.events {
        let key = match &mut event.fact {
            Fact::Accepted { key, .. }
            | Fact::Bridge { key, .. }
            | Fact::Reply { key, .. }
            | Fact::Timeout { key }
            | Fact::Commit { key, .. } => Some(key),
            _ => None,
        };
        if let Some(key) = key {
            *key = if key.attempt == first.attempt {
                first.clone()
            } else if key.attempt == retry.attempt {
                retry.clone()
            } else {
                separate.clone()
            };
        }
        match &mut event.fact {
            Fact::Exchange {
                exchange,
                peer,
                stream,
            }
            | Fact::Bridge {
                exchange,
                peer,
                stream,
                ..
            } => {
                let retried = exchange == "X7-retry";
                peer.generation = Some(if retried { "second" } else { "first" }.into());
                *stream = Some(if exchange == "X8" { "3" } else { "1" }.into());
                if retried {
                    peer.identity = b.clone();
                    peer.translated_tuple = "proxy-1/port-3 to worker-B/port-2".into();
                    responder = Some((exchange.clone(), peer.clone()));
                }
            }
            Fact::Commit {
                key,
                producer,
                transaction,
                ..
            } => {
                *producer = Some(if key == &retry { b.clone() } else { a.clone() });
                if key == &first {
                    initial = Some(transaction.clone());
                    original = Some(event.clone());
                }
            }
            _ => {}
        }
    }
    let transaction = initial.unwrap();
    let (exchange, peer) = responder.unwrap();
    let backend = input
        .observers
        .iter_mut()
        .find(|o| o.id == "backend")
        .unwrap();
    backend.roles.push(Role::BackendCache);
    let queue = input
        .observers
        .iter_mut()
        .find(|o| o.id == "queue")
        .unwrap();
    queue.roles.push(Role::FulfillmentCoverage);
    if matches!(name, "journal-absent" | "stream-reused") {
        input
            .events
            .retain(|e| !matches!(&e.fact, Fact::Commit { key, .. } if key.request == order.id));
    }
    if name == "stream-reused" {
        input.events.retain(|e| match &e.fact {
            Fact::Exchange { exchange, .. } => exchange != "X8",
            Fact::Accepted { .. } => true,
            _ => e.fact.operation() != Some((&other.operation, &other.idempotency_scope)),
        });
    }
    if matches!(name, "journal-complete" | "journal-partial") {
        let mut repeated = original.unwrap();
        repeated.id = "journal-observation-copy".into();
        input.events.push(repeated);
    }
    let mut emit = |id: &str, observer: &str, at: u32, fact: Fact| {
        input.events.push(Event {
            id: id.into(),
            observer: observer.into(),
            scope: input.profile.scope.clone(),
            at,
            latest: at,
            known_at: at + 1,
            fact,
        });
    };
    if matches!(
        name,
        "backend-cache" | "journal-complete" | "journal-partial"
    ) {
        emit(
            "backend-hit",
            "backend",
            126,
            Fact::BackendCache {
                key: retry.clone(),
                peer,
                exchange,
                stream: "1".into(),
                transaction: transaction.clone(),
                status: 200,
            },
        );
    }
    if name == "stream-conflict" {
        emit(
            "local-cache",
            "front",
            130,
            Fact::CacheOnly {
                key: retry,
                status: 200,
            },
        );
    }
    if name == "stream-reused" {
        emit(
            "other-cache",
            "front",
            108,
            Fact::CacheOnly {
                key: separate,
                status: 200,
            },
        );
    }
    if matches!(
        name,
        "journal-complete" | "journal-absent" | "journal-partial" | "multiple-effects"
    ) {
        for partition in &input.profile.journal_partitions {
            if matches!(name, "journal-partial" | "multiple-effects") && partition != "P" {
                continue;
            }
            emit(
                &format!("journal-{partition}"),
                "journal",
                161,
                Fact::Seal {
                    operation: order.operation.clone(),
                    idempotency_scope: order.idempotency_scope.clone(),
                    principal: order.principal.clone(),
                    account: order.account.clone(),
                    target: order.target.clone(),
                    partition: partition.clone(),
                    from: 100,
                    through: 160,
                },
            );
        }
    }
    if name == "journal-complete" {
        emit(
            "queue-coverage",
            "queue",
            171,
            Fact::FulfillmentSeal {
                operation: order.operation.clone(),
                idempotency_scope: order.idempotency_scope.clone(),
                principal: order.principal.clone(),
                account: order.account.clone(),
                target: order.target.clone(),
                queue: input.profile.queue.clone(),
                from: 100,
                through: 170,
            },
        );
    }
    if name == "journal-partial" {
        emit(
            "downstream",
            "queue",
            155,
            Fact::Fulfilled {
                operation: order.operation.clone(),
                idempotency_scope: order.idempotency_scope.clone(),
                principal: order.principal.clone(),
                account: order.account.clone(),
                queue: input.profile.queue.clone(),
                transaction,
            },
        );
    }
    Ok(input)
}
