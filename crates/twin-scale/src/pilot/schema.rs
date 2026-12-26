//! Open one controller-owned directory. No user-selected file names.
use std::{
    fs,
    io::ErrorKind,
    path::{Component, Path},
    time::Duration,
};

use anyhow::{Result, ensure};
use rusqlite::{Connection, OpenFlags};

const APP_ID: i64 = 0x5450_3031; // TP01
const FILE: &str = "pilot.sqlite3";

pub(super) enum Access {
    Create,
    Write,
    Read,
}

fn regular(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return false; // Windows reparse point
        }
    }
    !metadata.is_symlink()
}

fn check_directory(dir: &Path, create: bool) -> Result<()> {
    ensure!(
        dir.is_absolute() && !dir.components().any(|c| c == Component::ParentDir),
        "expected a private absolute pilot directory"
    );
    #[cfg(windows)]
    {
        use std::path::Prefix;
        ensure!(
            matches!(dir.components().next(), Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(b'C' | b'c') | Prefix::VerbatimDisk(b'C' | b'c'))),
            "pilot requires the local C drive"
        );
    }
    let metadata = fs::symlink_metadata(dir)?;
    ensure!(
        metadata.is_dir() && regular(&metadata),
        "invalid pilot directory"
    );
    for suffix in ["", "-wal", "-shm", "-journal"] {
        match fs::symlink_metadata(dir.join(format!("{FILE}{suffix}"))) {
            Ok(m) => {
                ensure!(!create, "pilot already exists or has orphan sidecars");
                ensure!(
                    regular(&m) && m.is_file(),
                    "invalid pilot database or sidecar"
                );
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {
                ensure!(create || !suffix.is_empty(), "pilot database absent");
            }
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub(super) fn open(dir: &Path, access: Access) -> Result<Connection> {
    let create = matches!(access, Access::Create);
    let read = matches!(access, Access::Read);
    check_directory(dir, create)?;
    let path = dir.join(FILE);
    if create {
        // Reserve this exact file without truncation or a check-then-create race.
        drop(
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?,
        );
    }
    let flags = if read {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    let db = Connection::open_with_flags(path, flags)?;
    db.busy_timeout(Duration::from_secs(2))?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF;
         PRAGMA foreign_keys=ON;
         PRAGMA temp_store=MEMORY;
         PRAGMA cache_size=-8192;
         PRAGMA synchronous=FULL;",
    )?;
    if create {
        db.pragma_update(None, "application_id", APP_ID)?;
        db.pragma_update(None, "user_version", 1)?;
    }
    ensure!(
        db.pragma_query_value(None, "application_id", |r| r.get::<_, i64>(0))? == APP_ID
            && db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == 1,
        "wrong pilot application or schema version"
    );
    let mode: String = db.query_row(
        if create {
            "PRAGMA journal_mode=WAL"
        } else {
            "PRAGMA journal_mode"
        },
        [],
        |r| r.get(0),
    )?;
    ensure!(
        mode.eq_ignore_ascii_case("wal")
            && db.pragma_query_value(None, "synchronous", |r| r.get::<_, i64>(0))? == 2,
        "pilot needs WAL with synchronous FULL"
    );
    if read {
        db.pragma_update(None, "query_only", true)?;
    } else {
        db.pragma_update(None, "wal_autocheckpoint", 1024)?;
        db.pragma_update(None, "journal_size_limit", 16_777_216)?;
    }
    Ok(db)
}

pub(super) const SCHEMA: &str = "
CREATE TABLE control(
 singleton INTEGER PRIMARY KEY CHECK(singleton=1),
 scheduled INTEGER NOT NULL, batch_limit INTEGER NOT NULL, active INTEGER NOT NULL,
 epoch INTEGER NOT NULL, phase TEXT NOT NULL,
 checkpoint BLOB NOT NULL CHECK(length(checkpoint)=32),
 accepted INTEGER NOT NULL, claimed_rows INTEGER NOT NULL, claimed_bytes INTEGER NOT NULL,
 root BLOB CHECK(root IS NULL OR length(root)=32)
);
CREATE TABLE history(
 day INTEGER PRIMARY KEY, receipts INTEGER NOT NULL, digest BLOB NOT NULL CHECK(length(digest)=32)
);
CREATE TABLE batch(
 batch_id INTEGER PRIMARY KEY, first_id INTEGER NOT NULL UNIQUE,
 n INTEGER NOT NULL CHECK(n BETWEEN 1 AND 8), epoch INTEGER NOT NULL,
 commit_id INTEGER NOT NULL, digest BLOB NOT NULL CHECK(length(digest)=32)
);
CREATE TABLE receipt(
 id INTEGER PRIMARY KEY CHECK(id BETWEEN 0 AND 499999),
 device INTEGER NOT NULL, slot INTEGER NOT NULL CHECK(slot BETWEEN 0 AND 49),
 rows INTEGER NOT NULL, raw_bytes INTEGER NOT NULL,
 hash BLOB NOT NULL CHECK(length(hash)=32),
 batch_id INTEGER NOT NULL REFERENCES batch(batch_id), epoch INTEGER NOT NULL,
 CHECK(id=device*50+slot)
);
CREATE TABLE cover(
 position INTEGER PRIMARY KEY, digest BLOB NOT NULL CHECK(length(digest)=32)
);
CREATE TABLE stage(id INTEGER PRIMARY KEY, hash BLOB NOT NULL CHECK(length(hash)=32));
CREATE TABLE lost_ack(
 id INTEGER PRIMARY KEY REFERENCES receipt(id), hash BLOB NOT NULL CHECK(length(hash)=32),
 resolved_epoch INTEGER CHECK(resolved_epoch IS NULL OR resolved_epoch=2)
);
CREATE TABLE probe(id INTEGER PRIMARY KEY);
CREATE TRIGGER receipt_no_update BEFORE UPDATE ON receipt
 BEGIN SELECT RAISE(ABORT,'immutable receipt'); END;
CREATE TRIGGER receipt_no_delete BEFORE DELETE ON receipt
 BEGIN SELECT RAISE(ABORT,'immutable receipt'); END;
CREATE TRIGGER batch_no_update BEFORE UPDATE ON batch
 BEGIN SELECT RAISE(ABORT,'immutable batch'); END;
CREATE TRIGGER batch_no_delete BEFORE DELETE ON batch
 BEGIN SELECT RAISE(ABORT,'immutable batch'); END;
CREATE TRIGGER cover_no_update BEFORE UPDATE ON cover
 BEGIN SELECT RAISE(ABORT,'immutable coverage'); END;
CREATE TRIGGER cover_no_delete BEFORE DELETE ON cover
 BEGIN SELECT RAISE(ABORT,'immutable coverage'); END;
CREATE TRIGGER history_no_update BEFORE UPDATE ON history
 BEGIN SELECT RAISE(ABORT,'immutable history'); END;
CREATE TRIGGER history_no_delete BEFORE DELETE ON history
 BEGIN SELECT RAISE(ABORT,'immutable history'); END;
";
