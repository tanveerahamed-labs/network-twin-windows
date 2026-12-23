//! Finite dispatch histories and simultaneous placement claims.
use twin_explain::worlds::{
    self, Constraint, Domain, Factor, Grade, Possibility, Source, Test, Values,
};

fn eq(field: &str, equals: &str) -> Test {
    Test {
        field: field.into(),
        equals: equals.into(),
    }
}

fn constraint(id: &str, source: &str, allowed: Vec<Vec<Test>>) -> Constraint {
    Constraint {
        id: id.into(),
        evidence: Source {
            source: source.into(),
            locator: id.into(),
        },
        allowed,
    }
}

fn histories() -> worlds::Input {
    let mut input = worlds::example("possible").unwrap();
    // The terminal catalogue is independent of both predictions and readings.
    input.factors.extend([
        Factor {
            id: "history".into(),
            values: vec!["primary".into(), "failover".into()],
        },
        Factor {
            id: "terminal".into(),
            values: (1..=8).map(|n| n.to_string()).collect(),
        },
    ]);
    input.constraints.push(constraint(
        "dispatch-history",
        "routing-model",
        vec![
            vec![
                eq("history", "primary"),
                eq("active", "east"),
                eq("terminal", "4"),
            ],
            vec![
                eq("history", "failover"),
                eq("active", "west"),
                eq("terminal", "6"),
            ],
        ],
    ));
    input
}

fn observed(raw: &str) -> worlds::Report {
    let mut input = histories();
    input.constraints.push(constraint(
        "terminal-receipt",
        "independent-observer",
        vec![vec![Test::unsigned_decimal("terminal", raw).unwrap()]],
    ));
    worlds::evaluate(&input).unwrap()
}

#[test]
fn independent_terminal_observation_filters_histories_exactly() {
    let prior = worlds::evaluate(&histories()).unwrap();
    assert_eq!(prior.coverage.consistent_assignments, 2);
    assert_eq!(prior.worlds.len(), 2);
    let four = observed("4");
    assert_eq!(four, observed("04"));
    for (report, history, active, terminal) in [
        (four, "primary", "east", "4"),
        (observed("6"), "failover", "west", "6"),
    ] {
        assert_eq!(report.coverage.domain, Domain::Consistent);
        assert_eq!(report.coverage.consistent_assignments, 1);
        assert_eq!(report.worlds.len(), 1);
        assert_eq!(
            report.worlds[0].state,
            Values::from([
                ("active".into(), active.into()),
                ("history".into(), history.into()),
                ("terminal".into(), terminal.into()),
            ])
        );
        assert!(report.installed.is_none());
        assert!(report.decision.is_none());
    }

    // A contradictory component leaves an empty independent projection.
    // Neither the equidistant reading nor a closer miss selects a history.
    for raw in ["5", "7"] {
        let report = observed(raw);
        assert_eq!(report.coverage.domain, Domain::Conflict);
        assert_eq!(report.coverage.consistent_assignments, 0);
        assert_eq!(report.conflicts.len(), 1);
        assert_eq!(
            report.conflicts[0].factors,
            ["active", "history", "terminal"]
        );
        assert_eq!(
            report.conflicts[0].observations,
            report.coverage.constraints
        );
        assert_eq!(report.worlds.len(), 1);
        assert!(report.worlds[0].state.is_empty());
        assert!(report.possibility.unwrap().possible_worlds.is_empty());
    }
}

#[test]
fn decimal_factor_requires_a_bounded_unsigned_reading() {
    for raw in [
        "",
        " 4",
        "+4",
        "-4",
        "4.0",
        "4e0",
        "４",
        "18446744073709551616",
    ] {
        assert!(Test::unsigned_decimal("terminal", raw).is_err(), "{raw:?}");
    }
    assert!(Test::unsigned_decimal("terminal", &"0".repeat(65)).is_err());
    assert_eq!(
        Test::unsigned_decimal("terminal", "00").unwrap(),
        eq("terminal", "0")
    );
}

fn placement(east: &str, west: &str) -> worlds::Report {
    let mut input = worlds::example("possible").unwrap();
    input.factors = ["east", "west"]
        .map(|id| Factor {
            id: id.into(),
            values: vec!["yes".into(), "no".into()],
        })
        .into();
    // One claim binds both placements at the same attempt. Each permitted
    // alternative requires its own single dispatch and excludes the other.
    input.constraints.push(constraint(
        "placement-claim",
        "proposal",
        vec![vec![eq("east", east), eq("west", west)]],
    ));
    input.requirements[0].satisfies = vec![
        vec![eq("east", "yes"), eq("west", "no"), eq("$action", "A")],
        vec![eq("east", "no"), eq("west", "yes"), eq("$action", "B")],
    ];
    worlds::evaluate(&input).unwrap()
}

#[test]
fn exactly_one_policy_checks_the_joint_claim_without_inferring_occurrence() {
    for (east, west, actions, feasible) in [
        ("yes", "no", vec!["A"], Possibility::Possible),
        ("yes", "yes", vec![], Possibility::Impossible),
        ("no", "yes", vec!["B"], Possibility::Possible),
        ("no", "no", vec![], Possibility::Impossible),
    ] {
        let report = placement(east, west);
        assert_eq!(report.coverage.domain, Domain::Consistent);
        assert_eq!(report.coverage.consistent_assignments, 1);
        let scenario = &report.worlds[0].scenarios[0];
        assert_eq!(scenario.satisfying_actions, actions);
        assert_eq!(scenario.trials.len(), 2);
        assert!(
            scenario
                .trials
                .iter()
                .all(|trial| trial.eligible == Grade::Satisfied)
        );
        let search = report.possibility.unwrap();
        assert_eq!(search.some_world, feasible);
        assert_eq!(search.each_world, feasible);
        assert!(report.installed.is_none());
        assert!(report.decision.is_none());
        assert!(report.policy.is_empty());
    }
}
