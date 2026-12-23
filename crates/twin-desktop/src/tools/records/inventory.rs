use super::*;
use board::{Key, Report, Row};

fn identity(k: &Key) -> String {
    format!(
        "Phase {} · item {} · serial {} · {}",
        k.phase, k.item, k.serial, k.interface_name
    )
}

// Display names, hostnames, addresses and even item IDs can recur. Keep the
// same five fields in widget identity and edit intent through every reorder.
fn toggle(ui: &mut Ui, key: &Key, checked: bool, label: String, edit: &mut Option<Edit>) {
    let id = (
        "rollout",
        &key.scope,
        &key.phase,
        &key.item,
        &key.serial,
        &key.interface_name,
    );
    ui.push_id(id, |ui| {
        let mut value = checked;
        if ui.checkbox(&mut value, headline(label, 13.)).changed() {
            *edit = Some(Edit::Toggle(key.clone()));
        }
    });
}

pub(super) fn summary(ui: &mut Ui, r: &Report, edit: &mut Option<Edit>) {
    ui.horizontal_wrapped(|ui| {
        ui.label(headline(
            format!("{} of {} selected", r.selected_count, r.rows.len()),
            18.,
        ));
        if r.ready {
            badge(ui, "Selection ready", BRAND, ICE);
        } else if r.requested.is_empty() {
            badge(ui, "No selection", MUTED, PAPER);
        } else {
            badge(ui, "Selection on hold", AMBER, WARM);
        }
        if r.approved {
            badge(ui, "Exercise approval current", BRAND, ICE);
        } else if r.decisions.is_empty() {
            badge(ui, "No approval", MUTED, PAPER);
        } else {
            badge(ui, "Approval no longer applies", AMBER, WARM);
        }
    });
    text(
        ui,
        small(format!(
            "Scope {}  ·  {} phases  ·  {} requested  ·  {} missing  ·  generation {}",
            r.scope,
            r.phases.len(),
            r.requested.len(),
            r.missing.len(),
            r.generation
        )),
    );
    ui.horizontal_wrapped(|ui| {
        if action(ui, "Select all", false).clicked() {
            *edit = Some(Edit::All);
        }
        if action(ui, "Select none", false).clicked() {
            *edit = Some(Edit::None);
        }
        ui.label(body(&r.policy));
    });
    if !r.requested.is_empty() {
        let list = |ui: &mut Ui| {
            for key in &r.requested {
                text(ui, mono(identity(key)).color(INK));
            }
        };
        if r.requested.len() <= 2 {
            list(ui);
        } else {
            ui.collapsing("Requested identities", list);
        }
    }
    if r.previous_binding.is_some() {
        text(
            ui,
            small(format!(
                "Since restore  ·  {} added  ·  {} removed  ·  {} changed",
                r.added.len(),
                r.removed.len(),
                r.changed.len()
            )),
        );
    }
}

pub(super) fn missing(ui: &mut Ui, keys: &[Key], edit: &mut Option<Edit>) {
    ui.label(headline("Missing requests", 15.).color(AMBER));
    ui.label(body("Uncheck an absent identity to dismiss it. Select all and Select none replace the entire request list."));
    for key in keys {
        toggle(
            ui,
            key,
            true,
            format!("Keep request · {}", identity(key)),
            edit,
        );
    }
}

pub(super) fn phase(ui: &mut Ui, r: &Report, phase: &str, edit: &mut Option<Edit>) {
    let rows = r.rows.iter().filter(|row| row.key.phase == phase);
    let count = rows.clone().count();
    let selected = rows.clone().filter(|row| row.selected).count();
    ui.horizontal_wrapped(|ui| {
        text(ui, headline(format!("Phase {phase}"), 16.));
        badge(ui, &format!("{selected} of {count} selected"), BRAND, ICE);
    });
    if count == 0 {
        ui.label(small("No items in this phase."));
    }
    for row in rows {
        Frame::new()
            .inner_margin(Margin::symmetric(10, 7))
            .corner_radius(7)
            .fill(if row.selected { ICE } else { PAPER })
            .show(ui, |ui| {
                fill(ui);
                ui.spacing_mut().item_spacing.y = 3.;
                toggle(
                    ui,
                    &row.key,
                    row.selected,
                    format!("{} · {}", row.display_name, identity(&row.key)),
                    edit,
                );
                text(
                    ui,
                    small(format!(
                        "Host {} · {}",
                        row.hostname, row.management_address
                    )),
                );
                observations(ui, row, r);
            });
    }
}

fn observations(ui: &mut Ui, row: &Row, r: &Report) {
    let state = if row.ready { "Ready" } else { "On hold" };
    let delta = if r.added.contains(&row.key) {
        " · added"
    } else if r.changed.contains(&row.key) {
        " · evidence or item changed"
    } else {
        ""
    };
    let tone = if row.ready { BRAND } else { AMBER };
    text(ui, headline(format!("{state}{delta}"), 13.).color(tone));
    if row.supporting.is_empty() {
        ui.label(small("No linked observation supports this identity.").color(AMBER));
    }
    for (name, ids, tone) in [
        ("Supports", &row.supporting, BRAND),
        ("Opposes", &row.opposing, RED),
        ("Different identity", &row.mismatched, AMBER),
        ("Missing reference", &row.unresolved, AMBER),
        ("Unlinked", &row.unreferenced, AMBER),
    ] {
        for id in ids {
            // evaluate() returns observations sorted by their unique ID.
            let observed = r.observations.binary_search_by(|obs| obs.id.cmp(id));
            let mut line = format!("{name} · {id}");
            if let Ok(index) = observed {
                let obs = &r.observations[index];
                let status = if obs.operational { "up" } else { "down" };
                line.push_str(&format!(" · {status} · {}", obs.source));
                if obs.subject != row.key {
                    line.push_str(&format!(
                        " · observed in {} · {}",
                        obs.subject.scope,
                        identity(&obs.subject)
                    ));
                }
            }
            text(ui, small(line).color(tone));
        }
    }
}

pub(super) fn history(ui: &mut Ui, r: &Report) {
    ui.label(caption("REVIEW BINDING"));
    ui.label(small(
        "The binding covers the whole inventory, its observations and the exact selection.",
    ));
    digest(ui, "Current SHA-256", &r.binding);
    if let Some(previous) = &r.previous_binding {
        digest(ui, "Before inventory restore · SHA-256", previous);
        text(
            ui,
            small(
                "This is the baseline for changes since restore. Compare previous uses the preceding saved revision.",
            ),
        );
        for key in &r.removed {
            text(
                ui,
                small(format!("Removed · {}", identity(key))).color(AMBER),
            );
        }
    }
    for (index, decision) in r.decisions.iter().enumerate().rev() {
        let state = if decision.generation != r.generation || decision.binding != r.binding {
            "Stale approval"
        } else if index + 1 == r.decisions.len() && r.approved {
            "Current approval"
        } else {
            "Uncounted approval"
        };
        digest(
            ui,
            &format!(
                "{state} · {} · generation {}",
                decision.reviewer, decision.generation
            ),
            &decision.binding,
        );
    }
}
