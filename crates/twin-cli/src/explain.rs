//! CLI adapter. Simulation input and independent observations are separate.
use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use twin_explain::{
    assessment,
    case::{self, Answer, Document, Settings, Study},
    flow::Subject,
    schedule::Options,
};
use twin_runtime::explain::{self, Review};
#[derive(Args)]
pub struct Explain {
    /// flow, direct, compare, restore, history, service, capacity, cohort, incident, worlds, order, reopen or assess
    study: String,
    #[arg(
        long,
        conflicts_with = "input",
        help = "Built-in input name (use --list to see choices)"
    )]
    case: Option<String>,
    #[arg(long, help = "One local synthetic JSON document")]
    input: Option<PathBuf>,
    #[arg(long, help = "Write only the built-in input to a new JSON file")]
    emit: Option<PathBuf>,
    #[arg(long, help = "Publish a verified local review to a new directory")]
    save: Option<PathBuf>,
    #[arg(long, help = "Saved review directory for reopen or assess")]
    forecast: Option<PathBuf>,
    #[arg(long, help = "Export only the narrow permitted synthetic view")]
    restricted: bool,
    #[arg(long, help = "Single flow obligation: a, b, guest or x")]
    only: Option<String>,
    #[arg(long, default_value_t = 1)]
    workers: usize,
    #[arg(long, default_value_t = 4096)]
    budget: usize,
    #[arg(long)]
    interrupt_after: Option<usize>,
    #[arg(long)]
    delay_first: bool,
    #[arg(long)]
    list: bool,
    #[arg(
        long,
        help = "Emit a stage-by-stage observation form for a frozen flow or direct review"
    )]
    detailed: bool,
    #[arg(
        long,
        conflicts_with = "detailed",
        help = "Emit the synthetic linked observation exercise after saving the narrow flow"
    )]
    linked_example: bool,
    #[arg(long,conflicts_with_all=["detailed","linked_example"],help="Emit the narrow sample with independent cross-issuer identity evidence")]
    dual_issuer_example: bool,
    #[arg(long,conflicts_with_all=["detailed","linked_example","dual_issuer_example"],help="Emit a narrow sample with declared payload identities")]
    payload_example: bool,
}
fn display(a: &Answer) {
    match a {
        Answer::Cohort(r) => {
            println!(
                "All permitted placements {}   Every branch {}   Selected delivery {}   G and X {}",
                r.current.label(),
                r.prescribed.label(),
                r.delivery.label(),
                r.controls.label()
            );
            for row in &r.rows {
                println!(
                    "  {} · world {} · row {}   paths {}   capacity {:?}   joint {}",
                    row.implementation,
                    row.flow_world + 1,
                    row.vector + 1,
                    row.network.label(),
                    row.selection.capacity,
                    row.result.label()
                );
                for m in &row.members {
                    println!(
                        "    {}  {}  {}",
                        m.request_id,
                        m.member.as_deref().unwrap_or("Unassigned"),
                        m.verdict.label()
                    );
                }
            }
            for limit in &r.limitations {
                println!("  {limit}");
            }
        }
        Answer::Direct(r) => {
            println!(
                "Session {} / {}   {}   packet {}   control {:?}",
                r.session,
                r.generation,
                r.decision.label(),
                r.packet.label(),
                r.control
            );
            if let Some(exchange) = r.exchange {
                println!(
                    "Handshake {:?}   Exchange {}",
                    r.establishment,
                    exchange.label()
                );
            }
            for leg in [&r.forward, &r.reverse].into_iter().chain(&r.sequence) {
                println!(
                    "  {:?} · {:?} · {} · {}   traversal {}   identity {}",
                    leg.direction,
                    leg.phase,
                    leg.required,
                    leg.header.describe(),
                    leg.traversal.label(),
                    leg.identity.label()
                );
            }
            for n in &r.next_steps {
                println!("  {n}");
            }
        }
        Answer::Worlds(r) => {
            println!(
                "{:?} · {} · consistent assignments {} · projections {}",
                r.mode,
                r.label(),
                r.coverage.consistent_assignments,
                r.worlds.len()
            );
            println!("{}", r.reason);
            if let Some(p) = &r.possibility {
                println!(
                    "Some state {:?}   Each state {:?}   No clearance requested",
                    p.some_world, p.each_world
                );
            }
            for row in &r.policy {
                println!(
                    "  Evidence {:?}   compatible states {:?}   action {:?}",
                    row.history, row.worlds, row.chosen
                );
            }
            for x in &r.reads {
                println!("  {x}");
            }
        }
        Answer::Restore(r) => {
            println!(
                "Configuration {}   Property equivalence {}   Network {}   Actual recovery {}",
                r.configuration_restored.label(),
                r.predicate_equivalence.label(),
                r.technical.label(),
                r.service_recovery.label()
            );
            println!("{}", r.reason);
            for root in &r.lineage {
                println!("  {}   {}", root.id, root.configuration);
            }
        }
        Answer::Flow(r) => {
            println!(
                "Fresh TCP · W · {} UTC · {} · {} completions",
                twin_core::clock(r.at),
                r.decision.label(),
                r.worlds.len()
            );
            for o in &r.subjects {
                println!("  {:20} {}", r.caption(o.subject), o.verdict.label());
                if let Some(e) = o.enforcement {
                    println!(
                        "    Packet {}   required rule {}",
                        o.packet.label(),
                        e.label()
                    );
                }
            }
            println!("{}", r.reason);
            for (j, w) in r.worlds.iter().enumerate().take(8) {
                println!(
                    "  Alternative {} · {} · {:?}",
                    j + 1,
                    w.result.label(),
                    w.choices
                );
                for t in &w.traces {
                    println!(
                        "    {} · {} · {} · {}",
                        t.subject.name(),
                        t.result.label(),
                        t.terminal,
                        t.reason
                    )
                }
            }
        }
        Answer::Incident(i) => {
            println!(
                "Network {}   Service {}   Recovery {}   Acceptance {}",
                i.network_contract.label(),
                i.service.label(),
                i.recovery.label(),
                i.owner_acceptance.label()
            );
            println!("Forecast {}", i.forecast_commitment);
            println!(
                "T  eligible {:?}, attributed {:?}",
                i.history.t.candidates, i.history.t.handler
            );
            println!(
                "R  handler {:?}, DB receipt {:?}, return discard {:?}, effect {:?}, cause {:?}",
                i.history.r.handler,
                i.history.r.database_receipt.state,
                i.history.r.drop.state,
                i.history.r.commit.state,
                i.history.r.cause
            );
            for next in &i.history.next_steps {
                println!("  {next}")
            }
        }
        Answer::Capacity(i) => {
            if let Some(v) = &i.review {
                println!(
                    "{} reports   {} distinct requests   {} joint selections",
                    v.coverage.source_count,
                    v.coverage.distinct_demands,
                    v.coverage.selection_count
                );
                if let Some(p) = &v.possibility {
                    println!(
                        "Placement search {:?}   witness {:?}   no technical clearance",
                        p.status, p.witness
                    );
                } else {
                    println!("Current {}", i.current.label());
                    if !v.guarantee.is_empty() {
                        println!("Guarantee {}", i.robust.label());
                    }
                }
                println!("{}", v.quantification);
                for w in &v.worlds {
                    println!(
                        "  {}   {}   {:?}",
                        w.implementation, v.supply[w.evidence].snapshot.generation, w.feasibility
                    );
                    for s in &w.selections {
                        println!(
                            "    {:?}   delivery {:?}   capacity {:?}",
                            s.positions, s.delivery, s.capacity
                        );
                        for l in &s.loads {
                            println!(
                                "      {}   peak {}   available {:?}",
                                l.physical_id, l.peak, l.usable
                            );
                        }
                    }
                }
                return;
            }
            println!(
                "Current {}   Possible allocation {}   Robust {}",
                i.current.label(),
                i.existence.label(),
                i.robust.label()
            );
            for w in &i.worlds {
                for a in &w.assignments {
                    println!(
                        "  {:?}   A {}  B {}   shared {:?}   {}",
                        a.pair,
                        a.peak_a,
                        a.peak_b,
                        a.shared_peak,
                        a.result.label()
                    );
                }
            }
        }
        Answer::History(h) => {
            if h.r.applicable() {
                println!(
                    "History · knowledge at {} UTC · service {}",
                    twin_core::clock(h.cutoff),
                    h.service.label()
                );
            } else {
                println!("Standalone dispatch identity · day second {}", h.cutoff);
            }
            println!(
                "T · candidates {:?} · actual {:?}",
                h.t.candidates, h.t.handler
            );
            if h.r.applicable() {
                println!(
                    "R · handler {:?} · DB receipt {:?} · discard {:?} · delivery {:?} · timeout {:?} · commit {:?} · cause {:?}",
                    h.r.handler,
                    h.r.database_receipt.state,
                    h.r.drop.state,
                    h.r.delivery.state,
                    h.r.timeout.state,
                    h.r.commit.state,
                    h.r.cause
                );
            }
            if let Some(q) = &h.t.selection {
                let finding = &q.current;
                println!(
                    "  Dispatch {:?} · precision {} ns · scoped time {:?}",
                    finding.actual.dispatch, q.precision_ns, finding.feasible
                );
                println!(
                    "  Possible {:?}   necessary {:?}   owner {:?}",
                    finding.eligible.possible, finding.eligible.necessary, finding.actual.handler
                );
            }
            for next in &h.next_steps {
                println!("  {next}")
            }
        }
        Answer::Service(s) => {
            println!(
                "{} requests · {} backend connections",
                s.requests.len(),
                s.backend_connections.len()
            );
            for w in &s.dispatch_windows {
                let q = &w.selection.current;
                println!(
                    "  {} · dispatch {:?} · {:?} · possible {:?} · necessary {:?}",
                    w.key.attempt,
                    w.status,
                    q.actual.time,
                    q.eligible.possible,
                    q.eligible.necessary
                );
            }
            for req in &s.requests {
                println!(
                    "  {} · {} attempts · {} distinct commits · exactly once {} · fulfillment {}",
                    req.id,
                    req.attempts.len(),
                    req.distinct_commits.len(),
                    req.exactly_once.verdict.label(),
                    req.fulfillment.verdict.label()
                );
                println!(
                    "    Matching commit {}   By deadline {}   Full effect {}",
                    req.matching_effect.verdict.label(),
                    req.matching_by_deadline.verdict.label(),
                    req.effect.verdict.label()
                );
                println!(
                    "    Payload identity {}   Effect with payload {}",
                    req.payload_identity.verdict.label(),
                    req.payload_bound_effect.label()
                );
                for step in &req.attempts {
                    println!(
                        "     {}  {:?} · {}",
                        step.id, step.member, step.dispatch.reason
                    );
                }
            }
        }
        Answer::Order(o) => println!(
            "{} · {:?} · witness {:?} · remaining {:?}",
            o.decision.label(),
            o.prefix,
            o.witness,
            o.remaining
        ),
        Answer::Compare(c) => {
            println!(
                "Mandatory {} · warehouse {} · isolation {} · same outcomes {}",
                c.mandatory.label(),
                c.warehouse.label(),
                c.isolation.label(),
                c.predicate_equivalence.label()
            );
            for change in &c.changes {
                println!(
                    "  {} · {} to {} · first difference {:?}",
                    change.subject.name(),
                    change.before.label(),
                    change.after.label(),
                    change.first_control
                );
            }
        }
    }
}
pub fn execute(args: Explain, json: bool, cancel: &AtomicBool) -> Result<()> {
    ensure!(
        !(args.linked_example || args.dual_issuer_example || args.payload_example)
            || (args.study == "assess" && args.emit.is_some()),
        "operation examples require assess --emit"
    );
    ensure!(
        !args.detailed || (args.study == "assess" && args.emit.is_some()),
        "--detailed requires assess --emit"
    );
    let options = Options {
        workers: args.workers,
        budget: args.budget,
        interrupt_after: args.interrupt_after,
        delay_first: args.delay_first,
    };
    options.validate()?;
    let only = match args.only.as_deref() {
        Some("a") => Some(Subject::A),
        Some("b") => Some(Subject::B),
        Some("guest") => Some(Subject::Guest),
        Some("x") => Some(Subject::X),
        None => None,
        _ => bail!("unknown subject"),
    };
    if args.study == "reopen" || args.study == "assess" {
        ensure!(
            args.case.is_none()
                && !args.restricted
                && args.save.is_none()
                && only.is_none()
                && !args.list
                && args.interrupt_after.is_none()
                && args.budget == 4096
                && !args.delay_first,
            "select an existing complete review"
        );
        let path = args
            .forecast
            .as_ref()
            .context("--forecast must select a saved review")?;
        let frozen = Review::reopen(path, args.workers, cancel)?;
        if args.study == "reopen" {
            ensure!(
                args.input.is_none() && args.emit.is_none(),
                "reopen uses the saved inputs"
            );
            if json {
                super::json(&*frozen.output)?
            } else {
                display(&frozen.output.analysis)
            }
        } else if let Some(dest) = &args.emit {
            ensure!(
                args.input.is_none(),
                "template creation accepts no observations"
            );
            twin_runtime::input::disjoint(path, dest)?;
            let template = if args.payload_example {
                assessment::payload_example(&frozen.output)?
            } else if args.dual_issuer_example {
                assessment::dual_issuer_example(&frozen.output)?
            } else if args.linked_example {
                assessment::linked_example(&frozen.output)?
            } else if args.detailed {
                assessment::scoped_blank(&frozen.output)?
            } else {
                assessment::blank(&frozen.output)?
            };
            explain::write_json(dest, &template)?;
        } else {
            let record = frozen.assess(
                args.input
                    .as_deref()
                    .context("--input must select independent observations")?,
                cancel,
            )?;
            if json {
                super::json(&record)?
            } else {
                println!("Agreement {}. {}", record.agreement.label(), record.limit);
                if let Some(t) = record.linkage {
                    println!(
                        "Linked attempt {}   Delivery {}   Effect requirement {}   Exactly once {}   Joint {}",
                        t.binding.key.attempt,
                        t.delivery.label(),
                        t.effect.label(),
                        t.exactly_once.label(),
                        t.joined.label()
                    );
                    println!(
                        "Local handler {}   Cross-study link {}   Matching commit {}   By deadline {}",
                        t.local_resolution.label(),
                        t.selection.label(),
                        t.matching_effect.label(),
                        t.matching_by_deadline.label()
                    );
                    println!(
                        "Payload identity {}   Joint result with payload {}",
                        t.payload_identity.verdict.label(),
                        t.payload_bound_effect.label()
                    );
                    println!("{}", t.limit);
                }
            }
        }
        return Ok(());
    }
    let study = Study::from_name(&args.study)?;
    ensure!(
        args.forecast.is_none(),
        "forecast is for assess or reopen only"
    );
    if args.list {
        ensure!(
            args.emit.is_none()
                && args.save.is_none()
                && !args.restricted
                && args.input.is_none()
                && args.case.is_none()
                && only.is_none()
                && args.budget == 4096
                && !args.delay_first
                && args.interrupt_after.is_none(),
            "only list the public cases"
        );
        if json {
            super::json(&study.cases())?
        } else {
            println!("{}", study.cases().join("\n"))
        }
        return Ok(());
    }
    let name = args.case.as_deref().unwrap_or(study.cases()[0]);
    if let Some(path) = args.emit.as_deref() {
        ensure!(
            args.input.is_none()
                && args.save.is_none()
                && !args.restricted
                && only.is_none()
                && args.budget == 4096
                && args.interrupt_after.is_none()
                && !args.delay_first,
            "emit takes a built-in case only"
        );
        let input = Document::example(study, name)?;
        return explain::write_json(path, &input);
    }
    if args.restricted {
        let limited = (|| -> Result<_> {
            ensure!(
                only.is_none() && args.budget == 4096 && args.interrupt_after.is_none(),
                "invalid scope"
            );
            let d = explain::load(study, name, args.input.as_deref(), cancel)?;
            case::restricted(&d)
        })()
        .map_err(|_| anyhow::anyhow!("restricted operation unavailable"))?;
        if let Some(dest) = &args.save {
            explain::write_json(dest, &limited)?;
        }
        return super::json(&limited);
    }
    let review = Review::start(
        study,
        name,
        args.input.as_deref(),
        Settings { options, only },
        cancel,
    )?;
    if let Some(path) = args.save.as_deref()
        && review.output.complete
    {
        review.save(path, cancel)?;
    }
    if json {
        super::json(&*review.output)?
    } else {
        println!("Network Twin · S2 · offline synthetic study · no change authorized");
        display(&review.output.analysis);
        if let Some(d) = &review.output.result_digest {
            println!("Computed answer {d}")
        } else {
            println!("Partial work. No completed result digest.")
        }
    }
    Ok(())
}
