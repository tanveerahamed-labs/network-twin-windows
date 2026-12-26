//! Durable local exercises. The service owns every decision and every disk access.
//! A pending, failed or newly selected session cannot hold an old snapshot.
use super::{copyable, grade_badge};
use crate::paint::*;
use eframe::egui::{self, *};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use twin_scale::service::{self, FLOWS, Snapshot, Step};

mod inspection;
use inspection::Inspection;

#[derive(Default)]
pub(super) struct Room {
    form: Form,
    stage: Stage,
    quiet_until: f64,
    inspection: Inspection,
}

struct Form {
    name: String,
    creating: bool,
    flow: usize,
}

fn suggestion() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("review-{}", now.as_millis())
}

impl Default for Form {
    fn default() -> Self {
        Self {
            name: suggestion(),
            creating: true,
            flow: 0,
        }
    }
}

// Don't trim or truncate. A transformed ID could address a different session.
fn valid(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .bytes()
            .enumerate()
            .all(|(i, c)| c.is_ascii_lowercase() || c.is_ascii_digit() || (i != 0 && c == b'-'))
}

#[derive(Default)]
enum Stage {
    #[default]
    Setup,
    Waiting(Worker),
    Loaded(Box<Snapshot>),
    Failed(Option<Verb>),
    CheckRecovery,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Verb {
    Create,
    Open,
    Advance,
    Refresh,
    Recover,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Event {
    Run(Verb),
    Switch,
    CheckRecovery,
    CancelRecovery,
}

enum Call {
    Create(&'static str),
    Read,
    Advance(String),
    Recover,
}

impl Call {
    fn run(self, name: &str) -> Result<Snapshot, ()> {
        match self {
            Self::Create(flow) => service::create(name, flow),
            Self::Read => service::open(name),
            Self::Advance(revision) => service::step(name, &revision),
            Self::Recover => service::recover(name),
        }
        .map_err(|_| ())
    }
}

struct Worker {
    verb: Verb,
    name: String,
    rx: Receiver<Result<Snapshot, ()>>,
}

impl Worker {
    fn start(ctx: &Context, name: &str, verb: Verb, call: Call) -> Option<Self> {
        let (tx, rx) = mpsc::sync_channel(1);
        let target = name.to_owned();
        let wake = ctx.clone();
        std::thread::Builder::new()
            .name("S5-local-session".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let _ = tx.send(call.run(&target));
                wake.request_repaint();
            })
            .ok()?;
        Some(Self {
            name: name.to_owned(),
            verb,
            rx,
        })
    }
}

impl Room {
    pub(super) fn hide_inspection(&mut self) {
        self.inspection.hide();
    }

    #[cfg(feature = "capture")]
    pub(super) fn load_recorded(&mut self, name: &str) -> bool {
        self.hide_inspection();
        if !name.starts_with("screen-") || !valid(name) {
            return false;
        }
        let Ok(s) = service::open(name) else {
            return false;
        };
        self.form.name = name.to_owned();
        self.form.creating = false;
        self.stage = Stage::Loaded(Box::new(s));
        true
    }

    #[cfg(feature = "capture")]
    pub(super) fn inspect_recorded(
        &mut self,
        ctx: &Context,
        query: twin_scale::successor::Request,
    ) -> bool {
        self.hide_inspection();
        let Stage::Loaded(s) = &self.stage else {
            return false;
        };
        if s.name != self.form.name
            || !s.name.starts_with("screen-")
            || query.continuation.is_some()
        {
            return false;
        }
        self.inspection.capture(ctx, s, query)
    }

    #[cfg(feature = "capture")]
    pub(super) fn inspection_ready(&self) -> Option<bool> {
        let Stage::Loaded(s) = &self.stage else {
            return Some(false);
        };
        self.inspection.ready(s)
    }

    // Only this transition can prepare a service call. An explicit failed Open
    // is distinct from a failed refresh, lost reply or failed worker launch.
    fn prepare(&self, verb: Verb) -> Option<Call> {
        if !valid(&self.form.name) {
            return None;
        }
        match (&self.stage, verb) {
            (Stage::Setup, Verb::Create) if self.form.creating => {
                FLOWS.get(self.form.flow).map(|pair| Call::Create(pair.0))
            }
            (Stage::Setup, Verb::Open) if !self.form.creating => Some(Call::Read),
            (Stage::Failed(_), Verb::Open) => Some(Call::Read),
            (Stage::Loaded(s), Verb::Refresh) if s.name == self.form.name => Some(Call::Read),
            (Stage::Loaded(s), Verb::Advance)
                if s.name == self.form.name && s.flow != "manual" && s.cursor < s.total =>
            {
                Some(Call::Advance(s.revision.clone()))
            }
            (Stage::CheckRecovery, Verb::Recover) => Some(Call::Recover),
            _ => None,
        }
    }

    pub(super) fn dispatch(&mut self, ctx: &Context, event: Event) {
        if matches!(self.stage, Stage::Waiting(_)) {
            return;
        }
        match event {
            Event::Run(verb) => {
                let now = ctx.input(|i| i.time);
                if now < self.quiet_until {
                    return;
                }
                let Some(call) = self.prepare(verb) else {
                    return;
                };
                self.hide_inspection();
                self.quiet_until = now + 0.5;
                self.stage = Worker::start(ctx, &self.form.name, verb, call)
                    .map_or(Stage::Failed(None), Stage::Waiting);
            }
            Event::Switch => {
                self.hide_inspection();
                // Reopening is explicit. Keep the last ID available for copying.
                self.form.creating = false;
                self.stage = Stage::Setup;
            }
            Event::CheckRecovery if matches!(self.stage, Stage::Failed(Some(Verb::Open))) => {
                self.stage = Stage::CheckRecovery;
            }
            Event::CancelRecovery if matches!(self.stage, Stage::CheckRecovery) => {
                self.stage = Stage::Failed(Some(Verb::Open));
            }
            _ => return,
        }
        ctx.request_repaint();
    }

    fn poll(&mut self, ctx: &Context) {
        let Stage::Waiting(job) = &self.stage else {
            return;
        };
        self.stage = match job.rx.try_recv() {
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            Ok(Ok(s)) if s.name == job.name && job.name == self.form.name => {
                Stage::Loaded(Box::new(s))
            }
            Ok(Err(())) if job.name == self.form.name => Stage::Failed(Some(job.verb)),
            _ => Stage::Failed(None),
        };
        ctx.request_repaint();
    }

    pub(super) fn guard_close(&mut self, ctx: &Context) {
        self.poll(ctx);
        if let Stage::Waiting(job) = &self.stage
            && matches!(job.verb, Verb::Create | Verb::Advance | Verb::Recover)
            && ctx.input(|i| i.viewport().close_requested())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
    }

    // The workspace selects one action for this pass before starting a job.
    pub(super) fn ui(&mut self, ui: &mut Ui) -> Option<Event> {
        self.poll(ui.ctx());
        let remaining = self.quiet_until - ui.input(|i| i.time);
        if remaining > 0. {
            ui.ctx().request_repaint_after(Duration::from_millis(50));
        }
        let ready = remaining <= 0.;
        let mut event = None;
        crate::accessibility::region(
            ScrollArea::vertical()
                .id_salt(("s5-local-room", std::mem::discriminant(&self.stage)))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(headline("Live local rehearsal", 25.));
                        badge(ui, "Synthetic roles", BRAND, ICE);
                    });
                    ui.label(body(
                        "This session saves to disk on this computer. Nothing is sent externally.",
                    ));
                    ui.add_space(2.);
                    match &self.stage {
                        Stage::Setup => self.form.show(ui, ready, &mut event),
                        Stage::Waiting(job) => pending(ui, job),
                        Stage::Loaded(s) => loaded(ui, s, ready, &mut event, &mut self.inspection),
                        Stage::Failed(reason) => {
                            failure(ui, &self.form.name, *reason, ready, &mut event);
                        }
                        Stage::CheckRecovery => recovery(ui, &self.form.name, ready, &mut event),
                    }
                    ui.add_space(12.);
                }),
            ui,
            "Scale local session",
        );
        event
    }
}

// egui treats a repeated key as another activation. Keep deliberate keyboard
// clicks and accessibility events, but never turn a held key into a batch.
fn clicked(ui: &mut Ui, label: &str, primary: bool, enabled: bool) -> bool {
    let r = ui
        .add_enabled_ui(enabled, |ui| action(ui, label, primary))
        .inner;
    if r.gained_focus() {
        r.scroll_to_me(None);
    }
    enabled
        && r.clicked()
        && !r.double_clicked()
        && !r.triple_clicked()
        && !ui.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        pressed: true,
                        repeat: true,
                        key: Key::Enter | Key::Space,
                        ..
                    }
                )
            })
        })
}

impl Form {
    fn show(&mut self, ui: &mut Ui, ready: bool, event: &mut Option<Event>) {
        card().show(ui, |ui| {
            fill(ui);
            ui.horizontal_wrapped(|ui| {
                if tab(ui, "New session", self.creating).clicked() && !self.creating {
                    self.name = suggestion();
                    self.creating = true;
                }
                if tab(ui, "Open by ID", !self.creating).clicked() && self.creating {
                    self.name.clear();
                    self.creating = false;
                }
            });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                let label = ui.label(caption("SESSION ID"));
                let field = ui.add(
                    TextEdit::singleline(&mut self.name)
                        .id_salt(("local-id", self.creating))
                        .font(TextStyle::Monospace)
                        .hint_text("Enter a session ID")
                        .desired_width(276.)
                        .margin(Margin::symmetric(8, 7)),
                );
crate::accessibility::edit(&field, "Session ID");
                let _ = field.labelled_by(label.id);
                if self.creating && clicked(ui, "Suggest ID", false, true) {
                    self.name = suggestion();
                }
                if self.creating {
                    if clicked(ui, "Create session", true, ready && valid(&self.name) && self.flow < FLOWS.len()) {
                        *event = Some(Event::Run(Verb::Create));
                    }
                } else if clicked(ui, "Open session", true, ready && valid(&self.name)) {
                    *event = Some(Event::Run(Verb::Open));
                }
            });
            let hint = "Use 1–32 lowercase letters or digits. A hyphen is allowed after the first character.";
            if !self.name.is_empty() && !valid(&self.name) {
                ui.label(body(hint).color(RED));
            } else {
                ui.label(small(hint));
            }
            if self.creating {
                ui.add_space(4.);
                ui.label(caption("CHOOSE A SCENARIO"));
                self.choices(ui);
                ui.add_space(2.);
                ui.label(small("Creating a session reserves this ID. Existing sessions cannot be overwritten."));
            } else {
                ui.add_space(5.);
                ui.label(headline("Resume a checkpoint", 18.));
                ui.label(body("Enter the exact ID from a previous session. Open reads its saved scenario and latest checkpoint without advancing a step."));
                ui.label(small("If you have the same session open in two windows, refresh before advancing in the second one."));
            }
        });
    }

    fn choices(&mut self, ui: &mut Ui) {
        let n = (ui.available_width() / 331.).floor().clamp(1., 4.) as usize;
        for (row, pairs) in FLOWS.chunks(n).enumerate() {
            ui.columns(n, |cols| {
                for (column, (_, title)) in pairs.iter().enumerate() {
                    let index = row * n + column;
                    let sel = self.flow == index;
                    let ui = &mut cols[column];
                    let width = ui.available_width();
                    let galley = ui.painter().layout(
                        title.to_string(),
                        font(13.5),
                        if sel { BRAND } else { INK },
                        (width - 45.).max(1.),
                    );
                    let size = vec2(width, (galley.size().y + 14.).max(36.));
                    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
                    let active = r.hovered() || r.has_focus();
                    let edge = if active || sel { BRAND } else { BORDER };
                    let bg = if sel {
                        ICE
                    } else if active {
                        PAPER
                    } else {
                        WHITE
                    };
                    let pen = Stroke::new(if r.has_focus() { 2_f32 } else { 1_f32 }, edge);
                    let p = ui.painter();
                    p.rect(rect, 7, bg, pen, StrokeKind::Inside);
                    let mark = rect.left_center() + vec2(17., 0.);
                    p.circle_stroke(
                        mark,
                        6.,
                        Stroke::new(1.4_f32, if sel { BRAND } else { MUTED }),
                    );
                    if sel {
                        p.circle_filled(mark, 3.5, BRAND);
                    }
                    p.galley(
                        rect.left_center() + vec2(33., -galley.size().y / 2.),
                        galley,
                        INK,
                    );
                    r.widget_info(|| {
                        WidgetInfo::selected(WidgetType::RadioButton, true, sel, *title)
                    });
                    crate::accessibility::choice(&r, title, sel);
                    if r.gained_focus() {
                        r.scroll_to_me(None);
                    }
                    if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                        self.flow = index;
                    }
                }
            });
        }
    }
}

fn identity(ui: &mut Ui, name: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(caption("SESSION ID"));
        copyable(ui, mono(name).size(15.).color(INK));
    });
}

fn pending(ui: &mut Ui, job: &Worker) {
    card().show(ui, |ui| {
        fill(ui);
        identity(ui, &job.name);
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            ui.label(headline(
                match job.verb {
                    Verb::Create => "Creating the session",
                    Verb::Open | Verb::Refresh => "Reading the checkpoint",
                    Verb::Advance => "Checking and recording one attempt",
                    Verb::Recover => "Checking authority for recovery",
                },
                18.,
            ));
        });
        ui.label(body(
            "Keep this window open until the local service confirms the result.",
        ));
    });
}

fn failure(ui: &mut Ui, name: &str, reason: Option<Verb>, ready: bool, event: &mut Option<Event>) {
    card().show(ui, |ui| {
        fill(ui);
        identity(ui, name);
        ui.label(headline("No checkpoint confirmed", 19.).color(RED));
        let guidance = match reason {
            Some(Verb::Create) => "The ID may be in use. Open it to check, or choose a new session ID.",
            Some(Verb::Open) => "Check the exact ID and retry. If a restored session still cannot open, review the recovery option below.",
            Some(Verb::Advance) => "Another window may have advanced this session. Open the saved checkpoint and check its latest attempt before continuing.",
            Some(Verb::Refresh) => "Could not refresh this checkpoint. Open the session again before attempting another step.",
            Some(Verb::Recover) => "Recovery is unconfirmed. Reopen to check. Missing authority cannot be rebuilt here.",
            None => "The service did not return a matching checkpoint. Open this ID again to confirm its saved state.",
        };
        ui.label(body(guidance));
        ui.horizontal_wrapped(|ui| {
            if clicked(ui, "Open session", true, ready) {
                *event = Some(Event::Run(Verb::Open));
            }
            if clicked(ui, "Change session", false, true) {
                *event = Some(Event::Switch);
            }
            if reason == Some(Verb::Open) && clicked(ui, "Review recovery…", false, ready) {
                *event = Some(Event::CheckRecovery);
            }
        });
    });
}

fn recovery(ui: &mut Ui, name: &str, ready: bool, event: &mut Option<Event>) {
    card().show(ui, |ui| {
        fill(ui);
        identity(ui, name);
        ui.label(headline("Recover this restored session?", 19.).color(AMBER));
        ui.label(body("Recovery writes a local checkpoint from the covered ledger only if the required authority is complete. It cannot recreate missing authority."));
        ui.label(body("Recovery fences the old epoch. Other windows must reopen this ID before continuing."));
        ui.horizontal_wrapped(|ui| {
            if clicked(ui, "Cancel", false, true) {
                *event = Some(Event::CancelRecovery);
            }
            if clicked(ui, "Recover this session", true, ready) {
                *event = Some(Event::Run(Verb::Recover));
            }
        });
    });
}

fn loaded(
    ui: &mut Ui,
    s: &Snapshot,
    ready: bool,
    event: &mut Option<Event>,
    inspection: &mut Inspection,
) {
    let manual = s.flow == "manual";
    let title = if manual {
        inspection.hide();
        "Manual session"
    } else {
        FLOWS
            .iter()
            .find(|pair| pair.0 == s.flow)
            .map_or(s.flow.as_str(), |pair| pair.1)
    };
    card().show(ui, |ui| {
        fill(ui);
        identity(ui, &s.name);
        ui.label(headline(title, 20.));
        Frame::new().fill(DEEP).inner_margin(Margin::symmetric(14, 11)).corner_radius(8)
            .show(ui, |ui| {
                fill(ui);
                if manual {
                    ui.label(headline(format!("Recorded changes    {}", s.cursor), 18.).color(MINT));
                    copyable(ui, body("Use the CLI for scoped requests. Lookups and refusals appear only in its response.").color(LIGHT));
                    copyable(ui, mono(r".\twin.exe scale room submit --help").color(WHITE));
                    copyable(ui, mono(r".\twin.exe scale room query --help").color(WHITE));
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    let label = if s.cursor < s.total { "NEXT ATTEMPT" } else { "END OF SCENARIO" };
                    ui.label(caption(label).color(MINT));
                    ui.label(small(format!("{} of {} steps attempted", s.cursor, s.total)).color(LIGHT));
                });
                copyable(ui, headline(&s.next, 16.).color(WHITE));
                if s.total > 0 {
                    let fraction = s.cursor as f32 / s.total as f32;
                    ui.add(ProgressBar::new(fraction).fill(MINT).desired_height(5.));
                }
            });
        ui.horizontal_wrapped(|ui| {
            if !manual && s.cursor < s.total && clicked(ui, "Advance one step", true, ready) {
                *event = Some(Event::Run(Verb::Advance));
            }
            if clicked(ui, "Refresh", manual || s.cursor >= s.total, ready) {
                *event = Some(Event::Run(Verb::Refresh));
            }
            if !manual {
                inspection.toggle(ui);
            }
            if clicked(ui, "Change session", false, true) {
                *event = Some(Event::Switch);
            }
        });
        ui.label(small(if manual {
            "Refresh to see the latest saved requests and results."
        } else {
            "Refresh to see another window’s changes. Each grade applies to one attempt, including planned refusals."
        }));
    });
    if !manual && event.is_none() {
        inspection.show(ui, s);
    }
    if let Some(latest) = s.steps.last() {
        card().show(ui, |ui| {
            fill(ui);
            ui.label(caption("LATEST ATTEMPT"));
            attempt(ui, latest);
        });
    }
    checkpoint(ui, s);
    if s.steps.len() > 1 {
        card().show(ui, |ui| {
            fill(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(headline("Earlier attempts", 18.));
                ui.label(small("Newest first"));
            });
            for step in s.steps.iter().rev().skip(1) {
                ui.separator();
                attempt(ui, step);
            }
        });
    }
}

fn attempt(ui: &mut Ui, step: &Step) {
    ui.horizontal_wrapped(|ui| {
        grade_badge(ui, step.grade);
        ui.label(headline(
            format!("#{}   {}   ·   {}", step.number, step.actor, step.operation),
            15.,
        ));
    });
    copyable(ui, body(&step.detail));
    ui.horizontal_wrapped(|ui| {
        ui.label(mono(&step.code).color(INK));
        ui.label(small(format!(
            "Epoch {}    ·    Position {}    ·    Covered through {}",
            step.epoch, step.position, step.covered
        )));
    });
}

fn checkpoint(ui: &mut Ui, s: &Snapshot) {
    card().show(ui, |ui| {
        fill(ui);
        ui.label(headline("Saved checkpoint", 18.));
        ui.label(caption("VISIBLE ROOT"));
        copyable(ui, body(&s.visible));
        ui.separator();
        let fields = [
            ("Epoch", s.epoch),
            ("Generation", s.generation),
            ("Position", s.position),
            ("Covered through", s.covered),
            ("Publications", u64::from(s.publications)),
            ("Starts", u64::from(s.starts)),
        ];
        let n = if ui.available_width() < 1220. { 3 } else { 6 };
        for row in fields.chunks(n) {
            ui.columns(n, |cols| {
                for (col, &(label, value)) in cols.iter_mut().zip(row) {
                    col.spacing_mut().item_spacing.y = 2.;
                    col.label(small(label));
                    copyable(col, headline(value.to_string(), 16.));
                }
            });
        }
        ui.separator();
        for (title, text) in [
            ("Delivery", &s.delivery),
            ("Transfers", &s.transfers),
            ("Retention", &s.retention),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(headline(title, 14.));
                ui.label(body(text));
            });
        }
        ui.label(caption("REVISION"));
        copyable(ui, mono(&s.revision));
    });
}

#[cfg(test)]
mod tests {
    use super::super::{Action, Workspace, tests::visible};
    use super::*;

    pub(super) fn snapshot(name: &str) -> Snapshot {
        Snapshot {
            name: name.into(),
            flow: FLOWS[0].0.into(),
            revision: "a5".repeat(32),
            cursor: 1,
            total: 2,
            next: "Check the saved decision".into(),
            visible: "Synthetic root".into(),
            epoch: 2,
            generation: 1,
            position: 5,
            covered: 4,
            publications: 1,
            starts: 2,
            delivery: "Unconfirmed".into(),
            transfers: "No receipt".into(),
            retention: "Held".into(),
            steps: vec![Step {
                number: 1,
                actor: "Operator".into(),
                operation: "Try a stale change".into(),
                grade: twin_scale::Grade::Block,
                code: "stale-change".into(),
                detail: "Example refusal".into(),
                epoch: 2,
                position: 5,
                covered: 4,
            }],
        }
    }

    fn waiting(room: &mut Room, verb: Verb) -> mpsc::SyncSender<Result<Snapshot, ()>> {
        let (tx, rx) = mpsc::sync_channel(1);
        room.stage = Stage::Waiting(Worker {
            name: room.form.name.clone(),
            verb,
            rx,
        });
        tx
    }

    // Stop just before dispatch so a regression cannot write a real session.
    fn draw(ctx: &Context, work: &mut Workspace, input: RawInput) -> (Option<Action>, FullOutput) {
        ctx.begin_pass(input);
        let selected = work.draw(ctx);
        (selected, ctx.end_pass())
    }

    fn request_close(input: &mut RawInput) {
        input
            .viewports
            .get_mut(&ViewportId::ROOT)
            .unwrap()
            .events
            .push(ViewportEvent::Close);
    }

    fn cancelled(output: &FullOutput) -> bool {
        output.viewport_output[&ViewportId::ROOT]
            .commands
            .iter()
            .any(|cmd| matches!(cmd, ViewportCommand::CancelClose))
    }

    #[test]
    fn release_pass_selects_only_close_navigation_or_one_room_write() {
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(1030., 690.));
        for (verb, label) in [
            (Verb::Create, "Create session"),
            (Verb::Advance, "Advance one step"),
            (Verb::Recover, "Recover this session"),
        ] {
            for (closing, leaving) in [(false, false), (false, true), (true, false), (true, true)] {
                let ctx = Context::default();
                configure(&ctx);
                let mut work = Workspace::new();
                work.select_room();
                work.room.stage = match verb {
                    Verb::Create => Stage::Setup,
                    Verb::Advance => Stage::Loaded(Box::new(snapshot(&work.room.form.name))),
                    Verb::Recover => Stage::CheckRecovery,
                    _ => unreachable!(),
                };
                assert!(work.room.prepare(verb).is_some());
                let input = RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                };
                let _ = draw(&ctx, &mut work, input.clone());
                let (_, output) = draw(&ctx, &mut work, input.clone());
                let pos = visible(&output, label, bounds)
                    .unwrap_or_else(|| panic!("{label}"))
                    .center();
                let button = |pressed| egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                let mut down = input.clone();
                down.events = vec![egui::Event::PointerMoved(pos), button(true)];
                assert_eq!(draw(&ctx, &mut work, down).0, None);
                let mut up = input;
                up.events.push(button(false));
                if leaving {
                    up.modifiers = Modifiers::COMMAND | Modifiers::CTRL | Modifiers::SHIFT;
                    up.events.push(egui::Event::Key {
                        key: Key::Num4,
                        physical_key: Some(Key::Num4),
                        pressed: true,
                        repeat: false,
                        modifiers: up.modifiers,
                    });
                }
                if closing {
                    request_close(&mut up);
                }
                let (selected, output) = draw(&ctx, &mut work, up);
                let expected = if closing {
                    None
                } else if leaving {
                    Some(Action::Back)
                } else {
                    Some(Action::Session(Event::Run(verb)))
                };
                assert_eq!(
                    selected, expected,
                    "{verb:?} close={closing} back={leaving}"
                );
                assert!(!cancelled(&output));
                assert!(work.room.prepare(verb).is_some());
            }
        }
    }

    #[test]
    fn close_protects_each_existing_write_until_the_reply_arrives() {
        let ctx = Context::default();
        configure(&ctx);
        let mut work = Workspace::new();
        work.select_room();
        for verb in [Verb::Create, Verb::Advance, Verb::Recover] {
            let tx = waiting(&mut work.room, verb);
            let mut close = RawInput::default();
            request_close(&mut close);
            let (selected, output) = draw(&ctx, &mut work, close.clone());
            assert_eq!(selected, None);
            assert!(cancelled(&output));
            tx.send(Ok(snapshot(&work.room.form.name))).unwrap();
            let (selected, output) = draw(&ctx, &mut work, close);
            assert_eq!(selected, None);
            assert!(!cancelled(&output));
            assert!(matches!(work.room.stage, Stage::Loaded(_)));
        }
    }

    #[test]
    fn session_ids_are_exact_and_selecting_a_flow_does_not_create_it() {
        for name in ["1", "a", "a-2", "1--", &"q".repeat(32)] {
            assert!(valid(name));
        }
        for name in ["", "-a", "Ab", "abc ", "é", "ab_c", "a/b", &"q".repeat(33)] {
            assert!(!valid(name));
        }
        let mut room = Room::default();
        assert!(matches!(room.stage, Stage::Setup));
        for (i, &(slug, _)) in FLOWS.iter().enumerate() {
            room.form.flow = i;
            assert!(matches!(room.prepare(Verb::Create), Some(Call::Create(f)) if f == slug));
            assert!(room.prepare(Verb::Open).is_none());
        }
        room.form.name = "invalid ".into();
        assert!(room.prepare(Verb::Create).is_none());
        room.form.creating = false;
        assert!(room.prepare(Verb::Open).is_none());
    }

    #[test]
    fn a_pending_write_blocks_reentry_and_a_stale_failure_discards_the_view() {
        let ctx = Context::default();
        let mut room = Room::default();
        let first = snapshot(&room.form.name);
        let revision = first.revision.clone();
        room.stage = Stage::Loaded(Box::new(first));
        assert!(matches!(room.prepare(Verb::Advance), Some(Call::Advance(r)) if r == revision));
        let tx = waiting(&mut room, Verb::Advance);
        room.poll(&ctx);
        room.dispatch(&ctx, Event::Switch);
        assert!(matches!(room.stage, Stage::Waiting(_)));
        for verb in [
            Verb::Create,
            Verb::Open,
            Verb::Advance,
            Verb::Refresh,
            Verb::Recover,
        ] {
            assert!(room.prepare(verb).is_none());
        }
        tx.send(Err(())).unwrap();
        room.poll(&ctx);
        assert!(matches!(room.stage, Stage::Failed(Some(Verb::Advance))));
        assert!(room.prepare(Verb::Advance).is_none());
        assert!(matches!(room.prepare(Verb::Open), Some(Call::Read)));
        room.dispatch(&ctx, Event::CheckRecovery);
        assert!(room.prepare(Verb::Recover).is_none());
    }

    #[test]
    fn refresh_replaces_revision_and_the_final_checkpoint_is_read_only() {
        let ctx = Context::default();
        let mut room = Room::default();
        let mut s = snapshot(&room.form.name);
        room.stage = Stage::Loaded(Box::new(s.clone()));
        assert!(matches!(room.prepare(Verb::Refresh), Some(Call::Read)));
        s.revision = "d6".repeat(32);
        let tx = waiting(&mut room, Verb::Refresh);
        tx.send(Ok(s.clone())).unwrap();
        room.poll(&ctx);
        assert!(matches!(room.prepare(Verb::Advance), Some(Call::Advance(r)) if r == s.revision));
        s.cursor = s.total;
        let tx = waiting(&mut room, Verb::Advance);
        tx.send(Ok(s)).unwrap();
        room.poll(&ctx);
        assert!(room.prepare(Verb::Advance).is_none());
        assert!(room.prepare(Verb::Refresh).is_some());
        room.dispatch(&ctx, Event::Switch);
        assert!(matches!(room.stage, Stage::Setup));
        assert!(room.prepare(Verb::Refresh).is_none());
    }

    #[test]
    fn only_an_explicit_failed_open_can_lead_to_confirmed_recovery() {
        let ctx = Context::default();
        let mut room = Room::default();
        for verb in [Verb::Refresh, Verb::Recover, Verb::Create] {
            let tx = waiting(&mut room, verb);
            tx.send(Err(())).unwrap();
            room.poll(&ctx);
            room.dispatch(&ctx, Event::CheckRecovery);
            assert!(room.prepare(Verb::Recover).is_none());
        }
        drop(waiting(&mut room, Verb::Open));
        room.poll(&ctx);
        assert!(matches!(room.stage, Stage::Failed(None)));
        let tx = waiting(&mut room, Verb::Open);
        tx.send(Ok(snapshot("another-session"))).unwrap();
        room.poll(&ctx);
        assert!(matches!(room.stage, Stage::Failed(None)));
        let tx = waiting(&mut room, Verb::Open);
        tx.send(Err(())).unwrap();
        room.poll(&ctx);
        assert!(room.prepare(Verb::Recover).is_none());
        room.dispatch(&ctx, Event::CheckRecovery);
        assert!(matches!(room.prepare(Verb::Recover), Some(Call::Recover)));
        room.dispatch(&ctx, Event::CancelRecovery);
        assert!(room.prepare(Verb::Recover).is_none());
    }

    #[test]
    fn idle_frames_fit_the_room_and_cannot_start_a_job() {
        let ctx = Context::default();
        configure(&ctx);
        let mut room = Room::default();
        for width in [790., 1060., 1640.] {
            for stage in [
                Stage::Setup,
                Stage::Loaded(Box::new(snapshot(&room.form.name))),
            ] {
                room.stage = stage;
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 650.))),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        let right = ui.max_rect().right();
                        assert!(room.ui(ui).is_none());
                        assert!(ui.min_rect().right() <= right + 1.);
                    });
                });
                assert!(matches!(room.stage, Stage::Setup | Stage::Loaded(_)));
            }
        }
    }
}
