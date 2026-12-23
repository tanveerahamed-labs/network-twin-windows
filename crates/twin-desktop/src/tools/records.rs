//! Read-only report projections. Inventory edits carry the complete key back
//! to the owner, which evaluates the selection against the current input.
use crate::paint::*;
use eframe::egui::{Frame, Label, Margin, RichText, Ui};
use twin_compare::{Verdict, asset_book as book, change::coverage as sites, rollout as board};
use twin_runtime::recipient_trust as recipient;

mod inventory;
mod reviews;
mod worksheet;

pub(super) enum Edit {
    All,
    None,
    Toggle(board::Key),
}

fn panel(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    card().inner_margin(Margin::same(12)).show(ui, |ui| {
        fill(ui);
        ui.spacing_mut().item_spacing.y = 5.;
        contents(ui);
    });
}

fn text(ui: &mut Ui, value: RichText) {
    ui.add(Label::new(value).wrap().selectable(true));
}

fn digest(ui: &mut Ui, name: &str, value: &str) {
    ui.label(small(name));
    text(ui, mono(value).color(INK));
}

// A single narrow column keeps identifiers and digests readable when the
// sidebar, window size or display scaling leaves too little room.
fn responsive<T>(ui: &mut Ui, entries: &[T], minimum: f32, mut show: impl FnMut(&mut Ui, &T)) {
    if entries.len() > 1 && ui.available_width() >= minimum * entries.len() as f32 {
        ui.columns(entries.len(), |cols| {
            for (col, entry) in cols.iter_mut().zip(entries) {
                show(col, entry);
            }
        });
    } else {
        for entry in entries {
            show(ui, entry);
        }
    }
}

pub(super) fn rollout(ui: &mut Ui, r: &board::Report) -> Option<Edit> {
    let mut edit = None;
    panel(ui, |ui| inventory::summary(ui, r, &mut edit));
    if !r.missing.is_empty() {
        panel(ui, |ui| inventory::missing(ui, &r.missing, &mut edit));
    }
    if r.phases.is_empty() {
        ui.label(body("This inventory contains no phases."));
    }
    for pair in r.phases.chunks(2) {
        responsive(ui, pair, 355., |ui, phase| {
            panel(ui, |ui| inventory::phase(ui, r, phase, &mut edit));
        });
    }
    panel(ui, |ui| inventory::history(ui, r));
    edit
}

pub(super) fn assets(ui: &mut Ui, r: &book::Report) {
    panel(ui, |ui| {
        let unit = if r.rows.len() == 1 {
            "data row"
        } else {
            "data rows"
        };
        ui.label(headline(
            format!("{}  ·  {} {unit}", r.sheet, r.rows.len()),
            16.,
        ));
        text(ui, body(&r.policy));
    });
    for row in &r.rows {
        panel(ui, |ui| worksheet::lookup(ui, row));
    }
    panel(ui, |ui| {
        digest(ui, "Workbook SHA-256", &r.source_sha256);
        digest(ui, "Inventory SHA-256", &r.inventory_sha256);
    });
}

pub(super) fn trust(ui: &mut Ui, r: &recipient::Comparison) {
    let before = &r.recognized;
    let after = &r.unrecognized;
    let pair = [
        ("Before · recipient pin", before),
        ("After · no pin", after),
    ];
    panel(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            if before.evidence_sha256 == after.evidence_sha256 {
                badge(ui, "Same evidence", BRAND, ICE);
            } else {
                badge(ui, "Different evidence", RED, WARM);
            }
            ui.label(body("One replay under two recipient policies"));
        });
        text(ui, small(before.limits));
    });
    responsive(ui, &pair, 304., |ui, &(title, report)| {
        panel(ui, |ui| reviews::recipient(ui, title, report));
    });
    panel(ui, |ui| {
        ui.label(caption("PUBLIC VERIFICATION DETAILS  /  SHA-256"));
        reviews::fingerprints(ui, before, after);
    });
}

pub(super) fn coverage(ui: &mut Ui, r: &sites::Comparison) {
    panel(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            match r.decision {
                Verdict::Clear => badge(ui, "Equal", BRAND, ICE),
                Verdict::Hold => badge(ui, "Hold", AMBER, WARM),
                Verdict::Block => badge(ui, "Block", RED, WARM),
            }
            ui.label(headline("Approval scope comparison", 16.));
        });
        text(ui, body(&r.reason));
    });
    let pair = [("Left", &r.left), ("Right", &r.right)];
    responsive(ui, &pair, 304., |ui, &(side, evidence)| {
        ui.push_id(side, |ui| {
            panel(ui, |ui| reviews::approval(ui, side, evidence))
        });
    });
}
