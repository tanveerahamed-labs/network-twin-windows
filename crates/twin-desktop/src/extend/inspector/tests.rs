use super::*;

const RAW: &[u8] = br#"{"input":42}"#;

fn fixture() -> Report {
    let mut a = Assessment::new(
        Decision::Block,
        "Did each listed attempt complete?",
        "One failed client remains visible.",
        "Inspect the client at the earlier cut.",
    );
    a.metric("Client attempts", "2");
    for (name, decision) in [
        ("monitor", Decision::Clear),
        ("morning", Decision::Block),
        ("retry", Decision::Hold),
    ] {
        a.finding(
            format!("journey-attempt-{name}"),
            decision,
            format!("Attempt · {name}"),
            "Reviewed with independent support.",
            vec!["/input".into()],
        );
    }
    Report {
        format: "ui-fixture".into(),
        kind: "journey".into(),
        source: "a".repeat(64),
        bytes: RAW.len() as u32,
        version: "test".into(),
        reader: "b".repeat(64),
        assessment: a,
        anchors: vec![twin_extend::Anchor {
            pointer: "/input".into(),
            start: 9,
            end: 11,
            line: 1,
            column: 10,
            sha256: "c".repeat(64),
        }],
        digest: "d".repeat(64),
        scope: "Layout fixture only".into(),
    }
}

#[test]
fn unlinked_failure_opens_the_reason_and_keeps_the_client_accessible() {
    for (reason, down, known) in [
        ("No admitted down reading at this cut.", 0, 12),
        ("The observation differs from the binding.", 1, 14),
    ] {
        let mut a = Assessment::new(Decision::Block, "Incident", "", "");
        a.metric("Linked client observations", 0);
        a.metric("Down readings", down);
        a.metric("Event cut", 12);
        a.metric("Knowledge cut", known);
        a.finding("incident.binding", Decision::Clear, "Binding", "", vec![]);
        a.finding(
            "incident.separate.stage7",
            Decision::Hold,
            "Link unproven",
            reason,
            vec!["/input/stream/cut".into()],
        );
        a.finding("journey-attempt-c", Decision::Block, "Client", "", vec![]);
        let mut inspector = Inspector::new(&a);
        let row = inspector.focused().unwrap();
        assert_eq!(a.findings[row].detail, reason);
        assert_eq!(a.findings[row].decision, Decision::Hold);
        assert_eq!(a.decision, Decision::Block);
        let context = signal_context(&a).unwrap();
        assert!(context.contains(&format!("Down readings  {down}")));
        assert!(context.contains("Event cut  12 s"));
        assert!(context.contains(&format!("Knowledge cut  {known} s")));
        inspector.filter = Some(Decision::Block);
        inspector.refresh(&a);
        assert_eq!(inspector.focused(), Some(2));
        inspector.reset(&a);
        assert_eq!(inspector.focused(), Some(1));
        inspector.move_by(true);
        assert_eq!(inspector.focused(), Some(2));
        inspector.move_by(false);
        assert_eq!(inspector.focused(), Some(1));
    }
}

#[test]
fn only_explicit_zero_links_override_the_first_matching_grade() {
    let mut a = Assessment::new(Decision::Block, "Incident", "", "");
    a.finding("incident.binding", Decision::Hold, "No binding", "", vec![]);
    a.finding("journey-attempt-c", Decision::Block, "Client", "", vec![]);
    assert_eq!(Inspector::new(&a).focused(), Some(1));
    assert_eq!(signal_context(&a), None);
    a.metric("Linked client observations", 0);
    assert_eq!(Inspector::new(&a).focused(), Some(0));
    a.finding(
        "incident.separate.a",
        Decision::Hold,
        "Separate",
        "",
        vec![],
    );
    assert_eq!(Inspector::new(&a).focused(), Some(2));
    let mut mixed = Assessment::new(Decision::Block, "Incident", "", "");
    mixed.metric("Linked client observations", 1);
    mixed.finding(
        "incident.separate.a",
        Decision::Hold,
        "Separate",
        "",
        vec![],
    );
    mixed.finding("incident.group.b", Decision::Block, "Linked", "", vec![]);
    assert_eq!(Inspector::new(&mixed).focused(), Some(1));
}

#[test]
fn clear_reader_opens_the_first_lane_only_when_present() {
    let mut a = Assessment::new(Decision::Clear, "Reader", "", "");
    a.finding("reader-profile", Decision::Clear, "File", "", vec![]);
    a.finding("reader-scope", Decision::Clear, "Scope", "", vec![]);
    assert_eq!(Inspector::new(&a).focused(), Some(0));
    for (lane, counter) in [("a", "9007199254740993"), ("b", "9007199254740992")] {
        a.finding(
            format!("reader-row-{lane}"),
            Decision::Clear,
            lane,
            counter,
            vec!["/input/payload".into()],
        );
    }
    let mut inspector = Inspector::new(&a);
    let row = inspector.focused().unwrap();
    assert_eq!(a.findings[row].detail, "9007199254740993");
    inspector.move_by(true);
    let next = inspector.focused().unwrap();
    assert_eq!(a.findings[next].detail, "9007199254740992");
    for grade in [Decision::Hold, Decision::Block] {
        a.decision = grade;
        a.findings[1].decision = grade;
        assert_eq!(Inspector::new(&a).focused(), Some(1));
    }
}

#[test]
fn narrowing_then_resetting_restores_the_original_finding_without_regrading() {
    let report = fixture();
    let a = &report.assessment;
    let mut inspector = Inspector::new(a);
    assert_eq!(inspector.focused(), Some(1));
    inspector.query = "MONITOR".into();
    inspector.refresh(a);
    assert_eq!(inspector.focused(), Some(0));
    inspector.filter = Some(Decision::Block);
    inspector.refresh(a);
    assert_eq!(inspector.focused(), None);
    inspector.move_by(false);
    inspector.reset(a);
    assert_eq!(inspector.focused(), Some(1));
    assert_eq!(inspector.counts, [1, 1, 1]);
    assert_eq!(a.decision, Decision::Block);
    for search in [" /INPUT  ", "independent", "journey-attempt"] {
        inspector.query = search.into();
        inspector.refresh(a);
        assert_eq!(inspector.visible, vec![0, 1, 2]);
    }
}

#[test]
fn keyboard_traversal_wraps_within_filtered_results() {
    let mut report = fixture();
    report.assessment.finding(
        "another",
        Decision::Block,
        "Second block",
        "Additional row",
        vec![],
    );
    let mut inspector = Inspector::new(&report.assessment);
    inspector.filter = Some(Decision::Block);
    inspector.refresh(&report.assessment);
    assert_eq!(inspector.visible, vec![1, 3]);
    let ctx = Context::default();
    for (shift, row) in [(false, 3), (false, 1), (true, 3)] {
        let modifiers = if shift {
            Modifiers::SHIFT
        } else {
            Modifiers::NONE
        };
        let input = RawInput {
            modifiers,
            events: vec![Event::Key {
                key: Key::F3,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| inspector.hotkeys(ctx));
        assert_eq!(inspector.focused(), Some(row));
    }
}

#[test]
fn navigation_covers_all_installed_studies_and_starts_at_the_client_failure() {
    let mut registered = twin_extend::KINDS.to_vec();
    let mut shown = nav::STUDIES.to_vec();
    registered.sort_unstable();
    shown.sort_unstable();
    assert_eq!(shown, registered);
    let mut seen = Vec::new();
    for study in nav::STUDIES {
        let (key, label) = nav::shortcut_for(study).expect("visible shortcut");
        assert!(!seen.contains(&key) && !label.is_empty());
        seen.push(key);
        let ctx = Context::default();
        let mut work = Workspace::new();
        let modifiers = Modifiers::COMMAND;
        let input = RawInput {
            modifiers,
            events: vec![Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            assert!(
                matches!(work.hotkeys(ctx, "journey"), Some(Request::Example(k, _)) if k == study)
            );
        });
    }
    assert!(matches!(
        first_example(nav::STUDIES[0]),
        Request::Example("journey", "earlier-failure")
    ));
}

#[test]
fn headless_inspection_renders_at_both_desktop_sizes() {
    let report = fixture();
    for (w, h) in [(1030., 690.), (1290., 822.)] {
        let ctx = Context::default();
        configure(&ctx);
        let mut inspector = Inspector::new(&report.assessment);
        for pane in [Pane::Evidence, Pane::Metrics, Pane::Record] {
            inspector.pane = pane;
            let bounds = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
            let output = ctx.run(
                RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ctx| {
                    let mut request = None;
                    SidePanel::left("rail")
                        .exact_width(222.)
                        .frame(
                            Frame::new()
                                .fill(NAVY)
                                .inner_margin(Margin::symmetric(13, 17)),
                        )
                        .show(ctx, |ui| {
                            assert_eq!(
                                nav::rail(ui, Some("journey"), true, &mut request),
                                (false, false)
                            );
                        });
                    CentralPanel::default()
                        .frame(Frame::new().inner_margin(20))
                        .show(ctx, |ui| {
                            ui.add_space(86.);
                            summary(ui, &report);
                            inspector.show(ui, &report, RAW);
                            assert!(ui.min_rect().right() <= bounds.right());
                        });
                    assert!(request.is_none());
                },
            );
            assert!(!output.shapes.is_empty());
        }
    }
}
