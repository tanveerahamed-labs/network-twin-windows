//! S4 Local. Every displayed decision, measure and byte range belongs to the
//! applied runtime review. The desktop never interprets a study file itself.
use crate::paint::*;
use eframe::egui::{self, *};
use std::sync::Arc;
use twin_extend::{Assessment, Decision, Report, examples, heading};
use twin_runtime::extend::Review;

#[cfg(all(test, feature = "paired-actions"))]
mod actions;
#[cfg(feature = "capture")]
mod capture;
mod inspector;
mod nav;
mod tasks;
use inspector::Inspector;
use tasks::{FileAction, Request, ResultView, Task};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Origin {
    Example(&'static str),
    Input,
    Reopened,
    Payload,
    Minimized,
    Withdrawn,
    WithdrawnW,
}

impl Origin {
    fn description(self, kind: &str) -> &'static str {
        match self {
            Self::Example(slug) => examples(kind)
                .iter()
                .find(|entry| entry.0 == slug)
                .map_or("Synthetic example", |entry| entry.1),
            Self::Input => "Local JSON input",
            Self::Reopened => "Verified saved case",
            Self::Payload => "New payload with original grant and receipt",
            Self::Minimized => "Minimized replay",
            Self::Withdrawn => "H withdrawn in all realms",
            Self::WithdrawnW => "H withdrawn in W only",
        }
    }

    fn transformed(self) -> bool {
        matches!(
            self,
            Self::Minimized | Self::Withdrawn | Self::WithdrawnW | Self::Payload
        )
    }
}

struct Applied {
    review: Arc<Review>,
    origin: Origin,
    inspector: Inspector,
}

impl Applied {
    fn new(review: Arc<Review>, origin: Origin) -> Self {
        Self {
            inspector: Inspector::new(&review.report().assessment),
            review,
            origin,
        }
    }
}

pub(super) struct Workspace {
    started: bool,
    to_scale: bool,
    current: Option<Applied>,
    // A transformation has no side effects. Retain its immediate input so the
    // operator can restore the original focus without reading from disk.
    previous: Option<Applied>,
    pending: Option<Task>,
    notice: Option<Result<String, String>>,
    #[cfg(feature = "capture")]
    capture: Option<capture::Capture>,
}

fn first_example(kind: &'static str) -> Request {
    Request::Example(kind, examples(kind)[0].0)
}

fn single_line(ui: &Ui, center_left: Pos2, width: f32, text: &str, font: FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.));
    let galley = ui.painter().layout_job(job);
    let pos = center_left - vec2(0., galley.size().y * 0.5);
    ui.painter().galley(pos, galley, color);
}

fn status(decision: Decision) -> (&'static str, Color32, Color32) {
    match decision {
        Decision::Clear => ("Clear", BRAND, ICE),
        Decision::Hold => ("Hold", AMBER, WARM),
        Decision::Block => ("Block", RED, Color32::from_rgb(255, 233, 232)),
    }
}

fn decision_badge(ui: &mut Ui, decision: Decision) {
    let (name, fg, bg) = status(decision);
    badge(ui, name, fg, bg);
}

fn shortcut(ctx: &Context, modifiers: Modifiers, key: Key) -> bool {
    crate::accessibility::shortcut(ctx, modifiers, key)
}

impl Workspace {
    pub(super) fn new() -> Self {
        Self {
            started: false,
            to_scale: false,
            current: None,
            previous: None,
            pending: None,
            notice: None,
            #[cfg(feature = "capture")]
            capture: capture::Capture::from_env(),
        }
    }

    fn start(&mut self, ctx: &Context, request: Request) {
        if self.pending.is_some() {
            return;
        }
        self.notice = None;
        let pinned = self.current.as_ref().map(|item| item.review.clone());
        match Task::start(ctx, request, pinned) {
            Ok(task) => self.pending = Some(task),
            Err(error) => self.notice = Some(Err(error)),
        }
    }

    fn pending_input(&self, ctx: &Context) {
        let Some(task) = &self.pending else { return };
        if task.writing && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        } else if !task.writing && shortcut(ctx, Modifiers::NONE, Key::Escape) {
            task.cancel();
        }
    }

    fn poll(&mut self, ctx: &Context) {
        let Some(task) = &self.pending else { return };
        let Some(result) = task.poll(ctx) else { return };
        self.pending = None;
        // This pass rendered the pending banner. Paint the settled state
        // even when the worker's wakeup arrived before this pass started.
        ctx.request_repaint();
        match result {
            Ok(ResultView::Apply(review, origin)) => {
                self.previous = if origin.transformed() {
                    self.current.take()
                } else {
                    None
                };
                self.current = Some(Applied::new(review, origin));
            }
            Ok(ResultView::Notice(message)) => self.notice = Some(Ok(message.into())),
            Err(error) => self.notice = Some(Err(error)),
        }
    }

    fn hotkeys(&mut self, ctx: &Context, kind: &str) -> Option<Request> {
        if self.pending.is_some() || Popup::is_any_open(ctx) {
            return None;
        }
        let command = Modifiers::COMMAND;
        if shortcut(ctx, command, Key::O) {
            return FileAction::Open.choose(kind);
        }
        if shortcut(ctx, command | Modifiers::SHIFT, Key::O) {
            return FileAction::Reopen.choose(kind);
        }
        if self.current.is_some() && shortcut(ctx, command, Key::S) {
            return FileAction::Save.choose(kind);
        }
        for study in nav::STUDIES {
            if let Some((key, _)) = nav::shortcut_for(study)
                && shortcut(ctx, command, key)
            {
                return Some(first_example(study));
            }
        }
        if let Some(applied) = &mut self.current {
            applied.inspector.hotkeys(ctx);
        }
        None
    }

    pub(super) fn take_scale(&mut self) -> bool {
        std::mem::take(&mut self.to_scale)
    }
    pub(super) fn show(&mut self, ctx: &egui::Context) -> bool {
        if !self.started {
            self.started = true;
            let first = first_example(nav::STUDIES[0]);
            #[cfg(feature = "capture")]
            let first = if let Some(qa) = &self.capture {
                qa.request()
            } else {
                first
            };
            self.start(ctx, first);
        }
        self.pending_input(ctx);
        let kind = self
            .current
            .as_ref()
            .map(|item| item.review.report().kind.clone());
        let study = kind.as_deref().unwrap_or(nav::STUDIES[0]);
        let scale_key = self.pending.is_none()
            && !Popup::is_any_open(ctx)
            && shortcut(ctx, Modifiers::COMMAND | Modifiers::SHIFT, Key::Num5);
        let mut request = self.hotkeys(ctx, study);
        let ready = self.pending.is_none();
        let compact = ctx.screen_rect().width() < 1150.;
        let (back, scale_link) = SidePanel::left("s4-studies")
            .resizable(false)
            .exact_width(if compact { 207. } else { 222. })
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(NAVY)
                    .inner_margin(Margin::symmetric(13, 17)),
            )
            .show(ctx, |ui| {
                nav::rail(ui, kind.as_deref(), ready, &mut request)
            })
            .inner;
        let margin = if compact {
            Margin::symmetric(16, 14)
        } else {
            Margin::symmetric(23, 19)
        };
        let mut restore = false;
        let mut cancel_pressed = false;
        CentralPanel::default().frame(Frame::new().fill(PAPER).inner_margin(margin)).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = if compact { 8. } else { 11. };
            self.header(ui, study, &mut request);
            if let Some(applied) = &self.current {
                ui.add_enabled_ui(ready, |ui| {
                    restore = source_bar(ui, applied, self.previous.is_some(), &mut request);
                });
            }
            cancel_pressed = self.banner(ui);
            if let Some(applied) = &mut self.current {
                let report = applied.review.report();
                // The outer scroll is a fallback for long statements or zoom.
                // At ordinary sizes only the two evidence panes need scrolling.
                crate::accessibility::region(ScrollArea::vertical().id_salt(("s4-content", &report.digest))
                    .auto_shrink([false, false]).show(ui, |ui| {
                        summary(ui, report);
                        applied.inspector.show(ui, report, applied.review.raw());
                    }),ui,"Evaluation report");
            } else if self.pending.is_none() {
                card().show(ui, |ui| {
                    fill(ui);
                    ui.label(headline("Choose a local study", 20.));
                    ui.label(body("Start with a synthetic example on the left or open a complete S4 JSON input on C:."));
                    if action(ui, "Load client journey", true).clicked() {
                        request = Some(first_example(nav::STUDIES[0]));
                    }
                });
            }
        });
        // A worker can finish between press and release. Give the visible
        // Cancel button its click before draining this particular task.
        if !cancel_pressed {
            self.poll(ctx);
        }
        if restore
            && ready
            && let Some(prior) = self.previous.take()
        {
            self.current = Some(prior);
            self.notice = None;
            ctx.request_repaint();
        } else if let Some(request) = request {
            self.start(ctx, request);
        }
        #[cfg(feature = "capture")]
        if ready
            && let Some(qa) = &mut self.capture
            && self.pending.is_none()
        {
            qa.frame(ctx, self.current.as_ref());
        }
        self.to_scale = (scale_key || scale_link) && self.pending.is_none();
        (self.to_scale || back) && self.pending.is_none()
    }

    fn header(&self, ui: &mut Ui, kind: &str, request: &mut Option<Request>) {
        ui.horizontal(|ui| {
            ui.label(headline(heading(kind), if ui.available_width() < 875. { 23. } else { 26. }));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 7.;
                ui.add_enabled_ui(self.pending.is_none(), |ui| {
                    let applied = self.current.is_some();
                    ui.add_enabled_ui(applied, |ui| {
                        ui.menu_button(headline("Reports", 13.), |ui| {
                            ui.set_min_width(205.);
                            if ui.button("Export report JSON…").clicked() {
                                ui.close();
                                *request = FileAction::Report.choose(kind);
                            }
                            if ui.button("Check report…")
                                .on_hover_text("Compare a report file with the current review without writing any files.").clicked() {
                                ui.close();
                                *request = FileAction::Verify.choose(kind);
                            }
                            if ui.button("Export editable input…").clicked() {
                                ui.close();
                                *request = FileAction::Input.choose(kind);
                            }
                            ui.separator();
                            ui.label(small("Use a new name for each export."));
                        });
                        if action(ui, "Save case…", false)
                            .on_hover_text("Save input, report and record to a new folder  ·  Ctrl+S").clicked() {
                            *request = FileAction::Save.choose(kind);
                        }
                    });
                    if action(ui, "Reopen case…", false)
                        .on_hover_text("Check the saved folder and replay its input  ·  Ctrl+Shift+O").clicked() {
                        *request = FileAction::Reopen.choose(kind);
                    }
                    if action(ui, "Open input…", true)
                        .on_hover_text("Review a complete S4 JSON input on C:  ·  Ctrl+O").clicked() {
                        *request = FileAction::Open.choose(kind);
                    }
                });
            });
        });
    }

    fn banner(&mut self, ui: &mut Ui) -> bool {
        let mut cancel_pressed = false;
        if let Some(task) = &self.pending {
            Frame::new()
                .fill(ICE)
                .corner_radius(7)
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    fill(ui);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            headline(
                                if task.cancelling() {
                                    "Cancelling review"
                                } else {
                                    task.label
                                },
                                14.,
                            )
                            .color(BRAND),
                        );
                        if task.writing {
                            ui.label(body("Keep this window open until the write finishes."));
                        } else {
                            if self.current.is_some() {
                                ui.label(small("Showing the previous review"));
                            }
                            let cancel =
                                ui.add_enabled(!task.cancelling(), Button::new("Cancel  ·  Esc"));
                            if cancel.clicked() {
                                task.cancel();
                            }
                            // Only defer a possible primary click on this
                            // button. Drags, expired presses, unrelated controls
                            // and already-cancelled reads must keep progressing.
                            cancel_pressed = !task.cancelling()
                                && cancel.is_pointer_button_down_on()
                                && ui.input(|i| {
                                    i.pointer.primary_down()
                                        && i.pointer.could_any_button_be_click()
                                });
                        }
                    });
                });
        } else if let Some(notice) = &self.notice {
            let (text, color, fill_color) = match notice {
                Ok(s) => (s.clone(), BRAND, ICE),
                Err(s) if self.current.is_some() => (
                    format!("{s} Previous review kept."),
                    RED,
                    status(Decision::Block).2,
                ),
                Err(s) => (s.clone(), RED, status(Decision::Block).2),
            };
            let mut dismiss = false;
            Frame::new()
                .fill(fill_color)
                .corner_radius(7)
                .inner_margin(Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    fill(ui);
                    // Right-align inside a single row, not the entire
                    // remaining panel. A long notice can still wrap.
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), ui.spacing().interact_size.y),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            dismiss = ui.button("Dismiss").clicked();
                            ui.add(
                                Label::new(body(text).color(color))
                                    .wrap()
                                    .halign(Align::Min),
                            );
                        },
                    );
                });
            if dismiss {
                self.notice = None;
            }
        }
        cancel_pressed
    }
}

fn source_bar(
    ui: &mut Ui,
    applied: &Applied,
    can_restore: bool,
    request: &mut Option<Request>,
) -> bool {
    let report = applied.review.report();
    let kind = report.kind.as_str();
    let title = applied.origin.description(kind);
    let mut restore = false;
    ui.horizontal(|ui| {
        let is_example = matches!(applied.origin, Origin::Example(_));
        ui.label(caption(if is_example { "EXAMPLE" } else { "SOURCE" }));
        let tools_width = match kind {
            "reader" => 169.,
            "replay" => 253.,
            _ => 165.,
        } + if can_restore { 96. } else { 0. };
        let width = (ui.available_width() - tools_width).clamp(240., 498.);
        ui.allocate_ui_with_layout(vec2(width, 32.), Layout::left_to_right(Align::Center), |ui| {
            let example_picker=ComboBox::from_id_salt(("s4-example", kind))
                .width(width - 5.).selected_text(body(title)).truncate().height(360.)
                .show_ui(ui, |ui| {
                    if !is_example {
                        ui.label(caption("LOAD A SYNTHETIC EXAMPLE"));
                    }
                    if let Some(study) = nav::STUDIES.into_iter().find(|s| *s == kind) {
                        for &(slug, label) in examples(study) {
                            let current = applied.origin == Origin::Example(slug);
                            if ui.selectable_label(current, label).clicked() && !current {
                                *request = Some(Request::Example(study, slug));
                            }
                        }
                    }
                }).response.on_hover_text(title);
            crate::accessibility::edit(&example_picker,"Study example");
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if can_restore {
                restore = action(ui, "Undo", false).on_hover_text("Restore the preceding review and selection").clicked();
            }
            match kind {
                "reader" => {
                    if action(ui, "Replace payload…", false)
                        .on_hover_text("Review a local .txt or .jsonl file with the existing grant and receipt. The source stays unchanged.")
                        .clicked() {
                        *request = FileAction::Payload.choose(kind);
                    }
                }
                "replay" => {
                    let a=&report.assessment;
                    let remaining = |label: &str| metric_text(a,label).and_then(|s|s.parse::<usize>().ok()).unwrap_or(0);
                    let in_w=remaining("Candidate H records in W");
                    let all=remaining("Candidate H records overall");
                    if all==0 {
                        ui.label(small("No candidate H evidence").color(MUTED));
                    } else {
                        ui.menu_button(headline("Withdraw H…", 13.), |ui| {
                            ui.set_min_width(228.);
                            ui.label(caption("CHOOSE THE REPLAY SCOPE"));
                            ui.add_enabled_ui(in_w!=0, |ui| {
                                if ui.button("W only · keep other realms")
                                    .on_hover_text(format!("Remove {in_w} candidate H records from W. Keep all Z evidence."))
                                    .clicked() {
                                    ui.close();
                                    *request = Some(Request::WithdrawW);
                                }
                            });
                            if ui.button("All realms · include Z")
                                .on_hover_text(format!("Remove all {all} candidate H records and equivalent outcomes across the saved realms."))
                                .clicked() {
                                ui.close();
                                *request = Some(Request::Reduce(true));
                            }
                            ui.separator();
                            ui.label(small("Only the current copy changes."));
                        });
                        if metric_text(a,"Broad failure reproducible")==Some("Yes")
                            && !matches!(applied.origin,Origin::Minimized)
                            && action(ui, "Reduce evidence", false)
                                .on_hover_text("Keep the smallest replay found by the local reader while preserving the broad failure and guest control.")
                                .clicked() {
                            *request = Some(Request::Reduce(false));
                        }
                    }
                }
                _ => {
                    ui.label(mono(format!("Input  {}", &report.source[..12]))).on_hover_text(&report.source);
                }
            }
        });
    });
    restore
}

fn metric_text<'a>(a: &'a Assessment, label: &str) -> Option<&'a str> {
    a.metrics
        .iter()
        .find(|m| m.label == label)
        .map(|m| m.value.as_str())
}

fn client_overview(a: &Assessment, incident: bool) -> Option<String> {
    let attempts = metric_text(a, "Client attempts")?;
    let failed = metric_text(a, "Client failures")?;
    let open = metric_text(a, "Unresolved clients")?;
    let monitor = metric_text(a, "Synthetic passes")?;
    let mut text = format!(
        "Client attempts  {attempts}     ·     Failed  {failed}     ·     Unresolved  {open}     ·     Synthetic checks passed  {monitor}"
    );
    if incident {
        let linked = metric_text(a, "Linked down readings")?;
        let alerts = metric_text(a, "Linked external alarms")?;
        let current = metric_text(a, "Current reading")?;
        let missed = metric_text(a, "Missing samples")?;
        let signal = metric_text(a, "Signal decision")?;
        text.push_str(&format!("\nSignal grade  {signal}     ·     Linked down readings  {linked}     ·     Linked alarms  {alerts}     ·     Missing samples  {missed}\nCurrent reading  {current}     ·     Cause unconfirmed"));
    }
    Some(text)
}

// A file can be internally complete without an admissible scope. Use the
// reader's own conclusions directly, without deciding anything in the UI.
fn file_summary(a: &Assessment) -> Option<String> {
    let grade = |id: &str| {
        a.findings
            .iter()
            .find(|f| f.id == id)
            .map(|f| status(f.decision).0)
    };
    Some(format!(
        "File rows  {}     ·     File scope  {}     ·     Scoped lane total  {}",
        grade("reader-population")?,
        grade("reader-scope")?,
        metric_text(a, "Scoped lane total")?
    ))
}

fn summary(ui: &mut Ui, report: &Report) {
    let assessment = &report.assessment;
    let area = card()
        .inner_margin(Margin::symmetric(17, 12))
        .show(ui, |ui| {
            fill(ui);
            ui.spacing_mut().item_spacing.y = 6.;
            ui.horizontal(|ui| {
                let (name, fg, bg) = status(assessment.decision);
                Frame::new()
                    .fill(bg)
                    .corner_radius(5)
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        let grade = if report.kind == "incident" {
                            "Client grade"
                        } else {
                            "Grade"
                        };
                        ui.label(headline(format!("{grade}  ·  {name}"), 14.).color(fg));
                    });
                ui.add(Label::new(headline(&assessment.title, 18.)).wrap());
            });
            if matches!(report.kind.as_str(),"reader"|"operation")
                && let Some(coverage) = file_summary(assessment) {
                ui.add(Label::new(headline(coverage,14.).color(INK)).wrap().selectable(true));
            }
            let details = |ui: &mut Ui| {
                ui.add(
                    Label::new(body(&assessment.summary))
                        .wrap()
                        .selectable(true),
                );
                ui.horizontal_top(|ui| {
                    ui.label(headline("Next", 14.).color(BRAND));
                    ui.add(Label::new(body(&assessment.next)).wrap().selectable(true));
                });
            };
            if report.kind=="recovery" && let Some(route)=metric_text(assessment,"Route return") {
                let models = metric_text(assessment,"Model opinions").unwrap_or("No comparison supplied");
                ui.label(small(format!("Route return  {route}     ·     Models  {models}     ·     Only service effects determine the deadline grade")).color(MUTED));
            }
            let focused = match report.kind.as_str() {
                "journey" | "incident" => client_overview(assessment, report.kind == "incident"),
                _ => None,
            };
            if let Some(headline_text) = focused {
                ui.add(Label::new(body(headline_text)).wrap().selectable(true));
                CollapsingHeader::new(
                    headline("Explanation and next observation", 13.).color(BRAND),
                )
                .id_salt(("s4-explain", &report.digest))
                .show(ui, details);
            } else {
                details(ui);
            }
        });
    let rect = area.response.rect;
    ui.painter().vline(
        rect.left() + 1.5,
        rect.shrink(12.).y_range(),
        Stroke::new(3_f32, status(assessment.decision).1),
    );
}
