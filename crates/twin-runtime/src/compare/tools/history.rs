//! Immutable, ordered local revisions. A successful publication is one
//! directory rename after a full replay. The reader never combines files from
//! separate generations or treats an interrupted staging directory as a save.
use super::super::{check, outside_staging, stage_in, staging};
use super::{Session, Study};
use crate::input::{self, Dir};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use twin_compare::{case, fingerprint, workspace::Analysis};
use twin_core::digest;

const FORMAT: &str = "network-twin/local-revision/1";
const MAX_REVISIONS: usize = 128;
const MAX_ENTRIES: usize = 512;
const MAX_BOOK_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub number: usize,
    pub book: String,
    pub previous: Option<String>,
    pub seal: String,
}
#[derive(Debug, Clone)]
pub struct Stored {
    pub folder: PathBuf,
    pub position: Position,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    format: String,
    study: Study,
    scope: Option<String>,
    position: Position,
    revision: String,
    source: String,
    result: String,
    sheet: Option<String>,
}
impl Record {
    fn bind(&self) -> Result<String> {
        fingerprint(&(
            &self.format,
            self.study,
            &self.scope,
            self.position.number,
            &self.position.book,
            &self.position.previous,
            &self.revision,
            &self.source,
            &self.result,
            &self.sheet,
        ))
    }
    fn matches(&self, session: &Session) -> bool {
        self.study == session.study() && self.scope.as_deref() == scope(session)
    }
    fn expected_files(&self) -> Vec<String> {
        let mut files = vec![
            "record.json".into(),
            "result.json".into(),
            "source.json".into(),
        ];
        if self.sheet.is_some() {
            files.insert(0, "assets.xlsx".into());
        }
        files
    }
}
fn scope(session: &Session) -> Option<&str> {
    match &session.output.analysis {
        Analysis::Rollout(r) => Some(r.scope.as_str()),
        _ => None,
    }
}
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Checkpoint {
    SourceSynced,
    ResultSynced,
    RecordSynced,
    BeforePublish,
    Published,
}
fn name(n: usize) -> String {
    format!("revision-{n:04}")
}
fn entries(root: &Dir) -> Result<Vec<String>> {
    let mut names = root.names(MAX_ENTRIES)?;
    names.retain(|n| !staging(n));
    ensure!(names.len() <= MAX_REVISIONS, "too many revisions");
    Ok(names)
}
fn add(total: &mut usize, bytes: usize) -> Result<()> {
    *total = total.checked_add(bytes).context("book size overflow")?;
    ensure!(
        *total <= MAX_BOOK_BYTES,
        "review history exceeds local replay budget"
    );
    Ok(())
}
fn bytes(folder: &Dir, name: &str, limit: usize, total: &mut usize) -> Result<Vec<u8>> {
    let f = folder.open_file(name)?;
    let buf = input::read_pinned(&f, limit)?;
    add(total, buf.len())?;
    Ok(buf)
}

fn load(
    folder: &Dir,
    prior: Option<&Record>,
    n: usize,
    total: &mut usize,
    stop: &AtomicBool,
    reevaluate: bool,
) -> Result<(Record, Option<Session>)> {
    check(stop)?;
    let meta = bytes(folder, "record.json", 4096, total)?;
    let record: Record = serde_json::from_slice(&meta)?;
    ensure!(
        record.format == FORMAT
            && record.position.number == n
            && serde_json::to_vec(&record)? == meta
            && record.bind()? == record.position.seal
            && record.position.book.len() == 64
            && record.position.book.bytes().all(|c| c.is_ascii_hexdigit())
            && record.position.previous.as_ref() == prior.map(|r| &r.position.seal)
            && (record.study == Study::Assets) == record.sheet.is_some(),
        "revision identity or predecessor differs"
    );
    if let Some(parent) = prior {
        ensure!(
            parent.position.book == record.position.book
                && parent.study == record.study
                && parent.scope == record.scope,
            "revision belongs to a different history"
        );
    }
    ensure!(
        folder.names(4)? == record.expected_files(),
        "unexpected contents in saved revision"
    );
    let raw = bytes(folder, "source.json", case::INPUT_LIMIT, total)?;
    let output = bytes(folder, "result.json", case::RESULT_LIMIT, total)?;
    ensure!(
        record.source == digest(&raw) && record.result == digest(&output),
        "saved evidence or result differs"
    );
    let sheet = if let Some(hash) = &record.sheet {
        let raw = bytes(folder, "assets.xlsx", 512 * 1024, total)?;
        ensure!(digest(&raw) == *hash, "stored workbook differs");
        Some(raw)
    } else {
        None
    };
    let session = if reevaluate {
        let session = Session::parse(raw, sheet, stop)?;
        ensure!(
            record.matches(&session)
                && record.revision == session.output.revision
                && serde_json::to_vec(&*session.output)? == output,
            "recomputed answer differs from this revision"
        );
        Some(session)
    } else {
        None
    };
    check(stop)?;
    Ok((record, session))
}

struct Chain {
    last: Record,
    session: Session,
    total: usize,
}
fn verified(root: &Dir, version: Option<usize>, stop: &AtomicBool) -> Result<Chain> {
    // Explicit recovery needs only the requested committed prefix. A corrupt
    // later revision or many abandoned drafts cannot disable this path.
    let names = if version.is_some() {
        Vec::new()
    } else {
        entries(root)?
    };
    let limit = version.unwrap_or(names.len());
    ensure!(
        limit > 0 && limit <= MAX_REVISIONS,
        "no such committed revision"
    );
    let mut total = 0;
    let mut previous = None;
    for n in 1..=limit {
        let leaf = name(n);
        ensure!(
            version.is_some() || names[n - 1] == leaf,
            "revision {n} is missing or extra content is present"
        );
        let dir = Dir::open(&root.path.join(&leaf))?;
        let (record, current) = load(&dir, previous.as_ref(), n, &mut total, stop, n == limit)
            .with_context(|| {
                format!("Cannot verify revision {n}. Open an earlier intact revision explicitly.")
            })?;
        if let Some(mut session) = current {
            if version.is_none() {
                ensure!(entries(root)? == names, "review advanced during reopen");
            }
            session.stored = Some(Stored {
                folder: root.path.clone(),
                position: record.position.clone(),
            });
            session.origin.clone_from(&session.stored);
            return Ok(Chain {
                last: record,
                session,
                total,
            });
        }
        previous = Some(record);
    }
    anyhow::bail!("no committed revision")
}
pub fn reopen(folder: &Path, version: Option<usize>, stop: &AtomicBool) -> Result<Session> {
    let dir = Dir::open(folder)?;
    outside_staging(&dir.path)?;
    Ok(verified(&dir, version, stop)?.session)
}

fn successor(
    old: &twin_compare::rollout::Report,
    next: &twin_compare::rollout::Report,
) -> Result<()> {
    ensure!(
        next.scope == old.scope && next.generation >= old.generation,
        "the incoming generation is older than the saved review"
    );
    ensure!(
        next.binding == old.binding || next.generation > old.generation,
        "a changed inventory or selection needs a new generation"
    );
    ensure!(
        next.decisions.starts_with(&old.decisions),
        "recorded approval history is missing or changed"
    );
    // Restoring a former evidence basis is a new change after an edit.
    // A true successor may contain a newly issued synthetic approval only.
    if next.binding != old.binding && next.approved {
        ensure!(
            next.decisions.len() > old.decisions.len()
                && next
                    .decisions
                    .last()
                    .is_some_and(|d| d.generation == next.generation && d.binding == next.binding),
            "a prior approval cannot be carried into a different selection"
        );
    }
    Ok(())
}

/// A writer must either create a fresh history or identify the exact current
/// head it is advancing. The optional progress handler may wait for the caller.
/// An interruption after Published cannot make the committed version disappear.
pub fn publish(
    session: &Session,
    folder: &Path,
    expected: Option<&str>,
    stop: &AtomicBool,
    mut progress: impl FnMut(Checkpoint) -> Result<()>,
) -> Result<Session> {
    check(stop)?;
    let (parent, leaf) = input::safe_file_location(folder)?;
    let path = parent.path.join(&leaf);
    outside_staging(&path)?;
    let position = if expected.is_some() {
        let root = Dir::open(&path)?;
        write_revision(session, &root, expected, stop, &mut progress)?
    } else {
        // Until the first commit, neither an unrelated export nor a reader
        // should see an incomplete destination. Prepare the complete book in
        // a sibling draft. The outer rename is the only publication.
        session.guard_destination(&path)?;
        stage_in(&parent, &leaf, stop, |draft| {
            let first = write_revision(session, draft, None, stop, &mut progress)?;
            progress(Checkpoint::BeforePublish)?;
            ensure!(
                verified(draft, None, stop)?.last.position == first,
                "new review changed before publication"
            );
            Ok(first)
        })?
    };
    progress(Checkpoint::Published)
        .context("revision was published before acknowledgement stopped")?;
    let result = reopen(&path, Some(position.number), stop)?;
    ensure!(
        result.stored().map(|s| &s.position) == Some(&position),
        "published generation differs"
    );
    Ok(result)
}

fn write_revision(
    session: &Session,
    root: &Dir,
    expected: Option<&str>,
    stop: &AtomicBool,
    progress: &mut impl FnMut(Checkpoint) -> Result<()>,
) -> Result<Position> {
    let mut total = 0;
    let prior = if let Some(seal) = expected {
        let chain = verified(root, None, stop)?;
        ensure!(
            chain.last.position.seal == seal,
            "the expected head is stale"
        );
        ensure!(
            chain.last.matches(session),
            "appending requires the same study and inventory scope"
        );
        if let Some(origin) = &session.origin {
            ensure!(
                origin.position == chain.last.position,
                "an older revision cannot be appended as the current review"
            );
        }
        if let (Analysis::Rollout(old), Analysis::Rollout(new)) =
            (&chain.session.output.analysis, &session.output.analysis)
        {
            successor(old, new)?;
        }
        total = chain.total;
        Some(chain.last)
    } else {
        ensure!(entries(root)?.is_empty(), "new review is no longer empty");
        None
    };
    let n = prior.as_ref().map_or(1, |p| p.position.number + 1);
    ensure!(n <= MAX_REVISIONS, "review history full");
    let book = match &prior {
        Some(prev) => prev.position.book.clone(),
        None => super::super::local_ref()?,
    };
    let body = serde_json::to_vec(&*session.output)?;
    let mut record = Record {
        format: FORMAT.into(),
        study: session.study(),
        scope: scope(session).map(str::to_owned),
        position: Position {
            number: n,
            book,
            previous: prior.as_ref().map(|r| r.position.seal.clone()),
            seal: String::new(),
        },
        revision: session.output.revision.clone(),
        source: digest(&session.raw),
        result: digest(&body),
        sheet: session.sheet.as_deref().map(|s| digest(s)),
    };
    record.position.seal = record.bind()?;
    stage_in(root, &name(n), stop, |dir| {
        dir.write("source.json", &session.raw)?;
        progress(Checkpoint::SourceSynced)?;
        check(stop)?;
        if let Some(sheet) = &session.sheet {
            dir.write("assets.xlsx", sheet)?;
        }
        dir.write("result.json", &body)?;
        progress(Checkpoint::ResultSynced)?;
        check(stop)?;
        dir.write("record.json", &serde_json::to_vec(&record)?)?;
        progress(Checkpoint::RecordSynced)?;
        let (read_back, reopened) = load(dir, prior.as_ref(), n, &mut total, stop, true)?;
        ensure!(
            read_back.position == record.position
                && reopened
                    .as_ref()
                    .is_some_and(|v| v.output == session.output),
            "staged publication differs"
        );
        check(stop)?;
        if let Some(parent) = &prior {
            ensure!(
                verified(root, None, stop)?.last.position == parent.position,
                "review changed before publication"
            );
            progress(Checkpoint::BeforePublish)?;
        } else {
            ensure!(
                entries(root)?.is_empty(),
                "new review changed before publication"
            );
        }
        Ok(())
    })?;
    Ok(record.position)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_abandoned_draft_is_distinct_from_a_published_number() {
        assert!(staging(".compare-100-200.part"));
        for n in [
            "revision-0001",
            ".compare-not-a-draft.part",
            ".compare-1-3.part.json",
        ] {
            assert!(!staging(n));
        }
    }
    #[test]
    fn aggregate_limits_are_inclusive() {
        let mut used = MAX_BOOK_BYTES - 1;
        assert!(add(&mut used, 1).is_ok());
        assert!(add(&mut used, 1).is_err());
    }
}
