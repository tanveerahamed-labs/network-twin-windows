use super::*;

/// The navigation order follows an operator's questions. It is intentionally
/// independent of the reader's wire dispatch order.
pub(super) const STUDIES: [&str; 11] = [
    "journey",
    "incident",
    "recovery",
    "inventory",
    "reader",
    "operation",
    "chain",
    "stream",
    "demand",
    "platform",
    "replay",
];

/// Keep numeric shortcuts stable when adding studies inside a section.
pub(super) fn shortcut_for(kind: &str) -> Option<(Key, &'static str)> {
    Some(match kind {
        "journey" => (Key::Num1, "1"),
        "incident" => (Key::I, "I"),
        "recovery" => (Key::Num2, "2"),
        "inventory" => (Key::Num3, "3"),
        "reader" => (Key::Num4, "4"),
        "operation" => (Key::P, "P"),
        "chain" => (Key::Num5, "5"),
        "stream" => (Key::Num6, "6"),
        "demand" => (Key::Num7, "7"),
        "platform" => (Key::Num8, "8"),
        "replay" => (Key::Num9, "9"),
        _ => return None,
    })
}

pub(super) fn rail(
    ui: &mut Ui,
    current: Option<&str>,
    ready: bool,
    request: &mut Option<Request>,
) -> (bool, bool) {
    let compact = ui.available_height() < 760.;
    let row = if compact { 32. } else { 38. };
    let mut back = false;
    let mut scale = false;
    crate::accessibility::region(
        ScrollArea::vertical().id_salt("s4-nav").show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = if compact { 4. } else { 6. };
            ui.horizontal(|ui| {
                emblem(ui);
                ui.label(headline("Network Twin", 18.).color(WHITE));
            });
            crate::accessibility::launcher(ui);
            ui.add_space(4.);
            ui.label(caption("S4    /    EXTEND").color(MINT));
            ui.add_space(4.);
            ui.add_enabled_ui(ready, |ui| {
                for (i, kind) in STUDIES.into_iter().enumerate() {
                    let section = match i {
                        0 => Some("EXPERIENCE"),
                        3 => Some("EVIDENCE"),
                        8 => Some("SCENARIOS"),
                        _ => None,
                    };
                    if let Some(label) = section {
                        ui.add_space(if compact { 5. } else { 9. });
                        ui.label(caption(label).color(LIGHT));
                    }
                    let selected = current == Some(kind);
                    let r = link(ui, kind, heading(kind), selected, row).on_hover_text(format!(
                        "Open the first synthetic example  ·  Ctrl+{}",
                        shortcut_for(kind).map_or("?", |(_, key)| key)
                    ));
                    if r.clicked() && (!selected || current.is_none()) {
                        *request = Some(first_example(kind));
                    }
                }
            });
            ui.add_space(if compact { 10. } else { 16. });
            ui.visuals_mut().widgets.noninteractive.bg_stroke =
                Stroke::new(1_f32, Color32::from_rgb(54, 80, 99));
            ui.separator();
            ui.add_enabled_ui(ready, |ui| {
                back = link(ui, "back", "S3   Compare", false, row)
                    .on_hover_text("Return to Compare. This review stays open.")
                    .clicked();
                scale = link(ui, "scale", "S5   Scale", false, row)
                    .on_hover_text("Open Scale and recovery    Ctrl+Shift+5")
                    .clicked();
            });
            ui.add_space((ui.available_height() - 74.).max(8.));
            Frame::new()
                .fill(DEEP)
                .corner_radius(8)
                .inner_margin(Margin::symmetric(11, 8))
                .show(ui, |ui| {
                    fill(ui);
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.label(headline("Offline  ·  Synthetic only", 13.).color(MINT));
                    ui.label(small("No device actions").color(LIGHT));
                });
        }),
        ui,
        "Workspaces",
    );
    (back, scale)
}

fn link(ui: &mut Ui, kind: &str, title: &str, selected: bool, h: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let p = ui.painter();
    let color = if selected {
        MINT
    } else if r.hovered() || r.has_focus() {
        WHITE
    } else {
        LIGHT
    };
    let fill = if selected {
        Color32::from_rgb(27, 74, 81)
    } else if r.hovered() {
        DEEP
    } else {
        NAVY
    };
    let stroke = if r.has_focus() {
        Stroke::new(1.5_f32, MINT)
    } else {
        Stroke::NONE
    };
    p.rect(rect, 7, fill, stroke, StrokeKind::Inside);
    if selected {
        p.vline(
            rect.left() + 3.,
            rect.shrink(9.).y_range(),
            Stroke::new(2.5_f32, MINT),
        );
    }
    glyph(p, rect.left_center() + vec2(20., 0.), kind, color);
    single_line(
        ui,
        rect.left_center() + vec2(39., 0.),
        rect.width() - 42.,
        title,
        font(13.5),
        color,
    );
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), selected, title));
    crate::accessibility::record(&r, title);
    r.on_hover_cursor(CursorIcon::PointingHand)
}

fn glyph(p: &Painter, c: Pos2, kind: &str, color: Color32) {
    let stroke = Stroke::new(1.45_f32, color);
    let line = |x, y, a, b| {
        p.line_segment([c + vec2(x, y), c + vec2(a, b)], stroke);
    };
    let dot = |x, y, radius| {
        p.circle_stroke(c + vec2(x, y), radius, stroke);
    };
    let frame = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_center_size(c + vec2(x, y), vec2(w, h)),
            1,
            stroke,
            StrokeKind::Middle,
        );
    };
    match kind {
        "scale" => {
            line(-7., 0., 7., 0.);
            line(7., 0., 1., -6.);
            line(7., 0., 1., 6.);
        }
        "journey" => {
            dot(-6., 4., 2.25);
            dot(6., -4., 2.25);
            line(-3.75, 4., 0., 4.);
            line(0., 4., 0., -4.);
            line(0., -4., 3.75, -4.);
        }
        "incident" => {
            dot(-2., -2., 5.8);
            line(2., 2., 7., 7.);
            line(-5., -2., -3., -2.);
            line(-3., -2., -2., -4.);
            line(-2., -4., 0., 0.);
            line(0., 0., 1., -2.);
        }
        "operation" => {
            frame(0., 0., 13., 15.);
            line(-3., -3., 3., -3.);
            line(-3., 1., -1., 3.);
            line(-1., 3., 3., 0.);
        }
        "recovery" => {
            dot(0., 0., 7.25);
            line(0., -4., 0., 0.);
            line(0., 0., 3.5, 2.);
        }
        "inventory" => {
            for x in [-4.25, 4.25] {
                for y in [-4.25, 4.25] {
                    frame(x, y, 5.5, 5.5);
                }
            }
        }
        "reader" => {
            frame(0., 0., 12., 15.);
            for y in [-3.5, 0., 3.5] {
                line(-3., y, if y > 0. { 0. } else { 3. }, y);
            }
        }
        "chain" => {
            dot(-5.5, 4., 2.);
            dot(5.5, 4., 2.);
            dot(0., -5., 2.);
            line(-4.5, 2., -1., -3.);
            line(4.5, 2., 1., -3.);
            line(-3., 4., 3., 4.);
        }
        "stream" => {
            for (x, y, a, b) in [
                (-8., 0., -5., 0.),
                (-5., 0., -2., -6.),
                (-2., -6., 1., 6.),
                (1., 6., 4., 0.),
                (4., 0., 8., 0.),
            ] {
                line(x, y, a, b);
            }
        }
        "demand" => {
            for (x, y) in [(-5., 1.), (0., -3.), (5., -7.)] {
                frame(x, (6. + y) / 2., 2., 6. - y);
            }
        }
        "platform" => {
            frame(0., -4.25, 15., 5.5);
            frame(0., 4.25, 15., 5.5);
            line(-5., -4.25, -3., -4.25);
            line(-5., 4.25, -3., 4.25);
        }
        "replay" => {
            dot(0., 0., 7.5);
            p.add(Shape::convex_polygon(
                vec![c + vec2(-2., -3.5), c + vec2(4., 0.), c + vec2(-2., 3.5)],
                color,
                Stroke::NONE,
            ));
        }
        _ => {
            line(-7., 0., 7., 0.);
            line(-7., 0., -1., -6.);
            line(-7., 0., -1., 6.);
        }
    }
}
