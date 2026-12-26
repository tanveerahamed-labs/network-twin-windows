//! Installed-reader checks for the S4 workspace. Include this module only in
//! a paired desktop test target, with the worker and modules by the test exe.
use super::{Origin, Workspace};
use eframe::egui::{
    Context, Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2,
};
use serde_json::Value;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use twin_extend::{Decision, digest, examples, heading, make_example};
use twin_runtime::extend::Review;

const REDUCE: &str = "Reduce evidence";
const WITHDRAW: &str = "Withdraw H…";
const W_ONLY: &str = "W only · keep other realms";
const ALL_REALMS: &str = "All realms · include Z";
const BACK: &str = "S3   Compare";
const SCALE: &str = "S5   Scale";

struct Desktop {
    ctx: Context,
    work: Workspace,
    time: f64,
}

impl Desktop {
    fn open() -> Self {
        let ctx = Context::default();
        crate::paint::configure(&ctx);
        let mut desktop = Self {
            ctx,
            work: Workspace::new(),
            time: 0.,
        };
        #[cfg(feature = "capture")]
        assert!(
            desktop.work.capture.is_none(),
            "unset S4_VIEW for this test"
        );
        let _ = desktop.idle();
        let first = desktop.example("journey", "earlier-failure");
        assert_eq!(first.report().assessment.decision, Decision::Block);
        desktop
    }

    // One egui pass per input. A task launched at the end of a pass cannot
    // be polled by an implicit layout retry before the next input arrives.
    fn pass(&mut self, modifiers: Modifiers, events: Vec<Event>, back: bool) -> FullOutput {
        self.time += 1. / 60.;
        self.ctx.begin_pass(RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1290., 822.))),
            time: Some(self.time),
            modifiers,
            events,
            ..Default::default()
        });
        let route = self.work.show(&self.ctx);
        let output = self.ctx.end_pass();
        assert_eq!(route, back, "unexpected return route from S4");
        output
    }

    fn idle(&mut self) -> FullOutput {
        self.pass(Modifiers::NONE, vec![], false)
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let events = [true, false]
            .map(|pressed| Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            })
            .into();
        let _ = self.pass(modifiers, events, false);
    }

    fn ctrl(&mut self, key: Key) {
        // Windows sets both the physical Ctrl and the logical command bit.
        self.key(key, Modifiers::CTRL | Modifiers::COMMAND);
    }

    // A popup may have an invisible sizing pass. Let it settle and aim at
    // the painted label, never an assumed pixel coordinate or a widget ID.
    fn visible(&mut self, label: &str) -> Pos2 {
        assert!(
            self.work.pending.is_none(),
            "still busy looking for {label}"
        );
        let mut previous = None;
        for _ in 0..12 {
            let output = self.idle();
            let hit = output
                .shapes
                .iter()
                .find_map(|s| label_center(&s.shape, label).filter(|p| s.clip_rect.contains(*p)));
            if let Some(pos) = hit
                && previous == hit
            {
                return pos;
            }
            previous = hit;
        }
        panic!("no stable, visible S4 label {label:?}");
    }

    fn click(&mut self, label: &str) {
        let pos = self.visible(label);
        for pressed in [true, false] {
            let _ = self.pass(
                Modifiers::NONE,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
                !pressed && matches!(label, BACK | SCALE),
            );
        }
    }

    fn pending_over(&self, prior: &Arc<Review>) {
        let task = self
            .work
            .pending
            .as_ref()
            .expect("workspace started a read");
        assert!(!task.writing && !task.cancelling());
        assert!(Arc::ptr_eq(&self.current(), prior));
        assert!(self.work.notice.is_none());
    }

    fn wait(&mut self) {
        // Transformations can use two consecutive 60-second reader calls.
        let deadline = Instant::now() + Duration::from_secs(135);
        while let Some(task) = &self.work.pending {
            assert!(Instant::now() < deadline, "timed out on {}", task.label);
            let _ = self.idle();
            if self.work.pending.is_some() {
                std::thread::sleep(Duration::from_millis(8));
            }
        }
    }

    fn current(&self) -> Arc<Review> {
        self.work
            .current
            .as_ref()
            .expect("applied review")
            .review
            .clone()
    }

    fn applied(&mut self, kind: &str, origin: Origin) -> Arc<Review> {
        self.wait();
        assert!(self.work.notice.is_none(), "{:?}", self.work.notice);
        let item = self.work.current.as_ref().expect("applied review");
        assert_eq!(item.origin, origin);
        let review = item.review.clone();
        let report = review.report();
        assert_eq!(report.kind, kind);
        assert_eq!(report.bytes as usize, review.raw().len());
        assert_eq!(report.source, digest(review.raw()));
        assert_eq!(Some(report.reader.as_str()), option_env!("TWIN_EXTEND_PIN"));
        assert!(!report.assessment.findings.is_empty());
        self.visible(&report.assessment.title);
        if matches!(kind, "journey" | "incident") {
            // Exercise the real disclosure, verify the full text and then
            // return to the initial compact state for the next user action.
            self.click("Explanation and next observation");
            self.visible(&report.assessment.summary);
            self.click("Explanation and next observation");
        } else {
            self.visible(&report.assessment.summary);
        }
        review
    }

    fn example(&mut self, kind: &str, slug: &'static str) -> Arc<Review> {
        let review = self.applied(kind, Origin::Example(slug));
        assert!(self.work.previous.is_none());
        assert_eq!(review.raw(), make_example(kind, slug).unwrap().as_slice());
        review
    }

    fn undo(&mut self, broad: &Arc<Review>) {
        let prior = self.work.previous.as_ref().expect("undo available");
        assert!(Arc::ptr_eq(&prior.review, broad));
        self.click("Undo");
        assert!(self.work.pending.is_none());
        assert!(Arc::ptr_eq(&self.example("replay", "broad"), broad));
        self.visible("guest-control");
    }
}

fn label_center(shape: &Shape, label: &str) -> Option<Pos2> {
    match shape {
        Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.size() * 0.5),
        Shape::Vec(shapes) => shapes.iter().find_map(|s| label_center(s, label)),
        _ => None,
    }
}

#[test]
fn scale_route_is_distinct_from_compare_and_preserves_the_review() {
    let mut desktop = Desktop::open();
    let first = desktop.current();
    desktop.click(SCALE);
    assert!(desktop.work.take_scale());
    assert!(!desktop.work.take_scale());
    assert!(Arc::ptr_eq(&first, &desktop.current()));

    let chord = Modifiers::COMMAND | Modifiers::CTRL | Modifiers::SHIFT;
    let keys = [true, false].map(|pressed| Event::Key {
        key: Key::Num5,
        physical_key: Some(Key::Num5),
        pressed,
        repeat: false,
        modifiers: chord,
    });
    desktop.pass(Modifiers::NONE, keys.into(), true);
    assert!(desktop.work.take_scale());
    assert!(desktop.work.pending.is_none());
    desktop.click(BACK);
    assert!(!desktop.work.take_scale());
    assert!(Arc::ptr_eq(&first, &desktop.current()));
}

#[test]
fn installed_journey_incident_operation_and_compare_button() {
    let mut desktop = Desktop::open();
    for (key, kind) in [(Key::I, "incident"), (Key::P, "operation")] {
        let prior = desktop.current();
        desktop.ctrl(key);
        desktop.pending_over(&prior);
        let review = desktop.example(kind, examples(kind)[0].0);
        assert_ne!(prior.report().digest, review.report().digest);
    }
    let operation = desktop.current();
    desktop.click(BACK);
    assert!(Arc::ptr_eq(&desktop.current(), &operation));
    assert!(desktop.work.pending.is_none());
}

// Check exact retained rows, order, exclusions and envelope independently
// of the transformation functions. Both reduction and W-only keep ten rows.
fn check_replay(broad: &Review, result: &Review, removed: &[&str], x: Decision) {
    let mut expected: Value = serde_json::from_slice(broad.raw()).unwrap();
    let facts = expected["input"]["facts"].as_array_mut().unwrap();
    assert_eq!(facts.len(), 12);
    assert_eq!(facts[11]["realm"], "Z");
    facts.retain(|row| !removed.contains(&row["id"].as_str().unwrap()));
    assert_eq!(facts.len(), 12 - removed.len());
    assert_eq!(
        serde_json::from_slice::<Value>(result.raw()).unwrap(),
        expected
    );
    let assessment = &result.report().assessment;
    assert_eq!(assessment.decision, x);
    let comparison = if x == Decision::Hold {
        Decision::Hold
    } else {
        Decision::Clear
    };
    for (id, expected) in [
        ("x-isolation", x),
        ("guest-control", Decision::Clear),
        ("first-divergence", comparison),
    ] {
        let finding = assessment.findings.iter().find(|f| f.id == id).unwrap();
        assert_eq!(finding.decision, expected, "{id}");
    }
}

#[test]
fn replay_actions_preserve_scope_selection_and_undo_through_cancel() {
    let mut desktop = Desktop::open();
    desktop.click(heading("replay"));
    desktop.example("replay", "broad");
    // Exercise the example picker in both directions, including reloading
    // the broad case through the popup instead of relying on rail defaults.
    let title = |slug: &str| examples("replay").iter().find(|e| e.0 == slug).unwrap().1;
    for (from, to) in [("broad", "narrow"), ("narrow", "broad")] {
        let prior = desktop.current();
        desktop.click(title(from));
        desktop.click(title(to));
        desktop.pending_over(&prior);
        desktop.example("replay", to);
    }
    let broad = desktop.current();
    check_replay(&broad, &broad, &[], Decision::Block);
    desktop.visible("x-isolation");
    desktop.key(Key::F3, Modifiers::NONE);
    desktop.visible("guest-control");

    desktop.click(REDUCE);
    desktop.pending_over(&broad);
    let reduced = desktop.applied("replay", Origin::Minimized);
    check_replay(&broad, &reduced, &["11", "12"], Decision::Block);
    desktop.undo(&broad);

    desktop.click(WITHDRAW);
    desktop.click(W_ONLY);
    desktop.pending_over(&broad);
    let scoped = desktop.applied("replay", Origin::WithdrawnW);
    check_replay(&broad, &scoped, &["08", "11"], Decision::Hold);

    // Escape precedes the next poll even if the worker has already replied.
    // The cancelled read must replace neither the review nor its undo target.
    desktop.ctrl(Key::I);
    desktop.pending_over(&scoped);
    desktop.key(Key::Escape, Modifiers::NONE);
    desktop.wait();
    assert_eq!(
        desktop.work.notice.as_ref().unwrap().as_deref(),
        Ok("Review cancelled.")
    );
    desktop.visible("Review cancelled.");
    assert!(Arc::ptr_eq(&desktop.current(), &scoped));
    desktop.undo(&broad);

    desktop.click(WITHDRAW);
    desktop.click(ALL_REALMS);
    desktop.pending_over(&broad);
    let global = desktop.applied("replay", Origin::Withdrawn);
    check_replay(&broad, &global, &["08", "11", "12"], Decision::Hold);
    desktop.undo(&broad);
}

#[test]
fn full_file_and_expired_permission_remain_visible_together() {
    let mut desktop = Desktop::open();
    desktop.ctrl(Key::P);
    desktop.example("operation", "ribbon-table");
    desktop.visible("File rows  Clear     ·     File scope  Clear     ·     Scoped lane total  1");
    let title = |slug: &str| {
        examples("operation")
            .iter()
            .find(|x| x.0 == slug)
            .unwrap()
            .1
    };
    desktop.click(title("ribbon-table"));
    desktop.click(title("expired"));
    let review = desktop.example("operation", "expired");
    assert_eq!(review.report().assessment.decision, Decision::Block);
    desktop.visible(
        "File rows  Clear     ·     File scope  Block     ·     Scoped lane total  Unavailable",
    );
}

#[test]
fn installed_file_refusals_keep_the_review_and_show_only_safe_guidance() {
    use super::tasks::{FileAction, Request, refused_inputs};
    use std::{
        fs,
        io::Write,
        path::Path,
        time::{SystemTime, UNIX_EPOCH},
    };

    let mut desktop = Desktop::open();
    let prior = desktop.current();
    // Supply the file picker's selection. Every subsequent step, including
    // worker decoding, task delivery, repaint and dismissal, is the real one.
    let mut refuse = |action, path: &Path, guidance: &str| {
        desktop
            .work
            .start(&desktop.ctx, Request::File(action, path.to_owned()));
        desktop.pending_over(&prior);
        desktop.wait();
        assert!(Arc::ptr_eq(&desktop.current(), &prior));
        let notice = desktop.work.notice.as_ref().unwrap();
        assert_eq!(notice.as_ref().unwrap_err(), guidance);
        desktop.visible(&format!("{guidance} Previous review kept."));
        desktop.click("Dismiss");
        assert!(desktop.work.notice.is_none());
        assert!(Arc::ptr_eq(&desktop.current(), &prior));
    };
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = twin_runtime::input::private_temp()
        .join(format!("s4-refused-{}-{nonce}", std::process::id()));
    #[cfg(windows)]
    assert!(dir.starts_with(r"C:\"));
    fs::create_dir(&dir).unwrap();
    let write = |name: &str, bytes: &[u8]| {
        let path = dir.join(name);
        fs::File::create_new(&path)
            .unwrap()
            .write_all(bytes)
            .unwrap();
        path
    };
    for (bytes, expected) in refused_inputs() {
        let file = write("private-input.json", &bytes);
        refuse(FileAction::Open, &file, expected);
        assert_eq!(fs::read(&file).unwrap(), bytes);
        fs::remove_file(file).unwrap();
    }

    // Generate a fresh, checksum-consistent test receipt under a different
    // rule version. A changed checksum must not trigger migration advice.
    let mut older = prior.report().clone();
    older.version = "different-test-rules".into();
    let mut report = serde_json::to_vec(&older).unwrap();
    report.push(b'\n');
    let record = twin_extend::Record::new(&older, &report, None).unwrap();
    let mut ticket = serde_json::to_vec(&record).unwrap();
    ticket.push(b'\n');
    let files = [
        ("input.json", prior.raw()),
        ("report.json", report.as_slice()),
        ("record.json", ticket.as_slice()),
    ];
    for (name, bytes) in files {
        write(name, bytes);
    }
    refuse(
        FileAction::Reopen,
        &dir,
        "Open this saved record in its original app. To assess it here, open input.json and save a separate case.",
    );
    for (name, bytes) in files {
        let file = dir.join(name);
        assert_eq!(fs::read(&file).unwrap(), bytes);
        fs::remove_file(file).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}
