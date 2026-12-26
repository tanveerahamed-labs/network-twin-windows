//! One in-process job at a time. No path, parser text or rejected byte can
//! become a status message. An admitted review and its input travel together.
use super::{Context, Grade, KINDS, Review};
use std::sync::{
    Arc,
    mpsc::{self, TryRecvError},
};
use std::time::Duration;
use twin_runtime::scale_io;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Origin {
    Example(&'static str),
    Local,
    Edited,
}

pub(super) struct Case {
    pub kind: &'static str,
    pub origin: Origin,
    pub input: String,
    pub review: Review,
}

// Allow-list only the public explanation. There is intentionally no Case,
// raw input, path, ID, anchor, digest, report, or editable copy on this path.
pub(super) struct Refusal {
    pub kind: &'static str,
    pub grade: Grade,
    pub title: String,
    pub summary: String,
    pub next: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum File {
    Save,
    Export,
    Verify,
}

pub(super) enum Request {
    Example(&'static str, &'static str),
    Open,
    Evaluate(String),
    File(File, Arc<Case>),
}

pub(super) enum Reply {
    Applied(Arc<Case>),
    Withheld(Refusal),
    Cancelled,
    Notice(&'static str),
}

pub(super) type Outcome = Result<Reply, String>;

const REFUSED: &str = "Input refused. Check the study name, JSON fields and ranges against an example. Use only synthetic data.";
const INCOMPLETE: &str = "Review unavailable. No result was applied. Try a built-in example.";
const SAVE_FAILED: &str = "Write unconfirmed. Choose a new .json name in a permitted local folder on C:. Existing files cannot be replaced.";
const CHECK_FAILED: &str =
    "Report unverified. Choose the exact exported .json file on C: for this input and review.";

pub(super) fn evaluate(bytes: Vec<u8>, origin: Origin) -> Outcome {
    if bytes.is_empty() || bytes.len() > twin_scale::MAX_INPUT {
        return Err("Use a nonempty JSON profile of at most 1,048,576 bytes.".into());
    }
    let review = twin_scale::review(&bytes).map_err(|error| {
        if let Some(e) = error.downcast_ref::<serde_json::Error>()
            && e.line() > 0
        {
            return format!(
                "Input refused near line {}, column {}. Check the syntax, field names and value types.",
                e.line(), e.column()
            );
        }
        REFUSED.to_owned()
    })?;
    let kind = KINDS
        .iter()
        .copied()
        .find(|&k| k == review.study.kind)
        .ok_or(INCOMPLETE)?;
    if review.withheld() {
        let study = review.study;
        return Ok(Reply::Withheld(Refusal {
            kind,
            grade: study.grade,
            title: study.title,
            summary: study.summary,
            next: study.next,
        }));
    }
    let input = String::from_utf8(bytes).map_err(|_| REFUSED)?;
    Ok(Reply::Applied(Arc::new(Case {
        kind,
        origin,
        input,
        review,
    })))
}

impl File {
    fn run(self, case: &Case) -> Outcome {
        if case.review.withheld() {
            return Err("File action unavailable for this review.".into());
        }
        let picker = crate::picker().add_filter("JSON", &["json"]);
        let path = match self {
            Self::Save => picker
                .set_title("Save a new synthetic input on C:")
                .set_file_name(format!("{}-input.json", case.kind))
                .save_file(),
            Self::Export => picker
                .set_title("Export a new study report on C:")
                .set_file_name(format!("{}-report.json", case.kind))
                .save_file(),
            Self::Verify => picker
                .set_title("Compare an exported report on C: with this review")
                .pick_file(),
        };
        let Some(path) = path else {
            return Ok(Reply::Cancelled);
        };
        match self {
            Self::Save => {
                scale_io::write_new(&path, case.input.as_bytes()).map_err(|_| SAVE_FAILED)?;
                Ok(Reply::Notice(
                    "Saved the reviewed input. Open input can replay this exact JSON.",
                ))
            }
            Self::Export => {
                let report = twin_scale::report_bytes(&case.review).map_err(|_| SAVE_FAILED)?;
                scale_io::write_new(&path, &report).map_err(|_| SAVE_FAILED)?;
                Ok(Reply::Notice(
                    "Report exported. Verify report compares it byte for byte.",
                ))
            }
            Self::Verify => {
                let report = twin_scale::report_bytes(&case.review).map_err(|_| CHECK_FAILED)?;
                scale_io::verify(&path, &report).map_err(|_| CHECK_FAILED)?;
                Ok(Reply::Notice(
                    "Report bytes match this review. External authority remains unverified.",
                ))
            }
        }
    }
}

impl Request {
    fn run(self) -> Outcome {
        match self {
            Self::Example(kind, slug) => {
                let bytes = twin_scale::example(kind, slug).map_err(|_| INCOMPLETE)?;
                evaluate(bytes, Origin::Example(slug))
            }
            Self::Open => {
                let Some(path) = crate::picker()
                    .set_title("Open a synthetic S5 input on C:")
                    .add_filter("S5 JSON input", &["json"])
                    .pick_file()
                else {
                    return Ok(Reply::Cancelled);
                };
                let bytes = scale_io::read_input(&path).map_err(
                    |_| "Could not read the input. Choose a permitted local .json file on C:.",
                )?;
                evaluate(bytes, Origin::Local)
            }
            Self::Evaluate(input) => evaluate(input.into_bytes(), Origin::Edited),
            Self::File(action, case) => action.run(&case),
        }
    }
}

pub(super) struct Task {
    pub label: &'static str,
    pub writing: bool,
    pub opening: bool,
    rx: mpsc::Receiver<Outcome>,
}

impl Task {
    pub(super) fn start(ctx: &Context, request: Request) -> Result<Self, String> {
        let label = match &request {
            Request::Example(..) => "Evaluating the example",
            Request::Evaluate(_) => "Evaluating your draft",
            Request::Open => "Opening a local input",
            Request::File(File::Save, _) => "Saving the reviewed input",
            Request::File(File::Export, _) => "Exporting this report",
            Request::File(File::Verify, _) => "Checking the report bytes",
        };
        let writing = matches!(&request, Request::File(File::Save | File::Export, _));
        let opening = matches!(&request, Request::Open);
        let (tx, rx) = mpsc::sync_channel(1);
        let wake = ctx.clone();
        std::thread::Builder::new()
            .name("S5-local-study".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let result = request.run();
                let _ = tx.send(result);
                wake.request_repaint();
            })
            .map_err(|_| "Could not start the local study. Retry the action.".to_owned())?;
        ctx.request_repaint();
        Ok(Self {
            label,
            writing,
            opening,
            rx,
        })
    }

    pub(super) fn poll(&self, ctx: &Context) -> Option<Outcome> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                None
            }
            Err(TryRecvError::Disconnected) => Some(Err(if self.writing {
                SAVE_FAILED
            } else {
                "Operation interrupted. No new result was confirmed."
            }
            .into())),
        }
    }
}
