//! Local S5 commands. Caller-chosen study documents cannot authorize a room action.
use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Subcommand, ValueEnum};
use serde::Serialize;
use std::{
    fmt,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use twin_runtime::scale_io;
use twin_scale::{
    self as scale,
    service::{self, Barrier},
    successor,
};

#[derive(Debug)]
pub(super) struct Rejected;
impl fmt::Display for Rejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Use a bounded ntwin-scale/1 case matching its study profile.")
    }
}
impl std::error::Error for Rejected {}
fn input<T>(value: Result<T>) -> Result<T> {
    value.map_err(|_| anyhow::Error::new(Rejected))
}
fn file(path: &Path) -> Result<Vec<u8>> {
    scale_io::read_input(path)
        .map_err(|_| anyhow::anyhow!("choose a readable local JSON input within 1 MiB"))
}
fn active(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Acquire), "operation stopped");
    Ok(())
}
fn emit<T: Serialize>(item: &T, compact: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    if compact {
        serde_json::to_writer(&mut out, item)?;
    } else {
        serde_json::to_writer_pretty(&mut out, item)?;
    }
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

#[derive(Args)]
pub(super) struct Scale {
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// List all editable offline exercises. This does not access a session.
    List,
    /// Assess a local input or an installed example. Outputs use fresh names only.
    Study(StudyArgs),
    /// Read one view from a checked synthetic successor comparison.
    Query(QueryArgs),
    /// Manage one bounded local rehearsal. No external users or sends.
    Room {
        #[command(subcommand)]
        operation: Room,
    },
    /// Run the compact SQLite receipt drill. Payload and history sizes are modeled.
    Pilot(Pilot),
}
#[derive(Args)]
struct StudyArgs {
    /// Study such as team, capacity, ingest or interactive.
    kind: String,
    #[arg(long, conflicts_with = "input")]
    case: Option<String>,
    #[arg(long)]
    input: Option<PathBuf>,
    /// Write this public example's editable input to a new JSON file.
    #[arg(long,conflicts_with_all=["input","export","verify"])]
    emit: Option<PathBuf>,
    /// Write a deterministic report from an unmasked exercise.
    #[arg(long, conflicts_with = "verify")]
    export: Option<PathBuf>,
    /// Recompute and compare every byte against a saved report.
    #[arg(long)]
    verify: Option<PathBuf>,
}
#[derive(Args)]
struct Selection {
    #[arg(long, default_value = "new")]
    root: String,
    #[arg(long, default_value = "orders")]
    partition: String,
    #[arg(long, default_value = "heavy")]
    focus: String,
    #[arg(long, default_value = "membership")]
    probe: String,
    #[arg(long)]
    after: Option<String>,
}
impl Selection {
    fn request(&self) -> Result<successor::Request> {
        input(successor::request(
            &self.root,
            &self.partition,
            &self.focus,
            &self.probe,
            self.after.as_deref(),
        ))
    }
}
#[derive(Args)]
struct QueryArgs {
    #[arg(long, conflicts_with = "input")]
    case: Option<String>,
    #[arg(long)]
    input: Option<PathBuf>,
    #[command(flatten)]
    selection: Selection,
}
#[derive(Subcommand)]
enum Room {
    /// Create a uniquely named local rehearsal. Use --flow manual for individual requests.
    Create {
        name: String,
        #[arg(long, default_value = "lost-ack")]
        flow: String,
    },
    /// Display the public training timeline and current revision.
    Status { name: String },
    /// Advance one predeclared step only on the stated revision.
    Next {
        name: String,
        #[arg(long)]
        if_revision: String,
        /// Disposable testing only. Report this boundary then wait up to 45 s before returning an error.
        #[arg(long, value_enum)]
        pause_at: Option<Pause>,
    },
    /// Apply a single scoped exercise request to a manual room.
    Submit {
        name: String,
        #[arg(long)]
        if_revision: String,
        #[arg(long)]
        input: PathBuf,
    },
    /// Read an exact stored tutorial revision as its built-in analyst. No time advance.
    Inspect {
        name: String,
        #[arg(long)]
        if_revision: String,
        #[command(flatten)]
        selection: Selection,
    },
    /// Recheck the selected release and synthetic grant on each page.
    Query {
        name: String,
        #[arg(long)]
        access: PathBuf,
        #[command(flatten)]
        selection: Selection,
    },
    /// Reconcile a missing or older catalog with the room's own intact witness.
    Recover {
        name: String,
        #[arg(long, value_enum)]
        pause_at: Option<Pause>,
    },
}
#[derive(ValueEnum, Clone, Copy, Debug, PartialEq)]
enum Pause {
    /// Recovery only. A missing catalog is being built outside the active room.
    Initializing,
    Reserved,
    Committed,
    Witnessed,
}
#[derive(Args)]
struct Pilot {
    name: String,
    /// prepare, arm, inspect, no_authority, wrong_checkpoint, takeover, resolve, finish, publish or verify
    #[arg(value_parser=["prepare","arm","inspect","no_authority","wrong_checkpoint","takeover","resolve","finish","publish","verify"])]
    action: String,
    #[arg(long,default_value="fast",value_parser=["fast","full"])]
    tier: String,
    #[arg(long, default_value_t = 8)]
    batch: u32,
    /// Eight lost acknowledgments and eight further staged slots.
    #[arg(long)]
    active: bool,
}
/// A named test barrier can stop only the process dispatching this local
/// command. Nothing resumes automatically or waits forever for input.
fn pause<T: Serialize>(data: &T, stop: &AtomicBool) -> Result<()> {
    emit(data, true)?;
    for _ in 0..450 {
        active(stop)?;
        std::thread::sleep(Duration::from_millis(100));
    }
    bail!("the disposable rehearsal paused at its requested boundary")
}
fn pause_stage(at: Option<Pause>, b: Barrier, stop: &AtomicBool) -> Result<()> {
    let label = match b {
        Barrier::Initializing => Pause::Initializing,
        Barrier::Reserved => Pause::Reserved,
        Barrier::Committed => Pause::Committed,
        Barrier::Witnessed => Pause::Witnessed,
    };
    if at == Some(label) {
        pause(&serde_json::json!({"barrier":b,"complete":false}), stop)?;
    }
    Ok(())
}
impl Scale {
    pub(super) fn run(self, json: bool, stop: &AtomicBool) -> Result<()> {
        active(stop)?;
        match self.command {
            Command::List => {
                let rows=scale::KINDS.iter().map(|k|serde_json::json!({"kind":k,"title":scale::heading(k),"examples":scale::examples(k)})).collect::<Vec<_>>();
                emit(&rows, json)
            }
            Command::Study(args) => {
                let bytes = match args.input {
                    Some(p) => file(&p)?,
                    None => {
                        let slug = args
                            .case
                            .as_deref()
                            .or_else(|| scale::examples(&args.kind).first().map(|pair| pair.0))
                            .ok_or(Rejected)?;
                        input(scale::example(&args.kind, slug))?
                    }
                };
                let review = input(scale::review(&bytes))?;
                if review.study.kind != args.kind {
                    return Err(Rejected.into());
                }
                let body = scale::report_bytes(&review)?;
                active(stop)?;
                // --emit is restricted by clap to the built-in public exercise.
                if let Some(p) = args.emit {
                    scale_io::write_new(&p, &bytes).map_err(|_| {
                        anyhow::anyhow!("input was not confirmed at a new local JSON destination")
                    })?;
                }
                if args.export.is_some() || args.verify.is_some() {
                    ensure!(!review.withheld(), "report withheld by this case");
                }
                if let Some(p) = args.export {
                    scale_io::write_new(&p, &body).map_err(|_| {
                        anyhow::anyhow!(
                            "report export not confirmed; use a fresh JSON name outside saved cases"
                        )
                    })?;
                }
                if let Some(p) = args.verify {
                    scale_io::verify(&p, &body).map_err(|_| {
                        anyhow::anyhow!("report unavailable or different from the current result")
                    })?;
                }
                if json {
                    io::stdout().lock().write_all(&body)?;
                } else {
                    let r = &review.study;
                    println!("{}  |  {}\n{}\n", r.grade.label(), r.title, r.summary);
                    for m in &r.metrics {
                        println!("{:<34}  {}", m.label, m.value)
                    }
                    for f in &r.findings {
                        println!(
                            "\n{}  {}  [{}]\n{}",
                            f.grade.label(),
                            f.title,
                            f.id,
                            f.detail
                        )
                    }
                    println!("\nNext  {}\n{}", r.next, review.scope);
                }
                Ok(())
            }
            Command::Query(args) => {
                let study = if let Some(p) = args.input {
                    input(scale::successor_input(&file(&p)?))?
                } else {
                    input(successor::example(args.case.as_deref().unwrap_or("clean")))?
                };
                let page = successor::query(&study, &args.selection.request()?).map_err(|_| {
                    anyhow::anyhow!("the selected revision or continuation is unavailable")
                })?;
                active(stop)?;
                emit(&page, json)
            }
            Command::Room { operation } => match operation {
                Room::Create { name, flow } => emit(
                    &service::create(&name, &flow)
                        .context("choose a fresh session name and a registered procedure")?,
                    json,
                ),
                Room::Status { name } => emit(
                    &service::open(&name)
                        .context("session unavailable; check the name and recovery evidence")?,
                    json,
                ),
                Room::Next {
                    name,
                    if_revision,
                    pause_at,
                } => {
                    ensure!(
                        pause_at != Some(Pause::Initializing),
                        "initialization applies only to a missing catalog during recovery"
                    );
                    emit(
                        &service::step_with(&name, &if_revision, |b| {
                            pause_stage(pause_at, b, stop)
                        })?,
                        json,
                    )
                }
                Room::Submit {
                    name,
                    if_revision,
                    input: p,
                } => {
                    let request = input(scale::team_request(&file(&p)?))?;
                    active(stop)?;
                    emit(&service::submit(&name, &if_revision, request)?, json)
                }
                Room::Inspect {
                    name,
                    if_revision,
                    selection,
                } => {
                    let p = service::inspect_at(&name, &if_revision, &selection.request()?)
                        .map_err(|_| anyhow::anyhow!("view withheld"))?;
                    active(stop)?;
                    emit(&p, json)
                }
                Room::Query {
                    name,
                    access,
                    selection,
                } => {
                    let request = input(scale::team_request(&file(&access)?))?;
                    let p = service::page(&name, &request, &selection.request()?)
                        .map_err(|_| anyhow::anyhow!("view withheld"))?;
                    emit(&p, json)
                }
                Room::Recover { name, pause_at } => emit(
                    &service::recover_with(&name, |b| pause_stage(pause_at, b, stop))?,
                    json,
                ),
            },
            Command::Pilot(opt) => {
                let result = service::drill(
                    &opt.name,
                    &opt.tier,
                    opt.batch,
                    opt.active,
                    &opt.action,
                    |report| pause(report, stop),
                )?;
                emit(&result, json)
            }
        }
    }
}
