use super::*;
use book::{Cell, Lookup, StoredType, Verdict};

pub(super) fn lookup(ui: &mut Ui, row: &Lookup) {
    ui.horizontal_wrapped(|ui| {
        ui.label(headline(format!("Row {}", row.row), 16.));
        match row.verdict {
            Verdict::Exact => badge(ui, "Exact match", BRAND, ICE),
            Verdict::Ambiguous => badge(ui, "Ambiguous", AMBER, WARM),
            Verdict::NoMatch => badge(ui, "No match", RED, WARM),
            Verdict::Withheld => badge(ui, "Lookup withheld", AMBER, WARM),
        }
        if let Some(id) = &row.matched_id {
            text(ui, headline(format!("Resolved to {id}"), 15.).color(BRAND));
        } else {
            ui.label(body("No device resolved"));
        }
    });
    let cells = [
        ("A", "Name", &row.name),
        ("B", "Site", &row.site),
        ("C", "Asset ID", &row.asset_id),
    ];
    responsive(ui, &cells, 202., |ui, &(column, name, value)| {
        cell(ui, &format!("{column}{} · {name}", row.row), value);
    });
    if row.verdict == Verdict::Withheld {
        ui.label(small("Candidate search skipped because a key was numeric."));
    } else if row.candidate_ids.is_empty() {
        ui.label(small("No candidates in this inventory."));
    } else {
        text(
            ui,
            body(format!(
                "Candidates ({}) · {}",
                row.candidate_ids.len(),
                row.candidate_ids.join(", ")
            )),
        );
    }
    text(ui, small(&row.reason));
    if let Some(unknown) = &row.unknown {
        text(ui, body(unknown).color(AMBER));
    }
}

fn cell(ui: &mut Ui, title: &str, value: &Cell) {
    let (kind, fg, bg) = match value.stored_type {
        StoredType::Missing => ("Missing cell", MUTED, PAPER),
        StoredType::Blank => ("Blank cell", MUTED, PAPER),
        StoredType::Text => ("Text", BRAND, ICE),
        StoredType::Number => ("Number", AMBER, WARM),
    };
    Frame::new()
        .fill(bg)
        .inner_margin(Margin::symmetric(10, 8))
        .corner_radius(7)
        .show(ui, |ui| {
            fill(ui);
            ui.spacing_mut().item_spacing.y = 3.;
            ui.label(headline(title, 14.));
            ui.label(headline(kind, 13.).color(fg));
            match value.stored_type {
                StoredType::Missing | StoredType::Blank => {
                    ui.label(small("No constraint"));
                }
                StoredType::Text | StoredType::Number => {
                    text(ui, mono(format!("Stored   {}", value.data)).color(INK));
                    text(ui, mono(format!("Display  {}", value.displayed)).color(INK));
                }
            }
            if !value.number_format.is_empty() {
                text(ui, small(format!("Format · {}", value.number_format)));
            }
        });
}
