//! Local S3 questions, immutable reviews and scoped report verification.
use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde::Serialize;
use std::{path::PathBuf, sync::atomic::AtomicBool};
use twin_compare::{
    case::{Analysis, Direction, Document, Focus, Output, Study},
    guide,
    handoff::{Audience, Delivery},
    waves,
};
use twin_runtime::compare::{self, Review};

#[derive(Args)]
pub struct Compare {
    /// A study, reopen, reinterpret, preview, handover, receive, verify, workbook, measure or replay.
    study: Option<String>,
    /// List studies or the public examples for the selected study.
    #[arg(long)]
    list: bool,
    /// Select one illustrative case.
    #[arg(long, conflicts_with = "input")]
    case: Option<String>,
    /// Open a local synthetic question, measured records, sheet or successor.
    #[arg(long)]
    input: Option<PathBuf>,
    /// Write a fresh question, measurements, report workbook or selector.
    #[arg(long)]
    emit: Option<PathBuf>,
    /// Save a new local investigation or report directory.
    #[arg(long)]
    save: Option<PathBuf>,
    /// Reopen and recompute a saved investigation.
    #[arg(long)]
    review: Option<PathBuf>,
    /// Require a particular report scope when verifying a handover.
    #[arg(long,value_parser=["operator","limited"],requires="handover")]
    expect_scope: Option<String>,
    /// A separately delivered report-only folder.
    #[arg(long)]
    handover: Option<PathBuf>,
    /// Compare against an independently retained handover reference.
    #[arg(long)]
    receipt: Option<String>,
    #[arg(long)]
    audience: Option<String>,
    /// Local display text for receive, omitted in JSON. Only --audience identifies the recipient.
    #[arg(long, requires = "audience", conflicts_with = "save")]
    display_name: Option<String>,
    #[arg(long)]
    version: Option<u64>,
    /// Current synthetic grant clock. Independent of historical query clocks.
    #[arg(long, default_value_t = 100)]
    at: u64,
    /// Request only the permitted projection.
    #[arg(long)]
    limited: bool,
    /// Set map focus by exact stable finding ID.
    #[arg(long)]
    focus: Option<String>,
    /// Select a socket or the exact element of the saved investigation.
    #[arg(long)]
    element: Option<String>,
    /// Physical grid tab to display and retain with the selected socket.
    #[arg(long, value_parser = ["before","after","reversed"])]
    phase: Option<String>,
    /// Save the reverse direction as the operator's focus.
    #[arg(long)]
    reverse: bool,
    /// Page a typed query or the current set of findings.
    #[arg(long)]
    page: bool,
    /// Earlier cursor saved by --next-cursor.
    #[arg(long, requires = "page")]
    cursor: Option<PathBuf>,
    #[arg(long, requires = "page")]
    next_cursor: Option<PathBuf>,
    /// Compute reference keys only. Does not supply assent.
    #[arg(long)]
    bindings: bool,
}
#[derive(Serialize)]
struct ResultView<'a> {
    #[serde(flatten)]
    output: &'a Output,
    focus: &'a Focus,
    investigation: &'a guide::Report,
    #[serde(skip_serializing_if = "Option::is_none")]
    interpreted_from: Option<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    check_diagnostics: Vec<waves::CheckDiagnostic<'a>>,
}
#[derive(Serialize)]
struct MeasuredView<'a> {
    #[serde(flatten)]
    measured: &'a compare::Measured,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    check_diagnostics: Vec<waves::CheckDiagnostic<'a>>,
}
fn print_report(r: &Review, json: bool) -> Result<()> {
    if json {
        return super::json(&ResultView {
            output: &r.output,
            focus: &r.focus,
            investigation: &r.guidance,
            interpreted_from: r.interpreted_from(),
            check_diagnostics: match &r.output.analysis {
                Analysis::Waves(w) => w.check_diagnostics(),
                _ => vec![],
            },
        });
    }
    println!("Network Twin · S3 Compare · synthetic local evidence");
    println!(
        "{}   {}   {} findings",
        r.output.claim_title(),
        r.output.decision.label(),
        r.output.findings.len()
    );
    println!("Review {}", r.output.revision);
    if let Some(origin) = r.interpreted_from() {
        println!("New interpretation of {origin}. Previous approvals were evaluated again.");
    }
    if let Some(grid) = r.grid_phase() {
        println!(
            "Grid {grid:?}   {}",
            if r.focus.phase.is_none() {
                "(this earlier review did not store a phase)"
            } else {
                ""
            }
        );
    }
    for x in r.output.findings.iter().take(36) {
        println!(
            "{} {}   {} · {}   {}",
            if x.id == r.focus.finding { "*" } else { " " },
            x.verdict.label(),
            x.id,
            x.subject,
            x.reason
        );
    }
    if let Analysis::Change(c) = &r.output.analysis {
        for f in &r.output.findings {
            for observation in r.dependency_readings(&f.id) {
                println!(
                    "Evidence {} · {} / {} · observed tick {} · known tick {} · review through tick {}",
                    observation.evidence,
                    observation.dependency,
                    observation.revision,
                    observation.at,
                    observation.known,
                    c.reviewed_at
                );
            }
        }
    }
    if r.output.findings.len() > 36 {
        println!("Use --json for all findings or --page for the typed table.")
    }
    if let Some(task) = &r.guidance.next {
        println!("Next check   {} · {}", task.subject, task.operation);
    }
    println!("No external action or approval to execute.");
    Ok(())
}
fn report_only(v: Delivery) -> Result<()> {
    v.check()?;
    super::json(&v)
}
fn execute_inner(a: &Compare, json: bool, stop: &AtomicBool) -> Result<()> {
    let name = a.study.as_deref().unwrap_or("");
    ensure!(
        a.expect_scope.is_none() || name == "verify",
        "--expect-scope requires verify"
    );
    let scope = if a.limited {
        Audience::Limited
    } else {
        Audience::Operator
    };
    let editing = a.focus.is_some() || a.element.is_some() || a.reverse || a.phase.is_some();
    let reading = a.receipt.is_some() || a.audience.is_some() || a.version.is_some();
    let needs_source = matches!(
        name,
        "reopen"
            | "reinterpret"
            | "preview"
            | "handover"
            | "verify"
            | "workbook"
            | "measure"
            | "replay"
    );
    ensure!(
        needs_source == a.review.is_some(),
        "supply --review for a saved operation only"
    );
    ensure!(
        !reading || name == "receive",
        "receipt arguments require receive"
    );
    ensure!(
        a.handover.is_some() == matches!(name, "receive" | "verify"),
        "select the received folder only for verify or receive"
    );
    if a.list {
        ensure!(
            !needs_source
                && !editing
                && !a.page
                && !a.limited
                && !a.bindings
                && a.input.is_none()
                && a.save.is_none()
                && a.emit.is_none()
                && a.case.is_none()
                && a.handover.is_none(),
            "list does not open a review"
        );
        let names = if name.is_empty() {
            Study::ALL.into_iter().map(Study::name).collect::<Vec<_>>()
        } else {
            Study::parse(name)?.cases().to_vec()
        };
        if json {
            super::json(&names)?
        } else {
            println!("{}", names.join("\n"))
        }
        return Ok(());
    }
    if name == "receive" {
        ensure!(
            !a.bindings
                && !a.page
                && !a.limited
                && !editing
                && a.input.is_none()
                && a.emit.is_none()
                && a.case.is_none(),
            "receive expects a folder and its retained reference"
        );
        let folder = a.handover.as_deref().context("handover folder needed")?;
        let expected = a
            .receipt
            .as_deref()
            .context("retain the original --receipt")?;
        let audience = a.audience.as_deref().context("supply --audience")?;
        let version = a.version.context("supply --version")?;
        if let Some(display) = &a.display_name {
            ensure!(
                !display.trim().is_empty()
                    && display.len() <= 96
                    && !display.chars().any(char::is_control),
                "invalid local label"
            );
        }
        if let Some(to) = &a.save {
            return super::json(&compare::forward_delivery(
                folder, to, expected, audience, version, a.at, stop,
            )?);
        }
        let delivery = compare::read_delivery(folder, expected, audience, version, a.at, stop)?;
        if !json && let Some(display) = &a.display_name {
            println!("Local display name  {display}");
        }
        return report_only(delivery);
    }
    if let Some(folder) = &a.review {
        ensure!(
            !editing && !a.bindings && !a.page,
            "saved selection is pinned"
        );
        ensure!(
            name == "measure" || a.case.is_none(),
            "only measure can emit a new observation exercise"
        );
        ensure!(
            matches!(name, "measure" | "workbook" | "replay") || a.input.is_none(),
            "unexpected second document"
        );
        ensure!(
            matches!(name, "measure" | "workbook") || a.emit.is_none(),
            "unexpected output"
        );
        ensure!(
            matches!(name, "handover" | "reinterpret") || a.save.is_none(),
            "select handover to save a report"
        );
        ensure!(
            !a.limited || matches!(name, "preview" | "handover" | "workbook"),
            "no limited operation"
        );
        if name == "reinterpret" {
            let current = Review::reinterpret(folder, a.at, stop)?;
            if let Some(to) = &a.save {
                current.save(to, stop)?;
            }
            return print_report(&current, json);
        }
        let r = Review::reopen(folder, a.at, stop)?;
        return match name {
            "reopen" => print_report(&r, json),
            "preview" => report_only(r.preview(scope)?),
            "handover" => super::json(&r.handover(
                a.save.as_deref().context("new report folder required")?,
                scope,
                stop,
            )?),
            "verify" => {
                let expected = a.expect_scope.as_deref().map(|s| {
                    if s == "operator" {
                        Audience::Operator
                    } else {
                        Audience::Limited
                    }
                });
                super::json(&r.reconcile_as(
                    a.handover.as_deref().context("report needed")?,
                    expected,
                    stop,
                )?)
            }
            "workbook" => match (&a.emit, &a.input) {
                (Some(path), None) => super::json(&r.export_book(path, scope, stop)?),
                (None, Some(path)) => super::json(&r.check_book(path, scope, stop)?),
                _ => bail!("select --emit or --input for the xlsx report"),
            },
            "measure" => match (&a.emit, &a.input) {
                (Some(path), None) => {
                    r.receipt_form(a.case.as_deref().unwrap_or("baseline"), path, stop)
                }
                (None, Some(path)) => {
                    let measured = r.measure(path, stop)?;
                    super::json(&MeasuredView {
                        measured: &measured,
                        check_diagnostics: measured.review.check_diagnostics(),
                    })
                }
                _ => bail!("select a synthetic receipt example or supplied observations"),
            },
            "replay" => super::json(&r.successor(
                a.input.as_deref().context("provide the successor guide")?,
                stop,
            )?),
            _ => bail!("unrecognized review operation"),
        };
    }
    let study = Study::parse(name)?;
    let example = a.case.as_deref().unwrap_or(study.cases()[0]);
    if let Some(p) = &a.emit {
        ensure!(
            a.save.is_none()
                && !a.bindings
                && !editing
                && !a.limited
                && a.input.is_none()
                && !a.page,
            "emit writes a single example only"
        );
        return compare::emit_json(p, &Document::example(study, example)?);
    }
    if a.bindings {
        ensure!(
            !editing && a.save.is_none() && !a.page && !a.limited,
            "reference lookup is separate from evaluation"
        );
        let q = compare::question(study, example, a.input.as_deref(), stop)?;
        q.access.authorize(a.at, false)?;
        return super::json(&Review::bindings(&q)?);
    }
    if a.limited {
        ensure!(
            !editing && !a.page && a.save.is_none(),
            "only the authorized projection is available"
        );
        let q = compare::question(study, example, a.input.as_deref(), stop)?;
        q.access.authorize(a.at, true)?;
        let output = Output::evaluate(&q, stop)?;
        let focus = output.focus(&q, None, Direction::Forward)?;
        return report_only(Delivery::construct(&q, &output, &focus, scope, a.at)?);
    }
    let mut r = match &a.input {
        Some(p) => Review::load(p, a.at, stop)?,
        None => Review::example(study, example, a.at, stop)?,
    };
    ensure!(r.document.study() == study, "wrong study for this question");
    if a.page {
        ensure!(
            a.save.is_none() && !editing,
            "pagination does not publish a complete review"
        );
        let page = r.page(a.cursor.as_deref(), stop)?;
        if let Some(p) = &a.next_cursor {
            compare::emit_json(
                p,
                page.next.as_ref().context("final page has no successor")?,
            )?;
        }
        return super::json(&page);
    }
    if editing {
        r.select(
            a.focus.as_deref(),
            if a.reverse {
                Direction::Reverse
            } else {
                Direction::Forward
            },
        )?
    }
    if let Some(element) = &a.element {
        r.select_element(element)?;
    }
    if let Some(phase) = &a.phase {
        use twin_compare::physical::Phase;
        r.select_phase(match phase.as_str() {
            "before" => Phase::Before,
            "after" => Phase::After,
            "reversed" => Phase::Reversed,
            _ => bail!("unrecognized physical phase"),
        })?;
    }
    if let Some(to) = &a.save {
        r.save(to, stop)?;
    }
    print_report(&r, json)
}
pub fn execute(a: Compare, json: bool, stop: &AtomicBool) -> Result<()> {
    let limited = a.limited || matches!(a.study.as_deref(), Some("receive" | "verify"));
    let out = execute_inner(&a, json, stop);
    if limited {
        out.map_err(|_| {
            anyhow::anyhow!("recipient operation unavailable under this scope or reference")
        })
    } else {
        out
    }
}
