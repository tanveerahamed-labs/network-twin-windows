//! The installed lab accepts a short session ID, never a caller-selected DB
//! path. Pure snapshots can share a read lease. All mutations stay exclusive.
use anyhow::{Result, ensure};
use std::{
    fs::{self, File, OpenOptions},
    io::ErrorKind,
    path::{Path, PathBuf},
};

pub(crate) enum Area {
    Session,
    Pilot,
}
pub(crate) fn valid_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn validate(p: &Path, folder: bool) -> Result<()> {
    let m = p.symlink_metadata()?;
    ensure!(
        !m.is_symlink() && (if folder { m.is_dir() } else { m.is_file() }),
        "unexpected study storage member"
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        ensure!(
            m.file_attributes() & 0x441400 == 0,
            "exercise storage must be local and regular"
        );
        if !folder {
            let f = OpenOptions::new()
                .read(true)
                .custom_flags(0x00200000)
                .open(p)?;
            ensure!(
                winapi_util::file::information(&f)?.number_of_links() == 1,
                "storage alias"
            );
        }
    }
    #[cfg(unix)]
    if !folder {
        use std::os::unix::fs::MetadataExt;
        ensure!(m.nlink() == 1, "storage alias");
    }
    Ok(())
}

pub(crate) struct Shelf {
    pub dir: PathBuf,
    _guard: File,
}
impl Shelf {
    pub fn get(name: &str, area: Area, fresh: bool) -> Result<Self> {
        Self::acquire(name, area, fresh, false)
    }
    pub fn reader(name: &str) -> Result<Self> {
        Self::acquire(name, Area::Session, false, true)
    }
    fn acquire(name: &str, area: Area, fresh: bool, shared: bool) -> Result<Self> {
        ensure!(
            valid_name(name),
            "choose an identifier of 1 to 32 lowercase ASCII letters, digits or hyphens, starting with a letter or digit"
        );
        #[cfg(all(windows, not(test)))]
        let path = PathBuf::from(r"C:\NetworkTwin\Private\S5");
        #[cfg(any(test, not(windows)))]
        let path = {
            let tmp = std::env::temp_dir();
            #[cfg(windows)]
            ensure!(tmp.starts_with(r"C:\"), "test files require C");
            let p = tmp.join(format!("ntwin-scale-{}", std::process::id()));
            fs::create_dir_all(p.join("sessions"))?;
            fs::create_dir_all(p.join("pilots"))?;
            p
        };
        Self::inside(&path, name, area, fresh, shared)
    }
    fn inside(root: &Path, name: &str, area: Area, fresh: bool, shared: bool) -> Result<Self> {
        ensure!(root.is_absolute() && valid_name(name), "invalid local name");
        #[cfg(windows)]
        {
            use std::path::{Component, Prefix};
            ensure!(
                matches!(root.components().next(),Some(Component::Prefix(a)) if matches!(a.kind(),Prefix::Disk(b'C'|b'c'))),
                "use the local C drive"
            );
        }
        let (group, slot, allowed) = match area {
            Area::Session => (
                "sessions",
                "room",
                vec!["identity.json", "catalog.sqlite3", "observer.sqlite3"],
            ),
            Area::Pilot => ("pilots", "trial", vec!["pilot.sqlite3"]),
        };
        let base = root.join(group);
        for p in base.ancestors().filter(|p| p.file_name().is_some()) {
            validate(p, true)?;
        }
        let dir = base.join(format!("{slot}-{name}"));
        if fresh {
            fs::create_dir(&dir)?;
        }
        validate(&dir, true)?;
        let file = dir.join("room.lock");
        if !fresh {
            validate(&file, false)?;
        }
        let mut options = OpenOptions::new();
        options.read(true).write(!shared).create_new(fresh);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 1;
            options
                .share_mode(if shared { FILE_SHARE_READ } else { 0 })
                .custom_flags(0x00200000);
        }
        let guard = options.open(file)?;
        #[cfg(not(windows))]
        if shared {
            guard.try_lock_shared()?;
        } else {
            guard.try_lock()?;
        }
        ensure!(guard.metadata()?.len() == 0, "invalid room guard");
        #[cfg(windows)]
        ensure!(
            winapi_util::file::information(&guard)?.number_of_links() == 1,
            "invalid room guard"
        );
        // No unrecognized files, linked databases or unrelated sidecars.
        let mut count = 0;
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            count += 1;
            let leaf = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("unknown member"))?;
            if leaf == "room.lock" {
                continue;
            }
            ensure!(
                !fresh
                    && allowed.iter().any(|n| *n == leaf
                        || n.ends_with(".sqlite3")
                            && leaf
                                .strip_prefix(n)
                                .is_some_and(|s| matches!(s, "-wal" | "-shm" | "-journal"))),
                "unexpected room member"
            );
            validate(&entry.path(), false)?;
            let cap = match area {
                Area::Session => 64u64 << 20,
                Area::Pilot => 650u64 << 20,
            };
            ensure!(entry.metadata()?.len() <= cap, "storage budget exceeded");
        }
        ensure!((1..=12).contains(&count), "room inventory invalid");
        Ok(Self { dir, _guard: guard })
    }
    pub fn exists(&self, name: &str) -> Result<bool> {
        let p = self.dir.join(name);
        match p.symlink_metadata() {
            Ok(_) => {
                validate(&p, false)?;
                Ok(true)
            }
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }
}
