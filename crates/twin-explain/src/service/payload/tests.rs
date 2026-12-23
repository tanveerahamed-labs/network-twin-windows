use super::super::*;
use crate::{assessment, case, flow, linkage};
use std::sync::atomic::AtomicBool;

fn subject(input: &Input) -> RequestOutcome {
    evaluate(input).unwrap().requests.remove(0)
}

fn event<'a>(input: &'a mut Input, id: &str) -> &'a mut Event {
    input.events.iter_mut().find(|e| e.id == id).unwrap()
}

fn set_id(input: &mut Input, id: &str, value: Option<&str>) {
    match &mut event(input, id).fact {
        Fact::Accepted { payload_id, .. } | Fact::Commit { payload_id, .. } => {
            *payload_id = value.map(str::to_owned);
        }
        _ => panic!("not an acceptance or commit"),
    }
}

#[test]
fn examples_preserve_operation_semantics_and_separate_duplicate_reports() {
    let legacy = subject(&example("journal-complete").unwrap());
    assert_eq!(legacy.effect.verdict, Clear);
    assert_eq!(legacy.exactly_once.verdict, Clear);
    assert_eq!(legacy.payload_identity.verdict, Hold);
    assert_eq!(legacy.payload_bound_effect, Hold);
    for (name, expected) in [
        ("payload-match", Clear),
        ("payload-mismatch", Block),
        ("payload-conflict", Hold),
    ] {
        let mut input = example(name).unwrap();
        let r = subject(&input);
        assert_eq!(r.effect, legacy.effect);
        assert_eq!(r.exactly_once, legacy.exactly_once);
        assert_eq!(r.transactions, legacy.transactions);
        assert_eq!(r.duplicate_reports, 1);
        assert_eq!(r.payload_identity.verdict, expected, "{name}");
        assert_eq!(r.payload_bound_effect, expected);
        assert_eq!(
            r.payload_identity.witnesses,
            [
                "accepted-T7.1",
                "accepted-T7.2",
                "journal-observation-copy",
                "receipt-T7.1"
            ]
        );
        let report = evaluate(&input).unwrap();
        assert_eq!(report.requests[1].payload_identity.verdict, Hold);
        input.events.reverse();
        assert_eq!(report, evaluate(&input).unwrap());
    }
}

#[test]
fn missing_acceptance_or_journal_cannot_be_filled_by_cached_success() {
    for (a, b) in [(true, false), (false, true)] {
        let mut input = example("payload-match").unwrap();
        input.events.retain(|e| {
            !(a && e.id == "accepted-T7.1"
                || b && matches!(&e.fact, Fact::Commit { key, .. } if key.request == "T7"))
        });
        let r = subject(&input);
        assert_eq!(r.attempts[1].cached_transaction.as_deref(), Some("tx-T7.1"));
        assert_eq!(r.payload_identity.verdict, Hold);
        assert_ne!(r.payload_bound_effect, Clear);
    }
    for id in [
        "accepted-T7.1",
        "accepted-T7.2",
        "receipt-T7.1",
        "journal-observation-copy",
    ] {
        let mut input = example("payload-match").unwrap();
        set_id(&mut input, id, None);
        assert_eq!(subject(&input).payload_identity.verdict, Hold, "{id}");
    }
}

#[test]
fn decisive_journal_mismatch_is_distinct_from_conflicting_copies() {
    let mut input = example("payload-match").unwrap();
    set_id(&mut input, "receipt-T7.1", Some("wrong"));
    assert_eq!(subject(&input).payload_identity.verdict, Hold);
    set_id(&mut input, "journal-observation-copy", Some("wrong"));
    assert_eq!(subject(&input).payload_identity.verdict, Block);
    let mut conflict = event(&mut input, "accepted-T7.1").clone();
    conflict.id = "conflict".into();
    input.events.push(conflict);
    set_id(&mut input, "conflict", Some("other"));
    assert_eq!(subject(&input).payload_identity.verdict, Block);
    set_id(&mut input, "receipt-T7.1", Some("payload-7"));
    set_id(&mut input, "journal-observation-copy", Some("payload-7"));
    assert_eq!(subject(&input).payload_identity.verdict, Hold);
}

#[test]
fn unavailable_unqualified_or_unrelated_records_never_supply_payload_evidence() {
    for mode in 0..5 {
        let mut input = example("payload-match").unwrap();
        input.events.retain(|e| e.id != "journal-observation-copy");
        let receipt = event(&mut input, "receipt-T7.1");
        let Fact::Commit { key, .. } = &mut receipt.fact else {
            unreachable!()
        };
        match mode {
            0 => key.frontend_generation = Some("different".into()),
            1 => key.operation = "unrelated".into(),
            2 => receipt.scope.tenant = "other".into(),
            3 => receipt.observer = "front".into(),
            _ => receipt.known_at = 200,
        }
        let claim = subject(&input).payload_identity;
        assert_eq!(claim.verdict, Hold);
        assert!(!claim.witnesses.iter().any(|id| id == "receipt-T7.1"));
    }
    let mut input = example("payload-match").unwrap();
    let before = evaluate(&input).unwrap();
    let mut future = event(&mut input, "accepted-T7.1").clone();
    future.known_at = 200;
    if let Fact::Accepted { payload_id, .. } = &mut future.fact {
        *payload_id = Some("later".into());
    }
    input.events.push(future);
    assert_eq!(evaluate(&input).unwrap(), before);
}

#[test]
fn incompatible_clocks_actors_or_attempts_never_clear_a_payload_binding() {
    for mode in 0..5 {
        let mut input = example("payload-match").unwrap();
        let retry = input.requests[0].key(&input.requests[0].attempts[1]);
        let copy = event(&mut input, "journal-observation-copy");
        let Fact::Commit {
            account,
            producer,
            key,
            ..
        } = &mut copy.fact
        else {
            unreachable!()
        };
        match mode {
            0 => *account = "unrelated".into(),
            1 => producer.as_mut().unwrap().principal = "another".into(),
            2 => {
                copy.at = 108;
                copy.latest = 108;
            }
            3 => {
                *key = retry;
                copy.at = 122;
                copy.latest = 122;
                copy.known_at = 123;
            }
            _ => {
                *account = "unrelated".into();
                if let Fact::Commit { account, .. } = &mut event(&mut input, "receipt-T7.1").fact {
                    *account = "unrelated".into();
                }
            }
        }
        let r = subject(&input);
        assert_eq!(r.payload_identity.verdict, Hold, "{mode}");
        assert_ne!(r.payload_bound_effect, Clear);
    }
}

#[test]
fn synthetic_ids_are_bounded_and_legacy_documents_are_accepted() {
    let legacy = example("journal-complete").unwrap();
    let json = serde_json::to_string(&legacy).unwrap();
    assert!(!json.contains("payload_id"));
    assert_eq!(legacy, serde_json::from_str(&json).unwrap());
    for bad in ["", "not an ID", "x/y", &"a".repeat(65)] {
        for id in ["expected", "accepted-T7.1", "receipt-T7.1"] {
            let mut input = example("payload-match").unwrap();
            if id == "expected" {
                input.requests[0].expected_payload_id = Some(bad.into());
            } else {
                set_id(&mut input, id, Some(bad));
            }
            assert!(evaluate(&input).is_err());
            let document = case::Document {
                schema: case::SCHEMA.into(),
                evidence: case::Evidence::Service(Box::new(input)),
            };
            assert!(case::Document::parse(&serde_json::to_vec(&document).unwrap()).is_err());
        }
    }
}

type Linked = (flow::Input, assessment::Evidence, linkage::Input);

fn review((model, evidence, input): &Linked) -> linkage::Report {
    let frozen = case::evaluate(
        &case::Document {
            schema: case::SCHEMA.into(),
            evidence: case::Evidence::Flow(Box::new(model.clone())),
        },
        case::Settings::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let observed = assessment::examine(&frozen, evidence).unwrap();
    linkage::evaluate(&frozen, &observed, input).unwrap()
}

#[test]
fn linkage_preserves_the_frozen_trial_and_legacy_join() {
    let legacy = linkage::example().unwrap();
    let base = review(&legacy);
    assert_eq!(
        (
            base.joined,
            base.payload_identity.verdict,
            base.payload_bound_effect
        ),
        (Clear, Hold, Hold)
    );
    let mut data = linkage::payload_example().unwrap();
    assert_eq!(legacy.0, data.0);
    assert_eq!(legacy.1, data.1);
    assert_eq!(legacy.2.binding, data.2.binding);
    let linked = review(&data);
    assert_eq!(
        (
            linked.joined,
            linked.payload_identity.verdict,
            linked.payload_bound_effect
        ),
        (Clear, Clear, Clear)
    );
    for (id, expected) in [(None, Hold), (Some("different"), Block)] {
        set_id(&mut data.2.service, &data.2.binding.receipt, id);
        let linked = review(&data);
        assert_eq!(
            (
                linked.joined,
                linked.payload_identity.verdict,
                linked.payload_bound_effect
            ),
            (Clear, expected, expected)
        );
    }
}

#[test]
fn linkage_requires_exact_and_independent_witnesses() {
    for mode in 0..5 {
        let mut data = linkage::payload_example().unwrap();
        match mode {
            0 => data.2.binding.trial = "other".into(),
            1 => data.2.binding.transaction = "other".into(),
            2 => data.2.binding.receipt = "other".into(),
            3 => {
                data.2
                    .service
                    .observers
                    .iter_mut()
                    .find(|o| o.id == "ledger")
                    .unwrap()
                    .family = "client".into()
            }
            _ => data.2.binding.service_scope.tenant = "other".into(),
        }
        assert_eq!(subject(&data.2.service).payload_identity.verdict, Clear);
        let linked = review(&data);
        assert_eq!(linked.payload_identity.verdict, Hold, "{mode}");
        assert_eq!(linked.payload_bound_effect, Hold, "{mode}");
    }
}
