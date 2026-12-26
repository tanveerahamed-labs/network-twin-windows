//! Unbound synthetic evidence only. No role, observation or decision is produced.
use crate::input::{self, Dir, read_pinned, safe_file_location};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use twin_core::{MAX_LINE, MAX_ROWS, TEXT_PROTOCOL, TextReceipt, TextReply, digest};

const RAW_LIMIT: usize = 8 * 1024 * 1024;
// 100,000 compact JSON spans with offsets bounded by RAW_LIMIT fit in 4 MiB.
const JSON_LIMIT: usize = 4 * 1024 * 1024;
const RAW: &str = "capture.txt";
const RECORD: &str = "receipt.json";
const PENDING: &str = ".pending";

pub struct Capture {
    // Hold the input directory stable for the disjointness check. Never serialize it.
    source: Dir,
    text: String,
    receipt: TextReceipt,
}

impl Capture {
    pub fn receipt(&self) -> &TextReceipt {
        &self.receipt
    }

    /// Physical lines are one-based. Offsets remain zero-based UTF-8 byte ranges.
    pub fn line(&self, ordinal: u32) -> Option<&str> {
        let span = self.receipt.lines.get(ordinal.checked_sub(1)? as usize)?;
        self.text.get(span.start as usize..span.end as usize)
    }

    fn record(&self) -> Result<Vec<u8>> {
        #[derive(serde::Serialize)]
        struct Record<'a> {
            protocol: &'a str,
            tier: &'a str,
            reason: &'a str,
            receipt: &'a TextReceipt,
        }
        Ok(serde_json::to_vec(&Record {
            protocol: TEXT_PROTOCOL,
            tier: "unbound",
            reason: "No qualified source profile. Preview only.",
            receipt: &self.receipt,
        })?)
    }
}

fn active(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Acquire), "text preview cancelled");
    Ok(())
}

/// Recompute boundaries from the raw bytes, never from the guest's offsets.
fn reconcile(text: &str, receipt: &TextReceipt, stop: &AtomicBool) -> Result<()> {
    ensure!(
        (1..=RAW_LIMIT).contains(&text.len())
            && receipt.bytes == text.len()
            && (1..=MAX_ROWS).contains(&receipt.lines.len())
            && receipt.sha256 == digest(text.as_bytes()),
        "text receipt does not match the capture"
    );
    let mut spans = receipt.lines.iter();
    let mut start = 0;
    for full in text.split_inclusive('\n') {
        active(stop)?;
        let line = full
            .strip_suffix("\r\n")
            .or_else(|| full.strip_suffix('\n'))
            .unwrap_or(full);
        ensure!(
            line.len() <= MAX_LINE && !line.chars().any(|c| c != '\t' && c.is_control()),
            "invalid plain text line"
        );
        let span = spans.next().context("missing physical line")?;
        ensure!(
            span.start as usize == start && span.end as usize == start + line.len(),
            "invalid physical line range"
        );
        start += full.len();
    }
    ensure!(
        start == text.len() && spans.next().is_none(),
        "invalid end of text receipt"
    );
    active(stop)
}

fn inspect(source: Dir, bytes: Vec<u8>, stop: &AtomicBool) -> Result<Capture> {
    active(stop)?;
    ensure!((1..=RAW_LIMIT).contains(&bytes.len()), "invalid text size");
    let mut packet = Vec::with_capacity(TEXT_PROTOCOL.len() + bytes.len());
    packet.extend_from_slice(TEXT_PROTOCOL.as_bytes());
    packet.extend_from_slice(&bytes);
    let reply = crate::worker_exchange(packet, stop)?;
    active(stop)?;
    ensure!(reply.len() <= JSON_LIMIT, "oversized text reader reply");
    let reply: TextReply =
        serde_json::from_slice(&reply).map_err(|_| anyhow::anyhow!("invalid text reader reply"))?;
    ensure!(reply.protocol == TEXT_PROTOCOL, "incompatible text reader");
    let receipt = reply
        .result
        .map_err(|_| anyhow::anyhow!("reader rejected the plain text capture"))?;
    let text = String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("invalid UTF-8 capture"))?;
    reconcile(&text, &receipt, stop)?;
    Ok(Capture {
        source,
        text,
        receipt,
    })
}

/// Read one explicit file. No sibling enumeration, catalog write or automatic save.
pub fn preview(path: &Path, stop: &AtomicBool) -> Result<Capture> {
    active(stop)?;
    let (source, name) = safe_file_location(path)?;
    let ext = Path::new(&name).extension().and_then(|s| s.to_str());
    ensure!(
        ext.is_some_and(|e| ["txt", "log", "cfg"]
            .iter()
            .any(|x| e.eq_ignore_ascii_case(x))),
        "select a .txt, .log or .cfg text capture"
    );
    let file = source.open_file(&name)?;
    inspect(source, read_pinned(&file, RAW_LIMIT)?, stop)
}

fn write_once(dir: &Dir, name: &str, bytes: &[u8]) -> Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let mut file = options.open(dir.path.join(name))?;
    file.write_all(bytes)?;
    let mut permissions = file.metadata()?.permissions();
    permissions.set_readonly(true);
    file.set_permissions(permissions)?;
    file.sync_all()?;
    Ok(())
}

/// Publish only on explicit request. A failed write leaves a non-reopenable
/// directory. Never replace an existing archive or recursively remove a target.
pub fn archive(capture: &Capture, to: &Path) -> Result<()> {
    let (parent, leaf) = input::output_location(to)?;
    let target = parent.path.join(leaf);
    input::disjoint(&capture.source.path, &target)?;
    let record = capture.record()?;
    ensure!(record.len() <= JSON_LIMIT, "oversized text receipt");
    fs::create_dir(&target)?;
    let dir = Dir::open(&target)?;
    let pending = dir.path.join(PENDING);
    fs::File::create_new(&pending)?.sync_all()?;
    write_once(&dir, RAW, capture.text.as_bytes())?;
    write_once(&dir, RECORD, &record)?;
    let raw = dir.open_file(RAW)?;
    let metadata = dir.open_file(RECORD)?;
    ensure!(
        read_pinned(&raw, RAW_LIMIT)? == capture.text.as_bytes()
            && read_pinned(&metadata, JSON_LIMIT)? == record
            && dir.names(3)? == [PENDING, RAW, RECORD],
        "incomplete text archive"
    );
    // Commit last, with both verified file handles still pinned.
    fs::remove_file(pending)?;
    Ok(())
}

/// The stored receipt is never authority. Run the paired reader on the pinned
/// raw object again and compare the entire canonical record byte for byte.
pub fn reopen(folder: &Path, stop: &AtomicBool) -> Result<Capture> {
    active(stop)?;
    let dir = Dir::open(folder)?;
    ensure!(dir.names(2)? == [RAW, RECORD], "invalid text archive");
    let raw = dir.open_file(RAW)?;
    let metadata = dir.open_file(RECORD)?;
    let record = read_pinned(&metadata, JSON_LIMIT)?;
    let capture = inspect(dir, read_pinned(&raw, RAW_LIMIT)?, stop)?;
    ensure!(
        record == capture.record()? && capture.source.names(2)? == [RAW, RECORD],
        "text archive failed verification"
    );
    active(stop)?;
    Ok(capture)
}

#[cfg(test)]
mod tests {
    use super::*;
    use twin_core::Span;

    fn valid(text: &str, ranges: &[(u32, u32)]) -> bool {
        let receipt = TextReceipt {
            sha256: digest(text.as_bytes()),
            bytes: text.len(),
            lines: ranges
                .iter()
                .map(|&(start, end)| Span { start, end })
                .collect(),
        };
        reconcile(text, &receipt, &AtomicBool::new(false)).is_ok()
    }

    #[test]
    fn saved_scale_refuses_text_archive_before_creating_a_folder() -> Result<()> {
        crate::scale_io::tests::refuses_saved_scale(|dir| {
            let source = dir.with_file_name("source");
            fs::create_dir(&source)?;
            let capture = Capture {
                source: Dir::open(&source)?,
                text: "a".into(),
                receipt: TextReceipt {
                    sha256: digest(b"a"),
                    bytes: 1,
                    lines: vec![Span { start: 0, end: 1 }],
                },
            };
            let result = archive(&capture, &dir.join("archive"));
            drop(capture);
            fs::remove_dir(source)?;
            result
        })
    }

    #[test]
    fn boundaries_are_bytes_and_never_include_terminators() {
        assert!(valid("é\r\n\n\tx", &[(0, 2), (4, 4), (5, 7)]));
        assert!(valid("a\n", &[(0, 1)]));
        assert!(!valid("é", &[(0, 1)]));
        assert!(!valid("a\r\n", &[(0, 2)]));
        assert!(!valid("a\nb", &[(0, 1)]));
        assert!(!valid("a\n", &[(0, 1), (2, 2)]));
    }

    #[test]
    fn bounded_inert_text_only() {
        assert!(!valid("", &[]));
        assert!(!valid("x\r", &[(0, 2)]));
        assert!(!valid("\0", &[(0, 1)]));
        assert!(!valid("\u{85}", &[(0, 2)]));
        assert!(valid(&"x".repeat(4096), &[(0, 4096)]));
        assert!(!valid(&"x".repeat(4097), &[(0, 4097)]));
    }
}
