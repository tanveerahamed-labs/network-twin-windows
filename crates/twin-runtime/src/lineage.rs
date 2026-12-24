//! Local, synthetic Service history replay. The v3 index lives separately from
//! an existing orders-compare/1 review. Its readers interpret verified results,
//! not raw inputs. They make no claim about historical WASM reader versions.
//! A matching index establishes equality with this reopened review, not origin.
use crate::{
    compare::Review,
    input::{self, Dir},
};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use twin_compare::{
    Verdict,
    case::{self, Analysis, Document, Evidence, Focus, Output},
    change::Read,
    continuity, fingerprint, guide, valid_id,
};
use twin_core::digest;

pub const SCHEMA: u8 = 3;
const FORMAT: &str = "service-history-lineage";
const INDEX_LIMIT: usize = 128 * 1024;

/// A ledger belongs to one review. Transport arrival is separate from the
/// source's "known" tick, which determines eligibility and must stay bound.
#[derive(Default)]
pub struct ReadLedger(BTreeMap<String, Read>);

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
#[must_use]
pub enum Receipt {
    Accepted,
    Duplicate,
    Conflict,
}

impl ReadLedger {
    pub fn receive(&mut self, read: &Read, arrival: u64) -> Result<Receipt> {
        ensure!(
            read.at <= read.known
                && read.known <= arrival
                && read.at < read.expires
                && [
                    &read.dependency,
                    &read.issuer,
                    &read.revision,
                    &read.evidence
                ]
                .into_iter()
                .all(|s| valid_id(s)),
            "invalid dependency reading or arrival"
        );
        if let Some(first) = self.first(&read.evidence) {
            return Ok(if first == read {
                Receipt::Duplicate
            } else {
                Receipt::Conflict
            });
        }
        // At most sixteen cuts, eight services per cut and 128 reads per service.
        ensure!(self.0.len() < 16 * 8 * 128, "history reading limit");
        self.0.insert(read.evidence.clone(), read.clone());
        Ok(Receipt::Accepted)
    }

    pub fn first(&self, id: &str) -> Option<&Read> {
        self.0.get(id)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    format: String,
    schema: u8,
    source_format: String,
    source_sha256: String,
    baseline: String,
    selection: Focus,
    cuts: Vec<Cut>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cut {
    id: String,
    at: u64,
    frame: String,
    previous: Option<String>,
    distinct_readings: usize,
    services: BTreeMap<String, Service>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Service {
    record: String,
    decision: Verdict,
    stale_decisions: usize,
}

/// The only production constructor reopens a complete saved review with
/// the paired intake and current synthetic grant. No path enters its replay.
pub struct Frozen {
    bytes: Vec<u8>,
}

/// Revisions of the local lineage interpretation only.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Reader {
    /// Per-cut decisions and cumulative distinct reading counts.
    V4 = 4,
    /// Also compare consecutive technical records and count stale votes.
    V5 = 5,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Interpretation {
    pub schema: u8,
    pub reader_revision: u8,
    pub baseline: String,
    pub selection: Focus,
    pub source_sha256: String,
    pub lineage_sha256: String,
    pub events: Vec<Event>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Event {
    pub id: String,
    pub at: u64,
    pub frame: String,
    pub previous: Option<String>,
    pub decision: Verdict,
    pub distinct_readings: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes: Option<Changes>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Changes {
    pub changed_services: Vec<String>,
    pub stale_decisions: usize,
}

/// Local display metadata and a borrowed subset. A view cannot be replayed
/// in place of its underlying index.
#[derive(Debug, Serialize)]
pub struct View<'a> {
    pub tab_label: &'a str,
    pub events: Vec<&'a Event>,
}

impl Interpretation {
    pub fn view<'a>(&'a self, tab_label: &'a str, hidden: Option<&'a str>) -> View<'a> {
        View {
            tab_label,
            events: self.visible(hidden).collect(),
        }
    }

    /// Presentation filtering is applied only after the entire chain passed.
    pub fn visible<'a>(&'a self, hidden: Option<&'a str>) -> impl Iterator<Item = &'a Event> + 'a {
        self.events
            .iter()
            .filter(move |event| Some(event.id.as_str()) != hidden)
    }
}

impl Frozen {
    pub fn open(path: &Path, at: u64, stop: &AtomicBool) -> Result<Self> {
        let saved = Review::reopen(path, at, stop)?;
        let frozen = Self::project(
            &saved.document,
            &saved.output,
            &saved.guidance,
            &saved.focus,
        )?;
        ensure!(!stop.load(Ordering::Acquire), "cancelled");
        Ok(frozen)
    }

    // Only called with the already verified, re-evaluated source. This is a
    // canonical content identity, independent of transport IDs and whitespace.
    pub(crate) fn project(
        document: &Document,
        output: &Output,
        guidance: &guide::Report,
        selection: &Focus,
    ) -> Result<Self> {
        let (Evidence::Continuity(history), Analysis::Continuity(report)) =
            (&document.evidence, &output.analysis)
        else {
            bail!("select a saved Service history review")
        };
        output.check_focus(document, selection)?;
        let mut ledger = ReadLedger::default();
        let mut cuts = Vec::new();
        for event in &history.events {
            let frame = fingerprint(&(
                "s3-service-frame/1",
                &history.services,
                &history.roots,
                event,
            ))?;
            let mut services = BTreeMap::new();
            for state in &event.services {
                let reads = match &state.review {
                    continuity::Review::Proposal(p) => &p.current.reads,
                    continuity::Review::Continue(c) => &c.reads,
                };
                for read in reads {
                    ensure!(
                        ledger.receive(read, event.at)? != Receipt::Conflict,
                        "evidence identity has a different payload"
                    );
                }
            }
            for row in report.rows.iter().filter(|row| row.event == event.id) {
                ensure!(
                    row.frame == frame && row.at == event.at,
                    "event evidence differs"
                );
                let service = Service {
                    record: row.record.clone(),
                    decision: row.decision,
                    stale_decisions: row.stale.len(),
                };
                ensure!(
                    services.insert(row.service.clone(), service).is_none(),
                    "duplicate service"
                );
            }
            ensure!(
                services.len() == history.services.len() && !services.is_empty(),
                "incomplete service history cut"
            );
            cuts.push(Cut {
                id: event.id.clone(),
                at: event.at,
                frame,
                previous: event.previous.clone(),
                distinct_readings: ledger.0.len(),
                services,
            });
        }
        let source_sha256 = fingerprint(&(
            fingerprint(document)?,
            fingerprint(output)?,
            fingerprint(guidance)?,
            selection,
        ))?;
        let bytes = serde_json::to_vec(&Index {
            format: FORMAT.into(),
            schema: SCHEMA,
            source_format: document.schema.clone(),
            source_sha256,
            baseline: document.access.map.clone(),
            selection: selection.clone(),
            cuts,
        })?;
        ensure!(bytes.len() <= INDEX_LIMIT, "history index size limit");
        Ok(Self { bytes })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Verify a relocated one-file lineage directory against the canonical
    /// index of this reopened source. Never parse outside bytes as authority.
    pub fn verify_folder(
        &self,
        folder: &Path,
        expected_baseline: &str,
        supported_schema: u8,
        reader: Reader,
    ) -> Result<Interpretation> {
        let dir = Dir::open(folder)?;
        ensure!(
            dir.names(1)? == ["lineage.json"],
            "lineage inventory differs"
        );
        let file = dir.open_file("lineage.json")?;
        let offered = input::read_pinned(&file, INDEX_LIMIT)?;
        ensure!(
            dir.names(1)? == ["lineage.json"],
            "lineage inventory changed"
        );
        self.verify_bytes(&offered, expected_baseline, supported_schema, reader)
    }

    pub fn verify_bytes(
        &self,
        offered: &[u8],
        expected_baseline: &str,
        supported_schema: u8,
        reader: Reader,
    ) -> Result<Interpretation> {
        ensure!(
            self.bytes() == offered,
            "lineage differs from the reopened source"
        );
        self.replay(expected_baseline, supported_schema, reader)
    }

    pub fn replay(
        &self,
        expected_baseline: &str,
        supported_schema: u8,
        reader: Reader,
    ) -> Result<Interpretation> {
        let index: Index = serde_json::from_slice(self.bytes())?;
        ensure!(
            index.format == FORMAT
                && index.source_format == case::FORMAT
                && index.schema == SCHEMA
                && index.schema <= supported_schema,
            "unsupported lineage schema"
        );
        ensure!(
            index.baseline == expected_baseline && index.selection.map == expected_baseline,
            "saved baseline differs from expected baseline"
        );
        ensure!(
            (1..=16).contains(&index.cuts.len()),
            "invalid history length"
        );
        let mut events = Vec::new();
        let mut prior: Option<&Cut> = None;
        for cut in &index.cuts {
            ensure!(
                cut.previous.as_deref() == prior.map(|p| p.frame.as_str())
                    && cut.at > prior.map_or(0, |p| p.at),
                "missing or unordered prerequisite frame"
            );
            let changes = match reader {
                Reader::V4 => None,
                Reader::V5 => Some(Changes {
                    changed_services: cut
                        .services
                        .iter()
                        .filter_map(|(name, service)| {
                            let old = prior?.services.get(name)?;
                            (old.record != service.record).then(|| name.clone())
                        })
                        .collect(),
                    stale_decisions: cut
                        .services
                        .values()
                        .map(|service| service.stale_decisions)
                        .sum(),
                }),
            };
            events.push(Event {
                id: cut.id.clone(),
                at: cut.at,
                frame: cut.frame.clone(),
                previous: cut.previous.clone(),
                decision: Verdict::all(cut.services.values().map(|s| s.decision)),
                distinct_readings: cut.distinct_readings,
                changes,
            });
            prior = Some(cut);
        }
        Ok(Interpretation {
            schema: index.schema,
            reader_revision: reader as u8,
            baseline: index.baseline,
            selection: index.selection,
            source_sha256: index.source_sha256,
            lineage_sha256: digest(self.bytes()),
            events,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };
    use twin_compare::case::{Direction, Study};

    fn document() -> Result<Document> {
        let mut doc = Document::example(Study::Continuity, "member-changed")?;
        doc.access.map = "B7".into();
        Ok(doc)
    }

    fn freeze(doc: &Document, direction: Direction) -> Result<Frozen> {
        let answer = Output::evaluate(doc, &AtomicBool::new(false))?;
        let focus = answer.focus(doc, None, direction)?;
        Frozen::project(doc, &answer, &answer.guide()?, &focus)
    }

    #[test]
    fn w1_1_baseline_and_selection_are_bound_but_tab_title_is_local() -> Result<()> {
        let mut doc = document()?;
        let source = freeze(&doc, Direction::Forward)?;
        let bytes = source.bytes().to_vec();
        let result = source.replay("B7", 3, Reader::V4)?;
        let before = result.view("History", None);
        let after = result.view("Investigate", None);
        assert_ne!(before.tab_label, after.tab_label);
        assert_eq!(before.events, after.events);
        assert_eq!(source.verify_bytes(&bytes, "B7", 3, Reader::V4)?, result);
        assert!(source.verify_bytes(&bytes, "B8", 3, Reader::V4).is_err());
        let reverse = freeze(&doc, Direction::Reverse)?;
        assert!(reverse.verify_bytes(&bytes, "B7", 3, Reader::V4).is_err());
        doc.access.map = "B8".into();
        let other = freeze(&doc, Direction::Forward)?;
        assert_eq!(result.events, other.replay("B8", 3, Reader::V4)?.events);
        assert!(other.verify_bytes(&bytes, "B8", 3, Reader::V4).is_err());
        assert_eq!(source.bytes(), bytes);
        Ok(())
    }

    #[test]
    fn w1_2_missing_prerequisite_is_not_a_hidden_row() -> Result<()> {
        let mut doc = document()?;
        let source = freeze(&doc, Direction::Forward)?;
        let result = source.replay("B7", 3, Reader::V5)?;
        let events = &result.events;
        assert_eq!(events.len(), 3);
        assert_eq!(events[1].previous.as_ref(), Some(&events[0].frame));
        assert_eq!(events[2].previous.as_ref(), Some(&events[1].frame));
        assert_eq!(
            result.visible(Some(&events[0].id)).collect::<Vec<_>>(),
            vec![&events[1], &events[2]]
        );
        assert_eq!(source.replay("B7", 3, Reader::V5)?, result);
        let Evidence::Continuity(history) = &mut doc.evidence else {
            unreachable!()
        };
        history.events.remove(0);
        assert!(freeze(&doc, Direction::Forward).is_err());
        let mut stripped: Index = serde_json::from_slice(source.bytes())?;
        stripped.cuts.remove(0);
        let broken = Frozen {
            bytes: serde_json::to_vec(&stripped)?,
        };
        assert!(broken.replay("B7", 3, Reader::V4).is_err());
        stripped.cuts[0].previous = None;
        assert!(
            source
                .verify_bytes(&serde_json::to_vec(&stripped)?, "B7", 3, Reader::V5)
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn w1_3_revisiting_the_old_reader_preserves_the_first_interpretation() -> Result<()> {
        let source = freeze(&document()?, Direction::Forward)?;
        let bytes = source.bytes().to_vec();
        let old = source.replay("B7", 3, Reader::V4)?;
        let saved = serde_json::to_vec(&old)?;
        let new = source.replay("B7", 3, Reader::V5)?;
        assert_eq!((old.reader_revision, new.reader_revision), (4, 5));
        assert_eq!(old.lineage_sha256, new.lineage_sha256);
        assert!(old.events.iter().all(|e| e.changes.is_none()));
        let last = new.events[2].changes.as_ref().unwrap();
        assert_eq!(last.changed_services, ["billing"]);
        assert_eq!(last.stale_decisions, 2);
        assert_eq!(serde_json::to_vec(&old)?, saved);
        assert_eq!(
            serde_json::to_vec(&source.replay("B7", 3, Reader::V4)?)?,
            saved
        );
        assert_eq!(source.bytes(), bytes);
        Ok(())
    }

    #[test]
    fn w2_1_dependency_readings_keep_first_payload_and_ignore_redelivery_time() -> Result<()> {
        let mut ledger = ReadLedger::default();
        let first = Read {
            dependency: "circuit".into(),
            issuer: "registry".into(),
            revision: "v1".into(),
            at: 3,
            known: 4,
            expires: 12,
            evidence: "read-circuit-3".into(),
        };
        assert_eq!(ledger.receive(&first, 5)?, Receipt::Accepted);
        assert_eq!(ledger.receive(&first, 5)?, Receipt::Duplicate);
        let mut changed = first.clone();
        changed.expires = 13;
        assert_eq!(ledger.receive(&changed, 5)?, Receipt::Conflict);
        assert_eq!(ledger.receive(&first, 9)?, Receipt::Duplicate);
        assert_eq!(ledger.first(&first.evidence), Some(&first));
        assert_eq!(ledger.0.len(), 1);
        Ok(())
    }

    #[test]
    fn w6_1_relocated_schema_three_index_refuses_older_capability_without_conversion() -> Result<()>
    {
        let source = freeze(&document()?, Direction::Forward)?;
        let expected = source.replay("B7", 3, Reader::V5)?;
        let root = crate::input::private_temp().join(format!(
            "lineage-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
        ));
        #[cfg(windows)]
        assert!(
            root.to_string_lossy()
                .to_ascii_lowercase()
                .starts_with(r"c:\")
        );
        let first = root.join("original");
        let second = root.join("relocated");
        let third = root.join("relocated-again");
        fs::create_dir(&root)?;
        fs::create_dir(&first)?;
        fs::write(first.join("lineage.json"), source.bytes())?;
        fs::rename(&first, &second)?;
        assert_eq!(
            source.verify_folder(&second, "B7", 3, Reader::V5)?,
            expected
        );
        let error = source
            .verify_folder(&second, "B7", 2, Reader::V5)
            .unwrap_err();
        assert_eq!(error.to_string(), "unsupported lineage schema");
        fs::rename(&second, &third)?;
        assert_eq!(source.verify_folder(&third, "B7", 3, Reader::V5)?, expected);
        let file = third.join("lineage.json");
        assert_eq!(fs::read(&file)?, source.bytes());
        let mut changed = source.bytes().to_vec();
        changed.push(b' ');
        fs::write(&file, changed)?;
        assert!(source.verify_folder(&third, "B7", 3, Reader::V5).is_err());
        fs::remove_file(file)?;
        fs::remove_dir(third)?;
        fs::remove_dir(root)?;
        Ok(())
    }
}
