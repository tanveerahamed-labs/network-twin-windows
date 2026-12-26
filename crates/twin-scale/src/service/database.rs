//! Append-only decision journal. The observer lives in a different SQLite
//! database; rollback of the catalog alone cannot erase a witnessed prefix.
use super::*;
use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
use std::{fs::File, path::Path, time::Duration};
pub const CATALOG: &str = "catalog.sqlite3";
pub const OBSERVER: &str = "observer.sqlite3";
const LIMIT: usize = 16 * 1024;
// 512 work events and space for recovery fences even at work capacity.
pub(super) const MAX_EVENTS: usize = 640;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Item {
    pub hash: String,
    pub body: Option<Vec<u8>>,
}

pub struct Log(Connection);
impl Log {
    pub fn open(room: &Shelf, name: &str, chain: &str, new: bool, write: bool) -> Result<Self> {
        if name == CATALOG && new {
            return Self::new_catalog(room, chain, || Ok(()));
        }
        let id = if name == CATALOG {
            0x5355_4301i64
        } else {
            0x5355_5701
        };
        let path = room.dir.join(name);
        if new {
            ensure!(!room.exists(name)?, "store already exists");
            for ext in ["-wal", "-shm", "-journal"] {
                ensure!(!room.exists(&format!("{name}{ext}"))?, "unpaired sidecar")
            }
            File::create_new(&path)?.sync_all()?;
        }
        ensure!(room.exists(name)?, "required store missing");
        Self::connect(&path, id, chain, new, write)
    }

    /// An interrupted header build must never occupy the catalog name.
    /// Isolate it outside the room inventory and install a closed, verified
    /// database only while holding the exclusive room guard.
    pub fn new_catalog(
        room: &Shelf,
        chain: &str,
        staged: impl FnOnce() -> Result<()>,
    ) -> Result<Self> {
        let absent = || -> Result<()> {
            for ext in ["", "-wal", "-shm", "-journal"] {
                ensure!(
                    !room.exists(&format!("{CATALOG}{ext}"))?,
                    "catalog or sidecar already exists"
                );
            }
            Ok(())
        };
        absent()?;
        ensure!(
            chain.len() == 64 && chain.bytes().all(|c| c.is_ascii_hexdigit()),
            "invalid catalog binding"
        );
        let parent = room.dir.parent().context("missing session area")?;
        let suffix = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let stem = format!(".building-{}-{suffix}-{}", std::process::id(), &chain[..16]);
        let temp = parent.join(&stem);
        File::create_new(&temp)?.sync_all()?;
        staged()?;
        {
            let bare = Self::connect(&temp, 0x5355_4301, chain, true, true)?;
            ensure!(
                bare.items()?.is_empty() && !bare.quarantined()? && bare.clock()? == 10,
                "catalog initialization incomplete"
            );
            let check: (i64, i64, i64) =
                bare.0
                    .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })?;
            ensure!(check == (0, 0, 0), "catalog header not persisted");
            bare.0.close().map_err(|(_, err)| err)?;
        }
        for ext in ["-wal", "-shm", "-journal"] {
            ensure!(
                !parent.join(format!("{stem}{ext}")).try_exists()?,
                "staged catalog open"
            );
        }
        ensure!(
            temp.is_file()
                && !temp.is_symlink()
                && temp.canonicalize()?.parent() == Some(parent.canonicalize()?.as_path()),
            "staged catalog changed"
        );
        File::options()
            .read(true)
            .write(true)
            .open(&temp)?
            .sync_all()?;
        absent()?;
        fs::rename(&temp, room.dir.join(CATALOG))?;
        Self::open(room, CATALOG, chain, false, true)
    }

    fn connect(path: &Path, id: i64, chain: &str, new: bool, write: bool) -> Result<Self> {
        let flags = if write {
            OpenFlags::SQLITE_OPEN_READ_WRITE
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        };
        let mut db = Connection::open_with_flags(path, flags)?;
        db.busy_timeout(Duration::from_millis(1200))?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-1024; PRAGMA synchronous=FULL;")?;
        if new {
            let mode: String =
                db.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
            ensure!(mode.eq_ignore_ascii_case("wal"), "WAL required");
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.pragma_update(None, "application_id", id)?;
            tx.pragma_update(None, "user_version", 1)?;
            tx.execute_batch("CREATE TABLE origin(id INTEGER PRIMARY KEY CHECK (id=1), binding TEXT NOT NULL, recovering INTEGER NOT NULL CHECK(recovering IN (0,1)), tick INTEGER NOT NULL CHECK(tick BETWEEN 10 AND 29));
       CREATE TABLE events(seq INTEGER PRIMARY KEY CHECK(seq BETWEEN 1 AND 640),
       digest TEXT UNIQUE NOT NULL CHECK(length(digest)=64), body BLOB CHECK(body IS NULL OR length(body) BETWEEN 1 AND 16384));")?;
            tx.execute("INSERT INTO origin VALUES (1,?1,0,10)", [chain])?;
            tx.commit()?;
        }
        let app: i64 = db.pragma_query_value(None, "application_id", |r| r.get(0))?;
        let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        let mode: String = db.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
        let sync: i64 = db.pragma_query_value(None, "synchronous", |r| r.get(0))?;
        ensure!(
            app == id && version == 1 && mode.eq_ignore_ascii_case("wal") && sync == 2,
            "wrong storage profile"
        );
        let ok: i64 = db.query_row(
            "SELECT count(*) FROM origin WHERE id=1 AND binding=?1",
            [chain],
            |r| r.get(0),
        )?;
        ensure!(ok == 1, "wrong room binding");
        Ok(Self(db))
    }
    pub fn observe_time(&self, earliest: u32, latest: u32) -> Result<()> {
        // A successful disclosure may advance time without consuming a
        // decision slot. This monotone floor survives catalog replacement.
        ensure!(
            earliest <= latest
                && (10..30).contains(&latest)
                && self.0.execute(
                    "UPDATE origin SET tick=?1 WHERE id=1 AND tick<=?2 AND recovering=0",
                    params![latest, earliest]
                )? == 1,
            "time continuity unavailable"
        );
        Ok(())
    }
    pub fn restore_clock(&self, floor: u32) -> Result<()> {
        ensure!(
            (10..30).contains(&floor)
                && self
                    .0
                    .execute("UPDATE origin SET tick=?1 WHERE id=1 AND tick<=?1", [floor])?
                    == 1
                && self.clock()? == floor,
            "time reconciliation unavailable"
        );
        Ok(())
    }
    pub fn clock(&self) -> Result<u32> {
        let tick: u32 = self
            .0
            .query_row("SELECT tick FROM origin WHERE id=1", [], |r| r.get(0))?;
        ensure!((10..30).contains(&tick), "time floor unavailable");
        Ok(tick)
    }
    pub fn quarantined(&self) -> Result<bool> {
        Ok(self
            .0
            .query_row("SELECT recovering FROM origin WHERE id=1", [], |r| {
                r.get::<_, i64>(0)
            })?
            != 0)
    }
    pub fn quarantine(&self, blocked: bool) -> Result<()> {
        ensure!(
            self.0
                .execute("UPDATE origin SET recovering=?1 WHERE id=1", [blocked])?
                == 1,
            "missing recovery marker"
        );
        Ok(())
    }
    pub fn items(&self) -> Result<Vec<Item>> {
        let mut stmt=self.0.prepare("SELECT seq, length(digest),length(body),digest,body FROM events ORDER BY seq LIMIT 641")?;
        let mut rows = stmt.query([])?;
        let mut records = Vec::new();
        while let Some(r) = rows.next()? {
            ensure!(
                records.len() < MAX_EVENTS && r.get::<_, u64>(0)? == 1 + records.len() as u64,
                "broken sequence"
            );
            ensure!(
                r.get::<_, usize>(1)? == 64
                    && r.get::<_, Option<usize>>(2)?
                        .is_none_or(|size| (1..=LIMIT).contains(&size)),
                "invalid record length"
            );
            records.push(Item {
                hash: r.get(3)?,
                body: r.get(4)?,
            });
        }
        Ok(records)
    }
    pub fn write(&mut self, count: usize, previous: &str, items: &[Item]) -> Result<()> {
        ensure!(
            !items.is_empty() && count + items.len() <= MAX_EVENTS,
            "room history limit reached"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n: usize = tx.query_row("SELECT count(*) FROM events", [], |r| r.get(0))?;
        ensure!(n == count, "room changed");
        if n > 0 {
            let last: String = tx.query_row(
                "SELECT digest FROM events WHERE seq=?1 AND body IS NOT NULL",
                [n],
                |r| r.get(0),
            )?;
            ensure!(last == previous, "room changed");
        }
        for (i, item) in items.iter().enumerate() {
            tx.execute(
                "INSERT INTO events(seq,digest,body) VALUES(?1,?2,?3)",
                params![count + i + 1, item.hash, item.body],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
    /// Bind isolation to the new fence in the same observer commit. No
    /// retry may confuse the preceding completed restore with this one.
    pub fn reserve_recovery(
        &mut self,
        count: usize,
        previous: &str,
        recovered: Option<&Item>,
        fence: &Item,
    ) -> Result<()> {
        ensure!(
            count < MAX_EVENTS && fence.body.is_some(),
            "recovery fence limit"
        );
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let n: usize = tx.query_row("SELECT count(*) FROM events", [], |r| r.get(0))?;
        ensure!(n == count, "room changed before recovery");
        if let Some(item) = recovered {
            ensure!(
                item.body.is_some() && item.hash == previous && count > 0,
                "unexpected predecessor"
            );
            ensure!(
                tx.execute(
                    "UPDATE events SET body=?1 WHERE seq=?2 AND digest=?3 AND body IS NULL",
                    params![item.body, count, item.hash]
                )? == 1,
                "missing predecessor reservation"
            );
        }
        if count > 0 {
            let head: String = tx.query_row(
                "SELECT digest FROM events WHERE seq=?1 AND body IS NOT NULL",
                [count],
                |r| r.get(0),
            )?;
            ensure!(head == previous, "recovery history changed");
        }
        ensure!(
            tx.execute("UPDATE origin SET recovering=1 WHERE id=1", [])? == 1,
            "recovery origin missing"
        );
        ensure!(
            tx.execute(
                "INSERT INTO events(seq,digest,body) VALUES(?1,?2,NULL)",
                params![count + 1, fence.hash]
            )? == 1,
            "recovery reservation failed"
        );
        tx.commit()?;
        Ok(())
    }
    pub fn witness(&mut self, number: usize, item: &Item) -> Result<()> {
        ensure!(item.body.is_some(), "no receipt to witness");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE events SET body=?1 WHERE seq=?2 AND digest=?3 AND body IS NULL",
            params![item.body, number, item.hash],
        )?;
        ensure!(changed == 1, "unknown reservation");
        tx.commit()?;
        Ok(())
    }
    pub fn last(&self, count: usize) -> Result<Item> {
        Ok(self.0.query_row(
            "SELECT digest,body FROM events WHERE seq=?1",
            [count],
            |r| {
                Ok(Item {
                    hash: r.get(0)?,
                    body: r.get(1)?,
                })
            },
        )?)
    }
}
