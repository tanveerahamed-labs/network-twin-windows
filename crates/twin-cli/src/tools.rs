//! Reproducible local tools. Output is structured even without --json.
use super::json;
use anyhow::{Context, Result, ensure};
use clap::{Args, Subcommand};
use serde::Serialize;
use std::{
    io::{self, BufRead, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use twin_compare::{change, rollout, workspace::Study};
use twin_core::{Audience, wire::Form};
use twin_runtime::{
    compare::{
        self,
        tools::{self, Session},
    },
    recipient_trust as trust, replay,
};

#[derive(Args)]
pub struct Tools {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List local studies and the named synthetic examples.
    List,
    /// Evaluate a built-in case or a typed question from a file.
    Run {
        /// rollout, schedule, forwarding, validity or assets.
        study: String,
        #[arg(long, conflicts_with = "input")]
        case: Option<String>,
        #[arg(long, conflicts_with = "case")]
        input: Option<PathBuf>,
        /// Separate Assets worksheet. Mandatory for an assets input.
        #[arg(long)]
        workbook: Option<PathBuf>,
        #[command(flatten)]
        view: ViewOptions,
    },
    /// Verify history, replay one revision and optionally restore its intent on new inventory.
    Open {
        book: PathBuf,
        #[arg(long)]
        version: Option<usize>,
        /// Carry saved selection into this replacement inventory. Preserve the original.
        #[arg(long)]
        replace: Option<PathBuf>,
        #[command(flatten)]
        view: ViewOptions,
    },
    /// Compare selected identities, evidence and approval scope in two verified revisions.
    Compare {
        #[arg(long)]
        left: PathBuf,
        #[arg(long)]
        right: PathBuf,
        #[arg(long)]
        left_version: Option<usize>,
        #[arg(long)]
        right_version: Option<usize>,
    },
    /// Run an inclusive interface-count query in the existing S3 query evaluator.
    Count {
        #[arg(long)]
        lower: u64,
        #[command(flatten)]
        choices: Demo,
    },
    /// Prepare a synthetic change with explicit site coverage.
    Coverage {
        /// empty, known, known-reordered or different
        #[arg(long)]
        case: String,
        #[command(flatten)]
        choices: Demo,
    },
    /// Distinguish a missing legacy declaration from an explicit empty set.
    CompareCoverage {
        #[arg(long)]
        left: PathBuf,
        #[arg(long)]
        right: PathBuf,
        #[arg(long, default_value_t = 100)]
        at: u64,
    },
    /// Assess local recognition separately from signature verification on a limited training handover.
    Trust {
        /// Existing C-drive folder for local training clock and journal.
        #[arg(long)]
        profile: PathBuf,
        #[arg(long, requires = "authority")]
        bundle: Option<PathBuf>,
        #[arg(long, requires = "bundle")]
        authority: Option<PathBuf>,
        /// Exactly one allowed training package signer. Defaults to a comparison of the bundled pin and no pin.
        #[arg(long, conflicts_with = "none")]
        recognize: Option<String>,
        /// Empty recipient recognition policy for this call only.
        #[arg(long)]
        none: bool,
    },
}

#[derive(Args)]
struct Demo {
    /// New S3 review folder.
    #[arg(long)]
    save: Option<PathBuf>,
    /// Write a reusable, synthetic input document.
    #[arg(long)]
    emit: Option<PathBuf>,
    #[arg(long, default_value_t = 100)]
    at: u64,
}

#[derive(Args)]
struct ViewOptions {
    /// New history folder. Existing folders are never overwritten.
    #[arg(long, conflicts_with = "append")]
    save: Option<PathBuf>,
    /// Append one immutable generation to this existing history.
    #[arg(long, requires = "expect")]
    append: Option<PathBuf>,
    /// Exact predecessor seal from tools open.
    #[arg(long, requires = "append")]
    expect: Option<String>,
    /// Cooperate with a supervisor. Report publication boundaries on stderr and wait for 'continue' after each.
    #[arg(long)]
    confirm_stages: bool,
    /// Write a fresh file containing the complete displayed result.
    #[arg(long)]
    export: Option<PathBuf>,
    /// Write the input JSON as a fresh file.
    #[arg(long)]
    emit: Option<PathBuf>,
    #[arg(long)]
    emit_workbook: Option<PathBuf>,
    /// Windows uses installed rules or the system zone. Linux supports only UTC (also the default).
    #[arg(long)]
    zone: Option<String>,
    /// Explicitly include the whole current inventory on each restore.
    #[arg(long,conflicts_with_all=["none","select"])]
    all: bool,
    /// Explicitly select nothing.
    #[arg(long, conflicts_with = "select")]
    none: bool,
    /// Select one current item as PHASE/ITEM. Repeat to select several.
    #[arg(long)]
    select: Vec<String>,
}
fn boundary(event: tools::Checkpoint) -> Result<()> {
    let mut out = io::stderr().lock();
    writeln!(out, "{}", serde_json::json!({"checkpoint":event}))?;
    out.flush()?;
    let mut line = String::new();
    let rd = io::stdin().lock();
    let mut limited = std::io::Read::take(rd, 32);
    limited.read_line(&mut line)?;
    ensure!(
        matches!(line.as_str(), "continue\n" | "continue\r\n"),
        "stopped by publication supervisor"
    );
    Ok(())
}
impl ViewOptions {
    fn show(self, mut review: Session, stop: &AtomicBool) -> Result<()> {
        ensure!(
            !self.confirm_stages || self.save.is_some() || self.append.is_some(),
            "confirmation requires an explicit save"
        );
        ensure!(
            self.emit_workbook.is_none() || review.study() == Study::Assets,
            "workbook output requires the assets study"
        );
        if self.all {
            review = review.select(rollout::Selection::All, stop)?;
        }
        if self.none {
            review = review.select(rollout::Selection::None, stop)?;
        }
        if !self.select.is_empty() {
            review = review.select_items(&self.select, stop)?;
        }
        let zone = self.zone.as_deref();
        review.view(zone)?;
        let pending = [
            self.export.as_deref(),
            self.emit.as_deref(),
            self.emit_workbook.as_deref(),
        ];
        let mut names = std::collections::BTreeSet::new();
        if let Some(path) = self.save.as_deref() {
            names.insert(twin_runtime::input::planned_output_key(path)?);
        }
        for (index, destination) in pending.iter().enumerate() {
            let Some(file) = destination else { continue };
            review.guard_destination(file)?;
            ensure!(!file.try_exists()?, "output already exists");
            let ext = if index == 2 { "xlsx" } else { "json" };
            ensure!(
                file.extension().is_some_and(|x| x == ext),
                "unexpected output file extension"
            );
            ensure!(
                names.insert(twin_runtime::input::planned_output_key(file)?),
                "each output must have a distinct destination"
            );
        }
        if let Some(path) = self.save.as_deref().or(self.append.as_deref()) {
            review = tools::publish(&review, path, self.expect.as_deref(), stop, |event| {
                if self.confirm_stages {
                    boundary(event)
                } else {
                    Ok(())
                }
            })?;
        }
        let write_outputs = || -> Result<()> {
            if let Some(output) = self.export {
                review.export(&output, zone)?;
            }
            if let Some(output) = self.emit {
                review.emit(&output)?;
            }
            if let Some(output) = self.emit_workbook {
                review.emit_workbook(&output)?;
            }
            json(&review.view(zone)?)
        };
        let written = write_outputs();
        if (self.save.is_some() || self.append.is_some())
            && let Some(r) = review.stored()
        {
            written.with_context(||format!("Published revision {} ({}). Additional output failed. Reopen the saved revision before retrying.",r.position.number,r.position.seal))
        } else {
            written
        }
    }
}
fn standard(r: compare::Review, choices: &Demo, stop: &AtomicBool) -> Result<()> {
    if let Some(file) = &choices.emit {
        compare::guard_output(file)?;
        let key = twin_runtime::input::planned_output_key(file)?;
        ensure!(
            file.extension().is_some_and(|s| s == "json") && !file.try_exists()?,
            "a fresh .json output is required"
        );
        if let Some(history) = &choices.save {
            ensure!(
                key != twin_runtime::input::planned_output_key(history)?,
                "each output must have a distinct destination"
            );
        }
    }
    if let Some(path) = &choices.save {
        r.save(path, stop)?;
    }
    if let Some(path) = &choices.emit {
        if let Some(source) = &choices.save {
            twin_runtime::input::disjoint(source, path)?;
        }
        compare::emit_json(path, r.document.as_ref())?;
    }
    json(r.output.as_ref())
}
fn trust_request<'a>(
    bundle: &'a Path,
    authority: &'a Path,
    profile: &'a Path,
) -> replay::Request<'a> {
    replay::Request {
        bundle,
        authority,
        profile,
        scope: Audience::Limited,
        form: Form::Derived,
        workers: 1,
    }
}
#[derive(Serialize)]
struct Listing {
    study: &'static str,
    title: &'static str,
    examples: &'static [&'static str],
}
impl Tools {
    pub fn run(self, stop: &AtomicBool) -> Result<()> {
        match self.command {
            Command::List => {
                let list = Study::ALL.map(|s| Listing {
                    study: s.name(),
                    title: s.title(),
                    examples: s.cases(),
                });
                json(
                    &serde_json::json!({"studies":list,"coverage":change::coverage::EXAMPLES,"count":[2,10],"trust":"x10-limited","external_actions":false}),
                )
            }
            Command::Run {
                study,
                case,
                input,
                workbook,
                view,
            } => {
                let s = Study::parse(&study)?;
                let r = if let Some(path) = input {
                    Session::load(&path, workbook.as_deref(), stop)?
                } else {
                    ensure!(
                        workbook.is_none(),
                        "supply a workbook with its explicit inventory input"
                    );
                    Session::example(s, case.as_deref().unwrap_or(s.cases()[0]), stop)?
                };
                ensure!(r.study() == s, "study differs from input");
                view.show(r, stop)
            }
            Command::Open {
                book,
                version,
                replace,
                view,
            } => {
                let mut r = tools::reopen(&book, version, stop)?;
                if let Some(path) = replace {
                    let new = Session::load(&path, None, stop)?;
                    r = r.replace_inventory(&new, stop)?;
                }
                view.show(r, stop)
            }
            Command::Compare {
                left,
                right,
                left_version,
                right_version,
            } => {
                let a = tools::reopen(&left, left_version, stop)?;
                let b = tools::reopen(&right, right_version, stop)?;
                json(&tools::compare(&a, &b)?)
            }
            Command::Count { lower, choices } => standard(
                tools::count_example(lower, choices.at, stop)?,
                &choices,
                stop,
            ),
            Command::Coverage { case, choices } => standard(
                tools::coverage_example(&case, choices.at, stop)?,
                &choices,
                stop,
            ),
            Command::CompareCoverage { left, right, at } => {
                let a = compare::Review::reopen(&left, at, stop)?;
                let b = compare::Review::reopen(&right, at, stop)?;
                json(&tools::compare_coverage(&a, &b)?)
            }
            Command::Trust {
                profile,
                bundle,
                authority,
                recognize,
                none,
            } => {
                let exe = std::env::current_exe()?;
                let sample = exe
                    .parent()
                    .context("missing example root")?
                    .join("examples/t1/x10-limited");
                let bundle = bundle.unwrap_or_else(|| sample.join("bundle"));
                let authority = authority.unwrap_or_else(|| sample.join("authority"));
                let request = trust_request(&bundle, &authority, &profile);
                if let Some(key) = recognize {
                    json(&trust::assess(
                        request,
                        &trust::RecipientPolicy::recognize_sha256(&key)?,
                        stop,
                    )?)
                } else if none {
                    json(&trust::assess(
                        request,
                        &trust::RecipientPolicy::none(),
                        stop,
                    )?)
                } else {
                    json(&trust::compare(request, stop)?)
                }
            }
        }
    }
}
