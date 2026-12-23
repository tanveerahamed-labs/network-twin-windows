//! A scoped inventory census and a fixed sequence of diagnostic requests.
use twin_compare::{Verdict, guide, query};

fn inventory() -> query::Input {
    let mut input = query::example("baseline").unwrap();
    let snapshot = &mut input.snapshot;
    snapshot.rows.truncate(2);
    snapshot.coverage.expected_ids.truncate(2);
    snapshot.entities = [
        ("blue", "31", 1),
        ("blue", "32", 1),
        ("green", "31", 1),
        ("blue", "31", 2),
        ("blue", "031", 1),
    ]
    .map(|(realm, object, generation)| query::Entity {
        key: query::Incarnation {
            realm: realm.into(),
            object: object.into(),
            generation,
        },
        sites: vec![snapshot.pin.scope.clone()],
        upstream: query::Link::End,
    })
    .into();
    for (index, row) in snapshot.rows.iter_mut().enumerate() {
        row.subject = snapshot.entities[index].key.clone();
        let query::Data::Inventory { roles, .. } = &mut row.data else {
            unreachable!()
        };
        *roles = vec!["Orders".into()];
    }
    input.question.columns = vec![query::Field::Role];
    input.question.order = query::Order {
        field: query::Field::Id,
        descending: false,
    };
    input.question.filter = query::Filter::All;
    input.question.unit = query::Unit::Incarnation;
    input
}

#[test]
fn inventory_role_labels_neither_identify_nor_split_a_scoped_subject() {
    let inventory = inventory();
    for (index, expected) in [(1, 2), (0, 1), (2, 2), (3, 2), (4, 2)] {
        let mut input = inventory.clone();
        // Change the second observation's stable key, leaving both labels alone.
        input.snapshot.rows[1].subject = input.snapshot.entities[index].key.clone();
        let before = query::preview(&input, None).unwrap();
        assert_eq!(before.decision, Verdict::Clear);
        assert_eq!(before.population, query::Population::Admitted);
        assert_eq!(before.totals.confirmed, expected);
        assert_eq!(before.rows.len(), 2);
        for (row, observation) in before.rows.iter().zip(&input.snapshot.rows) {
            assert_eq!(row.subject, observation.subject);
            assert_eq!(
                row.cells,
                [query::Cell::Known(query::Value::Text("Orders".into()))]
            );
        }
        let query::Data::Inventory { roles, .. } = &mut input.snapshot.rows[1].data else {
            unreachable!()
        };
        roles[0] = "Renamed".into();
        let after = query::preview(&input, None).unwrap();
        assert_eq!(after.decision, Verdict::Clear);
        assert_eq!(after.totals, before.totals);
        assert_eq!(after.rows.len(), 2);
        assert_eq!(after.rows[0], before.rows[0]);
        assert_eq!(after.rows[1].subject, before.rows[1].subject);
        assert_eq!(
            after.rows[1].cells,
            [query::Cell::Known(query::Value::Text("Renamed".into()))]
        );
        assert_ne!(after.result_revision, before.result_revision);
    }
}

fn investigation() -> guide::Investigation {
    let guide::Input::Investigation(mut case) = guide::example("baseline").unwrap() else {
        unreachable!()
    };
    case.evidence.clear();
    *case
}

fn requests(case: &guide::Investigation) -> Vec<guide::Request> {
    let input = guide::Input::Investigation(Box::new(case.clone()));
    let ranked = guide::evaluate(&input).unwrap().ranked;
    ["control-a", "guest-isolation", "ingress-b"]
        .map(|step| ranked.iter().find(|r| r.step == step).unwrap().clone())
        .into()
}

#[test]
fn limit_applies_only_to_the_supplied_eligible_strategy() {
    let mut case = investigation();
    let strategy = requests(&case);
    // Three steps cost four units. Each is individually within the existing
    // per-request budget. A fourth eligible step is outside this strategy.
    let cost: u32 = strategy
        .iter()
        .map(|r| r.authorization.as_ref().unwrap().cost)
        .sum();
    assert_eq!(cost, 4);
    assert!(guide::assess_step_limit(&case, &strategy, 3).unwrap());
    assert!(!guide::assess_step_limit(&case, &strategy, 2).unwrap());
    assert!(guide::assess_step_limit(&case, &strategy[..2], 2).unwrap());

    for step in &mut case.procedure.steps {
        step.question = format!("Reworded question for {}", step.id);
    }
    assert_eq!(requests(&case), strategy);
    assert!(guide::assess_step_limit(&case, &strategy, 3).unwrap());
    assert!(!guide::assess_step_limit(&case, &strategy, 2).unwrap());

    // A consistent rename of the step keys also preserves the count. The old
    // requests cannot be reused against a different procedure by position.
    for step in &mut case.procedure.steps {
        step.id.insert_str(0, "renamed-");
        for requirement in &mut step.requires {
            requirement.step.insert_str(0, "renamed-");
        }
    }
    for permit in &mut case.permits {
        permit.step.insert_str(0, "renamed-");
    }
    assert!(guide::assess_step_limit(&case, &strategy, 3).is_err());
    let mut renamed = strategy;
    for request in &mut renamed {
        request.step.insert_str(0, "renamed-");
    }
    assert!(guide::assess_step_limit(&case, &renamed, 3).unwrap());
    assert!(!guide::assess_step_limit(&case, &renamed, 2).unwrap());
}

#[test]
fn an_ineligible_or_repeated_request_is_not_a_step_limit_result() {
    let mut case = investigation();
    let strategy = requests(&case);
    assert!(guide::assess_step_limit(&case, &[], 3).is_err());
    let mut duplicate = strategy.clone();
    duplicate[1] = strategy[0].clone();
    assert!(guide::assess_step_limit(&case, &duplicate, 3).is_err());
    let mut altered = strategy.clone();
    altered[1].authorization.as_mut().unwrap().cost = 0;
    assert!(guide::assess_step_limit(&case, &altered, 3).is_err());
    let permit = &strategy[2].authorization.as_ref().unwrap().permit;
    case.permits
        .iter_mut()
        .find(|p| &p.id == permit)
        .unwrap()
        .revoked = true;
    for limit in [2, 3] {
        assert!(guide::assess_step_limit(&case, &strategy, limit).is_err());
    }
}

#[test]
fn fixed_objective_requires_every_named_check_even_with_a_shorter_eligible_prefix() {
    let guide::Input::Investigation(mut case) = guide::example("three-check-plan").unwrap() else {
        unreachable!()
    };
    let strategy = requests(&case);
    assert_eq!(case.procedure.required_steps.len(), 3);
    for missing in 0..3 {
        let mut prefix = strategy.clone();
        prefix.remove(missing);
        assert!(guide::assess_step_limit(&case, &prefix, 3).is_err());
        assert!(guide::assess_step_limit(&case, &prefix, 2).is_err());
    }
    for step in &mut case.procedure.steps {
        step.question = format!("Updated display text for {}", step.id);
    }
    assert!(guide::assess_step_limit(&case, &strategy, 3).unwrap());
    assert!(!guide::assess_step_limit(&case, &strategy, 2).unwrap());
    for s in &mut case.procedure.steps {
        s.id.insert_str(0, "new-");
        for term in &mut s.requires {
            term.step.insert_str(0, "new-");
        }
    }
    for p in &mut case.permits {
        p.step.insert_str(0, "new-");
    }
    for k in &mut case.procedure.required_steps {
        k.insert_str(0, "new-");
    }
    let mut renamed = strategy;
    for r in &mut renamed {
        r.step.insert_str(0, "new-");
    }
    assert!(guide::assess_step_limit(&case, &renamed, 3).unwrap());
    assert!(!guide::assess_step_limit(&case, &renamed, 2).unwrap());
    case.procedure.required_steps[0] = "missing-step".into();
    assert!(guide::assess_step_limit(&case, &renamed, 3).is_err());
}
