//! Adversarial checks over ordinary public inputs, with one evidence change at a time.
use super::*;

fn event<'a>(input: &'a mut Input, id: &str) -> &'a mut Event {
    input.events.iter_mut().find(|e| e.id == id).unwrap()
}

fn copy(input: &mut Input, source: &str) -> Event {
    let mut value = event(input, source).clone();
    value.id = format!("{source}-other");
    value
}

fn replay(input: &Input) -> Report {
    let expected = evaluate(input).unwrap();
    let mut reversed: Input = serde_json::from_slice(&serde_json::to_vec(input).unwrap()).unwrap();
    reversed.events.reverse();
    reversed.requests.reverse();
    reversed.members.reverse();
    reversed.observers.reverse();
    reversed.profile.journal_partitions.reverse();
    for request in &mut reversed.requests {
        request.attempts.reverse();
    }
    let actual = evaluate(&reversed).unwrap();
    assert_eq!(
        serde_json::to_vec(&expected).unwrap(),
        serde_json::to_vec(&actual).unwrap()
    );
    expected
}

#[test]
fn an_observer_needs_distinct_acquisition_as_well_as_a_distinct_name() {
    let mut input = example("corroborated").unwrap();
    let original = replay(&input);
    let acquisition = input
        .observers
        .iter()
        .find(|o| o.id == "selector")
        .unwrap()
        .acquisition
        .clone();
    input
        .observers
        .iter_mut()
        .find(|o| o.id == "independent")
        .unwrap()
        .acquisition = acquisition;
    let shared = replay(&input);
    assert_eq!(
        shared.requests[0].attempts[0].dispatch,
        original.requests[0].attempts[0].dispatch
    );
    assert_eq!(shared.requests[0].attempts[0].corroboration.verdict, Hold);
    assert_eq!(shared.requests[1], original.requests[1]);
}

#[test]
fn unauthorized_evidence_cannot_create_or_resolve_a_contradiction() {
    let mut input = example("conflict").unwrap();
    let other = replay(&input).requests.pop().unwrap();
    event(&mut input, "cache-T7.1").observer = "backend".into();
    let first = replay(&input);
    assert_eq!(first.requests[0].attempts[0].dispatch.verdict, Clear);
    assert_eq!(first.excluded.len(), 1);
    assert_eq!(first.excluded[0].id, "cache-T7.1");
    assert_eq!(first.requests[1], other);
    input
        .observers
        .iter_mut()
        .find(|o| o.id == "selector")
        .unwrap()
        .origin = Origin::Prediction;
    let predicted = replay(&input);
    for request in &predicted.requests {
        assert_eq!(request.attempts[0].dispatch.verdict, Hold);
        assert_eq!(request.attempts[0].member, None);
    }
}

#[test]
fn a_corrupted_full_attempt_key_cannot_attach_a_receipt_to_a_retry() {
    let mut input = example("retry").unwrap();
    let stable = replay(&input);
    let retry_stream = input.requests[0].attempts[1].stream.clone();
    if let Fact::Commit { key, .. } = &mut event(&mut input, "receipt-T7.1").fact {
        key.stream = retry_stream;
    }
    let report = replay(&input);
    assert_eq!(report.requests[0].server_effect.verdict, Hold);
    assert!(report.requests[0].distinct_commits.is_empty());
    assert_eq!(
        report.requests[0].attempts[1],
        stable.requests[0].attempts[1]
    );
    assert_eq!(report.requests[1], stable.requests[1]);
}

#[test]
fn producer_and_responder_are_separate_and_cache_cannot_create_an_effect() {
    let mut input = example("backend-cache").unwrap();
    let report = replay(&input);
    let order = &report.requests[0];
    assert_eq!(order.attempts[0].timeout.verdict, Clear);
    assert_eq!(order.attempts[0].dispatch.verdict, Clear);
    assert_eq!(order.attempts[1].retry.verdict, Clear);
    assert_eq!(
        order.attempts[1].response_origin,
        Some(ResponseOrigin::BackendCache)
    );
    assert_eq!(order.attempts[1].producer.as_deref(), Some("B"));
    assert_eq!(order.attempts[1].backend_cache.verdict, Clear);
    assert_eq!(
        order.attempts[1].cached_transaction.as_deref(),
        Some("tx-T7.1")
    );
    assert_eq!(order.attempts[1].cached_effect_link.verdict, Clear);
    assert_eq!(order.transactions[0].producer.as_ref().unwrap().member, "A");
    assert_eq!(order.effect.verdict, Clear);
    assert_eq!(order.exactly_once.verdict, Hold);
    input.events.retain(|e| e.id != "receipt-T7.1");
    let without = replay(&input);
    let order = &without.requests[0];
    assert_eq!(order.attempts[1].producer.as_deref(), Some("B"));
    assert_eq!(order.attempts[1].backend_cache.verdict, Clear);
    assert_eq!(order.attempts[1].cached_effect_link.verdict, Hold);
    assert_eq!(order.effect.verdict, Hold);
    assert!(order.transactions.is_empty());
}

#[test]
fn generation_scopes_dispatch_conflicts_and_exchange_assignment() {
    let input = example("stream-conflict").unwrap();
    let report = replay(&input);
    let order = &report.requests[0];
    let prior = &order.attempts[0];
    let disputed = &order.attempts[1];
    assert_eq!(prior.key.stream, disputed.key.stream);
    assert_ne!(
        prior.key.frontend_generation,
        disputed.key.frontend_generation
    );
    assert_eq!(prior.dispatch.verdict, Clear);
    assert_eq!(prior.timeout.verdict, Clear);
    assert_eq!(disputed.dispatch.verdict, Hold);
    assert_eq!(disputed.member, None);
    assert_eq!(disputed.reply_observed.verdict, Clear);
    assert_eq!(disputed.status, Some(200));
    assert_eq!(disputed.producer, None);
    assert_eq!(order.effect.verdict, Clear);
    assert_eq!(report.unassigned_exchanges, ["X7-retry"]);
    assert!(disputed.dispatch.witnesses.contains(&"local-cache".into()));
    assert!(disputed.dispatch.witnesses.contains(&"bridge-T7.2".into()));
    assert_eq!(report.requests[1].attempts[0].dispatch.verdict, Clear);
    let mut fixed = input.clone();
    if let Fact::CacheOnly { key, .. } = &mut event(&mut fixed, "local-cache").fact {
        key.frontend_generation = prior.key.frontend_generation.clone();
    }
    let regenerated = replay(&fixed);
    assert_eq!(regenerated.requests[0].attempts[1].dispatch.verdict, Clear);
    assert_eq!(regenerated.excluded[0].id, "local-cache");
}

#[test]
fn duplicate_reports_with_conflicting_producers_do_not_merge_attribution() {
    let mut input = example("backend-cache").unwrap();
    let mut duplicate = copy(&mut input, "receipt-T7.1");
    if let Fact::Commit { producer, .. } = &mut duplicate.fact {
        *producer = Some(input.members[1].identity.clone());
    }
    input.events.push(duplicate);
    let report = replay(&input);
    let r = &report.requests[0];
    assert_eq!(r.duplicate_reports, 0);
    assert_eq!(r.transactions.len(), 1);
    assert_eq!(r.transactions[0].producer, None);
    assert_eq!(r.transactions[0].producer_evidence.verdict, Hold);
    assert_eq!(r.effect.verdict, Clear);
    assert_eq!(r.attempts[1].producer.as_deref(), Some("B"));
}

#[test]
fn closure_needs_every_tick_of_every_partition_independently_of_downstream_coverage() {
    let mut input = example("journal-complete").unwrap();
    let report = replay(&input);
    let r = &report.requests[0];
    assert_eq!(
        r.journal_coverage.required,
        TimeRange {
            from: 100,
            through: 160
        }
    );
    assert_eq!(r.deadline_coverage.required.through, 140);
    assert_eq!(r.journal.witnesses, ["journal-P", "journal-Q"]);
    assert_eq!(r.journal.verdict, Clear);
    assert_eq!(r.exactly_once.verdict, Clear);
    assert_eq!(r.duplicate_reports, 1);
    assert_eq!(
        r.transactions[0].reports,
        ["journal-observation-copy", "receipt-T7.1"]
    );
    assert_eq!(r.effect.verdict, Clear);
    assert_eq!(r.fulfillment.verdict, Block);
    assert_eq!(r.fulfillment.witnesses, ["queue-coverage"]);
    assert_eq!(
        r.fulfillment_coverage.as_ref().unwrap().required.through,
        170
    );
    assert_eq!(r.fulfillment_observed.verdict, Hold);

    let mut tail = copy(&mut input, "journal-Q");
    if let Fact::Seal { from, .. } = &mut tail.fact {
        *from = 158;
    }
    if let Fact::Seal { through, .. } = &mut event(&mut input, "journal-Q").fact {
        *through = 156;
    }
    input.events.push(tail);
    let partial = replay(&input);
    let order = &partial.requests[0];
    assert_eq!(
        order.journal_coverage.partitions[1].gaps,
        [TimeRange {
            from: 157,
            through: 157
        }]
    );
    assert_eq!(order.journal.verdict, Hold);
    assert_eq!(order.exactly_once.verdict, Hold);
    assert_eq!(order.deadline_coverage.finding.verdict, Clear);
    assert_eq!(order.fulfillment, r.fulfillment);
    if let Fact::Seal { from, .. } = &mut event(&mut input, "journal-Q-other").fact {
        *from = 157;
    }
    assert_eq!(replay(&input).requests[0].exactly_once.verdict, Clear);
    input.requests[0].reconcile_until = Some(161);
    let extended = replay(&input);
    assert_eq!(extended.requests[0].journal.verdict, Hold);
    assert_eq!(extended.requests[0].effect, r.effect);
    assert_eq!(extended.requests[0].fulfillment, r.fulfillment);
}

#[test]
fn downstream_deadline_does_not_reuse_the_commit_deadline_or_require_journal_closure() {
    let mut input = example("journal-partial").unwrap();
    let report = replay(&input);
    let r = &report.requests[0];
    assert_eq!(r.journal.verdict, Hold);
    assert_eq!(r.journal_coverage.partitions[1].partition, "Q");
    assert_eq!(
        r.journal_coverage.partitions[1].gaps,
        [TimeRange {
            from: 100,
            through: 160
        }]
    );
    assert_eq!(r.exactly_once.verdict, Hold);
    assert_eq!(r.fulfillment.verdict, Clear);
    assert_eq!(r.deliveries[0].time.from, 155);
    assert!(r.deliveries[0].time.from > r.deadline);
    assert_eq!(r.deliveries[0].timeliness.verdict, Clear);
    assert_eq!(
        r.fulfillment.witnesses,
        ["downstream", "journal-observation-copy", "receipt-T7.1"]
    );
    assert_eq!(
        r.fulfillment_coverage.as_ref().unwrap().finding.verdict,
        Hold
    );
    input.requests[0].fulfillment_deadline = Some(155);
    assert_eq!(replay(&input).requests[0].fulfillment.verdict, Clear);
    input.requests[0].fulfillment_deadline = Some(154);
    let late = replay(&input);
    let order = &late.requests[0];
    assert_eq!(order.deliveries[0].timeliness.verdict, Block);
    assert_eq!(order.fulfillment_observed.verdict, Clear);
    assert_eq!(order.fulfillment.verdict, Hold);
    assert_eq!(order.effect, r.effect);
    let mut full = example("journal-complete").unwrap();
    input
        .events
        .push(event(&mut full, "queue-coverage").clone());
    assert_eq!(replay(&input).requests[0].fulfillment.verdict, Block);
    let completion = event(&mut input, "downstream");
    completion.at = 153;
    let straddling = replay(&input);
    assert_eq!(
        straddling.requests[0].deliveries[0].timeliness.verdict,
        Hold
    );
    assert_eq!(straddling.requests[0].fulfillment.verdict, Hold);
}

#[test]
fn a_scoped_downstream_seal_cannot_be_inferred_from_journal_coverage() {
    for mutation in 0..8 {
        let mut input = example("journal-complete").unwrap();
        let seal = event(&mut input, "queue-coverage");
        if let Fact::FulfillmentSeal {
            operation,
            idempotency_scope,
            account,
            principal,
            target,
            queue,
            through,
            ..
        } = &mut seal.fact
        {
            match mutation {
                0 => operation.push('x'),
                1 => idempotency_scope.push('x'),
                2 => account.push('x'),
                3 => principal.push('x'),
                4 => target.push('x'),
                5 => queue.push('x'),
                6 => *through -= 1,
                _ => seal.observer = "journal".into(),
            }
        }
        let report = replay(&input);
        let r = &report.requests[0];
        assert_eq!(r.journal.verdict, Clear);
        assert_eq!(r.exactly_once.verdict, Clear);
        assert_eq!(r.fulfillment.verdict, Hold);
    }
}

#[test]
fn successful_retry_does_not_disprove_closed_journal_absence() {
    let mut input = example("journal-absent").unwrap();
    let report = replay(&input);
    let order = &report.requests[0];
    assert_eq!(order.attempts[1].status, Some(200));
    assert_eq!(
        order.attempts[1].response_origin,
        Some(ResponseOrigin::Upstream)
    );
    assert_eq!(order.effect.verdict, Block);
    assert_eq!(order.effect.witnesses, ["journal-P", "journal-Q"]);
    assert_eq!(order.exactly_once.verdict, Block);
    assert_eq!(order.fulfillment.verdict, Hold);
    assert_eq!(order.server_effect.verdict, Hold);
    assert!(order.transactions.is_empty());
    if let Fact::Seal { account, .. } = &mut event(&mut input, "journal-Q").fact {
        account.push('x');
    }
    let partial = replay(&input);
    assert_eq!(partial.requests[0].effect.verdict, Hold);
    assert_eq!(partial.requests[0].effect.witnesses, ["journal-P"]);
    assert_eq!(partial.requests[0].exactly_once.verdict, Hold);
    assert_eq!(partial.requests[0].attempts, order.attempts);
}

#[test]
fn another_operations_cache_event_can_neither_conflict_nor_create_a_commit() {
    let mut input = example("stream-reused").unwrap();
    let report = replay(&input);
    let order = &report.requests[0];
    assert_eq!(order.attempts.len(), 2);
    assert!(order.attempts.iter().all(|a| a.dispatch.verdict == Clear));
    assert_eq!(order.attempts[1].status, Some(200));
    assert_eq!(order.effect.verdict, Hold);
    assert_eq!(order.exactly_once.verdict, Hold);
    assert_eq!(order.fulfillment.verdict, Hold);
    assert!(order.distinct_commits.is_empty());
    assert!(!order.operation_evidence.contains(&"other-cache".into()));
    let other = &report.requests[1].attempts[0];
    assert_eq!(other.key.stream, order.attempts[1].key.stream);
    assert_ne!(
        other.key.frontend_generation,
        order.attempts[1].key.frontend_generation
    );
    assert_eq!(other.response_origin, Some(ResponseOrigin::FrontendCache));
    assert_eq!(other.dispatch.verdict, Block);
    let unrelated = report
        .observations
        .iter()
        .find(|o| o.event.id == "other-cache")
        .unwrap();
    assert_eq!(unrelated.request.as_deref(), Some("T8"));
    assert_eq!(unrelated.event.observer, "front");
    assert_eq!(unrelated.family, "frontend");
    input.events.retain(|e| e.id != "other-cache");
    assert_eq!(replay(&input).requests[0], *order);
}

#[test]
fn multiple_effects_are_conclusive_with_an_incomplete_population() {
    let mut input = example("multiple-effects").unwrap();
    let report = replay(&input);
    let r = &report.requests[0];
    assert_eq!(r.journal.verdict, Hold);
    assert_eq!(r.distinct_commits, ["tx-T7.1", "tx-T7.2"]);
    assert_eq!(r.duplicate_reports, 1);
    assert_eq!(r.transactions[0].producer.as_ref().unwrap().member, "A");
    assert_eq!(r.transactions[1].producer.as_ref().unwrap().member, "B");
    assert_eq!(r.exactly_once.verdict, Block);
    assert_eq!(r.effect.verdict, Clear);
    assert_eq!(r.fulfillment.verdict, Hold);
    assert_eq!(r.attempts[0].connection, r.attempts[1].connection);
    assert_ne!(
        r.attempts[0].peer.as_ref().unwrap().generation,
        r.attempts[1].peer.as_ref().unwrap().generation
    );
    assert_eq!(report.backend_connections.len(), 2);
    let late = event(&mut input, "receipt-T7.2");
    late.at = 165;
    late.latest = 165;
    late.known_at = 166;
    let successor = replay(&input);
    let q = &successor.requests[0];
    assert_eq!(q.transactions[1].timeliness.verdict, Block);
    assert_eq!(q.transactions[0], r.transactions[0]);
    assert_eq!(q.journal_coverage.required.through, 165);
    assert_eq!(q.exactly_once.verdict, Block);
    assert_eq!(q.effect.verdict, Clear);
    input.events.retain(|e| e.id != "receipt-T7.2");
    assert_eq!(replay(&input).requests[0].exactly_once.verdict, Hold);
}

#[test]
fn backend_cache_evidence_must_name_the_right_exchange_generation_stream_and_status() {
    let mut baseline = example("backend-cache").unwrap();
    let known = replay(&baseline);
    for mutation in 0..7 {
        let mut input = baseline.clone();
        let hit = event(&mut input, "backend-hit");
        if let Fact::BackendCache {
            peer,
            exchange,
            stream,
            status,
            ..
        } = &mut hit.fact
        {
            match mutation {
                0 => peer.generation = Some("other".into()),
                1 => peer.translated_tuple.push('x'),
                2 => exchange.push('x'),
                3 => stream.push('x'),
                4 => *status = 404,
                5 => {
                    hit.at = 121;
                    hit.latest = 121;
                }
                _ => peer.identity.principal.push('x'),
            }
        }
        let report = replay(&input);
        let retry = &report.requests[0].attempts[1];
        assert_eq!(retry.response.verdict, Hold);
        assert_eq!(retry.status, Some(200));
        assert_eq!(retry.producer, None);
        match mutation {
            // A cache record can contradict the same-generation peer or
            // stream binding, while never acting as a positive bridge.
            1 | 2 | 3 | 6 => {
                assert_eq!(retry.dispatch.verdict, Hold);
                assert!(retry.dispatch.witnesses.contains(&"backend-hit".into()));
                assert!(retry.dispatch.witnesses.contains(&"bridge-T7.2".into()));
                assert_eq!(retry.member, None);
            }
            _ => assert_eq!(retry.dispatch, known.requests[0].attempts[1].dispatch),
        }
        assert_eq!(
            report.requests[0].transactions,
            known.requests[0].transactions
        );
        assert_eq!(report.requests[1], known.requests[1]);
    }
    event(&mut baseline, "backend-hit").observer = "front".into();
    let unqualified = replay(&baseline);
    let retry = &unqualified.requests[0].attempts[1];
    assert_eq!(retry.response_origin, Some(ResponseOrigin::Upstream));
    assert_eq!(retry.backend_cache.verdict, Hold);
    assert_eq!(unqualified.excluded[0].id, "backend-hit");
}

#[test]
fn a_cached_transaction_link_needs_an_earlier_authorized_effect_in_the_same_operation() {
    let mut input = example("backend-cache").unwrap();
    if let Fact::BackendCache { transaction, .. } = &mut event(&mut input, "backend-hit").fact {
        *transaction = "tx-T8.1".into();
    }
    let report = replay(&input);
    assert_eq!(
        report.requests[0].attempts[1].cached_effect_link.verdict,
        Hold
    );
    assert_eq!(report.requests[0].attempts[1].backend_cache.verdict, Clear);
    let mut input = example("backend-cache").unwrap();
    let commit = event(&mut input, "receipt-T7.1");
    commit.at = 127;
    commit.latest = 127;
    commit.known_at = 129;
    let report = replay(&input);
    let retry = &report.requests[0].attempts[1];
    assert_eq!(retry.cached_effect_link.verdict, Hold);
    assert_eq!(
        retry.cached_effect_link.witnesses,
        ["backend-hit", "receipt-T7.1"]
    );
    assert_eq!(retry.producer.as_deref(), Some("B"));
    assert_eq!(report.requests[0].effect.verdict, Clear);
}

#[test]
fn conflicting_reports_on_a_single_transaction_do_not_imply_two_effects_or_known_misdirection() {
    let mut input = example("journal-complete").unwrap();
    if let Fact::Commit { account, .. } = &mut event(&mut input, "journal-observation-copy").fact {
        account.push('x');
    }
    let report = replay(&input);
    let r = &report.requests[0];
    assert_eq!(r.attempts[0].account.verdict, Hold);
    assert_eq!(r.attempts[0].principal.verdict, Clear);
    assert_eq!(r.duplicate_reports, 0);
    assert_eq!(r.transactions.len(), 1);
    assert_eq!(r.transactions[0].identity.verdict, Hold);
    assert_eq!(r.effect.verdict, Hold);
    assert_eq!(r.exactly_once.verdict, Hold);
    assert_eq!(r.attempts[1].cached_effect_link.verdict, Hold);
    assert_eq!(r.fulfillment.verdict, Block);
}

#[test]
fn reuse_of_a_stream_and_exchange_label_does_not_merge_transport_generations() {
    let mut input = example("backend-cache").unwrap();
    for e in &mut input.events {
        match &mut e.fact {
            Fact::Bridge { exchange, .. }
            | Fact::Exchange { exchange, .. }
            | Fact::BackendCache { exchange, .. }
                if exchange == "X7-retry" =>
            {
                *exchange = "X7".into()
            }
            _ => {}
        }
    }
    let full = replay(&input);
    assert!(
        full.requests[0]
            .attempts
            .iter()
            .all(|a| a.dispatch.verdict == Clear)
    );
    assert_eq!(
        full.requests[0].attempts[1].response_origin,
        Some(ResponseOrigin::BackendCache)
    );
    assert_eq!(full.backend_connections.len(), 2);
    input.events.retain(|e| e.id != "bridge-T7.2");
    let partial = replay(&input);
    assert_eq!(partial.unassigned_exchanges, ["X7"]);
    let second = partial
        .backend_connections
        .iter()
        .find(|c| c.peer.generation.as_deref() == Some("second"))
        .unwrap();
    assert_eq!(second.bindings[0].attempt, None);
    assert_eq!(
        partial.requests[0].attempts[0],
        full.requests[0].attempts[0]
    );
    assert_eq!(partial.requests[0].attempts[1].dispatch.verdict, Hold);
    assert_eq!(partial.requests[0].attempts[1].response.verdict, Hold);
    assert_eq!(partial.requests[1], full.requests[1]);
}

#[test]
fn unqualified_or_still_future_coverage_cannot_close_a_deadline() {
    let mut input = example("journal-complete").unwrap();
    input.cutoff = 170;
    let prior = replay(&input);
    let r = &prior.requests[0];
    assert_eq!(r.journal.verdict, Clear);
    assert_eq!(r.fulfillment.verdict, Hold);
    assert!(
        prior
            .observations
            .iter()
            .all(|o| o.event.id != "queue-coverage")
    );
    let mut without = input.clone();
    without.events.retain(|e| e.id != "queue-coverage");
    assert_eq!(prior, replay(&without));
    input.cutoff = 172;
    assert_eq!(replay(&input).requests[0].fulfillment.verdict, Block);
    let source = input
        .observers
        .iter_mut()
        .find(|o| o.id == "queue")
        .unwrap();
    source.from = 101;
    let underqualified = replay(&input);
    assert_eq!(underqualified.requests[0].fulfillment.verdict, Hold);
    assert_eq!(underqualified.excluded[0].id, "queue-coverage");
}

#[test]
fn claims_have_only_scoped_qualified_witnesses_and_no_injected_fields() {
    for name in [
        "backend-cache",
        "journal-complete",
        "journal-partial",
        "journal-absent",
        "stream-conflict",
        "stream-reused",
        "multiple-effects",
    ] {
        let input = example(name).unwrap();
        let report = replay(&input);
        assert!(report.excluded.is_empty(), "{name}");
        let visible = report
            .observations
            .iter()
            .map(|o| o.event.id.as_str())
            .collect::<BTreeSet<_>>();
        assert_eq!(visible.len(), input.events.len());
        for order in &report.requests {
            for c in [
                &order.effect,
                &order.journal,
                &order.exactly_once,
                &order.fulfillment,
                &order.owner_acceptance,
                &order.fulfillment_observed,
            ] {
                assert!(c.witnesses.iter().all(|id| visible.contains(id.as_str())));
                assert!(c.witnesses.windows(2).all(|pair| pair[0] < pair[1]));
                assert!(!c.reason.is_empty());
                assert!(c.verdict == Clear || !c.next_action.is_empty());
            }
        }
        let mut injected = serde_json::to_value(&input).unwrap();
        injected["requests"][0]["fulfillment"] = serde_json::json!("clear");
        assert!(serde_json::from_value::<Input>(injected).is_err());
        assert_eq!(
            serde_json::from_slice::<Report>(&serde_json::to_vec(&report).unwrap()).unwrap(),
            report
        );
    }
}

#[test]
fn a_same_attempt_upstream_reply_disputes_local_cache_dispatch_even_without_a_bridge() {
    let mut input = example("cache").unwrap();
    let original = replay(&input);
    let mut observer = input
        .observers
        .iter()
        .find(|o| o.id == "front")
        .unwrap()
        .clone();
    observer.id = "other-reply".into();
    observer.family = "other-authority".into();
    observer.acquisition = "other-acquisition".into();
    observer.failure_domain = "other-domain".into();
    observer.roles = vec![Role::Reply];
    input.observers.push(observer);
    let mut reply = copy(&mut input, "cache-T7.1");
    reply.observer = "other-reply".into();
    reply.fact = Fact::Reply {
        key: reply.fact.key().unwrap().clone(),
        source: ReplySource::Upstream,
        status: 200,
    };
    input.events.push(reply);
    let report = replay(&input);
    let attempt = &report.requests[0].attempts[0];
    assert_eq!(attempt.dispatch.verdict, Hold);
    assert_eq!(
        attempt.dispatch.witnesses,
        ["cache-T7.1", "cache-T7.1-other"]
    );
    assert_eq!(attempt.member, None);
    assert_eq!(attempt.response.verdict, Hold);
    assert_eq!(attempt.reply_observed.verdict, Clear);
    assert_eq!(attempt.status, Some(200));
    assert_eq!(report.requests[1], original.requests[1]);
    if let Fact::Reply { source, .. } = &mut event(&mut input, "cache-T7.1-other").fact {
        *source = ReplySource::Frontend;
    }
    assert_eq!(
        replay(&input).requests[0].attempts[0].dispatch.verdict,
        Block
    );
    event(&mut input, "cache-T7.1-other").observer = "journal".into();
    assert_eq!(replay(&input).requests[0], original.requests[0]);
}

#[test]
fn a_preoperation_orphan_cannot_reopen_closed_downstream_absence() {
    let mut input = example("journal-complete").unwrap();
    let original = replay(&input);
    let order = &input.requests[0];
    input.events.push(Event {
        id: "orphan".into(),
        observer: "queue".into(),
        scope: input.profile.scope.clone(),
        at: 90,
        latest: 90,
        known_at: 91,
        fact: Fact::Fulfilled {
            operation: order.operation.clone(),
            idempotency_scope: order.idempotency_scope.clone(),
            principal: order.principal.clone(),
            account: order.account.clone(),
            queue: input.profile.queue.clone(),
            transaction: "unrelated".into(),
        },
    });
    let report = replay(&input);
    assert_eq!(
        report.requests[0].fulfillment,
        original.requests[0].fulfillment
    );
    assert_eq!(
        report.requests[0].fulfillment_observed,
        original.requests[0].fulfillment_observed
    );
    assert!(report.requests[0].deliveries.is_empty());
    assert_eq!(report.requests[1], original.requests[1]);
    let orphan = event(&mut input, "orphan");
    orphan.latest = 100;
    orphan.known_at = 101;
    // At least one feasible instant now falls inside the operation.
    assert_eq!(replay(&input).requests[0].fulfillment.verdict, Hold);
}

#[test]
fn a_transport_generation_cannot_have_two_peers_even_on_distinct_streams() {
    let mut input = example("journal-complete").unwrap();
    let stable = replay(&input);
    let second_peer = input.members[1].identity.clone();
    for mutation in 0..3 {
        let mut altered = input.clone();
        for id in ["bridge-T8.1", "exchange-T8.1"] {
            match &mut event(&mut altered, id).fact {
                Fact::Bridge { peer, .. } | Fact::Exchange { peer, .. } => {
                    if mutation != 1 {
                        peer.identity = second_peer.clone();
                    }
                    if mutation != 2 {
                        peer.translated_tuple = "another translated tuple".into();
                    }
                }
                _ => unreachable!(),
            }
        }
        for reuse in [true, false] {
            altered.profile.supports_connection_reuse = reuse;
            let report = replay(&altered);
            for order in &report.requests {
                let attempt = &order.attempts[0];
                assert_eq!(attempt.dispatch.verdict, Hold);
                assert_eq!(attempt.member, None);
                for id in [
                    "bridge-T7.1",
                    "exchange-T7.1",
                    "bridge-T8.1",
                    "exchange-T8.1",
                ] {
                    assert!(attempt.dispatch.witnesses.contains(&id.to_string()));
                }
            }
            assert_eq!(
                report.requests[0].attempts[1],
                stable.requests[0].attempts[1]
            );
            assert_eq!(report.requests[0].effect, stable.requests[0].effect);
            assert_eq!(report.requests[1].effect, stable.requests[1].effect);
            assert_eq!(report.backend_connections.len(), 1);
            assert_eq!(
                report.backend_connections[0].peer.generation.as_deref(),
                Some("second")
            );
            assert_eq!(report.unassigned_exchanges, ["X7", "X8"]);
        }
    }
    input.profile.supports_connection_reuse = false;
    let disabled = replay(&input);
    assert_eq!(disabled.requests[0].attempts[0].dispatch.verdict, Hold);
    assert_eq!(disabled.requests[0].attempts[1].dispatch.verdict, Clear);
    assert_eq!(disabled.requests[1].attempts[0].dispatch.verdict, Hold);
}

#[test]
fn legacy_connection_names_scope_repeated_exchange_names() {
    let mut input = example("shared").unwrap();
    input.profile.supports_connection_reuse = false;
    for id in ["bridge-T8.1", "exchange-T8.1"] {
        match &mut event(&mut input, id).fact {
            Fact::Bridge { peer, exchange, .. } | Fact::Exchange { peer, exchange, .. } => {
                peer.connection = "V".into();
                peer.translated_tuple = "different translated tuple".into();
                *exchange = "X7".into();
            }
            _ => unreachable!(),
        }
    }
    let report = replay(&input);
    assert!(
        report
            .requests
            .iter()
            .all(|r| r.attempts[0].dispatch.verdict == Clear)
    );
    assert_eq!(report.backend_connections.len(), 2);
    assert!(report.unassigned_exchanges.is_empty());
    assert_eq!(report.backend_connections[0].attempts, ["T7.1"]);
    assert_eq!(report.backend_connections[1].attempts, ["T8.1"]);
}

#[test]
fn compatible_duplicate_report_uses_the_common_time_for_journal_closure() {
    let mut input = example("journal-complete").unwrap();
    let baseline = replay(&input);
    let receipt = event(&mut input, "journal-observation-copy");
    receipt.latest = 180;
    receipt.known_at = 181;
    let current = replay(&input);
    let r = &current.requests[0];
    assert_eq!(
        r.transactions[0].time,
        Some(TimeRange {
            from: 107,
            through: 107
        })
    );
    assert_eq!(r.duplicate_reports, 1);
    assert_eq!(r.journal_coverage, baseline.requests[0].journal_coverage);
    assert_eq!(r.exactly_once.verdict, Clear);
    let receipt = event(&mut input, "receipt-T7.1");
    receipt.latest = 175;
    receipt.known_at = 176;
    let later = replay(&input);
    assert_eq!(later.requests[0].journal_coverage.required.through, 175);
    assert_eq!(later.requests[0].exactly_once.verdict, Hold);
}

#[test]
fn identity_conflict_after_the_deadline_does_not_erase_a_proven_miss() {
    let mut input = example("journal-complete").unwrap();
    for id in ["receipt-T7.1", "journal-observation-copy"] {
        let receipt = event(&mut input, id);
        receipt.at = 145;
        receipt.latest = 145;
        receipt.known_at = 146;
    }
    if let Fact::Commit { account, .. } = &mut event(&mut input, "journal-observation-copy").fact {
        account.push('x');
    }
    let report = replay(&input);
    let r = &report.requests[0];
    assert_eq!(r.transactions[0].identity.verdict, Hold);
    assert_eq!(r.transactions[0].timeliness.verdict, Block);
    assert_eq!(r.effect.verdict, Block);
    assert!(r.effect.witnesses.contains(&"journal-Q".into()));
    assert_eq!(r.exactly_once.verdict, Hold);
    input.events.retain(|e| e.id != "journal-Q");
    assert_eq!(replay(&input).requests[0].effect.verdict, Hold);
}

#[test]
fn positive_cached_effect_link_cites_its_full_producer_chain() {
    let input = example("backend-cache").unwrap();
    let report = replay(&input);
    let link = &report.requests[0].attempts[1].cached_effect_link;
    assert_eq!(link.verdict, Clear);
    for id in [
        "backend-hit",
        "receipt-T7.1",
        "accepted-T7.2",
        "exchange-T7.2",
        "identity-B",
        "bridge-T7.2",
    ] {
        assert!(link.witnesses.contains(&id.to_string()), "{id}");
        let mut without = input.clone();
        without.events.retain(|e| e.id != id);
        assert_eq!(
            replay(&without).requests[0].attempts[1]
                .cached_effect_link
                .verdict,
            Hold,
            "{id}"
        );
    }
}

#[test]
fn reconcile_same_bridge_times_before_testing_member_ownership() {
    let mut input = example("corroborated").unwrap();
    if let Fact::Identity { from, .. } = &mut event(&mut input, "identity-A").fact {
        *from = 102;
    }
    let independent = event(&mut input, "corroboration-T7.1");
    independent.at = 101;
    independent.latest = 103;
    independent.known_at = 104;
    let mut expired = copy(&mut input, "identity-A");
    if let Fact::Identity {
        from,
        through,
        identity,
    } = &mut expired.fact
    {
        *from = 101;
        *through = 101;
        identity.principal = "other-owner".into();
    }
    input.events.push(expired);
    let report = replay(&input);
    let a = &report.requests[0].attempts[0];
    assert_eq!(a.dispatch.verdict, Clear);
    assert_eq!(a.corroboration.verdict, Clear);
    assert!(!a.dispatch.witnesses.contains(&"identity-A-other".into()));
    if let Fact::Identity { through, .. } = &mut event(&mut input, "identity-A-other").fact {
        *through = 102;
    }
    assert_eq!(
        replay(&input).requests[0].attempts[0].dispatch.verdict,
        Hold
    );
}

#[test]
fn durable_effect_that_predates_acceptance_cannot_be_attributed_to_the_attempt() {
    let mut input = example("journal-complete").unwrap();
    for (id, at) in [
        ("accepted-T7.1", 108),
        ("bridge-T7.1", 109),
        ("exchange-T7.1", 110),
    ] {
        let e = event(&mut input, id);
        e.at = at;
        e.latest = at;
        e.known_at = at + 1;
    }
    let report = replay(&input);
    let r = &report.requests[0];
    assert_eq!(r.server_effect.verdict, Clear);
    assert_eq!(r.attempts[0].dispatch.verdict, Clear);
    assert_eq!(r.attempts[0].server_effect.verdict, Hold);
    assert_eq!(
        r.attempts[0].server_effect.witnesses,
        ["accepted-T7.1", "journal-observation-copy", "receipt-T7.1"]
    );
    assert_eq!(
        r.transactions[0].time,
        Some(TimeRange {
            from: 107,
            through: 107
        })
    );
    assert!(r.transactions[0].attempts.is_empty());
    input.events.retain(|e| e.id != "accepted-T7.1");
    let missing = replay(&input);
    assert_eq!(missing.requests[0].attempts[0].server_effect.verdict, Clear);
}

#[test]
fn misdirected_effect_and_absence_of_a_matching_effect_are_distinct() {
    let open = replay(&example("wrong-account").unwrap());
    let order = &open.requests[0];
    assert_eq!(order.server_effect.verdict, Clear);
    assert_eq!(order.attempts[0].account.verdict, Block);
    assert_eq!(order.effect.verdict, Block);
    assert_eq!(order.matching_effect.verdict, Hold);
    assert_eq!(order.matching_by_deadline.verdict, Hold);
    assert_eq!(order.matching_effect.witnesses, ["receipt-T7.1"]);

    for property in 0..3 {
        let mut input = example("journal-complete").unwrap();
        for id in ["receipt-T7.1", "journal-observation-copy"] {
            if let Fact::Commit {
                principal,
                account,
                target,
                ..
            } = &mut event(&mut input, id).fact
            {
                match property {
                    0 => principal.push('x'),
                    1 => account.push('x'),
                    _ => target.push('x'),
                }
            }
        }
        let closed = replay(&input);
        let r = &closed.requests[0];
        assert_eq!(r.effect.verdict, Block);
        assert_eq!(r.matching_effect.verdict, Block);
        assert_eq!(r.matching_by_deadline.verdict, Block);
        assert_eq!(
            r.matching_effect.witnesses,
            [
                "journal-P",
                "journal-Q",
                "journal-observation-copy",
                "receipt-T7.1"
            ]
        );
        input.events.retain(|e| e.id != "journal-Q");
        let incomplete = replay(&input);
        assert_eq!(incomplete.requests[0].matching_effect.verdict, Hold);
        assert_eq!(incomplete.requests[0].matching_by_deadline.verdict, Hold);
        assert_eq!(incomplete.requests[0].effect, r.effect);
    }
}

#[test]
fn one_authorized_transaction_remains_evidence_beside_wrong_and_conflicting_transactions() {
    let mut input = example("multiple-effects").unwrap();
    if let Fact::Commit { account, .. } = &mut event(&mut input, "receipt-T7.2").fact {
        account.push('x');
    }
    let mixed = replay(&input);
    let r = &mixed.requests[0];
    assert_eq!(r.effect.verdict, Block);
    assert_eq!(r.exactly_once.verdict, Block);
    assert_eq!(r.matching_effect.verdict, Clear);
    assert_eq!(r.matching_by_deadline.verdict, Clear);
    assert_eq!(
        r.matching_effect.witnesses,
        ["duplicate-T7.1", "receipt-T7.1"]
    );
    let mut contradiction = copy(&mut input, "receipt-T7.2");
    if let Fact::Commit { account, .. } = &mut contradiction.fact {
        *account = input.requests[0].account.clone();
    }
    input.events.push(contradiction);
    let disputed = replay(&input);
    assert_eq!(disputed.requests[0].transactions[1].identity.verdict, Hold);
    assert_eq!(disputed.requests[0].matching_effect, r.matching_effect);
    assert_eq!(
        disputed.requests[0].matching_by_deadline,
        r.matching_by_deadline
    );
    input
        .events
        .retain(|e| e.id != "receipt-T7.1" && e.id != "duplicate-T7.1");
    let only_disputed = replay(&input);
    assert_eq!(only_disputed.requests[0].matching_effect.verdict, Hold);
    assert_eq!(only_disputed.requests[0].matching_by_deadline.verdict, Hold);
}

#[test]
fn a_late_identity_match_and_a_proven_deadline_miss_can_coexist() {
    let mut input = example("journal-complete").unwrap();
    for (at, latest, expected) in [(141, 145, Block), (140, 145, Hold), (140, 140, Clear)] {
        for id in ["receipt-T7.1", "journal-observation-copy"] {
            let e = event(&mut input, id);
            e.at = at;
            e.latest = latest;
            e.known_at = latest + 1;
        }
        let report = replay(&input);
        let r = &report.requests[0];
        assert_eq!(r.matching_effect.verdict, Clear);
        assert_eq!(r.matching_by_deadline.verdict, expected);
        assert_eq!(r.exactly_once.verdict, Clear);
    }

    let mut input = example("journal-absent").unwrap();
    for id in ["journal-P", "journal-Q"] {
        if let Fact::Seal { through, .. } = &mut event(&mut input, id).fact {
            *through = 140;
        }
    }
    let report = replay(&input);
    let r = &report.requests[0];
    assert_eq!(r.matching_effect.verdict, Hold);
    assert_eq!(r.matching_by_deadline.verdict, Block);
    assert_eq!(r.matching_by_deadline.witnesses, ["journal-P", "journal-Q"]);
    assert_eq!(r.exactly_once.verdict, Hold);
}

#[test]
fn membership_at_an_inclusive_boundary_does_not_change_which_peer_was_observed() {
    let mut input = example("shared").unwrap();
    input.members[0].through = 102;
    input.members[1].from = 103;
    let baseline = replay(&input);
    let order = &baseline.requests[0];
    let a = &order.attempts[0];
    assert!(a.eligible.is_empty());
    assert!(a.eligible_whole_window.is_empty());
    assert_eq!(a.eligible_possible, ["A", "B"]);
    assert_eq!(order.eligible_possible, ["A", "B"]);
    assert_eq!(
        a.dispatch_window,
        Some(TimeRange {
            from: 102,
            through: 102
        })
    );
    assert_eq!(a.eligible_at_dispatch.as_ref().unwrap(), &["A"]);
    assert_eq!(a.dispatch_membership.verdict, Clear);
    assert_eq!(a.member.as_deref(), Some("A"));
    input.members[0].through = 101;
    input.members[1].from = 102;
    let missing = replay(&input);
    let incomplete = &missing.requests[0].attempts[0];
    assert_eq!(incomplete.eligible_at_dispatch.as_ref().unwrap(), &["B"]);
    assert_eq!(incomplete.dispatch_membership.verdict, Hold);
    assert_eq!(incomplete.dispatch, a.dispatch);
    let mut denied = input.members[0].clone();
    denied.from = 102;
    denied.through = 102;
    denied.policy_permits = false;
    input.members.push(denied);
    let excluded = replay(&input);
    let actual = &excluded.requests[0].attempts[0];
    assert_eq!(actual.dispatch_membership.verdict, Block);
    assert_eq!(actual.dispatch, a.dispatch);
    assert_eq!(actual.member, a.member);
    assert_eq!(actual.dispatch_membership.witnesses, a.dispatch.witnesses);
}

#[test]
fn contiguous_roster_rows_cover_one_incarnation_without_stitching_successors() {
    let mut input = example("shared").unwrap();
    input.members.truncate(1);
    input.members[0].through = 104;
    let mut next = input.members[0].clone();
    next.from = 105;
    next.through = 110;
    input.members.push(next);
    let full = replay(&input);
    let a = &full.requests[0].attempts[0];
    assert!(a.eligible.is_empty()); // legacy single-row test
    assert_eq!(a.eligible_whole_window, ["A"]);
    assert_eq!(a.eligibility_windows[0].from, 100);
    assert_eq!(a.eligibility_windows[1].through, 110);
    input.members[1].from = 106;
    assert!(
        replay(&input).requests[0].attempts[0]
            .eligible_whole_window
            .is_empty()
    );
    input.members[1].from = 105;
    input.members[1].identity.incarnation = "A-2".into();
    let replaced = replay(&input);
    let a = &replaced.requests[0].attempts[0];
    assert!(a.eligible_whole_window.is_empty());
    assert_eq!(a.eligible_possible, ["A"]);
    assert_eq!(a.dispatch_membership.verdict, Clear);
    input.members[1].from = 102;
    let overlapping = replay(&input);
    let a = &overlapping.requests[0].attempts[0];
    assert_eq!(a.dispatch_membership.verdict, Hold);
    assert!(a.eligible_at_dispatch.as_ref().unwrap().is_empty());
    assert_eq!(a.member.as_deref(), Some("A"));
}

#[test]
fn the_reconciled_dispatch_window_is_not_an_invented_instant() {
    let mut input = example("shared").unwrap();
    let bridge = event(&mut input, "bridge-T7.1");
    bridge.at = 101;
    bridge.latest = 105;
    bridge.known_at = 106;
    let mut retired = input.members[0].clone();
    input.members[0].through = 101;
    retired.from = 102;
    retired.draining = true;
    input.members.push(retired);
    let broad = replay(&input);
    let a = &broad.requests[0].attempts[0];
    assert_eq!(
        a.dispatch_window,
        Some(TimeRange {
            from: 101,
            through: 103
        })
    );
    assert!(a.eligible_at_dispatch.is_none());
    assert_eq!(a.dispatch_membership.verdict, Hold);
    let accepted = event(&mut input, "accepted-T7.1");
    accepted.at = 103;
    accepted.latest = 103;
    accepted.known_at = 104;
    let exact = replay(&input);
    let a = &exact.requests[0].attempts[0];
    assert_eq!(
        a.dispatch_window,
        Some(TimeRange {
            from: 103,
            through: 103
        })
    );
    assert_eq!(a.eligible_at_dispatch.as_ref().unwrap(), &["B"]);
    assert_eq!(a.dispatch_membership.verdict, Block);
    input.events.retain(|e| e.id != "bridge-T7.1");
    let missing = replay(&input);
    let a = &missing.requests[0].attempts[0];
    assert_eq!(a.dispatch_window, None);
    assert_eq!(a.eligible_at_dispatch, None);
    assert_eq!(a.dispatch_membership.verdict, Hold);
    assert_eq!(a.eligible_possible, ["A", "B"]);
}

#[test]
fn eligibility_is_scoped_as_of_cut_and_bounded_by_the_supplied_rows() {
    let mut input = example("retry").unwrap();
    input.members[0].through = 105;
    input.members[1].from = 125;
    let original = replay(&input);
    assert_eq!(original.requests[0].eligible_possible, ["A", "B"]);
    assert_eq!(original.requests[0].attempts[0].eligible_possible, ["A"]);
    assert_eq!(original.requests[0].attempts[1].eligible_possible, ["B"]);
    assert!(original.requests[0].eligible.is_empty());
    for mutation in 0..5 {
        let mut other = input.members[0].clone();
        other.enabled = false;
        match mutation {
            0 => other.scope.tenant.push('x'),
            1 => other.pool.push('x'),
            2 => other.rule.push('x'),
            3 => other.known_at = input.cutoff + 1,
            _ => other.from = other.through + 1,
        }
        input.members.push(other);
    }
    assert_eq!(replay(&input), original);
    let mut conflicting = input.members[0].clone();
    conflicting.healthy = false;
    input.members.push(conflicting);
    let result = replay(&input);
    let a = &result.requests[0].attempts[0];
    assert_eq!(a.dispatch_membership.verdict, Hold);
    assert!(a.eligible_possible.is_empty());
    assert_eq!(a.eligible_at_dispatch, Some(vec![]));
    input.members.resize(128, input.members[0].clone());
    let bounded = replay(&input);
    assert_eq!(bounded.requests[0].attempts[0].eligibility_windows.len(), 2);
    assert_eq!(bounded.requests, result.requests);
}

#[test]
fn disjoint_receipts_do_not_bypass_the_attempt_acceptance_bound() {
    let mut input = example("journal-complete").unwrap();
    let request = &mut input.requests[0];
    request.attempts[0].start = 10;
    request.attempts[0].finish = 24;
    for (id, at) in [
        ("accepted-T7.1", 20),
        ("receipt-T7.1", 12),
        ("journal-observation-copy", 13),
    ] {
        let e = event(&mut input, id);
        e.at = at;
        e.latest = at;
        e.known_at = at + 1;
    }
    let report = replay(&input);
    let order = &report.requests[0];
    let a = &order.attempts[0];
    assert_eq!(order.transactions[0].time, None);
    assert_eq!(order.server_effect.verdict, Clear);
    assert_eq!(order.distinct_commits.len(), 1);
    assert!(order.transactions[0].attempts.is_empty());
    for finding in [&a.account, &a.principal, &a.server_effect] {
        assert_eq!(finding.verdict, Hold);
        assert_eq!(
            finding.witnesses,
            ["accepted-T7.1", "journal-observation-copy", "receipt-T7.1"]
        );
    }
    let copy = event(&mut input, "journal-observation-copy");
    copy.at = 21;
    copy.latest = 21;
    copy.known_at = 22;
    assert_eq!(
        replay(&input).requests[0].attempts[0].server_effect.verdict,
        Hold
    );
    input.events.retain(|e| e.id != "receipt-T7.1");
    let valid = replay(&input);
    assert_eq!(valid.requests[0].attempts[0].server_effect.verdict, Clear);
}

fn two_attempt_reports() -> Input {
    let mut input = example("double").unwrap();
    input.events.retain(|e| {
        matches!(e.fact, Fact::Accepted { .. } | Fact::Commit { .. }) && e.id != "duplicate-T7.1"
    });
    for (attempt, start) in input.requests[0].attempts.iter_mut().zip([10, 16]) {
        attempt.start = start;
        attempt.finish = start + 4;
    }
    for (id, at) in [
        ("accepted-T7.1", 10),
        ("accepted-T7.2", 16),
        ("receipt-T7.1", 17),
        ("receipt-T7.2", 17),
    ] {
        let e = event(&mut input, id);
        e.at = at;
        e.latest = at;
        e.known_at = at + 1;
        if let Fact::Commit { transaction, .. } = &mut e.fact {
            *transaction = "one-transaction".into();
        }
    }
    input
}

#[test]
fn projecting_one_transaction_preserves_cross_attempt_field_disagreement() {
    let baseline = two_attempt_reports();
    let good = replay(&baseline);
    let mut wider = baseline.clone();
    event(&mut wider, "receipt-T7.1").at = 16;
    let overlapping = replay(&wider);
    assert_eq!(overlapping.requests[0].duplicate_reports, 1);
    assert_eq!(overlapping.requests[0].transactions[0].attempts.len(), 2);
    for field in ["account", "principal", "target"] {
        let mut input = baseline.clone();
        if let Fact::Commit {
            principal,
            account,
            target,
            ..
        } = &mut event(&mut input, "receipt-T7.2").fact
        {
            match field {
                "account" => account.push('x'),
                "principal" => principal.push('x'),
                _ => target.push('x'),
            }
        }
        let report = replay(&input);
        let order = &report.requests[0];
        assert_eq!(order.distinct_commits, ["one-transaction"]);
        assert_eq!(order.duplicate_reports, 0);
        assert_eq!(order.transactions[0].identity.verdict, Hold);
        assert_eq!(order.matching_effect.verdict, Hold);
        assert_eq!(order.matching_by_deadline.verdict, Hold);
        assert_eq!(order.effect.verdict, Hold);
        for a in &order.attempts {
            assert_eq!(
                a.account.verdict,
                if field == "account" { Hold } else { Clear }
            );
            assert_eq!(
                a.principal.verdict,
                if field == "principal" { Hold } else { Clear }
            );
            assert_eq!(a.account.witnesses, ["receipt-T7.1", "receipt-T7.2"]);
            assert_eq!(a.principal.witnesses, ["receipt-T7.1", "receipt-T7.2"]);
            assert_eq!(a.server_effect.verdict, Clear);
        }
        assert_eq!(report.requests[1], good.requests[1]);
    }
}

#[test]
fn exact_repetitions_survive_a_contrary_report_without_resolving_its_identity() {
    let mut input = two_attempt_reports();
    let original = replay(&input);
    assert_eq!(original.requests[0].duplicate_reports, 1);
    let mut contrary = copy(&mut input, "receipt-T7.2");
    if let Fact::Commit { account, .. } = &mut contrary.fact {
        account.push('x');
    }
    input.events.push(contrary);
    let report = replay(&input);
    let r = &report.requests[0];
    assert_eq!(r.duplicate_reports, 1);
    assert_eq!(r.transactions[0].duplicate_reports, 1);
    assert_eq!(r.transactions[0].reports.len(), 3);
    assert_eq!(r.distinct_commits, ["one-transaction"]);
    assert_eq!(r.transactions[0].identity.verdict, Hold);
    assert!(r.attempts.iter().all(|a| a.account.verdict == Hold));
    let repeat = copy(&mut input, "receipt-T7.2-other");
    input.events.push(repeat);
    assert_eq!(replay(&input).requests[0].duplicate_reports, 2);
}

#[test]
fn a_backend_hit_constrains_generation_ownership_but_never_substitutes_for_a_bridge() {
    let mut input = example("backend-cache").unwrap();
    let stable = replay(&input);
    let key = input.requests[1].key(&input.requests[1].attempts[0]);
    let mut hit = copy(&mut input, "backend-hit");
    hit.at = 107;
    hit.latest = 107;
    hit.known_at = 108;
    if let Fact::BackendCache {
        key: k,
        peer,
        stream,
        exchange,
        transaction,
        ..
    } = &mut hit.fact
    {
        *k = key;
        peer.generation = Some("first".into());
        *stream = "3".into();
        *exchange = "X8".into();
        *transaction = "tx-T8.1".into();
    }
    input
        .events
        .retain(|e| e.id != "bridge-T8.1" && e.id != "exchange-T8.1");
    input.events.push(hit);
    let conflicted = replay(&input);
    for r in &conflicted.requests {
        let dispatch = &r.attempts[0].dispatch;
        assert_eq!(dispatch.verdict, Hold);
        assert!(dispatch.witnesses.contains(&"backend-hit-other".into()));
        assert!(dispatch.witnesses.contains(&"bridge-T7.1".into()));
        assert_eq!(r.attempts[0].member, None);
    }
    assert_eq!(
        conflicted.requests[0].attempts[1],
        stable.requests[0].attempts[1]
    );
    assert_eq!(conflicted.backend_connections.len(), 1);
    assert_eq!(conflicted.unassigned_exchanges, ["X7"]);
    if let Fact::BackendCache { peer, .. } = &mut event(&mut input, "backend-hit-other").fact {
        peer.generation = Some("third".into());
    }
    let separate = replay(&input);
    assert_eq!(separate.requests[0], stable.requests[0]);
    assert_eq!(separate.requests[1].attempts[0].dispatch.verdict, Hold);
    let shared_peer = stable.requests[0].attempts[0]
        .peer
        .as_ref()
        .unwrap()
        .clone();
    if let Fact::BackendCache { peer, .. } = &mut event(&mut input, "backend-hit-other").fact {
        *peer = shared_peer;
    }
    let shared = replay(&input);
    assert_eq!(shared.requests[0], stable.requests[0]);
    assert_eq!(shared.requests[1].attempts[0].dispatch.verdict, Hold);
    input.profile.supports_connection_reuse = false;
    let unsupported = replay(&input);
    assert_eq!(unsupported.requests[0].attempts[0].dispatch.verdict, Hold);
    assert!(
        unsupported.requests[0].attempts[0]
            .dispatch
            .witnesses
            .contains(&"backend-hit-other".into())
    );
    assert_eq!(
        unsupported.requests[0].attempts[1],
        stable.requests[0].attempts[1]
    );
}
