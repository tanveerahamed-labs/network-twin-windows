//! Private offline studies. The original source bytes and their bounded
//! result live together. Every reopen re-enters the installed isolated reader.
use crate::{
    compare,
    input::{self, Dir},
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    io::Write,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use twin_extend::{MAX_INPUT, MAX_OUTPUT, MAX_PAYLOAD, Mode, Product, Report, digest};

const ITEMS: [&str; 3] = ["input.json", "record.json", "report.json"];

fn ready(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Acquire), "review cancelled");
    Ok(())
}
fn installed() -> Result<&'static str> {
    option_env!("TWIN_EXTEND_PIN").context("use xtask to pair the Extend reader")
}
pub(crate) fn load(file: &Path, extensions: &[&str], max: usize) -> Result<Vec<u8>> {
    let (dir, name) = input::safe_file_location(file)?;
    compare::outside_staging(file)?;
    compare::outside_staging(&dir.path.canonicalize()?)?;
    ensure!(
        extensions.iter().any(|e| name.ends_with(e)),
        "unsupported input file type"
    );
    input::read_pinned(&dir.open_file(&name)?, max)
}
fn execute(bytes: &[u8], mode: Mode, payload: &[u8], stop: &AtomicBool) -> Result<Product> {
    ready(stop)?;
    let frame = twin_extend::request(bytes, mode, payload)?;
    let reply = crate::exchange_with(frame, stop, true)?;
    ready(stop)?;
    let result = twin_extend::unpack(&reply)?;
    ready(stop)?;
    Ok(result)
}
fn serialized(value: &impl Serialize, limit: usize) -> Result<Vec<u8>> {
    let mut out = serde_json::to_vec(value)?;
    out.push(b'\n');
    ensure!(out.len() <= limit, "outside the saved study limit");
    Ok(out)
}
// An absent SQLite sidecar still belongs to the existing database. Do not
// open SQLite here: that alone can create sidecars or trigger recovery.
fn outside_database_sidecars(dir: &Dir, name: &str) -> Result<()> {
    use std::io::Read;
    let Some((base, suffix)) = name.rsplit_once('-') else {
        return Ok(());
    };
    let matches = |expected: &str| {
        suffix == expected || (cfg!(windows) && suffix.eq_ignore_ascii_case(expected))
    };
    if !matches("journal") && !matches("wal") && !matches("shm") {
        return Ok(());
    }
    // Probe the original spelling through the pinned parent. On NTFS a
    // short alias of a .sqlite3 name can have the extension .SQL.
    let lower = base.to_ascii_lowercase();
    if !(lower.ends_with(".db")
        || lower.ends_with(".sqlite3")
        || (cfg!(windows) && lower.ends_with(".sql") && lower.contains('~')))
    {
        return Ok(());
    }
    match dir.path.join(base).symlink_metadata() {
        Ok(meta) if meta.is_file() && meta.len() >= 72 => {}
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => return Ok(()),
    }
    let mut header = [0u8; 72];
    dir.database_header(base)?.read_exact(&mut header)?;
    // The big-endian application IDs used by store::Catalog and
    // training::remember. Other databases do not reserve S4 output names.
    let app = &header[68..72];
    ensure!(
        &header[..16] != b"SQLite format 3\0" || (app != b"NTW1" && app != b"TC1T"),
        "choose a destination outside reserved SQLite sidecars"
    );
    Ok(())
}

pub(crate) fn fresh_file(target: &Path, data: &[u8], stop: &AtomicBool) -> Result<()> {
    ready(stop)?;
    let (dir, n) = input::safe_file_location(target)?;
    compare::guard_output(target)?;
    outside_database_sidecars(&dir, &n)?;
    ensure!(n.ends_with(".json"), "choose a new .json file");
    let path = dir.path.join(&n);
    ensure!(!path.try_exists()?, "choose a fresh file");
    #[cfg(windows)]
    {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let temp = dir
            .path
            .join(format!(".extend-{}-{nonce}.part", std::process::id()));
        let published = crate::ntfs::publish_exclusive(&temp, &path, |mut f| {
            f.write_all(data)?;
            f.sync_all()?;
            std::io::Seek::rewind(&mut f)?;
            ensure!(
                input::read_pinned(f, data.len())? == data,
                "draft bytes differ"
            );
            ready(stop)
        })?;
        ensure!(published, "destination already exists");
    }
    #[cfg(not(windows))]
    {
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    ensure!(
        input::read_pinned(&dir.open_file(&n)?, data.len())? == data,
        "check output before retrying"
    );
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Review {
    raw: Arc<[u8]>,
    report: Arc<Report>,
    origin: Option<twin_extend::Origin>,
}
impl Review {
    fn from_bytes(bytes: Vec<u8>, stop: &AtomicBool) -> Result<Self> {
        let Product::Review(reading) = execute(&bytes, Mode::Inspect, &[], stop)? else {
            anyhow::bail!("unexpected transformation")
        };
        reading.validate(&bytes)?;
        let report = reading.report(installed()?)?;
        ready(stop)?;
        Ok(Self {
            raw: bytes.into(),
            report: Arc::new(report),
            origin: None,
        })
    }
    pub fn open(file: &Path, stop: &AtomicBool) -> Result<Self> {
        ready(stop)?;
        Self::from_bytes(load(file, &[".json"], MAX_INPUT)?, stop)
    }
    pub fn example(kind: &str, slug: &str, stop: &AtomicBool) -> Result<Self> {
        ready(stop)?;
        Self::from_bytes(twin_extend::make_example(kind, slug)?, stop)
    }
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }
    pub fn report(&self) -> &Report {
        &self.report
    }
    fn transform(&self, mode: Mode, payload: &[u8], stop: &AtomicBool) -> Result<Self> {
        let Product::Input {
            source,
            attachment,
            bytes,
        } = execute(self.raw(), mode, payload, stop)?
        else {
            anyhow::bail!("transformation did not produce input")
        };
        ensure!(
            source == self.report.source && attachment == digest(payload),
            "transformation source changed"
        );
        let mut next = Self::from_bytes(bytes, stop)?;
        let operation = match mode {
            Mode::Minimize => "minimize",
            Mode::Withdraw => "withdraw",
            Mode::WithdrawRealm => "withdraw_w",
            Mode::Attach => "replace_payload",
            _ => anyhow::bail!("not a transformation"),
        };
        next.origin = Some(twin_extend::Origin {
            action: operation.into(),
            parent_input: self.report.source.clone(),
            parent_result: self.report.digest.clone(),
            previous_record: digest(&self.record(&self.report_bytes()?)?),
            payload: (mode == Mode::Attach).then_some(attachment),
        });
        ensure!(
            next.report.kind == self.report.kind,
            "transformation changed study family"
        );
        Ok(next)
    }
    pub fn withdraw_realm(&self, stop: &AtomicBool) -> Result<Self> {
        self.transform(Mode::WithdrawRealm, &[], stop)
    }
    /// Compare a newly derived review to its saved result. The saved input
    /// itself is re-evaluated before comparing the detached link.
    pub fn check_case(&self, path: &Path, stop: &AtomicBool) -> Result<()> {
        let observed = Self::reopen(path, stop)?;
        ensure!(
            self.report == observed.report
                && self.raw == observed.raw
                && self.origin == observed.origin,
            "the review, scope, or referenced parent differs"
        );
        ready(stop)
    }
    pub fn reduce(&self, withdraw: bool, stop: &AtomicBool) -> Result<Self> {
        ensure!(self.report.kind == "replay", "select a replay study");
        self.transform(
            if withdraw {
                Mode::Withdraw
            } else {
                Mode::Minimize
            },
            &[],
            stop,
        )
    }
    pub fn replace_payload(&self, file: &Path, stop: &AtomicBool) -> Result<Self> {
        ready(stop)?;
        ensure!(self.report.kind == "reader", "select a reader study");
        let bytes = load(file, &[".txt", ".jsonl"], MAX_PAYLOAD)?;
        self.transform(Mode::Attach, &bytes, stop)
    }
    fn report_bytes(&self) -> Result<Vec<u8>> {
        serialized(self.report(), MAX_OUTPUT)
    }
    fn record(&self, answer: &[u8]) -> Result<Vec<u8>> {
        serialized(
            &twin_extend::Record::new(self.report(), answer, self.origin.clone())?,
            4096,
        )
    }
    pub fn write_input(&self, file: &Path, stop: &AtomicBool) -> Result<()> {
        fresh_file(file, self.raw(), stop)
    }
    pub fn export(&self, file: &Path, stop: &AtomicBool) -> Result<()> {
        fresh_file(file, &self.report_bytes()?, stop)
    }
    pub fn verify_report(&self, file: &Path, stop: &AtomicBool) -> Result<()> {
        ready(stop)?;
        ensure!(
            load(file, &[".json"], MAX_OUTPUT)? == self.report_bytes()?,
            "report differs from the re-evaluated input"
        );
        ready(stop)
    }
    pub fn save(&self, folder: &Path, stop: &AtomicBool) -> Result<()> {
        ready(stop)?;
        compare::outside_staging(folder)?;
        let (parent, leaf) = input::safe_file_location(folder)?;
        outside_database_sidecars(&parent, &leaf)?;
        let report = self.report_bytes()?;
        let receipt = self.record(&report)?;
        compare::stage(folder, stop, |staged| {
            for (name, data) in ITEMS.into_iter().zip([self.raw(), &receipt, &report]) {
                ready(stop)?;
                staged.write(name, data)?;
            }
            ensure!(
                staged.names(ITEMS.len())? == ITEMS,
                "unexpected staged files"
            );
            outside_database_sidecars(&parent, &leaf)
        })?;
        // Publication is already committed here. A later notification cannot
        // withdraw the installed bytes or delete a competing folder.
        let stored = Dir::open(folder).context("check the published folder before retrying")?;
        self.check_saved(&stored)
    }
    fn check_saved(&self, dir: &Dir) -> Result<()> {
        ensure!(
            dir.names(ITEMS.len())? == ITEMS,
            "the saved folder must have exactly three files"
        );
        let report = self.report_bytes()?;
        let receipt = self.record(&report)?;
        let mut held = Vec::with_capacity(ITEMS.len());
        for (name, data) in ITEMS.into_iter().zip([self.raw(), &receipt, &report]) {
            let f = dir.open_file(name)?;
            ensure!(
                input::read_pinned(&f, data.len())? == data,
                "saved {name} differs from the recomputed review"
            );
            held.push(f);
        }
        ensure!(dir.names(ITEMS.len())? == ITEMS, "saved folder changed");
        Ok(())
    }
    pub fn reopen(folder: &Path, stop: &AtomicBool) -> Result<Self> {
        ready(stop)?;
        compare::outside_staging(folder)?;
        let dir = Dir::open(folder)?;
        compare::outside_staging(&dir.path.canonicalize()?)?;
        ensure!(
            dir.names(ITEMS.len())? == ITEMS,
            "select an intact saved Extend study"
        );
        let file = dir.open_file("input.json")?;
        let bytes = input::read_pinned(&file, MAX_INPUT)?;
        let mut review = Self::from_bytes(bytes, stop)?;
        let meta = dir.open_file("record.json")?;
        let ticket = input::read_pinned(&meta, 4096)?;
        let Product::Record(record) = execute(&ticket, Mode::Record, &[], stop)? else {
            anyhow::bail!("wrong saved record")
        };
        ensure!(
            record.reader == review.report.reader
                && record.source == review.report.source
                && record.kind == review.report.kind,
            "reader, family or source mismatch"
        );
        review.origin = record.origin;
        review.check_saved(&dir)?;
        ready(stop)?;
        Ok(review)
    }
    /// Independent check of the returned ranges in stable order. All profiles
    /// use the same intake. Only the pre-publication witness verification varies.
    pub fn verify_sources(&self, workers: usize, stop: &AtomicBool) -> Result<()> {
        ensure!(
            matches!(workers, 1 | 4 | 16),
            "expected 1, 4 or 16 evidence checkers"
        );
        ready(stop)?;
        let slots = &self.report.anchors;
        let width = if crate::single_processor_mask() { 1 } else { 2 };
        let mut checked = 0;
        for first in (0..workers).step_by(width) {
            ready(stop)?;
            let count = std::thread::scope(|scope| -> Result<usize> {
                let mut group = Vec::new();
                for lane in first..(first + width).min(workers) {
                    group.push(
                        std::thread::Builder::new()
                            .name(format!("study-{lane}"))
                            .spawn_scoped(scope, move || -> Result<usize> {
                                let mut verified = 0;
                                for a in slots.iter().skip(lane).step_by(workers) {
                                    ready(stop)?;
                                    let selected = self
                                        .raw
                                        .get(a.start as usize..a.end as usize)
                                        .context("source range changed")?;
                                    ensure!(digest(selected) == a.sha256, "source mismatch");
                                    verified += 1;
                                }
                                Ok(verified)
                            })?,
                    );
                }
                let mut total = 0;
                for j in group {
                    total += j.join().map_err(|_| anyhow::anyhow!("checker stopped"))??;
                }
                Ok(total)
            })?;
            checked += count;
        }
        ensure!(checked == slots.len(), "incomplete source check");
        ready(stop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_cancelled_review_never_reaches_a_reader() {
        let stop = AtomicBool::new(true);
        assert!(
            Review::example("reader", "ignored", &stop)
                .unwrap_err()
                .to_string()
                .contains("cancelled")
        );
        assert!(
            Review::open(Path::new("nonexistent.json"), &stop)
                .unwrap_err()
                .to_string()
                .contains("cancelled")
        );
    }
}
