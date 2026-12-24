//! Local S2 desk. One applied result at a time, a separate pending job,
//! and no transfer actions while the selected root is changing.
use super::*;
mod details;
#[cfg(feature = "capture")]
use std::path::Path;
use std::sync::mpsc::TryRecvError;
use twin_explain::{
    Verdict, capacity,
    case::{Answer, Settings, Study},
    flow::{self, Subject},
    history, schedule, service,
};
use twin_runtime::explain::Review;
const ROSE: Color32 = Color32::from_rgb(255, 235, 235);
const STUDIES: &[Study] = &[
    Study::Flow,
    Study::Direct,
    Study::Compare,
    Study::Restore,
    Study::Worlds,
    Study::Incident,
    Study::History,
    Study::Service,
    Study::Capacity,
    Study::Cohort,
    Study::Order,
];

fn title(s: Study) -> &'static str {
    match s {
        Study::Flow => "Flow forecast",
        Study::History => "Request timeline",
        Study::Service => "Connection reuse",
        Study::Incident => "Orders incident",
        Study::Compare => "Compare policies",
        Study::Restore => "Restore policy",
        Study::Worlds => "Decision strategy",
        Study::Direct => "Translation path",
        Study::Capacity => "Joint capacity",
        Study::Cohort => "Service delivery",
        Study::Order => "Work order",
    }
}
fn choice(s: &str) -> String {
    match s {
        "unconditional" => "One shared action".into(),
        "withheld" => "H withheld".into(),
        "base" => "Original record".into(),
        "linked" => "Linked stall".into(),
        "bypass" => "A only".into(),
        "missing" => "Missing bridge".into(),
        "uncertain" => "Unknown selector".into(),
        "collision" => "Collision".into(),
        x => {
            let mut a = x.replace('-', " ");
            if let Some(ch) = a.get_mut(0..1) {
                ch.make_ascii_uppercase();
            }
            a
        }
    }
}
fn teaching(s: Study) -> &'static str {
    match s {
        Study::Flow => {
            "Can both prescribed backends complete a fresh exchange while the other two controls hold?"
        }
        Study::Restore => {
            "Check configuration identity, modeled behavior and service recovery separately."
        }
        Study::Cohort => {
            "Can every permitted placement serve its selected members and meet both protection requirements?"
        }
        Study::Worlds => {
            "Can one choice satisfy every requirement using only the information available at decision time?"
        }
        Study::Direct => {
            "Follow both translations and check each returning binding against the required identity and epoch."
        }
        Study::Compare => {
            "Compare the baseline with a candidate under the same four required checks."
        }
        Study::Incident => {
            "Read the fresh forecast alongside the earlier requests. Each keeps its own evidence."
        }
        Study::History => {
            "Follow the eligible set, the actual attempt and the operation journal on separate clocks."
        }
        Study::Service => {
            "Request IDs survive connection reuse. Check each attempt and its effects separately."
        }
        Study::Capacity => {
            "Which permitted placements fit the available supply when simultaneous demands are counted together?"
        }
        Study::Order => {
            "A fixed logical budget determines which results count, regardless of worker completion order."
        }
    }
}
fn tone(v: Verdict) -> (Color32, Color32) {
    match v {
        Verdict::Clear => (BRAND, ICE),
        Verdict::Block => (RED, ROSE),
        Verdict::Hold => (AMBER, WARM),
    }
}
fn verdict(ui: &mut Ui, v: Verdict) {
    let (fg, bg) = tone(v);
    badge(ui, v.label(), fg, bg)
}
fn fact(ui: &mut Ui, name: &str, value: impl Into<String>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(small(name));
        ui.label(headline(value, 14.));
    });
}
fn label(ui: &mut Ui, name: &str) {
    ui.add_space(5.);
    ui.label(caption(name));
    ui.add_space(2.);
}
fn total(a: &Answer) -> Verdict {
    match a {
        Answer::Flow(r) => r.decision,
        Answer::Restore(r) => r.technical,
        Answer::Direct(r) => r.decision,
        Answer::Worlds(r) => r.decision.unwrap_or(Verdict::Hold),
        Answer::Compare(r) => r.mandatory,
        Answer::Incident(r) => r.network_contract,
        Answer::History(r) => r.service,
        Answer::Capacity(r) => r.current,
        Answer::Cohort(r) => r.current,
        Answer::Order(r) => r.decision,
        Answer::Service(r) => Verdict::all(r.requests.iter().flat_map(|q| {
            [
                q.exactly_once.verdict,
                q.fulfillment.verdict,
                q.owner_acceptance.verdict,
            ]
        })),
    }
}
#[derive(Clone, Copy)]
enum Form {
    Blank,
    Operation,
    Issuer,
    Payload,
}
enum Job {
    Example(Study, String),
    Open(PathBuf),
    OpenLimited(PathBuf),
    Repeat(Review, String),
    WriteLimited(twin_explain::case::Limited, PathBuf),
    Reopen(PathBuf),
    Save(Review, PathBuf),
    Receipt(Review, PathBuf),
    Template(Review, PathBuf, PathBuf, Form),
    Observe(Review, PathBuf, PathBuf),
}
enum Returned {
    Applied(Review, String),
    Reopened(Review, PathBuf),
    Saved(PathBuf),
    Observed(Box<twin_explain::assessment::Report>),
    Limited(twin_explain::case::Limited),
    Notice(String),
}
struct Pending {
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<anyhow::Result<Returned>>,
    name: String,
    write: bool,
}
impl Drop for Pending {
    fn drop(&mut self) {
        if !self.write {
            self.stop.store(true, Ordering::Release)
        }
    }
}

pub(super) struct Desk {
    active: bool,
    current: Option<Review>,
    saved: Option<PathBuf>,
    observation: Option<Box<twin_explain::assessment::Report>>,
    limited: Option<twin_explain::case::Limited>,
    case: String,
    pending: Option<Pending>,
    notice: Option<String>,
    failed: Option<String>,
    subject: Subject,
    world: usize,
    step: Option<usize>,
    limit: usize,
    #[cfg(feature = "capture")]
    qa: Option<Check>,
}
impl Desk {
    pub(super) fn new() -> Self {
        Self {
            active: false,
            current: None,
            saved: None,
            observation: None,
            limited: None,
            case: String::new(),
            pending: None,
            notice: None,
            failed: None,
            subject: Subject::B,
            world: 0,
            step: None,
            limit: 1,
            #[cfg(feature = "capture")]
            qa: None,
        }
    }
    pub(super) fn visible(&self) -> bool {
        self.active
    }
    pub(super) fn enter(&mut self, ctx: &Context) {
        self.active = true;
        #[cfg(feature = "capture")]
        if let Ok(name) = std::env::var("S2_VIEW") {
            let (study, scenario) = name.split_once('.').expect("study and case");
            self.qa = Some(Check::new());
            let job = match study {
                "limited" => {
                    Job::OpenLimited(std::env::current_dir().unwrap().join("limited.json"))
                }
                "reopen" | "observed" => {
                    Job::Reopen(std::env::current_dir().unwrap().join("review"))
                }
                _ => Job::Example(Study::from_name(study).unwrap(), scenario.to_owned()),
            };
            self.start(job, ctx);
            return;
        }
        if self.current.is_none() {
            self.example(Study::Flow, "baseline", ctx)
        }
    }
    fn example(&mut self, s: Study, name: &str, ctx: &Context) {
        self.start(Job::Example(s, name.into()), ctx)
    }
    fn start(&mut self, j: Job, ctx: &Context) {
        if self.pending.is_some() {
            return;
        }
        self.notice = None;
        let budget = self.limit;
        let (name, write) = match &j {
            Job::Example(s, c) => (format!("{} · {}", title(*s), choice(c)), false),
            Job::Open(_) => ("Checking input".into(), false),
            Job::OpenLimited(_) => ("Checking permitted evidence".into(), false),
            Job::Repeat(..) => ("Evaluating a new budget".into(), false),
            Job::WriteLimited(..) => ("Writing limited summary".into(), true),
            Job::Reopen(_) => ("Recomputing a saved review".into(), false),
            Job::Save(..) => ("Checking the stored bytes".into(), true),
            Job::Receipt(..) => ("Writing a limited receipt".into(), true),
            Job::Template(..) => ("Preparing observation evidence".into(), true),
            Job::Observe(..) => ("Checking independent measurements".into(), false),
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let signal = stop.clone();
        let wake = ctx.clone();
        std::thread::spawn(move || {
            let mut options = schedule::Options {
                workers: 4,
                ..Default::default()
            };
            let outcome = (|| -> anyhow::Result<Returned> {
                Ok(match j {
                    Job::Example(s, n) => {
                        if s == Study::Order {
                            options.budget = budget;
                            options.delay_first = true
                        }
                        Returned::Applied(
                            Review::start(
                                s,
                                &n,
                                None,
                                Settings {
                                    options,
                                    only: None,
                                },
                                &signal,
                            )?,
                            n,
                        )
                    }
                    Job::OpenLimited(p) => Returned::Limited(
                        Review::limited_file(&p, &signal)
                            .map_err(|_| anyhow::anyhow!("limited review unavailable"))?,
                    ),
                    Job::Repeat(review, name) => {
                        options.budget = budget;
                        Returned::Applied(
                            review.repeat(
                                Settings {
                                    options,
                                    only: None,
                                },
                                &signal,
                            )?,
                            name,
                        )
                    }
                    Job::WriteLimited(value, p) => {
                        twin_runtime::explain::write_json(&p, &value)?;
                        Returned::Notice("Limited summary saved.".into())
                    }
                    Job::Open(p) => Returned::Applied(
                        Review::from_file(
                            &p,
                            Settings {
                                options,
                                only: None,
                            },
                            &signal,
                        )?,
                        "local-input".into(),
                    ),
                    Job::Reopen(p) => Returned::Reopened(Review::reopen(&p, 4, &signal)?, p),
                    Job::Save(d, p) => {
                        d.save(&p, &signal)?;
                        Returned::Saved(p)
                    }
                    Job::Template(d, root, p, example) => {
                        twin_runtime::input::disjoint(&root, &p)?;
                        let disk = Review::reopen(&root, 4, &signal)?;
                        anyhow::ensure!(
                            disk.source_hash() == d.source_hash() && disk.output == d.output,
                            "saved review changed"
                        );
                        let form = match example {
                            Form::Operation => {
                                twin_explain::assessment::linked_example(&disk.output)?
                            }
                            Form::Issuer => {
                                twin_explain::assessment::dual_issuer_example(&disk.output)?
                            }
                            Form::Payload => {
                                twin_explain::assessment::payload_example(&disk.output)?
                            }
                            Form::Blank => twin_explain::assessment::scoped_blank(&disk.output)?,
                        };
                        twin_runtime::explain::write_json(&p, &form)?;
                        Returned::Notice(if !matches!(example, Form::Blank) {
                            "Synthetic operation records saved. Use Check observations to inspect the links.".into()
                        } else {
                            "Blank form saved. It contains no attested observations.".into()
                        })
                    }
                    Job::Observe(d, root, p) => {
                        twin_runtime::input::disjoint(&root, &p)?;
                        let disk = Review::reopen(&root, 4, &signal)?;
                        anyhow::ensure!(
                            disk.source_hash() == d.source_hash() && disk.output == d.output,
                            "saved review changed"
                        );
                        Returned::Observed(Box::new(disk.assess(&p, &signal)?))
                    }
                    Job::Receipt(d, p) => {
                        twin_runtime::explain::write_json(&p, &d.restricted()?)?;
                        Returned::Notice("Limited local summary saved. It carries no source records or permission.".into())
                    }
                })
            })();
            let _ = tx.send(outcome);
            wake.request_repaint();
        });
        self.pending = Some(Pending {
            stop,
            rx,
            name,
            write,
        })
    }
    fn poll(&mut self, ctx: &Context) {
        let Some(p) = &self.pending else { return };
        let result = match p.rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Disconnected) => {
                Err(anyhow::anyhow!("Review stopped before completion"))
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(70));
                return;
            }
        };
        let p = self.pending.take().unwrap();
        if p.stop.load(Ordering::Acquire) {
            self.notice = Some("Cancelled. Previous answer retained.".into());
            return;
        }
        let result = result.map(|v| match v {
            Returned::Reopened(r, path) => {
                self.saved = Some(path);
                Returned::Applied(r, "saved-review".into())
            }
            Returned::Applied(..) | Returned::Limited(..) => {
                self.saved = None;
                v
            }
            other => other,
        });
        match result {
            Ok(Returned::Saved(path)) => {
                self.saved = Some(path);
                self.notice = Some(
                    "Review verified. Its folder contains the full synthetic evidence.".into(),
                );
            }
            Ok(Returned::Observed(a)) => {
                self.observation = Some(a);
                self.failed = None;
            }
            Ok(Returned::Reopened(..)) => unreachable!(),
            Ok(Returned::Limited(value)) => {
                self.observation = None;
                self.current = None;
                self.limited = Some(value);
                self.failed = None;
            }
            Ok(Returned::Applied(r, n)) => {
                self.observation = None;
                self.limit = if r.document.study() == Study::Order {
                    r.budget
                } else {
                    1
                };
                self.limited = None;
                self.subject = Subject::B;
                self.world = 0;
                self.step = None;
                self.failed = None;
                self.case = n;
                self.current = Some(r)
            }
            Ok(Returned::Notice(txt)) => self.notice = Some(txt),
            Err(e) => self.failed = Some(format!("{} failed. {e:#}", p.name)),
        }
    }
    fn rail(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            emblem(ui);
            ui.label(headline("Network Twin", 17.).color(WHITE));
        });
        crate::accessibility::launcher(ui);
        ui.add_space(4.);
        ui.label(caption("S2    /    EXPLAIN").color(MINT));
        let shown = self.current.as_ref().map(|d| d.document.study());
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            for &s in STUDIES {
                if nav_height(ui, title(s), shown == Some(s), 31.).clicked() {
                    self.example(s, s.cases()[0], ui.ctx());
                }
            }
            ui.add_space(10.);
            ui.label(caption("OTHER WORKSPACES").color(LIGHT));
            if nav_height(ui, "S1   Evidence", false, 31.).clicked() {
                self.active = false;
            }
        });
        ui.add_space(8.);
        if let Some(r) = &self.current {
            Frame::new()
                .fill(DEEP)
                .corner_radius(9)
                .inner_margin(12)
                .show(ui, |ui| {
                    fill(ui);
                    ui.label(caption("APPLIED INPUT").color(LIGHT));
                    ui.label(headline(ellipsis(&choice(&self.case), 21), 15.).color(WHITE));
                    ui.label(mono(&r.source_hash()[..16]).color(MINT))
                        .on_hover_text(r.source_hash());
                    ui.label(
                        small(if r.output.complete {
                            "Complete evaluation"
                        } else {
                            "Partial evaluation"
                        })
                        .color(LIGHT),
                    );
                });
        }
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.label(small("Offline  ·  Synthetic only").color(MINT));
        });
    }
    fn header(&mut self, ui: &mut Ui) {
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(caption("ORDERS  /  TRAINING"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if action(ui, "Open input…", true).clicked()
                        && let Some(p) = picker().add_filter("S2 exercise", &["json"]).pick_file()
                    {
                        self.start(Job::Open(p), ui.ctx());
                    }
                    if action(ui, "Open limited…", false).clicked()
                        && let Some(p) = picker().add_filter("S2 evidence", &["json"]).pick_file()
                    {
                        self.start(Job::OpenLimited(p), ui.ctx());
                    }
                    if action(ui, "Reopen…", false).clicked()
                        && let Some(p) = picker().pick_folder()
                    {
                        self.start(Job::Reopen(p), ui.ctx());
                    }
                    if let Some(d) = self.current.clone() {
                        let ready = d.output.complete && self.failed.is_none();
                        ui.add_enabled_ui(ready, |ui| {
                            if action(ui, "Save review…", false)
                                .on_hover_text(
                                    "Includes the full input and answer. Choose a new folder.",
                                )
                                .clicked()
                                && let Some(p) = picker().set_file_name("Orders-review").save_file()
                            {
                                self.start(Job::Save(d.clone(), p), ui.ctx());
                            }
                            let has_summary = match &d.output.analysis {
                                Answer::History(h) => h.r.applicable(),
                                Answer::Capacity(c) => !c.possibility_only(),
                                Answer::Incident(_) => true,
                                _ => false,
                            };
                            if has_summary
                                && action(ui, "Limited summary…", false).clicked()
                                && let Some(p) = picker()
                                    .add_filter("Local summary", &["json"])
                                    .set_file_name("Orders-summary.json")
                                    .save_file()
                            {
                                self.start(Job::Receipt(d.clone(), p), ui.ctx());
                            }
                        });
                    }
                });
            });
        });
    }
    fn tabs(&mut self, ui: &mut Ui, study: Study) {
        let all = study.cases();
        let main: &[&str] = match study {
            Study::History => &["base", "selection-crossing", "address-window", "linked"],
            Study::Service => &["shared", "dispatch-window", "cache", "backend-cache"],
            Study::Capacity => &["independent", "split", "coupled", "possible-vector"],
            Study::Direct => &["baseline", "exchange", "second-generation", "takeover"],
            Study::Restore => all,
            Study::Cohort => &["forced", "independent", "overloaded", "lost-branch"],
            Study::Worlds => &["fixed", "hidden", "observed", "possible"],
            Study::Order => all,
            _ => &["baseline", "narrow", "broad", "withheld", "unconditional"],
        };
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            ui.horizontal_wrapped(|ui| {
                for &n in main {
                    if tab(ui, &choice(n), self.case == n).clicked() {
                        self.example(study, n, ui.ctx());
                    }
                }
                if all.len() > main.len() {
                    let selected = if !main.contains(&self.case.as_str()) {
                        choice(&self.case)
                    } else {
                        "More cases".to_owned()
                    };
                    let selector = ComboBox::from_id_salt(("other-case", study.label()))
                        .selected_text(selected)
                        .width(113.)
                        .show_ui(ui, |ui| {
                            for &n in all {
                                if ui.selectable_label(self.case == n, choice(n)).clicked() {
                                    self.example(study, n, ui.ctx());
                                }
                            }
                        });
                    crate::accessibility::edit(&selector.response, "Choose an exercise");
                }
            });
        });
    }
    fn show_flow(&mut self, ui: &mut Ui, r: &flow::Report) {
        ui.label(body(&r.reason));
        ui.add_space(12.);
        ui.columns(r.subjects.len().max(1), |cols| {
            for (item, col) in r.subjects.iter().zip(cols) {
                card().show(col, |ui| {
                    fill(ui);
                    ui.label(caption(item.subject.name()));
                    verdict(ui, item.verdict);
                    ui.label(body(r.caption(item.subject)));
                    if tab(ui, "Trace", self.subject == item.subject).clicked() {
                        self.subject = item.subject;
                        self.step = None;
                    }
                });
            }
        });
        ui.add_space(12.);
        card().show(ui, |ui| {
            fill(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(headline("Execution trace", 21.));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(mono(format!("{} UTC · W", clock(r.at))))
                });
            });
            self.world = self.world.min(r.worlds.len().saturating_sub(1));
            if r.worlds.len() > 1 {
                ui.horizontal_wrapped(|ui| {
                    ui.label(small("Shared completion"));
                    let old = self.world;
                    let selector = ComboBox::from_id_salt("world")
                        .selected_text(format!("{} of {}", self.world + 1, r.worlds.len()))
                        .show_ui(ui, |ui| {
                            for (i, w) in r.worlds.iter().enumerate() {
                                ui.selectable_value(
                                    &mut self.world,
                                    i,
                                    format!("{} · {}", i + 1, w.result.label()),
                                );
                            }
                        });
                    crate::accessibility::edit(&selector.response, "Shared completion");
                    if self.world != old {
                        self.step = None;
                    }
                    if let Some(w) = r.worlds.get(self.world) {
                        verdict(ui, w.result);
                    }
                });
            }
            if let Some(w) = r.worlds.get(self.world) {
                if !w.assumptions.is_empty() {
                    for a in &w.assumptions {
                        fact(
                            ui,
                            &a.source,
                            if a.available {
                                "Assumed available"
                            } else {
                                "Assumed unavailable"
                            },
                        );
                    }
                }
                if !w.choices.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for (choice, value) in &w.choices {
                            ui.label(small(format!(
                                "{choice} · {}",
                                if *value { "true" } else { "false" }
                            )));
                        }
                    });
                }
                if let Some(t) = w.traces.iter().find(|t| t.subject == self.subject) {
                    let details = t
                        .steps
                        .last()
                        .map(|s| s.reference.as_str())
                        .unwrap_or("Unresolved");
                    ui.label(body(&t.reason));
                    ui.label(mono(format!(
                        "Terminal  {}    ·    {}",
                        t.terminal, details
                    )));
                    ui.separator();
                    Grid::new("trace_steps")
                        .num_columns(3)
                        .spacing([12., 7.])
                        .striped(true)
                        .show(ui, |ui| {
                            for (n, s) in t.steps.iter().enumerate() {
                                let show = format!("{} · {}", n + 1, s.stage);
                                if tab(ui, &show, self.step == Some(n)).clicked() {
                                    self.step = Some(n);
                                }
                                ui.label(small(format!("{:?}", s.phase)));
                                ui.label(body(&s.decision)).on_hover_text(&s.reference);
                                ui.end_row();
                            }
                        });
                } else {
                    ui.label(body("This trajectory is outside the completed prefix."));
                }
            }
        });
    }
    fn inspector(&self, ui: &mut Ui, r: &Review) {
        ui.label(caption("REVIEW DETAILS"));
        ui.add_space(6.);
        ui.label(body("A model check covers the selected evidence. Actual fulfillment, installation and recovery need independent records."));
        ui.separator();
        let answer = &r.output.analysis;
        let flow = match answer {
            Answer::Flow(f) => Some(f.as_ref()),
            Answer::Incident(i) => Some(&i.network),
            _ => None,
        };
        if let Some(f) = flow {
            let trace = f
                .worlds
                .get(self.world)
                .and_then(|w| w.traces.iter().find(|t| t.subject == self.subject));
            if let Some(t) = trace {
                label(ui, &f.caption(t.subject));
                if f.worlds.len() > 1 {
                    if let Some(v) = f.verdict(t.subject) {
                        fact(ui, "Across alternatives", v.label());
                    }
                    label(
                        ui,
                        &format!(
                            "SELECTED ALTERNATIVE  {} / {}",
                            self.world + 1,
                            f.worlds.len()
                        ),
                    );
                }
                if !t.attribution.is_empty() {
                    fact(ui, "Packet property", t.packet.label());
                    for control in &t.attribution {
                        fact(ui, &control.requirement.rule, control.verdict.label());
                    }
                }
                if let Some(p) = &t.payload {
                    fact(
                        ui,
                        "Response",
                        format!("{} B on MTU {}", p.wire_bytes, p.profile.mtu),
                    );
                    if p.fragmented {
                        ui.label(small(&p.reason));
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(small("This trace"));
                    verdict(ui, t.result);
                });
                if let Some(step) = self
                    .step
                    .and_then(|i| t.steps.get(i))
                    .or_else(|| t.steps.last())
                {
                    ui.label(headline(&step.stage, 18.));
                    fact(ui, "Phase", format!("{:?}", step.phase));
                    fact(ui, "Leg", step.leg.clone());
                    fact(ui, "Direction", step.direction.clone());
                    fact(ui, "Epoch", step.epoch.clone());
                    label(ui, "MATCHED EVIDENCE");
                    ui.label(mono(&step.reference));
                    for (k, hdr) in [
                        ("ORIGINAL", step.original),
                        ("BEFORE", step.before),
                        ("AFTER", step.after),
                    ] {
                        label(ui, k);
                        ui.add(Label::new(mono(hdr.describe())).wrap());
                    }
                }
                if let Some(established) = t.database_established {
                    fact(
                        ui,
                        "Database session",
                        if established {
                            "Established"
                        } else {
                            "Failed before establishment"
                        },
                    );
                }
                if let Some(sent) = t.application_sent {
                    fact(
                        ui,
                        "Database request",
                        if sent {
                            "Sent in model"
                        } else {
                            "Cannot be sent"
                        },
                    );
                }
            }
            ui.separator();
            label(ui, "NEXT EVIDENCE");
            for n in &f.next_steps {
                ui.label(body(n));
            }
            return;
        }
        details::focus(ui, answer);
        label(ui, "QUESTION PROFILE");
        fact(ui, "Selected study", title(r.document.study()));
        fact(
            ui,
            "Evaluation",
            if r.output.complete {
                "Complete"
            } else {
                "Partial"
            },
        );
        ui.label(small(if r.output.complete {
            "Local reviews retain both the original input and computed answer."
        } else {
            "An incomplete evaluation has no completed digest."
        }));
        if let Some(digest) = &r.output.result_digest {
            label(ui, "ANSWER COMMITMENT");
            ui.add(Label::new(mono(digest)).wrap().selectable(true));
        }
    }
    fn show_history(&mut self, ui: &mut Ui, h: &history::Report) {
        card().show(ui, |ui| {
            fill(ui);
            ui.label(headline(
                if h.r.applicable() {
                    "Historical attempt T"
                } else {
                    "Dispatch evidence"
                },
                22.,
            ));
            if let Some(q) = &h.t.selection {
                details::selection(ui, q);
                return;
            }
            fact(ui, "Possible members", h.t.candidates.join(", "));
            fact(
                ui,
                "Actual handler",
                h.t.handler.as_deref().unwrap_or("Unknown"),
            );
            if h.t.no_dispatch_possible {
                ui.label(body(
                    "The evidence also allows an attempt with no dispatch.",
                ));
            }
            for w in &h.t.windows {
                ui.horizontal_wrapped(|ui| {
                    ui.label(mono(format!("[{} – {})", clock(w.from), clock(w.until))));
                    ui.label(body(
                        w.members
                            .iter()
                            .map(|m| m.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                    ));
                });
            }
        });
        if !h.r.applicable() {
            return;
        }
        ui.add_space(10.);
        card().show(ui, |ui| {
            fill(ui);
            ui.label(headline("Historical attempt R", 22.));
            fact(ui, "Handler", h.r.handler.as_deref().unwrap_or("Unknown"));
            fact(
                ui,
                "Transport",
                match h.r.pre_existing {
                    Some(true) => "Already established",
                    Some(false) => "Not previously established",
                    None => "Unknown",
                },
            );
            Grid::new("history-stages")
                .striped(true)
                .num_columns(3)
                .spacing([14., 8.])
                .show(ui, |ui| {
                    for (title, x) in [
                        ("Dispatch", &h.r.dispatch),
                        ("Database receipt", &h.r.database_receipt),
                        ("Return discard", &h.r.drop),
                        ("Complete reply to B", &h.r.delivery),
                        ("Client timeout", &h.r.timeout),
                        ("Proxy output ready", &h.r.ready),
                        ("Deadline interference", &h.r.deadline_breach),
                        ("Business commitment", &h.r.commit),
                        ("Commit timeliness", &h.r.commit_timeliness),
                        ("Uniqueness", &h.r.exactly_once),
                    ] {
                        ui.label(body(title));
                        let color = match x.state {
                            history::State::Observed => BRAND,
                            history::State::Conflict | history::State::Failed => RED,
                            _ => AMBER,
                        };
                        ui.label(headline(format!("{:?}", x.state), 13.).color(color));
                        ui.label(small(x.witnesses.join(", ")))
                            .on_hover_text(x.unresolved.as_deref().unwrap_or("Linked evidence"));
                        ui.end_row();
                    }
                });
            fact(
                ui,
                "Cause",
                if h.r.cause == history::Cause::StallPreventedDeadline {
                    "Linked stall prevented this response meeting the deadline"
                } else {
                    "Unresolved"
                },
            );
            if !h.r.missing.is_empty() {
                ui.label(small(format!(
                    "Response bytes still unwitnessed: {:?}",
                    h.r.missing
                        .iter()
                        .map(|r| (r.start, r.end))
                        .collect::<Vec<_>>()
                )));
            }
        });
        if !h.conflicts.is_empty() {
            ui.add_space(10.);
            card().show(ui, |ui| {
                fill(ui);
                ui.label(headline("Conflicting evidence", 19.).color(RED));
                for x in &h.conflicts {
                    ui.label(body(&x.detail))
                        .on_hover_text(x.witnesses.join(", "));
                }
            });
        }
    }
    fn show_service(ui: &mut Ui, s: &service::Report) {
        ui.horizontal_wrapped(|ui| {
            fact(ui, "Requests", s.requests.len().to_string());
            fact(
                ui,
                "Shared upstream connections",
                s.backend_connections.len().to_string(),
            );
        });
        for window in &s.dispatch_windows {
            ui.add_space(8.);
            card().show(ui, |ui| {
                fill(ui);
                ui.label(headline(
                    format!("Dispatch window · {}", window.key.attempt),
                    19.,
                ));
                fact(ui, "Cross-study link", format!("{:?}", window.status));
                details::selection(ui, &window.selection);
            });
        }
        for r in &s.requests {
            ui.add_space(10.);
            card().show(ui, |ui| {
                fill(ui);
                ui.label(headline(format!("{} · {}", r.id, r.operation), 20.));
                for a in &r.attempts {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(mono(&a.id));
                        verdict(ui, a.dispatch.verdict);
                        ui.label(body(a.member.as_deref().unwrap_or("No proven member")));
                        ui.label(small(&a.dispatch.reason))
                            .on_hover_text(a.dispatch.witnesses.join(", "));
                    });
                    if !a.eligible_possible.is_empty() {
                        egui::CollapsingHeader::new("Eligibility across the attempt")
                            .id_salt(("eligibility", &r.id, &a.id))
                            .show(ui, |ui| {
                                fact(ui, "At some point", a.eligible_possible.join(", "));
                                fact(
                                    ui,
                                    "Throughout",
                                    if a.eligible_whole_window.is_empty() {
                                        "No member established".into()
                                    } else {
                                        a.eligible_whole_window.join(", ")
                                    },
                                );
                                if let Some(m) = &a.eligible_at_dispatch {
                                    fact(ui, "At dispatch", m.join(", "));
                                }
                                ui.label(small(&a.dispatch_membership.reason));
                            });
                    }
                    if let Some(origin) = &a.response_origin {
                        fact(ui, "Response origin", format!("{origin:?}"));
                    }
                    if let Some(stream) = &a.backend_stream {
                        fact(ui, "Backend stream", stream);
                    }
                    if let Some(t) = &a.cached_transaction {
                        fact(ui, "Cached transaction", t);
                    }
                    if let Some(conn) = &a.connection {
                        fact(ui, "Connection", conn);
                    }
                    if a.timeout.verdict == Verdict::Clear {
                        ui.label(small("Timeout witnessed").color(AMBER));
                    }
                }
                ui.separator();
                fact(ui, "Commit deadline", clock(r.deadline));
                if let Some(d) = r.fulfillment_deadline {
                    fact(ui, "Fulfillment deadline", clock(d));
                }
                for (label, c) in [
                    ("Matching commit", &r.matching_effect),
                    ("Match by deadline", &r.matching_by_deadline),
                    ("Effect requirement", &r.effect),
                    ("Payload identity", &r.payload_identity),
                    ("Fulfillment observed", &r.fulfillment_observed),
                    ("Exactly once", &r.exactly_once),
                    ("Fulfillment", &r.fulfillment),
                    ("Owner acceptance", &r.owner_acceptance),
                ] {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(body(label));
                        verdict(ui, c.verdict);
                        ui.label(small(&c.reason))
                            .on_hover_text(c.witnesses.join(", "));
                    });
                }
            });
        }
    }
    fn show_capacity(ui: &mut Ui, c: &capacity::Report) {
        if c.review.is_some() {
            details::capacity_vectors(ui, c);
            return;
        }
        ui.columns(3, |cols| {
            for ((label, result), col) in [
                ("Current", c.current),
                ("Some allocation", c.existence),
                ("Robust", c.robust),
            ]
            .into_iter()
            .zip(cols)
            {
                card().show(col, |ui| {
                    fill(ui);
                    ui.label(caption(label));
                    verdict(ui, result);
                });
            }
        });
        for (i, w) in c.worlds.iter().enumerate() {
            ui.add_space(10.);
            card().show(ui, |ui| {
                fill(ui);
                ui.label(headline(
                    format!("Assignment set {} · {:?}", i + 1, w.selector),
                    19.,
                ));
                ui.label(body(if w.overlap {
                    "Reservations overlap"
                } else {
                    "Reservations do not overlap"
                }));
                Grid::new(("capacity", i))
                    .striped(true)
                    .num_columns(5)
                    .spacing([15., 8.])
                    .show(ui, |ui| {
                        for v in [
                            "Ordered pair",
                            "A slots",
                            "B slots",
                            "Same supply",
                            "Result",
                        ] {
                            ui.label(caption(v));
                        }
                        ui.end_row();
                        for a in &w.assignments {
                            ui.label(mono(format!("{:?}", a.pair)));
                            ui.label(mono(a.peak_a.to_string()));
                            ui.label(mono(a.peak_b.to_string()));
                            ui.label(mono(a.shared_peak.map_or("—".into(), |x| x.to_string())));
                            verdict(ui, a.result);
                            ui.end_row();
                        }
                    });
            });
        }
        for n in &c.next_steps {
            ui.label(small(n));
        }
    }
    fn observe_controls(&mut self, ui: &mut Ui, r: &Review) {
        if !matches!(&r.output.analysis, Answer::Flow(_) | Answer::Direct(_)) || !r.output.complete
        {
            return;
        }
        if let Some(root) = self.saved.clone() {
            ui.add_enabled_ui(self.pending.is_none() && self.failed.is_none(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    if tab(ui, "Blank observation form…", false).clicked()
                        && let Some(p) = picker().set_file_name("observations.json").save_file()
                    {
                        self.start(
                            Job::Template(r.clone(), root.clone(), p, Form::Blank),
                            ui.ctx(),
                        );
                    }
                    if let twin_explain::case::Evidence::Flow(data) = &r.document.evidence
                        && r.selection.is_none()
                        && twin_explain::linkage::forecast().is_ok_and(|x| x == **data)
                    {
                        ui.menu_button("Sample observations", |ui| {
                            for (label, name, kind) in [
                                ("Linked operation", "operation.json", Form::Operation),
                                ("Two identity issuers", "dual-issuer.json", Form::Issuer),
                                ("Payload identity", "payload.json", Form::Payload),
                            ] {
                                if ui.button(label).clicked() {
                                    ui.close();
                                    if let Some(p) = picker().set_file_name(name).save_file() {
                                        self.start(
                                            Job::Template(r.clone(), root.clone(), p, kind),
                                            ui.ctx(),
                                        );
                                    }
                                }
                            }
                        });
                    }
                    if tab(ui, "Check observations…", false).clicked()
                        && let Some(p) = picker().add_filter("Observations", &["json"]).pick_file()
                    {
                        self.observation = None;
                        self.start(Job::Observe(r.clone(), root, p), ui.ctx());
                    }
                });
            });
            if let Some(a) = &self.observation {
                details::result(ui, a);
            }
        } else {
            ui.label(small(
                "Save this forecast before checking independent observations.",
            ));
        }
        ui.add_space(7.);
    }
    fn show_answer(&mut self, ui: &mut Ui, r: &Review) {
        match &r.output.analysis {
            Answer::Flow(f) => self.show_flow(ui, f),
            Answer::Restore(f) => details::restore(ui, f),
            Answer::Worlds(f) => details::worlds(ui, f),
            Answer::Direct(f) => details::translated(ui, f, &mut self.world),
            Answer::Incident(i) => {
                ui.horizontal_wrapped(|ui| {
                    for (n, out) in [
                        ("Fresh network", i.network_contract),
                        ("Service", i.service),
                        ("Recovery", i.recovery),
                        ("Owner decision", i.owner_acceptance),
                    ] {
                        ui.label(small(n));
                        verdict(ui, out);
                    }
                });
                ui.add_space(9.);
                egui::CollapsingHeader::new("Fresh network forecast")
                    .default_open(false)
                    .show(ui, |ui| self.show_flow(ui, &i.network));
                ui.add_space(10.);
                self.show_history(ui, &i.history);
            }
            Answer::History(h) => self.show_history(ui, h),
            Answer::Service(s) => Self::show_service(ui, s),
            Answer::Capacity(c) => Self::show_capacity(ui, c),
            Answer::Cohort(c) => details::cohort(ui, c),
            Answer::Compare(c) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(body("Warehouse"));
                    verdict(ui, c.warehouse);
                    ui.label(body("Isolation"));
                    verdict(ui, c.isolation);
                    ui.label(body("Same outcomes"));
                    verdict(ui, c.predicate_equivalence);
                });
                for change in &c.changes {
                    ui.add_space(10.);
                    card().show(ui, |ui| {
                        fill(ui);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(headline(c.baseline.caption(change.subject), 18.));
                            verdict(ui, change.before);
                            ui.label(body("→"));
                            verdict(ui, change.after);
                        });
                        if let Some(stage) = &change.first_stage {
                            fact(ui, "First difference", stage);
                        }
                        if let Some(control) = &change.first_control {
                            ui.label(mono(control));
                        }
                        if let Some(step) = &change.candidate_step {
                            ui.label(small(format!(
                                "{:?} · {} · {}",
                                step.phase, step.leg, step.decision
                            )));
                        }
                    });
                }
            }
            Answer::Order(o) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(small("Applied logical budget"));
                    let mut requested = r.budget;
                    if crate::accessibility::named(
                        ui.add_enabled(
                            self.pending.is_none(),
                            egui::DragValue::new(&mut requested).range(0..=4096),
                        ),
                        "Computation budget",
                    )
                    .changed()
                    {
                        let original = self.limit;
                        self.limit = requested;
                        self.start(Job::Repeat(r.clone(), self.case.clone()), ui.ctx());
                        self.limit = original;
                    }
                });
                fact(ui, "Committed prefix", format!("{:?}", o.prefix));
                fact(ui, "Outside prefix", format!("{:?}", o.remaining));
                if let Some(w) = &o.witness {
                    fact(ui, "Decisive witness", w);
                }
            }
        }
    }
    pub(super) fn show(&mut self, ctx: &Context) {
        self.poll(ctx);
        #[cfg(feature = "capture")]
        if self.qa.is_some()
            && std::env::var("S2_VIEW").is_ok_and(|v| v.starts_with("observed."))
            && self.pending.is_none()
            && self.failed.is_none()
            && self.observation.is_none()
            && let (Some(review), Some(root)) = (self.current.clone(), self.saved.clone())
        {
            self.start(
                Job::Observe(
                    review,
                    root,
                    std::env::current_dir().unwrap().join("observed.json"),
                ),
                ctx,
            );
        }
        SidePanel::left("s2_navigation")
            .exact_width(202.)
            .resizable(false)
            .frame(Frame::new().fill(NAVY).inner_margin(16))
            .show(ctx, |ui| {
                crate::accessibility::region(
                    ScrollArea::vertical()
                        .id_salt("study-index")
                        .show(ui, |ui| self.rail(ui)),
                    ui,
                    "Study navigation",
                );
            });
        TopBottomPanel::top("s2_actions")
            .frame(
                Frame::new()
                    .fill(WHITE)
                    .inner_margin(Margin::symmetric(22, 12)),
            )
            .show(ctx, |ui| self.header(ui));
        let current = self.current.clone();
        if let Some(r) = &current {
            SidePanel::right("s2_detail")
                .exact_width(283.)
                .resizable(false)
                .frame(Frame::new().fill(WHITE).inner_margin(17))
                .show(ctx, |ui| {
                    crate::accessibility::region(
                        ScrollArea::vertical()
                            .id_salt("s2-detail-inner")
                            .show(ui, |ui| self.inspector(ui, r)),
                        ui,
                        "Explanation details",
                    )
                });
        }
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(PAPER)
                    .inner_margin(Margin::symmetric(21, 18)),
            )
            .show(ctx, |ui| {
                if let Some(p) = &self.pending {
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.label(body(format!("Pending · {}", p.name)));
                        if !p.write && action(ui, "Cancel", false).clicked() {
                            p.stop.store(true, Ordering::Release);
                        }
                    });
                }
                if let Some(n) = &self.notice {
                    ui.label(body(n).color(BRAND));
                }
                if let Some(e) = &self.failed {
                    ui.label(body(e).color(RED));
                    if current.is_some() && tab(ui, "Keep applied review", false).clicked() {
                        self.failed = None;
                    }
                }
                if let Some(r) = &current {
                    let s = r.document.study();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(headline(title(s), 29.));
                        details::badge_for(ui, &r.output.analysis);
                    });
                    ui.label(body(teaching(s)));
                    ui.add_space(8.);
                    self.tabs(ui, s);
                    ui.add_space(9.);
                    crate::accessibility::region(
                        ScrollArea::vertical()
                            .id_salt(("s2_review", s.label(), &self.case))
                            .show(ui, |ui| {
                                self.observe_controls(ui, r);
                                self.show_answer(ui, r);
                            }),
                        ui,
                        "Study results",
                    );
                } else if let Some(value) = self.limited.clone() {
                    use twin_explain::case::Limited;
                    ui.label(headline("Limited evidence", 26.));
                    match &value {
                        Limited::Timeout(item) => fact(
                            ui,
                            "Timeout witnessed",
                            if item.timeout_observed {
                                "Yes"
                            } else {
                                "Unverified"
                            },
                        ),
                        Limited::Allocation(item) => {
                            verdict(ui, item.result);
                            ui.label(body(&item.next_step));
                        }
                    }
                    if ui
                        .add_enabled(
                            self.pending.is_none() && self.failed.is_none(),
                            egui::Button::new("Save limited summary…"),
                        )
                        .clicked()
                        && let Some(path) =
                            picker().set_file_name("Orders-summary.json").save_file()
                    {
                        self.start(Job::WriteLimited(value, path), ui.ctx());
                    }
                } else if self.pending.is_none() {
                    ui.label(headline("Select an exercise to begin", 23.));
                }
            });
        #[cfg(feature = "capture")]
        if (self.current.is_some() || self.limited.is_some())
            && self.pending.is_none()
            && let Some(q) = &mut self.qa
        {
            match std::env::var("S2_VIEW").as_deref() {
                Ok("limited.entitled") => assert!(
                    matches!(&self.limited,Some(twin_explain::case::Limited::Allocation(x)) if x.result==Verdict::Clear)
                ),
                Ok(v) if v.starts_with("observed.") => {
                    let a = self
                        .observation
                        .as_deref()
                        .expect("missing measured result");
                    let q = a.linkage.as_deref().expect("missing operation study");
                    assert_eq!(q.owner_acceptance, Verdict::Hold);
                    assert_eq!(q.joined, Verdict::Clear);
                    if v == "observed.issuer" {
                        assert!(!q.equivalence_witnesses.is_empty())
                    }
                    if v == "observed.payload" {
                        assert_eq!(q.payload_bound_effect, Verdict::Clear)
                    }
                }
                Ok("reopen.order") => assert!(
                    self.current
                        .as_ref()
                        .is_some_and(|r| r.budget == 2 && self.limit == 2)
                ),
                _ => {}
            }
            q.step(ctx)
        }
    }
}
#[cfg(feature = "capture")]
struct Check {
    frames: u32,
}
#[cfg(feature = "capture")]
impl Check {
    fn new() -> Self {
        Self { frames: 0 }
    }
    fn step(&mut self, ctx: &Context) {
        self.frames += 1;
        if self.frames == 5 {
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
            assert!(
                dir.parent()
                    .is_some_and(|p| p == Path::new(r"C:\NetworkTwin\Private\S2\R2\validation"))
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
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if self.frames > 250 {
            ctx.send_viewport_cmd(ViewportCommand::Close)
        }
        ctx.request_repaint_after(Duration::from_millis(40));
    }
}
