use super::examples::{eq, fact, rule};
use super::*;
use Verdict::{Block, Clear, Hold};

fn run(name: &str) -> Report {
    evaluate(&example(name).unwrap()).unwrap()
}

#[test]
fn same_attempt_same_fact_different_questions() {
    assert_eq!(run("fixed").decision, Some(Hold));
    assert_eq!(run("robust").decision, Some(Block));
    assert_eq!(run("hidden").decision, Some(Block));
    assert_eq!(run("observed").decision, Some(Clear));
    assert_eq!(run("late").decision, Some(Block));
    let p = run("possible");
    assert_eq!(p.decision, None);
    assert_eq!(p.possibility.unwrap().each_world, Possibility::Possible);
}

#[test]
fn existential_conjunction_requires_one_execution() {
    let mut input = example("one-attempt").unwrap();
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Some(Block));
    assert!(
        report
            .findings
            .iter()
            .all(|f| f.grade_when_applicable == Grade::Unknown)
    );
    input.requirements[1]
        .satisfies
        .push(vec![eq("$action", "A")]);
    assert_eq!(evaluate(&input).unwrap().decision, Some(Clear));
}

#[test]
fn conflict_does_not_erase_a_separate_violation() {
    let mut input = example("conflict").unwrap();
    assert_eq!(evaluate(&input).unwrap().decision, Some(Hold));
    input
        .requirements
        .push(rule("route", vec![vec![eq("$action", "B")]]));
    assert_eq!(evaluate(&input).unwrap().decision, Some(Block));
    input.constraints.pop();
    input.requirements.pop();
    assert_eq!(evaluate(&input).unwrap().decision, Some(Clear));
    input.constraints.push(fact("other", "active", "west"));
    assert_eq!(evaluate(&input).unwrap().decision, Some(Hold));
}

#[test]
fn each_example_round_trips_and_is_invariant_to_record_order() {
    for name in CASES {
        let mut i = example(name).unwrap();
        let before = evaluate(&i).unwrap();
        let input_bytes = serde_json::to_vec(&i).unwrap();
        assert_eq!(serde_json::from_slice::<Input>(&input_bytes).unwrap(), i);
        let bytes = serde_json::to_vec(&before).unwrap();
        assert_eq!(serde_json::from_slice::<Report>(&bytes).unwrap(), before);
        i.factors.reverse();
        i.subjects.reverse();
        i.requirements.reverse();
        i.actions.reverse();
        i.constraints.reverse();
        i.scenarios.reverse();
        i.signals.reverse();
        for f in &mut i.factors {
            f.values.reverse();
        }
        for r in &mut i.requirements {
            r.satisfies.reverse();
            for clause in &mut r.satisfies {
                clause.reverse();
            }
        }
        for s in &mut i.signals {
            s.mapping.reverse();
        }
        assert_eq!(
            serde_json::to_vec(&evaluate(&i).unwrap()).unwrap(),
            bytes,
            "{name}"
        );
    }
}

#[test]
fn possibility_retains_witnesses_and_obstructions_without_any_clearance() {
    let mut i = example("possible").unwrap();
    let r = evaluate(&i).unwrap();
    let json = serde_json::to_value(&r).unwrap();
    assert!(json.get("decision").is_none());
    assert_eq!(r.worlds[0].scenarios[0].satisfying_actions, ["A"]);
    assert_eq!(r.worlds[1].scenarios[0].satisfying_actions, ["B"]);
    assert!(r.policy.is_empty());
    i.actions[1].when.push(eq("active", "east"));
    let mixed = evaluate(&i).unwrap();
    let search = mixed.possibility.unwrap();
    assert_eq!(search.some_world, Possibility::Possible);
    assert_eq!(search.each_world, Possibility::Impossible);
    assert_eq!(search.impossible_worlds, [1]);
    assert_eq!(
        mixed.worlds[1].scenarios[0].trials[1].eligible,
        Grade::Violated
    );
    assert!(mixed.worlds[1].scenarios[0].trials[1].executions.is_empty());
    i.bounds.actions = None;
    let open = evaluate(&i).unwrap().possibility.unwrap();
    assert_eq!(open.each_world, Possibility::Unknown);
    assert_eq!(open.unresolved_worlds, [1]);
    assert_eq!(open.some_world, Possibility::Possible);
    i.bounds.states = None;
    i.actions[1].when.clear();
    let states = evaluate(&i).unwrap().possibility.unwrap();
    assert_eq!(states.possible_worlds, [0, 1]);
    assert_eq!(states.each_world, Possibility::Unknown);
}

#[test]
fn observation_class_is_indexed_by_symbols_available_at_choice_only() {
    let hidden = run("hidden");
    assert_eq!(hidden.policy.len(), 1);
    assert_eq!(hidden.policy[0].worlds, [0, 1]);
    assert_eq!(hidden.policy[0].alternatives[0].refuted_by, [1]);
    assert_eq!(hidden.policy[0].alternatives[1].refuted_by, [0]);
    assert_eq!(hidden.policy[0].chosen, None);
    let late = run("late");
    assert_eq!(hidden.policy, late.policy);
    assert_eq!(late.signals[0].information, Information::Late);
    let mut i = example("observed").unwrap();
    i.signals[0].available_at = i.choose_at;
    let visible = evaluate(&i).unwrap();
    assert_eq!(visible.policy[0].history["lamp"], "amber");
    assert_eq!(visible.policy[0].chosen.as_deref(), Some("B"));
    assert_eq!(visible.policy[1].history["lamp"], "green");
    assert_eq!(visible.policy[1].chosen.as_deref(), Some("A"));
    i.signals[0].mapping[0].value = "amber".into();
    assert_eq!(evaluate(&i).unwrap().decision, Some(Block));
    i.signals[0].mapping.pop();
    let missing = evaluate(&i).unwrap();
    assert_eq!(missing.decision, Some(Hold));
    assert_eq!(missing.signals[0].information, Information::Unresolved);
    assert!(missing.worlds.iter().all(|w| w.history.is_empty()));
    i.signals[0].mapping.push(Reading {
        value: "red".into(),
        when: vec![],
    });
    assert_eq!(evaluate(&i).unwrap().decision, Some(Hold));
}

#[test]
fn fixed_witness_never_switches_to_a_better_alternative() {
    let mut i = example("fixed").unwrap();
    let r = evaluate(&i).unwrap();
    assert_eq!(r.coverage.uncertain_factors, ["active"]);
    assert!(
        r.worlds
            .iter()
            .all(|w| w.scenarios[0].trials.len() == 1 && w.scenarios[0].trials[0].action == "A")
    );
    assert!(r.reads.iter().any(|s| s.contains("active")));
    i.constraints.push(fact("west-record", "active", "west"));
    let failed = evaluate(&i).unwrap();
    assert_eq!(failed.decision, Some(Block));
    assert_eq!(failed.coverage.raw_assignments, 2);
    assert_eq!(failed.coverage.consistent_assignments, 1);
    assert_eq!(
        failed.coverage.constraints[0].evidence.locator,
        "west-record"
    );
    i.installed = Some(examples::fixed("B"));
    assert_eq!(evaluate(&i).unwrap().decision, Some(Clear));
    i.bounds.population = None;
    assert_eq!(evaluate(&i).unwrap().decision, Some(Hold));
    i.installed = Some(examples::fixed("A"));
    assert_eq!(evaluate(&i).unwrap().decision, Some(Block));
}

#[test]
fn conjoin_required_scenarios_in_each_shared_state() {
    let r = run("robust");
    assert_eq!(r.coverage.scenarios, ["east-cut", "west-cut"]);
    assert!(r.coverage.remaining_scenarios.is_empty());
    assert!(r.coverage.unresolved_scenarios.is_empty());
    for w in &r.worlds {
        assert_eq!(w.joint, Grade::Violated);
        assert_eq!(
            w.scenarios
                .iter()
                .filter(|s| s.joint == Grade::Satisfied)
                .count(),
            1
        );
        assert!(w.scenarios.iter().all(|s| s.trials[0].action == "A"));
    }
    for idx in 0..2 {
        assert_ne!(
            r.worlds[0].scenarios[idx].joint,
            r.worlds[1].scenarios[idx].joint
        );
    }
    assert_eq!(r.findings[0].grade_when_applicable, Grade::Unknown);
    let mut i = example("robust").unwrap();
    i.requirements[0].satisfies = vec![vec![eq("$action", "A")]];
    assert_eq!(evaluate(&i).unwrap().decision, Some(Clear));
    i.requirements[0].when = vec![eq("$scenario", "east-cut")];
    let incomplete = evaluate(&i).unwrap();
    assert_eq!(incomplete.decision, Some(Hold));
    assert_eq!(incomplete.coverage.unresolved_scenarios, ["west-cut"]);
}

#[test]
fn two_properties_cannot_borrow_different_outcomes_from_one_action() {
    let mut i = example("one-attempt").unwrap();
    i.actions.truncate(1);
    i.actions[0].outcomes = vec!["cached".into(), "origin".into()];
    i.requirements[0].satisfies = vec![vec![eq("$outcome", "cached")]];
    i.requirements[1].satisfies = vec![vec![eq("$outcome", "origin")]];
    assert_eq!(evaluate(&i).unwrap().decision, Some(Block));
    i.requirements.pop();
    assert_eq!(evaluate(&i).unwrap().decision, Some(Clear));
    i.mode = Mode::Strategy;
    assert_eq!(evaluate(&i).unwrap().decision, Some(Block));
    i.mode = Mode::Possibility;
    assert_eq!(
        evaluate(&i).unwrap().possibility.unwrap().some_world,
        Possibility::Possible
    );
}

#[test]
fn correlated_factors_and_transitive_conflicts_keep_other_scopes_intact() {
    let mut i = example("fixed").unwrap();
    for id in ["route", "map", "zone"] {
        i.factors.push(Factor {
            id: id.into(),
            values: vec!["east".into(), "west".into()],
        });
    }
    for (left, right) in [("active", "route"), ("route", "map")] {
        i.constraints.push(Constraint {
            id: left.into(),
            evidence: examples::source(left),
            allowed: ["east", "west"]
                .into_iter()
                .map(|v| vec![eq(left, v), eq(right, v)])
                .collect(),
        });
    }
    i.constraints.push(fact("zone-observation", "zone", "west"));
    i.constraints.push(fact("map-observation", "map", "west"));
    assert_eq!(evaluate(&i).unwrap().decision, Some(Block));
    i.constraints
        .push(fact("active-observation", "active", "east"));
    let mut other = rule("isolation", vec![vec![eq("zone", "east")]]);
    other.scope = "guest".into();
    i.subjects.push(Subject {
        id: "other".into(),
        scope: "guest".into(),
        evidence: examples::source("guest-roster"),
    });
    i.requirements.push(other);
    let split = evaluate(&i).unwrap();
    assert_eq!(split.coverage.domain, Domain::Conflict);
    assert_eq!(split.coverage.consistent_assignments, 0);
    assert_eq!(split.coverage.projected_assignments, 1);
    assert_eq!(split.conflicts[0].factors, ["active", "map", "route"]);
    assert_eq!(split.conflicts[0].observations.len(), 4);
    assert_eq!(split.conflicts[0].affected_requirements, ["serve"]);
    assert_eq!(split.conflicts[0].independent_requirements, ["isolation"]);
    assert_eq!(split.decision, Some(Block));
    assert_eq!(split.findings[0].grade_when_applicable, Grade::Violated);
    assert_eq!(split.findings[1].grade_when_applicable, Grade::Unknown);
    i.requirements[1].mandatory = false;
    assert_eq!(evaluate(&i).unwrap().decision, Some(Hold));
    i.requirements[0].mandatory = false;
    i.requirements[1].mandatory = true;
    i.requirements[1].satisfies = vec![vec![eq("zone", "west")]];
    assert_eq!(evaluate(&i).unwrap().decision, Some(Clear));
}

#[test]
fn conflicting_component_is_not_an_empty_universal_or_existential_proof() {
    let mut i = example("conflict").unwrap();
    i.requirements[0].satisfies = vec![vec![eq("active", "west"), eq("$action", "B")]];
    let conflict = evaluate(&i).unwrap();
    assert_eq!(conflict.decision, Some(Hold));
    assert!(conflict.reads[0].contains("east-observation"));
    assert!(conflict.reads[0].contains("west-observation"));
    i.installed = None;
    for mode in [Mode::Attempt, Mode::Strategy, Mode::Possibility] {
        i.mode = mode;
        let r = evaluate(&i).unwrap();
        assert_eq!(r.coverage.consistent_assignments, 0);
        if let Some(search) = r.possibility {
            assert_eq!(search.some_world, Possibility::Unknown);
            assert_eq!(search.each_world, Possibility::Unknown);
        } else {
            assert_eq!(r.decision, Some(Hold));
        }
    }
}

#[test]
fn empty_action_set_and_empty_subject_set_have_distinct_proofs() {
    let unavailable = run("unavailable");
    assert_eq!(unavailable.decision, Some(Block));
    assert_eq!(unavailable.coverage.subject_count, 1);
    assert!(unavailable.coverage.actions.is_empty());
    assert_eq!(
        unavailable.worlds[0].scenarios[0].availability,
        Availability::Unavailable
    );
    assert_eq!(unavailable.findings[0].applicability, Applicability::Always);
    assert_eq!(unavailable.coverage.executions, 0);
    let open = run("open");
    assert_eq!(open.decision, Some(Hold));
    assert_eq!(
        open.worlds[0].scenarios[0].availability,
        Availability::Unknown
    );
    let empty = run("empty");
    assert_eq!(empty.coverage.subject_count, 0);
    assert_eq!(empty.coverage.actions.len(), 2);
    assert_eq!(empty.decision, Some(Hold));
    assert_eq!(empty.findings[0].applicability, Applicability::Never);
    assert_eq!(
        empty.worlds[0].scenarios[0].availability,
        Availability::NotRequired
    );
    let mut i = example("minimum").unwrap();
    assert_eq!(evaluate(&i).unwrap().decision, Some(Block));
    i.bounds.population = None;
    assert_eq!(evaluate(&i).unwrap().decision, Some(Hold));
    i.minimum_subjects = Some(0);
    i.bounds.population = Some(examples::source("roster"));
    assert_eq!(evaluate(&i).unwrap().decision, Some(Hold));
    let mut i = example("unavailable").unwrap();
    i.bounds.states = None;
    let independent = evaluate(&i).unwrap();
    assert_eq!(independent.decision, Some(Block));
    assert_eq!(independent.open_state_proof.unwrap().joint, Grade::Violated);
}

#[test]
fn conditional_applicability_never_vacuously_clears_or_blocks() {
    let mut i = example("conditional").unwrap();
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Some(Hold));
    assert_eq!(r.findings[0].applicability, Applicability::Sometimes);
    assert_eq!(r.findings[0].grade_when_applicable, Grade::Satisfied);
    i.requirements
        .push(rule("separate", vec![vec![eq("$action", "A")]]));
    assert_eq!(evaluate(&i).unwrap().decision, Some(Clear));
    i.requirements[0].satisfies = vec![vec![eq("$action", "B")]];
    let sometimes = evaluate(&i).unwrap();
    assert_eq!(
        sometimes
            .findings
            .iter()
            .find(|f| f.requirement == "serve")
            .unwrap()
            .grade_when_applicable,
        Grade::Violated
    );
    assert_eq!(sometimes.decision, Some(Hold));
    i.requirements[0].mandatory = false;
    assert_eq!(evaluate(&i).unwrap().decision, Some(Clear));
    i.requirements[1].mandatory = false;
    assert_eq!(evaluate(&i).unwrap().decision, Some(Hold));
}

#[test]
fn independent_policy_enumeration_agrees_for_every_two_state_payoff_table() {
    // Enumerate all four deterministic policies directly. The implementation
    // instead intersects admissible action sets for each observable history.
    let mut checked = 0;
    for visible in [false, true] {
        for restricted in 0..4 {
            let mut i = example(if visible { "observed" } else { "hidden" }).unwrap();
            i.factors.push(Factor {
                id: "constant".into(),
                values: vec!["on".into(), "off".into()],
            });
            i.constraints.push(fact("record", "constant", "on"));
            let states = ["east", "west"];
            let acts = ["A", "B"];
            let outcomes = ["fast", "slow"];
            for (a, action) in i.actions.iter_mut().enumerate() {
                action.outcomes = outcomes.map(str::to_owned).into();
                if restricted & (1 << a) != 0 {
                    action.when = vec![eq("active", states[a])];
                }
            }
            for table in 0u16..256 {
                let mut rows = vec![vec![eq("constant", "off")]];
                for (s, state) in states.iter().enumerate() {
                    for (a, act) in acts.iter().enumerate() {
                        for (o, outcome) in outcomes.iter().enumerate() {
                            if (table >> (s * 4 + a * 2 + o)) & 1 == 1 {
                                rows.push(vec![
                                    eq("active", state),
                                    eq("$action", act),
                                    eq("$outcome", outcome),
                                ]);
                            }
                        }
                    }
                }
                i.requirements[0].satisfies = rows;
                let valid_policy = |p: [usize; 2]| {
                    (visible || p[0] == p[1])
                        && p.iter().enumerate().all(|(s, &a)| {
                            let eligible = (restricted & (1 << a)) == 0 || s == a;
                            eligible && (table >> (4 * s + 2 * a)) & 3 == 3
                        })
                };
                let feasible = [[0, 0], [0, 1], [1, 0], [1, 1]]
                    .into_iter()
                    .any(valid_policy);
                let r = evaluate(&i).unwrap();
                assert_eq!(
                    r.decision,
                    Some(if feasible { Clear } else { Block }),
                    "visible={visible}, restrictions={restricted}, table={table:#010b}"
                );
                if feasible {
                    let mut p = [2; 2];
                    for class in &r.policy {
                        for &w in &class.worlds {
                            p[w] = acts
                                .iter()
                                .position(|&id| Some(id) == class.chosen.as_deref())
                                .unwrap();
                        }
                    }
                    assert!(valid_policy(p));
                } else {
                    assert!(
                        r.policy.iter().any(|class| class
                            .alternatives
                            .iter()
                            .all(|a| !a.refuted_by.is_empty()))
                    );
                }
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 2048);
}

#[test]
fn reject_invalid_bindings_time_domains_limits_and_preanswered_input() {
    let baseline = example("observed").unwrap();
    let mut value = serde_json::to_value(&baseline).unwrap();
    value["requirements"][0]["expected"] = serde_json::json!("clear");
    assert!(serde_json::from_value::<Input>(value).is_err());
    let invalid = |change: fn(&mut Input)| {
        let mut i = baseline.clone();
        change(&mut i);
        assert!(evaluate(&i).is_err(), "{i:?}");
    };
    invalid(|i| i.horizon = 2);
    invalid(|i| i.subjects[0].evidence.locator.clear());
    invalid(|i| i.actions.push(i.actions[0].clone()));
    invalid(|i| i.actions[0].outcomes.clear());
    invalid(|i| i.factors[0].values.clear());
    invalid(|i| i.factors[0].id = "$action".into());
    invalid(|i| i.signals[0].available_at = 0);
    invalid(|i| i.signals[0].mapping[0].when = vec![eq("$action", "A")]);
    invalid(|i| i.requirements[0].when = vec![eq("$outcome", "direct")]);
    invalid(|i| i.requirements[0].satisfies = vec![vec![]]);
    invalid(|i| {
        i.requirements[0].satisfies = vec![vec![eq("active", "east"), eq("active", "west")]]
    });
    invalid(|i| i.constraints.push(fact("bad", "absent", "east")));
    invalid(|i| i.constraints.push(fact("bad", "active", "outside")));
    invalid(|i| i.installed = Some(examples::fixed("A")));
    invalid(|i| i.mode = Mode::Fixed);
    invalid(|i| i.scenarios.push("extra".into()));
    invalid(|i| {
        for n in 1..=6 {
            i.factors.push(Factor {
                id: format!("fault-{n}"),
                values: vec!["x".into(), "y".into()],
            });
        }
    });
    invalid(|i| {
        for n in 1..=5 {
            i.factors.push(Factor {
                id: format!("fault-{n}"),
                values: vec!["x".into(), "y".into()],
            });
        }
        for n in 1..=11 {
            let mut r = i.requirements[0].clone();
            r.id = format!("rule-{n}");
            i.requirements.push(r);
        }
        for action in &mut i.actions {
            action.outcomes = ["fast", "slow", "retry", "direct"]
                .map(str::to_owned)
                .into();
        }
    });
}

#[test]
fn open_actions_preserve_independent_failure_in_each_state() {
    let mut i = example("possible").unwrap();
    i.actions.truncate(1);
    i.bounds.actions = None;
    i.requirements = vec![
        rule("east-service", vec![vec![eq("active", "east")]]),
        rule("west-service", vec![vec![eq("active", "west")]]),
    ];
    for mode in [Mode::Attempt, Mode::Strategy, Mode::Possibility] {
        i.mode = mode;
        let report = evaluate(&i).unwrap();
        assert!(
            report.worlds.iter().all(|w| w.joint == Grade::Violated),
            "{mode:?}"
        );
        assert!(
            report
                .findings
                .iter()
                .all(|f| f.grade_when_applicable == Grade::Unknown)
        );
        if mode == Mode::Possibility {
            let p = report.possibility.unwrap();
            assert_eq!(p.some_world, Possibility::Impossible);
            assert_eq!(p.each_world, Possibility::Impossible);
            assert_eq!(p.impossible_worlds, [0, 1]);
        } else {
            assert_eq!(report.decision, Some(Block));
        }
    }
}

#[test]
fn missing_signal_elsewhere_cannot_erase_a_proven_policy_obstruction() {
    let mut i = example("observed").unwrap();
    i.factors[0].values.push("spare".into());
    i.requirements[0]
        .satisfies
        .push(vec![eq("active", "spare")]);
    for row in &mut i.signals[0].mapping {
        row.value = "same".into();
    }
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Some(Block));
    assert_eq!(r.signals[0].information, Information::Unresolved);
    assert!(r.worlds.iter().all(|w| w.joint == Grade::Satisfied));
}

#[test]
fn open_state_scope_retains_proven_applicability_and_grade() {
    let mut i = example("fixed").unwrap();
    i.bounds.states = None;
    i.requirements[0].satisfies = vec![vec![eq("$action", "B")]];
    let mut absent = rule("unrelated", vec![vec![eq("active", "east")]]);
    absent.scope = "other".into();
    i.requirements.push(absent);
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Some(Block));
    assert_eq!(r.findings[0].applicability, Applicability::Always);
    assert_eq!(r.findings[0].grade_when_applicable, Grade::Violated);
    assert_eq!(r.findings[1].applicability, Applicability::Never);
    assert_eq!(r.findings[1].grade_when_applicable, Grade::Inapplicable);
}

#[test]
fn incompatible_exclusive_bindings_still_block_an_open_roster() {
    let mut i = example("one-attempt").unwrap();
    i.bounds.actions = None;
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Some(Block));
    let proof = r.worlds[0].scenarios[0].choice_proof.as_ref().unwrap();
    assert_eq!(proof.joint_obstruction, ["locality", "residency"]);
    assert!(proof.predicates.values().all(|g| *g == Grade::Unknown));
    i.requirements[1].satisfies.push(vec![eq("$action", "A")]);
    let supported = evaluate(&i).unwrap();
    assert_eq!(supported.decision, Some(Clear));
    assert!(
        supported.worlds[0].scenarios[0]
            .choice_proof
            .as_ref()
            .unwrap()
            .joint_obstruction
            .is_empty()
    );
}

#[test]
fn an_open_outcome_domain_prevents_false_member_attribution() {
    let mut i = example("possible").unwrap();
    i.mode = Mode::Attempt;
    i.bounds.actions = None;
    i.actions[0].outcomes = vec!["bad".into()];
    i.actions[1].outcomes = vec!["good".into()];
    i.actions[1].when = vec![eq("active", "east")];
    i.constraints.push(fact("record", "active", "west"));
    i.requirements[0].satisfies = vec![vec![eq("$outcome", "good")]];
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Some(Hold));
    assert_eq!(r.findings[0].applicability, Applicability::Always);
    assert_eq!(r.findings[0].grade_when_applicable, Grade::Unknown);
    i.bounds.actions = Some(examples::source("exhaustive"));
    let closed = evaluate(&i).unwrap();
    assert_eq!(closed.decision, Some(Block));
    assert_eq!(closed.findings[0].grade_when_applicable, Grade::Violated);
}

#[test]
fn known_mismatch_covers_every_unseen_state_but_not_an_unresolved_alternative() {
    let mut i = example("fixed").unwrap();
    i.bounds.states = None;
    i.requirements[0].satisfies = vec![vec![eq("active", "east"), eq("$action", "B")]];
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Some(Block));
    assert_eq!(r.open_state_proof.unwrap().joint, Grade::Violated);
    assert_eq!(r.findings[0].grade_when_applicable, Grade::Violated);
    i.requirements[0].satisfies.push(vec![eq("active", "west")]);
    let mixed = evaluate(&i).unwrap();
    assert_eq!(mixed.decision, Some(Hold));
    assert_eq!(mixed.open_state_proof.unwrap().joint, Grade::Unknown);
    i.requirements[0].satisfies.push(vec![eq("$action", "A")]);
    let known = evaluate(&i).unwrap();
    assert_eq!(known.decision, Some(Hold));
    assert_eq!(known.findings[0].grade_when_applicable, Grade::Satisfied);
}

#[test]
fn a_tautology_never_couples_an_independent_violation_to_a_conflict() {
    let mut i = example("conflict").unwrap();
    i.factors.push(Factor {
        id: "price".into(),
        values: vec!["ok".into(), "bad".into()],
    });
    i.constraints.push(fact("price-observed", "price", "bad"));
    i.requirements[0].satisfies = vec![vec![eq("price", "ok")]];
    let before = evaluate(&i).unwrap();
    assert_eq!(before.decision, Some(Block));
    i.constraints.push(Constraint {
        id: "no-op".into(),
        evidence: examples::source("other"),
        allowed: vec![
            vec![eq("active", "east")],
            vec![eq("active", "west")],
            vec![eq("price", "ok")],
        ],
    });
    let after = evaluate(&i).unwrap();
    assert_eq!(after.decision, Some(Block));
    assert_eq!(before.conflicts, after.conflicts);
    assert_eq!(before.worlds, after.worlds);
    assert_eq!(before.findings, after.findings);
    assert_eq!(after.coverage.constraints.len(), 4);
    // Both alternatives below constrain price identically. The expression
    // is independent of active over its complete two-value domain.
    i.constraints.last_mut().unwrap().allowed = vec![
        vec![eq("active", "east"), eq("price", "bad")],
        vec![eq("active", "west"), eq("price", "bad")],
    ];
    let independent = evaluate(&i).unwrap();
    assert_eq!(independent.decision, Some(Block));
    assert_eq!(before.conflicts, independent.conflicts);
}

#[test]
fn unknown_eligibility_does_not_repair_an_incompatible_installed_choice() {
    let mut i = example("conflict").unwrap();
    i.actions[0].when = vec![eq("active", "east")];
    i.requirements[0].satisfies = vec![vec![eq("$action", "B")]];
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Some(Block));
    let s = &r.worlds[0].scenarios[0];
    assert_eq!(s.availability, Availability::Unknown);
    assert_eq!(
        s.choice_proof.as_ref().unwrap().joint_obstruction,
        ["serve"]
    );
    assert!(s.trials[0].executions.is_empty());
    i.requirements[0].satisfies = vec![vec![eq("$action", "A")]];
    assert_eq!(evaluate(&i).unwrap().decision, Some(Hold));
}

#[test]
fn conditional_scenarios_and_projection_labels_are_explicit() {
    let mut i = example("robust").unwrap();
    i.scenarios.truncate(1);
    i.requirements[0].satisfies.truncate(1);
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Some(Hold));
    assert_eq!(r.coverage.conditional_scenarios, ["east-cut"]);
    let mut i = example("conflict").unwrap();
    i.mode = Mode::Possibility;
    i.installed = None;
    i.requirements[0].satisfies = vec![vec![eq("$action", "A")]];
    let r = evaluate(&i).unwrap();
    assert_eq!(r.coverage.consistent_assignments, 0);
    assert_eq!(r.label(), "Possible in each independent projection");
    assert!(r.reason.contains("unaffected projection"));
}

#[test]
fn obstruction_proof_uses_only_confirmed_indistinguishable_worlds() {
    let mut i = example("observed").unwrap();
    i.factors[0].values.push("middle".into());
    i.requirements[0]
        .satisfies
        .push(vec![eq("active", "middle")]);
    for row in &mut i.signals[0].mapping {
        row.value = "same".into();
    }
    let r = evaluate(&i).unwrap();
    let proof = r.policy[0].obstruction.as_ref().unwrap();
    assert_eq!(proof.history["lamp"], "same");
    assert_eq!(proof.worlds, [0, 2]);
    assert_eq!(proof.alternatives[0].refuted_by, [2]);
    assert_eq!(proof.alternatives[1].refuted_by, [0]);
    assert_eq!(
        r.signals[0].observed_symbols,
        [Some("same".into()), None, Some("same".into())]
    );
    i.signals[0].mapping.pop();
    let unresolved = evaluate(&i).unwrap();
    assert_eq!(unresolved.decision, Some(Hold));
    assert!(unresolved.policy[0].obstruction.is_none());
}
