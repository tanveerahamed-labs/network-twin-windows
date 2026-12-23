use super::*;
use Verdict::{Block, Clear, Hold};

fn report(case: &str) -> Report {
    evaluate(&example(case).unwrap()).unwrap()
}

fn field(report: &Report, key: Field) -> &FieldProof {
    report.fields.iter().find(|p| p.field == key).unwrap()
}

#[test]
fn every_case_is_bounded_roundtrippable_and_order_independent() {
    assert_eq!(CASES[0], "baseline");
    assert_eq!(CASES.iter().collect::<BTreeSet<_>>().len(), CASES.len());
    for &name in CASES {
        let mut input = example(name).unwrap();
        let frozen = serde_json::to_vec(&input).unwrap();
        assert_eq!(input, serde_json::from_slice::<Input>(&frozen).unwrap());
        let output = evaluate(&input).unwrap();
        assert_eq!(frozen, serde_json::to_vec(&input).unwrap());
        assert_eq!(
            output,
            serde_json::from_slice::<Report>(&serde_json::to_vec(&output).unwrap()).unwrap()
        );
        let mut ids = BTreeSet::new();
        assert!(
            output
                .findings
                .iter()
                .all(|f| f.id.is_ascii() && f.id.len() <= 96 && ids.insert(&f.id))
        );
        let expected = match name {
            "baseline" | "owner-and-serial" => Clear,
            "stale-revision"
            | "stale-value"
            | "late-evidence"
            | "wrong-scope"
            | "expired-review"
            | "invalid-extension"
            | "undeclared-extension"
            | "support-ended" => Block,
            _ => Hold,
        };
        assert_eq!(output.decision, expected, "{name}");
        input.policies.reverse();
        for policy in &mut input.policies {
            policy.sources.reverse();
            policy.dependents.reverse();
        }
        input.rows.reverse();
        input.proposals.reverse();
        input.reviews.reverse();
        input.catalog.articles.reverse();
        input.notices.reverse();
        assert_eq!(output, evaluate(&input).unwrap(), "{name}");
    }
    assert!(example("not-an-example").is_err());
}

#[test]
fn owner_and_serial_corrections_are_independent_projections() {
    let owner = report("owner-only");
    let p = field(&owner, Field::Owner);
    assert_eq!(
        p.authoritative.as_ref().unwrap().value,
        Value::Owner("build".into())
    );
    assert_eq!(p.projected, Some(Value::Owner("operations".into())));
    assert_eq!(p.conflicts_before.len(), 3);
    assert!(p.conflicts_after.is_empty());
    let serial = field(&owner, Field::Serial);
    assert_eq!(serial.decision, Hold);
    assert_eq!(serial.conflicts_after, serial.conflicts_before);
    assert_eq!(serial.conflicts_after.len(), 2);
    let other = report("serial-only");
    assert_eq!(field(&other, Field::Owner).decision, Hold);
    assert_eq!(field(&other, Field::Serial).decision, Clear);
    let both = report("owner-and-serial");
    assert_eq!(field(&both, Field::Owner), p);
    assert_eq!(field(&both, Field::Serial), field(&other, Field::Serial));
    let mut changed = example("owner-and-serial").unwrap();
    changed.policies[0].dependents.push("new-consumer".into());
    let output = evaluate(&changed).unwrap();
    assert_eq!(output.operations[0].outcome, Outcome::ReviewStale);
    assert_eq!(output.operations[1].outcome, Outcome::Projected);
    assert_eq!(field(&output, Field::Serial).decision, Clear);
}

#[test]
fn late_evidence_reopens_a_review_and_equal_value_does_not_restore_it() {
    assert_eq!(
        report("stale-revision").operations[0].outcome,
        Outcome::StaleExpected
    );
    assert_eq!(
        report("stale-value").operations[0].outcome,
        Outcome::StaleExpected
    );
    let mut input = example("late-evidence").unwrap();
    let output = evaluate(&input).unwrap();
    assert_eq!(output.operations[0].outcome, Outcome::ReviewStale);
    assert_eq!(field(&output, Field::Owner).history.len(), 5);
    // A re-hash cannot make evidence received at tick 34 available at tick 30.
    input.reviews[0].digest = review_digest(&input, "correct-owner").unwrap();
    assert_eq!(
        evaluate(&input).unwrap().operations[0].outcome,
        Outcome::ReviewStale
    );
    input.known_by = 33;
    assert_eq!(
        evaluate(&input).unwrap().operations[0].outcome,
        Outcome::IncompleteHistory
    );
    input.catalog.publication_cut = 32;
    input.policies[0].sources[1].head = 1;
    assert_eq!(
        evaluate(&input).unwrap().operations[0].outcome,
        Outcome::ReviewStale
    );
    input.reviews[0].digest = example("baseline").unwrap().reviews[0].digest.clone();
    assert_eq!(evaluate(&input).unwrap().decision, Clear);
}

#[test]
fn review_requires_independence_current_grant_and_one_decision() {
    for (name, outcome) in [
        ("wrong-scope", Outcome::WrongScope),
        ("expired-review", Outcome::Expired),
        ("unreviewed", Outcome::MissingReview),
    ] {
        assert_eq!(report(name).operations[0].outcome, outcome);
    }
    let mut input = example("baseline").unwrap();
    let check = |i: &Input| evaluate(i).unwrap().operations[0].outcome;
    input.reviews[0].action = Action::Reject;
    assert_eq!(check(&input), Outcome::Rejected);
    input.reviews.push(Review {
        id: "double".into(),
        action: Action::Approve,
        ..input.reviews[0].clone()
    });
    assert_eq!(check(&input), Outcome::CompetingReviews);
    input.reviews.remove(0);
    input.reviews[0].grant_revision = 2;
    assert_eq!(check(&input), Outcome::Unauthorized);
    input.reviews[0].grant_revision = 3;
    input.policies[0].reviewer.valid.until = 40;
    assert_eq!(check(&input), Outcome::Unauthorized);
    input.policies[0].reviewer.valid.until = 41;
    input.policies[0].reviewer.scope.tenant = "another".into();
    assert_eq!(check(&input), Outcome::Unauthorized);
    input.policies[0].reviewer.scope = input.asset.clone();
    input.proposals[0].submitted_by = input.reviews[0].reviewer.clone();
    assert_eq!(check(&input), Outcome::Unauthorized);
    input.proposals[0].verified_by = "owner-mapping-1".into();
    assert_eq!(check(&input), Outcome::Unverified);
}

#[test]
fn two_valid_proposals_cannot_both_consume_the_same_revision() {
    let mut input = example("baseline").unwrap();
    input.proposals.push(Proposal {
        id: "concurrent".into(),
        ..input.proposals[0].clone()
    });
    input.reviews.push(Review {
        id: "second".into(),
        proposal: "concurrent".into(),
        digest: review_digest(&input, "concurrent").unwrap(),
        ..input.reviews[0].clone()
    });
    let output = evaluate(&input).unwrap();
    assert_eq!(output.decision, Hold);
    assert!(
        output
            .operations
            .iter()
            .all(|p| p.outcome == Outcome::CompetingProposals)
    );
    assert_eq!(
        field(&output, Field::Owner).projected,
        Some(Value::Owner("build".into()))
    );
}

#[test]
fn source_history_cannot_fall_back_to_an_older_revision_or_a_foreign_scope() {
    let mut input = example("stale-revision").unwrap();
    input.rows.last_mut().unwrap().previous = Some("wrong-parent".into());
    let output = evaluate(&input).unwrap();
    assert_eq!(output.operations[0].outcome, Outcome::IncompleteHistory);
    assert!(field(&output, Field::Owner).authoritative.is_none());
    input.rows.last_mut().unwrap().scope.environment = "different".into();
    assert!(
        field(&evaluate(&input).unwrap(), Field::Owner)
            .authoritative
            .is_none()
    );
    let mut base = example("baseline").unwrap();
    base.rows[0].effective.until = base.at;
    assert!(
        field(&evaluate(&base).unwrap(), Field::Owner)
            .authoritative
            .is_none()
    );
    base.rows[0].effective.until = base.at + 1;
    base.policies[0].sources[0].head = u32::MAX;
    assert!(
        field(&evaluate(&base).unwrap(), Field::Owner)
            .authoritative
            .is_none()
    );
}

#[test]
fn extensions_require_declared_domain_unit_revision_and_validation() {
    let base = example("baseline").unwrap();
    let check = |i: &Input| {
        let output = evaluate(i).unwrap();
        assert_eq!(
            field(&output, Field::Custom("spares".into())).decision,
            Block
        );
        assert_eq!(field(&output, Field::Owner).decision, Clear);
    };
    for change in 0..6 {
        let mut input = base.clone();
        let def = input
            .policies
            .last_mut()
            .unwrap()
            .definition
            .as_mut()
            .unwrap();
        match change {
            0 => def.domain = AssetKind::Part,
            1 => def.unit = Unit::Watts,
            2 => def.revision = 2,
            3 => def.validation = Validation::Integer { min: 3, max: 1 },
            4 => def.validation = Validation::Boolean,
            _ => input.rows.last_mut().unwrap().value = Value::Owner("operations".into()),
        }
        check(&input);
    }
    let mut choice = Definition {
        revision: 1,
        domain: AssetKind::Chassis,
        unit: Unit::Unitless,
        visibility: Visibility::Private,
        validation: Validation::Choice {
            allowed: vec!["a".into()],
        },
    };
    assert!(choice.valid(AssetKind::Chassis));
    assert!(choice.accepts(Unit::Unitless, 1, &Datum::Choice("a".into())));
    assert!(!choice.accepts(Unit::Unitless, 1, &Datum::Choice("A".into())));
    choice.validation = Validation::Choice {
        allowed: vec!["a".into(), "a".into()],
    };
    assert!(!choice.valid(AssetKind::Chassis));
    choice.validation = Validation::Boolean;
    assert!(choice.accepts(Unit::Unitless, 1, &Datum::Boolean(false)));
}

#[test]
fn exact_notice_identity_includes_product_train_part_advisory_and_publisher() {
    for change in 0..10 {
        let mut input = example("baseline").unwrap();
        let n = &mut input.notices[0];
        match change {
            0 => n.product.manufacturer.push('x'),
            1 => n.product.model.make_ascii_lowercase(),
            2 => n.product.product.push('x'),
            3 => n.product.version.push('0'),
            4 => n.product.part.push('x'),
            5 => n.advisory = Advisory::HardwareSupport,
            6 => n.publisher = "other".into(),
            7 => n.scope.kind = AssetKind::VirtualAppliance,
            8 => input.catalog.authorization.until = input.known_by,
            _ => n.support = Support::Withdrawn,
        }
        let output = evaluate(&input).unwrap();
        assert_eq!(output.lifecycle.decision, Hold);
        assert_eq!(field(&output, Field::Product).decision, Clear);
    }
    let mut input = example("baseline").unwrap();
    input
        .rows
        .iter_mut()
        .find(|r| r.field == Field::Product && r.layer == Layer::Installed)
        .unwrap()
        .layer = Layer::Detected;
    assert!(evaluate(&input).unwrap().lifecycle.installed.is_none());
}

#[test]
fn publication_and_receipt_cuts_are_separate_and_no_expired_notice_is_reused() {
    let mut input = example("late-publication").unwrap();
    assert_eq!(
        evaluate(&input).unwrap().lifecycle.history[0].1,
        NoticeState::ReceivedLate
    );
    input.known_by = 41;
    assert_eq!(evaluate(&input).unwrap().decision, Clear);
    input = example("future-publication").unwrap();
    assert_eq!(
        evaluate(&input).unwrap().lifecycle.history[0].1,
        NoticeState::AfterPublicationCut
    );
    input.catalog.publication_cut = 36;
    assert_eq!(evaluate(&input).unwrap().decision, Clear);
    input = example("superseded-notice").unwrap();
    let history = evaluate(&input).unwrap().lifecycle.history;
    assert_eq!(history[0].1, NoticeState::Superseded);
    assert_eq!(history[1].1, NoticeState::WrongProduct);
    input.notices[1].previous = None;
    assert_eq!(
        evaluate(&input).unwrap().lifecycle.incomplete_articles,
        vec!["support"]
    );
    input.notices.remove(1);
    assert_eq!(evaluate(&input).unwrap().lifecycle.decision, Hold);
    let mut adverse = example("support-ended").unwrap();
    adverse.catalog.articles.push(Article {
        name: "missing".into(),
        head: 1,
    });
    assert_eq!(evaluate(&adverse).unwrap().lifecycle.decision, Block);
}

#[test]
fn structural_limits_and_nested_unknown_keys_are_rejected() {
    let mut input = example("baseline").unwrap();
    let mut data = serde_json::to_value(&input).unwrap();
    data["notices"][0]["product"]["guessed"] = true.into();
    assert!(serde_json::from_value::<Input>(data).is_err());
    let mut data = serde_json::to_value(&input).unwrap();
    data["policies"][4]["definition"]
        .as_object_mut()
        .unwrap()
        .remove("visibility");
    assert!(serde_json::from_value::<Input>(data).is_err());
    input.rows.push(input.rows[0].clone());
    assert!(evaluate(&input).is_err());
    input.rows = vec![input.rows[0].clone(); 513];
    assert!(evaluate(&input).is_err());
}

#[test]
fn unauthorized_ancestor_or_unseen_expected_record_cannot_anchor_a_projection() {
    let mut input = example("stale-revision").unwrap();
    input.policies[0].sources[0].valid.from = 15;
    let output = evaluate(&input).unwrap();
    assert_eq!(output.operations[0].outcome, Outcome::IncompleteHistory);
    assert!(field(&output, Field::Owner).authoritative.is_none());

    input = example("baseline").unwrap();
    input.rows[0].received = 27;
    input.reviews[0].digest = review_digest(&input, "correct-owner").unwrap();
    assert_eq!(
        evaluate(&input).unwrap().operations[0].outcome,
        Outcome::StaleExpected
    );
    input.proposals[0].expected.id = "unseen".into();
    let output = evaluate(&input).unwrap();
    assert!(
        !output
            .findings
            .iter()
            .any(|finding| finding.witnesses.iter().any(|w| w == "unseen"))
    );
}

#[test]
fn independent_installed_sources_must_identify_the_same_product() {
    let mut input = example("baseline").unwrap();
    let mut copy = input
        .rows
        .iter()
        .find(|r| r.field == Field::Product && r.layer == Layer::Installed)
        .unwrap()
        .clone();
    copy.id = "second-copy".into();
    copy.issuer = "another-system".into();
    input
        .policies
        .iter_mut()
        .find(|p| p.field == Field::Product)
        .unwrap()
        .sources
        .push(Source {
            issuer: copy.issuer.clone(),
            layer: Layer::Installed,
            head: 1,
            valid: Window {
                from: 1,
                until: 100,
            },
        });
    input.rows.push(copy);
    assert_eq!(evaluate(&input).unwrap().lifecycle.decision, Clear);
    if let Value::Product(v) = &mut input.rows.last_mut().unwrap().value {
        v.part.push('B');
    }
    let output = evaluate(&input).unwrap();
    assert_eq!(output.lifecycle.decision, Hold);
    assert_eq!(output.lifecycle.installed_evidence.len(), 2);
    assert!(output.lifecycle.installed.is_none());
    assert_eq!(field(&output, Field::Owner).decision, Clear);
}

#[test]
fn total_encoded_input_is_bounded_even_for_single_strings() {
    let mut input = example("baseline").unwrap();
    input.reviews[0].digest = "f".repeat(1024 * 1024);
    assert!(evaluate(&input).is_err());
}

fn dated_product() -> Input {
    let mut input = example("baseline").unwrap();
    input.at = 70;
    input.known_by = 100;
    input.policies.retain(|p| p.field == Field::Product);
    input.rows.retain(|r| r.field == Field::Product);
    for source in &mut input.policies[0].sources {
        source.valid.until = 110;
    }
    input.proposals.clear();
    input.reviews.clear();
    input.catalog.publication_cut = 95;
    input.catalog.authorization = Window {
        from: 50,
        until: 110,
    };
    input.notices[0].published = 50;
    input.notices[0].received = 51;
    input.notices[0].effective = Window {
        from: 60,
        until: 120,
    };
    input
}

#[test]
fn dated_notice_requires_authority_at_publication_and_at_review() {
    let mut input = dated_product();
    assert_eq!(evaluate(&input).unwrap().decision, Clear);
    input.catalog.authorization.from = 90;
    let output = evaluate(&input).unwrap();
    assert_eq!(output.lifecycle.decision, Hold);
    assert_eq!(output.lifecycle.history[0].1, NoticeState::WrongAuthority);
    // A permitted later revision cannot complete an unauthorized history.
    input.catalog.articles[0].head = 2;
    input.notices.push(Notice {
        id: "support-2".into(),
        revision: 2,
        previous: Some("support-1".into()),
        published: 91,
        received: 92,
        ..input.notices[0].clone()
    });
    let gap = evaluate(&input).unwrap().lifecycle;
    assert_eq!(gap.decision, Hold);
    assert_eq!(gap.incomplete_articles, vec!["support"]);
    input.catalog.authorization.from = 50;
    assert_eq!(evaluate(&input).unwrap().lifecycle.decision, Clear);
    input.catalog.authorization.until = 100;
    assert_eq!(evaluate(&input).unwrap().lifecycle.decision, Hold);
}

#[test]
fn dated_proposals_do_not_introduce_operations_or_fields_before_submission() {
    let mut input = dated_product();
    let prior = evaluate(&input).unwrap();
    let template = example("baseline").unwrap().proposals.remove(0);
    for (id, field) in [
        ("proposal-new", Field::Custom("new".into())),
        ("proposal-known", Field::Product),
    ] {
        input.proposals.push(Proposal {
            id: id.into(),
            field,
            submitted: 101,
            expires: 109,
            ..template.clone()
        });
    }
    let earlier = evaluate(&input).unwrap();
    assert_eq!(earlier.operations.len(), 0);
    assert_eq!(earlier, prior);
    assert!(review_digest(&input, "proposal-new").is_err());
    input.known_by = 101;
    let now = evaluate(&input).unwrap();
    assert_eq!(now.operations.len(), 2);
    assert!(
        now.operations
            .iter()
            .any(|p| p.outcome == Outcome::Undeclared)
    );
    assert_eq!(now.decision, Block);
}

#[test]
fn independent_end_notices_retain_both_witnesses_and_disagreement_stays_open() {
    let mut input = example("ambiguous-notices").unwrap();
    assert_eq!(evaluate(&input).unwrap().lifecycle.decision, Hold);
    input.notices[0].support = Support::SupportEnded;
    let output = evaluate(&input).unwrap();
    assert_eq!(output.decision, Block);
    assert_eq!(output.lifecycle.decision, Block);
    let finding = output
        .findings
        .iter()
        .find(|f| f.id == "inventory.lifecycle")
        .unwrap();
    assert_eq!(
        finding.witnesses,
        ["alternate-1", "product-hardware-1", "support-1"]
    );
    assert!(
        output
            .lifecycle
            .history
            .iter()
            .all(|(_, s)| *s == NoticeState::Applicable)
    );
    input.notices.reverse();
    input.catalog.articles.reverse();
    assert_eq!(evaluate(&input).unwrap(), output);
    input.catalog.articles.push(Article {
        name: "missing".into(),
        head: 1,
    });
    assert_eq!(evaluate(&input).unwrap().lifecycle.decision, Block);
    input.notices[0].support = Support::Supported;
    assert_eq!(evaluate(&input).unwrap().lifecycle.decision, Hold);
}

#[test]
fn only_eligible_current_reviews_compete_and_old_decisions_remain_visible() {
    let mut input = example("expired-review").unwrap();
    let prior = input.reviews[0].clone();
    let current = Review {
        id: "fresh".into(),
        action: Action::Reject,
        decided: 37,
        received: 38,
        expires: 60,
        ..prior.clone()
    };
    input.reviews.push(current.clone());
    let rejected = evaluate(&input).unwrap();
    assert_eq!(rejected.decision, Block);
    assert_eq!(rejected.operations[0].outcome, Outcome::Rejected);
    assert_eq!(rejected.operations[0].reviews, [current, prior]);
    input.reviews.reverse();
    assert_eq!(evaluate(&input).unwrap(), rejected);
    input.reviews[0].action = Action::Approve;
    input.reviews[1].action = Action::Reject;
    assert_eq!(evaluate(&input).unwrap().decision, Clear);
    input.reviews[1].expires += 1;
    let competing = evaluate(&input).unwrap();
    assert_eq!(competing.operations[0].outcome, Outcome::CompetingReviews);
    assert_eq!(competing.decision, Hold);
    input.reviews[1].digest = "prior-binding".into();
    assert_eq!(evaluate(&input).unwrap().decision, Clear);
    input.reviews[0].grant_revision -= 1;
    let stale = evaluate(&input).unwrap();
    assert_eq!(stale.operations[0].outcome, Outcome::ReviewStale);
    assert_eq!(stale.decision, Block);
}

#[test]
fn a_new_decision_can_consider_evidence_its_predecessor_had_not_received() {
    let mut input = example("late-evidence").unwrap();
    input.reviews[0].digest = review_digest(&input, "correct-owner").unwrap();
    input.reviews.push(Review {
        id: "later".into(),
        action: Action::Reject,
        decided: 34,
        received: 35,
        ..input.reviews[0].clone()
    });
    let output = evaluate(&input).unwrap();
    assert_eq!(output.operations[0].outcome, Outcome::Rejected);
    assert_eq!(output.operations[0].reviews.len(), 2);
    input.reviews[1].action = Action::Approve;
    let revised = evaluate(&input).unwrap();
    assert_eq!(revised.operations[0].outcome, Outcome::Projected);
    assert_eq!(
        field(&revised, Field::Owner).conflicts_after,
        ["owner-directory-2"]
    );
    assert_eq!(revised.decision, Hold);
}

#[test]
fn missing_intent_retains_every_disagreeing_current_peer_and_the_source_gap() {
    let mut input = example("baseline").unwrap();
    input.rows[0].effective.until = input.at;
    let agreed = evaluate(&input).unwrap();
    assert!(field(&agreed, Field::Owner).conflicts_before.is_empty());
    input.rows[1].value = Value::Owner("shipping".into());
    let output = evaluate(&input).unwrap();
    let owner = field(&output, Field::Owner);
    assert_eq!(owner.decision, Hold);
    assert!(owner.authoritative.is_none() && owner.projected.is_none());
    assert_eq!(owner.gaps, ["registry.Intended"]);
    assert_eq!(
        owner.conflicts_before,
        ["owner-directory-1", "owner-inspection-1", "owner-mapping-1"]
    );
    assert_eq!(owner.conflicts_after, owner.conflicts_before);
    assert_eq!(output.operations[0].outcome, Outcome::IncompleteHistory);
    input.rows.reverse();
    assert_eq!(evaluate(&input).unwrap(), output);
    input.policies[0]
        .sources
        .retain(|s| s.layer != Layer::Intended);
    let undeclared = evaluate(&input).unwrap();
    let peer = field(&undeclared, Field::Owner);
    assert_eq!(peer.conflicts_after, owner.conflicts_after);
    assert_eq!(peer.gaps, ["one authoritative intent stream required"]);
}

#[test]
fn a_known_head_replaces_prior_assertions_before_testing_its_effective_window() {
    let mut input = example("stale-revision").unwrap();
    let next = input.rows.last_mut().unwrap();
    next.issued = 30;
    next.effective.from = input.at + 1;
    let future = evaluate(&input).unwrap();
    let owner = field(&future, Field::Owner);
    assert!(owner.authoritative.is_none());
    assert_eq!(owner.gaps, ["registry.Intended"]);
    assert_eq!(future.operations[0].outcome, Outcome::IncompleteHistory);
    input.rows.last_mut().unwrap().effective.from = input.at;
    let corrected = evaluate(&input).unwrap();
    assert_eq!(
        field(&corrected, Field::Owner)
            .authoritative
            .as_ref()
            .unwrap()
            .revision,
        2
    );
    assert_eq!(corrected.operations[0].outcome, Outcome::StaleExpected);

    let mut input = dated_product();
    input.catalog.articles[0].head = 2;
    input.notices.push(Notice {
        id: "support-2".into(),
        revision: 2,
        previous: Some("support-1".into()),
        published: 80,
        received: 81,
        effective: Window {
            from: 71,
            until: 120,
        },
        support: Support::SupportEnded,
        ..input.notices[0].clone()
    });
    let future = evaluate(&input).unwrap().lifecycle;
    assert_eq!(future.decision, Hold);
    assert_eq!(future.history[0].1, NoticeState::Superseded);
    assert_eq!(future.history[1].1, NoticeState::OutsideInterval);
    input.notices[1].effective.from = input.at;
    assert_eq!(evaluate(&input).unwrap().lifecycle.decision, Block);
    input.notices[1].support = Support::Withdrawn;
    assert_eq!(evaluate(&input).unwrap().lifecycle.decision, Hold);
}
