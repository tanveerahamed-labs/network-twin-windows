use eframe::egui::{self, *};
use twin_core::reason::State;
pub const NAVY: Color32 = Color32::from_rgb(18, 38, 54);
pub const DEEP: Color32 = Color32::from_rgb(26, 51, 69);
pub const PAPER: Color32 = Color32::from_rgb(243, 247, 249);
pub const INK: Color32 = Color32::from_rgb(23, 46, 65);
pub const MUTED: Color32 = Color32::from_rgb(83, 107, 124);
pub const BORDER: Color32 = Color32::from_rgb(209, 223, 230);
pub const BRAND: Color32 = Color32::from_rgb(0, 109, 104);
pub const MINT: Color32 = Color32::from_rgb(127, 229, 208);
pub const LIGHT: Color32 = Color32::from_rgb(189, 210, 223);
pub const ICE: Color32 = Color32::from_rgb(224, 243, 240);
pub const WHITE: Color32 = Color32::WHITE;
pub const AMBER: Color32 = Color32::from_rgb(145, 82, 5);
pub const WARM: Color32 = Color32::from_rgb(255, 241, 213);
pub const RED: Color32 = Color32::from_rgb(172, 48, 55);
pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("heading".into()))
}
pub fn headline(x: impl Into<String>, n: f32) -> RichText {
    RichText::new(x).font(font(n)).color(INK)
}
pub fn small(x: impl Into<String>) -> RichText {
    RichText::new(x).size(12.).color(MUTED)
}
pub fn body(x: impl Into<String>) -> RichText {
    RichText::new(x).size(14.).color(INK)
}
pub fn caption(x: impl Into<String>) -> RichText {
    headline(x, 11.).color(MUTED).extra_letter_spacing(0.85)
}
pub fn mono(x: impl Into<String>) -> RichText {
    RichText::new(x).monospace().size(12.).color(MUTED)
}
pub fn configure(ctx: &Context) {
    let mut f = FontDefinitions::default();
    for (name, filename) in [("ui", "segoeui.ttf"), ("em", "seguisb.ttf")] {
        #[cfg(windows)]
        if let Ok(d) = std::fs::read(std::path::Path::new(r"C:\Windows\Fonts").join(filename)) {
            f.font_data
                .insert(name.into(), std::sync::Arc::new(FontData::from_owned(d)));
            if name == "ui" {
                f.families
                    .get_mut(&FontFamily::Proportional)
                    .unwrap()
                    .insert(0, name.into());
            }
        }
        #[cfg(not(windows))]
        let _ = (name, filename);
    }
    let mut heads = f.families[&FontFamily::Proportional].clone();
    if f.font_data.contains_key("em") {
        heads.insert(0, "em".into())
    }
    f.families.insert(FontFamily::Name("heading".into()), heads);
    ctx.set_fonts(f);
    let mut style = (*ctx.style()).clone();
    style.visuals = Visuals::light();
    style.visuals.override_text_color = Some(INK);
    style.visuals.panel_fill = PAPER;
    style.visuals.window_fill = WHITE;
    style.visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    style.visuals.extreme_bg_color = WHITE;
    style.visuals.hyperlink_color = BRAND;
    style.visuals.selection.bg_fill = Color32::from_rgb(168, 222, 217);
    style.visuals.widgets.inactive.bg_fill = WHITE;
    style.visuals.widgets.inactive.weak_bg_fill = WHITE;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    style.visuals.widgets.hovered.weak_bg_fill = ICE;
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BRAND);
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, BRAND);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    style.spacing.item_spacing = vec2(8., 7.);
    style.spacing.button_padding = vec2(11., 6.);
    style.spacing.interact_size = vec2(36., 29.);
    style
        .text_styles
        .insert(TextStyle::Body, FontId::proportional(14.));
    style
        .text_styles
        .insert(TextStyle::Button, FontId::proportional(14.));
    ctx.set_style(style);
    crate::accessibility::install(ctx);
}
pub fn card() -> Frame {
    Frame::new()
        .fill(WHITE)
        .inner_margin(Margin::same(16))
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(11)
}
pub fn fill(ui: &mut Ui) {
    ui.set_min_width(ui.available_width());
}
pub fn badge(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .corner_radius(5)
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(headline(label, 11.5).color(fg));
        });
}
pub fn chip(ui: &mut Ui, s: State) {
    let (fg, bg, name) = match s {
        State::Exact => (BRAND, ICE, "Exact"),
        State::Lower => (AMBER, WARM, "Lower bound"),
        State::Unknown => (MUTED, PAPER, "Unknown"),
        State::Conflict => (RED, Color32::from_rgb(255, 233, 232), "Conflict"),
    };
    badge(ui, name, fg, bg);
}
pub fn action(ui: &mut Ui, text: &str, primary: bool) -> Response {
    let mut b = Button::new(headline(text, 13.).color(if primary { WHITE } else { INK }))
        .corner_radius(6)
        .min_size(vec2(0., 32.));
    if primary {
        b = b.fill(BRAND).stroke(Stroke::NONE)
    }
    let response = ui.add(b);
    crate::accessibility::record(&response, text);
    response.on_hover_cursor(CursorIcon::PointingHand)
}
pub fn tab(ui: &mut Ui, text: &str, sel: bool) -> Response {
    let response = ui.add(
        Button::new(headline(text, 13.).color(if sel { BRAND } else { MUTED }))
            .fill(if sel { ICE } else { Color32::TRANSPARENT })
            .stroke(Stroke::NONE)
            .corner_radius(6),
    );
    crate::accessibility::choice(&response, text, sel);
    response.on_hover_cursor(CursorIcon::PointingHand)
}
pub fn nav(ui: &mut Ui, item: &str, sel: bool) -> Response {
    nav_height(ui, item, sel, 39.)
}
pub fn nav_height(ui: &mut Ui, item: &str, sel: bool, height: f32) -> Response {
    let c = if sel {
        Color32::from_rgb(28, 75, 82)
    } else {
        NAVY
    };
    let r = ui.add_sized(
        [ui.available_width(), height],
        Button::new(headline(item, 14.).color(if sel { MINT } else { LIGHT }))
            .fill(c)
            .stroke(Stroke::NONE)
            .corner_radius(7),
    );
    if sel {
        let b = r.rect.shrink2(vec2(5., 9.));
        ui.painter()
            .vline(b.left(), b.y_range(), Stroke::new(3.0_f32, MINT));
    }
    if r.hovered() {
        ui.painter()
            .rect_stroke(r.rect, 7, Stroke::new(1.0_f32, MINT), StrokeKind::Inside);
    }
    crate::accessibility::choice(&r, item, sel);
    r.on_hover_cursor(CursorIcon::PointingHand)
}
pub fn emblem(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(31., 32.), Sense::hover());
    let v = rect.center();
    let ps = [
        v + vec2(-10., -6.),
        v + vec2(7., -10.),
        v + vec2(10., 8.),
        v + vec2(-6., 10.),
    ];
    for [i, j] in [[0, 1], [0, 3], [1, 2], [2, 3], [1, 3]] {
        ui.painter()
            .line_segment([ps[i], ps[j]], Stroke::new(1.7_f32, MINT));
    }
    for p in ps {
        ui.painter().circle_filled(p, 4., MINT);
        ui.painter().circle_filled(p, 1.9, NAVY);
    }
}
pub fn ellipsis(value: &str, limit: usize) -> String {
    if value.chars().count() > limit {
        let mut s = value
            .chars()
            .take(limit.saturating_sub(1))
            .collect::<String>();
        s.push('…');
        s
    } else {
        value.to_owned()
    }
}
pub fn branch(ui: &mut Ui, from: Pos2, to: Pos2, active: bool) {
    let x = (from.x + to.x) * 0.5;
    let c = if active {
        Color32::from_rgb(57, 153, 148)
    } else {
        BORDER
    };
    let graph = ui.painter();
    for segment in [
        [from, pos2(x, from.y)],
        [pos2(x, from.y), pos2(x, to.y)],
        [pos2(x, to.y), to],
    ] {
        graph.line_segment(segment, Stroke::new(1.6_f32, c));
    }
    graph.circle_filled(to, 3., c);
}
pub fn node(ui: &mut Ui, rect: Rect, id: &str, name: &str, kind: &str, active: bool) -> Response {
    let r = ui.interact(rect, ui.id().with(id), Sense::click());
    let c = if active || r.hovered() { BRAND } else { BORDER };
    let b = if active { ICE } else { WHITE };
    let p = ui.painter();
    p.rect(
        rect,
        8,
        b,
        Stroke::new(
            if active || r.has_focus() {
                1.7_f32
            } else {
                1.0_f32
            },
            c,
        ),
        StrokeKind::Inside,
    );
    p.text(
        rect.left_top() + vec2(11., 8.),
        Align2::LEFT_TOP,
        kind,
        FontId::proportional(11.5),
        if active { BRAND } else { MUTED },
    );
    let max = (rect.width() / 7.6).floor() as usize;
    p.with_clip_rect(rect.intersect(ui.clip_rect())).text(
        rect.left_bottom() + vec2(11., -7.),
        Align2::LEFT_BOTTOM,
        ellipsis(name, max.saturating_sub(2)),
        font(14.),
        INK,
    );
    r.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            format!("{kind} {name}"),
        )
    });
    crate::accessibility::choice(&r, &format!("{kind} {name}"), active);
    let response = r.on_hover_cursor(CursorIcon::PointingHand);
    if name.chars().count() > max.saturating_sub(2) {
        response.on_hover_text(name)
    } else {
        response
    }
}
