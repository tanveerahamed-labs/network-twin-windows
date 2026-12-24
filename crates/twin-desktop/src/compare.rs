//! Native Compare workspace. Reading, replay and file writes own separate
//! cancellable jobs. A superseded result cannot become a new handover.
use super::*;
use std::sync::mpsc::TryRecvError;
use twin_compare::{
    Verdict,
    case::{Analysis, Direction, Evidence, Study},
    handoff::{Audience as Scope, Delivery},
    query, waves,
};
use twin_runtime::compare::{self, Review};
mod views;
use views::{caption_for, explain, verdict};

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    #[default]
    Summary,
    Findings,
    Investigation,
    Table,
}
pub(super) enum Route {
    Stay,
    Extend,
    Explain,
    Evidence,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sample(&'static str);

impl Sample {
    fn initial(plan: &waves::Forecast) -> Self {
        match plan.steps.iter().find(|step| step.id == "pilot") {
            Some(step) if step.known_incident => Self("failed-restoration"),
            Some(step) if step.require_check_receipts => Self("check-before-failed"),
            _ => Self("late-effect"),
        }
    }

    fn filename(self) -> String {
        format!("observations-{}.json", self.0)
    }

    fn saved(self, path: &std::path::Path) -> String {
        format!(
            "Saved synthetic sample “{}” ({}) as {}. Choose Assess receipts to review it.",
            caption_for(self.0),
            self.0,
            path.file_name().unwrap_or_default().to_string_lossy()
        )
    }

    fn hint(self, plan: &waves::Forecast) -> Option<&'static str> {
        let pilot = plan.steps.iter().find(|step| step.id == "pilot")?;
        if pilot.known_incident && self.0 != "failed-restoration" {
            Some("This plan records a known incident. Select Failed restoration for this pilot.")
        } else if !pilot.known_incident && self.0 == "failed-restoration" {
            Some("Failed restoration needs a known incident. Save the Known incident case first.")
        } else if pilot.require_check_receipts && !self.0.starts_with("check-") {
            Some(
                "This sample omits required pilot checks. Try Failed precheck or Verified checks to include them.",
            )
        } else {
            None
        }
    }
}
enum Job {
    Count(u64),
    Sites(String),
    Example(Study, String),
    Load(PathBuf),
    Reopen(PathBuf),
    Reinterpret(compare::ChangedResult),
    Save(Review, PathBuf),
    Send(Review, PathBuf, Scope),
    Confirm(Review, PathBuf, Scope),
    WriteBook(Review, PathBuf, Scope),
    CheckBook(Review, PathBuf, Scope),
    Form(Review, Sample, PathBuf),
    Measure(Review, PathBuf),
    Replay(Review, PathBuf),
    Project(Review, Scope),
    Receive(PathBuf, String, String, u64),
    ExportInput(Review, PathBuf),
}
fn perform(job: Job, now: u64, flag: &AtomicBool) -> anyhow::Result<EventResult> {
    use EventResult::*;
    match &job {
        Job::Save(r, _)
        | Job::Send(r, _, _)
        | Job::Confirm(r, _, _)
        | Job::WriteBook(r, _, _)
        | Job::CheckBook(r, _, _)
        | Job::Form(r, _, _)
        | Job::Measure(r, _)
        | Job::Replay(r, _)
        | Job::Project(r, _)
        | Job::ExportInput(r, _) => anyhow::ensure!(
            r.now == now,
            "Review clock changed. Reopen the source first."
        ),
        _ => {}
    }
    Ok(match job {
        Job::Count(lower) => Apply(
            Box::new(compare::tools::count_example(lower, now, flag)?),
            format!("interfaces-at-least-{lower}"),
        ),
        Job::Sites(ref label) => Apply(
            Box::new(compare::tools::coverage_example(label, now, flag)?),
            format!("sites-{label}"),
        ),
        Job::Example(s, name) => Apply(Box::new(Review::example(s, &name, now, flag)?), name),
        Job::Load(p) => Apply(Box::new(Review::load(&p, now, flag)?), "local-input".into()),
        Job::Reopen(p) => Apply(
            Box::new(Review::reopen(&p, now, flag)?),
            "saved-review".into(),
        ),
        Job::Reinterpret(changed) => Apply(
            Box::new(changed.reinterpret(now, flag)?),
            "new-interpretation".into(),
        ),
        Job::Save(r, p) => {
            r.save(&p, flag)?;
            let reopened = Review::reopen(&p, now, flag).map_err(|e| anyhow::anyhow!(
                "The review was saved, but a second read failed. Keep the folder and reopen it. {e:#}"
            ))?;
            Apply(Box::new(reopened), "saved-review".into())
        }
        Job::Send(r, p, v) => Sent(r.handover(&p, v, flag)?),
        Job::Confirm(r, p, scope) => Sent(r.reconcile_as(&p, Some(scope), flag)?),
        Job::WriteBook(r, p, v) => Sheet(r.export_book(&p, v, flag)?),
        Job::CheckBook(r, p, v) => Sheet(r.check_book(&p, v, flag)?),
        Job::Project(r, v) => Content(Box::new(r.preview(v)?), None),
        Job::Measure(r, p) => Measured(
            Box::new(r.measure(&p, flag)?),
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        ),
        Job::Replay(r, p) => Replayed(Box::new(r.successor(&p, flag)?)),
        Job::Form(r, sample, p) => {
            anyhow::ensure!(
                r.pinned(),
                "Save this exact selection before generating receipts."
            );
            r.receipt_form(sample.0, &p, flag)?;
            Message(sample.saved(&p))
        }
        Job::Receive(p, d, a, v) => Content(
            Box::new(compare::read_delivery(
                &p,
                d.trim(),
                a.trim(),
                v,
                now,
                flag,
            )?),
            Some(now),
        ),
        Job::ExportInput(r, p) => {
            twin_compare::handoff::Permit::for_document(&r.document, Scope::Operator, now)?;
            anyhow::ensure!(
                r.output.can_report(),
                "Export is unavailable under this question."
            );
            r.protect_source(&p)?;
            compare::emit_json(&p, &*r.document)?;
            Message("Saved a full synthetic input. Open a separate copy to review edits.".into())
        }
    })
}
enum EventResult {
    Apply(Box<Review>, String),
    Sent(compare::Export),
    Content(Box<Delivery>, Option<u64>),
    Measured(Box<compare::Measured>, String),
    Sheet(twin_compare::handoff::Reconciliation),
    Replayed(Box<twin_compare::guide::Replay>),
    Message(String),
}
struct JobState {
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<anyhow::Result<EventResult>>,
    writing: bool,
    reopening: bool,
}
impl Drop for JobState {
    fn drop(&mut self) {
        if !self.writing {
            self.stop.store(true, Ordering::Release);
        }
    }
}
pub(super) struct Workspace {
    pub(super) active: bool,
    tools: crate::tools::Panel,
    current: Option<Review>,
    name: String,
    mode: Pane,
    pending: Option<JobState>,
    secondary: Option<EventResult>,
    error: Option<String>,
    notice: Option<String>,
    filter: String,
    status: Option<Verdict>,
    limited: bool,
    changed: Option<compare::ChangedResult>,
    step_limit: usize,
    clock: u64,
    receive_clock: u64,
    token: String,
    audience: String,
    version: u64,
    receiving: bool,
    ledger: Option<query::Input>,
    pages: Vec<query::Page>,
    sample: Option<Sample>,
    #[cfg(feature = "capture")]
    qa: Option<usize>,
}
impl Workspace {
    pub(super) fn new() -> Self {
        Self {
            active: false,
            tools: crate::tools::Panel::default(),
            current: None,
            name: String::new(),
            mode: Pane::Summary,
            pending: None,
            secondary: None,
            error: None,
            notice: None,
            filter: String::new(),
            status: None,
            limited: false,
            changed: None,
            step_limit: 3,
            clock: 100,
            receive_clock: 100,
            token: String::new(),
            audience: "customer-demo".into(),
            version: 1,
            receiving: false,
            ledger: None,
            pages: vec![],
            sample: None,
            #[cfg(feature = "capture")]
            qa: None,
        }
    }
    pub(super) fn open_tools(&mut self, ctx: &Context) {
        self.active = true;
        self.tools.enter(ctx);
    }
    pub(super) fn enter(&mut self, ctx: &Context) {
        self.active = true;
        #[cfg(feature = "capture")]
        if let Ok(label) = std::env::var("S3_VIEW") {
            self.qa = Some(0);
            let (study, case) = label.split_once('.').expect("expected study.example");
            let job = match study {
                "count" => Job::Count(case.parse::<u64>().unwrap()),
                "sites" => Job::Sites(case.into()),
                "filtered" => Job::Example(Study::Change, "translation-gap".into()),
                "save" => Job::Example(Study::Physical, "baseline".into()),
                "replay" => Job::Example(Study::Guide, "all-clear".into()),
                "reopen" | "phase" | "measure" | "preview" | "operator" => {
                    Job::Reopen(std::env::current_dir().unwrap().join("review"))
                }
                _ => Job::Example(Study::parse(study).unwrap(), case.to_owned()),
            };
            self.start(job, ctx);
            return;
        }
        if self.current.is_none() && self.secondary.is_none() {
            self.start(Job::Example(Study::Change, "full-plan".into()), ctx)
        }
    }
    /// An accepted recipient report is itself the applied view. A transient
    /// sender preview may be discarded while changing operator selections.
    fn clear_preview(&mut self) {
        if !matches!(self.secondary, Some(EventResult::Content(_, Some(_)))) {
            self.secondary = None;
        }
    }
    fn start(&mut self, job: Job, ctx: &Context) {
        if self.pending.is_some() {
            return;
        }
        let writing = matches!(
            job,
            Job::Save(..)
                | Job::Send(..)
                | Job::WriteBook(..)
                | Job::Form(..)
                | Job::ExportInput(..)
        );
        let reopening = matches!(job, Job::Reopen(..));
        self.changed = None;
        self.error = None;
        self.notice = None;
        self.clear_preview();
        let now = if matches!(job, Job::Receive(..)) {
            self.receive_clock
        } else {
            self.clock
        };
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let wake = ctx.clone();
        let handler = std::thread::Builder::new()
            .name("S3-local-review".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let _ = tx.send(perform(job, now, &flag));
                wake.request_repaint();
            });
        match handler {
            Ok(_) => {
                self.pending = Some(JobState {
                    stop,
                    rx,
                    writing,
                    reopening,
                })
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    fn poll(&mut self, ctx: &Context) {
        let Some(p) = &self.pending else { return };
        let result = match p.rx.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(70));
                return;
            }
            Err(TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("Review interrupted before publication"))
            }
        };
        let done = self.pending.take().unwrap();
        if done.stop.load(Ordering::Acquire) {
            self.notice = Some("Cancelled. The previous selection is unchanged.".into());
            return;
        }
        match result {
            Ok(EventResult::Apply(r, name)) => {
                self.mode = Pane::Summary;
                self.name = name;
                self.sample = None;
                self.step_limit = 3;
                self.ledger = None;
                self.pages.clear();
                self.filter.clear();
                self.status = None;
                // A saved review never silently widens the recipient view.
                let same = self.current.as_ref().is_some_and(|old| {
                    old.output.revision == r.output.revision
                        && old.document.access == r.document.access
                });
                self.limited = r.document.access.allow_limited && (!same || self.limited);
                self.secondary = None;
                if r.path.is_some() {
                    self.notice = Some("Saved bytes, result, map and next check verified.".into());
                } else if self.name == "local-input" {
                    self.notice = Some("New interpretation of the input. This does not verify a previous saved review.".into());
                }
                self.current = Some(*r);
            }
            Ok(EventResult::Message(text)) => self.notice = Some(text),
            Ok(extra) => {
                if matches!(extra, EventResult::Content(_, Some(_))) {
                    self.current = None;
                    self.sample = None;
                    self.name.clear();
                    self.filter.clear();
                    self.ledger = None;
                    self.pages.clear();
                    self.receiving = false;
                    self.token.clear();
                }
                self.secondary = Some(extra);
            }
            Err(e) => {
                if done.reopening {
                    self.changed = e.downcast_ref::<compare::ChangedResult>().cloned();
                }
                self.error = Some(format!("Review stopped. {e:#}"));
            }
        }
    }
    fn show_page(&mut self, r: &Review) {
        let res = (|| -> anyhow::Result<()> {
            let input = match &r.document.evidence {
                Evidence::Query(q) => *q.clone(),
                _ => r.output.table()?,
            };
            let page = query::preview(&input, None)?;
            self.ledger = Some(input);
            self.pages = vec![page];
            self.mode = Pane::Table;
            Ok(())
        })();
        if let Err(e) = res {
            self.notice = Some(format!("Table unavailable. {e}"));
        }
    }
    fn rail(&mut self, ui: &mut Ui) -> Route {
        ui.horizontal(|ui| {
            emblem(ui);
            ui.label(headline("Network Twin", 17.).color(WHITE));
        });
        crate::accessibility::launcher(ui);
        ui.add_space(4.);
        ui.label(caption("S3   /   COMPARE").color(MINT));
        let mut route = Route::Stay;
        let applied = self.current.as_ref().map(|r| r.document.study());
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            for study in [
                Study::Change,
                Study::Cohorts,
                Study::Query,
                Study::Inventory,
                Study::Physical,
                Study::Resources,
                Study::Transition,
                Study::Strategy,
                Study::Waves,
                Study::Continuity,
                Study::Asof,
                Study::Guide,
                Study::Ledger,
            ] {
                if nav_height(ui, study.title(), applied == Some(study), 27.).clicked() {
                    let first = match study {
                        Study::Change => "full-plan",
                        Study::Transition => "in-flight",
                        Study::Waves => "late-effect",
                        Study::Continuity => "member-restored",
                        Study::Guide => "missing-prerequisite",
                        Study::Physical => "equal-count-swap",
                        Study::Cohorts => "changed-selector",
                        Study::Resources => "shared-deletion",
                        Study::Inventory => "owner-only",
                        _ => study.cases()[0],
                    };
                    self.start(Job::Example(study, first.into()), ui.ctx());
                }
            }
            ui.add_space(10.);
            if nav_height(ui, "Review tools", false, 31.).clicked() {
                self.open_tools(ui.ctx())
            }
            ui.label(caption("OTHER WORKSPACES").color(LIGHT));
            if nav_height(ui, "S4   Extend", false, 29.).clicked() {
                route = Route::Extend;
            }
            if nav_height(ui, "S2   Explain", false, 29.).clicked() {
                route = Route::Explain;
            }
            if nav_height(ui, "S1   Evidence", false, 29.).clicked() {
                route = Route::Evidence;
            }
        });
        ui.add_space(10.);
        if let Some(r) = &self.current {
            Frame::new()
                .fill(DEEP)
                .corner_radius(8)
                .inner_margin(10)
                .show(ui, |ui| {
                    fill(ui);
                    ui.label(
                        caption(if r.pinned() {
                            "SAVED FOCUS"
                        } else {
                            "CURRENT REVIEW"
                        })
                        .color(LIGHT),
                    );
                    ui.label(headline(ellipsis(&caption_for(&self.name), 21), 15.).color(WHITE));
                    ui.label(mono(&r.output.revision[..16]).color(MINT))
                        .on_hover_text(&r.output.revision);
                });
        }
        ui.add_space(10.);
        ui.label(small("Local  ·  Synthetic only").color(MINT));
        route
    }
    fn header(&mut self, ui: &mut Ui) {
        let current = self.current.clone();
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(small("Review tick"));
                if crate::accessibility::named(
                    ui.add(DragValue::new(&mut self.clock)),
                    "Review tick",
                )
                .on_hover_text(
                    "Synthetic clock for the next open or review. Recipient time is separate.",
                )
                .changed()
                {
                    self.clear_preview();
                    self.notice = None;
                }
                if action(ui, "Open input…", true).clicked()
                    && let Some(p) = picker().add_filter("S3 question", &["json"]).pick_file()
                {
                    self.start(Job::Load(p), ui.ctx())
                }
                if action(ui, "Reopen…", false).clicked()
                    && let Some(p) = picker().pick_folder()
                {
                    self.start(Job::Reopen(p), ui.ctx());
                }
                if action(ui, "Receive…", false).clicked() {
                    self.receive_clock = self.clock;
                    self.receiving = true;
                }
                if let Some(r) = current {
                    let ready =
                        self.error.is_none() && self.pending.is_none() && r.now == self.clock;
                    ui.add_enabled_ui(ready, |ui| {
                        if action(ui, "Save review…", false).clicked()
                            && let Some(p) = picker().set_file_name("change-review").save_file()
                        {
                            self.start(Job::Save(r.clone(), p), ui.ctx());
                        }
                        ui.menu_button("Reports", |ui| {
                            if ui
                                .add_enabled(
                                    r.document.access.allow_export
                                        && r.output.can_report()
                                        && r.document.access.allow_full,
                                    Button::new("Save full input…"),
                                )
                                .clicked()
                            {
                                ui.close();
                                if let Some(p) = picker().set_file_name("question.json").save_file()
                                {
                                    self.start(Job::ExportInput(r.clone(), p), ui.ctx());
                                }
                            }
                            let scoped = r.document.access.allow_limited;
                            if scoped {
                                ui.checkbox(&mut self.limited, "Limited recipient");
                            } else {
                                self.limited = false;
                            }
                            let scope = if self.limited {
                                Scope::Limited
                            } else {
                                Scope::Operator
                            };
                            let report = r.document.access.allow_export && r.output.can_report();
                            ui.label(caption(if self.limited {
                                "LIMITED RECIPIENT"
                            } else {
                                "FULL OPERATOR VIEW"
                            }));
                            if ui
                                .add_enabled(report, Button::new("Preview permitted view"))
                                .clicked()
                            {
                                ui.close();
                                self.start(Job::Project(r.clone(), scope), ui.ctx());
                            }
                            if ui
                                .add_enabled(report && r.pinned(), Button::new("Prepare handover…"))
                                .on_hover_text("Save the selected focus first")
                                .clicked()
                            {
                                ui.close();
                                if let Some(p) = picker()
                                    .set_file_name(if self.limited {
                                        "limited-report"
                                    } else {
                                        "full-operator-report"
                                    })
                                    .save_file()
                                {
                                    self.start(Job::Send(r.clone(), p, scope), ui.ctx());
                                }
                            }
                            if ui
                                .add_enabled(report && r.pinned(), Button::new("Verify handover…"))
                                .clicked()
                            {
                                ui.close();
                                if let Some(p) = picker().pick_folder() {
                                    self.start(Job::Confirm(r.clone(), p, scope), ui.ctx());
                                }
                            }
                            if r.document.study() == Study::Physical {
                                ui.separator();
                                if ui
                                    .add_enabled(report, Button::new("Write socket workbook…"))
                                    .clicked()
                                {
                                    ui.close();
                                    if let Some(p) = picker()
                                        .set_file_name(if self.limited {
                                            "limited-sockets.xlsx"
                                        } else {
                                            "full-sockets.xlsx"
                                        })
                                        .save_file()
                                    {
                                        self.start(Job::WriteBook(r.clone(), p, scope), ui.ctx());
                                    }
                                }
                                if ui
                                    .add_enabled(report, Button::new("Reconcile workbook…"))
                                    .clicked()
                                {
                                    ui.close();
                                    if let Some(p) =
                                        picker().add_filter("Socket report", &["xlsx"]).pick_file()
                                    {
                                        self.start(Job::CheckBook(r.clone(), p, scope), ui.ctx());
                                    }
                                }
                            }
                            if r.document.study() == Study::Guide
                                && ui.button("Compare successor evidence…").clicked()
                            {
                                ui.close();
                                if let Some(p) =
                                    picker().add_filter("Guide question", &["json"]).pick_file()
                                {
                                    self.start(Job::Replay(r.clone(), p), ui.ctx());
                                }
                            }
                            ui.separator();
                            ui.label(small("Reports are local and contain no active commands."));
                        });
                    });
                }
            });
        });
    }
    fn receiver(&mut self, ctx: &Context) {
        let mut opened = self.receiving;
        if !opened {
            return;
        }
        let mut done = false;
        egui::Window::new("Verify a recipient report").open(&mut opened).collapsible(false).resizable(true).default_width(520.).show(ctx,|ui|{
            ui.label(body("Use the retained receipt from the sender. The report cannot grant itself a wider view."));
            let prompt=ui.label(small("Receipt digest"));let response=ui.text_edit_singleline(&mut self.token).labelled_by(prompt.id);crate::accessibility::edit(&response,"Receipt digest");
            let prompt=ui.label(small("Audience"));let response=ui.text_edit_singleline(&mut self.audience).labelled_by(prompt.id);crate::accessibility::edit(&response,"Audience");
            ui.horizontal_wrapped(|ui|{
                ui.label(small("Grant version"));crate::accessibility::named(ui.add(DragValue::new(&mut self.version).range(1..=u64::MAX)),"Grant version");
                ui.label(small("Synthetic tick"));crate::accessibility::named(ui.add(DragValue::new(&mut self.receive_clock)),"Synthetic tick");
            });
            if ui.add_enabled(self.token.trim().len()==64&&self.pending.is_none(),Button::new("Choose report folder…")).clicked()
                &&let Some(p)=picker().pick_folder(){
                self.start(Job::Receive(p,self.token.clone(),self.audience.clone(),self.version),ctx);done=true;
            }
        });
        self.receiving = opened && !done;
    }
    fn choose(&mut self, ui: &mut Ui, s: Study) {
        let main: &[&str] = match s {
            Study::Change => &["full-plan", "broad", "stale-approval", "full-replacement"],
            Study::Cohorts => &["baseline", "changed-selector", "reader-drift", "lost-check"],
            Study::Query => &[
                "baseline",
                "operational-any",
                "operational-realm",
                "moving-boundary",
                "truncated",
            ],
            Study::Inventory => &["baseline", "owner-only", "stale-revision", "near-model"],
            Study::Physical => &[
                "baseline",
                "equal-count-swap",
                "observed-move",
                "replacement-limits",
                "reversal",
            ],
            Study::Resources => &[
                "baseline",
                "shared-deletion",
                "shared-capacity",
                "known-free-open",
                "possible-duplicate",
            ],
            Study::Transition => &[
                "in-flight",
                "temporary-broad",
                "checkpoint-only",
                "endpoint-only",
                "atomic-cut",
            ],
            Study::Waves => &["baseline", "late-effect", "fenced-recovery", "peer-failure"],
            Study::Ledger => &[
                "baseline",
                "private-variation",
                "additional-member",
                "unknown-value",
            ],
            Study::Continuity => &[
                "baseline",
                "member-restored",
                "disjoint-restored",
                "shared-change",
                "fresh-approval",
            ],
            Study::Asof => &[
                "baseline",
                "missing-dispatch",
                "before-correction",
                "after-correction",
            ],
            Study::Strategy => &["hidden", "observed", "late", "one-attempt"],
            Study::Guide => &[
                "baseline",
                "missing-prerequisite",
                "ticket-context",
                "all-clear",
            ],
        };
        ui.horizontal_wrapped(|ui| {
            for &name in main {
                if tab(ui, &caption_for(name), self.name == name).clicked() {
                    self.start(Job::Example(s, name.into()), ui.ctx());
                }
            }
            let cases = s.cases();
            if let Some(i) = menus::choose(
                ui,
                ("s3-cases", s.name()),
                130.,
                if main.contains(&self.name.as_str()) {
                    format!("All {} cases", cases.len())
                } else {
                    caption_for(&self.name)
                },
                cases.len(),
                cases.iter().position(|&n| self.name == n),
                |i| caption_for(cases[i]),
            ) {
                self.start(Job::Example(s, cases[i].into()), ui.ctx());
            }
            if s == Study::Change {
                let names = twin_compare::change::coverage::EXAMPLES;
                if let Some(i) = menus::choose(
                    ui,
                    "site-examples",
                    140.,
                    "Site coverage",
                    names.len(),
                    None,
                    |i| caption_for(names[i]),
                ) {
                    self.start(Job::Sites(names[i].into()), ui.ctx());
                }
            }
            if s == Study::Query {
                for n in [2, 10] {
                    if tab(
                        ui,
                        &format!("Interfaces ≥ {n}"),
                        self.name == format!("interfaces-at-least-{n}"),
                    )
                    .clicked()
                    {
                        self.start(Job::Count(n), ui.ctx());
                    }
                }
            }
        });
    }
    fn assign(&mut self, id: &str) {
        if let Some(r) = &mut self.current
            && let Err(e) = r.select(Some(id), r.focus.direction)
        {
            self.error = Some(e.to_string());
        }
    }
    fn panes(&mut self, ui: &mut Ui, r: &Review) {
        ui.horizontal_wrapped(|ui| {
            for (a, title) in [
                (Pane::Summary, "Overview"),
                (Pane::Findings, "Evidence"),
                (Pane::Investigation, "Next check"),
                (Pane::Table, "Query table"),
            ] {
                if tab(ui, title, self.mode == a).clicked() {
                    self.secondary = None;
                    if a == Pane::Table {
                        self.show_page(r)
                    } else {
                        self.mode = a;
                    }
                }
            }
            ui.separator();
            ui.label(small(if r.pinned() {
                "Saved focus"
            } else {
                "Local selection"
            }));
            if tab(
                ui,
                if r.focus.direction == Direction::Forward {
                    "Forward"
                } else {
                    "Reverse"
                },
                false,
            )
            .clicked()
                && let Some(current) = &mut self.current
            {
                current.focus.direction = if r.focus.direction == Direction::Forward {
                    Direction::Reverse
                } else {
                    Direction::Forward
                };
                self.secondary = None;
            }
        });
    }
    fn actions_for_change(&mut self, ui: &mut Ui, r: &Review) {
        let Analysis::Change(change) = &r.output.analysis else {
            return;
        };
        if !r.pinned() {
            ui.label(small(
                "Save this exact selection to assess later installation and recovery records.",
            ));
            return;
        }
        let plan = &change.observation_plan;
        let sample = self.sample.unwrap_or_else(|| Sample::initial(plan));
        ui.horizontal_wrapped(|ui| {
            ui.label(small("Generate sample"));
            if let Some(i) = menus::choose(
                ui,
                ("observations", &change.record),
                136.,
                caption_for(sample.0),
                waves::CASES.len(),
                waves::CASES.iter().position(|&name| sample.0 == name),
                |i| caption_for(waves::CASES[i]),
            ) {
                self.sample = Some(Sample(waves::CASES[i]));
                self.notice = None;
                ui.ctx().request_repaint();
                // Wait for the new label to be drawn before accepting a write.
                return;
            }
            if ui
                .add_enabled_ui(r.document.access.allow_export, |ui| {
                    tab(ui, "Save sample receipts…", false)
                })
                .inner
                .on_disabled_hover_text("Export is unavailable for this review")
                .clicked()
                && let Some(p) = picker().set_file_name(sample.filename()).save_file()
            {
                self.start(Job::Form(r.clone(), sample, p), ui.ctx());
            }
            if tab(ui, "Assess receipts…", false).clicked()
                && let Some(p) = picker()
                    .add_filter("Measured records", &["json"])
                    .pick_file()
            {
                self.start(Job::Measure(r.clone(), p), ui.ctx());
            }
        });
        if let Some(hint) = self.sample.unwrap_or(sample).hint(plan) {
            ui.label(small(hint).color(AMBER));
        }
    }
    pub(super) fn show(&mut self, ctx: &Context) -> Route {
        self.poll(ctx);
        if self.tools.active {
            if let Some(lower) = self.tools.show(ctx) {
                self.start(Job::Count(lower), ctx);
            } else if !self.tools.active && self.current.is_none() && self.secondary.is_none() {
                self.enter(ctx);
            }
            return Route::Stay;
        }
        #[cfg(feature = "capture")]
        self.qa_followup(ctx);
        let mut route = Route::Stay;
        SidePanel::left("s3-rail")
            .exact_width(204.)
            .resizable(false)
            .frame(Frame::new().fill(NAVY).inner_margin(15))
            .show(ctx, |ui| {
                crate::accessibility::region(
                    ScrollArea::vertical()
                        .id_salt("s3-scroll-nav")
                        .show(ui, |ui| route = self.rail(ui)),
                    ui,
                    "Comparison navigation",
                );
            });
        TopBottomPanel::top("s3-commands")
            .frame(
                Frame::new()
                    .fill(WHITE)
                    .inner_margin(Margin::symmetric(20, 11)),
            )
            .show(ctx, |ui| self.header(ui));
        let r = self.current.clone();
        if let Some(review) = &r
            && self.secondary.is_none()
        {
            SidePanel::right("s3-inspect")
                .exact_width(282.)
                .resizable(false)
                .frame(Frame::new().fill(WHITE).inner_margin(16))
                .show(ctx, |ui| {
                    crate::accessibility::region(
                        ScrollArea::vertical()
                            .id_salt((
                                "s3-right",
                                &review.focus.finding,
                                &review.focus.element,
                                review.grid_phase().map(|p| p as u8),
                            ))
                            .show(ui, |ui| self.inspector(ui, review)),
                        ui,
                        "Comparison evidence",
                    );
                });
        }
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(PAPER)
                    .inner_margin(Margin::symmetric(21, 16)),
            )
            .show(ctx, |ui| {
                if let Some(p) = &self.pending {
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.label(body("Checking the selected evidence"));
                        if !p.writing && action(ui, "Cancel", false).clicked() {
                            p.stop.store(true, Ordering::Release);
                        }
                    });
                }
                if let Some(error) = &self.error {
                    ui.label(body(error).color(RED));
                    ui.horizontal_wrapped(|ui| {
                        if let Some(changed) = self.changed.clone()
                            && action(ui, "Re-evaluate saved input", true).clicked()
                        {
                            self.start(Job::Reinterpret(changed), ctx);
                        } else if tab(ui, if self.current.is_some() { "Keep the previous review" } else { "Dismiss" }, false).clicked() {
                            self.error = None;
                            self.changed = None;
                        }
                    });
                }
                if let Some(note) = &self.notice {
                    ui.label(body(note).color(BRAND));
                }
                if let Some(review) = &r {
                    let s = review.document.study();
                    if self.secondary.is_none() && self.clock != review.now {
                        ui.label(body(format!("Showing the review at tick {}. Reopen or choose a case for tick {} before saving or assessing.",review.now,self.clock)).color(AMBER));
                    }
                    if self.secondary.is_none() && let Some(old) = review.interpreted_from() {
                        ui.label(body(format!("New interpretation of {}. Approvals were evaluated again. The earlier review remains separate.", &old[..16])).color(AMBER));
                    }
                    match &self.secondary {
                        None => {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(headline(review.output.claim_title(),28.));
                                verdict(ui,review.output.decision);
                                ui.label(small(format!("{} findings", review.output.findings.len())));
                            });
                            ui.label(body(match &review.output.analysis {
                                Analysis::Transition(t) if t.requirement==twin_compare::transition::Requirement::Checkpoints =>
                                    "Only the first and last states determine this verdict. The interval is reported separately.",
                                Analysis::Strategy(t) if t.mode!=twin_explain::worlds::Mode::Strategy =>
                                    "This result answers only the selected question. It cannot establish a common strategy.",
                                _=>explain(s)
                            }));
                            ui.add_space(5.);
                            ui.add_enabled_ui(self.pending.is_none(), |ui| self.choose(ui, s));
                            if let Evidence::Change(data)=&review.document.evidence && data.covered_sites.is_some(){
                                ui.label(body(twin_compare::change::coverage::describe(data)).color(BRAND));
                            }
                            ui.separator();
                            ui.add_enabled_ui(self.pending.is_none(), |ui| self.panes(ui, review));
                            ui.add_space(5.);
                            ui.add_enabled_ui(self.pending.is_none() && self.error.is_none(), |ui| {
                                if self.clock == review.now { self.actions_for_change(ui, review) }
                            });
                        }
                        Some(EventResult::Replayed(replay)) => {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(headline("Successor", 26.));
                                verdict(ui,replay.current.decision);
                                ui.separator();
                                ui.label(body("Original review"));
                                verdict(ui,replay.original.decision);
                            });
                        }
                        Some(EventResult::Measured(result, name)) => {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(headline("Observed change",26.));
                                verdict(ui,result.decision);
                            });
                            views::detail(ui, "Assessed file", name);
                            ui.label(body("Reported actions and measured recovery are distinct. The saved proposal remains unchanged."));
                        }
                        Some(_) => {}
                    }
                }
                crate::accessibility::region(ScrollArea::vertical()
                    .id_salt((
                        "s3-main",
                        &self.name,
                        self.mode as u8,
                        self.secondary.is_some(),
                    ))
                    .show(ui, |ui| {
                        if self.secondary.is_some() {
                            if self.current.is_some() && tab(ui, "Back to review", false).clicked()
                            {
                                self.secondary = None;
                            }
                            if let Some(result) = &self.secondary {
                                views::secondary(ui, result);
                            }
                        } else if let Some(review) = &r {
                            ui.add_enabled_ui(self.pending.is_none(), |ui| match self.mode {
                                Pane::Summary => self.summary(ui, review),
                                Pane::Findings => self.findings(ui, review),
                                Pane::Investigation => views::investigation(ui, &review.guidance),
                                Pane::Table => self.table(ui),
                            });
                        }
                    }),ui,"Comparison results");
            });
        self.receiver(ctx);
        #[cfg(feature = "capture")]
        self.capture(ctx);
        if !matches!(route, Route::Stay) {
            self.active = false;
        }
        route
    }
}

#[cfg(feature = "capture")]
impl Workspace {
    fn qa_followup(&mut self, ctx: &Context) {
        if self.pending.is_some() || self.qa != Some(0) {
            return;
        }
        if let Some(e) = &self.error {
            panic!("QA failed: {e}");
        }
        let Some(r) = self.current.clone() else {
            return;
        };
        if self.secondary.is_some() {
            return;
        }
        let v = std::env::var("S3_VIEW").unwrap();
        if v.starts_with("measure.") {
            self.start(
                Job::Measure(r, std::env::current_dir().unwrap().join("records.json")),
                ctx,
            );
        } else if v.starts_with("save.") {
            assert!(self.limited);
            let here = std::env::current_dir().unwrap();
            if r.path.is_none() {
                self.receive_clock = 1000; // a canceled receiver cannot change the operator tick
                let mut selected = r;
                selected.select_element("port-049").unwrap();
                selected.focus.direction = Direction::Reverse;
                self.start(Job::Save(selected, here.join("saved")), ctx);
            } else {
                assert_eq!(self.clock, 100);
                assert!(r.pinned() && r.focus.element.as_deref() == Some("port-049"));
                assert_eq!(r.focus.direction, Direction::Reverse);
                self.start(Job::Send(r, here.join("sent"), Scope::Limited), ctx);
            }
        } else if v.starts_with("replay.") {
            self.start(
                Job::Replay(r, std::env::current_dir().unwrap().join("successor.json")),
                ctx,
            );
        } else if v.starts_with("operator.") {
            self.limited = false;
            self.start(Job::Project(r, Scope::Operator), ctx);
        } else if v.starts_with("preview.") {
            self.start(Job::Project(r, Scope::Limited), ctx);
        } else if v.starts_with("filtered.") {
            self.mode = Pane::Findings;
            self.status = Some(Verdict::Clear);
        } else if matches!(
            v.as_str(),
            "query.baseline"
                | "query.operational-observations"
                | "query.verified-empty"
                | "query.missing-controller"
        ) {
            self.show_page(&r);
        }
    }
    fn capture(&mut self, ctx: &Context) {
        if self.pending.is_some() {
            return;
        }
        let Some(frame) = &mut self.qa else { return };
        assert!(self.error.is_none(), "QA failure {:?}", self.error);
        if self.current.is_none() {
            return;
        }
        *frame += 1;
        if *frame == 6 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        }
        if let Some(screen) = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        }) {
            use image::ImageEncoder;
            let dir = std::env::current_dir().unwrap();
            assert_eq!(
                dir.parent(),
                Some(std::path::Path::new(
                    r"C:\NetworkTwin\Private\S4\G1\validation"
                ))
            );
            let pixels = screen
                .pixels
                .iter()
                .flat_map(|p| p.to_array())
                .collect::<Vec<_>>();
            image::codecs::png::PngEncoder::new(
                std::fs::File::create_new(dir.join("screen.png")).unwrap(),
            )
            .write_image(
                &pixels,
                screen.width() as u32,
                screen.height() as u32,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
            let mode = std::env::var("S3_VIEW").unwrap();
            if let Some(phase) = mode.strip_prefix("phase.") {
                let r = self.current.as_ref().unwrap();
                assert!(r.pinned());
                assert_eq!(r.focus.finding, "ph-after-move-2");
                assert_eq!(r.focus.direction, Direction::Reverse);
                assert_eq!(r.focus.element.as_deref(), Some("port-050"));
                assert_eq!(
                    format!("{:?}", r.grid_phase().unwrap()).to_lowercase(),
                    phase
                );
            }
            if mode == "reopen.physical" {
                let r = self.current.as_ref().unwrap();
                assert!(
                    r.pinned()
                        && r.focus.element.as_deref() == Some("port-049")
                        && r.focus.direction == Direction::Reverse
                );
            }
            if mode.starts_with("measure.") {
                assert!(
                    matches!(&self.secondary, Some(EventResult::Measured(_,name)) if name=="records.json")
                )
            }
            if mode.starts_with("filtered.") {
                let r = self.current.as_ref().unwrap();
                assert_eq!(r.output.decision, Verdict::Block);
                assert_eq!(self.status, Some(Verdict::Clear));
                assert!(
                    r.output
                        .findings
                        .iter()
                        .any(|x| x.verdict != Verdict::Clear)
                );
            }
            if mode.starts_with("save.") {
                assert!(
                    self.limited
                        && matches!(&self.secondary,Some(EventResult::Sent(e)) if e.limited && e.verified && e.sockets==7)
                );
            }
            if mode.starts_with("replay.") {
                assert!(
                    matches!(&self.secondary,Some(EventResult::Replayed(r)) if r.original.decision==Verdict::Clear && r.current.decision==Verdict::Block)
                );
            }
            if mode.starts_with("operator.") {
                assert!(
                    matches!(&self.secondary,Some(EventResult::Content(v,None)) if v.report.focus.as_ref().is_some_and(|f| f.element.as_deref()==Some("port-049") && f.direction==Direction::Reverse))
                );
            }
            if mode.starts_with("preview.") {
                assert!(
                    matches!(&self.secondary,Some(EventResult::Content(x,None)) if x.report.decision.is_none())
                );
            }
            ctx.send_viewport_cmd(ViewportCommand::Close)
        }
        if *frame > 220 {
            ctx.send_viewport_cmd(ViewportCommand::Close)
        }
        ctx.request_repaint_after(Duration::from_millis(32));
    }
}

#[cfg(test)]
mod sample_tests {
    use super::*;
    use twin_compare::change;

    #[test]
    fn a_received_report_survives_other_clock_changes_failed_and_cancelled_replacements() {
        use twin_compare::case::{Document, Output};
        let doc = Document::example(Study::Physical, "baseline").unwrap();
        let answer = Output::evaluate(&doc, &AtomicBool::new(false)).unwrap();
        let focus = answer.focus(&doc, None, Direction::Forward).unwrap();
        let delivery = Delivery::construct(&doc, &answer, &focus, Scope::Limited, 100).unwrap();
        let mut ws = Workspace::new();
        let ctx = Context::default();
        ws.secondary = Some(EventResult::Content(Box::new(delivery.clone()), Some(101)));
        ws.clock = 220;
        ws.clear_preview();
        for cancelled in [true, false] {
            let (tx, rx) = mpsc::sync_channel(1);
            assert!(
                tx.send(Err(anyhow::anyhow!("unsupported replacement")))
                    .is_ok()
            );
            ws.pending = Some(JobState {
                stop: Arc::new(AtomicBool::new(cancelled)),
                rx,
                writing: false,
                reopening: true,
            });
            ws.poll(&ctx);
            assert!(ws.current.is_none());
            assert!(
                matches!(&ws.secondary,Some(EventResult::Content(d,Some(101))) if **d==delivery)
            );
        }
        ws.secondary = Some(EventResult::Content(Box::new(delivery), None));
        ws.clear_preview();
        assert!(ws.secondary.is_none());
    }
    #[test]
    fn plan_defaults_and_mismatch_hints_follow_the_receipt_generator() {
        for (name, expected, mismatch) in [
            ("full-plan", "late-effect", "failed-restoration"),
            ("known-incident", "failed-restoration", "late-effect"),
            (
                "reviewed-checks",
                "check-before-failed",
                "failed-restoration",
            ),
        ] {
            let review = change::evaluate(&change::example(name).unwrap()).unwrap();
            let plan = &review.observation_plan;
            let sample = Sample::initial(plan);
            assert_eq!(sample.0, expected);
            assert!(sample.hint(plan).is_none());
            let data = change::measurement_form(&review, sample.0).unwrap();
            assert_eq!(&data.forecast, plan);
            assert!(Sample(mismatch).hint(plan).is_some());
            assert!(change::measurement_form(&review, mismatch).is_err());
            if name == "reviewed-checks" {
                assert!(!data.check_receipts.is_empty());
                let missing = change::measurement_form(&review, "baseline").unwrap();
                assert!(missing.check_receipts.is_empty());
                assert!(Sample("baseline").hint(plan).is_some());
            }
        }
    }

    #[test]
    fn all_sample_filenames_and_confirmations_keep_the_selected_identity() {
        let mut labels = std::collections::BTreeSet::new();
        for &id in waves::CASES {
            let sample = Sample(id);
            let label = caption_for(id);
            assert!(labels.insert(label.clone()));
            assert_eq!(sample.filename(), format!("observations-{id}.json"));
            let saved = sample.saved(std::path::Path::new("chosen.json"));
            assert!(saved.contains(&label) && saved.contains(id) && saved.contains("chosen.json"));
        }
    }
}
