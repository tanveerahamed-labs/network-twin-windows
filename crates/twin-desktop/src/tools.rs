//! Operator workspace integrated with the original S3 review screen.
//! All input, computation, persistence and comparison use the same APIs
//! as the packaged CLI. Workers return a complete view or leave it intact.
use crate::{menus, paint::*, picker};
use anyhow::{Context as _, Result, ensure};
use eframe::egui::{
    CentralPanel, Context, DragValue, Frame, Margin, ScrollArea, SidePanel, TopBottomPanel, Ui,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::Duration,
};
use twin_compare::{
    change, rollout,
    workspace::{Analysis, Study},
};
use twin_core::{Audience, wire::Form};
use twin_runtime::{
    compare::{
        self,
        tools::{self, Session, Stored},
    },
    recipient_trust as trust, replay, windows_time,
};

mod actions;
#[cfg(feature = "capture")]
mod capture;
mod diagrams;
mod records;

#[derive(Clone)]
struct Opened {
    session: Session,
    prior: Option<Stored>,
    name: String,
    zone: Option<windows_time::Projection>,
    zone_request: Option<String>,
    baseline: Option<Session>,
    comparison: Option<tools::Difference>,
}
impl Opened {
    fn new(session: Session, name: String, zone: Option<&str>) -> Result<Self> {
        let display = match &session.output().analysis {
            Analysis::Validity(r) => Some(tools::display_time(r, zone)?),
            _ => None,
        };
        Ok(Self {
            prior: session.stored().cloned(),
            session,
            name,
            zone: display,
            zone_request: zone.map(str::to_owned),
            baseline: None,
            comparison: None,
        })
    }
    fn replace(&self, next: Session) -> Result<Self> {
        let mut new = Self::new(next, "Edited selection".into(), None)?;
        new.prior.clone_from(&self.prior);
        let baseline = self.baseline.as_ref().unwrap_or(&self.session);
        new.baseline = Some(baseline.clone());
        if self.session.study() == Study::Rollout {
            new.comparison = Some(tools::compare(baseline, &new.session)?);
        }
        Ok(new)
    }
}

#[derive(Default)]
enum Page {
    #[default]
    Intro,
    Study(Arc<Opened>),
    Coverage(Option<Box<change::coverage::Comparison>>),
    Trust(Option<Box<trust::Comparison>>),
}
enum Finished {
    Apply(Page),
    Note(String),
}
impl Finished {
    fn study(page: Opened) -> Self {
        Self::Apply(Page::Study(Arc::new(page)))
    }
}
struct Pending {
    signal: Arc<AtomicBool>,
    results: Receiver<Result<Finished>>,
    writing: bool,
}
impl Drop for Pending {
    fn drop(&mut self) {
        if !self.writing {
            self.signal.store(true, Ordering::Release);
        }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    pub(super) active: bool,
    page: Page,
    parked: Vec<Arc<Opened>>,
    pending: Option<Pending>,
    message: Option<String>,
    error: Option<String>,
    version: usize,
    left: Option<PathBuf>,
    right: Option<PathBuf>,
    scroll: u64,
    #[cfg(feature = "capture")]
    probe: Option<capture::Probe>,
}

impl Panel {
    fn run(
        &mut self,
        ctx: &Context,
        writing: bool,
        work: impl FnOnce(&AtomicBool) -> Result<Finished> + Send + 'static,
    ) {
        if self.pending.is_some() {
            return;
        }
        self.message = None;
        self.error = None;
        let signal = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&signal);
        let (tx, results) = mpsc::sync_channel(1);
        let wake = ctx.clone();
        let worker = std::thread::Builder::new()
            .name("S3-review-tool".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let _ = tx.send(work(&stop));
                wake.request_repaint();
            });
        match worker {
            Ok(_) => {
                self.pending = Some(Pending {
                    signal,
                    results,
                    writing,
                })
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    fn poll(&mut self, ctx: &Context) {
        let Some(job) = &self.pending else { return };
        let result = match job.results.try_recv() {
            Ok(v) => v,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(60));
                return;
            }
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!(
                "Task stopped. Reopen the last complete revision."
            )),
        };
        if self.pending.take().unwrap().signal.load(Ordering::Acquire) {
            self.message = Some("Cancelled. The displayed evidence is unchanged.".into());
            return;
        }
        match result {
            Ok(Finished::Apply(page)) => self.replace_page(page),
            Ok(Finished::Note(text)) => self.message = Some(text),
            Err(e) => self.error = Some(format!("{e:#}")),
        }
    }
    fn replace_page(&mut self, page: Page) {
        if let Page::Study(old) = &self.page {
            let kind = old.session.study();
            self.parked.retain(|s| s.session.study() != kind);
            if !matches!(&page,Page::Study(next) if next.session.study()==kind) {
                self.parked.push(Arc::clone(old));
            }
        }
        if let Page::Study(next) = &page {
            self.parked
                .retain(|s| s.session.study() != next.session.study());
        }
        self.page = page;
        self.message = None;
        self.error = None;
        self.scroll = self.scroll.wrapping_add(1);
    }
    pub(super) fn enter(&mut self, ctx: &Context) {
        self.active = true;
        #[cfg(feature = "capture")]
        if self.initialize_probe(ctx) {
            return;
        }
        if matches!(self.page, Page::Intro) {
            self.example(ctx, Study::Rollout, "second")
        }
    }
    fn example(&mut self, ctx: &Context, study: Study, name: &'static str) {
        self.run(ctx, false, move |stop| {
            let doc = Session::example(study, name, stop)?;
            let zone =
                (cfg!(windows) && study == Study::Validity).then_some("Eastern Standard Time");
            Ok(Finished::study(Opened::new(doc, pretty(name), zone)?))
        });
    }
    fn nav(&mut self, ui: &mut Ui) -> Option<u64> {
        ui.horizontal(|ui| {
            emblem(ui);
            ui.label(headline("Network Twin", 17.).color(WHITE));
        });
        ui.add_space(14.);
        ui.label(caption("S3   /   REVIEW TOOLS").color(MINT));
        if nav_height(ui, "Back to Compare", false, 34.).clicked() {
            self.active = false;
        }
        ui.add_space(10.);
        let current = match &self.page {
            Page::Study(o) => Some(o.session.study()),
            _ => None,
        };
        for study in Study::ALL {
            if nav_height(ui, study.title(), current == Some(study), 34.).clicked()
                && current != Some(study)
            {
                if let Some(i) = self.parked.iter().position(|o| o.session.study() == study) {
                    let stored = self.parked.swap_remove(i);
                    self.replace_page(Page::Study(stored));
                } else {
                    self.example(ui.ctx(), study, study.cases()[0]);
                }
            }
        }
        if nav_height(
            ui,
            "Approval coverage",
            matches!(self.page, Page::Coverage(_)),
            34.,
        )
        .clicked()
        {
            self.replace_page(Page::Coverage(None));
        }
        if nav_height(
            ui,
            "Signer recognition",
            matches!(self.page, Page::Trust(_)),
            34.,
        )
        .clicked()
        {
            self.replace_page(Page::Trust(None));
        }
        ui.add_space(12.);
        ui.label(caption("S3   /   SAVED QUESTIONS").color(MINT));
        for lower in [2, 10] {
            if nav_height(ui, &format!("Interfaces ≥ {lower}"), false, 31.).clicked() {
                self.active = false;
                return Some(lower);
            }
        }
        ui.add_space(14.);
        ui.label(small("Local synthetic evidence").color(MINT));
        ui.label(small("No external actions").color(LIGHT));
        None
    }

    /// The parent routes the two shortcuts through its normal query screen.
    pub(super) fn show(&mut self, ctx: &Context) -> Option<u64> {
        self.poll(ctx);
        let mut request = None;
        SidePanel::left("tools-navigation")
            .exact_width(213.)
            .resizable(false)
            .frame(Frame::new().fill(NAVY).inner_margin(14))
            .show(ctx, |ui| {
                crate::accessibility::region(
                    ScrollArea::vertical().id_salt("tools-nav").show(ui, |ui| {
                        ui.add_enabled_ui(self.pending.is_none(), |ui| {
                            request = self.nav(ui);
                        });
                    }),
                    ui,
                    "Review tools navigation",
                );
            });
        TopBottomPanel::top("tools-actions")
            .frame(
                Frame::new()
                    .fill(WHITE)
                    .inner_margin(Margin::symmetric(17, 10)),
            )
            .show(ctx, |ui| {
                ui.add_enabled_ui(self.pending.is_none(), |ui| self.actions(ui));
            });
        CentralPanel::default().frame(Frame::new().fill(PAPER).inner_margin(Margin::symmetric(21,14))).show(ctx,|ui|{
            if let Some(active)=&self.pending {
                ui.horizontal_wrapped(|ui|{
                    ui.spinner();
                    ui.label(body(if active.writing{"Saving and verifying local records"}else{"Checking the next view"}));
                    if !active.writing && action(ui,"Cancel",false).clicked(){
                        active.signal.store(true,Ordering::Release);
                    }
                });
            }
            if let Some(text)=&self.error{
                    ui.label(body(text).color(RED));
                    ui.label(small("The previous display has been retained. Check your selection before trying again."));
                }
                if let Some(text)=&self.message {ui.label(body(text).color(BRAND));}
            crate::accessibility::region(ScrollArea::vertical().id_salt(("tools-page",self.scroll)).show(ui,|ui|{
                ui.add_enabled_ui(self.pending.is_none(),|ui|self.contents(ui));
            }),ui,"Review tools results");
        });
        #[cfg(feature = "capture")]
        self.capture(ctx);
        request
    }

    fn contents(&mut self, ui: &mut Ui) {
        match &self.page {
            Page::Intro => {
                ui.label(body("Choose a study on the left or open a saved history."));
            }
            Page::Coverage(_) => self.coverage_page(ui),
            Page::Trust(_) => self.trust_page(ui),
            Page::Study(entry) => {
                let page = Arc::clone(entry);
                let study = page.session.study();
                let mut preset = None;
                ui.horizontal_wrapped(|ui| {
                    ui.label(headline(study.title(), 26.));
                    let cases = study.cases();
                    let selected = cases.iter().position(|id| pretty(id) == page.name);
                    preset = menus::choose(
                        ui,
                        ("tool-cases", study.name()),
                        208.,
                        &page.name,
                        cases.len(),
                        selected,
                        |i| pretty(cases[i]),
                    );
                    if let Some(s) = page.session.stored() {
                        badge(
                            ui,
                            &format!("Saved · revision {}", s.position.number),
                            BRAND,
                            ICE,
                        );
                    } else if page.prior.is_some() || page.baseline.is_some() {
                        badge(ui, "Unsaved changes", AMBER, WARM);
                    }
                });
                if let Some(i) = preset {
                    self.example(ui.ctx(), study, study.cases()[i]);
                }
                let id = &page.session.output().revision;
                ui.horizontal_wrapped(|ui| {
                    ui.label(mono(format!("Result {}", &id[..16])))
                        .on_hover_text(id);
                    if let Some(stored) = page.prior.as_ref() {
                        ui.label(small(format!(
                            "{}  ·  revision {}",
                            basename(&stored.folder),
                            stored.position.number
                        )))
                        .on_hover_text(stored.folder.display().to_string());
                    }
                });
                self.study_actions(ui, &page);
                if let Some(diff) = &page.comparison {
                    comparison(ui, diff);
                }
                ui.add_space(6.);
                match &page.session.output().analysis {
                    Analysis::Rollout(r) => {
                        if let Some(edit) = records::rollout(ui, r) {
                            self.run(ui.ctx(), false, move |stop| {
                                let next = match edit {
                                    records::Edit::All => {
                                        page.session.select(rollout::Selection::All, stop)?
                                    }
                                    records::Edit::None => {
                                        page.session.select(rollout::Selection::None, stop)?
                                    }
                                    records::Edit::Toggle(k) => page.session.toggle(&k, stop)?,
                                };
                                Ok(Finished::study(page.replace(next)?))
                            })
                        }
                    }
                    Analysis::Schedule(r) => diagrams::schedule(ui, r),
                    Analysis::Forwarding(r) => diagrams::forwarding(ui, r),
                    Analysis::Validity(r) => {
                        if let Some(zone) = &page.zone {
                            diagrams::civil(ui, r, zone)
                        }
                    }
                    Analysis::Assets(r) => records::assets(ui, r),
                }
            }
        }
    }
}
fn basename(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn pretty(id: &str) -> String {
    let mut name = id.replace('-', " ");
    if let Some(c) = name.get_mut(..1) {
        c.make_ascii_uppercase()
    }
    name
}

fn summary_key(k: &rollout::Key) -> String {
    format!(
        "{} / {} · {} · {}",
        k.phase, k.item, k.serial, k.interface_name
    )
}

fn selection(side: &tools::Side) -> String {
    if side.selected.is_empty() {
        return "None present".into();
    }
    let mut names = side
        .selected
        .iter()
        .take(8)
        .map(summary_key)
        .collect::<Vec<_>>()
        .join(", ");
    if side.selected.len() > 8 {
        names.push_str(&format!(" and {} more", side.selected.len() - 8));
    }
    names
}
fn comparison(ui: &mut Ui, d: &tools::Difference) {
    card().inner_margin(Margin::same(11)).show(ui, |ui| {
        fill(ui);
        ui.horizontal_wrapped(|ui| {
            ui.label(headline("Revision comparison", 15.));
            if d.same_basis {
                badge(ui, "Same basis", BRAND, ICE)
            } else {
                badge(ui, "Changed basis", AMBER, WARM)
            }
            ui.label(body(format!(
                "{} added  ·  {} removed  ·  {} changed",
                d.added.len(),
                d.removed.len(),
                d.changed.len()
            )));
            ui.label(small(if d.evidence_changed {
                "Observations changed"
            } else {
                "Same observations"
            }));
        });
        ui.label(small(if d.same_selection {
            "Same requested selection and scope"
        } else {
            "Selection policy or membership changed"
        }));
        for (label, s) in [("Reference", &d.left), ("Displayed", &d.right)] {
            ui.horizontal_wrapped(|ui| {
                ui.label(headline(label, 13.));
                ui.label(mono(&s.revision[..12]));
                ui.label(body(format!(
                    "{} selected · {} missing · {}",
                    s.selected.len(),
                    s.missing.len(),
                    if s.approved {
                        "Approved"
                    } else {
                        "No current approval"
                    }
                )));
                ui.label(small(s.selection.policy()));
                ui.label(small(selection(s)));
            });
            if !s.missing.is_empty() || s.selected.len() > 8 {
                ui.push_id((label, &s.revision), |ui| {
                    ui.collapsing("Selected and missing identities", |ui| {
                        for key in &s.selected {
                            ui.label(mono(summary_key(key)));
                        }
                        for key in &s.missing {
                            ui.label(mono(format!("Missing · {}", summary_key(key))).color(AMBER));
                        }
                    });
                });
            }
        }
    });
}
