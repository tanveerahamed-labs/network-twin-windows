//! Fixed logical order, independent of the physical worker profile.
//! Only two primitive slots can be active at once. The coordinator
//! retains results in input order and discards speculation past a stop.
use crate::Verdict;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::sync_channel,
};

#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub workers: usize,
    pub budget: usize,
    pub interrupt_after: Option<usize>,
    pub delay_first: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            workers: 1,
            budget: 4096,
            interrupt_after: None,
            delay_first: false,
        }
    }
}
impl Options {
    pub fn validate(self) -> Result<()> {
        ensure!(
            matches!(self.workers, 1 | 4 | 16),
            "select a worker count of 1, 4 or 16"
        );
        ensure!(
            self.budget <= 4096 && self.interrupt_after.is_none_or(|n| n <= 4096),
            "work budget out of range"
        );
        Ok(())
    }
}

pub fn map<T: Send>(
    n: usize,
    opts: Options,
    cancel: &AtomicBool,
    f: impl Fn(usize) -> T + Sync,
) -> Result<Vec<T>> {
    opts.validate()?;
    ensure!(n <= 256, "too many independent evaluations");
    let cap = opts
        .budget
        .min(opts.interrupt_after.unwrap_or(usize::MAX))
        .min(n);
    if cap == 0 {
        return Ok(vec![]);
    }
    let mut output = Vec::<T>::with_capacity(cap);
    let mut slots: Vec<Option<T>> = (0..n).map(|_| None).collect();
    std::thread::scope(|scope| -> Result<()> {
        let (tx, rx) = sync_channel::<(usize, T)>(2);
        let mut pool = vec![];
        for id in 0..opts.workers {
            let (issue, input) = sync_channel::<usize>(1);
            let tx = tx.clone();
            let f = &f;
            std::thread::Builder::new()
                .name(format!("explain-{id}"))
                .spawn_scoped(scope, move || {
                    while let Ok(index) = input.recv() {
                        if tx.send((index, f(index))).is_err() {
                            break;
                        }
                    }
                })?;
            pool.push(issue);
        }
        drop(tx);
        let mut i = 0;
        while i < cap {
            if cancel.load(Ordering::Acquire) {
                break;
            }
            let count = if opts.workers > 1 && i + 1 < n { 2 } else { 1 };
            let submit = |index: usize| {
                pool[index % opts.workers]
                    .send(index)
                    .context("worker unavailable")
            };
            let mut receive = || -> Result<()> {
                let (at, v) = rx.recv().context("worker stopped")?;
                ensure!(
                    at >= i && at < i + count && slots[at].replace(v).is_none(),
                    "unexpected worker result"
                );
                Ok(())
            };
            if opts.delay_first && i == 0 && count == 2 {
                // Withhold the first job until the other has actually finished.
                submit(1)?;
                receive()?;
                submit(0)?;
                receive()?;
            } else {
                for index in i..i + count {
                    submit(index)?;
                }
                for _ in 0..count {
                    receive()?;
                }
            }
            for item in slots.iter_mut().skip(i).take(count) {
                if output.len() == cap || cancel.load(Ordering::Acquire) {
                    break;
                }
                output.push(item.take().context("canonical result missing")?);
            }
            i += count;
        }
        Ok(())
    })?;
    Ok(output)
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Branch {
    pub id: String,
    pub priority: u8,
    pub demand: u32,
    pub supply: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub branches: Vec<Branch>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Report {
    pub decision: Verdict,
    pub witness: Option<String>,
    pub prefix: Vec<String>,
    pub remaining: Vec<String>,
    pub complete: bool,
    pub units: usize,
}
pub fn example(name: &str) -> Result<Input> {
    ensure!(
        matches!(name, "good-first" | "bad-first"),
        "unknown order exercise"
    );
    let reverse = name == "bad-first";
    Ok(Input {
        branches: vec![
            Branch {
                id: "A".into(),
                priority: u8::from(reverse),
                demand: 60,
                supply: 100,
            },
            Branch {
                id: "B".into(),
                priority: u8::from(!reverse),
                demand: 120,
                supply: 100,
            },
        ],
    })
}
pub fn evaluate(data: &Input, opt: Options, stop: &AtomicBool) -> Result<Report> {
    let mut v = data.branches.clone();
    v.sort_by_key(|b| b.priority);
    let mut ids = std::collections::BTreeSet::new();
    ensure!(
        (1..=64).contains(&v.len())
            && v.iter()
                .all(|b| crate::valid_id(&b.id) && ids.insert(&b.id))
            && v.windows(2).all(|p| p[0].priority != p[1].priority),
        "missing or repeated branch identity or order"
    );
    let answers = map(v.len(), opt, stop, |i| v[i].demand <= v[i].supply)?;
    let witness = answers.iter().position(|x| !*x).map(|i| v[i].id.clone());
    let complete = v.len() == answers.len();
    let decision = if witness.is_some() {
        Verdict::Block
    } else if complete {
        Verdict::Clear
    } else {
        Verdict::Hold
    };
    let names = |items: &[Branch]| items.iter().map(|x| x.id.clone()).collect::<Vec<_>>();
    Ok(Report {
        decision,
        witness,
        prefix: names(&v[..answers.len()]),
        remaining: names(&v[answers.len()..]),
        complete,
        units: answers.len(),
    })
}
