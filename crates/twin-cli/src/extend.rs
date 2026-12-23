//! S4 local synthetic studies, replayed through the pinned reader.
use anyhow::{Context, Result, ensure};
use clap::{ArgGroup, Args};
use serde::Serialize;
use std::{path::PathBuf, sync::atomic::AtomicBool};
use twin_extend::{Decision, KINDS, examples, heading};
use twin_runtime::extend::Review;

#[derive(Args)]
#[command(group(ArgGroup::new("origin").args(["case","input","review"])))]
#[command(group(ArgGroup::new("edit").args(["minimize","withdraw","withdraw_w","payload"])))]
#[command(group(ArgGroup::new("destination").args(["save","emit","export","verify","check_case"])))]
pub struct Extend {
    /// One offline study. Run --list to see every study and example.
    study: Option<String>,
    /// List available offline studies and examples.
    #[arg(long,conflicts_with_all=["origin","edit","destination","workers"])]
    list: bool,
    /// Select a public example by its exact slug.
    #[arg(long)]
    case: Option<String>,
    /// Review a private synthetic JSON file.
    #[arg(long)]
    input: Option<PathBuf>,
    /// Verify all saved files by recomputing the answer with the installed reader.
    #[arg(long)]
    review: Option<PathBuf>,
    /// Check an external text or JSONL file against the original training declarations.
    #[arg(long)]
    payload: Option<PathBuf>,
    /// Reduce a saved replay to the smallest set found by stable greedy deletion.
    #[arg(long)]
    minimize: bool,
    /// Withdraw candidate H and equivalent outcome evidence in a replay.
    #[arg(long)]
    withdraw: bool,
    /// Suppress W candidate H evidence while retaining observations from other realms.
    #[arg(long)]
    withdraw_w: bool,
    /// Recompute and compare an existing study including its detached parent reference.
    #[arg(long)]
    check_case: Option<PathBuf>,
    /// Save raw input, report and binding to a fresh folder.
    #[arg(long)]
    save: Option<PathBuf>,
    /// Write a new editable input JSON file.
    #[arg(long)]
    emit: Option<PathBuf>,
    /// Write a new report JSON file.
    #[arg(long)]
    export: Option<PathBuf>,
    /// Compare an exported report byte for byte with this re-evaluation.
    #[arg(long)]
    verify: Option<PathBuf>,
    /// Source-range verification workers. The answer excludes scheduling details.
    #[arg(long,value_parser=["1","4","16"])]
    workers: Option<String>,
}

#[derive(Serialize)]
struct Catalog<'a> {
    kind: &'a str,
    title: &'a str,
    examples: &'a [(&'a str, &'a str)],
}
fn label(d: Decision) -> &'static str {
    match d {
        Decision::Clear => "Clear",
        Decision::Hold => "Hold",
        Decision::Block => "Block",
    }
}
impl Extend {
    pub(super) fn execute(self, json: bool, stop: &AtomicBool) -> Result<()> {
        if let Some(key) = self.study.as_deref() {
            ensure!(
                KINDS.contains(&key),
                "unknown study. Use twin extend --list"
            );
        }
        if self.list {
            let entries: Vec<_> = KINDS
                .iter()
                .filter(|k| self.study.as_deref().is_none_or(|selected| **k == selected))
                .map(|k| Catalog {
                    kind: k,
                    title: heading(k),
                    examples: examples(k),
                })
                .collect();
            if json {
                println!("{}", serde_json::to_string(&entries)?)
            } else {
                println!("Offline synthetic studies");
                for entry in entries {
                    println!("\n{} · {}", entry.kind, entry.title);
                    for (key, title) in entry.examples {
                        println!("  {key:24} {title}");
                    }
                }
            }
            return Ok(());
        }
        let mut item = if let Some(folder) = self.review {
            Review::reopen(&folder, stop)?
        } else if let Some(file) = self.input {
            Review::open(&file, stop)?
        } else {
            let key = self
                .study
                .as_deref()
                .context("select a study, --input, --review or --list")?;
            let slug = self
                .case
                .as_deref()
                .unwrap_or(examples(key).first().context("study has no examples")?.0);
            Review::example(key, slug, stop)?
        };
        if let Some(want) = self.study {
            ensure!(
                want == item.report().kind,
                "selected study differs from the file"
            );
        }
        if let Some(p) = self.payload {
            item = item.replace_payload(&p, stop)?;
        }
        if self.minimize || self.withdraw {
            item = item.reduce(self.withdraw, stop)?;
        }
        if self.withdraw_w {
            item = item.withdraw_realm(stop)?;
        }
        let threads = self.workers.as_deref().unwrap_or("1").parse::<usize>()?;
        item.verify_sources(threads, stop)?;
        if let Some(dest) = self.save {
            item.save(&dest, stop)?;
        }
        if let Some(dest) = self.emit {
            item.write_input(&dest, stop)?;
        }
        if let Some(dest) = self.export {
            item.export(&dest, stop)?;
        }
        if let Some(reference) = self.check_case {
            item.check_case(&reference, stop)?;
        }
        if let Some(reference) = self.verify {
            item.verify_report(&reference, stop)?;
        }
        let r = item.report();
        let a = &r.assessment;
        if json {
            println!("{}", serde_json::to_string(r)?);
        } else {
            println!(
                "{} · {}\n{}\n{}\n",
                heading(&r.kind),
                label(a.decision),
                a.title,
                a.summary
            );
            for m in &a.metrics {
                println!("{}  {}", m.label, m.value);
            }
            for note in &a.findings {
                println!(
                    "\n{} · {} · {}\n{}",
                    label(note.decision),
                    note.id,
                    note.title,
                    note.detail
                );
                for w in &note.witnesses {
                    if let Ok(i) = r.anchors.binary_search_by(|z| z.pointer.cmp(w)) {
                        let field = &r.anchors[i];
                        println!("  {} · bytes [{}, {})", w, field.start, field.end);
                    }
                }
            }
            println!(
                "\n{}\n{}\nSource SHA-256  {}\nReview SHA-256  {}",
                a.next, r.scope, r.source, r.digest
            );
        }
        Ok(())
    }
}
