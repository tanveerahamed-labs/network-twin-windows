//! Offline interpretation of two artificial, versioned lane reports.
//! The supplied grant and receipt are inert declarations, never authority.
use crate::{Assessment, Decision, Finding};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

mod examples;
mod native;
#[cfg(test)]
mod tests;

pub use examples::{EXAMPLES, example};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub review_tick: Option<u32>,
    pub grant: Option<Grant>,
    pub receipt: Option<Receipt>,
    pub payload: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub from: Option<u32>,
    pub until: Option<u32>,
    pub source: Option<Source>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub tick: Option<u32>,
    pub outcome: Option<String>,
    pub length: Option<u32>,
    pub sha256: Option<String>,
    pub source: Option<Source>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub vendor: Option<String>,
    pub family: Option<String>,
    pub release: Option<String>,
    pub role: Option<String>,
    pub method: Option<String>,
    pub encoding: Option<String>,
    pub interpretation: Option<String>,
    pub features: Option<Vec<String>>,
    pub deviations: Option<Vec<String>>,
    pub operation: Option<String>,
    pub argument: Option<String>,
    pub privilege: Option<String>,
    pub target: Option<String>,
    pub observer: Option<String>,
    pub context: Option<String>,
    pub scope: Option<String>,
    pub revision: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Profile {
    Ribbon,
    Prism,
}

fn token(value: &str) -> bool {
    (1..=48).contains(&value.len())
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

impl Source {
    fn fields(&self) -> [(&'static str, Option<&str>); 15] {
        [
            ("vendor", self.vendor.as_deref()),
            ("family", self.family.as_deref()),
            ("release", self.release.as_deref()),
            ("role", self.role.as_deref()),
            ("method", self.method.as_deref()),
            ("encoding", self.encoding.as_deref()),
            ("interpretation", self.interpretation.as_deref()),
            ("operation", self.operation.as_deref()),
            ("argument", self.argument.as_deref()),
            ("privilege", self.privilege.as_deref()),
            ("target", self.target.as_deref()),
            ("observer", self.observer.as_deref()),
            ("context", self.context.as_deref()),
            ("scope", self.scope.as_deref()),
            ("revision", self.revision.as_deref()),
        ]
    }

    fn lists(&self) -> [(&'static str, Option<&[String]>); 2] {
        [
            ("features", self.features.as_deref()),
            ("deviations", self.deviations.as_deref()),
        ]
    }

    fn missing(&self) -> Vec<&'static str> {
        self.fields()
            .into_iter()
            .filter_map(|(key, v)| v.is_none().then_some(key))
            .chain(
                self.lists()
                    .into_iter()
                    .filter_map(|(key, v)| v.is_none().then_some(key)),
            )
            .collect()
    }

    fn check(&self) -> Result<()> {
        for (key, value) in self.fields() {
            if let Some(s) = value {
                ensure!(token(s), "Invalid reader source token for {key}");
            }
        }
        for (key, values) in self.lists() {
            if let Some(values) = values {
                ensure!(values.len() <= 12, "Too many entries for reader {key}");
                let mut seen = BTreeSet::new();
                for item in values {
                    ensure!(
                        token(item) && seen.insert(item),
                        "Invalid or repeated token for reader {key}"
                    );
                }
            }
        }
        Ok(())
    }

    fn profile(&self) -> Option<Profile> {
        if !self.missing().is_empty()
            || self.role.as_deref()? != "lane-table"
            || self.encoding.as_deref()? != "utf8"
            || self.argument.as_deref()? != "all"
            || self.privilege.as_deref()? != "reader"
            || !self.deviations.as_ref()?.is_empty()
        {
            return None;
        }
        let flags = self.features.as_ref()?;
        if flags.len() != 2 || !flags.iter().all(|f| matches!(f.as_str(), "lanes" | "wide")) {
            return None;
        }
        match (
            self.vendor.as_deref()?,
            self.family.as_deref()?,
            self.release.as_deref()?,
            self.method.as_deref()?,
            self.interpretation.as_deref()?,
            self.operation.as_deref()?,
        ) {
            ("Lumen", "Ribbon", "3.2", "text-file", "r1", "lane-list") => Some(Profile::Ribbon),
            ("Umber", "Prism", "5.0", "jsonl-file", "p1", "lane-cards") => Some(Profile::Prism),
            _ => None,
        }
    }
}

pub fn check(input: &Input) -> Result<()> {
    ensure!(
        input.payload.len() <= 32_768,
        "Reader payload exceeds 32768 bytes"
    );
    for line in native::lines(&input.payload) {
        ensure!(
            line.number <= 98,
            "Reader payload exceeds 98 physical lines"
        );
        ensure!(
            line.text.len() <= 1024,
            "Reader line {} exceeds 1024 bytes",
            line.number
        );
    }
    if let Some(grant) = &input.grant {
        if let (Some(from), Some(until)) = (grant.from, grant.until) {
            ensure!(from < until, "Reader grant interval is empty or reversed");
        }
        if let Some(source) = &grant.source {
            source.check()?;
        }
    }
    if let Some(receipt) = &input.receipt {
        if let Some(source) = &receipt.source {
            source.check()?;
        }
        if let Some(outcome) = &receipt.outcome {
            ensure!(token(outcome), "Invalid reader outcome token");
        }
        if let Some(digest) = &receipt.sha256 {
            ensure!(
                digest.len() == 64
                    && digest
                        .bytes()
                        .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')),
                "Reader SHA-256 requires exactly 64 lowercase hex digits"
            );
        }
    }
    Ok(())
}

fn digest(payload: &str) -> String {
    hex::encode(Sha256::digest(payload.as_bytes()))
}

fn receipt_pointer(input: &Input) -> String {
    if input.receipt.is_some() {
        "/input/receipt"
    } else {
        "/input"
    }
    .into()
}

fn payload_pointer() -> Vec<String> {
    vec!["/input/payload".into()]
}

fn select(input: &Input, source: &Source, report: &mut Assessment) -> Option<Profile> {
    let profile = source.profile();
    let missing = source.missing();
    let (decision, detail) = match profile {
        Some(Profile::Ribbon) => (Decision::Clear, "Lumen Ribbon 3.2 matches the r1 lane text grammar.".to_string()),
        Some(Profile::Prism) => (Decision::Clear, "Umber Prism 5.0 matches the p1 lane card grammar.".to_string()),
        None if !missing.is_empty() => (Decision::Hold,
            format!("The receipt source is missing {}. No dialect can be selected.", missing.join(", "))),
        None => (Decision::Hold, "This source combination is unsupported. The release, operation, options and file grammar must match one registered training profile.".to_string()),
    };
    report.finding(
        "reader-profile",
        decision,
        "File interpretation",
        detail,
        vec![receipt_pointer(input)],
    );
    profile
}

fn compare_scope(input: &Input, actual: &Source, report: &mut Assessment) {
    let grant = input.grant.as_ref();
    let missing_source = Source::default();
    let allowed = grant
        .and_then(|g| g.source.as_ref())
        .unwrap_or(&missing_source);
    let mut gaps = Vec::new();
    let mut conflicts = Vec::new();
    for ((name, a), (_, b)) in allowed.fields().into_iter().zip(actual.fields()) {
        match (a, b) {
            (Some(a), Some(b)) if a != b => conflicts.push(name),
            (None, _) | (_, None) => gaps.push(name),
            _ => {}
        }
    }
    for ((name, a), (_, b)) in allowed.lists().into_iter().zip(actual.lists()) {
        match (a, b) {
            (Some(a), Some(b)) if a.len() != b.len() || a.iter().any(|v| !b.contains(v)) => {
                conflicts.push(name)
            }
            (None, _) | (_, None) => gaps.push(name),
            _ => {}
        }
    }
    let from = grant.and_then(|g| g.from);
    let until = grant.and_then(|g| g.until);
    let tick = input.receipt.as_ref().and_then(|r| r.tick);
    if from.is_none() {
        gaps.push("grant start");
    }
    if until.is_none() {
        gaps.push("grant end");
    }
    for (name, time) in [("receipt tick", tick), ("review tick", input.review_tick)] {
        match time {
            None => gaps.push(name),
            Some(t) if from.is_some_and(|lo| t < lo) || until.is_some_and(|hi| t >= hi) => {
                conflicts.push(name)
            }
            _ => {}
        }
    }
    if matches!((tick, input.review_tick), (Some(t), Some(review)) if t > review) {
        conflicts.push("receipt after review");
    }
    let mut witnesses = vec![receipt_pointer(input)];
    if grant.is_some() {
        witnesses.push("/input/grant".into());
    }
    if input.review_tick.is_some() {
        witnesses.push("/input/review_tick".into());
    }
    if (grant.is_none() || input.review_tick.is_none()) && input.receipt.is_some() {
        witnesses.push("/input".into());
    }
    let (decision, detail) = checks(
        &conflicts,
        &gaps,
        "Both declarations agree on all source fields and both ticks fall inside the training interval.",
    );
    report.finding(
        "reader-scope",
        decision,
        "Inert training grant",
        detail,
        witnesses,
    );
}

fn checks(conflicts: &[&str], gaps: &[&str], success: &str) -> (Decision, String) {
    let mut decision = Decision::Clear;
    let mut detail = Vec::new();
    if !conflicts.is_empty() {
        detail.push(format!(
            "Conflicting evidence for {}.",
            conflicts.join(", ")
        ));
        decision = Decision::Block;
    }
    if !gaps.is_empty() {
        detail.push(format!("Missing evidence for {}.", gaps.join(", ")));
        decision = decision.max(Decision::Hold);
    }
    if detail.is_empty() {
        detail.push(success.to_string());
    }
    (decision, detail.join(" "))
}

fn compare_bytes(input: &Input, report: &mut Assessment) {
    let receipt = input.receipt.as_ref();
    let hash = digest(&input.payload);
    let mut conflicts = Vec::new();
    let mut gaps = Vec::new();
    match receipt.and_then(|r| r.length) {
        Some(n) if n as usize != input.payload.len() => conflicts.push("file length"),
        None => gaps.push("file length"),
        _ => {}
    }
    match receipt.and_then(|r| r.sha256.as_deref()) {
        Some(s) if s != hash => conflicts.push("SHA-256"),
        None => gaps.push("SHA-256"),
        _ => {}
    }
    let (decision, detail) = checks(&conflicts, &gaps, "The supplied length and digest match.");
    report.finding(
        "reader-bytes",
        decision,
        "Original file bytes",
        format!(
            "{detail} The UTF-8 payload has {} bytes and SHA-256 {hash}.",
            input.payload.len()
        ),
        vec!["/input/payload".into(), receipt_pointer(input)],
    );
    let (decision, detail) = match receipt.and_then(|r| r.outcome.as_deref()) {
        Some("finished") => (
            Decision::Clear,
            "The receipt reports a finished file.".to_string(),
        ),
        Some(other) => (
            Decision::Hold,
            format!("The receipt reports {other}. It cannot establish a complete response."),
        ),
        None => (
            Decision::Hold,
            "The completion outcome is unavailable.".to_string(),
        ),
    };
    report.finding(
        "reader-outcome",
        decision,
        "Reported completion",
        detail,
        vec![receipt_pointer(input)],
    );
}

#[derive(Default)]
struct Population {
    rows: usize,
    lanes: usize,
    rejected: usize,
    repeated: usize,
    conflicting: usize,
}

fn show_lane(id: &str, rows: &[native::Row<'_>], counts: &mut Population, report: &mut Assessment) {
    let Some(first) = rows.first().copied() else {
        return;
    };
    let mut detail = first.describe();
    let mut decision = Decision::Clear;
    if rows.len() > 1 {
        counts.repeated += 1;
        if let Some(other) = rows.iter().copied().find(|r| !first.agrees(*r)) {
            counts.conflicting += 1;
            decision = Decision::Block;
            detail.push_str(&format!(
                " A conflicting row prevents choosing a value. {}",
                other.describe()
            ));
        } else {
            decision = Decision::Hold;
            detail.push_str(
                " Repeated observations agree after normalization but the lane is not unique.",
            );
        }
        // Keep every locator even if all 97 possible body records refer to one ID.
        let index: Vec<_> = rows.iter().map(|row| row.index()).collect();
        detail.push_str(&format!(
            " All records give line, lane, gate and counter ranges in order. {}.",
            index.join(", ")
        ));
    }
    report.finding(
        format!("reader-row-{id}"),
        decision,
        format!("File observation for lane {id}"),
        detail,
        payload_pointer(),
    );
}

fn scan_body<'a>(
    lines: impl Iterator<Item = native::Line<'a>>,
    profile: Profile,
    report: &mut Assessment,
) -> Population {
    use native::Record;
    let mut counts = Population::default();
    let mut lanes: BTreeMap<&str, Vec<native::Row<'a>>> = BTreeMap::new();
    let mut end = None;
    let mut boundary = false;
    let mut trailers = false;
    let mut blanks = false;
    let mut physical = 0usize;
    for line in lines {
        let reason = if end.is_some() {
            trailers = true;
            "The file continues past its terminal count. No later lane belongs to this frame."
        } else if boundary {
            "This line follows another header and cannot be attributed to the first frame."
        } else if line.text.trim().is_empty() {
            blanks = true;
            "A blank line breaks the frame and supplies no data row."
        } else {
            match line.record(profile) {
                Ok(Record::End(cell, n)) => {
                    end = Some((line, cell, n));
                    continue;
                }
                Ok(Record::Lane(row)) => {
                    physical += 1;
                    counts.rows += 1;
                    lanes.entry(row.id.value()).or_default().push(row);
                    continue;
                }
                Ok(Record::Boundary) => {
                    boundary = true;
                    "Another header interrupts this file. Subsequent records remain outside the first frame."
                }
                Err(reason) => {
                    physical += 1;
                    reason
                }
            }
        };
        counts.rejected += 1;
        report.finding(
            format!("reader-reject-{}", line.number),
            Decision::Hold,
            format!("Rejected line {}", line.number),
            format!("{}. {reason}", line.describe()),
            payload_pointer(),
        );
    }

    let (decision, detail) = match end {
        None => (
            Decision::Hold,
            format!("No terminal count closes the {physical} candidate data lines."),
        ),
        Some((line, count, declared)) => {
            let mut detail = format!(
                "{} has terminal count {}. The file contains {physical} preceding candidate data lines.",
                line.describe(),
                count.describe()
            );
            let mut decision = Decision::Clear;
            if blanks {
                decision = Decision::Hold;
                detail.push_str(" Blank lines prevent a complete frame.");
            }
            if trailers {
                decision = Decision::Hold;
                detail.push_str(" Additional lines prevent a terminal witness.");
            }
            if (physical as u64) != declared {
                if counts.rejected == 0 {
                    decision = Decision::Block;
                    detail.push_str(" The declared total contradicts the physical line count.");
                } else {
                    decision = Decision::Hold;
                    detail.push_str(" The counts differ, but rejected lines prevent a reliable count comparison.");
                }
            }
            (decision, detail)
        }
    };
    report.finding(
        "reader-frame",
        decision,
        "Terminal record and physical count",
        detail,
        payload_pointer(),
    );
    counts.lanes = lanes.len();
    for (id, rows) in lanes {
        show_lane(id, &rows, &mut counts, report);
    }
    counts
}

fn strongest(findings: &[Finding]) -> Decision {
    findings
        .iter()
        .map(|f| f.decision)
        .max()
        .unwrap_or(Decision::Hold)
}

fn read_file(
    input: &Input,
    profile: Profile,
    source: &Source,
    report: &mut Assessment,
) -> Option<(Population, Decision)> {
    let mut lines = native::lines(&input.payload);
    let Some(first) = lines.next() else {
        report.finding("reader-header", Decision::Hold, "Missing file header",
            "No bytes were supplied. A complete empty report needs a header and a zero terminal count.",
            payload_pointer());
        return None;
    };
    let Some(header) = first.header(profile) else {
        report.finding(
            "reader-header",
            Decision::Hold,
            "Unrecognized file header",
            format!(
                "{} does not match the declared dialect. No lane interpretation was attempted.",
                first.describe()
            ),
            payload_pointer(),
        );
        return None;
    };
    let attribution = [
        ("target", source.target.as_deref()),
        ("context", source.context.as_deref()),
        ("scope", source.scope.as_deref()),
        ("revision", source.revision.as_deref()),
    ];
    let mut conflicts = Vec::new();
    let mut cells = Vec::new();
    for (cell, (name, expected)) in header.into_iter().zip(attribution) {
        if Some(cell.value()) != expected {
            conflicts.push(name);
        }
        cells.push(format!("{name} {}", cell.describe()));
    }
    let (decision, detail) = checks(&conflicts, &[], "The file agrees with the receipt.");
    report.finding(
        "reader-header",
        decision,
        "Native header and attribution",
        format!("{} gives {}. {detail}", first.describe(), cells.join(", ")),
        vec!["/input/payload".into(), receipt_pointer(input)],
    );
    // A recognized header lets us inspect the rows. Agreement with the
    // receipt is a separate attribution check, even for a zero-row file.
    let start = report.findings.len();
    let counts = scan_body(lines, profile, report);
    Some((counts, strongest(&report.findings[start..])))
}

fn preview_totals(counts: &Population) -> String {
    let plural = |n: usize| if n == 1 { "" } else { "s" };
    format!(
        "{} valid row{}, {} distinct lane ID{} and {} rejected line{}",
        counts.rows,
        plural(counts.rows),
        counts.lanes,
        plural(counts.lanes),
        counts.rejected,
        plural(counts.rejected)
    )
}

fn file_summary(counts: &Population, decision: Decision) -> String {
    let status = match decision {
        Decision::Clear if counts.rows == 0 => {
            "The supplied file has a complete empty frame with a zero terminal count."
        }
        Decision::Clear => {
            "The supplied file has a matching terminal count and one valid row per lane ID."
        }
        Decision::Hold => {
            "The file population is unavailable. Check the frame, rejected lines and repeated lane IDs."
        }
        Decision::Block if counts.conflicting > 0 => {
            "Conflicting rows prevent a consistent file population."
        }
        Decision::Block => "The declared count contradicts the rows in the supplied file.",
    };
    format!(
        "{status} The file preview contains {}.",
        preview_totals(counts)
    )
}

fn preview_summary(counts: &Population, decision: Decision) -> (String, &'static str) {
    let totals = preview_totals(counts);
    match decision {
        Decision::Clear if counts.rows == 0 => (
            "A complete empty report is supported for this training scope.".to_string(),
            "Use this zero only for this file and its declared cut. It cannot establish that a real system has no lanes.",
        ),
        Decision::Clear => (
            format!("The scoped training report is complete with {totals}."),
            "Review each native value at its cited payload offsets. Separate evidence would be needed for any actual device or traffic.",
        ),
        Decision::Hold => (
            format!(
                "Coverage is unknown. The scoped lane total is unavailable. The file preview contains {totals}. No absent lane can be inferred."
            ),
            "Supply the missing declarations or a complete file in the declared dialect and review the preserved observations again.",
        ),
        Decision::Block => (
            format!(
                "Conflicting evidence prevents accepting the scoped report. The scoped lane total is unavailable. The file preview contains {totals}."
            ),
            "Reconcile the conflicting file, source or period against separate training records. Retain the original bytes for comparison.",
        ),
    }
}

pub fn evaluate(input: &Input) -> Result<Assessment> {
    check(input)?;
    let mut report = Assessment::new(
        Decision::Hold,
        "What does this training file establish about its lanes?",
        "",
        "",
    );
    let empty = Source::default();
    let source = input
        .receipt
        .as_ref()
        .and_then(|r| r.source.as_ref())
        .unwrap_or(&empty);
    let profile = select(input, source, &mut report);
    compare_scope(input, source, &mut report);
    compare_bytes(input, &mut report);
    let body = profile.and_then(|p| read_file(input, p, source, &mut report));
    let (counts, file_decision, file_detail) = if let Some((counts, decision)) = body {
        let detail = file_summary(&counts, decision);
        (Some(counts), decision, detail)
    } else {
        let reason = match profile {
            None if !source.missing().is_empty() => "The receipt lacks a complete source profile.",
            None => "The declared release or source profile is unsupported.",
            Some(_) if input.payload.is_empty() => "The file header is missing.",
            Some(_) => "The file header is unrecognized for the declared profile.",
        };
        (
            None,
            Decision::Hold,
            format!("{reason} No rows were interpreted. The file population is unavailable."),
        )
    };
    let witnesses = vec!["/input/payload".into(), "/input".into()];
    report.finding(
        "reader-population",
        file_decision,
        "Rows in the supplied file",
        format!("{file_detail} This finding covers file rows and framing only."),
        witnesses.clone(),
    );

    // Only the complete review can admit a scoped total, including zero.
    report.decision = strongest(&report.findings);
    let (summary, next) = if let Some(parsed) = &counts {
        preview_summary(parsed, report.decision)
    } else {
        let mut summary = format!("{file_detail} The scoped lane total is unavailable.");
        let next = if report.decision == Decision::Block {
            summary.push_str(" The supplied evidence also conflicts.");
            "Resolve the conflicting declarations or bytes and supply a file with a supported profile and matching header."
        } else {
            "Supply a complete source declaration and a file with a matching supported header."
        };
        (summary, next)
    };
    report.summary = format!("{summary} This exercise checks file statements only.");
    report.next = next.into();
    report.metric("Payload bytes", input.payload.len());
    let parsed = counts.as_ref();
    let accepted = parsed.filter(|_| report.decision == Decision::Clear);
    for (label, value) in [
        ("Valid native rows", parsed.map(|c| c.rows)),
        ("Distinct lane IDs", parsed.map(|c| c.lanes)),
        ("Rejected lines", parsed.map(|c| c.rejected)),
        ("Repeated lane IDs", parsed.map(|c| c.repeated)),
        ("Conflicting lane IDs", parsed.map(|c| c.conflicting)),
        ("Scoped lane total", accepted.map(|c| c.lanes)),
    ] {
        report.metric(
            label,
            value.map_or_else(|| "Unavailable".to_string(), |n| n.to_string()),
        );
    }
    report.finding("reader-scoped-total", report.decision, "Scoped lane total",
        format!("{summary} Native ranges use zero-based UTF-8 bytes within the decoded payload, with an exclusive end. Line numbers begin at one. Neither declaration authorizes real access."),
        witnesses);
    Ok(report)
}
