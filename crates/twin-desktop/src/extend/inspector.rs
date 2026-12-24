//! Filters constrain navigation only. A selected index is always an ordinal
//! in the immutable report, never an index into the currently visible subset.
use super::*;
use twin_extend::{Finding, Metric};

mod source;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
enum Pane {
    Evidence,
    Metrics,
    Record,
}

pub(super) struct Inspector {
    selected: usize,
    witnesses: Vec<usize>,
    query: String,
    filter: Option<Decision>,
    visible: Vec<usize>,
    counts: [usize; 3],
    pane: Pane,
    focus_search: bool,
    reveal_row: bool,
    span_page: usize,
    input_page: usize,
}

const STATES: [Decision; 3] = [Decision::Block, Decision::Hold, Decision::Clear];
const ROW: f32 = 51.;

// Choose an opening row only. The report owns the client grade, the link
// decision and the order used by the finding list and F3.
fn opening_row(a: &Assessment) -> usize {
    let preferred = match a.decision {
        Decision::Block if metric_text(a, "Linked client observations") == Some("0") => a
            .findings
            .iter()
            .position(|f| f.id.starts_with("incident.separate."))
            .or_else(|| {
                a.findings
                    .iter()
                    .position(|f| f.id == "incident.binding" && f.decision == Decision::Hold)
            }),
        Decision::Clear if a.findings.iter().any(|f| f.id == "operation-attribution") => a
            .findings
            .iter()
            .position(|f| f.id == "operation-attribution"),
        Decision::Clear => a
            .findings
            .iter()
            .position(|f| f.id.starts_with("reader-row-")),
        _ => None,
    };
    preferred
        .or_else(|| a.findings.iter().position(|f| f.decision == a.decision))
        .unwrap_or(0)
}

fn signal_context(a: &Assessment) -> Option<String> {
    let down = metric_text(a, "Down readings")?;
    let event = metric_text(a, "Event cut")?;
    let known = metric_text(a, "Knowledge cut")?;
    Some(format!(
        "Down readings  {down}    ·    Event cut  {event} s    ·    Knowledge cut  {known} s"
    ))
}

impl Inspector {
    pub(super) fn new(a: &Assessment) -> Self {
        Self {
            selected: opening_row(a),
            witnesses: a
                .findings
                .iter()
                .map(|f| {
                    // Start at the declared deadline rather than the horizon.
                    if f.id.starts_with("deadline-") {
                        f.witnesses
                            .iter()
                            .position(|p| p == "/input/deadline_ms")
                            .unwrap_or(0)
                    } else {
                        0
                    }
                })
                .collect(),
            query: String::new(),
            filter: None,
            visible: (0..a.findings.len()).collect(),
            counts: STATES.map(|s| a.findings.iter().filter(|f| f.decision == s).count()),
            pane: Pane::Evidence,
            focus_search: false,
            reveal_row: true,
            span_page: 0,
            input_page: 0,
        }
    }

    fn focused(&self) -> Option<usize> {
        if self.visible.binary_search(&self.selected).is_ok() {
            Some(self.selected)
        } else {
            self.visible.first().copied()
        }
    }

    fn refresh(&mut self, a: &Assessment) {
        let search = self.query.trim().to_lowercase();
        let matches = |value: &str| value.to_lowercase().contains(&search);
        self.visible = a
            .findings
            .iter()
            .enumerate()
            .filter_map(|(index, f)| {
                if self.filter.is_some_and(|s| s != f.decision) {
                    return None;
                }
                (search.is_empty()
                    || matches(&f.title)
                    || matches(&f.detail)
                    || matches(&f.id)
                    || f.witnesses.iter().any(|w| matches(w)))
                .then_some(index)
            })
            .collect();
        self.reveal_row = true;
        self.span_page = 0;
        self.pane = Pane::Evidence;
    }

    fn reset(&mut self, a: &Assessment) {
        self.query.clear();
        self.filter = None;
        self.refresh(a);
    }

    fn select(&mut self, row: usize, scroll: bool) {
        self.selected = row;
        self.pane = Pane::Evidence;
        self.span_page = 0;
        self.reveal_row = scroll;
    }

    fn move_by(&mut self, forward: bool) {
        let Some(row) = self.focused() else { return };
        let Ok(i) = self.visible.binary_search(&row) else {
            return;
        };
        let len = self.visible.len();
        let target = if forward {
            (i + 1) % len
        } else {
            (i + len - 1) % len
        };
        self.select(self.visible[target], true);
    }

    pub(super) fn hotkeys(&mut self, ctx: &Context) {
        if shortcut(ctx, Modifiers::COMMAND, Key::F) {
            self.focus_search = true;
        }
        if shortcut(ctx, Modifiers::NONE, Key::F3) {
            self.move_by(true);
        }
        if shortcut(ctx, Modifiers::SHIFT, Key::F3) {
            self.move_by(false);
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, report: &Report, raw: &[u8]) {
        let a = &report.assessment;
        self.timeline(ui, report);
        let gap = if ui.available_width() < 865. {
            10.
        } else {
            14.
        };
        let width = ui.available_width();
        let left = ((width - gap) * 0.41).round().clamp(303., 465.);
        let height = ui.available_height().max(316.);
        let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let mut list = area;
        list.max.x = list.min.x + left;
        let mut detail = area;
        detail.min.x = list.max.x + gap;
        panel(ui, list, "s4-findings", |ui| self.findings(ui, a));
        panel(ui, detail, "s4-detail", |ui| self.detail(ui, report, raw));
    }

    // These are shortcuts to reader findings, in the exact order supplied.
    // Neither the attempt sequence nor bucket grades are recomputed here.
    fn timeline(&mut self, ui: &mut Ui, report: &Report) {
        let (prefix, label, seconds) = match report.kind.as_str() {
            "journey" | "incident" => ("journey-attempt-", "ATTEMPTS", false),
            "recovery" => ("bucket-", "SECONDS", true),
            _ => return,
        };
        let a = &report.assessment;
        let rows: Vec<_> = a
            .findings
            .iter()
            .enumerate()
            .filter_map(|(i, f)| f.id.strip_prefix(prefix).map(|name| (i, name, f)))
            .collect();
        if rows.is_empty() {
            return;
        }
        let second_metric =
            |label: &str| metric_text(a, label).and_then(|value| value.parse::<usize>().ok());
        let end = second_metric("Window ending second");
        let last = second_metric("Last eligible second");
        ui.horizontal(|ui| {
            ui.label(caption(label));
            let gap = 5.;
            ui.spacing_mut().item_spacing = vec2(gap, 3.);
            let width = ((ui.available_width() + gap) / rows.len() as f32 - gap).clamp(
                if seconds { 41. } else { 170. },
                if seconds { 60. } else { 294. },
            );
            crate::accessibility::region(
                ScrollArea::horizontal()
                    .id_salt("s4-time")
                    .auto_shrink([true, true])
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (i, name, f) in rows {
                                let (verdict, fg, bg) = status(f.decision);
                                let selected =
                                    self.focused() == Some(i) && self.pane == Pane::Evidence;
                                let (rect, r) = ui.allocate_exact_size(
                                    vec2(width, if seconds { 36. } else { 31. }),
                                    Sense::click(),
                                );
                                let stroke = if selected || r.has_focus() {
                                    Stroke::new(1.7_f32, fg)
                                } else if r.hovered() {
                                    Stroke::new(1_f32, fg)
                                } else {
                                    Stroke::new(1_f32, BORDER)
                                };
                                let p = ui.painter();
                                p.rect(
                                    rect,
                                    6,
                                    if seconds || selected { bg } else { WHITE },
                                    stroke,
                                    StrokeKind::Inside,
                                );
                                if seconds {
                                    let second = name.parse::<usize>().ok();
                                    let focused =
                                        end.zip(second).is_some_and(|(b, n)| n <= b && n + 2 >= b);
                                    let edge = second.is_some() && second == last;
                                    p.text(
                                        rect.center() - vec2(6., 1.),
                                        Align2::CENTER_CENTER,
                                        name,
                                        font(13.),
                                        fg,
                                    );
                                    let c = rect.center() + vec2(9., -1.);
                                    let stroke = Stroke::new(1.7_f32, fg);
                                    match f.decision {
                                        Decision::Clear => {
                                            p.line_segment(
                                                [c + vec2(-4., 0.), c + vec2(-1., 3.)],
                                                stroke,
                                            );
                                            p.line_segment(
                                                [c + vec2(-1., 3.), c + vec2(4., -3.)],
                                                stroke,
                                            );
                                        }
                                        Decision::Block => {
                                            for d in [-3., 3.] {
                                                p.line_segment(
                                                    [c + vec2(d, -3.), c + vec2(-d, 3.)],
                                                    stroke,
                                                );
                                            }
                                        }
                                        Decision::Hold => {
                                            p.text(c, Align2::CENTER_CENTER, "?", font(14.), fg);
                                        }
                                    }
                                    if focused {
                                        p.hline(
                                            rect.shrink(3.).x_range(),
                                            rect.bottom() - 2.,
                                            Stroke::new(2.6_f32, INK),
                                        );
                                    }
                                    if edge {
                                        p.vline(
                                            rect.right() - 1.,
                                            rect.shrink(1.).y_range(),
                                            Stroke::new(2.8_f32, INK),
                                        );
                                    }
                                } else {
                                    p.circle_filled(rect.left_center() + vec2(13., 0.), 3.5, fg);
                                    single_line(
                                        ui,
                                        rect.left_center() + vec2(24., 0.),
                                        width - 85.,
                                        &format!(
                                            "{} · {name}",
                                            if f.title.starts_with("Synthetic check · ") {
                                                "Probe"
                                            } else {
                                                "Client"
                                            }
                                        ),
                                        font(13.5),
                                        INK,
                                    );
                                    p.text(
                                        rect.right_center() - vec2(12., 0.),
                                        Align2::RIGHT_CENTER,
                                        verdict,
                                        font(12.5),
                                        fg,
                                    );
                                }
                                r.widget_info(|| {
                                    WidgetInfo::selected(
                                        WidgetType::Button,
                                        ui.is_enabled(),
                                        selected,
                                        format!("{} · {verdict}", f.title),
                                    )
                                });
                                if r.on_hover_cursor(CursorIcon::PointingHand)
                                    .on_hover_text(format!(
                                        "{} · {verdict}\nOpen the finding and clear filters",
                                        f.title
                                    ))
                                    .clicked()
                                {
                                    self.reset(a);
                                    self.select(i, true);
                                }
                            }
                        });
                    }),
                ui,
                "Timeline",
            );
        });
        if seconds && let (Some(end), Some(last)) = (end, last) {
            let deadline = metric_text(a, "Deadline").unwrap_or("unknown");
            ui.label(small(format!("Underlined window  {}–{} s    ·    Deadline  {deadline}    ·    Last eligible second  {last}    ·    Three consecutive passes required",end.saturating_sub(2),end)).color(MUTED));
        }
    }

    fn findings(&mut self, ui: &mut Ui, a: &Assessment) {
        let total = a.findings.len();
        ui.horizontal(|ui| {
            ui.label(headline("Findings", 17.));
            ui.label(small(format!("{} of {total}", self.visible.len())));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                ui.add_enabled_ui(!self.visible.is_empty(), |ui| {
                    if arrow(ui, true, "Next finding  ·  F3").clicked() {
                        self.move_by(true);
                    }
                    if arrow(ui, false, "Previous finding  ·  Shift+F3").clicked() {
                        self.move_by(false);
                    }
                });
            });
        });
        ui.horizontal(|ui| {
            let active = self.filter.is_some() || !self.query.is_empty();
            let width = (ui.available_width() - if active { 61. } else { 0. }).max(100.);
            let search = ui.add_sized(
                [width, 30.],
                TextEdit::singleline(&mut self.query)
                    .hint_text("Find text, ID or pointer    Ctrl+F")
                    .char_limit(128),
            );
            crate::accessibility::edit(&search, "Find text, ID or pointer");
            if std::mem::take(&mut self.focus_search) {
                search.request_focus();
            }
            if search.changed() {
                self.refresh(a);
            }
            if active
                && (ui
                    .add(Button::new(headline("Reset", 12.)).min_size(vec2(49., 29.)))
                    .clicked()
                    || (search.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape))))
            {
                self.reset(a);
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let width = ((ui.available_width() - 9.) / 4.).floor();
            for (option, count) in
                std::iter::once((None, total)).chain(STATES.into_iter().map(Some).zip(self.counts))
            {
                let (name, fg, bg) = option.map(status).unwrap_or(("All", BRAND, ICE));
                let selected = option == self.filter;
                let (rect, r) = ui.allocate_exact_size(vec2(width, 27.), Sense::click());
                let p = ui.painter();
                let border = if r.has_focus() || r.hovered() {
                    Stroke::new(1_f32, fg)
                } else {
                    Stroke::NONE
                };
                p.rect(
                    rect,
                    5,
                    if selected { bg } else { PAPER },
                    border,
                    StrokeKind::Inside,
                );
                let label = format!("{name} {count}");
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    &label,
                    font(if width < 74. { 11.5 } else { 12.5 }),
                    if selected { fg } else { MUTED },
                );
                r.widget_info(|| {
                    WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), selected, &label)
                });
                if r.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.filter = option;
                    self.refresh(a);
                }
            }
        });
        if self.visible.is_empty() {
            ui.add_space(9.);
            ui.label(headline("No matching findings", 15.));
            ui.label(body("The decision still covers the full input."));
            if action(ui, "Show all findings", false).clicked() {
                self.reset(a);
            }
            return;
        }
        ui.spacing_mut().item_spacing.y = 3.;
        let mut scroll = ScrollArea::vertical()
            .id_salt("s4-rows")
            .auto_shrink([false, false]);
        let selected = self.focused();
        if std::mem::take(&mut self.reveal_row)
            && let Some(row) = selected
            && let Ok(i) = self.visible.binary_search(&row)
        {
            let step = ROW + ui.spacing().item_spacing.y;
            let offset = ((i as f32 + 0.5) * step - ui.available_height() / 2.).max(0.);
            scroll = scroll.vertical_scroll_offset(offset);
        }
        crate::accessibility::region(
            scroll.show_rows(ui, ROW, self.visible.len(), |ui, range| {
                for ordinal in range {
                    let row = self.visible[ordinal];
                    let f = &a.findings[row];
                    let response = ui
                        .push_id(row, |ui| finding_row(ui, f, selected == Some(row)))
                        .inner;
                    if response.clicked() {
                        self.select(row, false);
                    }
                }
            }),
            ui,
            "Findings",
        );
    }

    fn detail(&mut self, ui: &mut Ui, report: &Report, raw: &[u8]) {
        let a = &report.assessment;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            for (pane, title) in [
                (Pane::Evidence, "Evidence".into()),
                (Pane::Metrics, format!("Metrics  {}", a.metrics.len())),
                (Pane::Record, "Record".into()),
            ] {
                if tab(ui, &title, pane == self.pane).clicked() {
                    self.pane = pane;
                }
            }
        });
        ui.separator();
        let focused = self.focused();
        let target = if self.pane == Pane::Evidence {
            focused
        } else {
            None
        };
        crate::accessibility::region(
            ScrollArea::vertical()
                .id_salt(("s4-inspector", self.pane, target))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width((ui.available_width() - 6.).max(150.));
                    match self.pane {
                        Pane::Evidence => {
                            if let Some(row) = focused {
                                let f = &a.findings[row];
                                ui.horizontal(|ui| {
                                    decision_badge(ui, f.decision);
                                    ui.add(
                                        Label::new(headline(&f.title, 16.)).wrap().selectable(true),
                                    );
                                });
                                ui.add(Label::new(mono(&f.id)).wrap().selectable(true));
                                ui.add(Label::new(body(&f.detail)).wrap().selectable(true));
                                if f.id.starts_with("incident.separate.")
                                    && let Some(context) = signal_context(a)
                                {
                                    ui.add(Label::new(small(context)).wrap().selectable(true));
                                }
                                ui.add_space(2.);
                                ui.separator();
                                source::evidence(
                                    ui,
                                    report,
                                    raw,
                                    f,
                                    &mut self.witnesses[row],
                                    &mut self.span_page,
                                );
                            } else {
                                ui.label(body(
                                    "Select a matching finding to inspect its original input.",
                                ));
                            }
                        }
                        Pane::Metrics => measures(ui, &a.metrics),
                        Pane::Record => source::record(ui, report, raw, &mut self.input_page),
                    }
                }),
            ui,
            "Finding details",
        );
    }
}

fn panel(ui: &mut Ui, rect: Rect, id: &str, contents: impl FnOnce(&mut Ui)) {
    ui.scope_builder(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            card()
                .inner_margin(Margin::symmetric(13, 11))
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size_before_wrap());
                    ui.spacing_mut().item_spacing.y = 7.;
                    ui.spacing_mut().scroll = egui::style::ScrollStyle::thin();
                    contents(ui);
                });
        },
    );
}

fn arrow(ui: &mut Ui, next: bool, text: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(28., 27.), Sense::click());
    let accent = response.hovered() || response.has_focus();
    let p = ui.painter();
    p.rect(
        rect,
        5,
        if accent { ICE } else { WHITE },
        Stroke::new(1_f32, if accent { BRAND } else { BORDER }),
        StrokeKind::Inside,
    );
    let x = if next { 2.25 } else { -2.25 };
    p.line_segment(
        [rect.center() + vec2(-x, -4.5), rect.center() + vec2(x, 0.)],
        Stroke::new(1.6_f32, INK),
    );
    p.line_segment(
        [rect.center() + vec2(-x, 4.5), rect.center() + vec2(x, 0.)],
        Stroke::new(1.6_f32, INK),
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), text));
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(text)
}

fn finding_row(ui: &mut Ui, finding: &Finding, selected: bool) -> Response {
    let (rect, r) = ui.allocate_exact_size(
        vec2((ui.available_width() - 3.).max(100.), ROW),
        Sense::click(),
    );
    let (name, color, _) = status(finding.decision);
    let p = ui.painter();
    if selected || r.has_focus() || r.hovered() {
        let stroke = if r.has_focus() {
            Stroke::new(1.5_f32, BRAND)
        } else {
            Stroke::NONE
        };
        p.rect(
            rect,
            6,
            if selected { ICE } else { PAPER },
            stroke,
            StrokeKind::Inside,
        );
    } else {
        p.hline(
            rect.shrink(7.).x_range(),
            rect.bottom() + 1.,
            Stroke::new(0.7_f32, BORDER),
        );
    }
    if selected {
        p.vline(
            rect.left() + 2.,
            rect.shrink(8.).y_range(),
            Stroke::new(2.5_f32, BRAND),
        );
    }
    single_line(
        ui,
        rect.left_top() + vec2(11., 15.),
        rect.width() - 21.,
        &finding.title,
        font(14.),
        INK,
    );
    p.circle_filled(rect.left_bottom() + vec2(15., -15.), 3.4, color);
    p.text(
        rect.left_bottom() + vec2(25., -15.),
        Align2::LEFT_CENTER,
        name,
        font(12.),
        color,
    );
    let count = finding.witnesses.len();
    let sources = if count == 1 {
        "1 reference".into()
    } else {
        format!("{count} references")
    };
    p.text(
        rect.right_bottom() - vec2(11., 15.),
        Align2::RIGHT_CENTER,
        &sources,
        FontId::proportional(12.),
        MUTED,
    );
    r.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::Button,
            ui.is_enabled(),
            selected,
            format!("{} · {name} · {sources}", finding.title),
        )
    });
    r.on_hover_cursor(CursorIcon::PointingHand)
}

fn measures(ui: &mut Ui, metrics: &[Metric]) {
    ui.label(small(
        "Metrics cover the whole question, across all findings.",
    ));
    if metrics.is_empty() {
        ui.label(body("The reader reported no metrics."));
    }
    for (index, metric) in metrics.iter().enumerate() {
        Frame::new()
            .fill(if index % 2 == 0 { PAPER } else { WHITE })
            .corner_radius(5)
            .inner_margin(7)
            .show(ui, |ui| {
                fill(ui);
                ui.columns(2, |columns| {
                    columns[0].add(Label::new(body(&metric.label)).wrap().selectable(true));
                    columns[1].add(
                        Label::new(headline(&metric.value, 14.).color(BRAND))
                            .wrap()
                            .selectable(true),
                    );
                });
            });
    }
}
