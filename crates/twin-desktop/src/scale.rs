//! S5 scale studies. Display decisions from twin_scale, never decide them here.
//! The room has its own state and is deliberately outside study file handling.
use crate::paint::*;
use eframe::egui::{self, *};
use std::sync::Arc;
use twin_scale::{Grade, KINDS, Review, examples, heading};

mod chrome;
mod editor;
mod inspect;
mod jobs;
mod plot;
mod room;
#[cfg(test)]
mod tests;

use editor::Draft;
use inspect::Inspector;
use jobs::{Case, File, Origin, Outcome, Refusal, Reply, Request, Task};

const FIRST: &str = "team";
const START: &str = "lost-ack";
const LIGHT_RED: Color32 = Color32::from_rgb(255, 234, 233);
const STATES: [Grade; 3] = [Grade::Block, Grade::Hold, Grade::Clear];

fn status(grade: Grade) -> (&'static str, Color32, Color32) {
    match grade {
        Grade::Clear => ("Clear", BRAND, ICE),
        Grade::Hold => ("Hold", AMBER, WARM),
        Grade::Block => ("Block", RED, LIGHT_RED),
    }
}

fn grade_badge(ui: &mut Ui, grade: Grade) {
    let (name, color, bg) = status(grade);
    badge(ui, name, color, bg);
}

fn pressed(ctx: &Context, modifiers: Modifiers, key: Key) -> bool {
    crate::accessibility::shortcut(ctx, modifiers, key)
}

fn copyable(ui: &mut Ui, text: RichText) {
    ui.add(Label::new(text).wrap().selectable(true));
}

fn first(kind: &'static str) -> Action {
    let slug = if kind == FIRST {
        START
    } else {
        examples(kind).first().map_or("", |pair| pair.0)
    };
    Action::Load(kind, slug)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    Load(&'static str, &'static str),
    Room,
    Session(room::Event),
    ResumeReview,
    Back,
    Open,
    File(File),
    Edit,
    Apply,
    Cancel,
    Revert,
}

struct View {
    case: Arc<Case>,
    prior: Option<Arc<Case>>,
    inspector: Inspector,
}

impl View {
    fn new(case: Arc<Case>, prior: Option<Arc<Case>>) -> Self {
        Self {
            inspector: Inspector::new(&case.review.study),
            case,
            prior,
        }
    }
}

enum Page {
    Start,
    Empty,
    Study(Box<View>),
    Draft(Box<Draft>),
    Withheld(Refusal),
    Room,
}

pub(super) struct Workspace {
    kind: &'static str,
    page: Page,
    room: room::Room,
    parked: Option<Box<View>>,
    pending: Option<Task>,
    notice: Option<Result<&'static str, String>>,
    // Distinct text, focus and scroll identities even when reloading the same example.
    revision: u64,
}

impl Workspace {
    pub(super) fn new() -> Self {
        Self {
            kind: FIRST,
            page: Page::Start,
            room: room::Room::default(),
            parked: None,
            pending: None,
            notice: None,
            revision: 0,
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.pending.is_none()
            && matches!(self.page, Page::Study(_) | Page::Withheld(_) | Page::Room)
    }

    pub(super) fn select_example(&mut self, ctx: &Context, kind: &'static str, slug: &'static str) {
        if self.locked() {
            return;
        }
        self.replace(ctx, Page::Empty);
        self.kind = kind;
        self.begin(ctx, Request::Example(kind, slug));
    }

    #[cfg(feature = "capture")]
    pub(super) fn select_stored(&mut self, name: &str) -> bool {
        self.select_room();
        self.room.load_recorded(name)
    }
    #[cfg(feature = "capture")]
    pub(super) fn inspect_stored(&mut self, ctx: &Context, name: &str) -> bool {
        self.select_stored(name)
            && twin_scale::successor::request("new", "orders", "changed", "history", None)
                .is_ok_and(|q| self.room.inspect_recorded(ctx, q))
    }

    #[cfg(feature = "capture")]
    pub(super) fn inspection_ready(&self) -> Option<bool> {
        self.room.inspection_ready()
    }

    pub(super) fn select_room(&mut self) {
        if !self.locked() {
            self.room.hide_inspection();
            if !matches!(self.page, Page::Room) {
                self.parked = match std::mem::replace(&mut self.page, Page::Room) {
                    Page::Study(view) => Some(view),
                    _ => None,
                };
            }
            self.notice = None;
            self.revision += 1;
        }
    }

    fn locked(&self) -> bool {
        self.pending.is_some() || matches!(self.page, Page::Draft(_))
    }

    fn replace(&mut self, ctx: &Context, page: Page) {
        self.room.hide_inspection();
        if matches!(self.page, Page::Draft(_)) {
            editor::forget(ctx);
        }
        self.parked = None;
        self.page = page;
        self.revision += 1;
        self.notice = None;
        ctx.request_repaint();
    }

    fn begin(&mut self, ctx: &Context, request: Request) {
        if self.pending.is_some() {
            return;
        }
        self.notice = None;
        let opening = matches!(&request, Request::Open);
        match Task::start(ctx, request) {
            Ok(task) => self.pending = Some(task),
            Err(error) => self.complete(ctx, Err(error), opening),
        }
    }

    fn complete(&mut self, ctx: &Context, outcome: Outcome, opening: bool) {
        self.pending = None;
        match outcome {
            Ok(Reply::Applied(case)) => {
                let prior = match &self.page {
                    Page::Draft(draft) => Some(draft.original.case.clone()),
                    _ => None,
                };
                self.kind = case.kind;
                self.replace(ctx, Page::Study(Box::new(View::new(case, prior))));
            }
            Ok(Reply::Withheld(denial)) => {
                self.kind = denial.kind;
                self.replace(ctx, Page::Withheld(denial));
            }
            Ok(Reply::Notice(message)) => self.notice = Some(Ok(message)),
            Ok(Reply::Cancelled) => {}
            Err(error) => {
                // A failed Open must never leave an earlier answer under a new
                // file selection. A failed draft stays visibly unreviewed.
                if opening {
                    self.replace(ctx, Page::Empty);
                }
                self.notice = Some(Err(error));
            }
        }
        ctx.request_repaint();
    }

    fn poll(&mut self, ctx: &Context) {
        let Some(task) = &self.pending else { return };
        if task.writing && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        if let Some(result) = task.poll(ctx) {
            self.complete(ctx, result, task.opening);
        }
    }

    fn dispatch(&mut self, ctx: &Context, action: Action) -> bool {
        if self.pending.is_some() {
            return false;
        }
        if let Page::Draft(draft) = &self.page {
            match action {
                Action::Cancel => {
                    let restored =
                        View::new(draft.original.case.clone(), draft.original.prior.clone());
                    self.replace(ctx, Page::Study(Box::new(restored)));
                }
                Action::Apply if draft.can_review() => {
                    self.begin(ctx, Request::Evaluate(draft.bytes()));
                }
                _ => {}
            }
            return false;
        }
        match action {
            Action::Back => {
                self.room.hide_inspection();
                return true;
            }
            Action::Room => self.select_room(),
            Action::ResumeReview if matches!(self.page, Page::Room) => {
                if let Some(view) = self.parked.take() {
                    self.kind = view.case.kind;
                    self.replace(ctx, Page::Study(view));
                }
            }
            Action::Session(event) if matches!(self.page, Page::Room) => {
                self.room.dispatch(ctx, event);
            }
            Action::Load(kind, slug) => self.select_example(ctx, kind, slug),
            Action::Open if !matches!(self.page, Page::Room) => self.begin(ctx, Request::Open),
            Action::File(which) => {
                if let Page::Study(view) = &self.page {
                    self.begin(ctx, Request::File(which, view.case.clone()));
                }
            }
            Action::Edit => {
                if let Page::Study(view) = &self.page {
                    let draft = Draft::new(view.case.clone(), view.prior.clone());
                    editor::forget(ctx);
                    self.replace(ctx, Page::Draft(Box::new(draft)));
                }
            }
            Action::Revert => {
                if let Page::Study(view) = &self.page
                    && let Some(prior) = view.prior.clone()
                {
                    self.kind = prior.kind;
                    self.replace(ctx, Page::Study(Box::new(View::new(prior, None))));
                }
            }
            _ => {}
        }
        ctx.request_repaint();
        false
    }

    fn shortcuts(&mut self, ctx: &Context) -> Option<Action> {
        if self.pending.is_some() || Popup::is_any_open(ctx) {
            return None;
        }
        let command = Modifiers::COMMAND;
        if matches!(self.page, Page::Draft(_)) {
            return pressed(ctx, command, Key::Enter).then_some(Action::Apply);
        }
        if let Some(route) = chrome::shortcut(ctx) {
            return Some(route);
        }
        if matches!(self.page, Page::Room) {
            return None;
        }
        if pressed(ctx, command, Key::O) {
            return Some(Action::Open);
        }
        if let Page::Study(view) = &mut self.page {
            for (key, action) in [(Key::E, Action::Edit), (Key::S, Action::File(File::Save))] {
                if pressed(ctx, command, key) {
                    return Some(action);
                }
            }
            view.inspector.keys(ctx, &view.case.review.study);
        }
        None
    }

    pub(super) fn guard_close(&mut self, ctx: &Context) {
        self.room.guard_close(ctx);
    }

    pub(super) fn show(&mut self, ctx: &egui::Context) -> bool {
        self.draw(ctx)
            .is_some_and(|action| self.dispatch(ctx, action))
    }

    fn draw(&mut self, ctx: &Context) -> Option<Action> {
        // Protect writes already in flight. A close request consumes this pass
        // even if we cancel the close. Never start a new job on that release.
        self.guard_close(ctx);
        let closing = ctx.input(|i| i.viewport().close_requested());
        if !closing && matches!(self.page, Page::Start) {
            self.select_example(ctx, FIRST, START);
        }
        self.poll(ctx);
        let mut event = if closing { None } else { self.shortcuts(ctx) };
        let compact = ctx.screen_rect().width() < 1160.;
        let live = matches!(self.page, Page::Room);
        SidePanel::left("s5-nav")
            .resizable(false)
            .exact_width(if compact { 207. } else { 229. })
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(NAVY)
                    .inner_margin(Margin::symmetric(12, 15)),
            )
            .show(ctx, |ui| {
                chrome::rail(ui, self.kind, live, !closing && !self.locked(), &mut event);
            });

        let margin = if compact {
            Margin::symmetric(15, 13)
        } else {
            Margin::symmetric(23, 18)
        };
        CentralPanel::default()
            .frame(Frame::new().fill(PAPER).inner_margin(margin))
            .show(ctx, |ui| {
                if closing {
                    ui.disable();
                }
                ui.spacing_mut().item_spacing.y = if compact { 8. } else { 11. };
                if let Some(task) = &self.pending {
                    chrome::busy(ui, task);
                } else if live {
                    // A keyboard or rail navigation takes precedence over a
                    // simultaneous button release, including inspection reads.
                    if self.parked.is_some() {
                        ui.horizontal_wrapped(|ui|{
                            if action(ui,"Return to review",false).clicked() && event.is_none() {
                                event=Some(Action::ResumeReview);
                            }
                            ui.label(small("Sessions use built-in tutorials. Save edits before changing studies or closing."));
                        });
                    }
                    if event.is_none() {
                        event = self.room.ui(ui).map(Action::Session);
                    }
                } else {
                    self.study(ui, &mut event);
                }
            });
        if closing { None } else { event }
    }

    fn study(&mut self, ui: &mut Ui, event: &mut Option<Action>) {
        let kind = self.kind;
        let can_read = self.ready() && matches!(self.page, Page::Study(_));
        if !matches!(self.page, Page::Draft(_)) {
            chrome::header(ui, kind, can_read, event);
            let source = match &self.page {
                Page::Study(view) => Some(&**view),
                _ => None,
            };
            chrome::scenarios(ui, kind, source, event);
        }
        if let Some(message) = &self.notice
            && chrome::notice(ui, message)
        {
            self.notice = None;
        }
        match &mut self.page {
            Page::Draft(draft) => {
                if draft.show(ui, event) && self.notice.take().is_some() {
                    ui.ctx()
                        .request_discard("Draft changed after a failed review");
                }
            }
            Page::Study(view) => {
                crate::accessibility::region(
                    ScrollArea::vertical()
                        .id_salt(("s5-review", self.revision))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.push_id(("s5-content", self.revision), |ui| {
                                view.inspector.show(ui, &view.case.review);
                            });
                        }),
                    ui,
                    "Scale review",
                );
            }
            Page::Withheld(explanation) => chrome::denial(ui, explanation),
            _ => {
                card().show(ui, |ui| {
                    fill(ui);
                    ui.label(headline("No review loaded", 20.));
                    ui.label(body(
                        "Pick a synthetic example or open a local S5 input on C:.",
                    ));
                    if action(ui, "Load first example", true).clicked() {
                        *event = Some(first(kind));
                    }
                });
            }
        }
    }
}
