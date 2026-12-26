//! Drive the actual egui layout, key handling and asynchronous review path.
//! These tests open no native windows, native file pickers or durable sessions.
use super::*;
use std::time::{Duration, Instant};

struct Desktop {
    ctx: Context,
    work: Workspace,
    bounds: Rect,
    time: f64,
}

fn text_bounds(shape: &Shape, label: &str) -> Option<Rect> {
    match shape {
        Shape::Text(t) if t.galley.text() == label => {
            Some(Rect::from_min_size(t.pos, t.galley.size()))
        }
        Shape::Vec(items) => items.iter().find_map(|s| text_bounds(s, label)),
        _ => None,
    }
}

pub(super) fn visible(output: &FullOutput, label: &str, bounds: Rect) -> Option<Rect> {
    output.shapes.iter().find_map(|s| {
        text_bounds(&s.shape, label).filter(|r| {
            bounds.expand(1.).contains_rect(*r) && s.clip_rect.expand(1.).contains_rect(*r)
        })
    })
}

impl Desktop {
    fn new(width: f32, height: f32) -> Self {
        let ctx = Context::default();
        configure(&ctx);
        let mut session = Self {
            ctx,
            work: Workspace::new(),
            bounds: Rect::from_min_size(Pos2::ZERO, vec2(width, height)),
            time: 0.,
        };
        session.idle();
        session.settle();
        assert_eq!(session.case().kind, FIRST);
        assert_eq!(session.case().origin, Origin::Example(START));
        session
    }

    fn frame(&mut self, modifiers: Modifiers, events: Vec<Event>, back: bool) -> FullOutput {
        self.time += 1. / 60.;
        self.ctx.begin_pass(RawInput {
            screen_rect: Some(self.bounds),
            time: Some(self.time),
            modifiers,
            events,
            ..Default::default()
        });
        let route = self.work.show(&self.ctx);
        let output = self.ctx.end_pass();
        assert_eq!(route, back);
        output
    }

    fn idle(&mut self) -> FullOutput {
        self.frame(Modifiers::NONE, Vec::new(), false)
    }

    fn case(&self) -> Arc<Case> {
        let Page::Study(view) = &self.work.page else {
            panic!("No review loaded. Status {:?}", self.work.notice);
        };
        view.case.clone()
    }

    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.work.pending.is_some() {
            assert!(Instant::now() < deadline, "local review did not return");
            self.idle();
            if self.work.pending.is_some() {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        self.idle();
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let keys = [true, false].map(|pressed| Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        });
        self.frame(modifiers, keys.into(), false);
    }

    fn ctrl(&mut self, key: Key) {
        self.key(key, Modifiers::COMMAND | Modifiers::CTRL);
    }

    fn position(&mut self, label: &str) -> Pos2 {
        let mut prior = None;
        for _ in 0..8 {
            let output = self.idle();
            let current = visible(&output, label, self.bounds);
            if let Some(rect) = current
                && Some(rect) == prior
            {
                return rect.center();
            }
            prior = current;
        }
        panic!(
            "Expected a stable, fully visible label {label:?} at {:?}",
            self.bounds
        );
    }

    fn click(&mut self, label: &str) {
        let pos = self.position(label);
        for pressed in [true, false] {
            let pointer = Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(
                Modifiers::NONE,
                vec![Event::PointerMoved(pos), pointer],
                !pressed && label == "S4   Extend",
            );
        }
    }

    fn replace_text(&mut self, input: String) {
        self.idle();
        self.ctrl(Key::A);
        self.frame(Modifiers::NONE, vec![Event::Paste(input.clone())], false);
        let Page::Draft(draft) = &self.work.page else {
            panic!("expected editor")
        };
        assert_eq!(draft.bytes(), input);
    }
}

#[test]
fn compact_and_wide_actions_reach_chart_record_and_previous_workspace() {
    for (w, h) in [(960., 640.), (1030., 690.), (1290., 822.), (1440., 900.)] {
        let mut desktop = Desktop::new(w, h);
        let case = desktop.case();
        assert!(!case.review.study.points.is_empty());
        for label in [
            "Live session",
            "Open input…",
            "Save input…",
            "Export report…",
            "Verify report…",
            "Edit profile",
            "Evidence",
            "Record",
            &case.review.study.title,
        ] {
            desktop.position(label);
        }
        desktop.click("All values");
        desktop.position("Bars start at zero. Dark dashes mark targets. A target may be a ceiling or a floor. The study supplies each grade.");
        desktop.click("Record");
        desktop.position(&case.review.digest);
        desktop.ctrl(Key::M);
        desktop.position("Values cover the entire synthetic study. Select text to copy it.");
        desktop.click("Live session");
        assert!(matches!(desktop.work.page, Page::Room));
        desktop.click("S4   Extend");
    }
}

#[test]
fn scoped_search_and_keyboard_navigation_preserve_the_whole_review() {
    let mut desktop = Desktop::new(1440., 900.);
    desktop.ctrl(Key::Num2);
    desktop.settle();
    let case = desktop.case();
    assert_eq!(case.kind, "procedure");
    assert!(case.review.study.findings.len() > 1);
    desktop.ctrl(Key::F);
    desktop.frame(
        Modifiers::NONE,
        vec![Event::Text("no-matching-item-982".into())],
        false,
    );
    desktop.position("No matching findings");
    desktop.click("Clear search and filters");
    let rows = &case.review.study.findings;
    let start = rows
        .iter()
        .position(|f| f.grade == case.review.study.grade)
        .unwrap();
    let next = (start + 1) % rows.len();
    desktop.key(Key::F3, Modifiers::NONE);
    desktop.position(&rows[next].id);
    desktop.key(Key::F3, Modifiers::SHIFT);
    desktop.position(&rows[start].id);
    desktop.click("Next");
    desktop.position(&rows[next].id);
    assert!(Arc::ptr_eq(&case, &desktop.case()));
}

#[test]
fn draft_errors_hide_results_and_revert_restores_exact_input_after_success() {
    let mut desktop = Desktop::new(1030., 690.);
    let before = desktop.case();
    desktop.click("Edit profile");
    desktop.position("Review changes");
    desktop.ctrl(Key::Num2);
    assert!(matches!(desktop.work.page, Page::Draft(_)));
    desktop.replace_text("invalid_private_marker".into());
    desktop.ctrl(Key::Enter);
    desktop.settle();
    let Some(Err(message)) = &desktop.work.notice else {
        panic!("expected a controlled refusal")
    };
    assert!(!message.contains("invalid_private_marker"));
    let result = desktop.idle();
    assert!(visible(&result, &before.review.study.title, desktop.bounds).is_none());
    desktop.click("Reset text");
    assert!(desktop.work.notice.is_none());
    assert!(visible(&desktop.idle(), "Dismiss", desktop.bounds).is_none());
    desktop.replace_text("still_invalid".into());
    desktop.ctrl(Key::Enter);
    desktop.settle();
    assert!(matches!(desktop.work.notice, Some(Err(_))));
    desktop.click("still_invalid");
    let revised =
        String::from_utf8(twin_scale::example("procedure", "restored-b").unwrap()).unwrap();
    desktop.replace_text(revised.clone());
    assert!(desktop.work.notice.is_none());
    assert!(visible(&desktop.idle(), "Dismiss", desktop.bounds).is_none());
    desktop.click("Review changes");
    desktop.settle();
    let after = desktop.case();
    assert_eq!(after.kind, "procedure");
    assert_eq!(after.origin, Origin::Edited);
    assert_eq!(after.input, revised);
    desktop.click("Revert");
    assert!(Arc::ptr_eq(&before, &desktop.case()));
    assert_eq!(desktop.work.kind, FIRST);
}

#[test]
fn revoked_review_erases_prior_input_undo_and_output_controls() {
    let mut desktop = Desktop::new(1030., 690.);
    let before = desktop.case();
    desktop.ctrl(Key::E);
    let revoked = String::from_utf8(twin_scale::example("procedure", "revoked").unwrap()).unwrap();
    desktop.replace_text(revoked);
    desktop.ctrl(Key::Enter);
    desktop.settle();
    assert!(desktop.work.ready() && matches!(desktop.work.page, Page::Withheld(_)));
    assert_eq!(Arc::strong_count(&before), 1, "older review retained");
    desktop.position("Access withheld");
    desktop.ctrl(Key::E);
    let screen = desktop.idle();
    for label in [
        "Evidence",
        "Record",
        "Edit profile",
        "Verify report…",
        "Save input…",
        "Export report…",
        "Revert",
        &before.review.digest,
        &before.review.study.title,
    ] {
        assert!(
            screen
                .shapes
                .iter()
                .all(|s| text_bounds(&s.shape, label).is_none()),
            "exposed {label}"
        );
    }
    desktop.ctrl(Key::Num1);
    desktop.settle();
    desktop.ctrl(Key::E);
    desktop.idle();
    desktop.ctrl(Key::Z);
    let Page::Draft(draft) = &desktop.work.page else {
        panic!("expected a fresh editor")
    };
    assert_eq!(draft.bytes(), before.input);
}

#[test]
fn no_stale_view_after_failed_open_and_only_one_outstanding_job() {
    let mut desktop = Desktop::new(1030., 690.);
    desktop
        .work
        .complete(&desktop.ctx, Err("File unavailable".into()), true);
    assert!(matches!(desktop.work.page, Page::Empty));
    assert!(!desktop.work.ready());
    desktop.work.select_example(&desktop.ctx, FIRST, START);
    desktop
        .work
        .select_example(&desktop.ctx, "procedure", "revoked");
    desktop.work.select_room();
    assert!(!desktop.work.ready());
    desktop.settle();
    assert_eq!(desktop.case().kind, FIRST);
}

#[test]
fn control_finder_moves_focus_before_stepping_a_finding() {
    let mut desktop = Desktop::new(1440., 900.);
    desktop.ctrl(Key::Num2);
    desktop.settle();
    let review = desktop.case();
    let rows = &review.review.study.findings;
    assert!(rows.len() > 1);
    let start = rows
        .iter()
        .position(|f| f.grade == review.review.study.grade)
        .unwrap();
    let next = (start + 1) % rows.len();
    for (control, from, to) in [
        ("Next matching finding", start, next),
        ("Previous matching finding", next, start),
    ] {
        desktop.key(Key::F6, Modifiers::NONE);
        desktop.idle();
        desktop.frame(Modifiers::NONE, vec![Event::Text(control.into())], false);
        desktop.position(control);
        desktop.key(Key::Enter, Modifiers::NONE);
        desktop.idle();
        desktop.position(&rows[from].id);
        desktop.key(Key::Enter, Modifiers::NONE);
        desktop.position(&rows[to].id);
    }
    assert!(Arc::ptr_eq(&desktop.case(), &review));
}

#[test]
fn scale_respects_finder_focus_and_key_down_modifiers() {
    let mut desktop = Desktop::new(1290., 822.);
    let prior = desktop.case();
    let command = Modifiers::COMMAND | Modifiers::CTRL;
    desktop.key(Key::F6, Modifiers::NONE);
    desktop.position("Find a control");
    for (key, mods) in [
        (Key::E, command),
        (Key::Num2, command),
        (Key::L, command | Modifiers::SHIFT),
        (Key::Num4, command | Modifiers::SHIFT),
    ] {
        desktop.key(key, mods);
        assert!(desktop.work.pending.is_none());
        assert!(Arc::ptr_eq(&desktop.case(), &prior));
    }
    desktop.key(Key::Escape, Modifiers::NONE);
    desktop.idle();
    // A quick chord may end before the next paint. Use its event modifiers.
    let events = [true, false].map(|pressed| Event::Key {
        key: Key::E,
        physical_key: Some(Key::E),
        pressed,
        repeat: false,
        modifiers: command,
    });
    desktop.frame(Modifiers::NONE, events.into(), false);
    assert!(matches!(desktop.work.page, Page::Draft(_)));
    desktop.key(Key::F6, Modifiers::NONE);
    desktop.position("Find a control");
    desktop.ctrl(Key::Enter);
    assert!(matches!(desktop.work.page, Page::Draft(_)));
    assert!(desktop.work.pending.is_none());
}

#[test]
fn every_installed_kind_has_a_distinct_keyboard_route() {
    let keys = [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ];
    assert_eq!(KINDS.len(), keys.len());
    for (&kind, key) in KINDS.iter().zip(keys) {
        let ctx = Context::default();
        let modifiers = Modifiers::CTRL | Modifiers::COMMAND;
        ctx.begin_pass(RawInput {
            modifiers,
            events: vec![Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers,
            }],
            ..Default::default()
        });
        assert_eq!(chrome::shortcut(&ctx), Some(first(kind)));
        assert!(!examples(kind).is_empty());
        let _ = ctx.end_pass();
    }
}

#[test]
fn oversized_paste_is_refused_whole_and_cannot_submit_an_old_prefix() {
    let mut desktop = Desktop::new(1030., 690.);
    let before = desktop.case();
    desktop.ctrl(Key::E);
    desktop.idle();
    desktop.ctrl(Key::A);
    desktop.frame(
        Modifiers::NONE,
        vec![Event::Paste("é".repeat(twin_scale::MAX_INPUT / 2 + 1))],
        false,
    );
    let Page::Draft(draft) = &desktop.work.page else {
        panic!("expected editor")
    };
    assert_eq!(draft.bytes(), before.input);
    assert!(!draft.can_review());
    desktop.ctrl(Key::Enter);
    assert!(desktop.work.pending.is_none());
    desktop.click("Reset text");
    desktop.click("Cancel edit");
    assert!(Arc::ptr_eq(&before, &desktop.case()));
}

#[test]
fn a_shorter_edited_story_and_revert_survive_visiting_a_fixed_tutorial() {
    let mut desktop = Desktop::new(1030., 690.);
    let before = desktop.case();
    let mut json: serde_json::Value = serde_json::from_str(&before.input).unwrap();
    let requests = json["input"]["requests"].as_array_mut().unwrap();
    assert_eq!(requests.len(), 19);
    requests.pop();
    let revised = serde_json::to_string_pretty(&json).unwrap();
    desktop.click("Edit profile");
    desktop.replace_text(revised.clone());
    desktop.ctrl(Key::Enter);
    desktop.settle();
    let changed = desktop.case();
    assert_eq!(changed.input, revised);
    assert_eq!(changed.origin, Origin::Edited);
    desktop.click("Live session");
    assert!(matches!(desktop.work.page, Page::Room));
    desktop.work.select_room();
    desktop.click("Return to review");
    assert!(Arc::ptr_eq(&desktop.case(), &changed));
    assert!(desktop.work.parked.is_none());
    desktop.click("Revert");
    assert!(Arc::ptr_eq(&desktop.case(), &before));
    desktop.click("Live session");
    desktop.ctrl(Key::Num2);
    desktop.settle();
    assert!(desktop.work.parked.is_none());
}
