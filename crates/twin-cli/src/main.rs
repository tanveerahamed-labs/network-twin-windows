//! Desktop and command line share Draft, Inspection and the exact same reader.
#![forbid(unsafe_code)]
mod audit;
mod explain;
mod extend;
mod review;
mod scale;
mod tools;
use anyhow::{Context, Result, ensure};
use clap::{Args, Parser, Subcommand, ValueEnum};
use std::path::PathBuf;
use twin_core::{reason::Mode, wire::Form, *};
use twin_runtime::{Draft, decode, exchange, input, store::Catalog};

#[derive(Parser)]
#[command(
    name = "twin",
    version,
    about = "Local Network Twin | S1 Evidence, S2 Explain, S3 Compare, S4 Extend and S5 Scale",
    after_help = "Examples: twin demo --case 1  |  twin inspect examples/orders --training  |  twin demo --limited --json"
)]
struct Options {
    #[arg(
        long,
        global = true,
        help = "Write a single structured result to stdout"
    )]
    json: bool,
    #[command(subcommand)]
    command: Action,
}
#[derive(Args)]
struct Save {
    #[arg(
        long,
        value_name = "CATALOG.sqlite3",
        help = "Explicitly admit this snapshot to a local training catalog"
    )]
    save: Option<PathBuf>,
    #[arg(
        long,
        value_name = "NEW_DIR",
        help = "Write unsigned exercise vectors to a new folder"
    )]
    export: Option<PathBuf>,
    #[arg(long, value_enum, default_value = "derived")]
    form: Shape,
}
#[derive(Clone, Copy, ValueEnum)]
enum Shape {
    Derived,
    Original,
    Intake,
}
impl From<Shape> for Form {
    fn from(v: Shape) -> Self {
        match v {
            Shape::Derived => Self::Derived,
            Shape::Original => Self::Original,
            Shape::Intake => Self::Intake,
        }
    }
}
#[derive(Subcommand)]
enum Action {
    /// Review synthetic recovery events, team publication and scaled workloads.
    Scale(Box<scale::Scale>),
    /// Review synthetic evidence and replay a saved local S4 study.
    Extend(Box<extend::Extend>),
    /// Inspect saved selections, schedules, asset sheets, time windows, trust and path evidence locally.
    Tools(Box<tools::Tools>),
    /// Run or reopen an offline S2 explanation.
    Explain(explain::Explain),
    /// Compare, save and reconcile an offline S3 investigation.
    Review(Box<review::Compare>),
    /// Verify or display the ordered history of a saved service review.
    Lineage(audit::Lineage),
    /// Inspect one scoped installation attempt from saved synthetic measurements.
    Attempt(audit::Attempt),
    /// Compare the selection behind two authorized saved ledger projections.
    CompareScope(audit::CompareScope),
    /// Compare selected eligible investigation requests to a fixed step count.
    StepFit(audit::StepFit),
    /// Inspect one unbound synthetic .txt, .cfg or .log as inert UTF-8.
    Text {
        path: PathBuf,
        #[arg(long)]
        reopen: bool,
        #[arg(long)]
        archive: Option<PathBuf>,
        #[arg(long, help = "Optional one-based original line to show")]
        line: Option<u32>,
    },
    /// Rebuild a synthetic transfer using separately supplied detached approvals.
    Handoff {
        folder: PathBuf,
        #[arg(long)]
        case: u16,
        #[arg(long, value_enum)]
        form: Shape,
        #[arg(long)]
        approval: PathBuf,
        #[arg(long)]
        authority: PathBuf,
        #[arg(long)]
        profile: PathBuf,
        #[arg(long)]
        to: PathBuf,
        #[arg(long, default_value_t = 4)]
        workers: usize,
    },
    /// Evaluate a pinned training folder with a durable ordered work record.
    Run {
        folder: PathBuf,
        #[arg(long)]
        journal: PathBuf,
        #[arg(long)]
        resume: Option<PathBuf>,
        #[arg(long, default_value_t = 1)]
        case: u16,
        #[arg(long, default_value_t = 1)]
        workers: usize,
        #[arg(long, default_value_t = 100012)]
        budget: u64,
    },
    /// Recompute a signed synthetic T1 exercise with separate role and audience approvals.
    Verify {
        bundle: PathBuf,
        #[arg(
            long,
            help = "Separate directory with source.json, grant.json and detached signatures"
        )]
        authority: PathBuf,
        #[arg(
            long,
            help = "Private local directory for the training clock and withdrawal journal"
        )]
        profile: PathBuf,
        #[arg(long, value_enum)]
        form: Shape,
        #[arg(
            long,
            help = "Require Reader2 scope. Failure does not disclose protected details"
        )]
        limited: bool,
        #[arg(long, default_value_t = 100012)]
        budget: u64,
        #[arg(long)]
        journal: Option<PathBuf>,
        #[arg(long, requires = "journal")]
        resume: Option<PathBuf>,
        #[arg(long, default_value_t = 1)]
        workers: usize,
    },
    /// Open a built-in synthetic case. X01 full, X10 limited.
    Demo {
        #[arg(long, default_value_t = 1)]
        case: u16,
        #[arg(long, help = "Select the two-role Reader2 practice case")]
        limited: bool,
        #[arg(long, default_value_t = 100012)]
        budget: u64,
        #[command(flatten)]
        out: Save,
    },
    /// Decode a flat folder and show physical row accounting without publishing.
    Preview { folder: PathBuf },
    /// Inspect i1 and o1 at 09:00 UTC. Saves a private technical receipt.
    Conversation {
        folder: PathBuf,
        #[arg(long, help = "Check each selected role against public exercise X01")]
        training: bool,
        #[arg(
            long,
            conflicts_with = "training",
            help = "Exclude roles lacking a public exercise match"
        )]
        matched_only: bool,
        #[arg(long, default_value_t = 100003)]
        budget: u64,
    },
    /// Inspect ordinary CSVs. The default reports file statements only.
    Inspect {
        folder: PathBuf,
        #[arg(
            long,
            help = "Check each exact source against the public exercise card"
        )]
        training: bool,
        #[arg(long, help = "Use the limited exercise after confirming i1 and l1")]
        limited: bool,
        #[arg(long,value_name="NUMBER",conflicts_with_all=["training","limited","matched_only"],help="Apply a specific public exercise card only when the complete selected folder is byte-identical")]
        exercise_card: Option<u16>,
        #[arg(long,conflicts_with_all=["training","limited"],help="Exclude any role that lacks a byte match to the installed teaching card")]
        matched_only: bool,
        #[arg(long, default_value_t = 100012)]
        budget: u64,
        #[command(flatten)]
        out: Save,
    },
    /// Show immutable revisions and the active revision for a local catalog.
    History {
        catalog: PathBuf,
        #[arg(long)]
        limited: bool,
    },
    /// Recompute a saved revision from the pinned bytes, checking its receipt.
    Reopen {
        catalog: PathBuf,
        #[arg(long)]
        revision: Option<i64>,
        #[arg(long, help = "Also show this revision's local selection and notes")]
        selection: bool,
        #[arg(long)]
        limited: bool,
        #[command(flatten)]
        out: Save,
    },
    /// Compare exact unsigned public exercise bytes to a fresh computation.
    Compare {
        folder: PathBuf,
        #[arg(long)]
        case: u16,
        #[arg(long, value_enum, default_value = "derived")]
        form: Shape,
    },
}
fn audience(limited: bool) -> Audience {
    if limited {
        Audience::Limited
    } else {
        Audience::Full
    }
}
fn json(value: &impl serde::Serialize) -> Result<()> {
    serde_json::to_writer(std::io::stdout().lock(), value)?;
    println!();
    Ok(())
}
fn ledger(d: &Inputs) {
    println!("\nSOURCE   RECEIVED   REJECTED   DUPLICATE   ADMITTED   DISTINCT   BYTES");
    for (r, s) in d {
        if let Some(why) = &s.unbound {
            println!("  {r} UNBOUND: {why}")
        }
        let c = &s.counts;
        println!(
            "{:<7}  {:>8}   {:>8}   {:>9}   {:>8}   {:>8}   {:>5}",
            r.id(),
            c.received,
            c.rejected,
            c.duplicates,
            c.admitted,
            c.distinct,
            s.bytes
        );
        for problem in &s.diagnostics {
            println!(
                "  {r}-{}  {} (key {})",
                problem.ordinal, problem.reason, problem.key
            )
        }
    }
}
fn run(options: Options) -> Result<()> {
    let cancel = twin_runtime::cli_cancel()?;
    let (draft, saving) = match options.command {
        Action::Scale(args) => return args.run(options.json, cancel),
        Action::Extend(args) => return args.execute(options.json, cancel),
        Action::Tools(args) => return args.run(cancel),
        Action::Explain(args) => return explain::execute(args, options.json, cancel),
        Action::Review(args) => return review::execute(*args, options.json, cancel),
        Action::Lineage(args) => return args.run(cancel),
        Action::Attempt(args) => return args.run(cancel),
        Action::CompareScope(args) => return args.run(cancel),
        Action::StepFit(args) => return args.run(cancel),
        Action::Handoff {
            folder,
            case,
            form,
            approval,
            authority,
            profile,
            to,
            workers,
        } => {
            input::disjoint(&folder, &to)?;
            input::disjoint(&folder, &profile.join("training-clock.sqlite3"))?;
            let who = audience(case == 10);
            let files = input::stage_scope(&folder, who)?;
            ensure!(files == exercise::example(case)?, "exercise input differs");
            let draft = Draft::read(files, Mode::Card(case), who, CUTOFF, u64::MAX, cancel)?;
            let request = twin_runtime::replay::Request {
                bundle: &approval,
                authority: &authority,
                profile: &profile,
                scope: who,
                form: form.into(),
                workers,
            };
            let manifest = exchange::handoff(&draft, request, &to, cancel)?;
            if options.json {
                json(
                    &serde_json::json!({"training_only":true,"manifest_sha256":manifest,"receiver_matched":true,"units":draft.view().units}),
                )?
            } else {
                println!("Signed training packet rebuilt and verified · {manifest}")
            }
            return Ok(());
        }
        Action::Run {
            folder,
            journal,
            resume,
            case,
            workers,
            budget,
        } => {
            let request = twin_runtime::runs::Run {
                input: &folder,
                journal: &journal,
                resume: resume.as_deref(),
                case,
                workers,
                budget,
            };
            let outcome = twin_runtime::runs::run(request, cancel)?;
            if options.json {
                json(&outcome)?
            } else {
                println!(
                    "{:?} · {} of {} units. {} workers started, {} participated, peak active {}.",
                    outcome.step.status,
                    outcome.step.prefix,
                    outcome.step.total,
                    outcome.step.workers_started,
                    outcome.step.workers_participating,
                    outcome.step.peak_active
                );
                if let Some(view) = &outcome.answer {
                    println!("{}", view.presentation())
                }
            }
            ensure!(
                outcome.step.status == twin_runtime::ordered::Status::Complete,
                "partial attempt preserved. Restart with --resume and a new --journal file"
            );
            return Ok(());
        }
        Action::Verify {
            bundle,
            authority,
            profile,
            form,
            limited,
            workers,
            budget,
            journal,
            resume,
        } => {
            let request = twin_runtime::replay::Request {
                bundle: &bundle,
                authority: &authority,
                profile: &profile,
                scope: audience(limited),
                form: form.into(),
                workers,
            };
            let review = twin_runtime::replay::verify_with(
                request,
                cancel,
                twin_runtime::replay::Limits {
                    budget,
                    journal: journal.as_deref(),
                    resume: resume.as_deref(),
                },
            )?;
            let report = review.disclose()?;
            if options.json {
                json(&report)?;
            } else {
                println!(
                    "Synthetic T1 · {} · {} · {}",
                    report.audience, report.purpose, report.original_classification
                );
                println!("Transfer {}", report.manifest_sha256);
                println!("{}", report.view.presentation());
                println!(
                    "{} worker(s) started, {} participated. {} charged.",
                    report.work.workers_started,
                    report.work.workers_participating,
                    report.work.prefix
                );
                if report.result_matched == Some(true) {
                    println!("The signed result agrees with the recomputed roles.")
                } else {
                    println!("Answer-free intake. The answer was computed locally.")
                }
            }
            return Ok(());
        }
        Action::Demo {
            case,
            limited,
            budget,
            out,
        } => {
            ensure!(
                !limited || matches!(case, 1 | 10),
                "choose X01 or X10 for the limited exercise"
            );
            let n = if limited { 10 } else { case };
            let d = Draft::read(
                exercise::example(n)?,
                Mode::Card(n),
                audience(n == 10),
                CUTOFF,
                budget,
                cancel,
            )?;
            (d, Some(out))
        }
        Action::Text {
            path,
            reopen,
            archive,
            line,
        } => {
            use twin_runtime::text_capture;
            let capture = if reopen {
                text_capture::reopen(&path, cancel)?
            } else {
                text_capture::preview(&path, cancel)?
            };
            let info = capture.receipt();
            let text = line
                .map(|id| capture.line(id).context("line outside this capture"))
                .transpose()?;
            if let Some(to) = archive {
                text_capture::archive(&capture, &to)?;
            }
            if options.json {
                json(
                    &serde_json::json!({"tier":"unbound","claims":[],"receipt":info,"line":line,"text":text}),
                )?
            } else {
                println!(
                    "Unbound text · {} bytes · {} lines · SHA-256 {}",
                    info.bytes,
                    info.lines.len(),
                    info.sha256
                );
                println!("No network facts assigned.");
                if let (Some(n), Some(body)) = (line, text) {
                    let span = &info.lines[n as usize - 1];
                    println!("{n} [{}, {}) {body}", span.start, span.end);
                }
            }
            return Ok(());
        }
        Action::Preview { folder } => {
            let files = input::stage(&folder)?;
            let preview = decode(&files, cancel)?;
            if options.json {
                json(&preview)?
            } else {
                println!("PREVIEW | Data statements only. No case was saved.");
                ledger(&preview)
            }
            return Ok(());
        }
        Action::Conversation {
            folder,
            training,
            matched_only,
            budget,
        } => {
            let files = input::stage_conversation(&folder)?;
            let mode = if training {
                Mode::Card(1)
            } else if matched_only {
                Mode::MatchedOnly
            } else {
                Mode::Files
            };
            let review = twin_runtime::conversation(&files, mode, budget, cancel)?;
            if options.json {
                json(&review)?
            } else {
                let f = &review.answer;
                println!(
                    "Q2 | {} | 09:00 UTC | cutoff {} UTC | local only",
                    DATE,
                    clock(review.cutoff)
                );
                println!(
                    "{} {} {}",
                    f.state.label(),
                    f.values.join(", "),
                    if f.file_only { "(file only)" } else { "" }
                );
                println!(
                    "{}\nWitnesses [{}]. {} units.",
                    f.explanation,
                    f.witnesses.join(", "),
                    review.units
                );
                ledger(&review.sources);
                for (r, why) in &review.omissions {
                    println!("  {r} omitted: {why}")
                }
                for diag in &review.join_diagnostics {
                    println!(
                        "  o1-{} {} at join key {}",
                        diag.ordinal, diag.reason, diag.key
                    )
                }
            }
            return Ok(());
        }
        Action::Inspect {
            folder,
            training,
            limited,
            matched_only,
            exercise_card,
            budget,
            out,
        } => {
            ensure!(
                !limited || training,
                "limited projection requires the training example"
            );
            for dest in out.save.iter().chain(out.export.iter()) {
                input::disjoint(&folder, dest)?;
            }
            let who = audience(limited);
            let f = input::stage_scope(&folder, who)?;
            let mode = if let Some(n) = exercise_card {
                ensure!(
                    n != 10 && exercise::example(n)? == f,
                    "exercise card does not match this complete folder. Use --limited for Reader2"
                );
                Mode::Card(n)
            } else if limited {
                Mode::Card(10)
            } else if training {
                Mode::Card(1)
            } else if matched_only {
                Mode::MatchedOnly
            } else {
                Mode::Files
            };
            (
                Draft::read(f, mode, who, CUTOFF, budget, cancel)?,
                Some(out),
            )
        }
        Action::History { catalog, limited } => {
            let entries = Catalog::open(&catalog, audience(limited), false)?.entries()?;
            if options.json {
                json(&entries)?
            } else {
                for e in entries {
                    println!(
                        "{} {:>4}  {}  {} inputs  {}",
                        if e.current { "*" } else { " " },
                        e.id,
                        e.created,
                        e.files,
                        e.identity
                    )
                }
            }
            return Ok(());
        }
        Action::Reopen {
            catalog,
            revision,
            selection,
            limited,
            out,
        } => {
            let cat = Catalog::open(&catalog, audience(limited), false)?;
            let (id, d) = cat.reopen(revision, cancel)?;
            eprintln!("Recomputed revision {id}");
            if selection {
                ensure!(
                    out.save.is_none() && out.export.is_none(),
                    "selection is a local read operation"
                );
                let saved = cat.bookmark(id, &d)?;
                let previous = cat.selection_history(id, &d)?;
                if options.json {
                    json(
                        &serde_json::json!({"view":d.view(),"selection":saved,"previous_selections":previous}),
                    )?
                } else {
                    println!(
                        "{}\nLocal selection\n{}",
                        d.view().presentation(),
                        serde_json::to_string_pretty(
                            &serde_json::json!({"selection":saved,"previous_selections":previous})
                        )?
                    )
                }
                return Ok(());
            }
            drop(cat);
            (d, Some(out))
        }
        Action::Compare { folder, case, form } => {
            let d = exchange::compare_example(&folder, case, form.into(), cancel)?;
            if !matches!(form, Shape::Original) {
                eprintln!(
                    "The installed example supplies the CSV rows, original byte offsets and classifications. This is an exact comparison only."
                );
            }
            eprintln!(
                "Matches recomputed public training vectors. Unsigned. No recipient authorization."
            );
            if options.json {
                let mut report = serde_json::to_value(d.view())?;
                report["comparison"] = serde_json::json!({
                 "form":match form {Shape::Derived=>"derived",Shape::Original=>"original",Shape::Intake=>"intake"},
                 "signed":false,"recipient_authorized":false,"public_example_only":true,
                 "csv_rows_and_offsets":if matches!(form,Shape::Original){"supplied_original_objects"}else{"installed_example"},
                 "classification":if matches!(form,Shape::Original){"recomputed_from_original"}else{"original_classification_unverified"}
                });
                return json(&report);
            }
            (d, None)
        }
    };
    if let Some(save) = saving {
        ensure!(
            save.save.is_none() || save.export.is_none(),
            "choose one effect per operation"
        );
        if let Some(db) = save.save {
            ensure!(draft.can_save(), "unbound preview cannot be saved");
            let mut catalog = Catalog::open(&db, draft.view().scope, true)?;
            let receipt = catalog
                .save(&draft, cancel)
                .context("save did not complete")?;
            eprintln!(
                "{} revision {}  {}",
                if receipt.repeated {
                    "Existing"
                } else {
                    "Saved"
                },
                receipt.id,
                receipt.identity
            );
            match catalog.checkpoint() {
                Ok(Some((log, remaining))) => {
                    eprintln!("Catalog WAL · {log} frames, {remaining} pending")
                }
                Ok(None) => {}
                Err(e) => eprintln!("Revision saved. Checkpoint status unavailable · {e}"),
            }
        }
        if let Some(path) = save.export {
            let manifest = exchange::export(&draft, save.form.into(), &path)?;
            eprintln!("Unsigned training manifest {manifest}");
        }
    }
    if options.json {
        json(draft.view())?
    } else {
        println!("{}", draft.view().presentation());
        ledger(&draft.view().sources);
        for (role, why) in &draft.view().omissions {
            println!("  {role} omitted: {why}")
        }
        for d in &draft.view().join_diagnostics {
            println!("  o1-{} {} at join key {}", d.ordinal, d.reason, d.key)
        }
    }
    Ok(())
}
fn main() -> std::process::ExitCode {
    match run(Options::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) if err.is::<scale::Rejected>() => {
            eprintln!("S5 input rejected: {err}");
            std::process::ExitCode::from(3)
        }
        Err(err) if err.is::<twin_extend::Rejected>() => {
            eprintln!("S4 input rejected: {err}");
            std::process::ExitCode::from(3)
        }
        Err(err) => {
            eprintln!("Inspection held: {err:#}");
            std::process::ExitCode::FAILURE
        }
    }
}
