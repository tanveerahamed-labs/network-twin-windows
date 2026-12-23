use super::*;
use eframe::egui::Align;
use twin_compare::forwarding::{Action, Delivery, Outcome, Report, Step};

fn conclusion(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::ModeledTerminal => "Modeled terminal reached",
        Outcome::BoundReached => "Transition limit reached",
        Outcome::PolicyUnsupported => "Outbound policy unknown",
        Outcome::PolicyAmbiguous => "Outbound policies disagree",
        Outcome::PolicyDenied => "Outbound policy stopped the model",
        Outcome::RouteUnsupported => "No supporting route",
        Outcome::RouteAmbiguous => "Best routes disagree",
        Outcome::AdjacencyUnsupported => "Next-hop peer unknown",
        Outcome::AdjacencyAmbiguous => "Peer observations disagree",
        Outcome::Loop => "Repeated node in the same scope",
    }
}

// Use the ordered path, including a loop's last arrival. A failed lookup
// contributes a step, but never creates another arrival or a synthetic edge.
fn chain(ui: &mut Ui, path: &[String]) -> Option<usize> {
    let mut jump = None;
    let compact = ui.available_width() < 330. || path.iter().any(|name| name.len() > 16);
    let draw = |ui: &mut Ui| {
        for (i, name) in path.iter().enumerate() {
            let label = if i == 0 {
                format!("Start  ·  {name}")
            } else {
                format!("→  {i}  ·  {name}")
            };
            let mut button = Button::new(headline(label, 15.).color(BRAND)).fill(ICE);
            if compact {
                button = button.wrap();
            }
            if ui.add(button).clicked() {
                jump = Some(i);
            }
        }
    };
    if compact {
        ui.vertical(draw);
    } else {
        ui.horizontal_wrapped(draw);
    }
    jump
}

fn witnesses(ui: &mut Ui, ids: &[String]) {
    if !ids.is_empty() {
        ui.label(small("Witness IDs"));
        record(ui, ids.join(", "));
    }
}

fn missing(ui: &mut Ui, ids: &[String], queried: bool) {
    let (label, tone) = if !queried {
        ("Not evaluated", MUTED)
    } else if ids.is_empty() {
        ("No matching evidence", AMBER)
    } else {
        ("Conflicting evidence", AMBER)
    };
    ui.label(headline(label, 14.).color(tone));
}

fn stages(ui: &mut Ui, s: &Step) {
    row(ui, 3, 202., |ui, col| match col {
        0 => {
            ui.label(caption("01  OUTBOUND POLICY"));
            if let Some(p) = &s.policy {
                let (action, tone) = match p.action {
                    Action::Permit => ("Permit", BRAND),
                    Action::Deny => ("Deny", RED),
                    Action::Reject => ("Reject", RED),
                    _ => ("Unsupported", AMBER),
                };
                ui.label(headline(format!("{action}  ·  {}", p.destination), 15.).color(tone));
                text(ui, format!("Decision {}", p.id));
            } else {
                missing(ui, &s.policy_ids, true);
            }
            witnesses(ui, &s.policy_ids);
        }
        1 => {
            ui.label(caption("02  ROUTE SELECTION"));
            if let Some(r) = &s.route {
                ui.label(headline(
                    format!("{}/{}", r.prefix.network, r.prefix.length),
                    15.,
                ));
                text(
                    ui,
                    format!("Selected {}  ·  preference {}", r.id, r.preference),
                );
                record(ui, format!("{} via {}", r.next_hop, r.egress));
            } else {
                let permit = s
                    .policy
                    .as_ref()
                    .is_some_and(|p| p.action == Action::Permit);
                missing(ui, &s.route_ids, permit);
            }
            witnesses(ui, &s.route_ids);
        }
        _ => {
            ui.label(caption("03  ADJACENCY"));
            if let Some(a) = &s.adjacency {
                ui.label(headline(format!("Peer {}", a.peer), 15.).color(BRAND));
                text(ui, format!("Observation {}", a.id));
                record(ui, format!("{} on {}", a.next_hop, a.egress));
            } else {
                missing(ui, &s.adjacency_ids, s.route.is_some());
                if s.route.is_some() {
                    text(ui, "The selected route alone cannot establish the peer.");
                }
            }
            witnesses(ui, &s.adjacency_ids);
        }
    });
}

fn heading(ui: &mut Ui, title: String, jump: bool) {
    let response = ui.add(Label::new(headline(title, 17.)).wrap());
    if jump {
        response.scroll_to_me(Some(Align::TOP));
    }
}

pub(super) fn show(ui: &mut Ui, r: &Report) {
    let mut jump = None;
    panel(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            verdict(ui, r.decision);
            ui.label(headline(conclusion(r.outcome), 18.));
        });
        let delivery = match r.actual_delivery {
            Delivery::Unknown => "Unknown",
        };
        ui.label(headline(format!("Actual packet delivery  ·  {delivery}"), 16.).color(AMBER));
        text(
            ui,
            format!(
                "Destination {}  ·  Realm {}  ·  VRF {}  ·  Snapshot {}",
                r.destination, r.scope.realm, r.scope.vrf, r.scope.snapshot
            ),
        );
        ui.separator();
        ui.label(headline(
            format!(
                "{} of {} transitions used",
                r.transitions, r.max_transitions
            ),
            16.,
        ));
        ui.label(small(
            "Each supported edge counts once. Select a node for its evidence.",
        ));
        jump = chain(ui, &r.path);
        text(ui, &r.next);
    });

    section(ui, "EVIDENCE IN TRAVERSAL ORDER");
    for (i, step) in r.steps.iter().enumerate() {
        panel(ui, |ui| {
            let title = if let (Some(edge), Some(a)) = (step.transition, &step.adjacency) {
                format!("Transition {edge}  ·  {} → {}", step.observer, a.peer)
            } else {
                format!("Stopped at {}  ·  No transition", step.observer)
            };
            heading(ui, title, jump == Some(i));
            ui.separator();
            stages(ui, step);
        });
    }

    if r.steps.len() < r.path.len() {
        panel(ui, |ui| {
            let last = r.path.last().map_or("Unknown", String::as_str);
            heading(
                ui,
                format!("{}  ·  {last}", conclusion(r.outcome)),
                jump == Some(r.steps.len()),
            );
            if let Some(t) = &r.terminal {
                text(
                    ui,
                    format!(
                        "Local endpoint {} identifies {} at {}.",
                        t.id, t.destination, t.observer
                    ),
                );
                witnesses(ui, &r.terminal_ids);
            } else if r.outcome == Outcome::BoundReached {
                text(
                    ui,
                    "No outbound lookup was made at the limit. Further forwarding is unknown.",
                );
            } else if r.outcome == Outcome::Loop {
                text(
                    ui,
                    "The return edge counts. Evaluation stopped before another outbound lookup.",
                );
            }
        });
    }
    section(ui, "EVIDENCE REVISION");
    record(ui, &r.evidence_revision);
}
