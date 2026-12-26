use super::{Action, Direction, Ledger, Op};
use crate::{Change, Grade, LocalContext, Study};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub a_to_b: u16,
    pub b_to_a: u16,
    pub workers_a: u16,
    pub workers_b: u16,
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    Submit { command: Action },
    LoseAck { command: Action },
    Cover {},
    Cancel {},
    Recover {},
}

pub fn examples() -> &'static [(&'static str, &'static str)] {
    &[
        ("opposite", "Full queues and a lost receipt"),
        ("shortage", "One lane runs out of credit"),
        ("cancel", "Cancellation between decisions"),
        ("failure", "A child fails after acceptance"),
        ("conflict", "Same ID with a different payload"),
        ("unknown", "A receipt without a decision"),
        ("gap", "Recovery before coverage"),
    ]
}

fn request(op: Op, name: &str, direction: Direction) -> Step {
    let id = name.to_owned();
    let payload = format!("input_{name}");
    let command = match op {
        Op::Reserve => Action::Reserve {
            id,
            direction,
            payload,
        },
        Op::Accept => Action::Accept {
            id,
            direction,
            payload,
        },
        Op::Abort => Action::Abort {
            id,
            direction,
            payload,
        },
        Op::Finish => Action::Finish {
            id,
            direction,
            payload,
        },
        Op::Fail => Action::Fail {
            id,
            direction,
            payload,
        },
        Op::Receipt => Action::Receipt {
            id,
            direction,
            payload,
        },
        Op::Configure => unreachable!("Setup is supplied once by the study"),
    };
    Step::Submit { command }
}

pub fn example(slug: &str) -> Result<Input> {
    use Direction::{AToB, BToA};
    use Op::{Abort, Accept, Fail, Finish, Receipt, Reserve};
    use Step::{Cancel, Cover, Recover};

    let a = |op| request(op, "a", AToB);
    let b = |op| request(op, "b", BToA);
    let c = |op| request(op, "c", AToB);
    let d = |op| request(op, "d", BToA);
    let steps = match slug {
        "opposite" => vec![
            a(Reserve),
            b(Reserve),
            a(Accept),
            b(Abort),
            Cover {},
            Step::LoseAck {
                command: Action::Receipt {
                    id: "a".into(),
                    direction: AToB,
                    payload: "input_a".into(),
                },
            },
            Recover {},
            a(Abort),
            b(Accept),
            a(Finish),
            c(Reserve),
            d(Reserve),
            // Retry both old IDs while both one-slot lanes are full again.
            a(Reserve),
            b(Reserve),
            c(Abort),
            d(Accept),
            Cover {},
            Recover {},
            c(Accept),
            d(Abort),
            d(Finish),
            Cover {},
        ],
        "shortage" => vec![
            a(Reserve),
            c(Reserve),
            b(Reserve),
            b(Accept),
            a(Abort),
            Cover {},
            b(Finish),
            Cover {},
        ],
        "cancel" => vec![
            a(Reserve),
            b(Reserve),
            a(Accept),
            Cover {},
            Cancel {},
            a(Abort),
            b(Accept),
            b(Abort),
            a(Finish),
            Cover {},
            Recover {},
            a(Receipt),
        ],
        "failure" => vec![
            a(Reserve),
            b(Reserve),
            a(Accept),
            Cover {},
            a(Fail),
            b(Abort),
            Cover {},
            Recover {},
            a(Finish),
            a(Receipt),
        ],
        "conflict" => vec![
            a(Reserve),
            Step::Submit {
                command: Action::Accept {
                    id: "a".into(),
                    direction: AToB,
                    payload: "other".into(),
                },
            },
            a(Abort),
            Cover {},
        ],
        "unknown" => vec![a(Reserve), Cover {}, a(Receipt)],
        "gap" => vec![a(Reserve), Cover {}, a(Accept), Recover {}, a(Finish)],
        _ => bail!("Unknown transfer study"),
    };
    Ok(Input {
        a_to_b: 1,
        b_to_a: 1,
        workers_a: 4,
        workers_b: 3,
        steps,
    })
}

impl Input {
    fn validate(&self) -> Result<Action> {
        let setup = Action::Configure {
            a_to_b: self.a_to_b,
            b_to_a: self.b_to_a,
            workers_a: self.workers_a,
            workers_b: self.workers_b,
        };
        setup.command()?;
        ensure!(
            (1..=160).contains(&self.steps.len()),
            "Provide 1 through 160 transfer steps"
        );
        let mut recoveries = 0;
        for step in &self.steps {
            match step {
                Step::Submit { command } | Step::LoseAck { command } => {
                    command.command()?;
                    ensure!(
                        !matches!(step, Step::LoseAck { .. })
                            || matches!(command, Action::Receipt { .. }),
                        "Only a receipt lookup may simulate a lost acknowledgment"
                    );
                }
                Step::Recover {} => recoveries += 1,
                Step::Cancel {} | Step::Cover {} => {}
            }
        }
        ensure!(recoveries <= 8, "At most eight recoveries per exercise");
        Ok(setup)
    }
}

fn replay(original: &Ledger) -> Result<Ledger> {
    let mut rebuilt = Ledger::default();
    for entry in &original.entries {
        ensure!(
            rebuilt.apply(&entry.action, &entry.context)?.changed,
            "Transfer replay lost a mutation"
        );
    }
    rebuilt.check()?;
    ensure!(rebuilt == *original, "Rebuilt transfer history differs");
    Ok(rebuilt)
}

#[derive(Default)]
struct Evidence<'a> {
    gaps: BTreeMap<String, (Grade, String, usize, usize)>,
    missing: BTreeSet<&'a str>,
    lost: u64,
    prior: u64,
    recovered: u64,
    skipped: usize,
}

impl<'a> Evidence<'a> {
    fn observe(
        &mut self,
        step: &'a Step,
        command: &'a Action,
        change: Change,
        index: usize,
    ) -> Result<()> {
        if change.changed {
            return Ok(());
        }
        if change.grade != Grade::Clear {
            self.gaps
                .entry(change.code)
                .or_insert((change.grade, change.detail, index, 0))
                .3 += 1;
            return Ok(());
        }
        if matches!(change.code.as_str(), "receipt-accepted" | "receipt-aborted")
            && let super::Command::Request(_, id, _, _) = command.command()?
        {
            if matches!(step, Step::LoseAck { .. }) {
                self.lost += 1;
                self.missing.insert(id);
            } else {
                self.prior += 1;
                self.missing.remove(id);
            }
        }
        Ok(())
    }
}

pub fn evaluate(input: &Input) -> Result<Study> {
    let setup = input.validate()?;
    let mut ctx = LocalContext {
        epoch: 1,
        generation: 1,
        position: 1,
        covered: 0,
        cancelled: false,
    };
    let mut ledger = Ledger::default();
    ensure!(
        ledger.apply(&setup, &ctx)?.changed,
        "Cannot initialize transfer study"
    );
    let mut last_effect = ctx.position;
    let mut evidence = Evidence::default();
    for (index, step) in input.steps.iter().enumerate() {
        // The input cap bounds every position and generation in this exercise.
        ctx.position += 1;
        match step {
            Step::Cover {} => ctx.covered = ctx.position - 1,
            Step::Cancel {} => {
                if !ctx.cancelled {
                    ctx.cancelled = true;
                    last_effect = ctx.position;
                }
            }
            Step::Recover {} if ctx.covered < last_effect => {
                evidence.gaps.insert("recovery-gap".into(), (
                    Grade::Hold,
                    format!("Coverage ends at {} before decision {last_effect}. Quarantine this run.", ctx.covered),
                    index, 1,
                ));
                evidence.skipped = input.steps.len() - index - 1;
                break;
            }
            Step::Recover {} => {
                ledger = replay(&ledger)?;
                ctx.epoch += 1;
                ctx.generation += 1;
                evidence.recovered += 1;
            }
            Step::Submit { command } | Step::LoseAck { command } => {
                let change = ledger.apply(command, &ctx)?;
                if change.changed {
                    last_effect = ctx.position;
                }
                evidence.observe(step, command, change, index)?;
            }
        }
    }
    let book = ledger.book()?;
    let mut result = Study::new(
        "transfer",
        "Can opposite handoffs settle while both worker queues are full?",
        format!(
            "Synthetic ordered trace. {} The two receiving lanes keep their own credits.",
            ledger.status()
        ),
        "Reconcile missing parents and unknown decisions by their original IDs. Cover the winning receipts and settle every open credit before considering publication.",
    );
    let occupied = |n| format!("{n}/{n}");
    result.metric("Ordinary queue A", occupied(book.limits.full[0]));
    result.metric("Ordinary queue B", occupied(book.limits.full[1]));
    result.metric("Unique reservations", book.tickets.len());
    result.metric("Accepted", book.accepted);
    result.metric("Aborted", book.aborted);
    result.metric("Retired source credits", book.accepted + book.aborted);
    result.metric("Source credits open", book.sources());
    result.metric("Arrival reservations open", book.sources());
    result.metric("Child credits open", book.children());
    result.metric("Children finished", book.finished);
    result.metric("Children failed", book.failed);
    result.metric("Lost acknowledgments", evidence.lost);
    result.metric("Unreconciled receipts", evidence.missing.len());
    result.metric("Covered winners returned", evidence.prior);
    result.metric("Covered recoveries", evidence.recovered);
    result.metric("Authority epoch", ctx.epoch);
    result.metric("Cancellation ordered", ctx.cancelled);
    result.metric("Last ordered effect", last_effect);
    result.metric("Covered through", ctx.covered);
    result.metric("Steps quarantined", evidence.skipped);
    for (i, name) in ["A to B", "B to A"].into_iter().enumerate() {
        let limit = u64::from(book.limits.lane[i]);
        result.point(
            format!("{name} peak"),
            u64::from(book.peak[i]),
            limit,
            Grade::Clear,
        );
        let grade = if book.used[i] == 0 {
            Grade::Clear
        } else {
            Grade::Hold
        };
        result.point(
            format!("{name} remaining"),
            u64::from(book.used[i]),
            limit,
            grade,
        );
    }
    result.finding(
        "conservation", Grade::Clear, "Credit identities balance",
        format!(
            "{} source credits = {} accepted + {} aborted + {} reserved. {} acceptances = {} finished + {} failed + {} open. A reservation consumes one independent arrival slot. Acceptance converts it to the child credit in place.",
            book.tickets.len(), book.accepted, book.aborted, book.sources(),
            book.accepted, book.finished, book.failed, book.children()
        ),
        vec!["/steps".into(), "/a_to_b".into(), "/b_to_a".into(), "/workers_a".into(), "/workers_b".into()],
    );
    for (code, (grade, detail, index, count)) in evidence.gaps {
        result.finding(
            format!("step-{code}"),
            grade,
            format!("Transfer decision held or refused ({code})"),
            format!(
                "First at step {}. {detail} Occurrences in this trace = {count}.",
                index + 1
            ),
            vec![format!("/steps/{index}")],
        );
    }
    if book.tickets.is_empty()
        || !ledger.drained()
        || !evidence.missing.is_empty()
        || last_effect > ctx.covered
    {
        result.finding(
            "incomplete", Grade::Hold, "Settlement remains unverified",
            format!(
                "{} unique transfers, {} open source and arrival pairs, {} live child credits, {} missing acknowledgments. Last effect at {last_effect}, covered through {}.",
                book.tickets.len(), book.sources(), book.children(), evidence.missing.len(), ctx.covered
            ),
            vec!["/steps".into()],
        );
    }
    if ledger.failed() {
        result.finding(
            "child-failed", Grade::Block, "A failed child blocks successful completion",
            "Closing its credit preserves the original acceptance. It does not make the child successful.",
            vec!["/steps".into()],
        );
    }
    if result.grade == Grade::Clear {
        result.finding(
            "settled", Grade::Clear, "All modeled transfers settled",
            format!(
                "{} covered winners returned after {} simulated losses and {} covered replays. No outstanding credits. This checks accounting only. Cancellation and publication controls stay independent.",
                evidence.prior, evidence.lost, evidence.recovered
            ),
            vec!["/steps".into()],
        );
    }
    Ok(result)
}
