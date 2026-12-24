//! Extra S3 views share the original bounded file access and paired reader.
//! Only explicit synthetic inputs are supported. Nothing in a study authorizes
//! network activity, a real change or a machine-level trust decision.
use super::{Review, check, decode, fresh, read};
use crate::{input, windows_time};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};
use twin_compare::{
    asset_book, case, change, intake, query, rollout,
    workspace::{Analysis, Document, Evidence, Output, Study},
};
use twin_core::digest;

mod history;
pub use history::{Checkpoint, Position, Stored, publish, reopen};

#[derive(Clone, Debug)]
pub struct Session {
    document: Arc<Document>,
    raw: Arc<Vec<u8>>,
    sheet: Option<Arc<Vec<u8>>>,
    output: Arc<Output>,
    origin: Option<Stored>,
    stored: Option<Stored>,
}
#[derive(Debug, Serialize)]
pub struct View<'a> {
    pub input_sha256: String,
    pub sheet_sha256: Option<String>,
    pub result_sha256: String,
    pub output: &'a Output,
    pub stored: Option<&'a Position>,
    pub projection: Option<windows_time::Projection>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zone_source: Option<&'static str>,
}

impl Session {
    pub fn example(kind: Study, name: &str, stop: &AtomicBool) -> Result<Self> {
        let (doc, sheet) = Document::example(kind, name)?;
        Self::parse(serde_json::to_vec(&doc)?, sheet, stop)
    }
    pub fn load(path: &Path, workbook: Option<&Path>, stop: &AtomicBool) -> Result<Self> {
        let raw = read(path, ".json", case::INPUT_LIMIT)?;
        let bytes = workbook.map(|p| read(p, ".xlsx", 512 * 1024)).transpose()?;
        Self::parse(raw, bytes, stop)
    }
    pub fn with_workbook(&self, file: &Path, stop: &AtomicBool) -> Result<Self> {
        ensure!(
            self.study() == Study::Assets,
            "choose the asset workbook study"
        );
        let mut next = Self::parse(
            (*self.raw).clone(),
            Some(read(file, ".xlsx", 512 * 1024)?),
            stop,
        )?;
        next.origin.clone_from(&self.origin);
        Ok(next)
    }
    fn parse(raw: Vec<u8>, bytes: Option<Vec<u8>>, stop: &AtomicBool) -> Result<Self> {
        ensure!(raw.len() <= case::INPUT_LIMIT, "input exceeds one MiB");
        let doc: Document = decode(intake::WORKSPACE, &raw, stop)?;
        doc.check()?;
        ensure!(
            (doc.study() == Study::Assets) == bytes.is_some(),
            "only asset lookups require a separate workbook"
        );
        let normalized = bytes
            .as_deref()
            .map(|data| -> Result<asset_book::Workbook> {
                let sheet: asset_book::Workbook = decode(intake::ASSETS, data, stop)?;
                ensure!(
                    sheet.source_sha256 == digest(data),
                    "workbook bytes changed"
                );
                Ok(sheet)
            })
            .transpose()?;
        check(stop)?;
        let output = doc.evaluate(normalized.as_ref())?;
        check(stop)?;
        Ok(Self {
            document: Arc::new(doc),
            raw: Arc::new(raw),
            sheet: bytes.map(Arc::new),
            output: Arc::new(output),
            origin: None,
            stored: None,
        })
    }
    pub fn study(&self) -> Study {
        self.document.study()
    }
    pub fn output(&self) -> &Output {
        &self.output
    }
    pub fn stored(&self) -> Option<&Stored> {
        self.stored.as_ref()
    }
    pub fn document(&self) -> &Document {
        &self.document
    }
    pub fn view(&self, zone: Option<&str>) -> Result<View<'_>> {
        let projection = match &self.output.analysis {
            Analysis::Validity(r) => Some(display_time(r, zone)?),
            _ => {
                ensure!(zone.is_none(), "only time windows use a Windows zone");
                None
            }
        };
        Ok(View {
            input_sha256: digest(&self.raw),
            sheet_sha256: self.sheet.as_deref().map(|s| digest(s)),
            result_sha256: digest(&serde_json::to_vec(&*self.output)?),
            output: &self.output,
            stored: self.stored.as_ref().map(|s| &s.position),
            zone_source: projection.as_ref().map(|_| {
                if cfg!(target_os = "linux") {
                    if zone.is_some() {
                        "portable_explicit_utc"
                    } else {
                        "portable_default_utc"
                    }
                } else if zone.is_some() {
                    "named_windows_rules"
                } else {
                    "current_windows_system"
                }
            }),
            projection,
        })
    }
    /// Check all outputs against the initial book before writing any of them.
    pub fn guard_destination(&self, path: &Path) -> Result<()> {
        if let Some(origin) = &self.origin {
            input::disjoint(&origin.folder, path)?;
        }
        super::guard_output(path)
    }
    pub fn emit(&self, path: &Path) -> Result<()> {
        self.guard_destination(path)?;
        fresh(path, ".json", &self.raw)
    }
    pub fn emit_workbook(&self, path: &Path) -> Result<()> {
        self.guard_destination(path)?;
        fresh(
            path,
            ".xlsx",
            self.sheet.as_ref().context("no workbook in this study")?,
        )
    }
    pub fn export(&self, path: &Path, zone: Option<&str>) -> Result<()> {
        self.guard_destination(path)?;
        fresh(path, ".json", &serde_json::to_vec(&self.view(zone)?)?)
    }
    fn phases(&self) -> Result<&rollout::Input> {
        let Evidence::Rollout(r) = &self.document.evidence else {
            bail!("expected a phased inventory")
        };
        Ok(r)
    }
    fn revise(&self, phases: rollout::Input, stop: &AtomicBool) -> Result<Self> {
        let doc = Document {
            schema: self.document.schema.clone(),
            evidence: Evidence::Rollout(phases),
        };
        let mut next = Self::parse(serde_json::to_vec(&doc)?, None, stop)?;
        next.origin.clone_from(&self.origin);
        Ok(next)
    }
    pub fn replace_inventory(&self, replacement: &Session, stop: &AtomicBool) -> Result<Self> {
        self.revise(
            rollout::restore(self.phases()?, replacement.phases()?)?,
            stop,
        )
    }
    pub fn select(&self, selection: rollout::Selection, stop: &AtomicBool) -> Result<Self> {
        self.revise(rollout::select(self.phases()?, selection)?, stop)
    }
    pub fn toggle(&self, key: &rollout::Key, stop: &AtomicBool) -> Result<Self> {
        self.revise(rollout::toggle(self.phases()?, key)?, stop)
    }
    pub fn select_items(&self, pairs: &[String], stop: &AtomicBool) -> Result<Self> {
        let r = self.phases()?;
        let mut keys = Vec::new();
        for name in pairs {
            let (phase, id) = name.split_once('/').context("use phase/item")?;
            let p = r
                .phases
                .iter()
                .find(|x| x.id == phase)
                .context("unknown phase")?;
            let item = p
                .items
                .iter()
                .find(|x| x.id == id)
                .context("unknown item")?;
            keys.push(item.key(&r.scope, &p.id));
        }
        self.select(rollout::Selection::Keys(keys), stop)
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct Side {
    pub revision: String,
    pub binding: String,
    pub generation: u64,
    pub selection: rollout::Selection,
    pub selected: Vec<rollout::Key>,
    pub missing: Vec<rollout::Key>,
    pub approved: bool,
    pub ready: bool,
    pub evidence: Vec<String>,
}
impl Side {
    fn new(session: &Session, r: &rollout::Report) -> Self {
        let mut selected: Vec<_> = r
            .rows
            .iter()
            .filter(|x| x.selected)
            .map(|x| x.key.clone())
            .collect();
        selected.sort();
        Self {
            revision: session.output.revision.clone(),
            binding: r.binding.clone(),
            generation: r.generation,
            selection: r.selection.clone(),
            selected,
            missing: r.missing.clone(),
            approved: r.approved,
            ready: r.ready,
            evidence: r.observations.iter().map(|o| o.id.clone()).collect(),
        }
    }
}
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct Difference {
    pub scope: String,
    pub same_basis: bool,
    pub same_selection: bool,
    pub left: Side,
    pub right: Side,
    pub added: Vec<rollout::Key>,
    pub removed: Vec<rollout::Key>,
    pub changed: Vec<rollout::Key>,
    pub evidence_changed: bool,
}
pub fn compare(left: &Session, right: &Session) -> Result<Difference> {
    let (Analysis::Rollout(a), Analysis::Rollout(b)) =
        (&left.output.analysis, &right.output.analysis)
    else {
        bail!("comparison requires two phased inventories");
    };
    ensure!(a.scope == b.scope, "different inventory scopes");
    let keys = |r: &rollout::Report| {
        r.rows
            .iter()
            .map(|x| (x.key.clone(), x.facts.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    let (x, y) = (keys(a), keys(b));
    let before: BTreeSet<_> = x.keys().cloned().collect();
    let after: BTreeSet<_> = y.keys().cloned().collect();
    Ok(Difference {
        scope: a.scope.clone(),
        same_basis: a.binding == b.binding,
        same_selection: a.selection == b.selection
            && a.requested == b.requested
            && a.missing == b.missing,
        left: Side::new(left, a),
        right: Side::new(right, b),
        added: after.difference(&before).cloned().collect(),
        removed: before.difference(&after).cloned().collect(),
        changed: before
            .intersection(&after)
            .filter(|k| x.get(*k) != y.get(*k))
            .cloned()
            .collect(),
        evidence_changed: a.observations != b.observations,
    })
}

/// Reuse S3's approval and query evaluators, grants, saved format and paired
/// reader. Neither adding examples nor comparing coverage changes any old save.
pub fn count_example(minimum: u64, tick: u64, stop: &AtomicBool) -> Result<Review> {
    let mut doc = case::Document::example(case::Study::Query, "baseline")?;
    doc.evidence = case::Evidence::Query(Box::new(query::interface_count_example(minimum)?));
    doc.bounds()?;
    Review::from_input(serde_json::to_vec(&doc)?, tick, stop)
}
pub fn coverage_example(name: &str, tick: u64, stop: &AtomicBool) -> Result<Review> {
    let mut doc = case::Document::example(case::Study::Change, "baseline")?;
    doc.evidence = case::Evidence::Change(Box::new(change::coverage::example(name)?));
    doc.bounds()?;
    Review::from_input(serde_json::to_vec(&doc)?, tick, stop)
}
pub fn compare_coverage(left: &Review, right: &Review) -> Result<change::coverage::Comparison> {
    let (case::Evidence::Change(a), case::Evidence::Change(b)) =
        (&left.document.evidence, &right.document.evidence)
    else {
        bail!("choose two change reviews");
    };
    ensure!(
        left.pinned() && right.pinned(),
        "use two verified saved reviews"
    );
    ensure!(
        left.document.access.map == right.document.access.map
            && left.document.access.case_id == right.document.access.case_id,
        "different case identities"
    );
    left.document.access.authorize(left.now, false)?;
    right.document.access.authorize(right.now, false)?;
    change::coverage::compare(a, b)
}

/// Transient display only. The saved report already contains canonical UTC.
pub fn display_time(
    report: &twin_compare::civil::Report,
    zone: Option<&str>,
) -> Result<windows_time::Projection> {
    #[cfg(not(target_os = "linux"))]
    {
        windows_time::project(report, zone)
    }
    #[cfg(target_os = "linux")]
    {
        use windows_time::{LocalInstant, Projection};
        ensure!(
            matches!(zone, None | Some("UTC")),
            "portable view supports UTC only; Windows zones require Windows"
        );
        let instant = |i: &twin_compare::civil::Instant| LocalInstant {
            unix_ms: i.unix_ms,
            local: i.utc.clone(),
            offset_minutes: 0,
        };
        Ok(Projection {
            zone_id: "UTC".into(),
            from: instant(&report.from),
            until: instant(&report.until),
            at: report.decisions.iter().map(|d| instant(&d.at)).collect(),
        })
    }
}
