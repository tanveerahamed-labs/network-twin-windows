//! S3 local reviews. Every saved investigation re-enters the typed reader
//! and is recomputed. Reporting and recovery observations are distinct.
pub mod lifecycle;
pub mod tools;

use crate::input::{self, Dir};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use twin_compare::{
    case::{self, Direction, Document, Evidence, Focus, Output, Study},
    change, guide,
    handoff::{self, Audience, Delivery, Manifest, Reconciliation, Report},
    intake, query, waves,
    workbook::{self, Workbook},
};
use twin_core::digest;

fn check(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Acquire), "cancelled");
    Ok(())
}
fn decode<T: DeserializeOwned>(kind: u8, raw: &[u8], stop: &AtomicBool) -> Result<T> {
    check(stop)?;
    ensure!((1..=intake::MAX).contains(&raw.len()), "input size limit");
    let mut packet = Vec::with_capacity(intake::PREFIX.len() + 1 + raw.len());
    packet.extend_from_slice(intake::PREFIX);
    packet.push(kind);
    packet.extend_from_slice(raw);
    let bytes = crate::worker_exchange(packet, stop)?;
    ensure!(
        bytes.len() <= intake::MAX + 4096,
        "bounded reader reply required"
    );
    let (out, rest) =
        postcard::take_from_bytes::<std::result::Result<intake::Intake, String>>(&bytes)
            .map_err(|_| anyhow::anyhow!("invalid S3 reader response"))?;
    let parsed = out.map_err(anyhow::Error::msg)?;
    ensure!(
        rest.is_empty() && parsed.source == digest(raw) && parsed.normal.len() <= intake::MAX,
        "intake changed"
    );
    check(stop)?;
    Ok(serde_json::from_slice(&parsed.normal)?)
}
fn read(path: &Path, ext: &str, limit: usize) -> Result<Vec<u8>> {
    let (dir, name) = input::safe_file_location(path)?;
    ensure!(name.ends_with(ext), "expected a {ext} file");
    input::read_pinned(&dir.open_file(&name)?, limit)
}
fn put(dir: &Dir, name: &str, data: &[u8]) -> Result<()> {
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.path.join(name))?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    ensure!(
        input::read_pinned(&dir.open_file(name)?, data.len())? == data,
        "write verification failed"
    );
    Ok(())
}
fn staging(n: &str) -> bool {
    n.strip_prefix(".compare-")
        .and_then(|x| x.strip_suffix(".part"))
        .and_then(|x| x.split_once('-'))
        .is_some_and(|(pid, tick)| pid.parse::<u32>().is_ok() && tick.parse::<u128>().is_ok())
}
pub(crate) fn outside_staging(path: &Path) -> Result<()> {
    for part in path.ancestors().filter_map(Path::file_name) {
        if let Some(name) = part.to_str() {
            ensure!(
                !staging(&name.to_ascii_lowercase()),
                "an unpublished draft cannot be used as a saved review or destination"
            );
        }
    }
    Ok(())
}
// Recognize canonical headers only for preservation. Never use this test to
// admit an archive or trust its contents. Its own reader still verifies it.
fn marker(dir: &Dir, name: &str, prefix: &[u8]) -> Result<bool> {
    // Unrelated short documents never need to be opened.
    Ok(
        dir.path.join(name).symlink_metadata()?.len() >= prefix.len() as u64
            && dir.has_storage_marker(name, prefix)?,
    )
}

fn recipient_folder(dir: &Dir) -> Result<bool> {
    let receipt = regular(dir, "receipt.json")?;
    let report = regular(dir, "report.json")?;
    if receipt && report {
        // Reserve the exact two-file shape even if neither member decodes.
        // A workbook beside both files is also strong evidence of a handover.
        let entries = dir
            .path
            .read_dir()?
            .take(3)
            .collect::<std::io::Result<Vec<_>>>()?;
        if entries.len() <= 2 || regular(dir, "sockets.xlsx")? {
            return Ok(true);
        }
    }
    // Extra entries or a missing counterpart already break verification.
    // Either surviving header still identifies a private delivery.
    Ok(
        (receipt && marker(dir, "receipt.json", br#"{"delivery_ref":""#)?)
            || (report && marker(dir, "report.json", br#"{"format":"orders-handoff/"#)?),
    )
}

fn revision_member(dir: &Dir) -> Result<bool> {
    let record = regular(dir, "record.json")?;
    let source = regular(dir, "source.json")?;
    let result = regular(dir, "result.json")?;
    // Keep damaged revisions recognizable even after one member is lost.
    Ok((source && result)
        || (record
            && (source
                || result
                || regular(dir, "assets.xlsx")?
                || marker(
                    dir,
                    "record.json",
                    br#"{"format":"network-twin/local-revision/"#,
                )?)))
}

fn regular(dir: &Dir, name: &str) -> Result<bool> {
    match dir.path.join(name).symlink_metadata() {
        Ok(meta) => Ok(meta.is_file()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

// Both the signed recipient and unsigned comparison reader require the
// complete inventory. Intake has no projection, Original also has objects.
fn transfer(dir: &Dir) -> Result<bool> {
    // A damaged manifest does not make the signed recipient folder writable.
    if regular(dir, "manifest.sig")? && marker(dir, "manifest.sig", &[0xd2, 0x84])? {
        return Ok(true);
    }
    if !regular(dir, "manifest.cbor")? {
        return Ok(false);
    }
    // Both wire::package and envelope::header require this exact CBOR
    // prefix (15 keys, version [1, 0], Example, N, case pair). Preserve
    // even a damaged or download-marked transfer. Only the actual reader
    // may admit the manifest, signatures and payloads as evidence.
    marker(
        dir,
        "manifest.cbor",
        b"\xaf\x01\x82\x01\x00\x02\x67Example\x03\x61N\x04\x82",
    )
}

/// A single extra entry can invalidate a saved folder. Check while the
/// destination and its ancestors are held, before creating even a draft.
fn outside_saved_review(dir: &Dir) -> Result<()> {
    outside_staging(&dir.path)?;
    let canonical = dir.path.canonicalize()?;
    outside_staging(&canonical)?;
    let contains = |name: &str| regular(dir, name);
    if contains("receipt.json")? {
        ensure!(
            !(contains("capture.txt")?
                && marker(
                    dir,
                    "receipt.json",
                    format!(r#"{{"protocol":"{}","#, twin_core::TEXT_PROTOCOL).as_bytes()
                )?),
            "choose a destination outside a text archive"
        );
        ensure!(
            !(contains("question.json")?
                && contains("answer.json")?
                && marker(dir, "receipt.json", br#"{"format":"local-explanation/1","#)?),
            "choose a destination outside a saved explanation"
        );
    }
    ensure!(
        !(contains("lineage.json")?
            && marker(
                dir,
                "lineage.json",
                br#"{"format":"service-history-lineage","#
            )?),
        "choose a destination outside saved lineage"
    );
    // The T1 authority reader requires these four files and canonical
    // detached COSE_Sign1 signatures (tag 18, four-element array).
    ensure!(
        !(contains("grant.json")?
            && contains("source.json")?
            && contains("grant.sig")?
            && contains("source.sig")?
            && marker(dir, "grant.sig", &[0xd2, 0x84])?
            && marker(dir, "source.sig", &[0xd2, 0x84])?),
        "choose a destination outside a training authority"
    );
    ensure!(!transfer(dir)?, "choose a destination outside a transfer");
    if let Some(leaf) = canonical.file_name().and_then(|n| n.to_str())
        && ["roles", "objects", "projection"]
            .iter()
            .any(|part| leaf.eq_ignore_ascii_case(part))
        && let Some(parent) = dir.path.parent().filter(|p| p.file_name().is_some())
    {
        ensure!(
            !transfer(&Dir::open(parent)?)?,
            "choose a destination outside a transfer"
        );
    }
    ensure!(
        !(contains("review.json")?
            && contains("investigation.json")?
            && contains("question.json")?
            && contains("result.json")?),
        "choose a destination outside saved reviews"
    );
    ensure!(
        !(contains("record.json")? && contains("input.json")? && contains("report.json")?),
        "choose a destination outside a saved evidence study"
    );
    ensure!(
        !recipient_folder(dir)?,
        "choose a destination outside a recipient handover"
    );
    if let Ok(names) = dir.names(6) {
        ensure!(
            names.is_empty()
                || !names
                    .iter()
                    .all(|n| twin_core::Role::from_name(n).is_some()),
            "choose a destination outside an Orders input folder"
        );
    }
    // Only revision-NNNN children belong to a history. Do not probe an
    // unrelated sibling while writing inside an ordinary working directory.
    let revision = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            name.to_ascii_lowercase()
                .strip_prefix("revision-")
                .is_some_and(|n| n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit()))
        });
    ensure!(
        !(revision && revision_member(dir)?),
        "choose a destination outside saved history"
    );
    for parent in dir
        .path
        .ancestors()
        .take(if revision { 2 } else { 1 })
        .take_while(|p| p.file_name().is_some())
    {
        let first = parent.join("revision-0001");
        match first.symlink_metadata() {
            Ok(meta) if meta.is_dir() => {
                let existing = Dir::open(&first)?;
                ensure!(
                    !revision_member(&existing)?,
                    "choose a destination outside saved history"
                );
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(())
}

/// Use this for preflight before publishing a review with multiple outputs.
/// The actual write repeats the check while holding the destination open.
pub fn guard_output(path: &Path) -> Result<()> {
    let (parent, _) = input::safe_file_location(path)?;
    outside_saved_review(&parent)
}
fn fresh(path: &Path, ext: &str, bytes: &[u8]) -> Result<()> {
    let (parent, name) = input::safe_file_location(path)?;
    outside_saved_review(&parent)?;
    ensure!(name.ends_with(ext), "expected {ext}");
    put(&parent, &name, bytes)
}
pub fn emit_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let raw = serde_json::to_vec_pretty(value)?;
    ensure!(
        raw.len() <= case::INPUT_LIMIT,
        "export outside the one MiB input limit"
    );
    fresh(path, ".json", &raw)
}
pub fn question(
    study: Study,
    name: &str,
    path: Option<&Path>,
    stop: &AtomicBool,
) -> Result<Document> {
    if let Some(path) = path {
        let q: Document = decode(
            intake::QUESTION,
            &read(path, ".json", case::INPUT_LIMIT)?,
            stop,
        )?;
        q.bounds()?;
        ensure!(q.study() == study, "question type differs");
        Ok(q)
    } else {
        Document::example(study, name)
    }
}
fn local_ref() -> Result<String> {
    // Audience-local transport identifier. No source identity or withheld
    // row contributes to it; review equality is checked independently.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    twin_compare::fingerprint(&(
        "transfer/1",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)?
            .as_nanos()
            .to_string(),
        NEXT.fetch_add(1, Ordering::Relaxed),
    ))
}
pub(crate) struct Temporary {
    dir: Option<Dir>,
    saved: Vec<(String, String)>,
}
impl std::ops::Deref for Temporary {
    type Target = Dir;
    fn deref(&self) -> &Dir {
        self.dir.as_ref().expect("live staging directory")
    }
}
impl Temporary {
    pub(crate) fn write(&mut self, name: &str, bytes: &[u8]) -> Result<()> {
        // Never register a name as ours until our exclusive file was published.
        // A failed prefix is removed via its still-held handle on Windows.
        #[cfg(windows)]
        {
            use std::io::Seek;
            let scratch = self.path.join(format!(
                ".write-{}-{}.part",
                std::process::id(),
                self.saved.len()
            ));
            let target = self.path.join(name);
            let done = crate::ntfs::publish_exclusive(&scratch, &target, |mut file| {
                file.write_all(bytes)?;
                file.sync_all()?;
                file.rewind()?;
                ensure!(
                    input::read_pinned(file, bytes.len())? == bytes,
                    "draft bytes differ"
                );
                Ok(())
            })?;
            ensure!(done, "an unowned destination already exists");
        }
        #[cfg(not(windows))]
        put(self, name, bytes)?;
        self.saved.push((name.to_owned(), digest(bytes)));
        ensure!(
            input::read_pinned(&self.open_file(name)?, bytes.len())? == bytes,
            "staged content differs"
        );
        Ok(())
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.take() {
            // Remove only matching files created by this exact attempt.
            // Never recurse into a directory or touch unrelated files.
            for (name, expected) in &self.saved {
                let same = dir
                    .open_file(name)
                    .and_then(|f| input::read_pinned(&f, case::RESULT_LIMIT))
                    .is_ok_and(|bytes| digest(&bytes) == *expected);
                if same {
                    let _ = std::fs::remove_file(dir.path.join(name));
                }
            }
            let path = dir.path.clone();
            drop(dir);
            let _ = std::fs::remove_dir(path);
        }
    }
}
pub(crate) fn stage<T>(
    folder: &Path,
    stop: &AtomicBool,
    work: impl FnOnce(&mut Temporary) -> Result<T>,
) -> Result<T> {
    check(stop)?;
    let (parent, name) = input::safe_file_location(folder)?;
    outside_saved_review(&parent)?;
    stage_in(&parent, &name, stop, work)
}
/// Only a verified history append may publish a member inside a review.
/// Callers choose either a checked fresh destination or the held history root.
fn stage_in<T>(
    parent: &Dir,
    name: &str,
    stop: &AtomicBool,
    work: impl FnOnce(&mut Temporary) -> Result<T>,
) -> Result<T> {
    check(stop)?;
    let target = parent.path.join(name);
    ensure!(!target.try_exists()?, "choose a fresh output folder");
    let dir = parent.path.join(format!(
        ".compare-{}-{}.part",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    ));
    std::fs::create_dir(&dir)?;
    let mut tmp = Temporary {
        dir: Some(Dir::open(&dir)?),
        saved: Vec::new(),
    };
    let value = work(&mut tmp)?;
    check(stop)?;
    ensure!(!target.try_exists()?, "output folder changed");
    drop(tmp.dir.take());
    if let Err(e) = std::fs::rename(&dir, &target) {
        tmp.dir = Dir::open(&dir).ok();
        return Err(e.into());
    }
    Ok(value)
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    format: String,
    question: String,
    answer: String,
    guidance: String,
    selection: Focus,
    root: String,
    saved_at: u64,
    delivery_ref: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    interpreted_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_manifest: Option<String>,
    binding: String,
}
impl Snapshot {
    fn bind(&self) -> Result<String> {
        let fields = (
            &self.format,
            &self.question,
            &self.answer,
            &self.guidance,
            &self.selection,
            &self.root,
            self.saved_at,
            &self.delivery_ref,
        );
        if self.format == case::FORMAT {
            // Match the exact original four-file format without adding a null field.
            ensure!(
                self.selection.phase.is_none()
                    && self.interpreted_from.is_none()
                    && self.previous_manifest.is_none(),
                "the older format cannot bind a phase or interpretation"
            );
            twin_compare::fingerprint(&fields)
        } else {
            ensure!(
                self.format == SAVED_FORMAT,
                "unsupported saved review format"
            );
            twin_compare::fingerprint(&(fields, &self.interpreted_from, &self.previous_manifest))
        }
    }
}

const SAVED_FORMAT: &str = "orders-review/2";

/// The archive is intact, but today's evaluation cannot certify its earlier
/// result. Only explicit operator choice may start a separate interpretation.
#[derive(Debug, Clone)]
pub struct ChangedResult {
    path: PathBuf,
    manifest: String,
    previous: String,
    current: String,
}
impl std::fmt::Display for ChangedResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.previous == self.current {
            return write!(
                f,
                "The saved result still matches, but this reader produced different guidance. Re-evaluate separately to preserve the earlier investigation."
            );
        }
        write!(
            f,
            "This reader computed a different result (saved {}, current {}). The saved review cannot be verified. Keep it intact. Re-evaluate the input separately to check approvals again.",
            &self.previous[..16],
            &self.current[..16]
        )
    }
}
impl std::error::Error for ChangedResult {}
impl ChangedResult {
    pub fn reinterpret(&self, now: u64, stop: &AtomicBool) -> Result<Review> {
        Review::restore(&self.path, now, stop, Some(&self.manifest))
    }
}

#[derive(Clone)]
pub struct Review {
    pub document: Arc<Document>,
    pub output: Arc<Output>,
    pub guidance: Arc<guide::Report>,
    pub focus: Focus,
    pub path: Option<PathBuf>,
    pub now: u64,
    raw: Arc<Vec<u8>>,
    saved: Option<(Focus, String)>,
    // Informational origin, never used as evidence, approval or a transport ID.
    interpreted_from: Option<String>,
    previous_manifest: Option<String>,
    original_folder: Option<PathBuf>,
}
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct Export {
    pub format: String,
    pub audience: String,
    pub version: u64,
    pub limited: bool,
    pub receipt: String,
    /// Standalone finding rows. Nested tables have independent units below.
    pub rows: usize,
    pub inventory_rows: usize,
    pub membership_rows: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub membership_total: Option<usize>,
    pub sockets: usize,
    pub observations: usize,
    pub verified: bool,
    pub can_execute: bool,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Measured {
    pub forecast_revision: String,
    pub proposal: twin_compare::Verdict,
    pub prior_approval: twin_compare::Verdict,
    pub proposal_eligible: twin_compare::Verdict,
    pub decision: twin_compare::Verdict,
    pub comparison: Vec<ObservationCheck>,
    pub external_actions: bool,
    pub review: waves::Report,
}
impl Measured {
    fn from_evidence(
        revision: &str,
        report: &change::Report,
        evidence: &waves::Input,
    ) -> Result<Self> {
        let review = change::measure(report, evidence)?;
        Ok(Self {
            forecast_revision: revision.to_owned(),
            proposal: report.technical,
            prior_approval: report.approval,
            proposal_eligible: report.decision,
            decision: twin_compare::Verdict::all([report.decision, review.decision]),
            comparison: compare_observations(&review),
            external_actions: false,
            review,
        })
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ObservationCheck {
    pub target: String,
    pub checkpoint: String,
    pub phase: waves::Phase,
    pub transactions: Vec<waves::TransactionReview>,
    /// Step-level estimate, applicable only to the candidate phase.
    pub forecast: twin_compare::Verdict,
    pub installation: twin_compare::Verdict,
    pub path: twin_compare::Verdict,
    pub service: twin_compare::Verdict,
    pub isolation: twin_compare::Verdict,
    pub accepted: twin_compare::Verdict,
    pub agrees: twin_compare::Verdict,
    pub next: String,
}
fn compare_observations(review: &waves::Report) -> Vec<ObservationCheck> {
    use twin_compare::Verdict::{Block, Clear, Hold};
    let mut checks = Vec::new();
    for step in &review.steps {
        let coherent =
            review.coherent_receipts(&step.id).is_some() && !review.has_disputed_support(&step.id);
        for cp in &step.checkpoints {
            if cp.phase == waves::Phase::Before {
                continue;
            }
            let applies = cp.phase == waves::Phase::Candidate;
            let agrees = if !applies
                || !coherent
                || cp.reported != Clear
                || cp.installed != Clear
                || step.predicted == Hold
                || cp.measured == Hold
            {
                Hold
            } else if step.predicted == cp.measured {
                Clear
            } else {
                Block
            };
            let next = if cp.reported != Clear || !coherent {
                "Establish the named operation's completion before the measurement. These readings alone cannot confirm its result."
            } else if !cp.installation_usable {
                "Supply a scoped installation reading strictly after the last effective action or fence."
            } else if !cp.service_usable {
                "Obtain an independent service window in the same scope strictly after the last effective action or fence."
            } else if cp.installed != Clear {
                "Confirm the effective state independently on every required peer."
            } else if cp.identity != Clear || cp.sessions != Clear {
                "Check the workload incarnation and surviving sessions."
            } else if cp.path != Clear || cp.isolation != Clear {
                "Review the effective path and the protected controls at this checkpoint."
            } else if cp.service != Clear {
                "The path does not establish the transaction. Check the workload and operation at the measured time."
            } else if cp.sustained.is_some_and(|v| v != Clear) {
                "Resolve prior attempts and measure again after the stabilization window."
            } else if cp.accepted != Clear {
                "Obtain the designated owner's decision for this checkpoint."
            } else {
                "Retain the scoped measurement. It applies to this interval only."
            };
            checks.push(ObservationCheck {
                target: step.target.clone(),
                checkpoint: cp.id.clone(),
                phase: cp.phase,
                transactions: cp
                    .checks
                    .iter()
                    .filter_map(|c| c.comparison.clone())
                    .collect(),
                forecast: if applies { step.predicted } else { Hold },
                installation: cp.installed,
                path: cp.path,
                service: cp.service,
                isolation: cp.isolation,
                accepted: cp.accepted,
                agrees,
                next: next.into(),
            });
        }
    }
    checks
}
impl Review {
    pub fn example(study: Study, name: &str, now: u64, stop: &AtomicBool) -> Result<Self> {
        let raw = serde_json::to_vec(&Document::example(study, name)?)?;
        Self::from_input(raw, now, stop)
    }
    pub fn load(path: &Path, now: u64, stop: &AtomicBool) -> Result<Self> {
        Self::from_input(read(path, ".json", case::INPUT_LIMIT)?, now, stop)
    }
    fn from_input(raw: Vec<u8>, now: u64, stop: &AtomicBool) -> Result<Self> {
        let q: Document = decode(intake::QUESTION, &raw, stop)?;
        q.access.authorize(now, false)?;
        if let Evidence::Query(s) = &q.evidence {
            ensure!(
                now < s.grant.expires_at.min(s.question.expires_at),
                "query outside current release interval"
            );
        }
        let answer = Output::evaluate(&q, stop)?;
        let focus = answer.focus(&q, None, Direction::Forward)?;
        let guidance = answer.guide()?;
        check(stop)?;
        Ok(Self {
            document: Arc::new(q),
            output: Arc::new(answer),
            guidance: Arc::new(guidance),
            focus,
            now,
            path: None,
            raw: Arc::new(raw),
            saved: None,
            interpreted_from: None,
            previous_manifest: None,
            original_folder: None,
        })
    }
    pub fn pinned(&self) -> bool {
        self.saved.as_ref().is_some_and(|(f, _)| *f == self.focus)
    }
    pub fn select(&mut self, id: Option<&str>, direction: Direction) -> Result<()> {
        let mut next = self.output.focus(&self.document, id, direction)?;
        next.element.clone_from(&self.focus.element);
        next.phase = self.focus.phase;
        self.output.check_focus(&self.document, &next)?;
        self.focus = next;
        Ok(())
    }
    pub fn select_element(&mut self, element: &str) -> Result<()> {
        let mut focus = self.focus.clone();
        focus.element = Some(element.into());
        self.output.check_focus(&self.document, &focus)?;
        self.focus = focus;
        Ok(())
    }
    pub fn interpreted_from(&self) -> Option<&str> {
        self.interpreted_from.as_deref()
    }
    pub fn protect_source(&self, destination: &Path) -> Result<()> {
        if let Some(p) = self.path.as_ref().or(self.original_folder.as_ref()) {
            input::disjoint(p, destination)?;
        }
        Ok(())
    }
    pub fn select_phase(&mut self, phase: twin_compare::physical::Phase) -> Result<()> {
        ensure!(
            self.output.default_phase().is_some(),
            "phase requires a physical review"
        );
        self.focus.phase = Some(phase);
        Ok(())
    }
    /// Operator context for the exact dependency witnesses of one computed
    /// finding. A later grant tick never moves the evidence cutoff.
    pub fn dependency_readings(&self, id: &str) -> Vec<&change::Read> {
        let (Evidence::Change(d), Ok(f)) = (&self.document.evidence, self.output.row(id)) else {
            return vec![];
        };
        if f.stage != "Dependency" {
            return vec![];
        }
        let Some(scope) = d.plan.dependencies.iter().find(|p| p.id == f.subject) else {
            return vec![];
        };
        let mut rows: Vec<_> = d
            .current
            .reads
            .iter()
            .filter(|r| {
                r.dependency == scope.id
                    && r.issuer == scope.issuer
                    && (scope.valid_from..scope.valid_until).contains(&r.at)
                    && r.known <= d.current.now_through
                    && f.witnesses.contains(&r.evidence)
            })
            .collect();
        rows.sort_by_key(|r| (r.known, r.at, &r.evidence, &r.revision));
        rows
    }
    pub fn grid_phase(&self) -> Option<twin_compare::physical::Phase> {
        self.focus
            .phase
            .or_else(|| self.output.finding_phase(&self.focus))
            .or_else(|| self.output.default_phase())
    }
    pub fn save(&self, folder: &Path, stop: &AtomicBool) -> Result<()> {
        self.protect_source(folder)?;
        self.document.access.authorize(self.now, false)?;
        self.output.check_focus(&self.document, &self.focus)?;
        let answer = serde_json::to_vec(&*self.output)?;
        let steps = serde_json::to_vec(&*self.guidance)?;
        ensure!(
            steps.len() <= case::RESULT_LIMIT,
            "procedure exceeds local replay budget"
        );
        let mut selection = self.focus.clone();
        // A legacy review may lack a phase. Bind the actually visible tab on a new save.
        selection.phase = self.grid_phase();
        let mut manifest = Snapshot {
            binding: String::new(),
            delivery_ref: local_ref()?,
            format: SAVED_FORMAT.into(),
            interpreted_from: self.interpreted_from.clone(),
            previous_manifest: self.previous_manifest.clone(),
            question: digest(&self.raw),
            answer: digest(&answer),
            guidance: digest(&steps),
            selection,
            root: self.output.revision.clone(),
            saved_at: self.now,
        };
        manifest.binding = manifest.bind()?;
        stage(folder, stop, |dir| {
            dir.write("question.json", &self.raw)?;
            dir.write("result.json", &answer)?;
            dir.write("investigation.json", &steps)?;
            dir.write("review.json", &serde_json::to_vec(&manifest)?)?;
            let reopened = Self::reopen(&dir.path, self.now, stop)?;
            ensure!(
                reopened.focus == manifest.selection
                    && reopened.interpreted_from == self.interpreted_from
                    && reopened.output == self.output
                    && reopened.guidance == self.guidance,
                "replay changed"
            );
            Ok(())
        })
    }
    pub fn reopen(path: &Path, now: u64, stop: &AtomicBool) -> Result<Self> {
        Self::restore(path, now, stop, None)
    }
    /// Never turn a refusal into a saved review. Only a recomputation
    /// mismatch has an explicit second path, with all file checks repeated.
    pub fn reinterpret(path: &Path, now: u64, stop: &AtomicBool) -> Result<Self> {
        match Self::reopen(path, now, stop) {
            Ok(_) => bail!("This saved review still verifies. Use reopen."),
            Err(e) => e.downcast::<ChangedResult>()?.reinterpret(now, stop),
        }
    }
    fn restore(
        path: &Path,
        now: u64,
        stop: &AtomicBool,
        expected_manifest: Option<&str>,
    ) -> Result<Self> {
        check(stop)?;
        let dir = Dir::open(path)?;
        let names = [
            "investigation.json",
            "question.json",
            "result.json",
            "review.json",
        ];
        let check_files = || -> Result<()> {
            const HINT: &str = "Select the review folder itself. It must contain only investigation.json, question.json, result.json and review.json.";
            let present = dir.names(names.len()).context(HINT)?;
            if present != names {
                let missing = names
                    .iter()
                    .find(|name| !present.iter().any(|p| p == **name))
                    .copied()
                    .unwrap_or("review.json");
                bail!("Missing {missing}. {HINT}");
            }
            Ok(())
        };
        check_files()?;
        let snapshot = dir.open_file("review.json")?;
        let input_file = dir.open_file("question.json")?;
        let result_file = dir.open_file("result.json")?;
        let guidance_file = dir.open_file("investigation.json")?;
        let meta = input::read_pinned(&snapshot, 4096)?;
        let m: Snapshot =
            serde_json::from_slice(&meta).context("unrecognized saved review record")?;
        let manifest = digest(&meta);
        ensure!(
            expected_manifest.is_none_or(|old| old == manifest),
            "the saved record changed. Reopen the original review first."
        );
        let valid = |s: &str| s.len() == 64 && s.bytes().all(|v| v.is_ascii_hexdigit());
        ensure!(
            m.binding == m.bind()?
                && serde_json::to_vec(&m)? == meta
                && m.root == m.selection.revision
                && valid(&m.root)
                && valid(&m.delivery_ref)
                && m.interpreted_from.as_deref().is_none_or(valid)
                && m.previous_manifest.as_deref().is_none_or(valid)
                && m.interpreted_from.is_some() == m.previous_manifest.is_some(),
            "saved manifest or selected revision differs"
        );
        ensure!(
            m.saved_at <= now,
            "the saved review is later than the selected review clock"
        );
        let raw = input::read_pinned(&input_file, case::INPUT_LIMIT)?;
        ensure!(m.question == digest(&raw), "saved question differs");
        let result = input::read_pinned(&result_file, case::RESULT_LIMIT)?;
        let guidance = input::read_pinned(&guidance_file, case::RESULT_LIMIT)?;
        ensure!(
            m.answer == digest(&result) && m.guidance == digest(&guidance),
            "saved result or investigation bytes differ"
        );
        let mut fresh = Self::from_input(raw, now, stop)?;
        fresh.document.access.authorize(m.saved_at, false)?;
        ensure!(
            m.format != SAVED_FORMAT
                || m.selection.phase.is_some() == matches!(fresh.document.study(), Study::Physical),
            "saved phase does not match the study"
        );
        check_files()?;
        check(stop)?;
        let changed_answer = m.root != fresh.output.revision;
        if !changed_answer {
            ensure!(
                serde_json::to_vec(&*fresh.output)? == result,
                "recomputed result bytes differ"
            );
            fresh
                .output
                .check_focus(&fresh.document, &m.selection)
                .context("saved selection is outside the verified result")?;
        }
        if changed_answer || serde_json::to_vec(&*fresh.guidance)? != guidance {
            if expected_manifest.is_none() {
                return Err(ChangedResult {
                    path: dir.path.clone(),
                    manifest,
                    previous: m.root,
                    current: fresh.output.revision.clone(),
                }
                .into());
            }
            // No old focus, stored answers, transport reference or old approval
            // status is copied. The new reader evaluated the raw input above.
            fresh.interpreted_from = Some(m.root);
            fresh.previous_manifest = Some(manifest);
            fresh.original_folder = Some(dir.path.clone());
            return Ok(fresh);
        }
        ensure!(
            expected_manifest.is_none(),
            "the input now verifies. Reopen it instead."
        );
        fresh.previous_manifest = m.previous_manifest;
        fresh.focus = m.selection.clone();
        fresh.interpreted_from = m.interpreted_from;
        fresh.saved = Some((m.selection, m.delivery_ref));
        fresh.path = Some(dir.path.clone());
        check_files()?;
        check(stop)?;
        Ok(fresh)
    }
    /// The history index cannot be mixed into a review or grant itself export.
    /// Recheck the original when exporting a previously computed projection.
    pub fn save_lineage(
        &self,
        target: &Path,
        index: &crate::lineage::Frozen,
        stop: &AtomicBool,
    ) -> Result<()> {
        self.confirm_saved(stop)?;
        self.protect_source(target)?;
        ensure!(
            self.document.access.allow_export && self.output.can_report(),
            "lineage export not permitted"
        );
        let bound = crate::lineage::Frozen::project(
            &self.document,
            &self.output,
            &self.guidance,
            &self.focus,
        )?;
        ensure!(
            bound.bytes() == index.bytes(),
            "lineage does not describe this saved review"
        );
        stage(target, stop, |dir| dir.write("lineage.json", index.bytes()))
    }
    pub fn preview(&self, scope: Audience) -> Result<Delivery> {
        Delivery::construct(&self.document, &self.output, &self.focus, scope, self.now)
    }
    pub fn page(&self, cursor: Option<&Path>, stop: &AtomicBool) -> Result<query::Page> {
        let token = cursor
            .map(|p| decode::<query::Cursor>(intake::CURSOR, &read(p, ".json", 4096)?, stop))
            .transpose()?;
        match &self.document.evidence {
            Evidence::Query(q) => query::preview(q, token.as_ref()),
            _ => query::preview(&self.output.table()?, token.as_ref()),
        }
    }
    pub fn bindings(doc: &Document) -> Result<serde_json::Value> {
        use serde_json::json;
        match &doc.evidence {
            Evidence::Inventory(i) => {
                let mut refs = std::collections::BTreeMap::new();
                for p in i.proposals.iter().filter(|p| p.submitted <= i.known_by) {
                    refs.insert(
                        p.id.clone(),
                        twin_compare::inventory::review_digest(i, &p.id)?,
                    );
                }
                Ok(json!({"proposals":refs,"authorization":false}))
            }
            Evidence::Waves(w) => {
                let mut v = *w.clone();
                waves::bind(&mut v, &w.forecast.preflight)?;
                let refs = v
                    .checkpoints
                    .iter()
                    .filter_map(|c| c.acceptance.as_ref().map(|a| (&c.id, &a.result)))
                    .collect::<std::collections::BTreeMap<_, _>>();
                let measurements = waves::measurement_keys(&v)?;
                Ok(
                    json!({"seal":v.sealed,"checkpoints":refs,"measurements":measurements,"authorization":false}),
                )
            }
            Evidence::Change(c) => {
                let report = change::evaluate(c)?;
                Ok(
                    json!({"record":report.record, "forecast":report.observation_plan,"authorization":false}),
                )
            }
            _ => bail!("this question has no decision bindings"),
        }
    }
    pub fn receipt_form(&self, name: &str, to: &Path, stop: &AtomicBool) -> Result<()> {
        self.confirm_saved(stop)?;
        handoff::Permit::for_document(&self.document, Audience::Operator, self.now)?;
        let dir = self
            .path
            .as_ref()
            .context("save and reopen the forecast first")?;
        input::disjoint(dir, to)?;
        let report = self.output.change()?;
        let form = change::measurement_form(report, name)?;
        emit_json(to, &form)
    }
    pub fn measure(&self, path: &Path, stop: &AtomicBool) -> Result<Measured> {
        input::disjoint(
            self.path
                .as_ref()
                .context("reopen a saved forecast first")?,
            path,
        )?;
        self.confirm_saved(stop)?;
        let evidence = decode(
            intake::MEASUREMENTS,
            &read(path, ".json", case::INPUT_LIMIT)?,
            stop,
        )?;
        Measured::from_evidence(&self.output.revision, self.output.change()?, &evidence)
    }
    pub fn successor(&self, path: &Path, stop: &AtomicBool) -> Result<guide::Replay> {
        let Evidence::Guide(old) = &self.document.evidence else {
            bail!("select a guided investigation")
        };
        let next = Self::load(path, self.now, stop)?;
        let Evidence::Guide(new) = &next.document.evidence else {
            bail!("successor needs a guide")
        };
        guide::replay(old, new)
    }
}
/// Workbook input is always a proposed report. The reviewer receives
/// differences and a count; it cannot replace a canonical case.
fn sheet_bytes(expected: &Workbook, stop: &AtomicBool) -> Result<Vec<u8>> {
    let bytes = workbook::write(expected)?;
    ensure!(bytes.len() <= intake::MAX, "workbook exceeds reader limit");
    let verified: Workbook = decode(intake::SHEET, &bytes, stop)?;
    ensure!(
        handoff::reconcile(expected, &verified).matches,
        "workbook did not round trip"
    );
    Ok(bytes)
}
impl Review {
    fn bound_book(&self, path: &Path, scope: Audience) -> Result<Workbook> {
        self.protect_source(path)?;
        self.preview(scope)?
            .workbook
            .context("select a physical move review")
    }
    pub fn export_book(
        &self,
        path: &Path,
        scope: Audience,
        stop: &AtomicBool,
    ) -> Result<Reconciliation> {
        let expected = self.bound_book(path, scope)?;
        let raw = sheet_bytes(&expected, stop)?;
        check(stop)?;
        fresh(path, ".xlsx", &raw)?;
        self.check_book(path, scope, stop)
    }
    pub fn check_book(
        &self,
        path: &Path,
        scope: Audience,
        stop: &AtomicBool,
    ) -> Result<Reconciliation> {
        let expected = self.bound_book(path, scope)?;
        let raw = read(path, ".xlsx", intake::MAX)?;
        let data: Workbook = decode(intake::SHEET, &raw, stop)?;
        Ok(handoff::reconcile(&expected, &data))
    }
    fn issuance(&self, permit: &handoff::Permit) -> Result<String> {
        let private = &self
            .saved
            .as_ref()
            .filter(|(f, _)| *f == self.focus)
            .context("save the selected focus before handover")?
            .1;
        // Distinguish recipient bindings without disclosing the private
        // root, the operator's selection or a link to another audience.
        twin_compare::fingerprint(&(
            "local-report/1",
            private,
            &permit.audience,
            permit.scope,
            permit.version,
        ))
    }
    fn confirm_saved(&self, stop: &AtomicBool) -> Result<()> {
        let path = self.path.as_deref().context("open a saved review")?;
        let actual = Self::reopen(path, self.now, stop)?;
        ensure!(
            self.pinned()
                && actual.saved == self.saved
                && actual.previous_manifest == self.previous_manifest
                && actual.interpreted_from == self.interpreted_from
                && actual.focus == self.focus
                && actual.output == self.output,
            "the saved review or its selected focus has changed"
        );
        Ok(())
    }
    pub fn handover(&self, dir: &Path, scope: Audience, stop: &AtomicBool) -> Result<Export> {
        let source = self
            .path
            .as_ref()
            .context("save and reopen the selected review first")?;
        input::disjoint(source, dir)?;
        self.confirm_saved(stop)?;
        let projected = self.preview(scope)?;
        projected.check()?;
        let r = &projected.report;
        let data = serde_json::to_vec(r)?;
        ensure!(
            data.len() <= intake::MAX,
            "report exceeds the recipient profile"
        );
        let book = projected
            .workbook
            .as_ref()
            .map(|w| sheet_bytes(w, stop))
            .transpose()?;
        let delivery_ref = self.issuance(&r.permit)?;
        let manifest = Manifest {
            delivery_ref,
            format: handoff::REPORT_FORMAT.into(),
            permit: r.permit.clone(),
            report: digest(&data),
            workbook: book.as_ref().map(|b| digest(b)),
        };
        let meta = serde_json::to_vec(&manifest)?;
        let receipt = digest(&meta);
        stage(dir, stop, |tmp| {
            tmp.write("report.json", &data)?;
            if let Some(bytes) = &book {
                tmp.write("sockets.xlsx", bytes)?;
            }
            tmp.write("receipt.json", &meta)?;
            let opened = read_delivery(
                &tmp.path,
                &receipt,
                &r.permit.audience,
                r.permit.version,
                self.now,
                stop,
            )?;
            ensure!(opened == projected, "preview and recipient differ");
            Ok(())
        })?;
        let opened = read_delivery(
            dir,
            &receipt,
            &r.permit.audience,
            r.permit.version,
            self.now,
            stop,
        )?;
        ensure!(opened == projected, "delivered folder differs from preview");
        Ok(Export {
            format: handoff::REPORT_FORMAT.into(),
            receipt,
            audience: r.permit.audience.clone(),
            version: r.permit.version,
            limited: scope.limited(),
            rows: r.rows.len(),
            inventory_rows: r.ledger.as_ref().map_or(0, |l| l.inventory.len()),
            membership_rows: r.ledger.as_ref().map_or(0, |l| l.membership.len()),
            membership_total: r.membership_total.map(|t| t.value),
            sockets: r.sockets,
            observations: r.observations,
            verified: true,
            can_execute: false,
        })
    }
    pub fn reconcile(&self, dir: &Path, stop: &AtomicBool) -> Result<Export> {
        self.reconcile_as(dir, None, stop)
    }
    pub fn reconcile_as(
        &self,
        dir: &Path,
        expected_scope: Option<Audience>,
        stop: &AtomicBool,
    ) -> Result<Export> {
        self.confirm_saved(stop)?;
        if let Some(p) = &self.path {
            input::disjoint(p, dir)?;
        }
        let folder = Dir::open(dir)?;
        let bytes = input::read_pinned(&folder.open_file("receipt.json")?, 4096)?;
        let m: Manifest = serde_json::from_slice(&bytes)?;
        ensure!(
            self.issuance(&m.permit)? == m.delivery_ref,
            "not associated with the selected saved review"
        );
        let scope = m.permit.scope;
        ensure!(
            expected_scope.is_none_or(|expected| expected == scope),
            "The selected report scope differs from this folder. Check Limited recipient before verifying."
        );
        let permit = handoff::Permit::for_document(&self.document, scope, m.permit.at)?;
        ensure!(permit == m.permit, "unrecognized grant");
        let receipt = digest(&bytes);
        let supplied = read_delivery(
            dir,
            &receipt,
            &permit.audience,
            permit.version,
            self.now,
            stop,
        )?;
        let expected = Delivery::construct(
            &self.document,
            &self.output,
            &self.focus,
            scope,
            m.permit.at,
        )?;
        ensure!(
            supplied == expected,
            "recipient projection differs from source review"
        );
        let r = supplied.report;
        Ok(Export {
            format: r.format,
            receipt,
            audience: permit.audience,
            version: permit.version,
            limited: scope.limited(),
            rows: r.rows.len(),
            inventory_rows: r.ledger.as_ref().map_or(0, |l| l.inventory.len()),
            membership_rows: r.ledger.as_ref().map_or(0, |l| l.membership.len()),
            membership_total: r.membership_total.map(|t| t.value),
            sockets: r.sockets,
            observations: r.observations,
            verified: true,
            can_execute: false,
        })
    }
}

/// The recipient needs the separately retained reference, a current
/// audience/version and a fresh synthetic clock. The folder cannot vouch
/// for itself. This is an integrity comparison, not digital authentication.
pub fn read_delivery(
    folder: &Path,
    expected: &str,
    audience: &str,
    version: u64,
    at: u64,
    stop: &AtomicBool,
) -> Result<Delivery> {
    let dir = Dir::open(folder)?;
    let manifest = dir.open_file("receipt.json")?;
    let bytes = input::read_pinned(&manifest, 4096)?;
    ensure!(
        digest(&bytes) == expected,
        "receipt differs from the retained reference"
    );
    let m: Manifest = serde_json::from_slice(&bytes)?;
    ensure!(
        m.delivery_ref.len() == 64
            && m.delivery_ref.bytes().all(|v| v.is_ascii_hexdigit())
            && m.format == handoff::REPORT_FORMAT
            && serde_json::to_vec(&m)? == bytes,
        "noncanonical receipt"
    );
    m.permit.check(audience, version, at)?;
    let names = if m.workbook.is_some() {
        vec!["receipt.json", "report.json", "sockets.xlsx"]
    } else {
        vec!["receipt.json", "report.json"]
    };
    ensure!(dir.names(3)? == names, "unexpected handover contents");
    let report_file = dir.open_file("report.json")?;
    let raw = input::read_pinned(&report_file, intake::MAX)?;
    ensure!(digest(&raw) == m.report, "report differs");
    let report: Report = decode(intake::REPORT, &raw, stop)?;
    ensure!(
        report.permit == m.permit && serde_json::to_vec(&report)? == raw,
        "different recipient context"
    );
    let sheet_file = m
        .workbook
        .as_ref()
        .map(|_| dir.open_file("sockets.xlsx"))
        .transpose()?;
    let workbook = if let (Some(h), Some(f)) = (&m.workbook, &sheet_file) {
        let x = input::read_pinned(f, intake::MAX)?;
        ensure!(digest(&x) == *h, "spreadsheet differs");
        Some(decode(intake::SHEET, &x, stop)?)
    } else {
        None
    };
    let view = Delivery { report, workbook };
    view.check()?;
    check(stop)?;
    ensure!(dir.names(3)? == names, "handover changed during readback");
    Ok(view)
}

/// Re-export is an explicit, separately granted copy to the same audience.
/// It cannot expand scope, renew the time window or change the receipt.
pub fn forward_delivery(
    folder: &Path,
    to: &Path,
    expected: &str,
    audience: &str,
    version: u64,
    at: u64,
    stop: &AtomicBool,
) -> Result<Export> {
    input::disjoint(folder, to)?;
    let view = read_delivery(folder, expected, audience, version, at, stop)?;
    let permit = &view.report.permit;
    ensure!(permit.may_reexport, "no redistribution permission");
    let source = Dir::open(folder)?;
    stage(to, stop, |tmp| {
        for name in source.names(3)? {
            ensure!(
                matches!(
                    name.as_str(),
                    "report.json" | "receipt.json" | "sockets.xlsx"
                ),
                "unexpected report entry"
            );
            let data = input::read_pinned(&source.open_file(&name)?, intake::MAX)?;
            tmp.write(&name, &data)?;
        }
        ensure!(
            read_delivery(&tmp.path, expected, audience, version, at, stop)? == view,
            "re-export differs"
        );
        Ok(())
    })?;
    ensure!(
        read_delivery(to, expected, audience, version, at, stop)? == view,
        "received report changed"
    );
    Ok(Export {
        format: view.report.format,
        receipt: expected.into(),
        audience: audience.into(),
        version,
        limited: permit.scope.limited(),
        rows: view.report.rows.len(),
        inventory_rows: view.report.ledger.as_ref().map_or(0, |l| l.inventory.len()),
        membership_rows: view
            .report
            .ledger
            .as_ref()
            .map_or(0, |l| l.membership.len()),
        membership_total: view.report.membership_total.map(|t| t.value),
        sockets: view.report.sockets,
        observations: view.report.observations,
        verified: true,
        can_execute: false,
    })
}
