//! Windows desktop. All verdicts and work counts come from the same Draft as the CLI.
#![forbid(unsafe_code)]
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
use anyhow::Context as _;
use eframe::egui::{self, *};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};
use twin_core::{
    reason::{Field, Inspection, Mode, State},
    wire::Form,
    *,
};
use twin_runtime::{
    Draft, Selection, exchange,
    store::{Bookmark, Catalog, Entry},
};
mod accessibility;
#[cfg(feature = "capture")]
mod capture;
mod compare;
mod explain;
mod extend;
#[cfg(windows)]
mod graphics;
mod menus;
mod paint;
mod plain;
mod scale;
#[cfg(feature = "capture")]
mod scale_capture;
mod tools;
mod verified;
#[cfg(feature = "capture")]
use capture::Capture;
use paint::*;

const PRODUCT: &str = "Network Twin";
#[derive(Clone, Copy, Eq, PartialEq)]
enum Page {
    Inspect,
    Sources,
    History,
    Share,
}
#[derive(Clone)]
enum Job {
    Plain(PathBuf, bool),
    Archive(Arc<twin_runtime::text_capture::Capture>, PathBuf),
    Example(u16),
    Folder(PathBuf, Mode),
    Saved(PathBuf, i64, Audience, String),
    History(PathBuf, Audience),
    Save(Draft, PathBuf, Bookmark),
    Export(Draft, PathBuf),
    Compare(PathBuf),
    Issue(Draft, PathBuf, Option<PathBuf>),
}
struct Resume {
    path: PathBuf,
    id: i64,
    bookmark: Option<Bookmark>,
    rows: Vec<Entry>,
}
enum Return {
    Plain(Arc<twin_runtime::text_capture::Capture>),
    View(Draft, String, Option<Resume>),
    History(Vec<Entry>, PathBuf, Audience),
    Saved(String, PathBuf, i64, Vec<Entry>, String),
    Notice(String),
}
#[derive(Debug, PartialEq, Eq)]
struct ActiveRecord {
    catalog: PathBuf,
    scope: Audience,
    id: i64,
    identity: String,
}
impl ActiveRecord {
    fn matches(&self, path: Option<&PathBuf>, scope: Audience, entry: &Entry) -> bool {
        path == Some(&self.catalog)
            && self.scope == scope
            && entry.id == self.id
            && entry.identity == self.identity
    }
}
/// The unfiltered ledger is already indexed by physical line, including
/// rejected rows. Only a search needs an explicit list of ordinals.
enum RowIndex {
    All(usize),
    Filtered(Vec<u32>),
}

impl RowIndex {
    fn len(&self) -> usize {
        match self {
            Self::All(len) => *len,
            Self::Filtered(rows) => rows.len(),
        }
    }

    fn contains(&self, ordinal: u32) -> bool {
        match self {
            Self::All(len) => ordinal != 0 && ordinal as usize <= *len,
            Self::Filtered(rows) => rows.binary_search(&ordinal).is_ok(),
        }
    }

    fn ordinal(&self, index: usize) -> u32 {
        match self {
            Self::All(_) => index as u32 + 1,
            Self::Filtered(rows) => rows[index],
        }
    }
}

/// Keep row ordinals tied to the applied root, so scrolling doesn't rescan every source line.
struct Matches {
    root: String,
    role: Role,
    query: String,
    indices: RowIndex,
}
impl Matches {
    fn collect(d: &Draft, role: Role, query: &str) -> Self {
        let sheet = &d.view().sources[&role];
        let mut matches = Self {
            root: d.view().identity.clone(),
            role,
            query: query.into(),
            indices: RowIndex::All(sheet.lines.len()),
        };
        if query.is_empty() {
            return matches;
        }
        let data = &d.files()[&role];
        let id_prefix = format!("{role}-");
        let mut indices = Vec::new();
        for (i, l) in sheet.lines.iter().enumerate() {
            let n = i as u32 + 1;
            let bytes = &data[l.line.start as usize..l.line.end as usize];
            if bytes
                .windows(query.len())
                .any(|part| part.eq_ignore_ascii_case(query.as_bytes()))
                || format!("{id_prefix}{n}").contains(query)
            {
                indices.push(n)
            }
        }
        matches.indices = RowIndex::Filtered(indices);
        matches
    }
}
struct Work {
    target: Option<String>,
    source: Option<PathBuf>,
    epoch: u64,
    cancel: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Result<Return, String>>,
    label: &'static str,
    cancellable: bool,
}
fn perform(task: Job, stop: &AtomicBool) -> Result<Return, String> {
    let go = || -> anyhow::Result<Return> {
        Ok(match task {
            Job::Plain(path, reopen) => {
                let capture = if reopen {
                    twin_runtime::text_capture::reopen(&path, stop)?
                } else {
                    twin_runtime::text_capture::preview(&path, stop)?
                };
                Return::Plain(Arc::new(capture))
            }
            Job::Archive(data, path) => {
                twin_runtime::text_capture::archive(&data, &path)?;
                Return::Notice("Archived the unbound text and its original line ranges.".into())
            }
            Job::Example(n) => {
                Return::View(Draft::example(n, stop)?, format!("Exercise X{n:02}"), None)
            }
            Job::Folder(path, mode) => {
                let d = Draft::open(&path, mode, stop)?;
                anyhow::ensure!(
                    !matches!(mode, Mode::Card(exercise::F25))
                        || d.view().public_case == Some(exercise::F25),
                    "F25 requires the exact independent 25 MiB source card."
                );
                anyhow::ensure!(
                    d.view().sources.values().any(|s| s.unbound.is_none()),
                    "No recognized source. Check headers or use operator mode to inspect changed files."
                );
                let title = match mode {
                    Mode::Files => "File statements".to_owned(),
                    Mode::Card(n) if d.view().public_case == Some(n) => {
                        format!("Training · X{n:02}")
                    }
                    Mode::Card(n) => format!("X{n:02} comparison · changed input"),
                    Mode::MatchedOnly => "Matched only".to_owned(),
                };
                Return::View(d, title, None)
            }
            Job::Saved(db, id, aud, expected) => {
                let cat = Catalog::open(&db, aud, false)?;
                let (_, draft) = cat.reopen(Some(id), stop)?;
                anyhow::ensure!(
                    draft.view().identity == expected,
                    "Catalog changed since selection. Refresh History and select the revision again."
                );
                let mark = cat.bookmark(id, &draft)?;
                Return::View(
                    draft,
                    format!("Saved revision {id}"),
                    Some(Resume {
                        path: db,
                        id,
                        bookmark: mark,
                        rows: cat.entries()?,
                    }),
                )
            }
            Job::History(db, scope) => {
                Return::History(Catalog::open(&db, scope, false)?.entries()?, db, scope)
            }
            Job::Save(d, path, mark) => {
                let mut cat = Catalog::open(&path, d.view().scope, true)?;
                let result = cat.save_view(&d, Some(&mark), stop)?;
                Return::Saved(
                    format!(
                        "{} revision {}. Reopen it from History.",
                        if result.repeated {
                            "Refreshed selection for"
                        } else {
                            "Saved as"
                        },
                        result.id
                    ),
                    path,
                    result.id,
                    cat.entries()?,
                    mark.fingerprint()?,
                )
            }
            Job::Issue(d, path, profile) => {
                let id = d
                    .view()
                    .public_case
                    .context("signed practice requires a recognized exercise")?;
                let root = verified::base_dir().join("examples");
                let (approval, authority) = if id == exercise::F25 {
                    let base = root.join("f25-approval/derived");
                    (base.clone(), base.join("authority"))
                } else {
                    let label = match id {
                        1 => "x01-derived",
                        5 => "x05-closed",
                        10 => "x10-limited",
                        13 => "x13-open",
                        21 => "x21-derived",
                        212 => "x212-derived",
                        _ => anyhow::bail!("exercise authorization unavailable"),
                    };
                    let base = root.join("t1").join(label);
                    (base.join("bundle"), base.join("authority"))
                };
                let profile = verified::checked_profile(profile.as_deref())?;
                let request = twin_runtime::replay::Request {
                    bundle: &approval,
                    authority: &authority,
                    profile: &profile,
                    scope: d.view().scope,
                    form: Form::Derived,
                    workers: 4,
                };
                let manifest = exchange::handoff(&d, request, &path, stop)?;
                Return::Notice(format!(
                    "Signed training handoff reopened and checked · {}",
                    &manifest[..16]
                ))
            }
            Job::Export(d, path) => {
                let limited = d.limited(stop)?;
                exchange::export(&limited, Form::Derived, &path)?;
                exchange::compare_example(&path, 10, Form::Derived, stop).map_err(|_| {
                    anyhow::anyhow!("Folder written but readback failed. Handoff incomplete.")
                })?;
                Return::Notice(
                    "Limited example written and checked. Unsigned training data only.".into(),
                )
            }
            Job::Compare(p) => Return::View(
                exchange::compare_example(&p, 10, Form::Derived, stop)?,
                "Compared · X10".into(),
                None,
            ),
        })
    };
    go().map_err(|e| format!("{e:#}"))
}
const CASES: &[(u16, &str)] = &[
    (1, "Complete inventory"),
    (2, "Missing workload"),
    (3, "No owner record"),
    (4, "No membership list"),
    (5, "Witnessed empty pool"),
    (6, "Partial membership"),
    (7, "Unbound observation"),
    (8, "Late workload source"),
    (10, "Limited view"),
    (12, "Duplicate member"),
    (13, "No closure witness"),
    (18, "Malformed row"),
    (19, "Duplicate observation"),
    (20, "Port mismatch"),
    (201, "Mixed event evidence"),
    (23, "Ambiguous member IDs"),
    (24, "Competing mappings"),
    (25, "Ambiguous output"),
    (21, "Duplicate classification"),
    (212, "Syntax classification"),
    (26, "Boundary at 10:00"),
    (2501, "25 MiB event exercise"),
];
/// Bound bursts without repeatedly polling the graphics driver on a single CPU.
/// This never initiates a repaint. One egui frame can contain multiple passes.
#[derive(Default)]
struct FrameCadence {
    started: Option<(u64, std::time::Instant)>,
}
impl FrameCadence {
    const PERIOD: Duration = Duration::from_nanos(16_666_667);

    fn remaining(&self, frame: u64, now: std::time::Instant) -> Option<Duration> {
        match self.started {
            Some((id, _)) if id == frame => None,
            Some((_, at)) => Some(Self::PERIOD.saturating_sub(now.saturating_duration_since(at))),
            None => Some(Duration::ZERO),
        }
    }

    fn begin(&mut self, frame: u64) {
        let Some(left) = self.remaining(frame, std::time::Instant::now()) else {
            return;
        };
        if !left.is_zero() {
            std::thread::sleep(left);
        }
        self.started = Some((frame, std::time::Instant::now()));
    }
}

fn use_frame_cadence(single: bool, force_vsync: bool) -> bool {
    single && !force_vsync
}
struct App {
    cadence: Option<FrameCadence>,
    viewer: verified::Viewer,
    desk: explain::Desk,
    comparison: compare::Workspace,
    extension: extend::Workspace,
    scale: scale::Workspace,
    scaling: bool,
    #[cfg(feature = "capture")]
    scale_capture: Option<scale_capture::Capture>,
    extending: bool,
    plain: Option<plain::Plain>,
    page: Page,
    applied: Option<Draft>,
    matches: Option<Matches>,
    display: String,
    selection: Selection,
    work: Option<Work>,
    replacement: Option<u16>,
    status: Option<(String, bool)>,
    field: &'static str,
    focus: Option<(Role, u32)>,
    role: Role,
    filter: String,
    event_offset: usize,
    notes: twin_runtime::store::Notes,
    note_drafts: std::collections::BTreeMap<String, twin_runtime::store::Notes>,
    notes_dirty: bool,
    previous_selection: Option<String>,
    example: u16,
    training: Mode,
    catalog: Option<PathBuf>,
    record: Option<ActiveRecord>,
    failed: Option<String>,
    member: Option<Member>,
    entries: Vec<Entry>,
    history_scope: Audience,
    folder: Option<PathBuf>,
    open_dialog: bool,
    #[cfg(feature = "capture")]
    capture: Capture,
}
impl App {
    fn start(cc: &eframe::CreationContext<'_>, paced: bool) -> Self {
        configure(&cc.egui_ctx);
        let limited = std::env::args_os().skip(1).any(|a| a == "--reader2");
        let mut a = Self {
            cadence: paced.then(FrameCadence::default),
            viewer: verified::Viewer::new(limited),
            desk: explain::Desk::new(),
            comparison: compare::Workspace::new(),
            extension: extend::Workspace::new(),
            scale: scale::Workspace::new(),
            scaling: false,
            #[cfg(feature = "capture")]
            scale_capture: None,
            extending: false,
            plain: None,
            page: Page::Inspect,
            applied: None,
            matches: None,
            display: String::new(),
            selection: Selection::default(),
            work: None,
            replacement: None,
            status: None,
            field: "members",
            focus: None,
            role: Role::L1,
            filter: String::new(),
            event_offset: 0,
            notes: Default::default(),
            note_drafts: Default::default(),
            notes_dirty: false,
            previous_selection: None,
            example: 1,
            training: Mode::Files,
            catalog: None,
            record: None,
            failed: None,
            member: None,
            entries: vec![],
            history_scope: Audience::Full,
            folder: None,
            open_dialog: false,
            #[cfg(feature = "capture")]
            capture: Capture::new(),
        };
        #[cfg(feature = "capture")]
        if let Some(n) = a.capture.case {
            a.example = n
        }
        if limited {
            a.viewer.sample(
                &cc.egui_ctx,
                "x10-limited",
                Audience::Limited,
                Form::Derived,
            );
            return a;
        }
        #[cfg(feature = "capture")]
        if a.capture.case.is_some() {
            let name = std::env::var("S1_CAPTURE_VIEW").unwrap_or_default();
            if name == "plain" {
                let dir = std::env::current_dir().unwrap();
                assert_eq!(
                    dir.parent(),
                    Some(std::path::Path::new(
                        r"C:\NetworkTwin\Private\S1\validation"
                    ))
                );
                let file = dir.join("synthetic.txt");
                let mut out = std::fs::File::create_new(&file).unwrap();
                use std::io::Write;
                out.write_all(
                    "Unrecognized example format\r\nNo source identity supplied\nSample only"
                        .as_bytes(),
                )
                .unwrap();
                drop(out);
                a.queue(Job::Plain(file, false), &cc.egui_ctx);
                return a;
            }
            if name == "field" {
                assert_eq!(
                    a.capture.case,
                    Some(exercise::F25),
                    "field capture requires case 2501"
                );
                let path =
                    PathBuf::from(r"C:\NetworkTwin\Private\S1\R2\review\f25-expected\corpus");
                a.queue(Job::Folder(path, Mode::Card(exercise::F25)), &cc.egui_ctx);
                return a;
            }
            let job = match name.as_str() {
                "signed" => Some(("n7001-derived", Audience::Full, Form::Derived)),
                "signedoriginal" => Some(("n7001-original", Audience::Full, Form::Original)),
                "signedlimited" => Some(("x10-limited", Audience::Limited, Form::Derived)),
                "signedintake" => Some(("x01-intake", Audience::Full, Form::Intake)),
                _ => None,
            };
            if let Some((name, scope, form)) = job {
                a.viewer.sample(&cc.egui_ctx, name, scope, form);
                return a;
            }
        }
        #[cfg(feature = "capture")]
        if a.capture.case.is_some() {
            a.queue(Job::Example(a.example), &cc.egui_ctx);
            return a;
        }
        if std::env::args_os().skip(1).any(|a| a == "--explain")
            || (cfg!(feature = "capture") && std::env::var_os("S2_VIEW").is_some())
        {
            a.desk.enter(&cc.egui_ctx);
        } else {
            if std::env::args_os().skip(1).any(|a| a == "--tools")
                || (cfg!(feature = "capture") && std::env::var_os("S3_TOOL_VIEW").is_some())
            {
                a.comparison.open_tools(&cc.egui_ctx);
            } else if std::env::args_os().skip(1).any(|a| a == "--compare")
                || (cfg!(feature = "capture") && std::env::var_os("S3_VIEW").is_some())
            {
                a.comparison.enter(&cc.egui_ctx);
            } else if std::env::args_os().skip(1).any(|arg| arg == "--scale")
                || (cfg!(feature = "capture") && std::env::var_os("S5_VIEW").is_some())
            {
                a.scaling = true;
                #[cfg(feature = "capture")]
                {
                    a.scale_capture = scale_capture::Capture::select(&cc.egui_ctx, &mut a.scale);
                }
            } else {
                a.extending = true;
            }
        }
        a
    }
    fn queue(&mut self, task: Job, ctx: &Context) {
        if let Some(old) = &mut self.work {
            if let Job::Example(n) = task
                && old.cancellable
            {
                old.cancel.store(true, Ordering::Release);
                old.target = Some(format!("example X{n:02} · waiting for earlier reader"));
                self.replacement = Some(n);
                ctx.request_repaint();
            }
            return;
        }
        let (label, cancellable) = match &task {
            Job::Archive(..) => ("Archiving text", false),
            Job::Plain(..) => ("Inspecting unbound text", true),
            Job::Save(..) => ("Saving revision", false),
            Job::Issue(..) => ("Verifying signed handoff", false),
            Job::Export(..) => ("Writing limited example", false),
            Job::History(..) => ("Reading history", true),
            Job::Saved(..) => ("Recomputing snapshot", true),
            Job::Compare(..) => ("Comparing public vectors", true),
            _ => ("Checking evidence", true),
        };
        let target = match &task {
            Job::Example(n) => Some(format!("example X{n:02}")),
            Job::Folder(p, _) | Job::Compare(p) => Some(ellipsis(
                &p.file_name().unwrap_or_default().to_string_lossy(),
                45,
            )),
            Job::Saved(db, id, _, _) => Some(format!(
                "{} · revision {id}",
                db.file_name().unwrap_or_default().to_string_lossy()
            )),
            _ => None,
        };
        let source = if let Job::Folder(p, _) | Job::Compare(p) = &task {
            Some(p.clone())
        } else {
            None
        };
        let id = self.selection.start();
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::sync_channel(1);
        let context = ctx.clone();
        let flag = stop.clone();
        std::thread::spawn(move || {
            let r = perform(task, &flag);
            let _ = tx.send(r);
            context.request_repaint();
        });
        self.status = None;

        self.work = Some(Work {
            target,
            source,
            epoch: id,
            cancel: stop,
            receiver: rx,
            label,
            cancellable,
        });
    }
    fn poll(&mut self, ctx: &Context) {
        let Some(w) = &self.work else { return };
        let result = match w.receiver.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Background operation stopped. Applied case retained.".into())
            }
        };
        let w = self.work.take().unwrap();
        if w.cancel.load(Ordering::Relaxed) {
            self.selection.abort(w.epoch);
            if let Some(target) = self.replacement.take() {
                self.queue(Job::Example(target), ctx);
                return;
            }
            self.status = Some(("Cancelled. Previous view retained.".into(), false));
            return;
        }
        match result {
            Ok(Return::View(d, title, from)) => {
                if self.selection.accept(w.epoch, &d.view().identity) {
                    let had_selection =
                        self.member.is_some() || self.focus.is_some() || !self.filter.is_empty();
                    let can_resume = from.as_ref().is_some_and(|s| s.bookmark.is_some());
                    let successor = if !can_resume
                        && self
                            .applied
                            .as_ref()
                            .is_some_and(|previous| previous.view().scope == d.view().scope)
                    {
                        self.member
                            .as_ref()
                            .and_then(|key| d.view().members.iter().find(|m| &m.member == key))
                    } else {
                        None
                    };
                    if had_selection && !can_resume {
                        self.status=Some((if successor.is_some(){
                         "Matched the same member in the new revision. Row and filter were reset."
                       }else{
                         "New selection has no saved view or matching member. The previous row, member and filter were cleared."
                       }.into(),false));
                    }
                    self.folder = w.source;
                    self.display = title;
                    self.history_scope = d.view().scope;
                    self.example = d.view().public_case.unwrap_or(0);
                    self.record = None;
                    self.failed = None;
                    self.member = None;
                    self.matches = None;
                    self.event_offset = 0;
                    if self.notes_dirty
                        && let Some(old) = &self.applied
                        && old.view().scope == Audience::Full
                    {
                        self.note_drafts
                            .insert(old.view().identity.clone(), self.notes.clone());
                    }
                    self.notes_dirty = false;
                    self.notes = Default::default();
                    self.previous_selection = None;
                    self.page = Page::Inspect;
                    self.field = "members";
                    self.focus = None;
                    self.role = Role::L1;
                    self.filter.clear();
                    if let Some(detail) = successor {
                        self.member = Some(detail.member.clone());
                        self.field = if d.view().scope == Audience::Full {
                            "bindings"
                        } else {
                            "members"
                        };
                        self.focus = detail
                            .from
                            .first()
                            .and_then(|w| w.split_once('-'))
                            .and_then(|(_, n)| n.parse().ok())
                            .map(|n| (Role::L1, n));
                    }
                    if let Some(state) = from {
                        self.record = Some(ActiveRecord {
                            catalog: state.path.clone(),
                            scope: d.view().scope,
                            id: state.id,
                            identity: d.view().identity.clone(),
                        });
                        self.catalog = Some(state.path);
                        self.entries = state.rows;
                        if let Some(mark) = state.bookmark {
                            self.field = [
                                "owner", "firewall", "listener", "members", "bindings", "events",
                            ]
                            .into_iter()
                            .find(|f| *f == mark.field)
                            .unwrap_or("members");
                            self.role = mark.role;
                            self.member = mark.member;
                            self.focus = mark.ordinal.map(|n| (mark.role, n));
                            self.filter = mark.filter;
                            self.previous_selection = mark.previous;
                            self.notes = *mark.notes.unwrap_or_default();
                            self.event_offset = self.notes.event_page;
                            if mark.ledger {
                                self.page = Page::Sources;
                            }
                        }
                    } else if self.entries.iter().all(|v| v.identity != d.view().identity) {
                        self.entries.clear();
                        self.catalog = None;
                    }
                    if self.note_drafts.contains_key(&d.view().identity) {
                        self.status = Some((
                            "An unsaved draft is available in History for this revision.".into(),
                            false,
                        ));
                    }
                    self.applied = Some(d);
                }
            }
            Ok(Return::History(v, db, aud)) => {
                self.selection.abort(w.epoch);
                self.entries = v;
                self.catalog = Some(db);
                self.history_scope = aud;
                self.page = Page::History;
            }
            Ok(Return::Saved(text, path, id, entries, fingerprint)) => {
                self.previous_selection = Some(fingerprint);
                if self.notes_dirty
                    && let Some(current) = &self.applied
                {
                    self.note_drafts.remove(&current.view().identity);
                }
                self.notes_dirty = false;
                self.selection.abort(w.epoch);
                if let Some(d) = &self.applied {
                    self.history_scope = d.view().scope;
                    self.record = Some(ActiveRecord {
                        catalog: path.clone(),
                        scope: d.view().scope,
                        id,
                        identity: d.view().identity.clone(),
                    });
                }
                self.catalog = Some(path);
                self.entries = entries;
                self.status = Some((text, false))
            }
            Ok(Return::Plain(data)) => {
                self.selection.abort(w.epoch);
                self.plain = Some(plain::Plain { data, row: 1 });
                self.status = None;
            }
            Ok(Return::Notice(text)) => {
                self.selection.abort(w.epoch);
                self.status = Some((text, false))
            }
            Err(e) => {
                self.selection.abort(w.epoch);
                if let Some(name) = w.target {
                    self.failed = Some(format!("Could not apply {name} · {e}"))
                } else {
                    self.status = Some((format!("Held · {e}"), true))
                }
            }
        }
    }
    fn pick(&mut self) {
        self.open_dialog = true;
    }
    fn choose_files(&mut self, ctx: &Context) {
        let mut show = self.open_dialog;
        if !show {
            return;
        }
        let mut selected = false;
        let mut plain = None;
        egui::Window::new("Open evidence").default_width(430.0).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER,Vec2::ZERO).open(&mut show).show(ctx,|ui|{
    ui.label(body("Select a local folder with 1–6 Orders CSVs. The review keeps original byte locations. It never connects to a device."));
    ui.add_space(12.);
    ui.radio_value(&mut self.training,Mode::Files,"Operator files · no external census");
    ui.radio_value(&mut self.training,Mode::Card(1),"Training · X01  (CLI --training)");
    ui.radio_value(&mut self.training,Mode::Card(exercise::F25),"F25 · exact 25 MiB event exercise");
    ui.radio_value(&mut self.training,Mode::MatchedOnly,"Matched only  (CLI --matched-only)");
    ui.label(small(match self.training{
     Mode::Files=>"Each result describes only what the file states.",
     Mode::Card(exercise::F25)=>"All six files must match the independent F25 card. Checking this exercise can take several seconds.",
     Mode::Card(_)=>"Exact sources use the public training card. Changed sources remain file statements and cannot prove completeness.",
     Mode::MatchedOnly=>"Unmatched roles are excluded. Saving keeps only their omission, size and digest."
    }));
    ui.add_space(12.);
    if action(ui,"Select folder…",true).clicked(){selected=true}
    ui.separator();ui.label(caption("UNRECOGNIZED SYNTHETIC TEXT"));
    ui.horizontal_wrapped(|ui|{
      if action(ui,"Open text…",false).clicked(){plain=Some(false)}
      if action(ui,"Reopen text archive…",false).clicked(){plain=Some(true)}
    });
   });
        if let Some(reopen) = plain {
            show = false;
            let path = if reopen {
                picker().pick_folder()
            } else {
                picker()
                    .add_filter("Inert text", &["txt", "cfg", "log"])
                    .pick_file()
            };
            if let Some(path) = path {
                self.queue(Job::Plain(path, reopen), ctx)
            }
        }
        if selected {
            show = false;
            if let Some(p) = picker().pick_folder() {
                self.queue(Job::Folder(p, self.training), ctx);
            }
        }
        self.open_dialog = show;
    }
    fn inspect_field(&mut self, field: &'static str) {
        self.field = field;
        self.focus = None;
        self.member = None;
    }
    fn show_role(&mut self, role: Role, index: u32) {
        self.role = role;
        self.focus = Some((role, index));
        self.filter.clear();
        self.page = Page::Sources;
    }
    fn bookmark(&self, d: &Draft) -> Bookmark {
        Bookmark {
            previous: self.previous_selection.clone(),
            notes: if d.view().scope == Audience::Full {
                let mut notes = self.notes.clone();
                notes.event_page = self.event_offset;
                Some(Box::new(notes))
            } else {
                None
            },
            root: d.view().identity.clone(),
            ledger: self.page == Page::Sources,
            field: self.field.into(),
            role: self.role,
            ordinal: self
                .focus
                .filter(|(r, _)| *r == self.role)
                .map(|(_, id)| id),
            filter: if d.view().scope == Audience::Full {
                self.filter.clone()
            } else {
                String::new()
            },
            member: self.member.clone(),
        }
    }
    fn save(&mut self, ctx: &Context) {
        let Some(d) = self.applied.clone() else {
            return;
        };
        if self.failed.is_some() || !d.can_save() || !self.selection.can_export(&d.view().identity)
        {
            return;
        }
        if let Some(p) = picker()
            .set_file_name("Orders.sqlite3")
            .add_filter("Network Twin catalog", &["sqlite3", "db"])
            .save_file()
        {
            let t = if let Some(root) = &self.folder {
                twin_runtime::input::disjoint(root, &p).map_err(|e| e.to_string())
            } else {
                Ok(())
            };
            if let Err(e) = t {
                self.status = Some((e, true));
                return;
            }
            let b = self.bookmark(&d);
            self.queue(Job::Save(d, p, b), ctx);
        }
    }
}
fn picker() -> rfd::FileDialog {
    let mut f = rfd::FileDialog::new();
    if let Ok(root) = std::env::current_dir()
        && root.to_string_lossy().starts_with("C:")
    {
        f = f.set_directory(root);
    }
    f
}

fn describe(f: &Field) -> String {
    if f.values.is_empty() {
        (if f.state == State::Exact {
            "Confirmed empty"
        } else if f.state == State::Conflict {
            "Conflicting evidence"
        } else {
            "Unknown"
        })
        .into()
    } else {
        let mut s = f.values[..f.values.len().min(4)].join(", ");
        if f.values.len() > 4 {
            s.push_str(&format!("  +{}", f.values.len() - 4))
        }
        s
    }
}
fn field_label(name: &str) -> &'static str {
    match name {
        "members" => "Pool membership",
        "bindings" => "Workload bindings",
        "listener" => "Virtual listener",
        "owner" => "Declared owner",
        "firewall" => "Firewall context",
        "events" => "Earlier conversation",
        _ => "Evidence",
    }
}
fn frontend(v: &Inspection) -> Option<String> {
    let i = v.sources.get(&Role::I1)?;
    if v.field("listener")?.state == State::Conflict {
        return None;
    }
    i.rows.iter().find_map(|r| {
        if let Fact::Listener {
            protocol,
            port,
            vip,
            ..
        } = &r.fact
        {
            r.time
                .at(CONFIG)
                .then(|| format!("{}:{port} · {protocol}", std::net::Ipv4Addr::from(*vip)))
        } else {
            None
        }
    })
}
fn record_at(s: &Sheet, line: u32) -> Option<&Row> {
    let ix = s.rows.binary_search_by_key(&line, |r| r.ordinal).ok()?;
    s.rows.get(ix)
}
fn time_label(t: Valid) -> String {
    match t {
        Valid::Point(a) => clock(a),
        Valid::Span(a, b) => format!("{} – {} (end excluded)", clock(a), clock(b)),
    }
}
fn join_label(key: u8) -> &'static str {
    match key {
        14 => "realm differs",
        17 => "VIP differs",
        18 => "port differs",
        19 => "protocol differs",
        _ => "identity disputed",
    }
}
fn diagnostics_at(items: &[Diagnostic], ordinal: u32) -> impl Iterator<Item = &Diagnostic> {
    let start = items.partition_point(|d| d.ordinal < ordinal);
    items[start..]
        .iter()
        .take_while(move |d| d.ordinal == ordinal)
}

fn event_conflict(v: &Inspection, role: Role, n: u32) -> Option<&'static str> {
    if role != Role::O1 {
        return None;
    }
    diagnostics_at(&v.join_diagnostics, n)
        .next()
        .map(|d| join_label(d.key))
}
/// All references remain available in the source ledger. The drawer only
/// needs the first twelve applicable ones, an overflow flag and a digest
/// for each applicable role, including those beyond the first twelve.
struct References<'a> {
    witnesses: &'a [String],
    detail: Option<&'a reason::Detail>,
}

// A member's source IDs are in physical ordinal order within each role.
// Decimal ordinals are unpadded. Compare width first so 9 precedes 10.
// The field itself is still traversed in its canonical lexical order.
fn physical_reference(rows: &[String], id: &str) -> bool {
    rows.binary_search_by(|candidate| {
        candidate
            .len()
            .cmp(&id.len())
            .then_with(|| candidate.as_str().cmp(id))
    })
    .is_ok()
}

impl<'a> References<'a> {
    fn includes(&self, witness: &str) -> bool {
        self.detail.is_none_or(|m| match witness.split_once('-') {
            None => true,
            Some(("l1", _)) => physical_reference(&m.from, witness),
            Some(("w1", _)) => physical_reference(&m.mappings, witness),
            _ => false,
        })
    }

    fn iter(&self) -> impl Iterator<Item = &'a String> + '_ {
        self.witnesses.iter().filter(|w| self.includes(w))
    }

    fn has_role(&self, role: Role) -> bool {
        // reason::field sorts canonical "role" and "role-ordinal" IDs.
        let start = self.witnesses.partition_point(|w| w.as_str() < role.id());
        self.witnesses[start..]
            .iter()
            .take_while(|w| w.split('-').next() == Some(role.id()))
            .any(|w| self.includes(w))
    }
}

fn brief(r: &Row) -> String {
    match &r.fact {
        Fact::Owner { owner } => owner.clone(),
        Fact::Firewall => "FW1 · W".into(),
        Fact::Listener { dns, port, .. } => format!("{dns}:{port}"),
        Fact::Member(m) => format!("{}  /  {}", m.native, m.instance),
        Fact::Binding { member, workload } => format!("{}  →  {workload}", member.instance),
        Fact::Frontend { event, bound, .. } => format!(
            "{event}  ·  {}",
            if *bound {
                "listener declared"
            } else {
                "unbound"
            }
        ),
    }
}
impl App {
    fn rail(&mut self, ui: &mut Ui) {
        ui.add_space(8.);
        ui.horizontal(|ui| {
            emblem(ui);
            ui.label(headline("Network Twin", 17.).color(WHITE));
        });
        crate::accessibility::launcher(ui);
        ui.add_space(4.);
        ui.label(caption("WORKSPACE").color(LIGHT));
        for (page, text) in [
            (Page::Inspect, "Inspection"),
            (Page::Sources, "Source ledger"),
            (Page::History, "History"),
            (Page::Share, "Handoff"),
        ] {
            if nav(ui, text, self.page == page).clicked() {
                self.page = page;
            }
        }
        if ui
            .add_enabled_ui(self.work.is_none(), |ui| nav(ui, "Signed evidence", false))
            .inner
            .clicked()
        {
            self.viewer.enter();
        }
        ui.add_space(20.);
        if ui
            .add_enabled_ui(self.work.is_none(), |ui| nav(ui, "S3   Compare", false))
            .inner
            .clicked()
        {
            self.comparison.enter(ui.ctx());
        }
        if ui
            .add_enabled_ui(self.work.is_none(), |ui| nav(ui, "S2   Explain", false))
            .inner
            .clicked()
        {
            self.desk.enter(ui.ctx());
        }
        ui.add_space(10.);
        ui.label(caption("PUBLIC EXERCISES").color(LIGHT));
        ui.add_enabled_ui(self.work.as_ref().is_none_or(|w| w.cancellable), |ui| {
            if let Some(i) = menus::choose(
                ui,
                "scenario",
                ui.available_width(),
                headline(
                    if self.example == 0 {
                        "Local selection".to_string()
                    } else {
                        format!("Orders · X{:02}", self.example)
                    },
                    13.,
                ),
                CASES.len(),
                CASES.iter().position(|(n, _)| *n == self.example),
                |i| {
                    let (n, label) = CASES[i];
                    format!("X{n:02}    {label}")
                },
            ) && (CASES[i].0 != self.example || self.work.is_some())
            {
                self.queue(Job::Example(CASES[i].0), ui.ctx());
            }
        });
        if let Some((_, desc)) = CASES.iter().find(|(n, _)| self.example == *n) {
            ui.label(small(*desc).color(LIGHT));
        }
        ui.add_space(18.);
        if let Some(d) = &self.applied {
            Frame::new()
                .fill(DEEP)
                .corner_radius(9)
                .inner_margin(12)
                .show(ui, |ui| {
                    fill(ui);
                    ui.label(caption("APPLIED REVISION").color(LIGHT));
                    ui.label(headline(d.view().title(), 16.).color(WHITE));
                    ui.label(mono(&d.view().identity[..16]).color(MINT))
                        .on_hover_text(&d.view().identity);
                    ui.label(
                        small(format!(
                            "{}  ·  {} units",
                            d.view().scope.name(),
                            d.view().units
                        ))
                        .color(LIGHT),
                    );
                });
        }
        ui.add_space(12.);
        ui.label(headline("Offline workspace", 13.).color(MINT));
        ui.label(small("S1  ·  Local R2").color(LIGHT));
    }
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(caption(
                if self
                    .applied
                    .as_ref()
                    .is_some_and(|d| d.view().public_case.is_some())
                {
                    "TRAINING"
                } else {
                    "LOCAL"
                },
            ));
            ui.label(small("/  Example  /  N"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ready = self.work.is_none();
                ui.add_enabled_ui(ready, |ui| {
                    if action(ui, "Open evidence…", true)
                        .on_hover_text("Ctrl+O")
                        .clicked()
                    {
                        self.pick();
                    }
                });
                ui.add_enabled_ui(
                    ready
                        && self.failed.is_none()
                        && self.applied.as_ref().is_some_and(|d| d.can_save()),
                    |ui| {
                        let name = self.applied.as_ref().map_or_else(
                            || "Save revision…".into(),
                            |d| format!("Save {}…", ellipsis(&d.view().title(), 12)),
                        );
                        if action(ui, &name, false)
                            .on_hover_text("Save the applied revision and selection (Ctrl+S)")
                            .clicked()
                        {
                            self.save(ui.ctx())
                        }
                    },
                );
            });
        });
    }
    fn select_map_member(&mut self, v: &Inspection, index: usize) {
        let Some(m) = v.members.get(index) else {
            return;
        };
        self.inspect_field(if v.scope == Audience::Full {
            "bindings"
        } else {
            "members"
        });
        self.member = Some(m.member.clone());
        self.role = Role::L1;
        self.filter.clear();
        self.focus = m
            .from
            .first()
            .and_then(|x| x.split_once('-'))
            .and_then(|(_, n)| n.parse().ok())
            .map(|n| (Role::L1, n));
    }

    fn map_table(&mut self, ui: &mut Ui, v: &Inspection) {
        let listener = frontend(v).unwrap_or_else(|| "Unresolved".to_string());
        ui.horizontal_wrapped(|ui| {
            if tab(
                ui,
                &format!("Virtual listener  {listener}"),
                self.field == "listener",
            )
            .clicked()
            {
                self.inspect_field("listener");
            }
            if tab(
                ui,
                "Selected pool  Shop",
                self.field == "members" && self.member.is_none(),
            )
            .clicked()
            {
                self.inspect_field("members");
            }
        });
        if v.members.is_empty() {
            let state = if v.field("members").is_some_and(|f| f.state == State::Exact) {
                "Empty"
            } else {
                "Unknown"
            };
            if tab(ui, &format!("Membership  {state}"), self.field == "members").clicked() {
                self.inspect_field("members");
            }
            return;
        }
        ui.label(small(
            "Member  /  Instance  /  Workloads      F3 next   Shift+F3 previous",
        ));
        let mut table = ScrollArea::vertical()
            .id_salt(("map-table", &v.identity))
            .max_height(176.);
        if let Some(back) = crate::accessibility::move_request(ui) {
            let from = self
                .member
                .as_ref()
                .and_then(|member| v.members.iter().position(|m| &m.member == member));
            if let Some(index) = crate::accessibility::adjacent(v.members.len(), from, back) {
                self.select_map_member(v, index);
                let step = 29. + ui.spacing().item_spacing.y;
                table = table.vertical_scroll_offset((index as f32 * step - 64.).max(0.));
                ui.ctx().request_repaint();
            }
        }
        crate::accessibility::region(
            table.show_rows(ui, 29., v.members.len(), |ui, range| {
                for index in range {
                    let m = &v.members[index];
                    let relation = match m.workloads.len() {
                        0 if v.scope == Audience::Limited => "mapping omitted".to_owned(),
                        0 => "mapping unknown".to_owned(),
                        1 => m.workloads[0].clone(),
                        _ => format!("Conflict: {}", m.workloads.join(" / ")),
                    };
                    let label = format!(
                        "Member {} / {} / {relation}",
                        m.member.native, m.member.instance
                    );
                    let selected = self.member.as_ref() == Some(&m.member);
                    let key = Id::new(("map-member", &v.identity, &m.member));
                    if crate::accessibility::table_row(ui, key, &label, selected).clicked() {
                        self.select_map_member(v, index);
                    }
                }
            }),
            ui,
            "Map member rows",
        );
    }

    fn diagram(&mut self, ui: &mut Ui, v: &Inspection) {
        let available = ui.available_width();
        let (r, _) = ui.allocate_exact_size(vec2(available, 146.), Sense::hover());
        let node1 = Rect::from_center_size(
            pos2(r.left() + available * 0.153, r.center().y),
            vec2(available * 0.306, 62.),
        );
        let pool = Rect::from_center_size(
            pos2(r.left() + available * 0.501, r.center().y),
            vec2(available * 0.228, 62.),
        );
        let end = |y| {
            Rect::from_center_size(
                pos2(r.left() + available * 0.85, r.top() + y),
                vec2(available * 0.292, 58.),
            )
        };
        let listener = frontend(v).unwrap_or_else(|| "Unresolved".to_owned());
        let exists = !v.members.is_empty();
        if v.field("listener").is_some_and(|f| !f.values.is_empty()) && exists {
            branch(ui, node1.right_center(), pool.left_center(), true)
        }
        let limit = v.members.len().min(2);
        for i in 0..limit {
            let rect = end(if limit == 1 {
                73.
            } else {
                38. + 70. * i as f32
            });
            branch(ui, pool.right_center(), rect.left_center(), true);
            let m = &v.members[i];
            let identity = if v.projection_issue.is_some() {
                format!("{} · {}", m.member.native, m.member.instance)
            } else {
                m.member.instance.clone()
            };
            let name = if m.workloads.is_empty() {
                identity
            } else {
                format!("{}  ·  {}", identity, m.workloads.join(" / "))
            };
            if node(
                ui,
                rect,
                &format!("member-{:016x}", Id::new((&v.identity, &m.member)).value()),
                &name,
                if m.workloads.len() > 1 {
                    "Conflict"
                } else {
                    "Member"
                },
                self.member.as_ref() == Some(&m.member),
            )
            .clicked()
            {
                self.select_map_member(v, i);
            }
        }
        if !exists {
            let lbl = if v.field("members").is_some_and(|f| f.state == State::Exact) {
                "Empty"
            } else {
                "Unknown"
            };
            if node(ui, end(73.), "no-member", lbl, "Membership", false).clicked() {
                self.inspect_field("members");
            }
        }
        let label = listener.split(" · ").next().unwrap_or("Unresolved");
        if node(
            ui,
            node1,
            "ip",
            label,
            "Virtual listener",
            self.field == "listener",
        )
        .clicked()
        {
            self.inspect_field("listener")
        }
        if node(
            ui,
            pool,
            "pool",
            "Shop",
            "Selected pool",
            self.field == "members" && self.member.is_none(),
        )
        .clicked()
        {
            self.inspect_field("members")
        }
    }
    fn summary(&mut self, ui: &mut Ui, d: &Draft) {
        let v = d.view();
        let f = v.field("members").unwrap();
        let q = if f.file_only {
            "File observations"
        } else {
            "Pool membership"
        };
        let label = match f.state {
            State::Unknown => "Membership unknown".to_string(),
            State::Exact if v.members.is_empty() => "Confirmed empty pool".into(),
            State::Exact if v.members.len() == 1 => "1 configured member".into(),
            State::Exact => format!("{} configured members", v.members.len()),
            _ if f.file_only && v.members.len() == 1 => "1 distinct entry in file".into(),
            _ if f.file_only => format!("{} distinct entries in file", v.members.len()),
            _ if v.members.len() == 1 => "At least 1 member".into(),
            _ => format!("At least {} members", v.members.len()),
        };
        card().show(ui, |ui| {
            fill(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(caption(format!("10:00 UTC    /    {}", q.to_uppercase())));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| chip(ui, f.state));
            });
            ui.label(headline(&label, 22.));
            let switch = ui.make_persistent_id("map-as-table");
            let mut as_table = ui
                .ctx()
                .data(|data| data.get_temp::<bool>(switch).unwrap_or_default());
            if tab(ui, "Map table", as_table).clicked() {
                as_table = !as_table;
                ui.ctx().data_mut(|data| data.insert_temp(switch, as_table));
            }
            if as_table {
                self.map_table(ui, v);
            } else {
                self.diagram(ui, v);
                if v.members.len() > 2 {
                    ui.label(small(
                        "Diagram shows the first two. Map table lists every member.",
                    ));
                }
            }
            ui.horizontal_wrapped(|ui| {
                for &(field, prefix) in &[
                    ("owner", "Owner"),
                    ("firewall", "Context"),
                    ("listener", "Listener"),
                ] {
                    if let Some(x) = v.field(field) {
                        let value = ellipsis(&describe(x), 24);
                        if tab(ui, &format!("{prefix}  {value}"), self.field == field).clicked() {
                            self.inspect_field(field)
                        }
                    }
                }
            });
            if let Some(f) = v.field("bindings") {
                ui.add_space(2.);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if tab(
                        ui,
                        "Workloads",
                        self.field == "bindings" && self.member.is_none(),
                    )
                    .clicked()
                    {
                        self.inspect_field("bindings")
                    }
                    ui.label(headline(ellipsis(&describe(f), 44), 13.));
                    chip(ui, f.state);
                });
            }
        });
        if let Some(event) = v.field("events") {
            ui.add_space(4.);
            card().show(ui, |ui| {
                fill(ui);
                ui.horizontal_wrapped(|ui| {
                    ui.label(caption("09:00 UTC    /    CONVERSATION"));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        chip(ui, event.state)
                    });
                });
                let title = if event.values.is_empty() {
                    "No linked conversation established".to_owned()
                } else {
                    format!(
                        "{} observed  ·  {}  ·  total unknown",
                        event.values.len(),
                        ellipsis(&describe(event), 29)
                    )
                };
                ui.label(headline(title, 19.));
                if event.values.len() > 8 {
                    let max = event.values.len().saturating_sub(1) / 8;
                    ui.horizontal_wrapped(|ui| {
                        ui.label(small("Event page"));
                        crate::accessibility::named(
                            ui.add(egui::Slider::new(&mut self.event_offset, 0..=max).integer()),
                            "Event page, zero based",
                        );
                        ui.label(small(format!("of {max} · zero based")));
                    });
                    if let Some(ids) = v.event_page(self.event_offset * 8, 8) {
                        ui.horizontal_wrapped(|ui| {
                            for observed in ids {
                                ui.label(mono(ellipsis(observed, 13)))
                                    .on_hover_text(observed);
                            }
                        });
                    }
                }
                if event.file_only {
                    ui.label(
                        small("File statements only. Attribution is unverified.").color(AMBER),
                    );
                }
                if !v.join_diagnostics.is_empty() {
                    for diagnostic in v.join_diagnostics.iter().take(3) {
                        let line = diagnostic.ordinal;
                        let subject = v
                            .sources
                            .get(&Role::O1)
                            .and_then(|s| record_at(s, line))
                            .and_then(|r| {
                                if let Fact::Frontend { event, .. } = &r.fact {
                                    Some(event.as_str())
                                } else {
                                    None
                                }
                            })
                            .unwrap_or("Observation");
                        if tab(
                            ui,
                            &format!(
                                "Conflict · {} · {} · o1-{line} →",
                                ellipsis(subject, 18),
                                join_label(diagnostic.key)
                            ),
                            false,
                        )
                        .clicked()
                        {
                            self.show_role(Role::O1, line);
                        }
                    }
                    if v.join_diagnostics.len() > 3 {
                        ui.label(small("More conflicts in the O1 ledger."));
                    }
                }
                ui.label(body(
                    "The 10:00 pool cannot establish which backend served a 09:00 request.",
                ));
                ui.horizontal_wrapped(|ui| {
                    badge(ui, "Backend unknown", AMBER, WARM);
                    if tab(ui, "View evidence  →", self.field == "events").clicked() {
                        self.inspect_field("events")
                    }
                });
            });
        }
        if !d.can_save() {
            ui.label(
                body("Unrecognized inputs. Check the source ledger before saving.").color(RED),
            );
        }
        if v.mode == Mode::MatchedOnly && v.omissions.values().any(|why| why == "failed") {
            ui.label(small(
                "Unmatched roles are excluded. Only their omission, size and digest are retained.",
            ));
        }
        if let Some(s) = &v.projection_issue {
            ui.label(headline(format!("Use full identities · {s}"), 13.).color(RED));
        }
        if v.public_case.is_none()
            || !v.omissions.is_empty()
            || !v.join_diagnostics.is_empty()
            || v.sources
                .values()
                .any(|s| s.counts.rejected + s.counts.duplicates > 0)
        {
            ui.label(small("Evidence gaps or unverified inputs present. Open Source ledger for row-level details."));
        }
    }
    fn inspector(&mut self, ui: &mut Ui, d: &Draft) {
        let v = d.view();
        ui.label(caption("EVIDENCE DRAWER"));
        ui.add_space(6.);
        if self.page == Page::Sources {
            self.record(ui, d);
            return;
        }
        let Some(f) = v.field(self.field).or_else(|| v.field("members")) else {
            return;
        };
        ui.label(headline(field_label(&f.name), 19.));
        ui.horizontal_wrapped(|ui| {
            chip(ui, f.state);
            if f.file_only {
                badge(ui, "File only", AMBER, WARM)
            }
        });
        ui.label(body(&f.explanation));
        let detail = self.member.as_ref().and_then(|key| v.lookup_member(key));
        if let Some(m) = detail {
            ui.add_space(6.);
            ui.label(headline(
                format!("Member {} · {}", m.member.native, m.member.instance),
                15.,
            ));
            if self.field == "bindings" {
                if m.workloads.is_empty() {
                    ui.label(
                        body(format!(
                            "No established W1 mapping for {} at 10:00 UTC.",
                            m.member.instance
                        ))
                        .color(AMBER),
                    );
                } else {
                    ui.label(body(format!(
                        "Active mappings · {}",
                        m.workloads.join(", ")
                    )));
                }
            }
            ui.label(small("The status above applies to the whole pool."));
        }
        ui.add_space(8.);
        ui.separator();
        ui.label(caption("SOURCE REFERENCES"));
        let selected = self.focus;
        let mut pick = None;
        let refs = References {
            witnesses: &f.witnesses,
            detail,
        };
        let mut preview = refs.iter().peekable();
        if preview.peek().is_none() {
            ui.label(small("No admissible reference for this field."));
        }
        for w in preview.by_ref().take(12) {
            let (r, n) = w.split_once('-').unwrap_or((w.as_str(), "0"));
            let Some(role) = Role::ALL.into_iter().find(|a| a.id() == r) else {
                continue;
            };
            let n = n.parse::<u32>().unwrap_or(0);
            if n == 0 {
                ui.add_space(3.);
                let Some(src) = v.origin.get(&role) else {
                    continue;
                };
                ui.horizontal(|ui| {
                    ui.label(headline(role.filename(), 14.));
                    ui.label(mono(format!("{}  {}", src.revision, src.cut)));
                });
                if !src.matched {
                    ui.label(small("No independent source match."));
                }
            } else if let Some(row) = record_at(&v.sources[&role], n) {
                let conflict = event_conflict(v, role, n);
                let content =
                    if let (Some(reason), Fact::Frontend { event, .. }) = (conflict, &row.fact) {
                        format!("{} · {reason}", ellipsis(event, 12))
                    } else {
                        ellipsis(&brief(row), 24)
                    };
                if tab(ui, &format!("{w}   {content}"), selected == Some((role, n))).clicked() {
                    pick = Some((role, n))
                }
            }
        }
        if preview.next().is_some() {
            ui.label(small("More references in Source ledger."));
        }
        if let Some((role, n)) = pick {
            self.show_role(role, n)
        }
        ui.add_space(9.);
        ui.separator();
        if v.scope == Audience::Full {
            ui.label(caption("WHAT WOULD SETTLE IT"));
            ui.label(body(if self.field=="events"{"Find a timestamped dispatch trace linking this request to one backend."}else if self.field=="members"&&f.state==State::Exact{"Use the incident-time source for historical membership. A complete pool list is not a dispatch trace."}else{"Check the applicable source, cut and effective interval in the ledger."}));
        }
        let mut shown = false;
        for &role in v.scope.roles() {
            if !refs.has_role(role) {
                continue;
            }
            if let Some(h) = v.sources.get(&role) {
                ui.add_space(9.);
                if !shown {
                    ui.label(caption("APPLIED EVIDENCE"));
                    shown = true;
                }
                ui.label(small(format!("{} • SHA-256", role.id().to_uppercase())));
                ui.add(Label::new(mono(&h.sha256)).wrap().selectable(true));
            }
        }
    }

    fn ledger(&mut self, ui: &mut Ui, d: &Draft) {
        let v = d.view();
        card().show(ui, |ui| {
            fill(ui);
            ui.label(caption("PHYSICAL INPUTS"));
            for &r in v.scope.roles() {
                ui.horizontal_wrapped(|ui| {
                    if tab(
                        ui,
                        &format!("{}   {}", r.id().to_uppercase(), r.human()),
                        self.role == r,
                    )
                    .clicked()
                    {
                        self.role = r;
                        self.focus = None;
                        self.filter.clear()
                    }
                    if let Some(s) = v.sources.get(&r) {
                        ui.label(small(format!(
                            "{} {} · {} bytes",
                            s.counts.received,
                            if s.counts.received == 1 {
                                "row"
                            } else {
                                "rows"
                            },
                            s.bytes
                        )));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(o) = v.origin.get(&r) {
                            if o.closed {
                                badge(ui, "Closed", BRAND, ICE)
                            } else if o.matched {
                                badge(ui, "Subset", AMBER, WARM)
                            } else {
                                badge(ui, "File only", MUTED, PAPER)
                            }
                        } else {
                            badge(
                                ui,
                                v.omissions.get(&r).map_or("Unavailable", |x| x.as_str()),
                                RED,
                                WARM,
                            )
                        }
                    });
                });
            }
        });
        ui.add_space(4.);
        if v.scope == Audience::Limited {
            ui.label(small("Limited bookmarks omit search text."));
        }
        if v.omissions.values().any(|why| why == "failed") {
            ui.label(small(
                "Unmatched roles are excluded. Saving keeps only their omission, size and digest.",
            ));
        }
        let Some(sheet) = v.sources.get(&self.role) else {
            ui.label(body(
                "No source rows. A missing input cannot establish zero.",
            ));
            return;
        };
        card().show(ui, |ui| {
            fill(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(headline(self.role.filename(), 17.));
                let filter = ui.add(
                    TextEdit::singleline(&mut self.filter)
                        .id_salt(("source-search", self.role))
                        .char_limit(128)
                        .desired_width(193.)
                        .hint_text("Find ID or value"),
                );
                crate::accessibility::edit(&filter, "Find source ID or value");
                if ui.is_enabled()
                    && crate::accessibility::shortcut(ui.ctx(), Modifiers::COMMAND, Key::F)
                {
                    filter.request_focus();
                    filter.scroll_to_me(Some(Align::Center));
                }
            });
            let c = &sheet.counts;
            ui.label(small(format!(
                "{} admitted   ·   {} distinct   ·   {} rejected   ·   {} duplicates",
                c.admitted, c.distinct, c.rejected, c.duplicates
            )));
            if let Some(s) = &sheet.unbound {
                ui.label(body(s).color(RED));
            }
            let search = self.filter.to_ascii_lowercase();
            if self
                .matches
                .as_ref()
                .is_none_or(|s| s.root != v.identity || s.role != self.role || s.query != search)
            {
                self.matches = Some(Matches::collect(d, self.role, &search));
            }
            let matches = &self.matches.as_ref().expect("initialized matches").indices;
            if let Some((r, id)) = self.focus
                && r == self.role
                && !matches.contains(id)
            {
                ui.label(small("Selected row is outside the current filter.").color(AMBER));
            }
            if matches.len() == 0 {
                ui.label(small("No matching lines."));
            }
            let mut list = ScrollArea::vertical()
                .id_salt(("rows", self.role))
                .max_height(255.);
            let move_row = crate::accessibility::move_request(ui);
            if let Some(back) = move_row {
                let selected =
                    self.focus
                        .filter(|(role, _)| *role == self.role)
                        .and_then(|(_, id)| match matches {
                            RowIndex::All(len) => {
                                (id > 0 && id as usize <= *len).then(|| id as usize - 1)
                            }
                            RowIndex::Filtered(rows) => rows.binary_search(&id).ok(),
                        });
                if let Some(index) = crate::accessibility::adjacent(matches.len(), selected, back) {
                    self.focus = Some((self.role, matches.ordinal(index)));
                    let step = 29. + ui.spacing().item_spacing.y;
                    list = list.vertical_scroll_offset((index as f32 * step - 96.).max(0.));
                    ui.ctx().request_repaint();
                }
            }
            ui.label(small(format!(
                "{} matches   Ctrl+F to find   F3 next   Shift+F3 previous",
                matches.len()
            )));
            crate::accessibility::region(
                list.show_rows(ui, 29., matches.len(), |ui, range| {
                    for index in range {
                        let n = matches.ordinal(index);
                        ui.horizontal(|ui| {
                            let row = record_at(sheet, n);
                            if ui
                                .push_id((&v.identity, self.role, n), |ui| {
                                    tab(
                                        ui,
                                        &format!("{}-{n}", self.role),
                                        self.focus == Some((self.role, n)),
                                    )
                                })
                                .inner
                                .clicked()
                            {
                                self.focus = Some((self.role, n))
                            }
                            ui.label(body(ellipsis(
                                &row.map(brief).unwrap_or_else(|| "Excluded row".into()),
                                24,
                            )));
                            if let Some(reason) = event_conflict(v, self.role, n) {
                                ui.label(small(format!("Conflict · {reason}")).color(RED));
                            }
                            if let Some(diag) = diagnostics_at(&sheet.diagnostics, n).next() {
                                ui.label(small(&diag.reason).color(AMBER));
                            }
                        });
                    }
                }),
                ui,
                "Source rows",
            );
        });
    }
    fn record(&self, ui: &mut Ui, d: &Draft) {
        let r = self.role;
        ui.label(headline(r.human(), 18.));
        let Some(sh) = d.view().sources.get(&r) else {
            ui.label(body("Source omitted."));
            return;
        };
        if let Some(meta) = d.view().origin.get(&r) {
            ui.label(mono(format!("{}  ·  {}", meta.revision, meta.cut)));
            ui.label(small(if let Some(time) = meta.known {
                format!("Known at {} UTC", clock(time))
            } else {
                "Knowledge time unverified".into()
            }));
            ui.label(small(format!(
                "Expected distinct count: {}",
                meta.expected.map_or("open".to_string(), |x| x.to_string())
            )));
        }
        ui.separator();
        egui::CollapsingHeader::new("Source and reader fingerprints")
            .id_salt(("pins", r))
            .show(ui, |ui| {
                ui.label(caption("SOURCE · SHA-256"));
                ui.add(Label::new(mono(&sh.sha256)).wrap().selectable(true));
                ui.label(caption("ISOLATED READER · SHA-256"));
                ui.add(
                    Label::new(mono(twin_runtime::reader_digest()))
                        .wrap()
                        .selectable(true),
                );
            });
        let Some((_, n)) = self.focus.filter(|(a, _)| *a == r) else {
            ui.label(small(
                "Select a data row to inspect its original cells and byte offsets.",
            ));
            return;
        };
        let Some(loc) = sh.lines.get((n as usize).saturating_sub(1)) else {
            return;
        };
        ui.label(headline(format!("{}-{n}", r.id()), 16.));
        ui.label(mono(format!(
            "Bytes [{}, {})",
            loc.line.start, loc.line.end
        )));
        if let Some(row) = record_at(sh, n) {
            ui.label(small(time_label(row.time)));
        }
        let joins = if r == Role::O1 {
            d.view().join_diagnostics.as_slice()
        } else {
            &[]
        };
        for x in diagnostics_at(&sh.diagnostics, n).chain(diagnostics_at(joins, n)) {
            ui.label(headline(format!("{} · field {}", x.reason, x.key), 13.).color(AMBER));
        }
        let data = &d.files()[&r];
        if sh.unbound.is_some() || loc.cells.len() != r.header().split(',').count() {
            ui.label(small(
                "Unmapped row. Full line shown without a column mapping.",
            ));
            if let Some(x) = data.get(loc.line.start as usize..loc.line.end as usize) {
                ui.add(
                    Label::new(mono(String::from_utf8_lossy(x)))
                        .wrap()
                        .selectable(true),
                );
            }
            return;
        }
        for (column, name) in r.header().split(',').enumerate() {
            let Some(cell) = d.view().cell_span(r, n, column) else {
                continue;
            };
            ui.horizontal(|ui| {
                ui.label(caption(name.to_uppercase()));
                ui.label(mono(format!("[{}, {})", cell.start, cell.end)));
            });
            if let Some(x) = data.get(cell.start as usize..cell.end as usize) {
                ui.add(
                    Label::new(body(String::from_utf8_lossy(x)))
                        .wrap()
                        .selectable(true),
                );
            }
            ui.separator();
        }
    }
    fn can_edit_notes(&self) -> bool {
        self.work.is_none()
            && self.failed.is_none()
            && self
                .applied
                .as_ref()
                .is_some_and(|d| d.view().scope == Audience::Full && d.can_save())
    }
    fn history(&mut self, ui: &mut Ui) {
        let full = self
            .applied
            .as_ref()
            .is_some_and(|d| d.view().scope == Audience::Full)
            && self.history_scope == Audience::Full;
        if full && !self.can_edit_notes() {
            ui.label(body("Notes are disabled for this preview. Resolve unrecognized inputs or confirm the retained revision first.").color(AMBER));
            ui.add_space(8.);
        }
        if full && self.can_edit_notes() {
            card().show(ui,|ui|{
                fill(ui);
                ui.label(headline("Inspection notes",18.));
                ui.label(small("Optional local notes. Save the revision to keep them. They never enter a transfer."));
                let key=&self.applied.as_ref().unwrap().view().identity;
                if let Some(draft)=self.note_drafts.get(key){
                   ui.label(small("An unsaved local draft is available. Closing the app discards unsaved text.").color(AMBER));
                   if action(ui,"Restore unsaved draft",false).clicked(){
                       self.notes=draft.clone();self.notes_dirty=true;
                   }
                }
                if self.notes_dirty{ui.label(small("Unsaved changes").color(AMBER));}
                let notes=&mut self.notes;
                Grid::new("handover-notes").num_columns(2).spacing([18.,6.]).show(ui,|ui|{
                   for (label,value) in [("Reviewer",&mut notes.actor),("Open question",&mut notes.question),("Unresolved step",&mut notes.unresolved),("Next owner",&mut notes.next_owner),("Completed steps",&mut notes.completed)]{
                     let prompt=ui.label(body(label));
                     let response=ui.add(TextEdit::singleline(value).char_limit(256).desired_width(390.)).labelled_by(prompt.id);
                     crate::accessibility::edit(&response,label);
                     if response.changed(){self.notes_dirty=true;}
                     ui.end_row();
                   }
                });
                ui.label(small(format!("Active check · {}  /  {}",field_label(self.field),if self.field=="events"{"Inbound conversation"}else{"Configuration"})));
            });
            ui.add_space(8.);
        }
        card().show(ui,|ui|{
   fill(ui);
   ui.label(headline("Saved revisions",20.));
   ui.label(body("Select a catalog and audience. Opening a revision recomputes its answer from the saved sources."));
   ui.horizontal_wrapped(|ui|{
    let was=self.history_scope;
    ui.radio_value(&mut self.history_scope,Audience::Full,"Full");
    ui.radio_value(&mut self.history_scope,Audience::Limited,"Limited");
    if self.history_scope!=was{self.entries.clear();self.catalog=None;}
    if action(ui,"Choose catalog…",true).clicked()&&let Some(p)=picker().add_filter("Local catalog",&["sqlite3","db"]).pick_file(){self.queue(Job::History(p,self.history_scope),ui.ctx());}
    if let Some(db)=self.catalog.clone()&&action(ui,"Refresh",false).clicked(){self.queue(Job::History(db,self.history_scope),ui.ctx());}
   });
   if let Some(path)=&self.catalog{ui.label(small(format!("Catalog · {}",path.file_name().unwrap_or_default().to_string_lossy()))).on_hover_text(path.display().to_string());}
   if self.entries.is_empty(){ui.label(small("No revisions listed. Choose or refresh a catalog."));}
   let mut choice=None;
   for row in &self.entries{
    ui.horizontal_wrapped(|ui|{
     if tab(ui,&format!("Revision {}",row.id),self.record.as_ref().is_some_and(|a|a.matches(self.catalog.as_ref(),self.history_scope,row))).clicked(){choice=Some((row.id,row.identity.clone()))}
     ui.label(mono(&row.created));ui.label(small(format!("{} inputs",row.files)));
     if row.current{badge(ui,"Latest",BRAND,ICE)}
    });
    ui.label(mono(&row.identity));ui.separator();
   }
   if let (Some((id,identity)),Some(path))=(choice,self.catalog.clone()){self.queue(Job::Saved(path,id,self.history_scope,identity),ui.ctx())}
  });
    }
    fn share(&mut self, ui: &mut Ui, d: &Draft) {
        card().show(ui,|ui|{
          fill(ui);
          ui.label(caption("SIGNED TRAINING HANDOFF"));
          let who=if d.view().scope==Audience::Limited{"Reader2 · limited"}else{"Reader1 · full"};
          ui.label(headline(who,20.));
          if d.view().public_case.is_some_and(|n|matches!(n,1|5|10|13|21|212|exercise::F25)){
           ui.label(body("Build the permitted role files and check them against the independent signature. The app reopens the new folder before publishing it. Synthetic data only."));
           if action(ui,"Write verified training folder…",true).clicked()&&let Some(out)=picker().set_file_name("Orders-signed").save_file(){
             if let Some(Err(e))=self.folder.as_ref().map(|root|twin_runtime::input::disjoint(root,&out)){self.status=Some((e.to_string(),true))}
             else{self.queue(Job::Issue(d.clone(),out,self.viewer.current_profile()),ui.ctx())}
           }
          }else{ui.label(body("No external authorization for this revision. Select X01, X05, X10, X13 or the large event exercise to try this workflow."));}
          if tab(ui,"Open signed evidence  →",false).clicked()&&self.work.is_none(){self.viewer.enter()}
        });
        ui.add_space(9.);
        card().show(ui,|ui|{
   fill(ui);ui.label(caption("PUBLIC PRACTICE   /   X10"));
   ui.label(headline("Limited handoff",21.));
   ui.label(body("The Reader2 example contains only listener inventory and pool membership. A new folder holds unsigned CBOR files. The app reads them back against a fresh computation."));
   ui.label(body("This comparison cannot authenticate a recipient. Protected transfer is unavailable in this version.").color(AMBER));
   ui.add_space(8.);
   let permitted=d.can_limit();
   if !permitted{ui.label(small("Only the exact public listener and member inputs can supply this example. No data will be written."));}
   if ui.add_enabled_ui(permitted,|ui|action(ui,"Write limited example…",true)).inner.clicked()&&let Some(p)=picker().set_file_name("Orders-limited").save_file(){
    let check=self.folder.as_ref().map(|root|twin_runtime::input::disjoint(root,&p));
    if let Some(Err(e))=check{self.status=Some((e.to_string(),true))}
    else{self.queue(Job::Export(d.clone(),p),ui.ctx())}
   }
   if action(ui,"Compare an existing example…",false).clicked()&&let Some(p)=picker().pick_folder(){self.queue(Job::Compare(p),ui.ctx())}
  });
    }
}
/// A job completion already wakes the UI immediately. The existing 100 ms
/// pending-work timer supplies animation ticks without spinning up a full
/// frame for every refresh while the CPU is needed for verification.
fn pending_indicator(ui: &mut Ui) {
    let size = ui.spacing().interact_size.y.min(18.0);
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    if ui.is_rect_visible(rect) {
        let angle = ui.input(|i| (i.time * std::f64::consts::TAU) as f32);
        let radius = (size * 0.5 - 2.).max(0.);
        ui.painter()
            .circle_stroke(rect.center(), radius, Stroke::new(1.5_f32, ICE));
        ui.painter()
            .circle_filled(rect.center() + Vec2::angled(angle) * radius, 2., BRAND);
    }
}

impl eframe::App for App {
    // Keep the same opaque background during loading on both renderers.
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        PAPER.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        if let Some(cadence) = &mut self.cadence {
            cadence.begin(ctx.cumulative_frame_nr());
        }
        #[cfg(feature = "capture")]
        self.during_load();
        self.poll(ctx);
        #[cfg(feature = "capture")]
        self.verify_capture_route();
        if self.scaling {
            if self.scale.show(ctx) {
                self.scaling = false;
                self.extending = true;
                ctx.request_repaint();
            }
            #[cfg(feature = "capture")]
            if let Some(qa) = &mut self.scale_capture {
                qa.frame(ctx, &self.scale);
            }
            return;
        }
        self.scale.guard_close(ctx);
        if self.extending {
            if self.extension.show(ctx) {
                self.extending = false;
                if self.extension.take_scale() {
                    self.scaling = true;
                } else {
                    self.comparison.enter(ctx);
                }
                ctx.request_repaint();
            }
            return;
        }
        if self.comparison.active {
            match self.comparison.show(ctx) {
                compare::Route::Extend => self.extending = true,
                compare::Route::Stay => {}
                compare::Route::Explain => self.desk.enter(ctx),
                compare::Route::Evidence => {
                    if self.applied.is_none() && self.work.is_none() {
                        self.queue(Job::Example(self.example), ctx);
                    }
                }
            }
            return;
        }
        if self.desk.visible() {
            self.desk.show(ctx);
            if self.desk.take_compare() {
                self.comparison.enter(ctx);
                return;
            }
            if !self.desk.visible() && self.applied.is_none() && self.work.is_none() {
                self.queue(Job::Example(self.example), ctx);
            }
            return;
        }
        if self.plain.is_some() {
            self.plain_view(ctx);
            #[cfg(feature = "capture")]
            if self.capture.case.is_some() {
                self.capture_signed(ctx);
            }
            return;
        }
        if self.viewer.visible() {
            self.viewer.show(ctx);
            #[cfg(feature = "capture")]
            if self.viewer.qa_ready() {
                self.capture_signed(ctx)
            }
            return;
        }
        if crate::accessibility::shortcut(ctx, Modifiers::COMMAND, Key::O) && self.work.is_none() {
            self.pick()
        }
        if crate::accessibility::shortcut(ctx, Modifiers::COMMAND, Key::S) && self.work.is_none() {
            self.save(ctx)
        }
        if crate::accessibility::shortcut(ctx, Modifiers::COMMAND, Key::Num1) {
            self.page = Page::Inspect;
        }
        if crate::accessibility::shortcut(ctx, Modifiers::COMMAND, Key::Num2) {
            self.page = Page::Sources;
        }
        if crate::accessibility::shortcut(ctx, Modifiers::COMMAND, Key::Num3) {
            self.page = Page::History;
        }
        if crate::accessibility::shortcut(ctx, Modifiers::COMMAND, Key::Num4) {
            self.page = Page::Share;
        }
        if self.work.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100))
        }
        #[cfg(feature = "capture")]
        self.verify_capture_route();
        #[cfg(feature = "capture")]
        if self.work.is_none()
            && let Some(task) = self.capture_step(ctx)
        {
            self.queue(task, ctx);
        }
        let applied = self.applied.clone();
        let stack_details = ctx.screen_rect().width() < 990.;
        SidePanel::left("nav")
            .resizable(false)
            .exact_width(202.)
            .frame(Frame::new().fill(NAVY).inner_margin(16))
            .show(ctx, |ui| {
                crate::accessibility::region(
                    ScrollArea::vertical()
                        .id_salt("s1-scroll-nav")
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.rail(ui)),
                    ui,
                    "Workspace navigation",
                );
            });
        TopBottomPanel::top("tools")
            .frame(
                Frame::new()
                    .fill(WHITE)
                    .inner_margin(Margin::symmetric(23, 13)),
            )
            .show(ctx, |ui| self.header(ui));
        if !stack_details
            && let Some(d) = &applied
            && matches!(self.page, Page::Inspect | Page::Sources)
        {
            SidePanel::right("details")
                .exact_width(310.)
                .resizable(false)
                .frame(Frame::new().fill(WHITE).inner_margin(19))
                .show(ctx, |ui| {
                    crate::accessibility::region(
                        ScrollArea::vertical()
                            .id_salt(("evidence", self.field, self.focus))
                            .show(ui, |ui| self.inspector(ui, d)),
                        ui,
                        "Source details",
                    );
                });
        }
        CentralPanel::default()
            .frame(Frame::new().inner_margin(Margin::symmetric(22, 19)))
            .show(ctx, |ui| {
                if let Some(w) = &self.work {
                    ui.horizontal_wrapped(|ui| {
                        pending_indicator(ui);
                        ui.label(headline(w.label, 14.));
                        if let Some(name) = &w.target {
                            ui.label(small(format!("Pending · {name}")));
                        }
                        if w.cancellable && ui.button("Cancel").clicked() {
                            self.replacement=None;
                            w.cancel.store(true, Ordering::Release)
                        }
                    });
                }
                if let Some(msg) = self.failed.clone() {
                    Frame::new()
                        .fill(WARM)
                        .inner_margin(10)
                        .corner_radius(7)
                        .show(ui, |ui| {
                            ui.label(body(&msg).color(RED));
                            if let Some(d) = &applied {
                                ui.label(
                                    small(format!(
                                        "Still showing {}. Saving and export are paused.",
                                        d.view().title()
                                    ))
                                    .color(AMBER),
                                );
                                if action(ui, "Keep this revision", false).clicked() {
                                    self.failed = None;
                                }
                            }
                        });
                }
                if let Some((s, bad)) = &self.status {
                    let mut close = false;
                    Frame::new()
                        .fill(if *bad { WARM } else { ICE })
                        .inner_margin(9)
                        .corner_radius(6)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button("×").clicked() {
                                    close = true
                                }
                                ui.label(body(s).color(if *bad { RED } else { BRAND }));
                            });
                        });
                    if close {
                        self.status = None
                    }
                }
                if let Some(d) = &applied {
                    let title = match self.page {
                        Page::Inspect => "Orders",
                        Page::Sources => "Source ledger",
                        Page::History => "History",
                        Page::Share => "Handoff",
                    };
                    let content=if stack_details {ScrollArea::both()}else{ScrollArea::vertical()};
                    crate::accessibility::region(content.id_salt(title)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if stack_details {ui.set_min_width(450.);}
                            ui.horizontal_wrapped(|ui| {
                                ui.label(headline(title, 29.));
                                badge(ui, &self.display, BRAND, ICE);
                                if d.view().scope == Audience::Limited {
                                    badge(ui, "Limited", AMBER, WARM)
                                }
                            });
                            ui.label(small(format!(
                                "20 Dec 2026   /   Knowledge cutoff {} UTC   /   {}",
                                clock(d.view().cutoff),
                                d.view().title()
                            )));
                            if self.folder.is_some() && d.view().scope==Audience::Limited{
                                ui.label(body("Unsigned X10 comparison. CSV rows and offsets come from the installed example. Saving records that example.").color(AMBER));
                            }
                            ui.add_space(7.);
                            match self.page {
                                Page::Inspect => self.summary(ui, d),
                                Page::Sources => self.ledger(ui, d),
                                Page::History => {
                                    ui.add_enabled_ui(!self.selection.is_pending(), |ui| {
                                        self.history(ui)
                                    });
                                }
                                Page::Share => {
                                    ui.add_enabled_ui(
                                        self.failed.is_none()
                                            && self.selection.can_export(&d.view().identity),
                                        |ui| self.share(ui, d),
                                    );
                                }
                            }
                            if stack_details && matches!(self.page,Page::Inspect|Page::Sources){
                                ui.add_space(12.);
                                card().show(ui,|ui|self.inspector(ui,d));
                            }
                        }),ui,"Active workspace");
                } else if self.work.is_none() {
                    ui.label(headline("No applied revision", 26.));
                    if action(ui, "Retry example", true).clicked() {
                        self.queue(Job::Example(1), ctx)
                    }
                }
            });
        #[cfg(feature = "capture")]
        self.capture.draw_query(ctx);
        #[cfg(feature = "capture")]
        self.verify_capture_route();
        self.choose_files(ctx);
    }
}
impl Drop for App {
    fn drop(&mut self) {
        if let Some(w) = &self.work {
            w.cancel.store(true, Ordering::Relaxed)
        }
    }
}

fn main() -> eframe::Result {
    #[cfg(not(windows))]
    if !cfg!(target_os = "linux") || verified::configured_profile().is_none() {
        eprintln!("Diagnostic desktop requires Linux and a private TWIN_PROFILE directory");
        std::process::exit(1);
    }
    #[cfg(all(not(windows), feature = "capture"))]
    if [
        "S1_CAPTURE_CASE",
        "S2_VIEW",
        "S3_VIEW",
        "S3_TOOL_VIEW",
        "S4_VIEW",
        "S5_VIEW",
    ]
    .iter()
    .any(|key| std::env::var_os(key).is_some())
    {
        eprintln!("Native capture requires Windows");
        std::process::exit(1);
    }
    let viewport = ViewportBuilder::default()
        .with_inner_size([1290., 822.])
        .with_min_inner_size([960., 640.]);
    #[cfg(feature = "capture")]
    let viewport = if std::env::var_os("S1_CAPTURE_CASE").is_some()
        || std::env::var_os("S2_VIEW").is_some()
        || std::env::var_os("S3_VIEW").is_some()
        || std::env::var_os("S3_TOOL_VIEW").is_some()
        || std::env::var_os("S4_VIEW").is_some()
        || std::env::var_os("S5_VIEW").is_some()
    {
        viewport
            .with_active(false)
            .with_taskbar(false)
            .with_position([36., 42.])
    } else {
        viewport
    };
    // Select once for the lifetime of the window. Use the same presentation
    // strategy for interactive work and for every automated capture.
    let paced = use_frame_cadence(
        twin_runtime::single_processor_mask(),
        std::env::args_os().skip(1).any(|a| a == "--native-vsync"),
    );
    #[cfg(windows)]
    {
        graphics::run(viewport, paced)
    }
    #[cfg(not(windows))]
    {
        let native = eframe::NativeOptions {
            viewport,
            vsync: !paced,
            renderer: eframe::Renderer::Glow,
            ..Default::default()
        };
        eframe::run_native(
            PRODUCT,
            native,
            Box::new(move |cc| Ok(Box::new(App::start(cc, paced)))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_swap_wait_is_the_default_except_for_one_processor() {
        assert!(!use_frame_cadence(false, false));
        assert!(!use_frame_cadence(false, true));
        assert!(use_frame_cadence(true, false));
        assert!(!use_frame_cadence(true, true));
    }

    #[test]
    fn frame_limit_charges_only_the_unspent_time_of_a_new_frame() {
        let now = std::time::Instant::now();
        let mut clock = FrameCadence::default();
        let p = FrameCadence::PERIOD;
        assert_eq!(clock.remaining(0, now), Some(Duration::ZERO));
        clock.started = Some((4, now));
        assert_eq!(clock.remaining(4, now), None);
        assert_eq!(clock.remaining(4, now + 2 * p), None);
        assert_eq!(clock.remaining(5, now), Some(p));
        assert_eq!(
            clock.remaining(5, now + Duration::from_millis(7)),
            Some(p - Duration::from_millis(7))
        );
        assert_eq!(clock.remaining(5, now + p), Some(Duration::ZERO));
        assert_eq!(
            clock.remaining(500, now + Duration::from_secs(60)),
            Some(Duration::ZERO)
        );
    }

    #[test]
    fn drawer_matches_full_scan_including_roles_after_the_last_displayed_ref() {
        let detail = reason::Detail {
            member: Member {
                native: "A".into(),
                instance: "A1".into(),
            },
            from: vec!["l1-8".into()],
            workloads: vec![],
            mappings: vec!["w1-2".into()],
        };
        for count in [0, 1, 6, 7, 8, 65_535] {
            let mut ids: Vec<_> = (1..=count).map(|i| format!("o1-{i}")).collect();
            if count > 0 {
                ids.extend(["i1", "l1-8", "l1-9", "w1-1", "w1-2"].map(String::from));
            }
            ids.sort_unstable();
            for selected in [None, Some(&detail)] {
                let old: Vec<_> = ids
                    .iter()
                    .filter(|w| {
                        selected.is_none_or(|m| {
                            !w.contains('-') || m.from.contains(w) || m.mappings.contains(w)
                        })
                    })
                    .collect();
                let refs = References {
                    witnesses: &ids,
                    detail: selected,
                };
                let mut preview = refs.iter().peekable();
                assert_eq!(preview.peek().is_none(), old.is_empty());
                assert_eq!(
                    preview.by_ref().take(12).collect::<Vec<_>>(),
                    old[..old.len().min(12)]
                );
                assert_eq!(preview.next().is_some(), old.len() > 12);
                for r in Role::ALL {
                    assert_eq!(
                        refs.has_role(r),
                        old.iter().any(|w| w.split('-').next() == Some(r.id()))
                    );
                }
            }
        }
    }

    #[test]
    fn revision_markers_are_local_to_catalog_scope_and_content() {
        let x = ActiveRecord {
            catalog: PathBuf::from("orders.sqlite3"),
            scope: Audience::Full,
            id: 2,
            identity: "old".into(),
        };
        let mut entry = Entry {
            id: 2,
            identity: "old".into(),
            created: "".into(),
            files: 6,
            current: true,
        };
        assert!(x.matches(Some(&x.catalog), Audience::Full, &entry));
        assert!(!x.matches(Some(&PathBuf::from("elsewhere.db")), Audience::Full, &entry));
        assert!(!x.matches(Some(&x.catalog), Audience::Limited, &entry));
        entry.identity = "new".into();
        assert!(!x.matches(Some(&x.catalog), Audience::Full, &entry));
    }
}

#[cfg(test)]
mod ledger_tests {
    use super::*;

    #[test]
    fn unfiltered_and_filtered_rows_keep_their_original_one_based_ordinals() {
        let rows = RowIndex::All(65_535);
        assert_eq!(rows.len(), 65_535);
        assert!(!rows.contains(0));
        assert!(rows.contains(1));
        assert!(rows.contains(65_535));
        assert!(!rows.contains(65_536));
        assert_eq!(rows.ordinal(0), 1);
        assert_eq!(rows.ordinal(65_534), 65_535);
        let filtered = RowIndex::Filtered(vec![2, 37, 65_535]);
        assert_eq!(filtered.len(), 3);
        assert!(filtered.contains(37));
        assert!(!filtered.contains(38));
        assert_eq!(filtered.ordinal(0), 2);
        assert_eq!(filtered.ordinal(2), 65_535);
        for empty in [RowIndex::All(0), RowIndex::Filtered(vec![])] {
            assert_eq!(empty.len(), 0);
            assert!(!empty.contains(1));
        }
    }

    #[test]
    fn selected_line_includes_every_diagnostic_in_original_order() {
        let diags = [
            Diagnostic::new(2, 1, "one"),
            Diagnostic::new(2, 5, "two"),
            Diagnostic::new(9, 1, "three"),
        ];
        for n in [0, 1, 2, 3, 8, 9, 10, u32::MAX] {
            let expected: Vec<_> = diags.iter().filter(|d| d.ordinal == n).collect();
            assert_eq!(diagnostics_at(&diags, n).collect::<Vec<_>>(), expected);
        }
    }

    #[test]
    fn drawer_skips_long_unrelated_prefix_without_reordering_physical_ids() {
        let detail = reason::Detail {
            member: Member {
                native: "A".into(),
                instance: "A1".into(),
            },
            from: vec!["l1-1".into()],
            workloads: vec!["WA".into()],
            mappings: (50_001..=99_998).map(|i| format!("w1-{i}")).collect(),
        };
        let mut ids: Vec<_> = (1..=99_998).map(|n| format!("w1-{n}")).collect();
        ids.extend(["l1", "l1-1", "l1-2", "w1"].map(String::from));
        ids.sort_unstable();
        let refs = References {
            witnesses: &ids,
            detail: Some(&detail),
        };
        let mut expected = vec!["l1".to_string(), "l1-1".into(), "w1".into()];
        expected.extend((50_001..=50_009).map(|n| format!("w1-{n}")));
        let mut preview = refs.iter();
        assert_eq!(
            preview.by_ref().take(12).cloned().collect::<Vec<_>>(),
            expected
        );
        assert_eq!(preview.next().unwrap(), "w1-50010");
        assert!(refs.has_role(Role::L1) && refs.has_role(Role::W1));
        assert!(!refs.has_role(Role::O1));
        let physical: Vec<_> = [1, 9, 10, 11, 99, 100, 101, 999, 10_000, 99_999]
            .map(|i| format!("w1-{i}"))
            .to_vec();
        for n in [
            0, 1, 2, 8, 9, 10, 11, 12, 98, 99, 100, 101, 102, 999, 1000, 9999, 10_000, 99_999,
            100_000,
        ] {
            for id in [format!("w1-{n}"), format!("l1-{n}"), format!("w1-0{n}")] {
                assert_eq!(physical_reference(&physical, &id), physical.contains(&id));
            }
        }
    }
}
