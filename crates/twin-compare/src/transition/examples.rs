use super::*;
use anyhow::bail;

pub const CASES: &[&str] = &[
    "baseline",
    "temporary-broad",
    "endpoint-only",
    "in-flight",
    "boundary-in-flight",
    "unknown-timing",
    "atomic-cut",
    "async-peer",
    "checkpoint-only",
    "guessed-order",
    "unknown-boundary",
    "stale-atomic",
    "partial-violation",
];

fn rule(gate: &str, permit: bool) -> Rule {
    Rule {
        gate: gate.into(),
        permit,
    }
}

fn update(id: &str, earliest: i16, latest: i16, writes: Vec<Rule>) -> Update {
    Update {
        id: id.into(),
        kind: Effect::Install,
        after: vec![],
        earliest,
        latest,
        writes,
    }
}

fn fixed(delay: i16) -> Delay {
    Delay {
        min: delay,
        max: delay,
    }
}

pub fn example(name: &str) -> Result<Input> {
    let mut open = update("open-u", 1, 3, vec![rule("U", true)]);
    open.after.push("close-v".into());
    let mut input = Input {
        subject: "X".into(),
        revision: "r1".into(),
        requirement: Requirement::Continuous,
        initial: vec![rule("U", false), rule("V", true)],
        terminal: vec![rule("U", true), rule("V", false)],
        horizon: 3,
        exhaustive: true,
        families: vec![Family {
            id: "normal".into(),
            basis: Basis::Admitted,
            updates: vec![update("close-v", 1, 3, vec![rule("V", false)]), open],
            atomic: vec![],
        }],
        traffic: Traffic {
            delays: Some(vec![Delay { min: 1, max: 2 }]),
            boundary: Some(vec![]),
        },
    };
    match name {
        "baseline" => (),
        "temporary-broad" | "checkpoint-only" | "guessed-order" | "partial-violation" => {
            input.terminal = input.initial.clone();
            input.horizon = 2;
            let mut temporary = update("temporary-permit", 1, 1, vec![rule("U", true)]);
            temporary.kind = Effect::Temporary;
            let mut restore = update("restore-deny", 2, 2, vec![rule("U", false)]);
            restore.kind = Effect::Compensate;
            restore.after.push(temporary.id.clone());
            input.families[0].updates = vec![temporary, restore];
            if name == "checkpoint-only" {
                input.requirement = Requirement::Checkpoints;
            }
            if name == "guessed-order" {
                input.families[0].basis = Basis::Guessed;
            }
            if name == "partial-violation" {
                input.exhaustive = false;
            }
        }
        "endpoint-only" => {
            input.families.clear();
            input.exhaustive = false;
            input.traffic.boundary = None;
            input.traffic.delays = None;
        }
        "in-flight" | "boundary-in-flight" | "unknown-timing" => {
            std::mem::swap(&mut input.initial, &mut input.terminal);
            input.horizon = 2;
            let close = update("close-u", 1, 1, vec![rule("U", false)]);
            let mut open = update("open-v", 2, 2, vec![rule("V", true)]);
            open.after.push(close.id.clone());
            input.families[0].updates = vec![close, open];
            input.traffic.delays = match name {
                "unknown-timing" => None,
                "boundary-in-flight" => {
                    input.traffic.boundary = Some(vec![vec![Passage {
                        gate: "U".into(),
                        tick: -1,
                    }]]);
                    Some(vec![fixed(3)])
                }
                _ => Some(vec![fixed(2)]),
            };
        }
        "atomic-cut" | "async-peer" | "stale-atomic" => {
            input.horizon = 2;
            let mut cut = update("cutover", 1, 2, input.terminal.clone());
            let f = &mut input.families[0];
            f.updates.clear();
            if name == "async-peer" {
                input.initial[1].permit = false;
                input.initial.push(rule("W", true));
                input.terminal[1].permit = true;
                input.terminal.push(rule("W", false));
                cut.writes[1].permit = true;
                input.traffic.delays = Some(vec![fixed(1), fixed(1)]);
                f.updates
                    .push(update("close-peer", 1, 2, vec![rule("W", false)]));
            }
            f.atomic.push(Atomic {
                subject: input.subject.clone(),
                revision: input.revision.clone(),
                family: f.id.clone(),
                update: cut.clone(),
            });
            f.updates.push(cut);
            if name == "stale-atomic" {
                input.revision = "r2".into();
            }
        }
        "unknown-boundary" => input.traffic.boundary = None,
        _ => bail!("Unknown transition case"),
    }
    Ok(input)
}
