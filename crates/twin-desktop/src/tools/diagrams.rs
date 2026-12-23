//! Read-only views of the evaluated reports. The parent owns file and case state.
use crate::paint::*;
use eframe::egui::{Button, Color32, Frame, Label, Margin, Ui};
use twin_compare::Verdict;

mod clock;
mod path;
mod slots;

pub(super) fn schedule(ui: &mut Ui, r: &twin_compare::schedule::Report) {
    slots::show(ui, r);
}

pub(super) fn forwarding(ui: &mut Ui, r: &twin_compare::forwarding::Report) {
    path::show(ui, r);
}

pub(super) fn civil(
    ui: &mut Ui,
    r: &twin_compare::civil::Report,
    p: &twin_runtime::windows_time::Projection,
) {
    clock::show(ui, r, p);
}

fn panel(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    let inset = if ui.available_width() < 450. { 10 } else { 15 };
    card().inner_margin(Margin::same(inset)).show(ui, |ui| {
        fill(ui);
        ui.spacing_mut().item_spacing.y = 5.;
        contents(ui);
    });
}

// Switch whole rows to a vertical reading order before values get squeezed.
fn row(ui: &mut Ui, cells: usize, min_width: f32, mut cell: impl FnMut(&mut Ui, usize)) {
    let gap = ui.spacing().item_spacing.x;
    if ui.available_width() >= (min_width + gap) * cells as f32 - gap {
        ui.columns(cells, |columns| {
            for (i, column) in columns.iter_mut().enumerate() {
                cell(column, i);
            }
        });
    } else {
        for i in 0..cells {
            cell(ui, i);
        }
    }
}

fn verdict(ui: &mut Ui, value: Verdict) {
    let (fg, bg) = match value {
        Verdict::Clear => (BRAND, ICE),
        Verdict::Hold => (AMBER, WARM),
        Verdict::Block => (RED, Color32::from_rgb(255, 234, 232)),
    };
    badge(ui, value.label(), fg, bg);
}

fn text(ui: &mut Ui, value: impl Into<String>) {
    ui.add(Label::new(body(value)).wrap().selectable(true));
}

fn record(ui: &mut Ui, value: impl Into<String>) {
    ui.add(
        Label::new(mono(value).size(13.).color(INK))
            .wrap()
            .selectable(true),
    );
}

fn section(ui: &mut Ui, name: &str) {
    ui.add_space(6.);
    ui.label(caption(name));
}
