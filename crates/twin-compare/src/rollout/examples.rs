use super::*;

pub const CASES: &[&str] = &[
    "second",
    "reordered",
    "all",
    "none",
    "only-x",
    "replace-x",
    "serial-a",
    "serial-b",
    "approved-a",
    "changed-b",
];

fn item(id: &str, label: &str, serial: &str, address: &str) -> Item {
    Item {
        id: id.into(),
        display_name: label.into(),
        hostname: label.to_ascii_lowercase(),
        management_address: address.into(),
        serial: serial.into(),
        interface_name: "Gi1/0/1".into(),
        references: vec![format!("link-{serial}")],
    }
}

fn inventory(replace: bool) -> Input {
    let scope = "training-campus";
    let phases = vec![
        Phase {
            id: "phase-1".into(),
            items: vec![
                item("switch", "SW-01", "A", "192.0.2.10"),
                if replace {
                    item("Y", "SW-Y", "Y", "192.0.2.12")
                } else {
                    item("X", "SW-X", "X", "192.0.2.11")
                },
            ],
        },
        Phase {
            id: "phase-2".into(),
            items: vec![
                item("switch", "SW-01", "B", "192.0.2.10"),
                item("Z", "SW-Z", "Z", "192.0.2.13"),
            ],
        },
    ];
    let mut observations = Vec::new();
    for phase in &phases {
        for item in &phase.items {
            observations.push(Observation {
                id: item.references[0].clone(),
                subject: item.key(scope, &phase.id),
                source: "interface-capture-1".into(),
                operational: true,
            });
        }
    }
    Input {
        scope: scope.into(),
        phases,
        observations,
        selection: Selection::None,
        decisions: vec![],
        generation: 0,
        previous: None,
    }
}

pub fn example(name: &str) -> Result<Input> {
    let mut input = inventory(name == "replace-x");
    let key = |phase: usize, item: usize| {
        let p = &input.phases[phase];
        p.items[item].key(&input.scope, &p.id)
    };
    let (a, x, b, z) = (key(0, 0), key(0, 1), key(1, 0), key(1, 1));
    match name {
        "second" | "reordered" | "serial-a" | "serial-b" => {
            input.selection = Selection::Keys(vec![b]);
            if name == "reordered" {
                input.phases.reverse();
                for phase in &mut input.phases {
                    phase.items.reverse();
                }
            }
            if name == "serial-a" {
                // A's one observation is referenced by both phases. Its own
                // subject never changes when the second item cites it.
                input.observations.retain(|obs| obs.id != "link-B");
                input.phases[1].items[0].references = vec!["link-A".into()];
            }
            Ok(input)
        }
        "none" | "replace-x" => Ok(input),
        "all" | "only-x" => {
            input.selection = if name == "all" {
                Selection::All
            } else {
                Selection::Keys(vec![x])
            };
            approve(&input, "exercise-reviewer")
        }
        "approved-a" | "changed-b" => {
            input.selection = Selection::Keys(vec![a, z]);
            let approved = approve(&input, "exercise-reviewer")?;
            if name == "approved-a" {
                return Ok(approved);
            }
            for obs in &mut input.observations {
                if obs.subject == x || obs.subject == b {
                    obs.id.push_str("-2");
                    obs.source = "interface-capture-2".into();
                    obs.operational = obs.subject == x;
                }
            }
            input.phases[0].items[1].references = vec!["link-X-2".into()];
            input.phases[1].items[0].references = vec!["link-B-2".into()];
            select(&restore(&approved, &input)?, Selection::Keys(vec![x, b]))
        }
        _ => anyhow::bail!("unknown rollout example"),
    }
}
