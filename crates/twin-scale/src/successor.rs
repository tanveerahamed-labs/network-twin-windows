//! A small, in-memory §32Z reader and independent fixture comparison.
//!
//! The external input supplies candidate indexes. The separate, fixed ledger and
//! expected rows in ledger.rs do not depend on the candidate or chosen example.
use crate::{Grade, Study};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

mod ledger;
mod reader;

pub use ledger::{Action, Evidence, Policy, Route};
pub use reader::{Focus, Observation, Page, Probe, Reader, Request, Witness, query, request};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Root {
    Old,
    New,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Partition {
    Orders,
    Billing,
}

const SERVICES: [Partition; 2] = [Partition::Orders, Partition::Billing];

impl Partition {
    fn name(self) -> &'static str {
        match self {
            Self::Orders => "orders",
            Self::Billing => "billing",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Claim {
    RuleAllows,
    RuleDenies,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gap {
    None,
    UnsupportedPolicy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pointer {
    pub root: Root,
    pub partition: Partition,
    pub route: u16,
    pub policy: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub subject: u16,
    pub heavy: bool,
    pub claim: Claim,
    pub gap: Gap,
    pub proof: Pointer,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counts {
    pub rows: u16,
    pub heavy: u16,
    pub gaps: u16,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Object {
    pub root: Root,
    pub partition: Partition,
    pub bytes: u32,
    pub sha256: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Index {
    pub partition: Partition,
    pub source: Object,
    pub closed: bool,
    pub counts: Counts,
    pub rows: Vec<Row>,
    /// The sorted posting list actually used for heavy-class pagination.
    pub heavy: Vec<u16>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub history: u16,
    pub epoch: u16,
    pub position: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub through: Marker,
    pub root_id: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub root: Root,
    pub parent_id: String,
    pub model: u16,
    pub commit: Marker,
    pub partitions: Vec<Index>,
    pub coverage: Coverage,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clock {
    pub vector_ready_ms: u32,
    pub checks_finished_ms: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub old: Snapshot,
    pub new: Snapshot,
    pub old_route: Root,
    pub new_route: Root,
    pub clock: Clock,
}

fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn valid_id(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Snapshot {
    // Physical container order is irrelevant. Postings are ordered data.
    fn canonicalize(&mut self) {
        self.partitions.sort_by_key(|part| part.partition);
        for part in &mut self.partitions {
            part.rows.sort_by_key(|r| r.subject);
        }
    }

    fn id(&self) -> Result<String> {
        Ok(digest(&serde_json::to_vec(&(
            "twin-scale/fixture/review/v1",
            self.root,
            &self.parent_id,
            self.model,
            self.commit,
            &self.partitions,
        ))?))
    }

    fn segment(&self, partition: Partition) -> Result<&Index> {
        self.partitions
            .iter()
            .find(|p| p.partition == partition)
            .ok_or_else(|| anyhow::anyhow!("required partition unavailable"))
    }
}

pub fn examples() -> &'static [(&'static str, &'static str)] {
    &[
        (
            "clean",
            "Two complete revisions with one known gap per service",
        ),
        ("stale-proof", "Unchanged claim with yesterday's proof"),
        ("heavy-swap", "Same count, wrong heavy member"),
        ("open-scope", "A withdrawal without a closed scope"),
        ("lag", "Coverage stops one position short"),
        ("stale-route", "The new selection points to the old root"),
        ("late", "Validation takes 91 seconds"),
    ]
}

pub fn example(slug: &str) -> Result<Input> {
    let (old, new) = ledger::compiled()?;
    let mut input = Input {
        old,
        new,
        old_route: Root::Old,
        new_route: Root::New,
        clock: Clock {
            vector_ready_ms: 4_410_000,
            checks_finished_ms: 4_500_000,
        },
    };
    let new = &mut input.new;
    match slug {
        "clean" => {}
        "stale-proof" => new.partitions[1].rows[1].proof.root = Root::Old,
        "heavy-swap" => new.partitions[0].heavy[4] = 25,
        "open-scope" => new.partitions[0].closed = false,
        "lag" => new.coverage.through.position -= 1,
        "stale-route" => input.new_route = Root::Old,
        "late" => input.clock.vector_ready_ms = 4_409_000,
        _ => bail!("unknown successor example"),
    }
    // A self-consistent candidate seal alone is never sufficient evidence.
    new.coverage.root_id = new.id()?;
    Ok(input)
}

fn check_bounds(input: &Input) -> Result<u32> {
    let elapsed = input
        .clock
        .checks_finished_ms
        .checked_sub(input.clock.vector_ready_ms)
        .ok_or_else(|| anyhow::anyhow!("validation clock runs backwards"))?;
    ensure!(
        input.clock.checks_finished_ms <= 5_100_000,
        "clock outside study horizon"
    );
    for snap in [&input.old, &input.new] {
        ensure!(snap.partitions.len() <= 4, "partition budget exceeded");
        ensure!(
            valid_id(&snap.parent_id) && valid_id(&snap.coverage.root_id),
            "invalid root identifier"
        );
        for p in &snap.partitions {
            ensure!(
                p.rows.len() <= 32 && p.heavy.len() <= 32,
                "partition index budget exceeded"
            );
            ensure!(
                valid_id(&p.source.sha256) && p.source.bytes <= 1_048_576,
                "invalid object descriptor"
            );
            ensure!(
                [p.counts.rows, p.counts.heavy, p.counts.gaps]
                    .into_iter()
                    .all(|n| n <= 32),
                "declared count outside study bounds"
            );
            ensure!(
                p.rows
                    .iter()
                    .flat_map(|r| [r.subject, r.proof.route, r.proof.policy])
                    .chain(p.heavy.iter().copied())
                    .all(|id| (1..=4096).contains(&id)),
                "fixture identifier out of range"
            );
        }
    }
    Ok(elapsed)
}

struct Gate<'a> {
    label: &'static str,
    report: &'a mut Study,
    grade: Grade,
}

impl Gate<'_> {
    fn flag(
        &mut self,
        key: &str,
        grade: Grade,
        title: &str,
        detail: impl Into<String>,
        path: String,
    ) {
        self.report.finding(
            format!("{}-{key}", self.label),
            grade,
            title,
            detail,
            vec![path],
        );
        self.grade = self.grade.max(grade);
    }

    fn check_part(&mut self, index: usize, p: &Index, expected: &Index) -> Result<()> {
        let name = expected.partition.name();
        let path = format!("/{}/partitions/{index}", self.label);
        if p.source != expected.source || !ledger::verify_object(&p.source)? {
            self.flag(&format!("{name}-source"), Grade::Block, "Object inventory mismatch",
                format!("{} {name} needs the exact {} byte source object at this root and service. Verify its identity and digest.", self.label, expected.source.bytes),
                format!("{path}/source"));
        }
        if !p.closed {
            self.flag(&format!("{name}-open"), Grade::Block, "An open route list cannot prove absence",
                format!("{} {name} lacks a closed scope. A missing subject cannot count as a withdrawal or an earlier absence.", self.label),
                format!("{path}/closed"));
        }
        if p.counts != expected.counts || p.rows.len() != expected.rows.len() {
            self.flag(&format!("{name}-counts"), Grade::Block, "Cardinality mismatch",
                format!("{} {name} contains {} rows. Declared rows, heavy members and gaps are {}, {}, {}. The ledger requires {}, {}, {}.",
                    self.label, p.rows.len(), p.counts.rows, p.counts.heavy, p.counts.gaps,
                    expected.counts.rows, expected.counts.heavy, expected.counts.gaps), path.clone());
        }
        if p.heavy != expected.heavy {
            self.flag(&format!("{name}-heavy"), Grade::Block, "Wrong heavy members or order",
                format!("{} {name} requires {:?} in that exact order. The submitted list has {} positions.",
                    self.label, expected.heavy, p.heavy.len()), format!("{path}/heavy"));
        }
        // Every row is examined, including duplicates and entries off the first page.
        let mut seen = std::collections::BTreeSet::new();
        let mut bad = Vec::new();
        for (i, row) in p.rows.iter().enumerate() {
            let duplicate = !seen.insert(row.subject);
            let matching = expected.rows.iter().find(|e| e.subject == row.subject);
            let resolved = ledger::resolve(row).is_ok();
            if duplicate || matching != Some(row) || !resolved {
                bad.push((i, row, matching));
            }
        }
        let missing = expected
            .rows
            .iter()
            .filter(|r| !seen.contains(&r.subject))
            .count();
        if let Some((i, row, matching)) = bad.first() {
            let explanation = if let Some(e) = matching {
                format!(
                    "Expected {:?} with {:?}, heavy {}, route {} and policy {} at {:?}/{:?}. Check for duplicate keys and stale proof.",
                    e.claim,
                    e.gap,
                    e.heavy,
                    e.proof.route,
                    e.proof.policy,
                    e.proof.root,
                    e.proof.partition
                )
            } else {
                "This subject is outside the frozen service population.".to_owned()
            };
            self.flag(&format!("{name}-rows"), Grade::Block, "Row, dependency or evidence mismatch",
                format!("{} {name} has {} invalid entries and {missing} missing subjects. First invalid subject {}. {explanation}",
                    self.label, bad.len(), row.subject), format!("{path}/rows/{i}"));
        } else if missing > 0 {
            self.flag(
                &format!("{name}-missing"),
                Grade::Block,
                "Incomplete subject set",
                format!("{} {name} omits {missing} required subjects.", self.label),
                format!("{path}/rows"),
            );
        }
        self.report.metric(
            format!("{} {name} rows", self.label),
            format!(
                "{} supplied / {} required",
                p.rows.len(),
                expected.rows.len()
            ),
        );
        Ok(())
    }

    fn check_snapshot(
        &mut self,
        snap: &Snapshot,
        route: Root,
        expected: &Snapshot,
    ) -> Result<Snapshot> {
        let base = format!("/{}", self.label);
        if route != expected.root {
            self.flag("route", Grade::Block, "Alias selected the wrong revision",
                format!("The {} selection resolves to {route:?}. A different revision cannot answer this request.", self.label),
                format!("{base}_route"));
        }
        if snap.root != expected.root
            || snap.model != expected.model
            || snap.parent_id != expected.parent_id
            || snap.commit != expected.commit
        {
            self.flag("identity", Grade::Block, "Model, parent or commit mismatch",
                format!("Expected the {:?} cut, model 1, history 7, epoch 3, exact parent and position {}.",
                    expected.root, expected.commit.position), base.clone());
        }
        let covered = snap.coverage.through;
        if covered != expected.commit {
            let pending = covered.history == expected.commit.history
                && covered.epoch == expected.commit.epoch
                && covered.position < expected.commit.position;
            self.flag("coverage", if pending { Grade::Hold } else { Grade::Block },
                if pending { "Coverage pending" } else { "Coverage names a different commit" },
                format!("{} needs history 7, epoch 3, position {}. The supplied marker has history {}, epoch {}, position {}.",
                    self.label, expected.commit.position, covered.history, covered.epoch, covered.position),
                format!("{base}/coverage/through"));
        }
        for target in &expected.partitions {
            let matches: Vec<_> = snap
                .partitions
                .iter()
                .enumerate()
                .filter(|(_, p)| p.partition == target.partition)
                .collect();
            if let [(index, p)] = matches.as_slice() {
                self.check_part(*index, p, target)?;
            } else {
                self.flag(
                    &format!("{}-identity", target.partition.name()),
                    Grade::Block,
                    "Missing or repeated service partition",
                    format!(
                        "{} requires one {} partition. Found {}.",
                        self.label,
                        target.partition.name(),
                        matches.len()
                    ),
                    format!("{base}/partitions"),
                );
            }
        }
        let mut canonical = snap.clone();
        canonical.canonicalize();
        if canonical.id()? != snap.coverage.root_id
            || snap.coverage.root_id != expected.coverage.root_id
        {
            self.flag("digest", Grade::Block, "Root material differs from its frozen identity",
                format!("The {} cut must match both the declared seal and the independently frozen partition vector.", self.label),
                base);
        }
        Ok(canonical)
    }
}

const VALIDATION_LIMIT: u32 = 90_000;
const FINISH_LIMIT: u32 = 4_500_000;

fn clock_result(report: &mut Study, input: &Input, elapsed: u32) -> bool {
    let end = input.clock.checks_finished_ms;
    let mut clear = true;
    for (name, observed, limit, id) in [
        (
            "Declared validation ms",
            elapsed,
            VALIDATION_LIMIT,
            "validation",
        ),
        ("Declared finish ms", end, FINISH_LIMIT, "finish"),
    ] {
        let grade = if observed <= limit {
            Grade::Clear
        } else {
            Grade::Block
        };
        report.point(name, u64::from(observed), u64::from(limit), grade);
        report.metric(name, format!("{observed} / {limit}"));
        if grade == Grade::Block {
            clear = false;
            report.finding(format!("clock-{id}"), grade, "Declared clock misses a hard limit",
                format!("{name} exceeds the limit by {} ms. Both the 90 second check and the minute 75 deadline apply independently.",
                    observed - limit), vec!["/clock/vector_ready_ms".into(), "/clock/checks_finished_ms".into()]);
        }
    }
    clear
}

/// Run the same checks used by the desktop study before exposing any pinned view.
pub fn open(input: &Input) -> Result<Reader> {
    Ok(inspect(input)?.0)
}

pub fn evaluate(input: &Input) -> Result<Study> {
    Ok(inspect(input)?.1)
}

fn inspect(input: &Input) -> Result<(Reader, Study)> {
    let elapsed = check_bounds(input)?;
    let (old_ref, new_ref) = ledger::expected();
    let mut report = Study::new(
        "successor",
        "Can the new service view answer from its own evidence?",
        "Compare both fictional service indexes with frozen rows, evidence objects, publication markers and query controls.",
        "Inspect the first mismatch and keep the old view pinned where valid.",
    );
    let old = {
        let mut gate = Gate {
            label: "old",
            report: &mut report,
            grade: Grade::Clear,
        };
        let snap = gate.check_snapshot(&input.old, input.old_route, &old_ref)?;
        (gate.grade == Grade::Clear).then_some(snap)
    };
    let new = {
        let mut gate = Gate {
            label: "new",
            report: &mut report,
            grade: Grade::Clear,
        };
        let snap = gate.check_snapshot(&input.new, input.new_route, &new_ref)?;
        (gate.grade == Grade::Clear && old.is_some()).then_some(snap)
    };
    let clock_ok = clock_result(&mut report, input, elapsed);
    let mut reader = Reader { old, new };
    let mut pages = 0;
    let mut refusals = 0;
    if reader.old.is_some() {
        pages += reader::controls(&reader, &old_ref, None)?;
        report.finding("pinned-old", Grade::Clear, "The old view retains its own answers",
            "Both old partitions match the reference. Subject 11 is absent in closed scope. Subject 12 is present. The old history view cannot see the successor.",
            vec!["/old".into(), "/old_route".into()]);
    }
    if reader.new.is_some() {
        pages += reader::controls(&reader, &new_ref, Some(&old_ref))?;
        refusals = reader::reject_cross_bindings(&reader)?;
        report.finding("paired-controls", Grade::Clear, "Both services preserve the intended changes",
            "In each new partition, 11 enters, 12 leaves closed scope, 13 keeps its claim with fresh proof and 14 changes its rule. Subject 15 stays unknown because the policy is unsupported. Every heavy member and evidence dependency matched the frozen cards.",
            vec!["/old/partitions".into(), "/new/partitions".into(), "/new/coverage".into(), "/new_route".into()]);
        report.finding("cursor-controls", Grade::Clear, "Page continuations reject different questions",
            format!("Both revisions refused all {refusals} attempted changes of root, service, focus or probe. Same-question continuations returned all heavy members once."),
            vec!["/old/coverage/root_id".into(), "/new/coverage/root_id".into()]);
    }
    if !clock_ok {
        reader.new = None;
    }
    report.metric("Control pages checked", pages);
    report.metric("Misbound cursors refused", refusals);
    report.metric(
        "Old view",
        if reader.old.is_some() {
            "Pinned"
        } else {
            "Withheld"
        },
    );
    report.metric(
        "New view",
        if reader.new.is_some() {
            "Pinned"
        } else {
            "Withheld"
        },
    );
    report.metric("Expected old root ID", &old_ref.coverage.root_id);
    report.metric("Expected new root ID", &new_ref.coverage.root_id);
    if reader.new.is_some() {
        report.summary = "Both fictional revisions match the frozen reference. The declared times meet the 90 second and minute 75 limits. No durability or load measurement was performed.".into();
        report.next = "Compare subject 14 in each service, inspect the unsupported policy for 15, then replay a heavy page with the other root selected.".into();
    } else if report.grade == Grade::Hold {
        report.summary = "Coverage is pending. The declared marker stops before a required commit. The affected view and any dependent successor remain unavailable.".into();
        report.next = "Reconcile the exact commit and its inventory before repeating this study. Do not substitute the older cut.".into();
    } else {
        report.summary = "The successor is withheld. At least one identity, evidence, membership, coverage or declared clock check failed.".into();
    }
    Ok((reader, report))
}

#[cfg(test)]
mod tests;
