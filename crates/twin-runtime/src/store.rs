//! Append-only local case catalog. The only writer transaction publishes bytes,
//! their manifest, a reproducibility receipt and a head together.
use super::Admission;
use super::{
    Draft,
    input::{self, Dir},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use twin_core::*;

const APP_ID: i64 = 0x4e545731;
const SCHEMA:&str="
 CREATE TABLE config (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
 CREATE TABLE evidence (hash TEXT PRIMARY KEY, payload BLOB NOT NULL) WITHOUT ROWID;
 CREATE TABLE revisions (
   id INTEGER PRIMARY KEY, identity TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, cutoff INTEGER NOT NULL,
   version TEXT NOT NULL, proof TEXT NOT NULL, entry_count INTEGER NOT NULL,
   created TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')));
 CREATE TABLE files (
   revision INTEGER NOT NULL REFERENCES revisions(id), role TEXT NOT NULL, hash TEXT NOT NULL REFERENCES evidence(hash),
   PRIMARY KEY (revision,role)) WITHOUT ROWID;
 CREATE TABLE bookmarks(revision INTEGER PRIMARY KEY REFERENCES revisions(id),selection TEXT NOT NULL);
 CREATE TABLE active (singleton INTEGER PRIMARY KEY CHECK(singleton=1), head INTEGER NOT NULL REFERENCES revisions(id));";

/// Local presentation state belongs to a specific root. It never changes
/// evidence, influences evaluation or travels in a recipient vector.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Bookmark {
    /// Observation of the exact local selection when it was opened. Not
    /// serialized as part of the data, replay record or grant.
    #[serde(skip)]
    pub previous: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<Box<Notes>>,
    pub root: String,
    pub ledger: bool,
    pub field: String,
    pub role: Role,
    pub ordinal: Option<u32>,
    pub filter: String,
    pub member: Option<Member>,
}
/// User annotations are separate from evidence, authority and results.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Notes {
    pub actor: String,
    pub next_owner: String,
    pub question: String,
    pub unresolved: String,
    pub completed: String,
    pub event_page: usize,
}
impl Bookmark {
    pub fn fingerprint(&self) -> Result<String> {
        Ok(digest(&serde_json::to_vec(self)?))
    }
    pub fn validate(&self, d: &Draft) -> Result<()> {
        let v = &d.view;
        ensure!(
            self.root == v.identity
                && v.field(&self.field).is_some()
                && v.scope.roles().contains(&self.role),
            "bookmark outside scope"
        );
        ensure!(
            self.filter.len() <= 512 && !self.filter.chars().any(char::is_control),
            "invalid filter"
        );
        if v.scope == Audience::Limited {
            ensure!(self.filter.is_empty(), "no private filter in limited mode")
        }
        if let Some(n) = &self.notes {
            ensure!(v.scope == Audience::Full, "notes outside audience");
            ensure!(
                [
                    &n.actor,
                    &n.next_owner,
                    &n.question,
                    &n.unresolved,
                    &n.completed
                ]
                .iter()
                .all(|s| s.len() <= 1024 && !s.chars().any(char::is_control)),
                "invalid note"
            );
            let last = v
                .field("events")
                .map_or(0, |f| f.values.len().saturating_sub(1) / 8);
            ensure!(n.event_page <= last, "saved event page outside scope");
        }
        if let Some(id) = self.ordinal {
            ensure!(
                id != 0
                    && v.sources
                        .get(&self.role)
                        .is_some_and(|s| id as usize <= s.lines.len()),
                "missing bookmarked row"
            )
        }
        if let Some(key) = &self.member {
            ensure!(
                v.members.iter().any(|m| &m.member == key),
                "missing bookmarked member"
            )
        }
        Ok(())
    }
}
fn set_bookmark(db: &Connection, id: i64, d: &Draft, b: Option<&Bookmark>) -> Result<()> {
    if let Some(b) = b {
        b.validate(d)?;
        let current: Option<String> = db
            .query_row(
                "SELECT selection FROM bookmarks WHERE revision=?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        let next = serde_json::to_string(b)?;
        if let Some(previous) = current {
            if previous == next {
                return Ok(());
            }
            let old: Bookmark = serde_json::from_str(&previous)?;
            old.validate(d)?;
            ensure!(
                b.previous.as_deref() == Some(digest(previous.as_bytes()).as_str()),
                "Stored notes or selection differ. Open this revision in History before editing it."
            );
            db.execute_batch("CREATE TABLE IF NOT EXISTS bookmark_history(id INTEGER PRIMARY KEY,revision INTEGER NOT NULL REFERENCES revisions(id),selection TEXT NOT NULL)")?;
            db.execute(
                "INSERT INTO bookmark_history(revision,selection) VALUES (?1,?2)",
                params![id, previous],
            )?;
        }
        db.execute(
            "INSERT OR REPLACE INTO bookmarks(revision,selection) VALUES (?1,?2)",
            params![id, next],
        )?;
    }
    Ok(())
}

pub struct Catalog {
    connection: Connection,
    scope: Audience,
    _dir: Dir,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub id: i64,
    pub identity: String,
    pub repeated: bool,
}
#[derive(Debug, Clone, serde::Serialize)]
pub struct Entry {
    pub id: i64,
    pub identity: String,
    pub created: String,
    pub files: u32,
    pub current: bool,
}
impl Catalog {
    pub fn open(path: &Path, scope: Audience, writable: bool) -> Result<Self> {
        let (dir, leaf) = input::safe_file_location(path)?;
        if writable {
            input::outside_scale(&dir)?;
        }
        ensure!(
            leaf.ends_with(".sqlite3") || leaf.ends_with(".db"),
            "select a local .sqlite3 or .db catalog"
        );
        let db = dir.path.join(&leaf);
        let exists = db.try_exists()?;
        ensure!(
            exists || writable,
            "no saved catalog at the selected location"
        );
        for suffix in ["", "-journal", "-wal", "-shm"] {
            let file = dir.path.join(format!("{leaf}{suffix}"));
            if !exists && !suffix.is_empty() {
                ensure!(!file.try_exists()?, "unexpected catalog sidecar")
            }
            input::check_sidecar(&file)?;
        }
        if exists {
            use std::io::Read;
            let mut header = [0; 72];
            dir.database_header(&leaf)?
                .read_exact(&mut header)
                .context("incomplete or unrelated catalog")?;
            ensure!(
                &header[..16] == b"SQLite format 3\0"
                    && header[68..72] == (APP_ID as u32).to_be_bytes(),
                "unrecognized database"
            );
        }
        // SQLite can roll back its own interrupted writer when reopening a private
        // catalog. No new schema or receipt is allowed on this recovery path.
        let hot = exists && dir.path.join(format!("{leaf}-journal")).try_exists()?;
        let flags = if writable || hot {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        };
        let flags = if exists {
            flags
        } else {
            flags | OpenFlags::SQLITE_OPEN_CREATE
        };
        let mut con = Connection::open_with_flags(&db, flags)?;
        con.busy_timeout(Duration::from_secs(3))?;
        con.execute_batch("PRAGMA foreign_keys=ON;PRAGMA trusted_schema=OFF;PRAGMA temp_store=MEMORY;PRAGMA synchronous=FULL;")?;
        if !exists {
            let tx = con.transaction_with_behavior(TransactionBehavior::Immediate)?;
            ensure!(
                tx.pragma_query_value(None, "application_id", |r| r.get::<_, i64>(0))? == 0,
                "catalog creation race"
            );
            tx.execute_batch(SCHEMA)?;
            tx.pragma_update(None, "application_id", APP_ID)?;
            tx.pragma_update(None, "user_version", 3)?;
            tx.execute("INSERT INTO config VALUES ('audience',?1)", [scope.name()])?;
            tx.commit()?;
            // Preserve older rollback catalogs in their existing mode. Start
            // new catalogs in WAL only after the app ID is in the main file.
            let mode: String = con.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
            ensure!(mode == "wal", "WAL unavailable for new local catalog");
        }
        ensure!(
            con.pragma_query_value(None, "application_id", |r| r.get::<_, i64>(0))? == APP_ID
                && con.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == 3,
            "catalog profile mismatch"
        );
        ensure!(
            con.query_row("SELECT value FROM config WHERE key='audience'", [], |r| {
                r.get::<_, String>(0)
            })? == scope.name(),
            "catalog audience mismatch"
        );
        if writable {
            con.pragma_update(None, "wal_autocheckpoint", 256)?;
            con.pragma_update(None, "journal_size_limit", 33554432)?;
        } else {
            con.pragma_update(None, "query_only", true)?;
        }
        Ok(Self {
            connection: con,
            scope,
            _dir: dir,
        })
    }
    /// Return (frames in WAL, pending frames). A pinned reader is an
    /// observation, not a failed admission. Never force it off a snapshot.
    pub fn checkpoint(&self) -> Result<Option<(i64, i64)>> {
        let mode: String = self
            .connection
            .pragma_query_value(None, "journal_mode", |r| r.get(0))?;
        if mode != "wal" {
            return Ok(None);
        }
        let (busy, log, done): (i64, i64, i64) =
            self.connection
                .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                })?;
        ensure!(
            busy == 0 && log >= 0 && done >= 0 && done <= log,
            "checkpoint state unavailable"
        );
        Ok(Some((log, log - done)))
    }
    pub fn entries(&self) -> Result<Vec<Entry>> {
        let mut st=self.connection.prepare("SELECT id,identity,created,entry_count,coalesce(id=(SELECT head FROM active),0) FROM revisions ORDER BY id DESC")?;
        Ok(st
            .query_map([], |r| {
                Ok(Entry {
                    id: r.get(0)?,
                    identity: r.get(1)?,
                    created: r.get(2)?,
                    files: r.get(3)?,
                    current: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?)
    }
    pub fn save(&mut self, d: &Draft, cancel: &AtomicBool) -> Result<Receipt> {
        self.save_view(d, None, cancel)
    }
    pub fn bookmark(&self, id: i64, d: &Draft) -> Result<Option<Bookmark>> {
        let b: Option<String> = self
            .connection
            .query_row(
                "SELECT selection FROM bookmarks WHERE revision=?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        b.map(|v| {
            let mut mark: Bookmark = serde_json::from_str(&v)?;
            mark.validate(d)?;
            mark.previous = Some(digest(v.as_bytes()));
            Ok(mark)
        })
        .transpose()
    }
    pub fn selection_history(&self, id: i64, d: &Draft) -> Result<Vec<Bookmark>> {
        let exists:bool=self.connection.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='bookmark_history')",[],|row|row.get(0))?;
        if !exists {
            return Ok(vec![]);
        }
        let mut st = self
            .connection
            .prepare("SELECT selection FROM bookmark_history WHERE revision=?1 ORDER BY id")?;
        let mut out = vec![];
        for item in st.query_map([id], |r| r.get::<_, String>(0))? {
            let mark: Bookmark = serde_json::from_str(&item?)?;
            mark.validate(d)?;
            out.push(mark)
        }
        Ok(out)
    }
    pub fn save_view(
        &mut self,
        d: &Draft,
        bookmark: Option<&Bookmark>,
        cancel: &AtomicBool,
    ) -> Result<Receipt> {
        let view = &d.view;
        ensure!(
            view.sources.values().any(|s| s.unbound.is_none())
                && view.sources.values().all(|s| s.unbound.is_none()),
            "an unbound preview cannot be saved"
        );
        ensure!(self.scope == view.scope, "catalog audience mismatch");
        ensure!(
            view.mode == d.admission.mode
                && view.identity == d.admission.identity(&d.files, view.scope, view.cutoff)?,
            "draft no longer matches selected revision"
        );
        ensure!(!cancel.load(Ordering::Relaxed), "admission cancelled");
        let proof = digest(&serde_json::to_vec(view.as_ref())?);
        let tx = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let prev = tx
            .query_row(
                "SELECT id,proof FROM revisions WHERE identity=?1",
                [&view.identity],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?;
        if let Some((id, persisted)) = prev {
            ensure!(proof == persisted, "existing receipt differs");
            let ok:bool=tx.query_row("SELECT kind=?2 AND cutoff=?3 AND version=?4 AND entry_count=?5 FROM revisions WHERE id=?1",params![id,serde_json::to_string(d.admission.as_ref())?,view.cutoff,VERSION,d.files.len() as i64],|row|row.get(0))?;
            ensure!(ok, "stored revision metadata differs");
            ensure!(
                Self::get_files(&tx, id)? == *d.files,
                "existing evidence differs"
            );
            set_bookmark(&tx, id, d, bookmark)?;
            ensure!(!cancel.load(Ordering::Relaxed), "admission cancelled");
            tx.commit()?;
            return Ok(Receipt {
                id,
                identity: view.identity.clone(),
                repeated: true,
            });
        }
        tx.execute("INSERT INTO revisions(identity,kind,cutoff,version,proof,entry_count) VALUES(?1,?2,?3,?4,?5,?6)",params![view.identity,serde_json::to_string(d.admission.as_ref())?,view.cutoff,VERSION,proof,d.files.len() as i64])?;
        let id = tx.last_insert_rowid();
        for (r, b) in d.files.iter() {
            let hash = digest(b);
            tx.execute(
                "INSERT OR IGNORE INTO evidence(hash,payload) VALUES(?1,?2)",
                params![hash, b],
            )?;
            ensure!(
                tx.query_row(
                    "SELECT payload=?2 FROM evidence WHERE hash=?1",
                    params![hash, b],
                    |r| r.get::<_, bool>(0)
                )?,
                "immutable object mismatch"
            );
            tx.execute(
                "INSERT INTO files VALUES(?1,?2,?3)",
                params![id, r.id(), hash],
            )?;
        }
        set_bookmark(&tx, id, d, bookmark)?;
        tx.execute("INSERT OR REPLACE INTO active VALUES(1,?1)", [id])?;
        ensure!(
            !cancel.load(Ordering::Relaxed),
            "admission cancelled before commit"
        );
        // These hooks exist only in an explicitly built QA harness.
        #[cfg(feature = "fault-db")]
        if std::env::var("TWIN_QA_CUT").as_deref() == Ok("staged") {
            tx.cache_flush()?;
            std::process::exit(81)
        }
        tx.commit()?;
        #[cfg(feature = "fault-db")]
        if std::env::var("TWIN_QA_CUT").as_deref() == Ok("committed") {
            std::process::exit(82)
        }
        Ok(Receipt {
            id,
            identity: view.identity.clone(),
            repeated: false,
        })
    }
    fn get_files(conn: &Connection, id: i64) -> Result<Sources> {
        let mut stmt=conn.prepare("SELECT role,files.hash,length(payload),payload FROM files LEFT JOIN evidence ON files.hash=evidence.hash WHERE revision=?1 ORDER BY role LIMIT 7")?;
        let mut results = stmt.query([id])?;
        let mut sources = Sources::new();
        let mut room = MAX_BYTES;
        while let Some(row) = results.next()? {
            let name: String = row.get(0)?;
            let hash: String = row.get(1)?;
            let Some(r) = Role::ALL.into_iter().find(|r| r.id() == name) else {
                anyhow::bail!("unknown role in receipt")
            };
            let len: usize = row.get(2).context("missing object")?;
            ensure!(len <= room, "object budget exceeded");
            room -= len;
            let payload: Vec<u8> = row.get(3)?;
            ensure!(
                digest(&payload) == hash && sources.insert(r, payload).is_none(),
                "corrupt or repeated source object"
            );
        }
        Ok(sources)
    }
    pub fn reopen(&self, revision: Option<i64>, cancel: &AtomicBool) -> Result<(i64, Draft)> {
        let id = match revision {
            Some(v) => v,
            None => self
                .connection
                .query_row("SELECT head FROM active WHERE singleton=1", [], |r| {
                    r.get(0)
                })
                .context("no active revision")?,
        };
        let (identity, kind, cutoff, version, proof, n): (
            String,
            String,
            u32,
            String,
            String,
            usize,
        ) = self
            .connection
            .query_row(
                "SELECT identity,kind,cutoff,version,proof,entry_count FROM revisions WHERE id=?1",
                [id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .context("missing revision")?;
        ensure!(version == VERSION, "reader version not supported");
        let files = Self::get_files(&self.connection, id)?;
        let admission: Admission = serde_json::from_str(&kind)?;
        ensure!(
            files.len() == n && admission.identity(&files, self.scope, cutoff)? == identity,
            "catalog identity mismatch"
        );
        let d = Draft::restore(files, admission, self.scope, cutoff, cancel)?;
        ensure!(
            digest(&serde_json::to_vec(d.view.as_ref())?) == proof,
            "recomputed receipt differs"
        );
        Ok((id, d))
    }
}
