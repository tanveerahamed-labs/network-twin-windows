use super::*;
use eframe::egui::{Align2, DragValue, Rect, Sense, Stroke, pos2, vec2};
use twin_compare::schedule::{Action, Attempt, Blocked, Decision, Outcome, Report, Transition};

fn name(a: &Attempt) -> String {
    format!("{} #{}", a.task, a.attempt)
}

fn names(items: &[String]) -> String {
    if items.is_empty() {
        "None".into()
    } else {
        items.join(", ")
    }
}

fn outcome(value: Outcome) -> (&'static str, Color32) {
    match value {
        Outcome::Success => ("Success", BRAND),
        Outcome::Failure => ("Failure", RED),
    }
}

fn blocked(ui: &mut Ui, b: &Blocked) {
    let mut reasons = Vec::new();
    if b.awaiting_approval {
        reasons.push("approval".to_owned());
    }
    if let Some(a) = &b.awaiting_failure_of {
        reasons.push(format!("failure of {}", name(a)));
    }
    if !b.awaiting_success_of.is_empty() {
        reasons.push(format!("success of {}", b.awaiting_success_of.join(", ")));
    }
    text(
        ui,
        format!("{} needs {}.", name(&b.target), reasons.join(" and ")),
    );
}

// Start on a receipt replay or a wait when one exists. The selected decision
// only moves the cursor through the completed run; it never schedules work.
fn initial(r: &Report) -> usize {
    r.decisions
        .iter()
        .position(|d| r.duplicates.iter().any(|dup| dup.at_ms == d.at_ms))
        .or_else(|| {
            r.decisions
                .iter()
                .position(|d| !d.waiting.is_empty() || !d.blocked.is_empty())
        })
        .or_else(|| {
            r.decisions.iter().position(|d| {
                !d.started.is_empty() && r.completed.iter().any(|c| c.finished_ms == d.at_ms)
            })
        })
        .unwrap_or(0)
}

fn cursor(ui: &mut Ui, r: &Report, first: u64) -> usize {
    let len = r.decisions.len();
    let id = ui.make_persistent_id((
        "dispatch-clock",
        r.capacity,
        r.decisions.iter().map(|d| d.at_ms).collect::<Vec<_>>(),
        r.completed.iter().map(|c| &c.digest).collect::<Vec<_>>(),
        r.duplicates
            .iter()
            .map(|d| (&d.receipt, d.at_ms))
            .collect::<Vec<_>>(),
    ));
    let mut tick = ui
        .data(|data| data.get_temp::<usize>(id))
        .unwrap_or_else(|| initial(r) + 1)
        .clamp(1, len);
    ui.horizontal_wrapped(|ui| {
        ui.label(headline("Selected tick", 17.));
        if ui
            .add_enabled(tick > 1, Button::new("Previous tick"))
            .clicked()
        {
            tick -= 1;
        }
        crate::accessibility::named(
            ui.add(
                DragValue::new(&mut tick)
                    .range(1..=len)
                    .prefix("Tick ")
                    .suffix(format!(" of {len}")),
            ),
            "Schedule tick",
        );
        if ui
            .add_enabled(tick < len, Button::new("Next tick"))
            .clicked()
        {
            tick += 1;
        }
        let ms = r.decisions[tick - 1].at_ms;
        ui.label(
            headline(
                format!(
                    "{:02}:{:02}:{:02}.{:03} UTC  ·  {ms} Unix ms  ·  +{} ms from first tick",
                    ms / 3_600_000 % 24,
                    ms / 60_000 % 60,
                    ms / 1_000 % 60,
                    ms % 1_000,
                    ms - first
                ),
                15.,
            )
            .color(BRAND),
        );
    });
    ui.data_mut(|data| data.insert_temp(id, tick));
    tick - 1
}

// Subtract integer timestamps before mapping elapsed time to screen space.
// Values separated by less than a pixel remain distinct in the tick controls.
fn chart(ui: &mut Ui, r: &Report, from: u64, until: u64, at: u64) {
    let width = ui.available_width();
    if width < 190. || until <= from {
        ui.label(small("A slot is free at the exact finish time."));
        return;
    }
    let size = vec2(width, 34. * r.capacity as f32 + 30.);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter_at(rect);
    let left = rect.left() + 61.;
    let right = rect.right() - 6.;
    let span = until - from;
    let x = |ms: u64| left + (right - left) * ((ms - from) as f64 / span as f64) as f32;
    let top = rect.top() + 6.;
    for slot in 0..r.capacity {
        let y = top + 34. * slot as f32;
        let lane = Rect::from_min_max(pos2(left, y), pos2(right, y + 26.));
        p.text(
            pos2(rect.left(), lane.center().y),
            Align2::LEFT_CENTER,
            format!("Slot {slot}"),
            font(13.),
            INK,
        );
        p.rect_filled(lane, 4, PAPER);
        for job in r.completed.iter().filter(|c| c.slot == slot) {
            let start = x(job.started_ms);
            let end = x(job.finished_ms);
            let color = outcome(job.outcome).1;
            if end - start < 2. {
                p.vline(start, lane.y_range(), Stroke::new(1.5_f32, color));
                continue;
            }
            let bar = Rect::from_min_max(pos2(start, y), pos2(end - 1., y + 26.));
            p.rect_filled(bar, 3, color);
            let label = p.layout_no_wrap(name(&job.target), font(13.), WHITE);
            if label.size().x + 9. <= bar.width() {
                p.galley(bar.center() - label.size() * 0.5, label, WHITE);
            }
        }
        // Put cursor marks in the gutters so they cannot cover task names.
        for point in [y - 2., y + 28.] {
            p.circle_filled(pos2(x(at), point), 2.5, NAVY);
        }
    }
    let base = rect.bottom() - 1.;
    if right - left > 210. {
        p.text(
            pos2(left, base),
            Align2::LEFT_BOTTOM,
            "0 ms",
            font(12.),
            MUTED,
        );
    }
    p.text(
        pos2(right, base),
        Align2::RIGHT_BOTTOM,
        format!("+{span} ms"),
        font(12.),
        MUTED,
    );
    ui.horizontal_wrapped(|ui| {
        badge(ui, "Success", WHITE, BRAND);
        badge(ui, "Failure", WHITE, RED);
        ui.label(small("Bars show final scripted outcomes. Dots mark the selected tick. A slot is free at the exact finish time."));
    });
}

// Retirements at this exact millisecond count. Receipt replays never do.
// Show later starts separately from both current owners and blocked jobs.
fn snapshot(ui: &mut Ui, r: &Report, d: &Decision) {
    let done: Vec<_> = r
        .completed
        .iter()
        .filter(|c| c.finished_ms <= d.at_ms)
        .map(|c| format!("{} ({})", name(&c.target), outcome(c.outcome).0))
        .collect();
    let later: Vec<_> = r
        .trace
        .iter()
        .filter(|t| t.action == Action::Start && t.at_ms > d.at_ms)
        .map(|t| name(&t.target))
        .collect();
    let owners: Vec<_> = d
        .occupants
        .iter()
        .map(|o| format!("Slot {}  ·  {}", o.slot, name(&o.target)))
        .collect();
    row(ui, 3, 188., |ui, i| {
        let (title, items) = match i {
            0 => (
                format!("Completed through this tick  ·  {}", done.len()),
                &done,
            ),
            1 => (
                format!(
                    "Running after dispatch  ·  {} / {} slots",
                    owners.len(),
                    r.capacity
                ),
                &owners,
            ),
            _ => (
                format!("Later starts in the full run  ·  {}", later.len()),
                &later,
            ),
        };
        ui.label(headline(title, 13.).color(BRAND));
        text(ui, names(items));
    });
}

fn dispatch(ui: &mut Ui, r: &Report, d: &Decision) {
    snapshot(ui, r, d);
    ui.separator();
    for dup in r.duplicates.iter().filter(|a| a.at_ms == d.at_ms) {
        ui.label(
            headline(
                format!(
                    "Duplicate receipt {}  ·  {}  ·  {}  ·  This replay neither granted nor released a slot.",
                    dup.receipt,
                    name(&dup.target),
                    outcome(dup.outcome).0
                ),
                14.,
            )
            .color(AMBER),
        );
    }
    row(ui, 3, 155., |ui, i| {
        let (title, attempts) = match i {
            0 => ("Eligible before dispatch", &d.eligible),
            1 => ("Granted a slot", &d.started),
            _ => ("Waiting for capacity", &d.waiting),
        };
        ui.label(small(title));
        text(ui, names(&attempts.iter().map(name).collect::<Vec<_>>()));
    });
    for attempt in &d.waiting {
        if let Some(c) = r.completed.iter().find(|c| &c.target == attempt) {
            text(
                ui,
                format!(
                    "{} waited another {} ms for slot {}. Its grant came at {} ms.",
                    name(attempt),
                    c.started_ms - d.at_ms,
                    c.slot,
                    c.started_ms
                ),
            );
        }
    }
    if !d.blocked.is_empty() {
        ui.label(headline("Blocked before dispatch", 14.).color(AMBER));
        for job in &d.blocked {
            blocked(ui, job);
        }
    }
    for t in r.trace.iter().filter(|t| t.at_ms == d.at_ms) {
        text(ui, event(t));
    }
}

fn event(t: &Transition) -> String {
    let action = match t.action {
        Action::Start => "Start",
        Action::Release => "Release",
    };
    format!(
        "{} ms  ·  {action} {}  ·  Slot {}  ·  {} occupied",
        t.at_ms,
        name(&t.target),
        t.slot,
        t.occupied
    )
}

fn logs(ui: &mut Ui, r: &Report) {
    if r.trace.is_empty() && r.runner.is_empty() {
        text(ui, "The allocator and worker recorded no slot transitions.");
        return;
    }
    if r.trace == r.runner {
        text(
            ui,
            format!(
                "Allocator and worker logs agree on all {} transitions.",
                r.trace.len()
            ),
        );
    } else {
        ui.label(headline("Allocator and worker logs disagree.", 15.).color(RED));
    }
    ui.collapsing("Compare allocator and worker logs", |ui| {
        row(ui, 2, 320., |ui, col| {
            let (title, entries) = if col == 0 {
                ("ALLOCATOR", &r.trace)
            } else {
                ("WORKER", &r.runner)
            };
            ui.label(caption(title));
            for t in entries {
                record(ui, event(t));
            }
        });
    });
}

pub(super) fn show(ui: &mut Ui, r: &Report) {
    let (Some(first), Some(last)) = (r.decisions.first(), r.decisions.last()) else {
        text(ui, "No clock decisions recorded.");
        return;
    };
    let mut selected = first.at_ms;
    panel(ui, |ui| {
        let d = &r.decisions[cursor(ui, r, first.at_ms)];
        selected = d.at_ms;
        dispatch(ui, r, d);
    });
    panel(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(headline("Full run", 17.));
            verdict(ui, r.decision);
            ui.label(body(format!(
                "Peak use  {} of {} slots   ·   Completed attempts  {}   ·   Still blocked  {}   ·   Duplicate receipts  {}",
                r.peak, r.capacity, r.completed.len(), last.blocked.len(), r.duplicates.len()
            )));
        });
        chart(ui, r, first.at_ms, last.at_ms, selected);
    });
    section(ui, "FULL RUN  /  LOCAL WORKER RESULTS");
    panel(ui, |ui| {
        logs(ui, r);
        if r.completed.is_empty() {
            text(ui, "No work completed.");
        } else {
            ui.label(small(
                "Outcomes and durations are supplied. The worker computes each digest locally.",
            ));
        }
        for c in &r.completed {
            ui.separator();
            let (result, color) = outcome(c.outcome);
            ui.label(
                headline(
                    format!("{}  ·  Slot {}  ·  {result}", name(&c.target), c.slot),
                    16.,
                )
                .color(color),
            );
            text(
                ui,
                format!(
                    "Requested at {} ms  ·  Waited {} ms  ·  Ran for {} ms",
                    c.requested_ms,
                    c.started_ms - c.requested_ms,
                    c.finished_ms - c.started_ms
                ),
            );
            record(
                ui,
                format!(
                    "[{}, {}) UTC ms  ·  {}",
                    c.started_ms, c.finished_ms, c.receipt
                ),
            );
            record(ui, format!("SHA-256  {}", c.digest));
        }
    });
    if !r.duplicates.is_empty() {
        section(ui, "FULL RUN  /  DUPLICATE RECEIPTS");
        panel(ui, |ui| {
            for dup in &r.duplicates {
                record(
                    ui,
                    format!(
                        "{} ms  ·  {}  ·  {}  ·  {}",
                        dup.at_ms,
                        dup.receipt,
                        name(&dup.target),
                        outcome(dup.outcome).0
                    ),
                );
            }
        });
    }
    if !last.blocked.is_empty() {
        section(ui, "STILL BLOCKED AT THE FINAL TICK");
        panel(ui, |ui| {
            for b in &last.blocked {
                blocked(ui, b);
            }
        });
    }
}
