//! Navigation and profile controls. Keyboard and pointer routes dispatch
//! the same actions. File buttons are absent unless the review allows them.
use super::*;

const KEYS: [Key; 9] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
];

pub(super) fn shortcut(ctx: &Context) -> Option<Action> {
    for (&kind, key) in KINDS.iter().zip(KEYS) {
        if pressed(ctx, Modifiers::COMMAND, key) {
            return Some(first(kind));
        }
    }
    if pressed(ctx, Modifiers::COMMAND | Modifiers::SHIFT, Key::L) {
        return Some(Action::Room);
    }
    if pressed(ctx, Modifiers::COMMAND | Modifiers::SHIFT, Key::Num4) {
        return Some(Action::Back);
    }
    None
}

// Truncate to real painted width and keep the full label in the tooltip,
// accessible name or selected detail.
pub(super) fn line(ui: &Ui, rect: Rect, text: &str, face: FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), face, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(1.));
    let galley = ui.painter().layout_job(job);
    let origin = rect.left_center() - vec2(0., galley.size().y / 2.);
    ui.painter().galley(origin, galley, color);
}

fn symbol(p: &Painter, c: Pos2, kind: &str, color: Color32) {
    let pen = Stroke::new(1.5_f32, color);
    let seg = |a, b, x, y| {
        p.line_segment([c + vec2(a, b), c + vec2(x, y)], pen);
    };
    let circle = |x, y, r| {
        p.circle_stroke(c + vec2(x, y), r, pen);
    };
    let outline = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_center_size(c + vec2(x, y), vec2(w, h)),
            2,
            pen,
            StrokeKind::Middle,
        );
    };
    match kind {
        "team" => {
            circle(-2., -4., 3.);
            seg(-8., 6., -7., 3.);
            seg(-7., 3., -4., 1.);
            seg(-4., 1., 0., 1.);
            seg(0., 1., 3., 3.);
            seg(3., 3., 4., 6.);
            circle(5., -3., 2.);
            seg(5., 1., 8., 4.);
        }
        "procedure" => {
            outline(0., 0., 12., 15.);
            seg(-3., -3., 3., -3.);
            seg(-3., 1., -1., 3.);
            seg(-1., 3., 3., 0.);
        }
        "transfer" => {
            seg(-8., -3., 7., -3.);
            seg(4., -6., 7., -3.);
            seg(4., 0., 7., -3.);
            seg(8., 3., -7., 3.);
            seg(-4., 6., -7., 3.);
            seg(-4., 0., -7., 3.);
        }
        "retention" => {
            outline(0., 1., 13., 11.);
            outline(0., -5., 16., 3.);
            seg(-2., 0., 2., 0.);
        }
        "capacity" => {
            for (x, y) in [(-6., 1.), (0., -3.), (6., -7.)] {
                outline(x, (6. + y) / 2., 3., 6. - y);
            }
        }
        "ingest" => {
            seg(0., -8., 0., 2.);
            seg(-4., -2., 0., 2.);
            seg(4., -2., 0., 2.);
            seg(-7., 1., -7., 6.);
            seg(7., 1., 7., 6.);
            seg(-7., 6., 7., 6.);
        }
        "interactive" => {
            circle(0., 0., 7.);
            seg(0., -4., 0., 0.);
            seg(0., 0., 4., 2.);
        }
        "bulk" => {
            for y in [-5., 0., 5.] {
                seg(-7., y, -6., y);
                seg(-3., y, 7., y);
            }
        }
        "successor" => {
            circle(-6., 4., 2.);
            circle(6., -4., 2.);
            seg(-4., 4., 0., 4.);
            seg(0., 4., 0., -4.);
            seg(0., -4., 4., -4.);
        }
        "room" => {
            outline(0., -1., 16., 11.);
            seg(-3., 7., 3., 7.);
            seg(-4., -3., -2., -1.);
            seg(-2., -1., -4., 1.);
            seg(0., 1., 4., 1.);
        }
        _ => {
            seg(-7., 0., 7., 0.);
            seg(-7., 0., -1., 6.);
            seg(-7., 0., -1., -6.);
        }
    }
}

fn link(ui: &mut Ui, kind: &str, label: &str, selected: bool, height: f32) -> Response {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let active = response.hovered() || response.has_focus();
    let fg = if selected {
        MINT
    } else if active {
        WHITE
    } else {
        LIGHT
    };
    let bg = if selected {
        Color32::from_rgb(25, 78, 81)
    } else if active {
        DEEP
    } else {
        NAVY
    };
    let border = if response.has_focus() {
        Stroke::new(1.5_f32, MINT)
    } else {
        Stroke::NONE
    };
    let p = ui.painter();
    p.rect(r, 7, bg, border, StrokeKind::Inside);
    if selected {
        p.vline(
            r.left() + 2.,
            r.shrink(8.).y_range(),
            Stroke::new(2.5_f32, MINT),
        );
    }
    symbol(p, r.left_center() + vec2(18., 0.), kind, fg);
    let text = Rect::from_min_max(r.min + vec2(36., 0.), r.max - vec2(3., 0.));
    line(ui, text, label, font(13.5), fg);
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), selected, label));
    crate::accessibility::choice(&response, label, selected);
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

pub(super) fn rail(ui: &mut Ui, kind: &str, live: bool, enabled: bool, event: &mut Option<Action>) {
    let small_screen = ui.available_height() < 755.;
    let row = if small_screen { 32. } else { 37. };
    let height = ui.available_height();
    crate::accessibility::region(
        ScrollArea::vertical().id_salt("s5-rail").show(ui, |ui| {
            let top = ui.cursor().top();
            ui.spacing_mut().item_spacing.y = if small_screen { 3. } else { 5. };
            ui.horizontal(|ui| {
                emblem(ui);
                ui.label(headline("Network Twin", 18.).color(WHITE));
            });
            crate::accessibility::launcher(ui);
            ui.add_space(4.);
            ui.label(caption("S5    /    SCALE").color(MINT));
            ui.add_space(4.);
            ui.add_enabled_ui(enabled, |ui| {
                if link(ui, "room", "Live session", live, row)
                    .on_hover_text("Local synthetic session    Ctrl+Shift+L")
                    .clicked()
                {
                    *event = Some(Action::Room);
                }
                for (i, &study) in KINDS.iter().enumerate() {
                    if let Some(section) = match i {
                        0 => Some("TEAM & DATA"),
                        4 => Some("WORKLOAD"),
                        _ => None,
                    } {
                        ui.add_space(if small_screen { 7. } else { 10. });
                        ui.label(caption(section).color(LIGHT));
                    }
                    let label = heading(study);
                    if link(ui, study, label, !live && study == kind, row)
                        .on_hover_text(format!(
                            "{label}\nOpen the starting example    Ctrl+{}",
                            i + 1
                        ))
                        .clicked()
                    {
                        *event = Some(first(study));
                    }
                }
                ui.add_space(8.);
                ui.visuals_mut().widgets.noninteractive.bg_stroke =
                    Stroke::new(1_f32, Color32::from_rgb(53, 82, 102));
                ui.separator();
                if link(ui, "back", "S4   Extend", false, row)
                    .on_hover_text("Return to Extend    Ctrl+Shift+4")
                    .clicked()
                {
                    *event = Some(Action::Back);
                }
            });
            ui.add_space((height - (ui.cursor().top() - top) - 63.).max(6.));
            Frame::new()
                .fill(DEEP)
                .corner_radius(8)
                .inner_margin(Margin::symmetric(11, 8))
                .show(ui, |ui| {
                    fill(ui);
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.label(headline("Local  ·  Synthetic only", 13.).color(MINT));
                    ui.label(small("No device actions").color(LIGHT));
                });
        }),
        ui,
        "Scale workspaces",
    );
}

pub(super) fn header(ui: &mut Ui, kind: &str, can_read: bool, event: &mut Option<Action>) {
    let compact = ui.available_width() < 904.;
    let size = if compact { 22. } else { 26. };
    let title = heading(kind);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = if compact { 5. } else { 8. };
        ui.spacing_mut().button_padding.x = if compact { 9. } else { 12. };
        ui.label(headline(title, size));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if can_read {
                for (text, help, file) in [
                    (
                        "Verify report…",
                        "Compare exact report bytes without writing",
                        File::Verify,
                    ),
                    (
                        "Export report…",
                        "Write a new JSON report on C:",
                        File::Export,
                    ),
                    (
                        "Save input…",
                        "Save the reviewed JSON under a new name    Ctrl+S",
                        File::Save,
                    ),
                ] {
                    if action(ui, text, false).on_hover_text(help).clicked() {
                        *event = Some(Action::File(file));
                    }
                }
            }
            if action(ui, "Open input…", !can_read)
                .on_hover_text("Load a local synthetic S5 JSON input on C:    Ctrl+O")
                .clicked()
            {
                *event = Some(Action::Open);
            }
        });
    });
}

pub(super) fn scenarios(
    ui: &mut Ui,
    kind: &'static str,
    view: Option<&View>,
    event: &mut Option<Action>,
) {
    let choices = examples(kind);
    let (title, selected) = match view.map(|v| v.case.origin) {
        Some(Origin::Example(slug)) => {
            let index = choices.iter().position(|e| e.0 == slug);
            (index.map_or("Synthetic example", |i| choices[i].1), index)
        }
        Some(Origin::Local) => ("Opened input", None),
        Some(Origin::Edited) => ("Edited input", None),
        None => ("Choose a synthetic example", None),
    };
    ui.horizontal_wrapped(|ui| {
        ui.label(caption("PROFILE"));
        let width = (ui.available_width() - 284.).clamp(205., 451.);
        if let Some(i) = crate::menus::choose(
            ui,
            ("s5-scenarios", kind),
            width,
            body(title),
            choices.len(),
            selected,
            |i| choices[i].1.to_owned(),
        ) {
            *event = Some(Action::Load(kind, choices[i].0));
        }
        if let Some(view) = view {
            if action(ui, "Edit profile", true)
                .on_hover_text("Change a copy, then review the new result    Ctrl+E")
                .clicked()
            {
                *event = Some(Action::Edit);
            }
            if view.prior.is_some()
                && action(ui, "Revert", false)
                    .on_hover_text("Restore the input from before your last review")
                    .clicked()
            {
                *event = Some(Action::Revert);
            }
            if ui.available_size_before_wrap().x > 188. {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(small(format!(
                        "Reviewed input  ·  {} bytes",
                        view.case.input.len()
                    )));
                });
            }
        }
    });
}

pub(super) fn busy(ui: &mut Ui, task: &Task) {
    card().show(ui, |ui| {
        fill(ui);
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(headline(task.label, 18.));
        });
        if task.writing {
            ui.label(body(
                "Use a new JSON name on C:. Keep this window open until the write finishes.",
            ));
        } else {
            ui.label(body("The result will appear here after the local check."));
        }
    });
}

pub(super) fn notice(ui: &mut Ui, message: &Result<&'static str, String>) -> bool {
    let (text, fg, bg) = match message {
        Ok(text) => (*text, BRAND, ICE),
        Err(text) => (text.as_str(), RED, LIGHT_RED),
    };
    let mut close = false;
    Frame::new()
        .fill(bg)
        .corner_radius(7)
        .inner_margin(Margin::symmetric(11, 5))
        .show(ui, |ui| {
            fill(ui);
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 31.),
                Layout::right_to_left(Align::Center),
                |ui| {
                    close = crate::accessibility::named(ui.button("Dismiss"), "Dismiss notice")
                        .clicked();
                    ui.add(Label::new(body(text).color(fg)).wrap().halign(Align::Min));
                },
            );
        });
    close
}

pub(super) fn denial(ui: &mut Ui, refusal: &Refusal) {
    crate::accessibility::region(
    ScrollArea::vertical().id_salt("s5-denial").show(ui, |ui| {
        card().show(ui, |ui| {
            fill(ui);
            ui.horizontal_wrapped(|ui| {
                grade_badge(ui, refusal.grade);
                ui.label(headline("Access withheld", 18.));
            });
            if refusal.title != "Access withheld" {
                ui.label(headline(&refusal.title, 17.));
            }
            ui.label(body(&refusal.summary));
            ui.label(headline(&refusal.next, 14.).color(BRAND));
            ui.separator();
            ui.label(small("Input, evidence and report controls are unavailable. Choose another example or open a permitted input."));
        });
}), ui, "Withheld result");
}
