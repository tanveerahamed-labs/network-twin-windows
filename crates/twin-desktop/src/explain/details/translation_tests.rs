use super::*;

fn report(name: &str) -> direct::Report {
    direct::evaluate(&direct::example(name).unwrap()).unwrap()
}

// Exercise the inspector itself so a later switch back to scanning every
// interpretation cannot pass solely because the selection helper is correct.
fn inspector_text(answer: &Answer, selected: usize) -> String {
    let ctx = egui::Context::default();
    crate::paint::configure(&ctx);
    let frame = ctx.run(Default::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.set_max_width(249.);
            focus(ui, answer, selected);
        });
    });
    frame
        .shapes
        .into_iter()
        .filter_map(|shape| match shape.shape {
            egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn possible_match_inspector_changes_with_the_selected_interpretation() {
    let r = report("possible-match");
    assert_eq!(r.decision, Verdict::Hold);
    assert!(!r.worlds[0].choices["in-group"]);
    assert_eq!(r.worlds[0].decision, Verdict::Clear);
    assert!(r.worlds[1].choices["in-group"]);
    assert_eq!(r.worlds[1].decision, Verdict::Block);
    let answer = Answer::Direct(Box::new(r));
    let clear = inspector_text(&answer, 0);
    assert!(clear.contains("1 of 2"));
    assert!(clear.contains("false"));
    assert!(clear.contains("Clear"));
    assert!(clear.contains("no open or stopped packet step"));
    assert!(!clear.contains("Review candidate"));
    assert!(!clear.contains("FIRST OPEN OR STOPPED STEP"));
    let blocked = inspector_text(&answer, 1);
    assert!(blocked.contains("2 of 2"));
    assert!(blocked.contains("true"));
    assert!(blocked.contains("Block"));
    assert!(blocked.contains("Review candidate"));
    assert!(blocked.contains("out-exit"));
    assert!(!blocked.contains("no open or stopped packet step"));
    assert_eq!(inspector_text(&answer, 0), clear);
}

#[test]
fn first_boundary_keeps_packet_order_and_the_selected_packet_clock() {
    for (name, index, direction, stage) in [
        ("possible-match", 1, direct::Direction::Forward, "out-exit"),
        (
            "missing-return",
            0,
            direct::Direction::Reverse,
            "back-entry",
        ),
        (
            "response-policy",
            0,
            direct::Direction::Reverse,
            "back-exit",
        ),
    ] {
        let r = report(name);
        let (_, selected) = interpretation(&r, index);
        let (leg, frontier) = first_boundary(selected.unwrap()).unwrap();
        assert_eq!(leg.direction, direction);
        assert_eq!(frontier.stage, stage);
        let at = clock(leg.at);
        let cutoff = clock(r.cutoff);
        let text = inspector_text(&Answer::Direct(Box::new(r)), index);
        assert!(text.contains(&at));
        assert!(text.contains(&cutoff));
        assert!(text.contains(stage));
    }
}

#[test]
fn declined_named_control_does_not_invent_a_packet_stop() {
    let r = report("ambiguous-control");
    let (_, w) = interpretation(&r, 1);
    let w = w.unwrap();
    assert_eq!(w.packet, Verdict::Clear);
    assert_eq!(w.control, Some(Verdict::Block));
    assert!(first_boundary(w).is_none());
    let text = inspector_text(&Answer::Direct(Box::new(r)), 1);
    assert!(text.contains("no open or stopped packet step"));
    assert!(text.contains("named control did not enforce"));
}

#[test]
fn selection_clamps_to_the_last_interpretation_and_handles_empty_reports() {
    let mut r = report("possible-match");
    let (index, selected) = interpretation(&r, usize::MAX);
    assert_eq!(index, 1);
    assert_eq!(selected, r.worlds.get(index));
    r.worlds.clear();
    assert_eq!(interpretation(&r, usize::MAX), (0, None));
    let empty = inspector_text(&Answer::Direct(Box::new(r)), 0);
    assert!(empty.contains("No interpretation is available"));
    assert!(!empty.contains("1 of 0"));
}
