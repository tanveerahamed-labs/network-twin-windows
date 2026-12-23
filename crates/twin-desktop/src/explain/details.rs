//! Evidence-focused views for the additional S2 questions.
use super::*;
use twin_explain::{assessment, direct, restore, worlds};

#[cfg(test)]
mod translation_tests;

pub(super) fn badge_for(ui: &mut Ui, a: &Answer) {
    match a {
        Answer::History(h) if !h.r.applicable() => badge(ui, "Attribution", INK, ICE),
        Answer::Worlds(r) if r.decision.is_none() => badge(ui, r.label(), INK, ICE),
        Answer::Capacity(r) if r.possibility_only() => {
            if let Some(p) = r.review.as_ref().and_then(|v| v.possibility.as_ref()) {
                badge(ui, &format!("{:?}", p.status), INK, ICE);
            }
        }
        Answer::Cohort(_) | Answer::Capacity(_) => {
            ui.label(small("Current"));
            verdict(ui, total(a));
        }
        _ => verdict(ui, total(a)),
    }
}
fn outcome(ui: &mut Ui, name: &str, result: Verdict) {
    ui.horizontal_wrapped(|ui| {
        ui.label(small(name));
        verdict(ui, result);
    });
}
/// Reserve the full width of a label and its badge before drawing either.
/// A wrapping parent must never hand a child its last few pixels.
fn outcomes(ui: &mut Ui, values: &[(&str, Verdict)]) {
    if values.is_empty() {
        return;
    }
    let width = ui.available_width();
    let compact = values.iter().all(|(name, _)| name.len() <= 4);
    let cell = if compact { 92. } else { 216. };
    let cols = ((width / cell) as usize).clamp(1, values.len().min(if compact { 4 } else { 3 }));
    for group in values.chunks(cols) {
        ui.columns(cols, |cells| {
            for (tile, (name, v)) in cells.iter_mut().zip(group) {
                outcome(tile, name, *v)
            }
        });
    }
}
fn inline(ui: &mut Ui, name: &str, v: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(small(name));
        ui.add(Label::new(mono(v)).wrap().selectable(true));
    });
}

fn interpretation(r: &direct::Report, requested: usize) -> (usize, Option<&direct::World>) {
    let index = requested.min(r.worlds.len().saturating_sub(1));
    (index, r.worlds.get(index))
}

fn legs(w: &direct::World) -> impl Iterator<Item = &direct::Trace> {
    [&w.forward, &w.reverse].into_iter().chain(&w.sequence)
}

fn first_boundary(w: &direct::World) -> Option<(&direct::Trace, &direct::Frontier)> {
    legs(w).find_map(|leg| leg.frontier.as_ref().map(|f| (leg, f)))
}

pub(super) fn translated(ui: &mut Ui, r: &direct::Report, world: &mut usize) {
    fact(
        ui,
        "Connection",
        format!("{} / {}", r.session, r.generation),
    );
    if r.worlds.len() > 1 {
        ui.label(small("The headline and checks below cover all interpretations. Reached shows one possible endpoint. Select an interpretation to follow its trace."));
    }
    let mut values = vec![("Packet pair", r.packet)];
    if let Some(v) = r.establishment {
        values.push(("Handshake", v));
    }
    if let Some(v) = r.exchange {
        values.push(("Exchange", v));
    }
    if let Some(v) = r.control {
        values.push(("Required control", v));
    }
    outcomes(ui, &values);
    ui.add_space(8.);
    ui.columns(2, |cols| {
        for (leg, col) in [&r.forward, &r.reverse].into_iter().zip(cols) {
            card().show(col, |ui| {
                fill(ui);
                ui.label(caption(if leg.direction == direct::Direction::Forward {
                    "FORWARD"
                } else {
                    "RETURN"
                }));
                ui.label(headline(&leg.required_object, 18.));
                inline(ui, "Required", &leg.required);
                inline(ui, "Reached", leg.actual.as_deref().unwrap_or("Unverified"));
                outcome(ui, "Tuple", leg.traversal);
                outcome(ui, "Identity", leg.identity);
                ui.add(Label::new(mono(leg.header.describe())).wrap());
            });
        }
    });
    ui.add_space(10.);
    // The inspector has already drawn this frame. Keep its selection for the
    // trace too, then paint both panels together if the user changes it.
    let (index, selected) = interpretation(r, *world);
    *world = index;
    if r.worlds.len() > 1
        && let Some(i) = menus::choose(
            ui,
            "direct_world",
            100.,
            format!("Interpretation {} of {}", *world + 1, r.worlds.len()),
            r.worlds.len(),
            Some(*world),
            |i| format!("{} · {}", i + 1, r.worlds[i].decision.label()),
        )
    {
        *world = i;
    }
    if *world != index {
        ui.ctx().request_repaint();
    }
    if let Some(w) = selected {
        for (key, v) in &w.choices {
            fact(ui, key, v.to_string());
        }
        for leg in legs(w) {
            ui.add_space(8.);
            card().show(ui, |ui| {
                fill(ui);
                ui.horizontal_wrapped(|ui| {
                    ui.label(headline(
                        format!("{:?} · {:?} · {}", leg.direction, leg.phase, leg.peer),
                        18.,
                    ));
                    verdict(ui, leg.verdict);
                });
                ui.label(body(&leg.reason));
                if let Some(f) = &leg.frontier {
                    inline(ui, "Boundary", &f.stage);
                    ui.label(small(&f.next));
                }
                for (i, s) in leg.steps.iter().enumerate() {
                    use direct::Event;
                    let action = match &s.detail {
                        Event::Instruction { instruction } => format!(
                            "{} · {}",
                            instruction.identity.id,
                            if instruction.matched {
                                format!("{:?}", instruction.action)
                            } else {
                                "No match".into()
                            }
                        ),
                        Event::Translation { lookup } => format!(
                            "{} / {} · {}",
                            lookup.binding,
                            lookup.required_generation,
                            lookup.verdict.label()
                        ),
                        Event::Route { .. } => "Route".into(),
                        Event::Attachment { .. } => "Policy".into(),
                        Event::ChainEnd { .. } => "End of chain".into(),
                        Event::Default { action } => action
                            .map_or("Default unknown".to_string(), |x| format!("Default {x:?}")),
                        Event::Fallback { .. } => "Fallback".into(),
                        Event::Gap => "Evidence gap".into(),
                    };
                    egui::CollapsingHeader::new(format!("{}   {}  ·  {}", i + 1, s.stage, action))
                        .id_salt((
                            "direct",
                            index,
                            leg.direction == direct::Direction::Forward,
                            leg.phase as u8,
                            i,
                        ))
                        .default_open(s.before != s.after)
                        .show(ui, |ui| {
                            inline(
                                ui,
                                "Interface",
                                &format!("{} / {}", s.location.device, s.location.interface),
                            );
                            inline(ui, "Source", &s.source);
                            inline(ui, "Before", &s.before.describe());
                            inline(ui, "After", &s.after.describe());
                            if let Event::Translation { lookup } = &s.detail {
                                ui.label(body(&lookup.reason));
                            }
                            if let Event::Instruction { instruction } = &s.detail {
                                inline(ui, "Chain", &instruction.pointer.chain);
                                inline(ui, "Version", &instruction.identity.version);
                            }
                        });
                }
            });
        }
    }
    if r.worlds.len() > 1 && !r.next_steps.is_empty() {
        label(ui, "NEXT EVIDENCE ACROSS ALL INTERPRETATIONS");
    }
    for n in &r.next_steps {
        ui.label(body(n));
    }
}
pub(super) fn worlds(ui: &mut Ui, r: &worlds::Report) {
    ui.label(body(&r.reason));
    ui.horizontal_wrapped(|ui| {
        fact(ui, "Decision", format!("{:?}", r.mode));
        fact(ui, "Subjects", r.coverage.subject_count.to_string());
        fact(
            ui,
            "States",
            format!(
                "{} of {}",
                r.coverage.consistent_assignments, r.coverage.raw_assignments
            ),
        );
        fact(ui, "Executions", r.coverage.executions.to_string());
    });
    if let Some(p) = &r.possibility {
        inline(ui, "In some state", &format!("{:?}", p.some_world));
        inline(ui, "In each state", &format!("{:?}", p.each_world));
        ui.label(body("This search makes no clearance decision."));
    }
    if !r.conflicts.is_empty() {
        ui.label(
            body(format!(
                "{} conflicting evidence groups. Affected claims stay open.",
                r.conflicts.len()
            ))
            .color(RED),
        );
    }
    for f in &r.findings {
        ui.horizontal_wrapped(|ui| {
            ui.label(headline(&f.requirement, 15.));
            ui.label(small(format!(
                "{}  ·  applies {:?}  ·  across executions {:?}",
                f.scope, f.applicability, f.grade_when_applicable
            )));
        });
    }
    if !r.policy.is_empty() {
        label(ui, "WHAT THE CHOOSER KNOWS");
    }
    for (i, k) in r.policy.iter().enumerate() {
        ui.add_space(5.);
        card().show(ui, |ui| {
            fill(ui);
            let info = if k.history.is_empty() {
                "No distinguishing signal".into()
            } else {
                k.history
                    .iter()
                    .map(|(k, v)| format!("{k} = {v}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            ui.label(headline(format!("{}   {}", i + 1, info), 17.));
            let indices = k
                .worlds
                .iter()
                .map(|i| (i + 1).to_string())
                .collect::<Vec<_>>()
                .join(", ");
            inline(ui, "Compatible states", &indices);
            fact(
                ui,
                "One action",
                k.chosen
                    .as_deref()
                    .unwrap_or("No established common choice"),
            );
            for a in &k.alternatives {
                if !a.refuted_by.is_empty() || !a.unresolved_in.is_empty() {
                    let ids = |xs: &[usize]| {
                        xs.iter()
                            .map(|i| (i + 1).to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    if !a.refuted_by.is_empty() {
                        ui.label(small(format!(
                            "{} fails in state {}",
                            a.action,
                            ids(&a.refuted_by)
                        )));
                    }
                    if !a.unresolved_in.is_empty() {
                        ui.label(small(format!(
                            "{} remains open in state {}",
                            a.action,
                            ids(&a.unresolved_in)
                        )));
                    }
                }
            }
        });
    }
    label(ui, "ADMITTED STATES");
    if !r.policy.is_empty() {
        ui.label(small("Each row checks one state in isolation. The strategy must also work across states with the same visible signal."));
    }
    for (i, w) in r.worlds.iter().enumerate() {
        egui::CollapsingHeader::new(format!(
            "State {}  ·  {}  ·  {:?}",
            i + 1,
            w.state
                .iter()
                .map(|(k, v)| format!("{k} = {v}"))
                .collect::<Vec<_>>()
                .join(", "),
            w.joint
        ))
        .id_salt(("state", i))
        .show(ui, |ui| {
            for s in &w.scenarios {
                if let Some(k) = &s.name {
                    fact(ui, "Scenario", k);
                }
                for t in &s.trials {
                    inline(
                        ui,
                        &t.action,
                        &format!("Eligible {:?}   Joint {:?}", t.eligible, t.joint),
                    );
                    for e in &t.executions {
                        inline(
                            ui,
                            &e.outcome,
                            &e.predicates
                                .iter()
                                .map(|(k, v)| format!("{k} {v:?}"))
                                .collect::<Vec<_>>()
                                .join(", "),
                        );
                    }
                }
            }
        });
    }
    for read in &r.reads {
        ui.label(small(read));
    }
}
pub(super) fn restore(ui: &mut Ui, r: &restore::Report) {
    ui.label(body(&r.reason));
    ui.add_space(8.);
    card().show(ui, |ui| {
        fill(ui);
        outcome(ui, "Configuration restored", r.configuration_restored);
        outcome(ui, "Same network outcomes", r.predicate_equivalence);
        outcome(ui, "Restored network", r.technical);
        outcome(ui, "Installation verified", r.installation);
        outcome(ui, "Measured service recovery", r.service_recovery);
    });
    for ((name, rev), b) in [
        ("Original", &r.original),
        ("Intervention", &r.intervention),
        ("Restore candidate", &r.restored),
    ]
    .into_iter()
    .zip(&r.lineage)
    {
        ui.add_space(8.);
        card().show(ui, |ui| {
            fill(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(headline(name, 18.));
                ui.label(small(&b.id));
                verdict(ui, rev.decision);
            });
            outcomes(
                ui,
                &rev.subjects
                    .iter()
                    .map(|x| (x.subject.name(), x.verdict))
                    .collect::<Vec<_>>(),
            );
            inline(ui, "Configuration", &b.configuration[..16]);
            ui.label(small(b.rule_ids.join("   ")));
        });
    }
    for n in &r.next_steps {
        ui.label(body(n));
    }
}
pub(super) fn capacity_vectors(ui: &mut Ui, c: &capacity::Report) {
    let Some(v) = &c.review else { return };
    let stats = &v.coverage;
    ui.horizontal_wrapped(|ui| {
        fact(ui, "Source reports", stats.source_count.to_string());
        fact(ui, "Distinct demands", stats.distinct_demands.to_string());
        fact(ui, "Joint checks", stats.selection_checks.to_string());
    });
    ui.label(body(&v.quantification));
    if let Some(p) = &v.possibility {
        ui.label(headline(format!("{:?} placement", p.status), 19.));
        ui.label(small(
            "Existence search only. No placement is approved or guaranteed.",
        ));
        if let Some(w) = &p.witness {
            inline(ui, "Common placement", &format!("{w:?}"));
        }
        for gap in &p.frontier {
            ui.label(small(gap));
        }
    } else {
        let mut values = vec![("Current", c.current)];
        if !v.guarantee.is_empty() {
            values.push(("Named guarantee", c.robust));
        }
        outcomes(ui, &values);
    }
    for (n, w) in v.worlds.iter().enumerate() {
        let snapshot = &v.supply[w.evidence].snapshot;
        ui.add_space(8.);
        let title = format!(
            "{}   {}  ·  generation {}  ·  {:?}",
            n + 1,
            w.implementation,
            snapshot.generation,
            w.feasibility
        );
        egui::CollapsingHeader::new(title)
            .id_salt(("availability", n))
            .default_open(n < 2)
            .show(ui, |ui| {
                for s in &w.selections {
                    card().show(ui, |ui| {
                        fill(ui);
                        let positions = s
                            .positions
                            .iter()
                            .map(|p| match p {
                                capacity::Position::Server(i) => format!("Server {}", *i + 1),
                                capacity::Position::Reject => "Rejected".to_owned(),
                            })
                            .collect::<Vec<_>>();
                        ui.label(headline(positions.join("   /   "), 16.));
                        ui.horizontal_wrapped(|ui| {
                            fact(ui, "Delivery", format!("{:?}", s.delivery));
                            fact(ui, "Capacity", format!("{:?}", s.capacity));
                        });
                        for load in &s.loads {
                            let usable = load.usable.map_or("unverified".into(), |n| n.to_string());
                            inline(
                                ui,
                                &load.physical_id,
                                &format!("{} peak / {} usable", load.peak, usable),
                            );
                        }
                        for text in &s.reasons {
                            ui.label(small(text));
                        }
                    });
                }
            });
    }
    for n in &c.next_steps {
        ui.label(small(n));
    }
}
pub(super) fn result(ui: &mut Ui, a: &assessment::Report) {
    ui.add_space(8.);
    card().show(ui, |ui| {
        fill(ui);
        ui.label(headline("Independent observation check", 19.));
        ui.label(body(&a.limit));
        if let Some(q) = &a.linkage {
            label(ui, "LINKED OPERATION");
            inline(ui, &q.binding.key.request, &q.binding.key.operation);
            ui.add_space(5.);
            outcomes(
                ui,
                &[
                    ("Local identity", q.local_resolution),
                    ("Selection link", q.selection),
                    ("Client receipt", q.delivery),
                    ("Matching commit", q.matching_effect),
                    ("Effect requirement", q.effect),
                    ("Exactly once", q.exactly_once),
                    ("Joint evidence", q.joined),
                    ("Payload identity", q.payload_identity.verdict),
                    ("With payload", q.payload_bound_effect),
                ],
            );
            ui.add_space(5.);
            if let Some(handler) = &q.local_handler {
                inline(
                    ui,
                    "Local handler",
                    &format!("{} / {}", handler.entity, handler.incarnation),
                );
            }
            if !q.equivalence_witnesses.is_empty() {
                fact(
                    ui,
                    "Authority records",
                    q.equivalence_witnesses.len().to_string(),
                );
            }
            ui.label(small(&q.limit));
        }
        let mut show = |name: &str,
                        prediction: Verdict,
                        actual: Verdict,
                        agreement: Verdict,
                        ids: &[String],
                        skipped: usize| {
            ui.separator();
            ui.label(headline(name, 16.));
            outcomes(
                ui,
                &[
                    ("Predicted", prediction),
                    ("Observed", actual),
                    ("Agreement", agreement),
                ],
            );
            if !ids.is_empty() {
                inline(ui, "Witnesses", &ids.join(", "));
            }
            if skipped > 0 {
                fact(ui, "Excluded records", skipped.to_string());
            }
        };
        for row in &a.checks {
            show(
                row.subject.name(),
                row.predicted,
                row.observed,
                row.agreement,
                &row.witnesses,
                row.excluded.len(),
            );
        }
        for row in &a.direct {
            show(
                &format!("{:?} · {:?}", row.direction, row.phase),
                row.predicted,
                row.observed,
                row.agreement,
                &row.witnesses,
                row.excluded.len(),
            );
        }
    });
}

pub(super) fn cohort(ui: &mut Ui, c: &twin_explain::cohort::Report) {
    ui.label(body("Current checks every placement the installed selector could allow. Each needs its selected paths, enough slots, guest denial, X isolation and any named controls."));
    ui.label(body("Prescribed also requires working paths through both A and B, even if the selector skips one."));
    ui.add_space(5.);
    outcomes(
        ui,
        &[
            ("Prescribed", c.prescribed),
            ("All selected deliveries", c.delivery),
            ("Independent controls", c.controls),
        ],
    );
    fact(
        ui,
        "At least one placement per state",
        match c.existence {
            Verdict::Clear => "Possible",
            Verdict::Block => "Infeasible",
            Verdict::Hold => "Unresolved",
        },
    );
    if c.basis.as_ref().is_some_and(|v| !v.guarantee.is_empty()) {
        outcome(ui, "Named guarantee", c.robust);
    }
    ui.add_space(7.);
    fact(
        ui,
        "Evaluated placements",
        format!("{} of {}", c.rows.len(), c.total_rows),
    );
    for (n, row) in c.rows.iter().enumerate() {
        let title = format!(
            "{}   {}  ·  state {}  ·  {}",
            n + 1,
            row.implementation,
            row.flow_world + 1,
            row.result.label()
        );
        egui::CollapsingHeader::new(title)
            .id_salt(("cohort", n))
            .default_open(n < 3)
            .show(ui, |ui| {
                card().show(ui, |ui| {
                    fill(ui);
                    for m in &row.members {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(mono(&m.request_id));
                            ui.label(body(m.member.as_deref().unwrap_or("Unassigned")));
                            verdict(ui, m.verdict);
                        });
                    }
                    for l in &row.selection.loads {
                        inline(
                            ui,
                            &l.physical_id,
                            &format!(
                                "{} peak / {} usable",
                                l.peak,
                                l.usable.map_or("unknown".to_string(), |a| a.to_string())
                            ),
                        );
                    }
                    ui.columns(3, |cells| {
                        fact(
                            &mut cells[0],
                            "Supply",
                            format!("{:?}", row.selection.capacity),
                        );
                        outcome(&mut cells[1], "Network", row.network);
                        outcome(&mut cells[2], "Joint", row.result);
                    });
                });
            });
    }
    for n in c.limitations.iter().chain(&c.next_steps) {
        ui.label(small(n));
    }
}

fn iso_tick(t: history::selection::Ns) -> String {
    let seconds = t.0.div_euclid(1_000_000_000).rem_euclid(86400);
    let nanos = t.0.rem_euclid(1_000_000_000);
    format!("{}.{nanos:09}", clock(seconds as u32))
}
fn interval(t: history::selection::Time) -> String {
    use history::selection::Time;
    match t {
        Time::Point(t) => iso_tick(t),
        Time::Interval(x) => format!("[{}, {})", iso_tick(x.from_ns), iso_tick(x.until_ns)),
    }
}
pub(super) fn selection(ui: &mut Ui, q: &history::selection::Analysis) {
    let f = &q.current;
    let names = |v: &[history::selection::Identity]| {
        if v.is_empty() {
            "None established".to_string()
        } else {
            v.iter()
                .map(|m| format!("{} / {}", m.entity, m.incarnation))
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    fact(ui, "Question (UTC)", interval(q.time));
    ui.horizontal_wrapped(|ui| {
        fact(ui, "Precision", format!("{} ns", q.precision_ns));
        fact(ui, "Knowledge at", iso_tick(f.cutoff_ns));
    });
    fact(ui, "Possible identities", names(&f.eligible.possible));
    fact(
        ui,
        "Always eligible",
        f.eligible
            .necessary
            .as_deref()
            .map_or_else(|| "Unverified".into(), names),
    );
    ui.add_space(6.);
    label(ui, "ELIGIBILITY OVER TIME");
    for w in &f.eligible.windows {
        let span = interval(w.time);
        ui.horizontal_wrapped(|ui| {
            ui.add(Label::new(mono(span)).wrap())
                .on_hover_text(w.witnesses.join(", "));
            ui.label(body(names(&w.identities)));
            if !w.complete {
                ui.label(small("Open coverage").color(AMBER));
            }
        });
    }
    ui.separator();
    fact(ui, "Dispatch", format!("{:?}", f.actual.dispatch));
    if let Some(t) = f.actual.time {
        inline(ui, "Event time", &interval(t));
    }
    if let Some(address) = f.actual.address {
        fact(ui, "Address", address.to_string());
    }
    if let Some(m) = &f.actual.handler {
        fact(ui, "Handler", format!("{} / {}", m.entity, m.incarnation));
        inline(ui, "Issuer", &m.issuer);
    } else {
        fact(ui, "Handler", format!("{:?}", f.actual.identity_state));
    }
    if f.no_dispatch_possible {
        ui.label(small(
            "The evidence also allows an attempt with no dispatch.",
        ));
    }
    if !f.conflicts.is_empty() {
        ui.label(
            body(format!(
                "{} conflicting observation groups",
                f.conflicts.len()
            ))
            .color(RED),
        );
    }
    if let Some(v) = &q.previous {
        ui.add_space(6.);
        label(ui, "EARLIER KNOWLEDGE");
        fact(ui, "Cutoff (UTC)", iso_tick(v.cutoff_ns));
        fact(
            ui,
            "Handler",
            v.actual
                .handler
                .as_ref()
                .map_or("Unverified", |m| m.incarnation.as_str()),
        );
        fact(ui, "Possible identities", names(&v.eligible.possible));
    }
}
pub(super) fn focus(ui: &mut Ui, a: &Answer, world: usize) {
    match a {
        Answer::Direct(r) => {
            label(ui, "SELECTED TRACE");
            fact(ui, "Session", &r.session);
            fact(ui, "Generation", r.generation.to_string());
            let (index, selected) = interpretation(r, world);
            let Some(w) = selected else {
                ui.label(small("No interpretation is available."));
                return;
            };
            fact(
                ui,
                "Interpretation",
                format!("{} of {}", index + 1, r.worlds.len()),
            );
            outcome(ui, "This interpretation", w.decision);
            for (key, value) in &w.choices {
                inline(ui, key, &value.to_string());
            }
            fact(ui, "Knowledge cutoff", format!("{} UTC", clock(r.cutoff)));
            if let Some((leg, f)) = first_boundary(w) {
                label(ui, "FIRST OPEN OR STOPPED STEP");
                fact(
                    ui,
                    "Packet",
                    format!("{:?} · {:?}", leg.direction, leg.phase),
                );
                fact(ui, "Modeled time", format!("{} UTC", clock(leg.at)));
                inline(ui, "Stage", &f.stage);
                ui.label(body(&f.reason));
                ui.label(small(&f.next));
            } else {
                ui.label(small(
                    "This interpretation has no open or stopped packet step.",
                ));
            }
            if let Some(proof) = &w.control_proof {
                outcome(ui, "Required control", proof.verdict);
                inline(ui, "Rule", &proof.requirement.rule);
                ui.label(small(&proof.reason));
            }
        }
        Answer::Cohort(r) => {
            label(ui, "PLACEMENT EVIDENCE");
            let rows = r.rows.iter().filter(|row| r.groups[row.group].installed);
            let total = rows.clone().count();
            let blocked = rows.clone().filter(|r| r.result == Verdict::Block).count();
            let clear = rows.clone().filter(|r| r.result == Verdict::Clear).count();
            fact(ui, "Admitted", total.to_string());
            fact(ui, "Satisfying", clear.to_string());
            fact(ui, "Failing", blocked.to_string());
            fact(ui, "Unresolved", (total - clear - blocked).to_string());
            if let Some(r) = rows.clone().find(|r| r.result == Verdict::Block) {
                label(ui, "FAILING PLACEMENT");
                inline(ui, "Selector", &r.implementation);
                for m in &r.members {
                    inline(ui, &m.request_id, m.member.as_deref().unwrap_or("Rejected"));
                }
                for l in &r.selection.loads {
                    if let Some(n) = l.usable
                        && l.peak > n
                    {
                        ui.label(
                            headline(format!("{} slots over capacity", l.peak - n), 16.).color(RED),
                        );
                        inline(ui, "Supply", &l.physical_id);
                    }
                }
            }
        }
        Answer::Worlds(r) => {
            label(ui, "DECISION BOUNDARY");
            fact(ui, "Attempt", &r.attempt);
            fact(ui, "Decision time", clock(r.choose_at));
            fact(ui, "Observable groups", r.policy.len().to_string());
            ui.label(small("A permitted choice can only depend on information available when the choice is made."));
        }
        Answer::Restore(r) => {
            label(ui, "RESTORATION TARGET");
            inline(ui, "Original", &r.lineage[0].id);
            inline(ui, "Change", &r.lineage[1].id);
            inline(ui, "Proposed return", &r.lineage[2].id);
            fact(
                ui,
                "Same assumptions",
                if r.same_assumptions { "Yes" } else { "No" },
            );
            ui.label(small(
                "Configuration identity and a measured recovery need separate checks.",
            ));
        }
        Answer::History(h) => {
            label(ui, "CLOCK AND SCOPE");
            if let Some(s) = &h.t.selection {
                fact(ui, "Instance", &s.scope.routing_instance);
                fact(ui, "Pool", &s.scope.pool);
                inline(ui, "Cutoff (ns)", &s.current.cutoff_ns.0.to_string());
                if let Some(c) = &s.scope.context {
                    fact(ui, "Tenant", &c.tenant);
                    fact(ui, "Service", &c.service);
                }
                ui.label(small("A right-hand parenthesis excludes the end instant. A later owner cannot stand in for a previous one."));
            } else {
                fact(ui, "Knowledge at", clock(h.cutoff));
            }
        }
        Answer::Service(s) => {
            label(ui, "SERVICE EVIDENCE");
            fact(ui, "Service", &s.scope.service);
            fact(ui, "Qualified events", s.observations.len().to_string());
            fact(ui, "Excluded records", s.excluded.len().to_string());
            ui.label(small("A response can come from a cache. A commit needs a matching journal identity. Fulfillment has a separate deadline."));
        }
        Answer::Compare(c) => {
            label(ui, "COMPARISON SCOPE");
            ui.label(body(&c.scope));
            for v in &c.changes {
                fact(
                    ui,
                    v.subject.name(),
                    format!("{} compatible pairs", v.paired_worlds),
                );
            }
        }
        Answer::Capacity(c) => {
            label(ui, "SCOPE OF THE REQUEST");
            if let Some(v) = &c.review {
                fact(
                    ui,
                    "Distinct demands",
                    v.coverage.distinct_demands.to_string(),
                );
                fact(
                    ui,
                    "Physical supplies",
                    v.coverage.distinct_physical_supplies.to_string(),
                );
                fact(ui, "Evidence states", v.coverage.worlds.to_string());
            }
            ui.label(small("Two server names can consume the same physical supply. A feasible placement does not reserve slots."));
        }
        _ => return,
    }
    ui.separator();
}
