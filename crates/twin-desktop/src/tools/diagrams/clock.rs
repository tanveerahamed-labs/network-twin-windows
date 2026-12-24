use super::*;
use eframe::egui::{Align2, Sense, Stroke, pos2, vec2};
use std::collections::BTreeMap;
use twin_compare::civil::{Decision, Instant, Report, Validity};
use twin_runtime::windows_time::{LocalInstant, Projection};

// A local date and offset can only describe the UTC instant they came from.
// Preserve query order, including duplicate and out-of-order samples.
fn aligned(r: &Report, p: &Projection) -> bool {
    r.from.unix_ms == p.from.unix_ms
        && r.until.unix_ms == p.until.unix_ms
        && r.decisions.len() == p.at.len()
        && r.decisions
            .iter()
            .zip(&p.at)
            .all(|(d, t)| d.at.unix_ms == t.unix_ms)
}

fn endpoint(ui: &mut Ui, inclusive: bool, at: &Instant, local: Option<&LocalInstant>) {
    let (name, tone) = if inclusive {
        ("Start included", BRAND)
    } else {
        ("End excluded", AMBER)
    };
    ui.label(headline(name, 15.).color(tone));
    record(ui, &at.utc);
    if let Some(t) = local {
        record(ui, &t.local);
    }
}

// Plot ordinal positions so adjacent milliseconds stay visually distinct even
// with a distant outlier. Retain all query numbers at a duplicated instant.
fn ruler(ui: &mut Ui, r: &Report) {
    let mut instants = BTreeMap::<i64, Vec<String>>::new();
    instants.entry(r.from.unix_ms).or_default();
    instants.entry(r.until.unix_ms).or_default();
    for (i, d) in r.decisions.iter().enumerate() {
        instants
            .entry(d.at.unix_ms)
            .or_default()
            .push((i + 1).to_string());
    }
    let width = ui.available_width();
    if instants.len() < 2 {
        return;
    }
    let step = (width - 58.) / (instants.len() - 1) as f32;
    // Prefer the complete count band and table to overlapping annotations.
    if step < 38. {
        return;
    }
    ui.label(small("Checks in UTC order  ·  Equal spacing per distinct instant  ·  Numbers refer to the rows below"));
    let (rect, _) = ui.allocate_exact_size(vec2(width, 42.), Sense::hover());
    let p = ui.painter_at(rect);
    let y = rect.top() + 11.;
    let x = |i: usize| rect.left() + 29. + step * i as f32;
    p.hline(rect.x_range(), y, Stroke::new(2_f32, BORDER));
    let start = x(instants.range(..r.from.unix_ms).count());
    let end = x(instants.range(..r.until.unix_ms).count());
    p.hline(start..=end, y, Stroke::new(4_f32, BRAND));
    for (i, (ms, queries)) in instants.iter().enumerate() {
        let point = pos2(x(i), y);
        let tone = if (r.from.unix_ms..r.until.unix_ms).contains(ms) {
            BRAND
        } else {
            AMBER
        };
        if *ms == r.until.unix_ms {
            p.circle_filled(point, 7., WHITE);
            p.circle_stroke(point, 6., Stroke::new(2_f32, AMBER));
        } else {
            let radius = if *ms == r.from.unix_ms { 7. } else { 4. };
            p.circle_filled(point, radius, tone);
        }
        if !queries.is_empty() {
            let mut label = queries.join(", ");
            if p.layout_no_wrap(label.clone(), font(13.), tone).size().x > (step - 4.).min(56.) {
                label = format!("×{}", queries.len());
            }
            p.text(
                pos2(x(i), rect.bottom()),
                Align2::CENTER_BOTTOM,
                label,
                font(13.),
                tone,
            );
        }
    }
}

fn band(ui: &mut Ui, r: &Report) {
    let mut counts = [0usize; 4];
    for d in &r.decisions {
        let index = match d.reason {
            Validity::BeforeStart => 0,
            Validity::WithinInterval if d.at.unix_ms == r.from.unix_ms => 1,
            Validity::WithinInterval => 2,
            Validity::AtOrAfterEnd => 3,
        };
        counts[index] += 1;
    }
    let columns = if ui.available_width() >= 490. {
        4
    } else if ui.available_width() >= 245. {
        2
    } else {
        1
    };
    let labels = ["Before start", "At start", "Between", "End or later"];
    for first in (0..4).step_by(columns) {
        ui.columns(columns, |cols| {
            for (index, col) in cols.iter_mut().enumerate() {
                let i = first + index;
                let (tone, bg, state) = if i == 1 || i == 2 {
                    (BRAND, ICE, "valid")
                } else {
                    (AMBER, WARM, "outside")
                };
                Frame::new()
                    .fill(bg)
                    .corner_radius(6)
                    .inner_margin(Margin::symmetric(9, 7))
                    .show(col, |ui| {
                        fill(ui);
                        ui.spacing_mut().item_spacing.y = 1.;
                        ui.label(headline(labels[i], 14.).color(tone));
                        ui.label(body(format!("{} {state}", counts[i])).color(tone));
                    });
            }
        });
    }
}

fn reason(r: &Report, d: &Decision) -> &'static str {
    match d.reason {
        Validity::BeforeStart => "Before start",
        Validity::WithinInterval if d.at.unix_ms == r.from.unix_ms => "At start",
        Validity::WithinInterval => "Inside interval",
        Validity::AtOrAfterEnd if d.at.unix_ms == r.until.unix_ms => "At end",
        Validity::AtOrAfterEnd => "After end",
    }
}

pub(super) fn show(ui: &mut Ui, r: &Report, p: &Projection) {
    let projection = aligned(r, p).then_some(p);
    let duration = r.until.unix_ms - r.from.unix_ms;
    panel(ui, |ui| {
        ui.label(headline(format!("{}  ·  {duration} ms", r.evidence), 18.));
        if let Some(p) = projection {
            text(
                ui,
                format!(
                    "UTC determines validity. {}  ·  {}",
                    if cfg!(target_os = "linux") {
                        "Portable UTC"
                    } else {
                        "Windows display zone"
                    },
                    p.zone_id
                ),
            );
        } else {
            ui.label(
                headline(
                    if cfg!(target_os = "linux") {
                        "Portable display mismatch. Showing the original UTC instants only."
                    } else {
                        "Windows timestamps do not match this report. Showing UTC only."
                    },
                    14.,
                )
                .color(RED),
            );
        }
        ui.separator();
        row(ui, 2, 248., |ui, i| {
            if i == 0 {
                endpoint(ui, true, &r.from, projection.map(|p| &p.from));
            } else {
                endpoint(ui, false, &r.until, projection.map(|p| &p.until));
            }
        });
        if let Some(p) = projection
            && p.from.offset_minutes != p.until.offset_minutes
        {
            // Windows formats both local stamps as YYYY-MM-DDTHH:MM:SS.sss±HH:MM.
            let same_clock = p
                .from
                .local
                .get(..23)
                .is_some_and(|t| p.until.local.starts_with(t));
            let explanation = if same_clock {
                "The local clock repeats. These endpoints show the same wall time with different offsets."
            } else {
                "The two endpoints have different UTC offsets. Elapsed time follows UTC."
            };
            ui.label(headline(explanation, 14.).color(BRAND));
        }
    });

    panel(ui, |ui| {
        let valid = r.decisions.iter().filter(|d| d.valid).count();
        ui.label(headline(
            format!("{valid} of {} checks valid", r.decisions.len()),
            17.,
        ));
        band(ui, r);
        ruler(ui, r);
        ui.label(small("Checks retain input order and duplicates."));
        for (i, d) in r.decisions.iter().enumerate() {
            ui.separator();
            row(ui, 3, 240., |ui, col| match col {
                0 => {
                    let (label, tone) = if d.valid {
                        ("Valid", BRAND)
                    } else {
                        ("Outside", AMBER)
                    };
                    ui.label(
                        headline(format!("{}  ·  {label}  ·  {}", i + 1, reason(r, d)), 14.)
                            .color(tone),
                    );
                    ui.label(small(format!(
                        "{:+} ms from start",
                        d.at.unix_ms - r.from.unix_ms
                    )));
                }
                1 => {
                    ui.label(caption("UTC"));
                    record(ui, &d.at.utc);
                }
                _ => {
                    if let Some(p) = projection {
                        ui.label(caption("WINDOWS LOCAL"));
                        record(ui, &p.at[i].local);
                    } else {
                        ui.label(caption("UNIX MILLISECONDS"));
                        record(ui, d.at.unix_ms.to_string());
                    }
                }
            });
        }
    });
}
