//! Search and grade filters only change which finding is in focus.
//! The summary, metrics, chart and exported report always cover the study.
use super::*;
use twin_scale::{Finding, Study};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Pane {
    Evidence,
    Metrics,
    Points,
    Record,
}

pub(super) struct Inspector {
    pane: Pane,
    selected: usize,
    rows: Vec<usize>,
    query: String,
    filter: Option<Grade>,
    counts: [usize; 3],
    reveal: bool,
    search: bool,
    point: usize,
    jump: Option<usize>,
}

const ROW: f32 = 49.;

impl Inspector {
    pub(super) fn new(study: &Study) -> Self {
        let selected = study
            .findings
            .iter()
            .position(|f| f.grade == study.grade)
            .unwrap_or(0);
        Self {
            pane: Pane::Evidence,
            selected,
            rows: (0..study.findings.len()).collect(),
            query: String::new(),
            filter: None,
            counts: STATES.map(|g| study.findings.iter().filter(|f| f.grade == g).count()),
            reveal: true,
            search: false,
            point: 0,
            jump: None,
        }
    }

    fn focus(&self) -> Option<usize> {
        self.rows
            .iter()
            .copied()
            .find(|i| *i == self.selected)
            .or_else(|| self.rows.first().copied())
    }

    fn refresh(&mut self, study: &Study) {
        let search = self.query.trim().to_lowercase();
        let matches = |s: &str| s.to_lowercase().contains(&search);
        self.rows = study
            .findings
            .iter()
            .enumerate()
            .filter(|(_, f)| self.filter.is_none_or(|g| f.grade == g))
            .filter(|(_, f)| {
                search.is_empty()
                    || matches(&f.title)
                    || matches(&f.id)
                    || matches(&f.detail)
                    || f.witnesses.iter().any(|s| matches(s))
            })
            .map(|(i, _)| i)
            .collect();
        self.reveal = true;
        self.pane = Pane::Evidence;
        self.jump = None;
    }

    fn step(&mut self, forward: bool) {
        let Some(i) = self.focus() else { return };
        let Some(pos) = self.rows.iter().position(|&row| row == i) else {
            return;
        };
        let len = self.rows.len();
        self.selected = self.rows[if forward {
            (pos + 1) % len
        } else {
            (pos + len - 1) % len
        }];
        self.pane = Pane::Evidence;
        self.jump = None;
        self.reveal = true;
    }

    pub(super) fn keys(&mut self, ctx: &Context, study: &Study) {
        if pressed(ctx, Modifiers::COMMAND, Key::F) {
            self.search = true;
        }
        if pressed(ctx, Modifiers::NONE, Key::F3) {
            self.step(true);
        }
        if pressed(ctx, Modifiers::SHIFT, Key::F3) {
            self.step(false);
        }
        if pressed(ctx, Modifiers::COMMAND, Key::M) && !study.metrics.is_empty() {
            self.pane = Pane::Metrics;
            self.jump = None;
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, review: &Review) {
        let study = &review.study;
        self.overview(ui, study);
        if !study.metrics.is_empty() {
            self.highlights(ui, study);
        }
        let width = ui.available_width();
        let gap = if width < 880. { 9. } else { 13. };
        let left = ((width - gap) * 0.38).round().clamp(300., 455.);
        let height = ui.available_height().max(290.);
        let (area, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let mut list = area;
        list.max.x = list.left() + left;
        let mut detail = area;
        detail.min.x = list.right() + gap;
        panel(ui, list, "list", |ui| self.list(ui, study));
        panel(ui, detail, "details", |ui| self.detail(ui, review));
    }

    fn overview(&mut self, ui: &mut Ui, study: &Study) {
        let compact = ui.available_width() < 920.;
        let pad = if compact {
            Margin::symmetric(14, 11)
        } else {
            Margin::symmetric(17, 14)
        };
        let response = card().inner_margin(pad).show(ui, |ui| {
            fill(ui);
            let width = ui.available_width();
            let graph = (width * 0.37).clamp(265., 510.);
            let left = width - graph - if compact { 13. } else { 22. };
            let origin = ui.next_widget_position();
            let min = if compact { 140. } else { 149. };
            let area = Rect::from_min_size(origin, vec2(left, min));
            let answer = ui.scope_builder(
                UiBuilder::new()
                    .id_salt("answer")
                    .max_rect(area)
                    .layout(Layout::top_down(Align::Min)),
                |ui| {
                    ui.set_width(left);
                    ui.set_min_height(min);
                    ui.spacing_mut().item_spacing.y = if compact { 5. } else { 8. };
                    ui.horizontal_top(|ui| {
                        grade_badge(ui, study.grade);
                        copyable(ui, headline(&study.title, if compact { 17. } else { 19. }));
                    });
                    copyable(ui, body(&study.summary));
                    ui.horizontal_top(|ui| {
                        ui.label(headline("Next step", 14.).color(BRAND));
                        copyable(ui, body(&study.next));
                    });
                },
            );
            let chart = Rect::from_min_size(
                origin + vec2(width - graph, 0.),
                vec2(graph, answer.response.rect.height()),
            );
            if plot::summary(ui, chart, study, &mut self.point) {
                self.pane = Pane::Points;
                self.jump = Some(self.point);
            }
        });
        let edge = response.response.rect;
        ui.painter().vline(
            edge.left() + 1.5,
            edge.shrink(13.).y_range(),
            Stroke::new(3_f32, status(study.grade).1),
        );
    }

    fn highlights(&mut self, ui: &mut Ui, study: &Study) {
        let compact = ui.available_width() < 950.;
        let n = study.metrics.len().min(if compact { 3 } else { 4 });
        let h = if compact { 57. } else { 67. };
        let (strip, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let p = ui.painter();
        p.rect(
            strip,
            9,
            WHITE,
            Stroke::new(1_f32, BORDER),
            StrokeKind::Inside,
        );
        let w = strip.width() / n as f32;
        for (i, metric) in study.metrics.iter().take(n).enumerate() {
            let cell = Rect::from_min_size(strip.min + vec2(w * i as f32, 0.), vec2(w, h));
            let r = ui.interact(
                cell.shrink(2.),
                ui.make_persistent_id(("s5-highlight", i)),
                Sense::click(),
            );
            if i > 0 {
                p.vline(
                    cell.left(),
                    cell.shrink(11.).y_range(),
                    Stroke::new(1_f32, BORDER),
                );
            }
            if r.hovered() || r.has_focus() {
                p.rect(
                    cell.shrink(2.),
                    7,
                    ICE,
                    Stroke::new(1_f32, BRAND),
                    StrokeKind::Inside,
                );
            }
            let inner = cell.shrink2(vec2(13., 5.));
            let title = Rect::from_min_size(inner.min, vec2(inner.width(), inner.height() * 0.43));
            let value = Rect::from_min_max(title.left_bottom(), inner.max);
            chrome::line(ui, title, &metric.label, FontId::proportional(12.5), MUTED);
            chrome::line(
                ui,
                value,
                &metric.value,
                font(if compact { 16. } else { 18. }),
                INK,
            );
            let label = format!("{}  ·  {}", metric.label, metric.value);
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
            crate::accessibility::record(&r, &label);
            if r.on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(format!("{label}\nShow all metrics    Ctrl+M"))
                .clicked()
            {
                self.pane = Pane::Metrics;
                self.jump = Some(i);
            }
        }
    }

    fn list(&mut self, ui: &mut Ui, study: &Study) {
        ui.horizontal(|ui| {
            ui.label(headline(format!("Findings  {}", self.rows.len()), 16.));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().button_padding = vec2(8., 3.);
                ui.spacing_mut().item_spacing.x = 4.;
                ui.add_enabled_ui(!self.rows.is_empty(), |ui| {
                    if crate::accessibility::named(ui.button("Next"), "Next matching finding")
                        .on_hover_text("Next match    F3")
                        .clicked()
                    {
                        self.step(true);
                    }
                    if crate::accessibility::named(ui.button("Prev"), "Previous matching finding")
                        .on_hover_text("Previous match    Shift+F3")
                        .clicked()
                    {
                        self.step(false);
                    }
                });
            });
        });
        let filter = ui.add(
            TextEdit::singleline(&mut self.query)
                .desired_width(f32::INFINITY)
                .hint_text("Find a reason, ID or field    Ctrl+F")
                .char_limit(128),
        );
        crate::accessibility::edit(&filter, "Find a reason, ID or field");
        if std::mem::take(&mut self.search) {
            filter.request_focus();
            filter.scroll_to_me(None);
        }
        if filter.changed() {
            self.refresh(study);
        }
        let mut reset = false;
        ui.horizontal(|ui| {
            let gap = 3.;
            ui.spacing_mut().item_spacing.x = gap;
            let width = (ui.available_width() - 3. * gap) / 4.;
            for (i, option) in [None, Some(STATES[0]), Some(STATES[1]), Some(STATES[2])]
                .into_iter()
                .enumerate()
            {
                let (label, fg, bg) = option.map_or(("All", INK, BORDER), status);
                let n = if i == 0 {
                    study.findings.len()
                } else {
                    self.counts[i - 1]
                };
                let text = format!("{label} {n}");
                let selected = self.filter == option;
                let (rect, response) = ui.allocate_exact_size(vec2(width, 27.), Sense::click());
                let border = if response.hovered() || response.has_focus() || selected {
                    Stroke::new(1_f32, fg)
                } else {
                    Stroke::NONE
                };
                let p = ui.painter();
                p.rect(
                    rect,
                    5,
                    if selected { bg } else { PAPER },
                    border,
                    StrokeKind::Inside,
                );
                p.text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    &text,
                    font(if width < 72. { 11.5 } else { 12.5 }),
                    if selected { fg } else { MUTED },
                );
                response.widget_info(|| {
                    WidgetInfo::selected(WidgetType::Button, true, selected, &text)
                });
                crate::accessibility::choice(&response, &text, selected);
                if response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text("Totals cover the whole study. Filters change only the list.")
                    .clicked()
                {
                    self.filter = option;
                    self.refresh(study);
                }
            }
        });
        if self.rows.is_empty() {
            ui.label(headline("No matching findings", 14.));
            reset = crate::accessibility::named(
                ui.button("Clear search and filters"),
                "Clear search and filters",
            )
            .clicked();
        }
        if reset {
            self.query.clear();
            self.filter = None;
            self.refresh(study);
        }
        let focus = self.focus();
        ui.spacing_mut().item_spacing.y = 3.;
        let mut area = ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt("s5-rows");
        if std::mem::take(&mut self.reveal)
            && let Some(i) = focus.and_then(|row| self.rows.iter().position(|&k| k == row))
        {
            let step = ROW + ui.spacing().item_spacing.y;
            let offset = ((i as f32 + 0.5) * step - ui.available_height() / 2.).max(0.);
            area = area.vertical_scroll_offset(offset);
        }
        crate::accessibility::region(
            area.show_rows(ui, ROW, self.rows.len(), |ui, range| {
                for pos in range {
                    let index = self.rows[pos];
                    let finding = &study.findings[index];
                    let clicked = ui
                        .push_id(index, |ui| finding_row(ui, finding, Some(index) == focus))
                        .inner;
                    if clicked {
                        self.selected = index;
                        self.pane = Pane::Evidence;
                        self.jump = None;
                    }
                }
            }),
            ui,
            "Scale findings",
        );
    }

    fn detail(&mut self, ui: &mut Ui, review: &Review) {
        let study = &review.study;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            ui.spacing_mut().button_padding.x = if ui.available_width() < 440. { 7. } else { 10. };
            for (pane, text) in [
                (Pane::Evidence, "Evidence".to_owned()),
                (Pane::Metrics, format!("Metrics  {}", study.metrics.len())),
                (Pane::Points, format!("Points  {}", study.points.len())),
                (Pane::Record, "Record".to_owned()),
            ] {
                if (pane == Pane::Metrics && study.metrics.is_empty())
                    || (pane == Pane::Points && study.points.is_empty())
                {
                    continue;
                }
                if tab(ui, &text, pane == self.pane).clicked() {
                    self.pane = pane;
                    self.jump = None;
                }
            }
        });
        ui.separator();
        let focused = self.focus();
        let finding = (self.pane == Pane::Evidence).then_some(focused).flatten();
        crate::accessibility::region(
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("s5-inspector", self.pane, finding))
            .show(ui, |ui| {
                ui.set_max_width((ui.available_width() - 7.).max(150.));
                match self.pane {
                    Pane::Evidence => {
                        if let Some(i) = focused {
                            evidence(ui, &study.findings[i], review);
                        } else {
                            ui.label(body("Choose a matching finding or clear the filters to inspect its input fields."));
                        }
                    }
                    Pane::Metrics => {
                        ui.label(small("Values cover the entire synthetic study. Select text to copy it."));
                        for (i, metric) in study.metrics.iter().enumerate() {
                            let row = table_row(ui, i, &metric.label, &metric.value, None);
                            if self.jump == Some(i) {
                                row.scroll_to_me(Some(Align::Center));
                            }
                        }
                    }
                    Pane::Points => {
                        ui.label(small("Bars start at zero. Dark dashes mark targets. A target may be a ceiling or a floor. The study supplies each grade."));
                        for (i, point) in study.points.iter().enumerate() {
                            let value = plot::point_value(study, point);
                            let row = table_row(ui, i, &point.label, &value.text, Some(point.grade));
                            if self.jump == Some(i) {
                                row.scroll_to_me(Some(Align::Center));
                            }
                        }
                    }
                    Pane::Record => {
                        ui.label(caption("REVIEW DIGEST"));
                        copyable(ui, mono(&review.digest));
                        ui.label(caption("INPUT DIGEST"));
                        copyable(ui, mono(review.source.as_deref().unwrap_or("Unavailable")));
                        ui.label(headline("What this proves", 15.));
                        ui.label(body("A grade describes this synthetic calculation only. It grants no permission and establishes no measured workload capacity."));
                        ui.label(body("Verify report compares a local export with this review byte for byte. The comparison cannot establish the input's origin."));
                    }
                }
}), ui, "Scale finding detail");
        self.jump = None;
    }
}

fn panel(ui: &mut Ui, bounds: Rect, salt: &str, contents: impl FnOnce(&mut Ui)) {
    ui.scope_builder(
        UiBuilder::new()
            .id_salt(salt)
            .max_rect(bounds)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            card()
                .inner_margin(Margin::symmetric(12, 10))
                .show(ui, |ui| {
                    ui.set_min_size(ui.available_size_before_wrap());
                    ui.spacing_mut().item_spacing.y = 6.;
                    ui.spacing_mut().scroll = egui::style::ScrollStyle::thin();
                    contents(ui);
                });
        },
    );
}

fn finding_row(ui: &mut Ui, finding: &Finding, selected: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(
        vec2((ui.available_width() - 3.).max(120.), ROW),
        Sense::click(),
    );
    let (name, ink, _) = status(finding.grade);
    let p = ui.painter();
    if selected || response.has_focus() || response.hovered() {
        let border = if response.has_focus() {
            Stroke::new(1.5_f32, BRAND)
        } else {
            Stroke::NONE
        };
        p.rect(
            rect,
            6,
            if selected { ICE } else { PAPER },
            border,
            StrokeKind::Inside,
        );
    } else {
        p.hline(
            rect.shrink(7.).x_range(),
            rect.bottom() + 1.,
            Stroke::new(0.75_f32, BORDER),
        );
    }
    if selected {
        p.vline(
            rect.left() + 2.,
            rect.shrink(8.).y_range(),
            Stroke::new(2.5_f32, BRAND),
        );
    }
    let title = Rect::from_min_size(rect.min + vec2(11., 4.), vec2(rect.width() - 21., 21.));
    chrome::line(ui, title, &finding.title, font(14.), INK);
    p.circle_filled(rect.left_bottom() + vec2(14., -13.), 3.1, ink);
    p.text(
        rect.left_bottom() + vec2(24., -13.),
        Align2::LEFT_CENTER,
        name,
        font(12.),
        ink,
    );
    let n = finding.witnesses.len();
    let references = if n == 1 {
        "1 input field".to_owned()
    } else {
        format!("{n} input fields")
    };
    p.text(
        rect.right_bottom() - vec2(10., 13.),
        Align2::RIGHT_CENTER,
        &references,
        FontId::proportional(12.),
        MUTED,
    );
    let title = format!("{}  ·  {name}  ·  {references}", finding.title);
    response.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, selected, &title));
    crate::accessibility::choice(&response, &title, selected);
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(title)
        .clicked()
}

fn evidence(ui: &mut Ui, finding: &Finding, review: &Review) {
    ui.horizontal_top(|ui| {
        grade_badge(ui, finding.grade);
        copyable(ui, headline(&finding.title, 16.));
    });
    copyable(ui, mono(&finding.id));
    copyable(ui, body(&finding.detail));
    ui.add_space(2.);
    ui.label(caption(format!(
        "REFERENCED INPUTS    {}",
        finding.witnesses.len()
    )));
    for path in &finding.witnesses {
        Frame::new()
            .fill(PAPER)
            .corner_radius(7)
            .inner_margin(Margin::symmetric(11, 8))
            .show(ui, |ui| {
                fill(ui);
                ui.spacing_mut().item_spacing.y = 3.;
                let label = if path.is_empty() {
                    "Whole input"
                } else {
                    path.as_str()
                };
                copyable(ui, mono(label).color(BRAND));
                if let Some(anchor) = review.anchors.iter().find(|a| &a.pointer == path) {
                    if anchor.truncated {
                        ui.label(
                            small("Excerpt only. SHA-256 covers the complete JSON value.")
                                .color(AMBER),
                        );
                    }
                    copyable(ui, mono(&anchor.preview).color(INK).size(13.));
                    let digest = CollapsingHeader::new(small("Field SHA-256"))
                        .id_salt(("s5-field", &finding.id, path))
                        .show(ui, |ui| copyable(ui, mono(&anchor.sha256)));
                    crate::accessibility::edit(
                        &digest.header_response,
                        &format!("Field SHA-256 for {label}"),
                    );
                } else {
                    ui.label(body("No matching field preview was supplied.").color(AMBER));
                }
            });
    }
}

fn table_row(
    ui: &mut Ui,
    index: usize,
    label: &str,
    value: &str,
    grade: Option<Grade>,
) -> Response {
    Frame::new()
        .fill(if index.is_multiple_of(2) {
            PAPER
        } else {
            WHITE
        })
        .corner_radius(6)
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            fill(ui);
            ui.spacing_mut().item_spacing.y = 2.;
            ui.horizontal_top(|ui| {
                if let Some(grade) = grade {
                    grade_badge(ui, grade);
                }
                copyable(ui, small(label));
            });
            copyable(ui, headline(value, 14.));
        })
        .response
}

#[cfg(test)]
mod tests {
    use super::super::tests::visible;
    use super::*;

    #[test]
    fn selected_value_table_hover_accessibility_and_dash_agree_on_zero() {
        for (kind, slug) in [("interactive", "last-history"), ("ingest", "uniform")] {
            let review = twin_scale::review(&twin_scale::example(kind, slug).unwrap()).unwrap();
            let study = &review.study;
            let mut inspector = Inspector::new(study);
            inspector.pane = Pane::Points;
            let ceiling = kind == "interactive";
            if ceiling {
                inspector.point = study
                    .points
                    .iter()
                    .position(|p| p.label == "75–80 min · History misses")
                    .unwrap();
            }
            let point = &study.points[inspector.point];
            assert_eq!(point.limit, 0);
            let expected = if ceiling {
                assert_eq!((point.value, point.grade), (1, Grade::Block));
                "1   ·   Ceiling 0".to_owned()
            } else {
                format!("{}   ·   No target", point.value)
            };
            let name = format!("{}   ·   {}\n{expected}", point.label, point.grade.label());
            let ctx = Context::default();
            configure(&ctx);
            ctx.enable_accesskit();
            let bounds = Rect::from_min_size(Pos2::ZERO, vec2(790., 1800.));
            let chart = Rect::from_min_size(pos2(20., 20.), vec2(450., 180.));
            let table = Rect::from_min_max(pos2(0., chart.bottom()), bounds.max);
            let mut render = |time, events| {
                ctx.run(
                    RawInput {
                        screen_rect: Some(bounds),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().show(ctx, |ui| {
                            ui.allocate_rect(chart, Sense::hover());
                            plot::summary(ui, chart, study, &mut inspector.point);
                            inspector.detail(ui, &review);
                        });
                    },
                )
            };
            let output = render(0., vec![]);
            assert!(
                visible(&output, &expected, chart).is_some(),
                "selected {kind}"
            );
            assert!(visible(&output, &expected, table).is_some(), "table {kind}");
            let tree = output.platform_output.accesskit_update.as_ref().unwrap();
            let cell = tree
                .nodes
                .iter()
                .find_map(|(_, node)| {
                    if node.label() == Some(name.as_str()) {
                        node.bounds()
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| panic!("missing accessible bar {name}"));
            let hover = pos2(
                (cell.x0 + cell.x1) as f32 * 0.5,
                (cell.y0 + cell.y1) as f32 * 0.5,
            );
            // The bar's click area extends four points below the zero baseline.
            let baseline = cell.y1 as f32 - 4.;
            let dash = output.shapes.iter().any(|shape| {
                matches!(&shape.shape, Shape::LineSegment {points, stroke}
                    if stroke.color == INK && points[0].x < hover.x && hover.x < points[1].x
                    && points.iter().all(|p| (p.y - baseline).abs() < 0.1))
            });
            assert_eq!(dash, ceiling, "{kind}");
            let _ = render(0.1, vec![Event::PointerMoved(hover)]);
            let _ = render(1., vec![]);
            let _ = render(1.2, vec![]);
            let output = render(1.4, vec![]);
            assert!(visible(&output, &name, bounds).is_some(), "hover {kind}");
        }
    }

    #[test]
    fn only_truncated_field_previews_mark_the_excerpt_and_full_value_hash() {
        let input = twin_scale::example("procedure", "restored-b").unwrap();
        let review = twin_scale::review(&input).unwrap();
        let doc: serde_json::Value = serde_json::from_slice(&input).unwrap();
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(650., 690.));
        for clipped in [true, false] {
            let anchor = review
                .anchors
                .iter()
                .find(|a| a.truncated == clipped)
                .unwrap();
            let value = doc["input"].pointer(&anchor.pointer).unwrap();
            assert_eq!(
                anchor.sha256,
                twin_scale::digest(&serde_json::to_vec(value).unwrap())
            );
            let mut finding = review
                .study
                .findings
                .iter()
                .find(|f| f.witnesses.contains(&anchor.pointer))
                .unwrap()
                .clone();
            finding.witnesses = vec![anchor.pointer.clone()];
            let ctx = Context::default();
            configure(&ctx);
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| evidence(ui, &finding, &review));
                },
            );
            let mark = "Excerpt only. SHA-256 covers the complete JSON value.";
            assert_eq!(visible(&output, mark, bounds).is_some(), clipped);
            assert!(visible(&output, &anchor.preview, bounds).is_some());
            assert!(visible(&output, "Field SHA-256", bounds).is_some());
        }
    }
}
