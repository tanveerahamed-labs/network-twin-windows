//! Point lengths are a picture only. All counts, limits and grades come
//! from the review. The values pane always retains the exact integers.
use super::*;
use twin_scale::{Point, Study};

fn ordinate(value: u64, peak: u64, bounds: Rect) -> f32 {
    bounds.bottom() - (value as f64 / peak.max(1) as f64) as f32 * bounds.height()
}

fn dotted_label(ui: &Ui, at: Pos2, grade: Grade) {
    let (name, ink, _) = status(grade);
    let p = ui.painter();
    p.circle_filled(at + vec2(4., 0.), 3.3, ink);
    p.text(
        at + vec2(13., 0.),
        Align2::LEFT_CENTER,
        name,
        font(12.5),
        ink,
    );
}

pub(super) struct PointValue {
    pub(super) text: String,
    target: Option<u64>,
}

// Only ingest's covered-byte observations use zero for a missing target.
// A zero miss budget is binding. Never infer a grade from the target.
pub(super) fn point_value(study: &Study, point: &Point) -> PointValue {
    let kind = match study.kind.as_str() {
        "ingest" if point.limit == 0 => None,
        "interactive" | "capacity" | "successor" | "transfer" => Some("Ceiling"),
        "bulk" => Some("Floor"),
        _ => Some("Target"),
    };
    let text = match kind {
        Some(label) => format!("{}   ·   {label} {}", point.value, point.limit),
        None => format!("{}   ·   No target", point.value),
    };
    PointValue {
        text,
        target: kind.map(|_| point.limit),
    }
}

fn paint_bars(ui: &mut Ui, bounds: Rect, study: &Study, selected: &mut usize) {
    let peak = study
        .points
        .iter()
        .map(|v| v.value.max(v.limit))
        .max()
        .unwrap_or(0);
    let n = study.points.len();
    let p = ui.painter();
    for t in [0., 0.5, 1.] {
        let y = bounds.top() + bounds.height() * t;
        p.hline(bounds.x_range(), y, Stroke::new(1_f32, BORDER));
    }
    let pitch = bounds.width() / n as f32;
    let width = (pitch * 0.65).clamp(3., 40.);
    for (i, point) in study.points.iter().enumerate() {
        let center = bounds.left() + pitch * (i as f32 + 0.5);
        let cell = Rect::from_center_size(
            pos2(center, bounds.center().y),
            vec2(pitch, bounds.height() + 8.),
        );
        let id = ui.make_persistent_id(("s5-bar", i));
        let response = ui.interact(cell, id, Sense::click());
        let (_, ink, _) = status(point.grade);
        let active = i == *selected;
        let fill = if active || response.hovered() || response.has_focus() {
            ink
        } else {
            ink.gamma_multiply(0.70)
        };
        let top = ordinate(point.value, peak, bounds);
        let left = center - width / 2.;
        let right = center + width / 2.;
        if point.value == 0 {
            p.circle_stroke(pos2(center, top), 2.4, Stroke::new(1.5_f32, fill));
        } else {
            let bar = Rect::from_min_max(pos2(left, top), pos2(right, bounds.bottom()));
            p.rect_filled(bar, 2, fill);
        }
        let value = point_value(study, point);
        if let Some(target) = value.target {
            let goal = ordinate(target, peak, bounds);
            p.hline(left..=right, goal, Stroke::new(3_f32, WHITE));
            p.hline(left..=right, goal, Stroke::new(1.4_f32, INK));
        }
        if active {
            let y = bounds.bottom() + 5.;
            p.hline(left..=right, y, Stroke::new(2.3_f32, INK));
        }
        if response.has_focus() || response.hovered() {
            p.rect_stroke(cell, 3, Stroke::new(1.35_f32, BRAND), StrokeKind::Inside);
        }
        let label = format!(
            "{}   ·   {}\n{}",
            point.label,
            status(point.grade).0,
            value.text
        );
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::Button, ui.is_enabled(), active, &label)
        });
        crate::accessibility::choice(&response, &label, active);
        if response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(label)
            .clicked()
        {
            *selected = i;
        }
    }
}

fn mix(ui: &Ui, rect: Rect, study: &Study) {
    let p = ui.painter();
    p.text(
        rect.left_top(),
        Align2::LEFT_TOP,
        "Findings by grade",
        font(14.),
        INK,
    );
    let max = study.findings.len().max(1) as f32;
    let pitch = ((rect.height() - 21.) / 3.).min(35.);
    for (i, grade) in STATES.iter().copied().enumerate() {
        let count = study.findings.iter().filter(|f| f.grade == grade).count();
        let y = rect.top() + 21. + pitch * (i as f32 + 0.5);
        dotted_label(ui, pos2(rect.left(), y), grade);
        let track = Rect::from_min_max(
            pos2(rect.left() + 64., y - 4.),
            pos2(rect.right() - 35., y + 4.),
        );
        p.rect_filled(track, 4, BORDER);
        if count > 0 {
            let mut value = track;
            value.max.x = value.left() + track.width() * (count as f32 / max);
            p.rect_filled(value, 4, status(grade).1);
        }
        p.text(
            pos2(rect.right(), y),
            Align2::RIGHT_CENTER,
            count,
            font(13.),
            INK,
        );
    }
}

pub(super) fn summary(ui: &mut Ui, area: Rect, study: &Study, selected: &mut usize) -> bool {
    ui.painter().rect_filled(area, 9, PAPER);
    let rect = area.shrink2(vec2(12., 8.));
    let count = study.points.len();
    if count == 0 {
        mix(ui, rect, study);
        return false;
    }
    *selected = (*selected).min(count - 1);
    let bar = Rect::from_min_max(rect.min + vec2(0., 28.), rect.max - vec2(0., 49.));
    paint_bars(ui, bar, study, selected);
    let p = ui.painter();
    let label = format!("Model points    {} / {count}", *selected + 1);
    p.text(rect.left_top(), Align2::LEFT_TOP, label, font(13.), MUTED);
    let link = Rect::from_min_max(
        rect.right_top() - vec2(74., 1.),
        rect.right_top() + vec2(0., 20.),
    );
    let response = ui.interact(
        link,
        ui.make_persistent_id("s5-chart-values"),
        Sense::click(),
    );
    if response.hovered() || response.has_focus() {
        p.rect_stroke(link, 4, Stroke::new(1_f32, BRAND), StrokeKind::Inside);
    }
    p.text(
        link.center(),
        Align2::CENTER_CENTER,
        "All values",
        font(12.5),
        BRAND,
    );
    let point = &study.points[*selected];
    let value = point_value(study, point);
    let bottom = rect.bottom();
    chrome::line(
        ui,
        Rect::from_min_max(
            pos2(rect.left(), bottom - 40.),
            pos2(rect.right(), bottom - 18.),
        ),
        &point.label,
        font(13.5),
        INK,
    );
    dotted_label(ui, pos2(rect.left(), bottom - 8.), point.grade);
    chrome::line(
        ui,
        Rect::from_min_max(pos2(rect.left() + 56., bottom - 17.), rect.max),
        &value.text,
        FontId::proportional(12.5),
        INK,
    );
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "All values"));
    crate::accessibility::record(&response, "All values");
    response
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Inspect every point. Dark dashes mark targets, including zero.")
        .clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plot_fits_zero_and_full_unsigned_range() {
        let r = Rect::from_min_max(pos2(1., 10.), pos2(301., 210.));
        assert_eq!(ordinate(0, 0, r), r.bottom());
        assert_eq!(ordinate(u64::MAX, u64::MAX, r), r.top());
        assert_eq!(ordinate(50, 100, r), r.center().y);
    }

    #[test]
    fn target_direction_is_independent_of_grade() {
        for (kind, limit, expected) in [
            ("interactive", 0, "0   ·   Ceiling 0"),
            ("team", 0, "0   ·   Target 0"),
            ("bulk", 67, "0   ·   Floor 67"),
            ("capacity", 900_000, "0   ·   Ceiling 900000"),
        ] {
            let mut study = Study::new(kind, "", "", "");
            study.point("Count", 0, limit, Grade::Clear);
            let display = point_value(&study, &study.points[0]);
            assert_eq!(display.text, expected);
            assert_eq!(display.target, Some(limit));
        }
    }
}
