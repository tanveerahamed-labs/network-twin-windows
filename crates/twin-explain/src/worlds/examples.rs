//! Open teaching records. Names never enter the evaluation model.
use super::*;
use anyhow::ensure;

pub const CASES: &[&str] = &[
    "fixed",
    "robust",
    "possible",
    "hidden",
    "observed",
    "late",
    "one-attempt",
    "conflict",
    "unavailable",
    "empty",
    "minimum",
    "conditional",
    "open",
];

pub(super) fn source(locator: &str) -> Source {
    Source {
        source: "Orders".into(),
        locator: locator.into(),
    }
}
pub(super) fn eq(field: &str, value: &str) -> Test {
    Test {
        field: field.into(),
        equals: value.into(),
    }
}
pub(super) fn rule(id: &str, satisfies: Predicate) -> Requirement {
    Requirement {
        id: id.into(),
        scope: "orders".into(),
        mandatory: true,
        when: vec![],
        satisfies,
    }
}
pub(super) fn fixed(action: &str) -> Installed {
    Installed {
        action: action.into(),
        evidence: source("installed-selector"),
    }
}
pub(super) fn fact(id: &str, field: &str, value: &str) -> Constraint {
    Constraint {
        id: id.into(),
        evidence: source(id),
        allowed: vec![vec![eq(field, value)]],
    }
}
pub fn example(name: &str) -> Result<Input> {
    ensure!(CASES.contains(&name), "unknown shared-state exercise");
    let mut input = Input {
        attempt: "orders-dispatch".into(),
        mode: Mode::Strategy,
        horizon: 1,
        choose_at: 10,
        bounds: Bounds {
            population: Some(source("manifest")),
            states: Some(source("fault-catalogue")),
            actions: Some(source("allowed-dispatches")),
        },
        subjects: vec![Subject {
            id: "request".into(),
            scope: "orders".into(),
            evidence: source("request-journal"),
        }],
        minimum_subjects: None,
        factors: vec![Factor {
            id: "active".into(),
            values: vec!["east".into(), "west".into()],
        }],
        constraints: vec![],
        signals: vec![],
        actions: ["A", "B"]
            .map(|a| Action {
                id: a.into(),
                when: vec![],
                outcomes: vec!["direct".into()],
            })
            .into(),
        installed: None,
        scenarios: vec![],
        requirements: vec![rule(
            "serve",
            vec![
                vec![eq("active", "east"), eq("$action", "A")],
                vec![eq("active", "west"), eq("$action", "B")],
            ],
        )],
    };
    match name {
        "fixed" | "conditional" | "conflict" => {
            input.mode = Mode::Fixed;
            input.installed = Some(fixed("A"));
            if name == "conditional" {
                input.requirements[0].when.push(eq("active", "east"));
            }
            if name == "conflict" {
                input
                    .constraints
                    .push(fact("east-observation", "active", "east"));
                input
                    .constraints
                    .push(fact("west-observation", "active", "west"));
            }
        }
        "robust" => {
            input.mode = Mode::Robustness;
            input.installed = Some(fixed("A"));
            input.scenarios = vec!["east-cut".into(), "west-cut".into()];
            input.requirements[0].satisfies = vec![
                vec![
                    eq("$action", "A"),
                    eq("$scenario", "east-cut"),
                    eq("active", "west"),
                ],
                vec![
                    eq("$action", "A"),
                    eq("$scenario", "west-cut"),
                    eq("active", "east"),
                ],
            ];
        }
        "possible" => input.mode = Mode::Possibility,
        "observed" | "late" => {
            input.signals.push(Signal {
                id: "lamp".into(),
                evidence: source("status-panel"),
                acquired_at: 8,
                available_at: if name == "late" { 11 } else { 9 },
                mapping: vec![
                    Reading {
                        value: "green".into(),
                        when: vec![eq("active", "east")],
                    },
                    Reading {
                        value: "amber".into(),
                        when: vec![eq("active", "west")],
                    },
                ],
            });
        }
        "one-attempt" => {
            input.mode = Mode::Attempt;
            input.factors.clear();
            input.requirements = vec![
                rule("locality", vec![vec![eq("$action", "A")]]),
                rule("residency", vec![vec![eq("$action", "B")]]),
            ];
        }
        "unavailable" | "open" => {
            input.mode = Mode::Attempt;
            input.actions.clear();
            input.requirements = vec![rule("serve", vec![vec![eq("active", "east")]])];
            if name == "open" {
                input.bounds.actions = None;
            }
        }
        "empty" | "minimum" => {
            input.mode = Mode::Attempt;
            input.subjects.clear();
            if name == "minimum" {
                input.minimum_subjects = Some(1);
            }
        }
        _ => {}
    }
    Ok(input)
}
