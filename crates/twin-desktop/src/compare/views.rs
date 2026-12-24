use super::*;
use twin_compare::{change, cohorts, physical, transition, waves};
const PALE_RED: Color32 = Color32::from_rgb(255, 234, 232);
pub(super) fn tone(v: Verdict) -> (Color32, Color32) {
    match v {
        Verdict::Clear => (BRAND, ICE),
        Verdict::Hold => (AMBER, WARM),
        Verdict::Block => (RED, PALE_RED),
    }
}
pub(super) fn verdict(ui: &mut Ui, v: Verdict) {
    let (fg, bg) = tone(v);
    badge(ui, v.label(), fg, bg)
}
pub(super) fn detail(ui: &mut Ui, field: &str, value: impl Into<String>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(small(field));
        ui.add(Label::new(body(value)).wrap().selectable(true));
    });
}
pub(super) fn heading(ui: &mut Ui, title: &str) {
    ui.add_space(7.);
    ui.label(caption(title));
    ui.add_space(3.);
}
fn statuses(ui: &mut Ui, entries: &[(&str, Verdict)]) {
    if entries.is_empty() {
        return;
    }
    let count = ((ui.available_width() / 150.) as usize).clamp(1, entries.len().min(4));
    for row in entries.chunks(count) {
        ui.columns(count, |cols| {
            for ((name, v), col) in row.iter().zip(cols) {
                col.label(small(*name));
                verdict(col, *v);
            }
        });
    }
}
pub(super) fn caption_for(x: &str) -> String {
    match x {
        "baseline" => "Baseline".into(),
        "known-free-open" => "Free and unknown".into(),
        "known-free-closed" => "Closed census".into(),
        "possible-duplicate" => "Overlapping claims".into(),
        "check-before-failed" => "Failed precheck".into(),
        "check-clean" => "Verified checks".into(),
        "reviewed-checks" => "Workflow checks".into(),
        "checkpoint-only" => "Checkpoints only".into(),
        "broad" => "Overbroad fix".into(),
        "late-effect" => "Late change".into(),
        "full-plan" => "Full proposal".into(),
        "full-replacement" => "Replace chassis".into(),
        "unknown-boundary" => "Open boundary".into(),
        "equal-count-swap" => "Endpoint swap".into(),
        "shared-gap" => "Shared gap".into(),
        "comparable-scope" => "Mixed evidence".into(),
        "moving-boundary" => "Moving page".into(),
        "in-flight" => "In flight".into(),
        "missing-prerequisite" => "Missing evidence".into(),
        "ticket-context" => "Ticket".into(),
        "full-swap" => "Move conflict".into(),
        "fenced-recovery" => "Verified barrier".into(),
        "replacement-limits" => "Power limits".into(),
        "member-restored" => "Restored member".into(),
        "observed-only" => "Two sightings".into(),
        "disjoint-restored" => "Disjoint services".into(),
        "shared-change" => "Shared change".into(),
        "operational-any" => "Operational state".into(),
        "operational-realm" => "Realm filter".into(),
        "operational-observations" => "All observations".into(),
        x => {
            let mut s = x.replace('-', " ");
            if let Some(ch) = s.get_mut(0..1) {
                ch.make_ascii_uppercase()
            }
            s
        }
    }
}
pub(super) fn explain(s: Study) -> &'static str {
    match s {
        Study::Change => {
            "Review the rendered proposal, each required control and the exact revision shown to reviewers."
        }
        Study::Physical => {
            "Follow each socket across the move. Matching totals can hide a different endpoint."
        }
        Study::Query => {
            "Pin the population, evidence window, counted unit and order before paging through a result."
        }
        Study::Cohorts => {
            "Follow the original identities and compare freshly selected members at both cuts."
        }
        Study::Inventory => {
            "Compare intended, observed and verified values. Corrections apply only to their reviewed field."
        }
        Study::Resources => {
            "Count occupied addresses and concurrent reservations once in their physical scope."
        }
        Study::Transition => {
            "Can a packet cross both gates during the change even when every checkpoint is isolated?"
        }
        Study::Strategy => {
            "Choose one action for all states the decision maker cannot distinguish at the time of choice."
        }
        Study::Continuity => {
            "Track each service through successive reviews. Completed work retains its original result when its dependencies still hold."
        }
        Study::Waves => {
            "Separate reported work, installed state, measured recovery and acceptance."
        }
        Study::Guide => {
            "Preserve conclusive findings and ask for the narrowest useful evidence still permitted."
        }
        Study::Ledger => {
            "Compare the permitted inventory and membership rows without exposing hidden owners or traces."
        }
        Study::Asof => {
            "Identify the incarnation at the event using only evidence available by the chosen cutoff."
        }
    }
}
fn list(xs: &[String]) -> String {
    if xs.is_empty() {
        "None established".into()
    } else {
        xs.join(", ")
    }
}
fn condition(label: &str, value: impl Into<String>, ui: &mut Ui) {
    ui.label(small(label));
    ui.add(Label::new(headline(value, 18.)).wrap());
}

const READING_GUIDE: &str = "Phase labels can differ from observation order. UTC intervals include the start and exclude the end.";

fn readings(evidence: &Evidence) -> &[physical::Reading] {
    match evidence {
        Evidence::Physical(input) => &input.readings,
        _ => &[],
    }
}

fn validity(window: physical::Window, skew: u64) -> String {
    format!(
        "[{}, {}) UTC seconds · clock error ±{skew} s",
        window.start, window.end
    )
}

fn phase_reading(source: &[physical::Reading], snapshot: &physical::Snapshot) -> String {
    let Some(id) = &snapshot.reading else {
        return "No reading supplied for this phase.".into();
    };
    match source
        .iter()
        .find(|r| r.id == *id && r.phase == snapshot.phase)
    {
        Some(r) => format!("{id} · {}", validity(r.valid, r.skew)),
        None => format!("{id} · validity and clock error unknown"),
    }
}

fn sighting(source: &[physical::Reading], evidence: &physical::AttachmentEvidence) -> String {
    let phase = source
        .iter()
        .find(|r| r.id == evidence.reading && r.port == evidence.port)
        .map_or_else(|| "unknown".into(), |r| format!("{:?}", r.phase));
    format!(
        "{} · phase {phase} · {} · {}",
        evidence.port.socket,
        validity(evidence.valid, evidence.skew),
        evidence.observation
    )
}

fn move_issues(
    report: &physical::Report,
    movement: &physical::MoveReview,
) -> Vec<(String, String)> {
    use physical::Occupancy::*;
    let mut rows = Vec::new();
    for check in [&movement.before, &movement.after]
        .into_iter()
        .chain(&movement.reversal)
    {
        for socket in [&check.old, &check.new] {
            if socket.decision == Verdict::Clear {
                continue;
            }
            let state = report
                .sockets
                .iter()
                .find(|s| s.port.socket == socket.socket)
                .and_then(|s| s.phase_states.iter().find(|snap| snap.phase == check.phase))
                .map(|snap| snap.occupancy);
            let mut notes = Vec::new();
            match state {
                Some(Disputed) => {
                    notes.push("Disputed reading. Reconcile the socket evidence.".into())
                }
                Some(Unobserved) | None => {
                    notes.push("Unobserved. Obtain a reading for this phase.".into())
                }
                Some(Transit | Mixed | Partial) => {
                    notes.push("Verify direct attachments with a complete socket reading.".into())
                }
                Some(Direct | Empty) => {}
            }
            let complete =
                matches!(state, Some(Direct | Empty)) && socket.decision == Verdict::Block;
            if !socket.missing.is_empty() {
                let label = if complete {
                    "Missing from reading"
                } else {
                    "Expected but unverified"
                };
                notes.push(format!("{label} · {}", list(&socket.missing)));
            }
            if !socket.unexpected.is_empty() {
                let label = if complete {
                    "Unexpected"
                } else {
                    "Reported outside plan"
                };
                notes.push(format!("{label} · {}", list(&socket.unexpected)));
            }
            if notes.is_empty() {
                notes.push("Verify the socket binding, timing and independent witnesses.".into());
            }
            let status = if socket.decision == Verdict::Block {
                "Failed"
            } else {
                "Unverified"
            };
            rows.push((
                format!("{:?} · {} · {status}", check.phase, socket.socket),
                notes.join("  ·  "),
            ));
        }
        let tests: Vec<_> = [
            ("Continuity", Some(check.continuity)),
            ("Near end", Some(check.near)),
            ("Far end", Some(check.far)),
            ("Service", check.service),
        ]
        .into_iter()
        .filter_map(|(label, result)| {
            let status = match result? {
                Verdict::Clear => return None,
                Verdict::Block => "failed",
                Verdict::Hold => "unverified",
            };
            Some(format!("{label} {status}"))
        })
        .collect();
        if !tests.is_empty() {
            let target = if check.phase == physical::Phase::After {
                &check.new
            } else {
                &check.old
            };
            rows.push((
                format!("{:?} · {} · Tests", check.phase, target.socket),
                tests.join("  ·  "),
            ));
        }
    }
    rows
}

fn move_phase(m: &physical::MoveReview, phase: physical::Phase) -> Option<&physical::Checkpoint> {
    match phase {
        physical::Phase::Before => Some(&m.before),
        physical::Phase::After => Some(&m.after),
        physical::Phase::Reversed => m.reversal.as_ref(),
    }
}
/// Never guess which work item to save when several share a socket.
fn matching_move<'a>(p: &'a physical::Report, id: &str, phase: physical::Phase) -> Option<&'a str> {
    let mut moves = p.moves.iter().filter(|m| {
        move_phase(m, phase).is_some_and(|cp| cp.old.socket == id || cp.new.socket == id)
    });
    let movement = moves.next()?;
    if moves.next().is_some() {
        return None;
    }
    let stage = match phase {
        physical::Phase::Before => "before",
        physical::Phase::After => "after",
        physical::Phase::Reversed => "reversal",
    };
    p.findings
        .iter()
        .find(|row| row.subject == movement.id && row.stage == stage)
        .map(|row| row.id.as_str())
}
impl Workspace {
    pub(super) fn inspector(&self, ui: &mut Ui, r: &Review) {
        ui.label(caption("EVIDENCE INSPECTOR"));
        ui.add_space(6.);
        if let (Analysis::Physical(p), Some(id)) = (&r.output.analysis, &r.focus.element)
            && let Some(socket) = p.sockets.iter().find(|s| s.port.socket == *id)
        {
            let pos = &socket.port.location;
            ui.label(headline(id, 23.));
            detail(ui, "Selected finding", &r.focus.finding);
            ui.label(small(
                "Socket, finding, phase and direction are saved separately.",
            ));
            detail(ui, "Rack", format!("{} · unit {}", pos.rack, pos.position));
            detail(ui, "Chassis", &pos.chassis);
            detail(
                ui,
                "Physical location",
                format!(
                    "Member {} · slot {} · port {} · lane {}",
                    pos.member, pos.slot, pos.socket, pos.lane
                ),
            );
            ui.label(small(READING_GUIDE));
            let source = readings(&r.document.evidence);
            for phase in &socket.phase_states {
                let suffix = if Some(phase.phase) == r.grid_phase() {
                    "  ·  GRID"
                } else {
                    ""
                };
                heading(ui, &format!("{:?}{suffix}", phase.phase).to_uppercase());
                ui.label(headline(format!("{:?}", phase.occupancy), 16.));
                if !phase.direct.is_empty() {
                    let label = if phase.occupancy == physical::Occupancy::Direct {
                        "Attached"
                    } else {
                        "Reported endpoints"
                    };
                    detail(ui, label, list(&phase.direct));
                }
                if !phase.transit.is_empty() {
                    detail(ui, "Transit", list(&phase.transit));
                }
                if !phase.unknown_address.is_empty() {
                    detail(
                        ui,
                        "Unknown address",
                        phase.unknown_address.len().to_string(),
                    );
                }
                detail(ui, "Reading", phase_reading(source, phase));
            }
            for a in p
                .attachments
                .iter()
                .filter(|a| a.evidence.port.socket == *id)
            {
                heading(ui, "ATTACHMENT EVIDENCE");
                detail(ui, &a.evidence.endpoint, sighting(source, &a.evidence));
                ui.label(body(&a.reason));
                ui.label(small(&a.next));
            }
            if !socket.reservations.is_empty() {
                detail(ui, "Reservation IDs", list(&socket.reservations));
            }
            ui.separator();
        }
        if let Ok(row) = r.output.row(&r.focus.finding) {
            ui.label(headline(&row.subject, 19.));
            ui.horizontal_wrapped(|ui| {
                verdict(ui, row.verdict);
                ui.label(small(&row.stage));
            });
            ui.add_space(4.);
            ui.label(body(&row.reason));
            heading(ui, "WITNESSES");
            if row.witnesses.is_empty() {
                ui.label(small("No independent source supplied for this row."));
            }
            for evidence in row.witnesses.iter().take(10) {
                ui.add(Label::new(mono(evidence)).wrap().selectable(true));
            }
            if let Analysis::Change(report) = &r.output.analysis {
                for witness in r.dependency_readings(&row.id) {
                    detail(
                        ui,
                        &witness.evidence,
                        format!(
                            "{} · observed at {} · known at {} · review through {}",
                            witness.revision, witness.at, witness.known, report.reviewed_at
                        ),
                    );
                }
            }
            if row.witnesses.len() > 10 {
                detail(ui, "Total references", row.witnesses.len().to_string());
            }
            if !row.next.is_empty() {
                heading(ui, "NEXT CHECK");
                ui.label(body(&row.next));
            }
        }
        ui.separator();
        heading(ui, "REVIEW BINDING");
        detail(ui, "Map", &r.focus.map);
        detail(ui, "Direction", format!("{:?}", r.focus.direction));
        detail(ui, "Grant tick", r.now.to_string());
        detail(ui, "Finding", &r.focus.finding);
        ui.add(Label::new(mono(&r.focus.revision)).wrap().selectable(true));
        ui.label(small(
            "An unsigned local comparison supplies no permission to deploy.",
        ));
    }

    pub(super) fn summary(&mut self, ui: &mut Ui, r: &Review) {
        match &r.output.analysis {
            Analysis::Change(c) => self.plan(ui, c),
            Analysis::Physical(p) => self.ports(ui, r, p),
            Analysis::Cohorts(c) => cohort(ui, c),
            Analysis::Transition(t) => timeline(ui, t),
            Analysis::Waves(w) => history(ui, w),
            Analysis::Continuity(c) => service_history(ui, c),
            Analysis::Guide(g) => {
                if !g.required_steps.is_empty() {
                    card().show(ui, |ui|{
                        fill(ui);
                        let count=g.required_steps.len();
                        let ready=g.required_steps.iter().all(|id|g.ranked.iter().any(|r|r.step==*id));
                        ui.horizontal_wrapped(|ui|{
                            ui.label(body("Step limit"));
                            crate::accessibility::named(ui.add(DragValue::new(&mut self.step_limit).range(0..=256)),"Step limit");
                            ui.label(headline(if !ready {
                                "Eligibility unresolved"
                            }else if self.step_limit<count {
                                "Over the step limit"
                            }else{
                                "Fits the step limit"
                            },17.));
                        });
                        ui.label(small(format!("The fixed plan requires {count} distinct checks. This comparison does not run them or assess other plans.")));
                    });
                }
                investigation(ui, g)
            }
            Analysis::Inventory(v) => {
                card().show(ui, |ui| {
                    fill(ui);
                    ui.label(headline(&v.asset.incarnation, 20.));
                    detail(
                        ui,
                        "Scope",
                        format!("{} / {}", v.asset.tenant, v.asset.environment),
                    );
                    detail(
                        ui,
                        "Time",
                        format!("Effective {}   ·   known by {}", v.at, v.known_by),
                    );
                    detail(ui, "Fields", v.fields.len().to_string());
                    if let Some(model) = &v.lifecycle.installed {
                        detail(
                            ui,
                            "Installed product",
                            format!(
                                "{} {} · {} · {}",
                                model.manufacturer, model.model, model.part, model.version
                            ),
                        );
                    }
                    statuses(
                        ui,
                        &[
                            ("Lifecycle evidence", v.lifecycle.decision),
                            ("Review", v.decision),
                        ],
                    );
                });
            }
            Analysis::Resources(v) => {
                if !v.possible_duplicates.is_empty() {
                    heading(ui, "OVERLAPPING ENDPOINT CLAIMS");
                    for hit in &v.possible_duplicates {
                        detail(
                            ui,
                            &format!("{} / {}", hit.realm, hit.address),
                            format!(
                                "{}   ·   [{} to {})",
                                list(&hit.observations),
                                hit.window.start,
                                hit.window.end
                            ),
                        );
                    }
                    ui.label(small("Each address counts once. Confirm the endpoint identities before drawing a conclusion about a conflict."));
                }
                for p in &v.utilization {
                    ui.add_space(6.);
                    card().show(ui, |ui| {
                        fill(ui);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(headline(format!("{} / {}", p.realm, p.pool), 18.));
                            verdict(ui, p.decision);
                        });
                        detail(ui, "Network", format!("{}/{}", p.network, p.prefix_len));
                        detail(ui, "Usable", p.usable_count.clone());
                        detail(
                            ui,
                            "Occupied range",
                            format!("{} to {}", p.occupied_lower, p.occupied_upper),
                        );
                        detail(
                            ui,
                            "Free range",
                            format!("{} to {}", p.free_lower, p.free_upper),
                        );
                        detail(ui, "Unknown occupancy", &p.unknown_count);
                        if !p.confirmed_free.is_empty() {
                            for segment in p.confirmed_free.iter().take(4) {
                                detail(
                                    ui,
                                    "Confirmed free",
                                    format!("{} – {}", segment.first, segment.last),
                                );
                            }
                            if p.confirmed_free.len() > 4 {
                                ui.label(small(format!(
                                    "{} more confirmed ranges in the detailed result.",
                                    p.confirmed_free.len() - 4
                                )));
                            }
                        }
                    });
                }
                detail(ui, "Retirements", v.retirements.len().to_string());
                detail(ui, "Required paths", v.independence.len().to_string());
                for obligation in &v.independence {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(body(&obligation.obligation));
                        verdict(ui, obligation.decision);
                        ui.label(small("Single failure"));
                        if let Some(value) = obligation.ha_decision {
                            verdict(ui, value);
                        } else {
                            ui.label(small("No guarantee requested"));
                        }
                    });
                }
            }
            Analysis::Query(v) => {
                card().show(ui, |ui| {
                    fill(ui);
                    ui.label(headline("Query matches", 19.));
                    ui.label(small("These counts describe query matches. Check each field for missing or conflicting evidence."));
                    if let Evidence::Query(question)=&r.document.evidence {
                        let pin=&question.question.pin;
                        detail(ui,"Evidence interval",format!("[{}, {}) · known by tick {}",pin.effective.start,pin.effective.end,pin.cutoff));
                        detail(ui,"Evaluated at",format!("tick {} · release checked at tick {}",question.now,r.now));
                        detail(ui,"Filter",query_filter(&question.question.filter));
                        ui.label(small(match question.question.unit{
                            query::Unit::Record=>"One count per observation. Conflicting values in the same field stay disputed.",
                            query::Unit::Incarnation=>"One count per scoped identity. Any matching observation qualifies. Different values inside one field stay disputed.",
                        }));
                    }
                    ui.columns(4, |cols| {
                        for ((name, n), col) in [
                            ("Matched", v.totals.confirmed),
                            ("Excluded", v.totals.excluded),
                            ("Unknown", v.totals.unknown),
                            ("Conflict", v.totals.conflict),
                        ]
                        .into_iter()
                        .zip(cols)
                        {
                            condition(name, n.to_string(), col);
                        }
                    });
                    count_observations(ui, &v.proof);
                    detail(
                        ui,
                        "Export",
                        if v.exportable && r.document.access.allow_export && r.document.access.allow_full {
                            "Complete projection permitted"
                        } else {
                            "Withheld for this view"
                        },
                    );
                    if action(ui, "Open query table", true).clicked() {
                        self.show_page(r);
                    }
                });
            }
            Analysis::Ledger(r) => {
                if let Some(p) = &r.projection {
                    ledger_view(ui, p)
                } else if let Some(total) = r.membership_total {
                    membership_count(ui, total, true);
                } else {
                    ui.label(body("No complete authorized projection is available."));
                }
            }
            Analysis::Asof(a) => {
                card().show(ui, |ui| {
                    fill(ui);
                    ui.label(headline(
                        format!("{} · {}", a.query.attempt.request, a.query.scope.address),
                        20.,
                    ));
                    detail(ui, "Realm", &a.query.scope.realm);
                    detail(
                        ui,
                        "Time",
                        format!(
                            "Arrival {}   ·   dispatch sample {}   ·   return {}   ·   known by {}",
                            a.query.attempt.incident_at,
                            a.facts.sampled_at,
                            a.query.return_at,
                            a.query.as_of
                        ),
                    );
                    detail(
                        ui,
                        "Correction history",
                        format!("{} superseded records retained", a.provenance.len()),
                    );
                    detail(ui, "Open segments", list(&a.open_segments));
                    ui.label(small(&a.limits));
                });
            }
            Analysis::Strategy(s) => {
                ui.label(body(&s.reason));
                for group in &s.policy {
                    ui.add_space(6.);
                    card().show(ui, |ui| {
                        fill(ui);
                        detail(
                            ui,
                            "Known at selection",
                            if group.history.is_empty() {
                                "No distinguishing signal".into()
                            } else {
                                group
                                    .history
                                    .iter()
                                    .map(|(k, v)| format!("{k} = {v}"))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            },
                        );
                        detail(
                            ui,
                            "Compatible states",
                            group
                                .worlds
                                .iter()
                                .map(|n| (n + 1).to_string())
                                .collect::<Vec<_>>()
                                .join(", "),
                        );
                        detail(
                            ui,
                            "Common action",
                            group.chosen.as_deref().unwrap_or("None established"),
                        );
                    });
                }
            }
        }
        if !matches!(
            r.output.analysis,
            Analysis::Guide(_) | Analysis::Physical(_)
        ) {
            heading(ui, "DECISIVE FINDINGS");
            self.rows(ui, r, &r.output.findings, 5);
            if r.output.findings.len() > 5 && tab(ui, "Show all evidence", false).clicked() {
                self.mode = Pane::Findings;
            }
        }
    }
    fn plan(&mut self, ui: &mut Ui, c: &change::Report) {
        ui.add_space(5.);
        card().show(ui, |ui| {
            fill(ui);
            statuses(
                ui,
                &[
                    ("Technical result", c.technical),
                    ("Dependencies", c.dependencies),
                    ("Current revision", c.current),
                    ("Review", c.approval),
                    ("Actual recovery", c.recovery),
                ],
            );
            ui.separator();
            detail(
                ui,
                "Scope",
                format!(
                    "{}  /  {}  ·  {}  ·  generation {}",
                    c.context.tenant, c.context.environment, c.context.owner, c.context.generation
                ),
            );
            detail(ui, "Step order", c.order.join("  →  "));
            detail(
                ui,
                "Evidence reviewed through",
                format!("Tick {}", c.reviewed_at),
            );
            if let Some(until) = c.eligible_until {
                detail(
                    ui,
                    "Eligible action window",
                    format!(
                        "Ticks {}–{}  ·  {} protected subjects",
                        c.reviewed_at,
                        until - 1,
                        c.protected_subjects.len()
                    ),
                );
            }
            if !c.counted_votes.is_empty() {
                egui::CollapsingHeader::new("Counted decisions").show(ui, |ui| {
                    for v in &c.counted_votes {
                        detail(
                            ui,
                            &v.id,
                            format!(
                                "{}  ·  tick {} until {} exclusive",
                                v.reviewer, v.at, v.until
                            ),
                        );
                    }
                });
            }
            ui.label(small(
                "A local review never installs or rolls back a change.",
            ));
        });
        heading(ui, "EFFECTIVE DIFFERENCES");
        card().show(ui, |ui| {
            fill(ui);
            for delta in &c.deltas {
                ui.horizontal_wrapped(|ui| {
                    let id = format!("control-{}", delta.subject.name());
                    if tab(
                        ui,
                        delta.subject.name(),
                        self.current.as_ref().is_some_and(|v| v.focus.finding == id),
                    )
                    .clicked()
                    {
                        self.assign(&id);
                    }
                    verdict(ui, delta.before);
                    ui.label(small("→"));
                    verdict(ui, delta.after);
                    ui.label(body(&delta.selected));
                    ui.label(small(delta.first_control.as_deref().unwrap_or("Unchanged")));
                });
                if let Some(stage) = &delta.first_stage {
                    detail(ui, "First change", stage);
                }
                ui.separator();
            }
        });
        if !c.checks.is_empty() {
            heading(ui, "REQUIRED REVIEWS");
            for item in &c.checks {
                egui::CollapsingHeader::new(format!(
                    "{}   ·   {}    ({} findings)",
                    item.area,
                    item.decision.label(),
                    item.findings.len()
                ))
                .id_salt(("component", &item.area))
                .show(ui, |ui| {
                    if let Some(t) = &item.transition_scope {
                        ui.label(small(
                            if t.requirement == transition::Requirement::Checkpoints {
                                "Only checkpoints are required."
                            } else {
                                "Continuous protection is required."
                            },
                        ));
                        statuses(
                            ui,
                            &[("Checkpoints", t.checkpoints), ("Continuous", t.continuous)],
                        );
                    }
                    for row in &item.findings {
                        ui.horizontal_wrapped(|ui| {
                            verdict(ui, row.verdict);
                            ui.label(body(&row.subject));
                            ui.label(small(&row.reason));
                        });
                    }
                });
            }
        }
    }
    fn rows(&mut self, ui: &mut Ui, r: &Review, rows: &[twin_compare::Finding], limit: usize) {
        for row in rows.iter().take(limit) {
            ui.horizontal_wrapped(|ui| {
                if tab(ui, &row.subject, r.focus.finding == row.id)
                    .on_hover_text(&row.id)
                    .clicked()
                {
                    self.assign(&row.id);
                }
                verdict(ui, row.verdict);
                ui.label(small(&row.stage));
            });
            ui.label(body(&row.reason));
            ui.separator();
        }
    }
    pub(super) fn findings(&mut self, ui: &mut Ui, r: &Review) {
        ui.horizontal_wrapped(|ui| {
            let filter = ui.text_edit_singleline(&mut self.filter);
            crate::accessibility::edit(&filter, "Filter findings");
            if tab(ui, "All", self.status.is_none()).clicked() {
                self.status = None;
            }
            for v in [Verdict::Block, Verdict::Hold, Verdict::Clear] {
                if tab(ui, v.label(), self.status == Some(v)).clicked() {
                    self.status = Some(v);
                }
            }
        });
        let filter = self.filter.trim().to_lowercase();
        let rows = r
            .output
            .findings
            .iter()
            .filter(|f| {
                self.status.is_none_or(|q| f.verdict == q)
                    && [&f.subject, &f.stage, &f.id, &f.reason]
                        .into_iter()
                        .any(|v| v.to_lowercase().contains(&filter))
            })
            .cloned()
            .collect::<Vec<_>>();
        let open = r
            .output
            .findings
            .iter()
            .filter(|f| f.verdict != Verdict::Clear)
            .count();
        let hidden = open - rows.iter().filter(|f| f.verdict != Verdict::Clear).count();
        ui.label(small(format!("Showing {} of {}   ·   {} failing or open findings filtered out. The review result is unchanged.",rows.len(),r.output.findings.len(),hidden)));
        self.rows(ui, r, &rows, rows.len());
    }
    fn ports(&mut self, ui: &mut Ui, r: &Review, p: &physical::Report) {
        use physical::{Occupancy::*, Phase};
        let mut grid = r.grid_phase().unwrap_or(Phase::Before);
        ui.horizontal_wrapped(|ui| {
            ui.label(headline(format!("{} sockets", p.sockets.len()), 18.));
            for (phase, name) in [
                (Phase::Before, "Before"),
                (Phase::After, "After"),
                (Phase::Reversed, "Reversed"),
            ] {
                if tab(ui, name, phase == grid).clicked()
                    && let Some(current) = &mut self.current
                {
                    match current.select_phase(phase) {
                        Ok(()) => {
                            grid = phase;
                            self.secondary = None;
                        }
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
            }
        });
        if let Some(socket) = r.focus.element.as_deref() {
            ui.horizontal_wrapped(|ui| {
                ui.label(mono(format!("{socket}   ·   {grid:?}")));
                ui.label(small("Finding"));
                ui.label(mono(&r.focus.finding));
            });
            if let Ok(row) = r.output.row(&r.focus.finding)
                && let Some(phase) = r.output.finding_phase(&r.focus)
                && let Some(cp) = p
                    .moves
                    .iter()
                    .find(|m| m.id == row.subject)
                    .and_then(|m| move_phase(m, phase))
                && cp.old.socket != socket
                && cp.new.socket != socket
            {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        body(format!(
                            "This finding covers {} and {}.",
                            cp.old.socket, cp.new.socket
                        ))
                        .color(AMBER),
                    );
                    if let Some(target) = matching_move(p, socket, grid) {
                        if tab(ui, &format!("Use {target}"), false).clicked() {
                            self.assign(target);
                        }
                    } else {
                        ui.label(small("Select the intended finding in Evidence."));
                    }
                });
            }
        }
        if r.focus.phase.is_none() {
            ui.label(body(format!("This older review did not record a grid phase. Showing {grid:?}. Choose a tab and save a new review to keep it.")).color(AMBER));
        }
        if let Some(finding) = r.output.finding_phase(&r.focus)
            && finding != grid
        {
            ui.label(
                body(format!(
                    "The grid shows {grid:?}. The selected finding describes {finding:?}."
                ))
                .color(AMBER),
            );
        }
        ui.horizontal_wrapped(|ui| {
            for (text, fg, bg) in [
                ("Attached", BRAND, ICE),
                ("Verified empty", INK, BORDER),
                ("Unobserved", MUTED, WHITE),
                ("Transit or partial", AMBER, WARM),
                ("Mismatch or dispute", RED, PALE_RED),
            ] {
                badge(ui, text, fg, bg)
            }
        });
        ui.add_space(6.);
        let n = if ui.available_width() >= 630. { 16 } else { 12 };
        let mut selected = None;
        card().show(ui, |ui| {
            fill(ui);
            ui.spacing_mut().item_spacing = vec2(4., 4.);
            let width = ((ui.available_width() + 4.) / n as f32 - 4.).floor();
            for (j, row) in p.sockets.chunks(n).enumerate() {
                ui.horizontal(|ui| {
                    for (i, s) in row.iter().enumerate() {
                        let state = s
                            .phase_states
                            .iter()
                            .find(|q| q.phase == grid)
                            .map_or(Unobserved, |q| q.occupancy);
                        let (fg, bg) = match state {
                            Direct => (BRAND, ICE),
                            Empty => (INK, BORDER),
                            Unobserved => (MUTED, WHITE),
                            Disputed => (RED, PALE_RED),
                            Transit | Mixed | Partial => (AMBER, WARM),
                        };
                        let id = &s.port.socket;
                        let mismatch = p.moves.iter().any(|m| {
                            let phase = move_phase(m, grid);
                            phase.is_some_and(|c| {
                                [&c.old, &c.new]
                                    .iter()
                                    .any(|row| row.socket == *id && row.decision == Verdict::Block)
                            })
                        });
                        let (fg, bg) = if mismatch { (RED, PALE_RED) } else { (fg, bg) };
                        let active = r.focus.element.as_ref() == Some(id);
                        let number = j * n + i + 1;
                        let stroke = if active {
                            Stroke::new(2_f32, BRAND)
                        } else {
                            Stroke::new(0.6_f32, BORDER)
                        };
                        let response = ui.add_sized(
                            [width, 26.],
                            Button::new(mono(format!("{number:03}")).color(fg))
                                .stroke(stroke)
                                .fill(bg)
                                .corner_radius(4),
                        );
                        if response.clicked() {
                            selected = Some(id.clone());
                        }
                    }
                });
            }
        });
        if let Some(id) = selected
            && let Some(current) = &mut self.current
            && let Err(e) = current.select_element(&id)
        {
            self.error = Some(e.to_string());
        }
        if !p.observed_changes.is_empty() {
            heading(ui, "OBSERVED CHANGES OF ATTACHMENT");
            ui.label(small(READING_GUIDE));
            ui.label(small("The intervals stay separate after allowing for clock error. The exact move time and any technician action are unknown."));
            let source = readings(&r.document.evidence);
            for m in &p.observed_changes {
                detail(
                    ui,
                    &m.endpoint,
                    format!(
                        "{}  →  {}   ·   {}",
                        m.from.port.socket,
                        m.to.port.socket,
                        if m.exclusive_move == Verdict::Clear {
                            "Exclusive attachment verified"
                        } else {
                            "Exclusive attachment unknown"
                        }
                    ),
                );
                detail(ui, "Earlier sighting", sighting(source, &m.from));
                detail(ui, "Later sighting", sighting(source, &m.to));
                ui.add_space(4.);
            }
        }
        if !p.moves.is_empty() {
            heading(ui, "PLANNED MOVE CHECKS");
        }
        for m in &p.moves {
            card().show(ui, |ui| {
                fill(ui);
                ui.horizontal_wrapped(|ui| {
                    ui.label(headline(&m.id, 17.));
                    verdict(ui, m.decision);
                    ui.label(body(format!(
                        "{}  →  {}",
                        m.before.old.socket, m.before.new.socket
                    )));
                    ui.label(small(&m.service));
                });
                let mut phases = vec![("Before", m.before.decision), ("After", m.after.decision)];
                if let Some(check) = &m.reversal {
                    phases.push(("Reversed", check.decision));
                }
                phases.push(("Capacity", m.resources));
                statuses(ui, &phases);
                for (label, note) in move_issues(p, m) {
                    detail(ui, &label, note);
                }
            });
            ui.add_space(6.);
        }
        for group in &p.power {
            for range in &group.windows {
                if let Some(deficit) = range.deficit_w
                    && deficit > 0
                {
                    ui.label(
                        headline(format!("{} · {deficit} W short", group.pool), 16.).color(RED),
                    );
                    detail(ui, "Moves", list(&range.moves));
                    detail(ui, "Owners", list(&range.owners));
                }
            }
        }
        ui.label(small("Use Reports to write and reconcile the workbook. Edited cells cannot become accepted observations."));
    }
    pub(super) fn table(&mut self, ui: &mut Ui) {
        if let (Some(q), Some(page)) = (&self.ledger, self.pages.last()) {
            ui.horizontal_wrapped(|ui| {
                ui.label(body(match page.population {
                    query::Population::Admitted => "Admitted population",
                    query::Population::Empty => "Verified empty population",
                    query::Population::Partial => "Incomplete census",
                    query::Population::Invisible => "Population unavailable",
                    query::Population::Restricted => "Restricted view",
                }));
                verdict(ui, page.decision);
                ui.label(small(
                    "The result covers the pinned query, including rows on other pages.",
                ));
            });
            for gap in &page.gaps {
                ui.label(
                    small(match gap {
                        query::Gap::MovingPageBoundary => {
                            "The controller revision changed between pages."
                        }
                        query::Gap::MissingControllerScope => "The controller scope is incomplete.",
                        query::Gap::MissingRecords => "Expected records are missing.",
                        query::Gap::UnexpectedRecords => {
                            "The returned set includes unexpected records."
                        }
                    })
                    .color(AMBER),
                );
            }
            let number = self.pages.len();
            let mut next = false;
            let mut previous = false;
            ui.horizontal_wrapped(|ui| {
                previous = ui
                    .add_enabled(number > 1, Button::new("Previous"))
                    .clicked();
                ui.label(body(format!(
                    "Page {number}   ·   {} records",
                    page.rows.len()
                )));
                next = ui
                    .add_enabled(page.next.is_some(), Button::new("Next"))
                    .clicked();
            });
            for row in &page.rows {
                ui.add_space(6.);
                card().show(ui, |ui| {
                    fill(ui);
                    ui.label(headline(&row.id, 16.));
                    detail(
                        ui,
                        "Identity",
                        format!(
                            "{} / {} · {}",
                            row.subject.realm, row.subject.object, row.subject.generation
                        ),
                    );
                    for (key, value) in q.question.columns.iter().zip(&row.cells) {
                        let text = match value {
                            query::Cell::Known(v) => query_value(v),
                            query::Cell::Unknown => "Unknown".into(),
                            query::Cell::Conflict(v) => format!("Conflict · {} values", v.len()),
                        };
                        detail(ui, query_field(key), text);
                    }
                });
            }
            if next {
                match query::preview(q, page.next.as_ref()) {
                    Ok(p) => self.pages.push(p),
                    Err(e) => self.error = Some(e.to_string()),
                }
            } else if previous {
                self.pages.pop();
            }
        }
    }
}

fn count_observations(ui: &mut Ui, proof: &query::Proof) {
    let q = &proof.normalized;
    if proof.truncated
        || q.explanation != query::Explanation::Witness
        || !q.columns.contains(&query::Field::Id)
        || !q.columns.contains(&query::Field::InterfaceCount)
        || !matches!(
            &q.filter,
            query::Filter::AtLeast {
                field: query::Field::InterfaceCount,
                ..
            }
        )
    {
        return;
    }
    egui::CollapsingHeader::new("Outcome per observation")
        .default_open(proof.classifications.len() <= 8)
        .show(ui, |ui| {
            for row in &proof.classifications {
                detail(ui, &row.id, count_outcome(row.truth));
            }
        });
}

fn count_outcome(truth: query::Truth) -> &'static str {
    match truth {
        query::Truth::True => "Matched",
        query::Truth::False => "Excluded · below the minimum",
        query::Truth::Unknown => "Unknown · missing interface count",
        query::Truth::Conflict => "Conflict · multiple interface counts",
    }
}

fn query_value(v: &query::Value) -> String {
    match v {
        query::Value::Text(t) => t.clone(),
        query::Value::Number(n) => n.to_string(),
        query::Value::Subject(x) => {
            format!("{} / {} · {}", x.realm, x.object, x.generation)
        }
        query::Value::Interval(w) => {
            format!("[{}, {})", w.start, w.end)
        }
        query::Value::Prefix(v) => {
            format!("{}/{}", v.network, v.length)
        }
        query::Value::OperationalState(v) => v.label().to_string(),
        query::Value::Verdict(v) => v.label().to_string(),
    }
}
fn query_field(key: &query::Field) -> &'static str {
    use query::Field;
    match key {
        Field::Id => "Record",
        Field::Subject => "Subject",
        Field::Realm => "Realm",
        Field::Effective => "Effective period",
        Field::KnownAt => "Known at",
        Field::Site => "Site",
        Field::PeerSite => "Upstream site",
        Field::Speed => "Speed (Mbps)",
        Field::InterfaceCount => "Interface count",
        Field::Prefix => "Prefix",
        Field::Role => "Role",
        Field::Bay => "Bay",
        Field::OperationalState => "Operational state",
        Field::Stage => "Stage",
        Field::Verdict => "Decision",
    }
}
fn query_filter(filter: &query::Filter) -> String {
    use query::Filter::*;
    match filter {
        All => "All records".into(),
        Eq { field, value } => format!("{} = {}", query_field(field), query_value(value)),
        Less { field, value } => format!("{} < {}", query_field(field), query_value(value)),
        AtLeast { field, value } => format!("{} ≥ {}", query_field(field), query_value(value)),
        In { field, values } => format!(
            "{} in ({})",
            query_field(field),
            values
                .iter()
                .map(query_value)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Within { field, network } => format!(
            "{} within {}/{}",
            query_field(field),
            network.network,
            network.length
        ),
        Overlaps { field, interval } => format!(
            "{} overlaps [{}, {})",
            query_field(field),
            interval.start,
            interval.end
        ),
        Related { target } | PathContains { target } => format!(
            "{} {} / {} · {}",
            if matches!(filter, Related { .. }) {
                "Related to"
            } else {
                "Path includes"
            },
            target.realm,
            target.object,
            target.generation
        ),
        And(terms) | Or(terms) => {
            format!(
                "({})",
                terms.iter().map(query_filter).collect::<Vec<_>>().join(
                    if matches!(filter, And(_)) {
                        " AND "
                    } else {
                        " OR "
                    }
                )
            )
        }
        Not(inner) => format!("NOT ({})", query_filter(inner)),
    }
}
fn cohort(ui: &mut Ui, c: &cohorts::Report) {
    ui.label(body(
        "Each capture is interpreted twice. Compare along one axis at a time.",
    ));
    for row in c.cells.chunks(2) {
        ui.add_space(6.);
        ui.columns(2, |cols| {
            for (v, u) in row.iter().zip(cols) {
                card().show(u, |ui| {
                    fill(ui);
                    ui.label(headline(
                        format!("{}   ·   Reader {:?}", v.root.id, v.reader),
                        17.,
                    ));
                    detail(ui, "Coverage", format!("{:?}", v.coverage));
                    detail(
                        ui,
                        "Count",
                        format!(
                            "{} to {}",
                            v.count_lower,
                            v.count_upper.map_or("unknown".into(), |n| n.to_string())
                        ),
                    );
                    detail(
                        ui,
                        "Necessary identities",
                        v.population.lower.len().to_string(),
                    );
                });
            }
        });
    }
    for v in &c.comparisons {
        ui.add_space(6.);
        ui.label(headline(format!("{}  →  {}", v.from, v.to), 16.));
        ui.label(body(format!(
            "{} definite losses   ·   {} to investigate   ·   {} feasible losses",
            v.losses.definite.len(),
            v.losses.investigate.len(),
            v.losses.feasible.len()
        )));
        for d in v.changes.iter().take(5) {
            detail(
                ui,
                &d.key.id,
                if d.left {
                    "Left cohort"
                } else if d.entered {
                    "Newly selected"
                } else if d.lost_check {
                    "Check lost"
                } else if d.changed_control {
                    "Control changed"
                } else if d.changed_outcome {
                    "Outcome changed"
                } else {
                    "Review evidence"
                },
            );
        }
    }
}
fn timeline(ui: &mut Ui, t: &transition::Report) {
    ui.add_space(6.);
    card().show(ui, |ui| {
        fill(ui);
        statuses(
            ui,
            &[
                ("First cut", t.initial),
                ("Final cut", t.terminal),
                ("Continuous", t.continuous),
                ("Actual delivery", t.actual_delivery),
            ],
        );
        detail(ui, "Schedules evaluated", t.coverage.schedules.to_string());
        if t.coverage.histories > 0 {
            detail(
                ui,
                "Timed passages evaluated",
                t.coverage.histories.to_string(),
            );
        } else if t.witness.is_some() {
            ui.label(small(
                "An individual state already shows a violation. No timed passage was needed.",
            ));
        }
        if let Some(w) = &t.witness {
            heading(ui, "VIOLATING HISTORY");
            let event = match w.kind {
                transition::Violation::Checkpoint => "A required checkpoint permits passage",
                transition::Violation::StaticCut => "All gates permit passage",
                transition::Violation::InFlight => "A packet can pass as the gates change",
                transition::Violation::BoundaryInFlight => "A packet already in flight can pass",
            };
            ui.label(headline(format!("{event} · tick {}", w.tick), 18.).color(RED));
            for point in &w.passages {
                detail(ui, &point.gate, format!("Passed at tick {}", point.tick));
            }
        }
        for gap in &t.coverage.gaps {
            ui.label(body(gap).color(AMBER));
        }
    });
    heading(ui, "ORDERED CHANGES");
    for step in &t.timeline {
        ui.horizontal_wrapped(|ui| {
            ui.label(mono(format!("t{:>3}", step.tick)));
            verdict(
                ui,
                if step.isolated {
                    Verdict::Clear
                } else {
                    Verdict::Block
                },
            );
            ui.label(body(&step.event));
            ui.label(small(format!("Permitting gates · {}", list(&step.permits))));
        });
    }
    ui.label(small("Each row describes that instant. A packet may have crossed a previous gate at an earlier instant."));
}
fn check_label(d: &waves::CheckDiagnostic<'_>) -> String {
    use waves::CheckStatus::*;
    let phase = match d.expected_phase.unwrap_or(d.phase) {
        waves::Phase::Before => "Precheck",
        waves::Phase::Candidate => "Postcheck",
        waves::Phase::Recovery => "Recovery check",
    };
    let status = match d.status {
        Passed => "passed",
        Duplicate => "passed · duplicate delivery",
        Failed => "failed",
        Missing => "missing",
        Conflicting => "has a conflicting receipt ID",
        Mismatched => "mismatched",
        Late => "late",
        Unverified => "unverified",
    };
    let mut text = format!("{phase} {status} for {}", d.checkpoint);
    if let (Some(id), Some(at), Some(received)) = (d.receipt_id, d.at, d.received_at) {
        text.push_str(&format!(
            " · receipt {id} at tick {at} · received at tick {received}"
        ));
    }
    if matches!(d.status, Conflicting | Mismatched)
        && let Some(observer) = d.reported_observer
    {
        text.push_str(&format!(
            " · reported {:?} by {observer} · operation {}",
            d.phase,
            d.reported_operation.unwrap_or("none")
        ));
    }
    if !d.repeat_received_at.is_empty() {
        let ticks = d
            .repeat_received_at
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>();
        text.push_str(&format!(" · repeated at {}", ticks.join(", ")));
    }
    format!("{text}. {}", d.reason)
}

fn check_summary(d: &waves::CheckDiagnostic<'_>) -> String {
    let mut summary = check_label(d);
    if d.status == waves::CheckStatus::Failed
        && let Some(timing) = &d.timing_reason
        && d.timing != Some(waves::CheckTiming::Timely)
    {
        summary.push(' ');
        summary.push_str(timing);
    }
    summary
}

fn check_identifiers(ui: &mut Ui, d: &waves::CheckDiagnostic<'_>) {
    use waves::CheckStatus::{Conflicting, Mismatched, Unverified};
    if !matches!(d.status, Conflicting | Mismatched | Unverified) {
        return;
    }
    let compare = |ui: &mut Ui, name: &str, expected: &str, reported: &str| {
        detail(
            ui,
            name,
            format!("Expected {expected} · reported {reported}"),
        );
    };
    if let Some(observer) = d.reported_observer {
        compare(ui, "Observer", d.expected_observer, observer);
    }
    if let Some(expected) = d.expected_phase {
        compare(
            ui,
            "Phase",
            &format!("{expected:?}"),
            &format!("{:?}", d.phase),
        );
        compare(
            ui,
            "Operation",
            d.expected_operation.unwrap_or("none"),
            d.reported_operation.unwrap_or("none"),
        );
    }
    if let Some(reported) = d.reported_scope {
        let expected = d.expected_scope;
        for (name, left, right) in [
            ("Change", &expected.change, &reported.change),
            ("Workflow", &expected.workflow, &reported.workflow),
            ("Controller", &expected.controller, &reported.controller),
            ("Target", &expected.target, &reported.target),
            ("Owner", &expected.owner, &reported.owner),
        ] {
            if left != right {
                compare(ui, name, left, right);
            }
        }
        if expected.epoch != reported.epoch {
            compare(
                ui,
                "Epoch",
                &expected.epoch.to_string(),
                &reported.epoch.to_string(),
            );
        }
    }
    if let (Some(expected), Some(reported)) = (d.expected_result, d.reported_result)
        && expected != reported
    {
        detail(ui, "Expected result", expected);
        detail(ui, "Reported result", reported);
    }
    if let Some(content) = &d.receipt_content {
        detail(ui, "Receipt fingerprint", content);
    }
}

// Both standalone waves and assessed receipts use this card. A workflow
// failure remains visible even when the latest independent measurement passed.
fn step_reason(
    w: &waves::Report,
    step: &waves::StepResult,
    checks: &[waves::CheckDiagnostic<'_>],
) -> Option<String> {
    let mut relevant = checks.iter().filter(|d| d.step == step.id);
    if step.decision == Verdict::Clear {
        return relevant
            .find(|d| d.status == waves::CheckStatus::Duplicate)
            .map(check_summary);
    }
    if let Some(fail) = relevant.clone().find(|d| d.verdict == Verdict::Block) {
        return Some(check_summary(fail));
    }
    if let Some(conflict) = step
        .checkpoints
        .iter()
        .rev()
        .find(|c| !c.contradictory_evidence.is_empty())
    {
        return Some(format!(
            "Conflicting evidence at {} · {}",
            conflict.id,
            list(&conflict.contradictory_evidence)
        ));
    }
    if step.decision == Verdict::Hold
        && let Some(gap) = relevant.find(|d| d.verdict == Verdict::Hold)
    {
        return Some(check_summary(gap));
    }
    let evidence = w
        .findings
        .iter()
        .filter(|f| f.subject == step.id && f.verdict == step.decision);
    let chosen = evidence
        .clone()
        .find(|f| {
            matches!(
                f.stage.as_str(),
                "observation" | "recovery" | "Continuation"
            )
        })
        .or_else(|| evidence.into_iter().next())?;
    Some(chosen.reason.clone())
}

fn history(ui: &mut Ui, w: &waves::Report) {
    detail(ui, "Through tick", w.as_of.to_string());
    let checks = w.check_diagnostics();
    let mut ordered = w.steps.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|s| {
        (
            s.recovery.is_none(),
            s.decision == Verdict::Clear,
            !s.paused_by.is_empty(),
        )
    });
    for step in ordered {
        ui.add_space(7.);
        card().show(ui, |ui| {
            fill(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(headline(&step.id, 19.));
                verdict(ui, step.decision);
                ui.label(small(&step.target));
            });
            statuses(
                ui,
                &[
                    ("Reported", step.reported),
                    ("Installed", step.installed),
                    ("Measured", step.measured),
                    ("Accepted", step.accepted),
                ],
            );
            if let Some(reason)=step_reason(w,step,&checks) {
                ui.add_space(4.);
                ui.label(body(reason).color(tone(step.decision).0));
            }
            if !step.paused_by.is_empty() {
                detail(ui, "Paused by", list(&step.paused_by));
            }
            if let Some(v) = &step.recovery {
                heading(ui, "RECOVERY EVIDENCE");
                statuses(
                    ui,
                    &[
                        ("Configuration", v.configuration),
                        ("Service", v.service),
                        ("Observed", v.observed),
                        ("Sustained", v.sustained),
                    ],
                );
                if !v.reopened_by.is_empty() {
                    detail(ui, "Later effects", list(&v.reopened_by));
                }
                if let Some(status)=v.incident {
                    match status {
                        twin_compare::waves::Incident::Open => { ui.label(body("Existing incident remains open.").color(RED)); }
                        twin_compare::waves::Incident::RecoveredForInterval => { ui.label(body("Existing incident recovered for the verified interval only.")); }
                    }
                }
                if let Some([a,b])=v.joint_interval { detail(ui,"Joint evidence",format!("Ticks {a}–{b}")); }
                else {ui.label(body("Installation and service observations have no common interval."));}
            }
            egui::CollapsingHeader::new("Checkpoint evidence")
                .id_salt(("checkpoint", &step.id))
                .show(ui, |ui| {
                    for check in checks.iter().filter(|d| d.step == step.id) {
                        ui.horizontal_wrapped(|ui| {
                            verdict(ui,check.verdict);
                            ui.label(body(check_label(check)));
                        });
                        if let Some(outcome) = check.receipt_outcome {
                            detail(ui,"Stated outcome",outcome.label());
                        }
                        check_identifiers(ui,check);
                        if let Some(timing) = &check.timing_reason && !check.reason.contains(timing.as_str()) {
                            detail(ui,"Timing",timing);
                        }
                        if let (Some(at), Some(received)) = (check.checkpoint_at, check.checkpoint_received_at) {
                            detail(ui,"Measurement",format!("Ended at tick {at} · received at tick {received} · step deadline {}",check.deadline));
                        }
                        if !check.next.is_empty() {
                            detail(ui,"Next check",check.next);
                        }
                        ui.add_space(4.);
                    }
                    for c in &step.checkpoints {
                        if !c.contradictory_evidence.is_empty(){
                            detail(ui,"Overlapping evidence",list(&c.contradictory_evidence));
                        }
                        if let Some(value)=c.check_receipt {
                            ui.horizontal_wrapped(|ui|{
                                ui.label(body(format!("{:?} workflow check",c.phase)));
                                verdict(ui,value);
                                ui.label(small(list(&c.check_receipt_ids)));
                            });
                        }
                        detail(ui, &c.id, format!("Tick {}   ·   {:?}", c.at, c.phase));
                        if !c.installation_usable || !c.service_usable {
                            ui.label(body("Check the observer, scope and sample timing before using this checkpoint."));
                            if let Some(t) = c.last_effect_at {detail(ui, "Last effective action or fence",format!("Tick {t}"));}
                        }
                        for t in c.checks.iter().filter_map(|check|check.comparison.as_ref()){
                            detail(ui,&t.operation,format!("Service forecast {}   ·   observed {}   ·   agreement {}",t.forecast.label(),t.observed.label(),t.agrees.label()));
                            detail(ui,"Path",format!("Expected {}   ·   observed {}",t.expected_path,t.observed_path.as_deref().unwrap_or("unavailable")));
                        }
                        for peer in &c.installations {
                            detail(
                                ui,
                                &peer.peer,
                                format!(
                                    "Expected {}   ·   {}",
                                    peer.expected,
                                    peer.verdict.label()
                                ),
                            );
                        }
                        statuses(
                            ui,
                            &[
                                ("Installed", c.installed),
                                ("Service", c.service),
                                ("Acceptance", c.accepted),
                            ],
                        );
                    }
                });
        });
    }
}
fn service_history(ui: &mut Ui, history: &twin_compare::continuity::Report) {
    if let Some(last) = history.rows.last() {
        heading(ui, "LATEST REVIEW");
        card().show(ui, |ui| {
            fill(ui);
            for row in history.rows.iter().filter(|row| row.event == last.event) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(headline(&row.service, 17.));
                    verdict(ui, row.decision);
                    ui.label(small(&row.reason));
                });
            }
        });
    }
    let mut event = None;
    for row in &history.rows {
        if event != Some(&row.event) {
            ui.add_space(5.);
            heading(ui, &format!("TICK {}    /    {}", row.at, row.event));
            event = Some(&row.event);
        }
        card().show(ui, |ui| {
            fill(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(headline(&row.service, 18.));
                verdict(ui, row.decision);
                ui.label(small(format!("Generation {}", row.generation)));
                if row.reusable {
                    ui.label(caption("VERIFIED PRIOR RESULT").color(BRAND));
                }
            });
            ui.label(body(&row.reason));
            if let Some(previous) = &row.completion {
                ui.horizontal_wrapped(|ui| {
                    ui.label(small(format!(
                        "Completed at {}  ·  {}",
                        previous.observed_at, previous.event
                    )));
                    ui.label(mono(ellipsis(&previous.result, 18)))
                        .on_hover_text(&previous.result);
                });
            }
            if !row.changed.is_empty() {
                detail(ui, "Changed", list(&row.changed));
            }
            if !row.affected.is_empty() {
                detail(ui, "Affected", list(&row.affected));
            }
            egui::CollapsingHeader::new("Review and dependencies")
                .id_salt(("service", &row.event, &row.service))
                .show(ui, |ui| {
                    statuses(
                        ui,
                        &[
                            ("Technical", row.technical),
                            ("Dependencies", row.dependencies),
                            ("Current", row.current),
                            ("Approval", row.approval),
                        ],
                    );
                    detail(ui, "Members", list(&row.members));
                    if !row.stale.is_empty() {
                        detail(ui, "Stale decisions", list(&row.stale));
                    }
                    detail(ui, "Technical record", &row.record);
                    detail(ui, "Review eligibility", row.eligibility.label());
                    for prior in &row.history {
                        detail(
                            ui,
                            &prior.event,
                            format!(
                                "Tick {}   ·   {}   ·   {}",
                                prior.at,
                                prior.verdict.label(),
                                prior.result
                            ),
                        );
                        for step in &prior.steps {
                            ui.label(body(&step.step));
                            statuses(
                                ui,
                                &[
                                    ("Reported", step.reported),
                                    ("Installed", step.installed),
                                    ("Service", step.service),
                                    ("Accepted", step.accepted),
                                ],
                            );
                            for f in &step.failed_workflow_checks {
                                detail(
                                    ui,
                                    "Failed workflow check",
                                    format!(
                                        "{} on {}   ·   received at {}",
                                        f.id,
                                        f.checkpoint,
                                        f.received_at.unwrap_or(f.at)
                                    ),
                                );
                            }
                            if let Some(detail_row) = &step.transaction {
                                detail(
                                    ui,
                                    &detail_row.operation,
                                    format!(
                                        "Checkpoint {}   ·   expected subject {}   ·   service {}",
                                        detail_row.checkpoint,
                                        detail_row.subject,
                                        detail_row.service.label()
                                    ),
                                );
                            }
                        }
                    }
                    if let Some(previous) = &row.completion {
                        detail(ui, "Recorded result", &previous.result);
                        detail(ui, "Checkpoints", list(&previous.checkpoints));
                    }
                });
        });
        ui.add_space(5.);
    }
}

pub(super) fn investigation(ui: &mut Ui, g: &twin_compare::guide::Report) {
    ui.label(body(&g.symptom));
    if !g.required_steps.is_empty() {
        detail(ui, "Required checks", list(&g.required_steps));
        let available = g
            .required_steps
            .iter()
            .filter(|id| g.ranked.iter().any(|r| r.step == **id))
            .count();
        ui.label(small(format!("{} of {} required checks are eligible at this cut. A shorter selection cannot satisfy this plan.",available,g.required_steps.len())));
    }
    if let Some(ticket) = &g.receipt {
        detail(ui, "Local ticket reference", &ticket.ticket.reference);
    }
    if let Some(q) = &g.next {
        ui.add_space(6.);
        card().show(ui, |ui| {
            fill(ui);
            heading(ui, "RECOMMENDED EVIDENCE");
            ui.label(headline(&q.operation, 17.));
            detail(ui, "Subject", &q.subject);
            if let Some(owner) = &q.owner {
                detail(ui, "Owner", owner);
            }
            if let Some(n) = q.separates {
                detail(ui, "Outcomes distinguished", n.to_string());
            }
            if let Some(check) = &q.local_check {
                ui.label(body(&check.stated_need));
            }
            ui.label(small("The investigation stops here. No request is sent."));
        });
    }
    heading(ui, "PROCEDURE");
    for step in &g.steps {
        ui.horizontal_wrapped(|ui| {
            ui.label(mono(&step.step));
            ui.label(body(format!("{:?}", step.branch)));
            ui.label(small(format!("{:?}", step.stop)));
        });
        ui.label(body(&step.question));
        if !step.evidence.is_empty() {
            detail(ui, "Evidence", list(&step.evidence));
        }
        ui.separator();
    }
}
pub(super) fn secondary(ui: &mut Ui, v: &EventResult) {
    ui.add_space(6.);
    card().show(ui,|ui|{
        fill(ui);
        match v{
            EventResult::Sent(e)=>{
                ui.label(headline("Handover reconciled",21.).color(BRAND));
                detail(ui,"Report scope",if e.limited{"Limited recipient"}else{"Full operator view"});
                detail(ui,"Audience",&e.audience);
                detail(ui,"Grant version",e.version.to_string());
                detail(ui,"Visible records",format!("{} findings · {} sockets · {} observations",e.rows,e.sockets,e.observations));
                if let Some(total) = e.membership_total {
                    detail(ui,"Permitted membership count",total.to_string());
                    ui.label(small("Count only. No source rows are included."));
                } else {
                    detail(ui,"Recipient ledger",format!("{} inventory rows · {} memberships",e.inventory_rows,e.membership_rows));
                }
                heading(ui,"KEEP THIS RECEIPT SEPARATELY");
                ui.add(Label::new(mono(&e.receipt)).wrap().selectable(true));
                if action(ui,"Copy receipt",false).clicked(){ui.ctx().copy_text(e.receipt.clone());}
                ui.label(small("This local reference checks report consistency. It is not an access credential."));
            }
            EventResult::Content(d,received)=>{
                ui.label(headline(if received.is_some(){"Verified report"}else{"Sender preview"},21.));
                if let Some(tick)=received {
                    detail(ui,"Verified at recipient tick",tick.to_string());
                    ui.label(small("This is the last accepted report. A later request cannot renew its grant."));
                }
                let r=&d.report;
                detail(ui,"Scope",&r.scope_label);
                if let Some(t)=&r.transition {
                    statuses(ui,&[("Checkpoints",t.checkpoints),("Continuous",t.continuous),("Actual delivery",t.actual_delivery)]);
                }
                detail(ui,"Audience",&r.permit.audience);
                if let Some(v)=r.decision{verdict(ui,v);}else{ui.label(body("Only this permitted view was produced. The overall result is unavailable."));}
                if let Some(t)=&r.ticket{detail(ui,"Local reference",t);}
                if let Some(p)=&r.ledger{ledger_view(ui,p);}
                if let Some(total)=r.membership_total {membership_count(ui,total,false);}
                if let Some(f)=&r.focus{
                    detail(ui,"Selected finding",&f.finding);
                    if let Some(e)=&f.element{detail(ui,"Selected element",e);}
                    detail(ui,"Direction",format!("{:?}",f.direction));
                    if let Some(phase)=f.phase {detail(ui,"Grid phase",format!("{phase:?}"));}
                    detail(ui,"Map",&f.map);
                    detail(ui,"Result revision",&f.revision);
                }
                if let Some(s)=&r.next{detail(ui,"Next",s);}
                for f in &r.rows{
                    ui.horizontal_wrapped(|ui|{verdict(ui,f.verdict);ui.label(body(&f.subject));ui.label(small(&f.stage));});
                    ui.label(body(&f.reason));
                }
                if let Some(book)=&d.workbook{
                    heading(ui,"WORKBOOK CONTENTS");
                    detail(ui,"Sockets",r.sockets.to_string());detail(ui,"Observations",r.observations.to_string());
                    for (title,sheet) in [("Sockets",&book.sockets),("Observations",&book.observations)]{
                        egui::CollapsingHeader::new(title).default_open(true).show(ui,|ui|{
                            crate::accessibility::region(ScrollArea::horizontal().id_salt(("sheet",title)).show(ui,|ui|{
                                Grid::new(("table",title)).striped(true).spacing([14.,6.]).show(ui,|ui|{
                                    for h in &sheet.columns{ui.label(caption(h));}ui.end_row();
                                    for row in &sheet.rows{
                                        for value in row{ui.label(mono(ellipsis(value,36))).on_hover_text(value);}
                                        ui.end_row();
                                    }
                                });
                            }),ui,"Inventory cells");
                        });
                    }
                }
                ui.label(small("Report only. No state or action is imported from this handover."));
            }
            EventResult::Sheet(s)=>{
                ui.label(headline(if s.matches{"Every permitted cell matches"}else{"The proposed workbook differs"},21.));
                detail(ui,"Sockets",format!("{} expected · {} supplied",s.expected_sockets,s.supplied_sockets));
                detail(ui,"Observations",format!("{} expected · {} supplied",s.expected_observations,s.supplied_observations));
                detail(ui,"Cells checked",s.permitted_cells.to_string());
                detail(ui,"Changed cells",s.changed_cells.to_string());
                if !s.missing_sockets.is_empty(){detail(ui,"Missing references",list(&s.missing_sockets));}
                detail(ui,"Unexpected references",s.unexpected_sockets.to_string());
                for change in &s.examples{ui.label(small(change));}
                ui.label(body("This is a proposed report. The saved case remains unchanged."));
            }
            EventResult::Measured(m,_)=>{
                ui.label(headline("Evidence and continuation",21.));
                statuses(ui,&[("Technical proposal",m.proposal),("Prior review",m.prior_approval),("Proposal eligibility",m.proposal_eligible),("Continuation",m.decision)]);
                for check in m.comparison.iter().filter(|v|v.installation!=Verdict::Clear||(v.phase==waves::Phase::Candidate && v.agrees!=Verdict::Clear)||v.service!=Verdict::Clear){
                    detail(ui,&check.checkpoint,&check.next);
                }
                history(ui,&m.review);
            }
            EventResult::Replayed(r)=>{
                ui.label(headline("Successor investigation",21.));
                detail(ui,"Retained",list(&r.retained));
                detail(ui,"Revisited",list(&r.revisited));
                investigation(ui,&r.current);
            }
            _=>{}
        }
    });
}

fn membership_count(ui: &mut Ui, total: twin_compare::ledger::MembershipTotal, local: bool) {
    let label = if total.label.is_some() {
        "Permitted memberships"
    } else {
        "Derived count"
    };
    detail(ui, label, total.value.to_string());
    if local {
        ui.label(headline("Private operator view", 13.).color(AMBER));
        ui.label(small("Only the count goes to the recipient. This screen can show member IDs. Keep screenshots private."));
    } else {
        ui.label(small(
            "This recipient result includes only the permitted count. Original rows are withheld.",
        ));
    }
}
fn ledger_view(ui: &mut Ui, view: &twin_compare::ledger::Projection) {
    detail(ui, "Audience", &view.audience);
    detail(ui, "Selector", &view.selector);
    detail(ui, "Recipient case", &view.local_case);
    for (name, rows) in [
        ("Inventory", &view.inventory),
        ("Membership", &view.membership),
    ] {
        heading(ui, &format!("{name} · {} rows", rows.len()));
        for entry in rows {
            ui.horizontal_wrapped(|ui| {
                ui.label(mono(&entry.row));
                ui.label(body(&entry.subject));
                ui.label(headline(
                    entry
                        .value
                        .clone()
                        .unwrap_or_else(|| format!("{:?}", entry.state)),
                    15.,
                ));
                ui.label(small(&entry.locator));
            });
        }
    }
    inline_hash(ui, &view.result_revision);
}
fn inline_hash(ui: &mut Ui, id: &str) {
    ui.add(Label::new(mono(id)).wrap().selectable(true));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_count_filter_and_observation_labels_distinguish_missing_from_excluded() {
        let input = query::interface_count_example(10).unwrap();
        assert_eq!(query_filter(&input.question.filter), "Interface count ≥ 10");
        let proof = query::evaluate(&input).unwrap().proof;
        let labels = proof
            .classifications
            .iter()
            .map(|row| (row.id.as_str(), count_outcome(row.truth)))
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            [
                ("obs-a", "Excluded · below the minimum"),
                ("obs-b", "Matched"),
                ("obs-c", "Unknown · missing interface count"),
            ]
        );
    }

    #[test]
    fn offered_move_matches_the_exact_socket_and_phase_or_stays_unresolved() {
        use physical::Phase::*;
        let mut p = physical::evaluate(&physical::example("baseline").unwrap()).unwrap();
        assert_eq!(
            matching_move(&p, "port-050", After),
            Some("ph-after-move-2")
        );
        assert_eq!(
            matching_move(&p, "port-002", Before),
            Some("ph-before-move-2")
        );
        assert_eq!(matching_move(&p, "port-050", Reversed), None);
        assert_eq!(matching_move(&p, "port-052", After), None);
        let mut ambiguous = p.moves.iter().find(|m| m.id == "move-2").unwrap().clone();
        ambiguous.id = "another-move".into();
        p.moves.push(ambiguous);
        assert_eq!(matching_move(&p, "port-050", After), None);
    }
    #[test]
    fn reverse_sightings_keep_their_actual_times_and_phase_labels() {
        let mut input = physical::example("observed-reverse").unwrap();
        for r in &mut input.readings {
            match r.id.as_str() {
                "read-50-After" => r.skew = 2,
                "read-2-Before" => r.skew = 3,
                _ => {}
            }
        }
        let p = physical::evaluate(&input).unwrap();
        let change = p
            .observed_changes
            .iter()
            .find(|m| m.endpoint == "meter-v3")
            .unwrap();
        let evidence = Evidence::Physical(Box::new(input));
        let source = readings(&evidence);
        assert_eq!(
            sighting(source, &change.from),
            "port-050 · phase After · [80, 110) UTC seconds · clock error ±2 s · obs-50-After-0"
        );
        assert_eq!(
            sighting(source, &change.to),
            "port-002 · phase Before · [120, 150) UTC seconds · clock error ±3 s · obs-2-Before-0"
        );
        let before = &p.sockets[1].phase_states[0];
        assert_eq!(
            phase_reading(source, before),
            "read-2-Before · [120, 150) UTC seconds · clock error ±3 s"
        );
        assert!(phase_reading(&[], before).contains("clock error unknown"));
        assert!(
            phase_reading(source, &p.sockets[1].phase_states[2]).contains("No reading supplied")
        );
    }

    #[test]
    fn mismatches_stay_with_each_planned_phase_and_socket() {
        let mut input = physical::example("reversal").unwrap();
        for o in &mut input.observations {
            if o.endpoint == "terminal-v1" {
                o.endpoint = format!("other-{}", o.id);
            }
        }
        let p = physical::evaluate(&input).unwrap();
        let notes = move_issues(&p, &p.moves[0]);
        for (phase, socket, observed) in [
            ("Before", "port-001", "other-obs-1-Before-1"),
            ("After", "port-049", "other-obs-49-After-1"),
            ("Reversed", "port-001", "other-obs-1-Reversed-1"),
        ] {
            let expected = (
                format!("{phase} · {socket} · Failed"),
                format!("Missing from reading · terminal-v1  ·  Unexpected · {observed}"),
            );
            assert!(notes.contains(&expected), "{notes:?}");
        }
        assert!(move_issues(&p, &p.moves[1]).is_empty());
    }

    #[test]
    fn missing_and_disputed_readings_do_not_establish_vacancy() {
        let mut input = physical::example("reversal-open").unwrap();
        input
            .observations
            .iter_mut()
            .find(|o| o.id == "obs-50-After-0")
            .unwrap()
            .witness = "source-read-50-After".into();
        let p = physical::evaluate(&input).unwrap();
        let notes = move_issues(&p, &p.moves[0]);
        assert!(notes.contains(&(
            "Reversed · port-049 · Unverified".into(),
            "Unobserved. Obtain a reading for this phase.".into()
        )));
        assert!(notes.contains(&(
            "Reversed · port-001 · Tests".into(),
            "Far end unverified  ·  Service unverified".into()
        )));
        let disputed = move_issues(&p, &p.moves[1]);
        assert!(disputed.contains(&(
            "After · port-050 · Unverified".into(),
            "Disputed reading. Reconcile the socket evidence.".into()
        )));
        assert!(
            disputed
                .iter()
                .all(|(label, _)| !label.contains("Reversed"))
        );
    }

    #[test]
    fn partial_census_cannot_confirm_a_missing_endpoint() {
        let mut input = physical::example("baseline").unwrap();
        input
            .readings
            .iter_mut()
            .find(|r| r.id == "read-2-Before")
            .unwrap()
            .coverage = physical::Coverage::Partial;
        input.observations.retain(|o| o.reading != "read-2-Before");
        let p = physical::evaluate(&input).unwrap();
        let notes = move_issues(&p, &p.moves[1]);
        assert!(
            notes
                .iter()
                .any(|(label, note)| label == "Before · port-002 · Unverified"
                    && note.contains("Expected but unverified · meter-v3")
                    && !note.contains("Missing"))
        );
    }

    #[test]
    fn the_closed_card_explains_a_failed_precheck_even_after_a_later_success() {
        let w = waves::evaluate(&waves::example("check-before-failed").unwrap()).unwrap();
        let pilot = w.steps.iter().find(|s| s.id == "pilot").unwrap();
        assert_eq!(
            (
                pilot.reported,
                pilot.installed,
                pilot.measured,
                pilot.accepted
            ),
            (
                Verdict::Clear,
                Verdict::Clear,
                Verdict::Clear,
                Verdict::Clear
            )
        );
        let checks = w.check_diagnostics();
        let reason = step_reason(&w, pilot, &checks).unwrap();
        assert!(reason.contains("Precheck failed") && reason.contains("pilot-before-check"));
        let independent = w.steps.iter().find(|s| s.id == "independent").unwrap();
        assert_eq!(step_reason(&w, independent, &checks), None);
    }

    #[test]
    fn receipt_cards_distinguish_standalone_and_assessed_checks() {
        let proposal = change::evaluate(&change::example("reviewed-checks").unwrap()).unwrap();
        for (case, text, tick) in [
            ("check-late", "Precheck late", "issued by tick 11"),
            ("check-duplicate", "duplicate delivery", "repeated at 90"),
            (
                "check-conflict",
                "conflicting receipt ID",
                "pilot-before-check",
            ),
        ] {
            let standalone = waves::evaluate(&waves::example(case).unwrap()).unwrap();
            let form = change::measurement_form(&proposal, case).unwrap();
            let measured = change::measure(&proposal, &form).unwrap();
            for w in [&standalone, &measured] {
                let pilot = w.steps.iter().find(|s| s.id == "pilot").unwrap();
                let reason = step_reason(w, pilot, &w.check_diagnostics()).unwrap();
                assert!(
                    reason.contains(text) && reason.contains(tick),
                    "{case} / {reason}"
                );
            }
        }
        let mut form = change::measurement_form(&proposal, "check-clean").unwrap();
        let after = form
            .check_receipts
            .iter_mut()
            .find(|r| r.phase == waves::Phase::Candidate)
            .unwrap();
        after.observer = "different-observer".into();
        let measured = change::measure(&proposal, &form).unwrap();
        let pilot = measured.steps.iter().find(|s| s.id == "pilot").unwrap();
        let reason = step_reason(&measured, pilot, &measured.check_diagnostics()).unwrap();
        assert!(reason.contains("Postcheck mismatched") && reason.contains("observer"));
        form.check_receipts
            .retain(|r| r.phase == waves::Phase::Before);
        let measured = change::measure(&proposal, &form).unwrap();
        let pilot = measured.steps.iter().find(|s| s.id == "pilot").unwrap();
        let reason = step_reason(&measured, pilot, &measured.check_diagnostics()).unwrap();
        assert!(reason.contains("Postcheck missing") && reason.contains("tick 100"));
    }

    #[test]
    fn same_clock_conflicts_show_the_reported_phase_observer_and_operation() {
        let proposal = change::evaluate(&change::example("reviewed-checks").unwrap()).unwrap();
        for (field, actual) in [
            ("observer", "other-reader"),
            ("phase", "reported Candidate"),
            ("operation", "other-operation"),
        ] {
            let mut form = change::measurement_form(&proposal, "check-clean").unwrap();
            let mut second = form
                .check_receipts
                .iter()
                .find(|r| r.phase == waves::Phase::Before)
                .unwrap()
                .clone();
            match field {
                "observer" => second.observer = "other-reader".into(),
                "phase" => second.phase = waves::Phase::Candidate,
                _ => second.operation = Some("other-operation".into()),
            }
            form.check_receipts.push(second);
            for report in [
                waves::evaluate(&form).unwrap(),
                change::measure(&proposal, &form).unwrap(),
            ] {
                let checks = report.check_diagnostics();
                let conflicts: Vec<_> = checks
                    .iter()
                    .filter(|d| d.status == waves::CheckStatus::Conflicting)
                    .map(check_summary)
                    .collect();
                assert_eq!(conflicts.len(), 2);
                assert_ne!(conflicts[0], conflicts[1]);
                assert!(
                    conflicts
                        .iter()
                        .any(|s| s.contains("reported Before by workload-reader"))
                );
                assert!(conflicts.iter().any(|s| s.contains(actual)));
                assert!(
                    conflicts
                        .iter()
                        .all(|s| s.contains("Precheck") && s.contains(field))
                );
            }
        }
    }

    #[test]
    fn failed_checks_explain_their_independent_ordering_uncertainty() {
        let mut data = waves::example("check-before-failed").unwrap();
        data.receipts.retain(|r| r.step != "pilot");
        let w = waves::evaluate(&data).unwrap();
        let pilot = w.steps.iter().find(|s| s.id == "pilot").unwrap();
        let reason = step_reason(&w, pilot, &w.check_diagnostics()).unwrap();
        assert!(reason.contains("Precheck failed") && reason.contains("order is unproven"));
        assert_eq!(pilot.decision, Verdict::Block);
    }
}
