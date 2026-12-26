//! A task owns its selection from the instant the operator starts it. Only a
//! completed, uncancelled read can replace the screen's applied review.
use super::{Context, Origin};
use std::{
    io::ErrorKind,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, TryRecvError},
    },
    time::Duration,
};
use twin_runtime::extend::Review;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum FileAction {
    Open,
    Reopen,
    Save,
    Report,
    Verify,
    Input,
    Payload,
}

impl FileAction {
    pub(super) fn choose(self, kind: &str) -> Option<Request> {
        let picker = crate::picker();
        let path = match self {
            Self::Open => picker
                .set_title("Open a local S4 input on C:")
                .add_filter("S4 input", &["json"])
                .pick_file(),
            Self::Reopen => picker
                .set_title("Reopen a saved S4 case on C:")
                .pick_folder(),
            Self::Save => picker
                .set_title("Name a new case folder on C:")
                .set_file_name(format!("{kind}-case"))
                .save_file(),
            Self::Report => picker
                .set_title("Write a new report on C:")
                .add_filter("S4 report", &["json"])
                .set_file_name(format!("{kind}-report.json"))
                .save_file(),
            Self::Verify => picker
                .set_title("Check a report against this S4 review on C:")
                .add_filter("S4 report", &["json"])
                .pick_file(),
            Self::Input => picker
                .set_title("Write a new editable input on C:")
                .add_filter("S4 input", &["json"])
                .set_file_name(format!("{kind}-input.json"))
                .save_file(),
            Self::Payload => picker
                .set_title("Choose a synthetic payload on C:")
                .add_filter("Reader payload", &["txt", "jsonl"])
                .pick_file(),
        }?;
        Some(Request::File(self, path))
    }

    fn writes(self) -> bool {
        matches!(self, Self::Save | Self::Input | Self::Report)
    }

    fn refused(self) -> &'static str {
        match self {
            Self::Open => {
                "Input refused. Check the JSON fields against an editable S4 example and use a local file on C:."
            }
            Self::Reopen => {
                "Case unverified. Choose its original folder on C: with the matching input, report and record."
            }
            Self::Save => {
                "Save unconfirmed. Check the destination and choose a new case folder on C:."
            }
            Self::Report | Self::Input => {
                "Export unconfirmed. Check the destination and choose a new JSON file on C:."
            }
            Self::Verify => {
                "Report unverified. Choose the original exported JSON for this exact input and reader."
            }
            Self::Payload => {
                "Payload refused. Choose a permitted UTF-8 .txt or .jsonl training file on C:."
            }
        }
    }
}

pub(super) enum Request {
    Example(&'static str, &'static str),
    File(FileAction, PathBuf),
    Reduce(bool),
    WithdrawW,
}

pub(super) enum ResultView {
    Apply(Arc<Review>, Origin),
    Notice(&'static str),
}

impl Request {
    fn label(&self) -> &'static str {
        match self {
            Self::Example(..) => "Reading synthetic example",
            Self::File(action, _) => match action {
                FileAction::Open => "Checking local input",
                FileAction::Reopen => "Verifying saved case",
                FileAction::Save => "Saving new case",
                FileAction::Report => "Exporting report",
                FileAction::Verify => "Comparing report bytes",
                FileAction::Input => "Writing editable input",
                FileAction::Payload => "Checking the replacement payload",
            },
            Self::Reduce(false) => "Minimizing the replay",
            Self::Reduce(true) => "Replaying without candidate H in every realm",
            Self::WithdrawW => "Replaying without candidate H in W",
        }
    }

    // Neither filesystem paths nor untrusted data from a parser error should
    // escape into the public status strip. Only controlled diagnostics do.
    fn diagnostic(&self, error: &anyhow::Error) -> String {
        if let Self::File(action, _) = self {
            // The reader can reject a file for many reasons, including ones
            // that quote user values. Only its structured guidance is public.
            if matches!(action, FileAction::Open | FileAction::Reopen)
                && let Some(rejection) = error.downcast_ref::<twin_extend::Rejected>()
            {
                return rejection
                    .file_guidance()
                    .unwrap_or_else(|| action.refused().into());
            }
            if action.writes()
                && matches!(
                    error.to_string().as_str(),
                    "choose a fresh file" | "destination already exists"
                )
            {
                return "Destination already exists. Choose a new name to keep both copies.".into();
            }
            if *action == FileAction::Verify
                && error.to_string() == "report differs from the re-evaluated input"
            {
                return "Report differs from this review. Check the input, reader and reported bytes.".into();
            }
            if let Some(e) = error.downcast_ref::<std::io::Error>() {
                match e.kind() {
                    ErrorKind::AlreadyExists if action.writes() => {
                        return "Destination already exists. Choose a new name to keep both copies."
                            .into();
                    }
                    ErrorKind::PermissionDenied => {
                        return "Access denied. Choose a permitted local location on C:.".into();
                    }
                    ErrorKind::NotFound => {
                        return "A required file or folder is missing. Check the selection on C:."
                            .into();
                    }
                    _ => {}
                }
            }
            if *action == FileAction::Open
                && let Some(e) = error.downcast_ref::<serde_json::Error>()
                && e.line() > 0
            {
                return format!(
                    "Input refused near line {}, column {}. Compare the JSON with an editable S4 example.",
                    e.line(),
                    e.column()
                );
            }
            return action.refused().into();
        }
        match self {
            Self::Reduce(_) | Self::WithdrawW => "Replay unavailable. Use a reproducible broad failure with the required control evidence.".into(),
            _ => "Example unavailable. Check the installed local reader and retry the study.".into(),
        }
    }

    fn perform(&self, source: Option<&Review>, stop: &AtomicBool) -> anyhow::Result<ResultView> {
        use ResultView::{Apply, Notice};
        let pinned = || source.ok_or_else(|| anyhow::anyhow!("No applied S4 review"));
        Ok(match self {
            Self::Example(kind, slug) => Apply(
                Arc::new(Review::example(kind, slug, stop)?),
                Origin::Example(slug),
            ),
            Self::File(action, path) => match action {
                FileAction::Open => Apply(Arc::new(Review::open(path, stop)?), Origin::Input),
                FileAction::Reopen => {
                    Apply(Arc::new(Review::reopen(path, stop)?), Origin::Reopened)
                }
                FileAction::Save => {
                    pinned()?.save(path, stop)?;
                    Notice("Case saved. Choose Reopen case to check the saved folder.")
                }
                FileAction::Report => {
                    pinned()?.export(path, stop)?;
                    Notice("Report exported. Use Save case to keep the input and record together.")
                }
                FileAction::Verify => {
                    pinned()?.verify_report(path, stop)?;
                    Notice("Report bytes match this review. Source authority remains unverified.")
                }
                FileAction::Input => {
                    pinned()?.write_input(path, stop)?;
                    Notice("Editable input written. Use Open input to review a changed copy.")
                }
                FileAction::Payload => Apply(
                    Arc::new(pinned()?.replace_payload(path, stop)?),
                    Origin::Payload,
                ),
            },
            Self::WithdrawW => Apply(
                Arc::new(pinned()?.withdraw_realm(stop)?),
                Origin::WithdrawnW,
            ),
            Self::Reduce(withdraw) => Apply(
                Arc::new(pinned()?.reduce(*withdraw, stop)?),
                if *withdraw {
                    Origin::Withdrawn
                } else {
                    Origin::Minimized
                },
            ),
        })
    }
}

pub(super) struct Task {
    pub(super) label: &'static str,
    pub(super) writing: bool,
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<ResultView, String>>,
}

impl Task {
    pub(super) fn start(
        ctx: &Context,
        request: Request,
        source: Option<Arc<Review>>,
    ) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let repaint = ctx.clone();
        let label = request.label();
        let writing = matches!(&request, Request::File(action, _) if action.writes());
        std::thread::Builder::new()
            .name("S4-local-review".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let result = request
                    .perform(source.as_deref(), &flag)
                    .map_err(|error| request.diagnostic(&error));
                let _ = tx.send(result);
                repaint.request_repaint();
            })
            .map_err(|_| "Could not start the local reader. Retry the operation.".to_string())?;
        ctx.request_repaint();
        Ok(Self {
            label,
            writing,
            stop,
            rx,
        })
    }

    pub(super) fn cancelling(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub(super) fn cancel(&self) {
        if !self.writing {
            self.stop.store(true, Ordering::Release);
        }
    }

    pub(super) fn poll(&self, ctx: &Context) -> Option<Result<ResultView, String>> {
        let result = match self.rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(75));
                return None;
            }
            Err(TryRecvError::Disconnected) if self.writing => {
                Err("Write interrupted. Check the destination before retrying.".into())
            }
            Err(TryRecvError::Disconnected) => {
                Err("Review interrupted. Retry the operation.".into())
            }
        };
        Some(if self.cancelling() {
            Ok(ResultView::Notice("Review cancelled."))
        } else {
            result
        })
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.cancel();
    }
}

// Identical invalid files exercise both the wire decoder and the installed
// worker. Expected messages are independent of the guidance formatter.
#[cfg(test)]
pub(super) fn refused_inputs() -> [(Vec<u8>, &'static str); 2] {
    let edit = |kind: &str, slug: &str, pointer: &str, value: String| {
        let bytes = twin_extend::make_example(kind, slug).unwrap();
        let mut input: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        *input.pointer_mut(pointer).unwrap() = value.into();
        serde_json::to_vec(&input).unwrap()
    };
    [
        (
            edit(
                "demand",
                "shared-cap",
                "/input/checks/0/service",
                "é".repeat(26),
            ),
            "/input/checks/0/service contains 52 bytes. Use 1 to 48 ASCII letters, digits, dots, underscores or hyphens.",
        ),
        (
            edit(
                "platform",
                "draining-replacement",
                "/input/study/workload/slices/1/endpoints/0/address",
                "239.10.0.1".into(),
            ),
            "/input/study/workload/slices/1/endpoints/0/address must be a unicast IP address. Use null for a missing observation.",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::Workspace;
    use super::*;
    use eframe::egui::{
        Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape,
        ViewportCommand, ViewportEvent, ViewportId, vec2,
    };

    // Drive the normal workspace and task receiver, controlling only the
    // completion time. No installed reader, worker process or file is needed.
    struct Harness {
        ctx: Context,
        view: Workspace,
        tx: mpsc::SyncSender<Result<ResultView, String>>,
        time: f64,
    }

    impl Harness {
        fn new(writing: bool) -> Self {
            let ctx = Context::default();
            crate::paint::configure(&ctx);
            let (tx, rx) = mpsc::sync_channel(1);
            let view = Workspace {
                started: true,
                to_scale: false,
                current: None,
                previous: None,
                pending: Some(Task {
                    label: "Pending operation",
                    writing,
                    stop: Arc::new(AtomicBool::new(false)),
                    rx,
                }),
                notice: None,
                #[cfg(feature = "capture")]
                capture: None,
            };
            Self {
                ctx,
                view,
                tx,
                time: 0.,
            }
        }

        fn finish(&self) {
            assert!(self.tx.send(Ok(ResultView::Notice("Completed"))).is_ok());
        }

        fn frame(&mut self, events: Vec<Event>, close: bool) -> FullOutput {
            self.time += 1. / 60.;
            let mut input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1030., 690.))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            if close {
                input
                    .viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .events
                    .push(ViewportEvent::Close);
            }
            self.ctx.run(input, |ctx| assert!(!self.view.show(ctx)))
        }

        fn pointer(&mut self, pos: Pos2, pressed: bool) {
            self.frame(
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
                false,
            );
        }

        fn assert_notice(&mut self, expected: &str) {
            assert!(self.view.pending.is_none());
            assert_eq!(self.view.notice.as_ref().unwrap().as_deref(), Ok(expected));
            let output = self.frame(vec![], false);
            assert!(find_text(&output, expected).is_some());
            assert!(find_text(&output, "Pending operation").is_none());
            let dismiss = find_text(&output, "Dismiss").expect("visible dismissal control");
            let retry = find_text(&output, "Choose a local study").expect("retry below notice");
            assert!(dismiss.y < retry.y && retry.y < 200.);
            self.pointer(dismiss, true);
            self.pointer(dismiss, false);
            assert!(self.view.notice.is_none());
            let settled = self.frame(vec![], false);
            assert!(find_text(&settled, "Dismiss").is_none());
            assert!(find_text(&settled, "Choose a local study").is_some());
        }
    }

    // Read the painted label to target the real widget across font and DPI
    // differences. Do not invoke the button's handler from the test.
    fn find_text(output: &FullOutput, label: &str) -> Option<Pos2> {
        fn in_shape(shape: &Shape, label: &str) -> Option<Pos2> {
            match shape {
                Shape::Text(text) if text.galley.text() == label => {
                    Some(text.pos + text.galley.size() * 0.5)
                }
                Shape::Vec(shapes) => shapes.iter().find_map(|s| in_shape(s, label)),
                _ => None,
            }
        }
        output.shapes.iter().find_map(|s| in_shape(&s.shape, label))
    }

    fn escape() -> Event {
        Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn cancel_release_wins_over_a_result_queued_after_press() {
        for intervening_frame in [false, true] {
            let mut h = Harness::new(false);
            let cancel = find_text(&h.frame(vec![], false), "Cancel  ·  Esc").unwrap();
            h.pointer(cancel, true);
            h.finish();
            if intervening_frame {
                let held = h.frame(vec![], false);
                assert!(h.view.pending.is_some());
                assert!(find_text(&held, "Cancel  ·  Esc").is_some());
            }
            h.pointer(cancel, false);
            h.assert_notice("Review cancelled.");
        }
    }

    #[test]
    fn escape_beats_queued_completion_even_during_a_cancel_press() {
        for pressed in [false, true] {
            let mut h = Harness::new(false);
            let cancel = find_text(&h.frame(vec![], false), "Cancel  ·  Esc").unwrap();
            if pressed {
                h.pointer(cancel, true);
            }
            h.finish();
            h.frame(vec![escape()], false);
            assert!(h.view.pending.is_none());
            if pressed {
                h.pointer(cancel, false);
            }
            h.assert_notice("Review cancelled.");
        }
    }

    #[test]
    fn unrelated_press_drag_and_expired_click_cannot_hold_a_ready_review() {
        for mode in ["unrelated", "drag", "expired"] {
            let mut h = Harness::new(false);
            let cancel = find_text(&h.frame(vec![], false), "Cancel  ·  Esc").unwrap();
            let other = Pos2::new(7., 7.);
            h.pointer(if mode == "unrelated" { other } else { cancel }, true);
            h.finish();
            let events = match mode {
                "drag" => vec![Event::PointerMoved(other)],
                "expired" => {
                    h.time += 3.;
                    vec![]
                }
                _ => vec![],
            };
            h.frame(events, false);
            assert!(h.view.pending.is_none(), "{mode}");
            h.pointer(other, false);
            h.assert_notice("Completed");
        }
    }

    #[test]
    fn pending_write_resists_escape_and_close_through_completion() {
        let mut h = Harness::new(true);
        let banner = h.frame(vec![], false);
        assert!(find_text(&banner, "Cancel  ·  Esc").is_none());
        let stop = h.view.pending.as_ref().unwrap().stop.clone();
        h.finish();
        let output = h.frame(vec![escape()], true);
        assert!(
            output.viewport_output[&ViewportId::ROOT]
                .commands
                .iter()
                .any(|command| matches!(command, ViewportCommand::CancelClose))
        );
        assert!(!stop.load(Ordering::Acquire));
        h.assert_notice("Completed");
    }

    #[test]
    fn late_completion_cannot_escape_cancellation_and_writes_resist_cancel() {
        let ctx = Context::default();
        for writing in [false, true] {
            let (tx, rx) = mpsc::sync_channel(1);
            let task = Task {
                label: "test",
                writing,
                stop: Arc::new(AtomicBool::new(false)),
                rx,
            };
            assert!(tx.send(Ok(ResultView::Notice("complete"))).is_ok());
            task.cancel();
            let Some(Ok(ResultView::Notice(message))) = task.poll(&ctx) else {
                panic!()
            };
            assert_eq!(
                message,
                if writing {
                    "complete"
                } else {
                    "Review cancelled."
                }
            );
        }
    }

    fn rejection(bytes: &[u8]) -> anyhow::Error {
        let packet = twin_extend::request(bytes, twin_extend::Mode::Inspect, &[]).unwrap();
        let reply = twin_extend::receive(&packet).unwrap();
        let error = twin_extend::unpack(&reply).unwrap_err();
        assert!(error.is::<twin_extend::Rejected>());
        error
    }

    #[test]
    fn only_typed_file_refusals_on_open_and_reopen_can_give_guidance() {
        for (bytes, expected) in refused_inputs() {
            let error = rejection(&bytes);
            let imitation = anyhow::Error::msg(error.to_string());
            let wrapped = error.context(r"private context C:\private\case.json");
            for action in [
                FileAction::Open,
                FileAction::Reopen,
                FileAction::Save,
                FileAction::Report,
                FileAction::Verify,
                FileAction::Input,
                FileAction::Payload,
            ] {
                let request = Request::File(action, r"C:\private\case.json".into());
                let allowed = matches!(action, FileAction::Open | FileAction::Reopen);
                assert_eq!(
                    request.diagnostic(&wrapped),
                    if allowed { expected } else { action.refused() }
                );
                assert_eq!(request.diagnostic(&imitation), action.refused());
            }
        }
    }

    #[test]
    fn an_unlisted_reader_refusal_cannot_disclose_a_check_identifier() {
        let bytes = twin_extend::make_example("demand", "shared-cap").unwrap();
        let mut input: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        input["input"]["checks"][0]["id"] = "private-check".into();
        input["input"]["checks"][0]["memory"] = 0.into();
        let error = rejection(&serde_json::to_vec(&input).unwrap());
        for action in [FileAction::Open, FileAction::Reopen] {
            let request = Request::File(action, r"C:\private\case.json".into());
            assert_eq!(request.diagnostic(&error), action.refused());
        }
    }

    #[test]
    fn file_guidance_fits_beside_dismiss_at_the_minimum_window_size() {
        for (bytes, expected) in refused_inputs() {
            let request = Request::File(FileAction::Open, PathBuf::new());
            let mut h = Harness::new(false);
            let message = request.diagnostic(&rejection(&bytes));
            assert!(h.tx.send(Err(message)).is_ok());
            h.frame(vec![], false);
            let output = h.frame(vec![], false);
            let dismiss = find_text(&output, "Dismiss").unwrap();
            let retry = find_text(&output, "Choose a local study").unwrap();
            let (clip, text) = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.text() == expected => Some((s.clip_rect, t)),
                    _ => None,
                })
                .expect("full guidance in the settled banner");
            let bounds = Rect::from_min_size(text.pos, text.galley.size());
            assert!(!text.galley.elided && clip.contains_rect(bounds));
            assert!(bounds.right() < dismiss.x && bounds.bottom() < retry.y);
            h.pointer(dismiss, true);
            h.pointer(dismiss, false);
            assert!(h.view.notice.is_none());
        }
    }

    #[test]
    fn file_diagnostics_never_include_raw_path_or_parameter_values() {
        let request = Request::File(FileAction::Open, PathBuf::new());
        let error = anyhow::anyhow!(r"C:\private\input.json contains user-controlled text");
        let diagnostic = request.diagnostic(&error);
        assert!(!diagnostic.contains("private"));
        assert!(!diagnostic.contains("user-controlled"));
    }
}
