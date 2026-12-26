//! Path handling stays outside the guest. Windows development paths stay on C:.
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Component, Path, PathBuf},
};
use twin_core::{MAX_BYTES, Role, Sources};

fn check_components(path: &Path) -> Result<PathBuf> {
    #[cfg(windows)]
    {
        use std::path::Prefix;
        let raw = path.to_str().context("non-text path")?;
        ensure!(
            !raw.starts_with(['\\', '/']) && !raw.contains('\0'),
            "device and network names are unavailable"
        );
        if raw.contains(':') {
            ensure!(
                raw.as_bytes().get(1) == Some(&b':')
                    && !raw[2..].contains(':')
                    && path.is_absolute(),
                "invalid local path"
            );
        }
        let abs = if path.is_absolute() {
            path.to_owned()
        } else {
            std::env::current_dir()?.join(path)
        };
        ensure!(
            matches!(abs.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(b'C'|b'c'))),
            "only local C: paths are enabled"
        );
        for part in abs.components() {
            if let Component::Normal(name) = part {
                let text = name.to_str().context("non-text name")?;
                let stem = text
                    .split('.')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_ascii_uppercase();
                ensure!(
                    !text.ends_with([' ', '.'])
                        && !text.contains(':')
                        && !matches!(
                            stem.as_str(),
                            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                        )
                        && !(stem.len() == 4
                            && (stem.starts_with("LPT") || stem.starts_with("COM"))
                            && stem.as_bytes()[3].is_ascii_digit()),
                    "reserved Windows name"
                );
            }
            ensure!(
                part != Component::ParentDir,
                "parent traversal is unavailable"
            );
        }
        Ok(abs)
    }
    #[cfg(not(windows))]
    {
        ensure!(
            !path.components().any(|c| c == Component::ParentDir),
            "parent traversal is unavailable"
        );
        Ok(if path.is_absolute() {
            path.to_owned()
        } else {
            std::env::current_dir()?.join(path)
        })
    }
}
#[derive(Debug)]
pub(crate) struct Dir {
    pub path: PathBuf,
    // Keep directory handles open without delete sharing across the operation.
    _locks: Vec<File>,
}
impl Dir {
    pub fn open(path: &Path) -> Result<Self> {
        let path = check_components(path)?;
        ensure!(path.file_name().is_some(), "select a dedicated directory");
        let mut current = PathBuf::new();
        let mut locks = vec![];
        for part in path.components() {
            current.push(part);
            if !matches!(part, Component::Normal(_)) {
                continue;
            }
            let meta = current
                .symlink_metadata()
                .context("cannot read selection metadata")?;
            ensure!(
                meta.is_dir() && !meta.is_symlink(),
                "directory aliases are unavailable"
            );
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                let file = OpenOptions::new()
                    .read(true)
                    .access_mode(0x80)
                    .share_mode(3)
                    .custom_flags(0x02200000)
                    .open(&current)?;
                let attrs = winapi_util::file::information(&file)?.file_attributes();
                ensure!(attrs & 0x00441400 == 0, "reparse or remote folder refused");
                locks.push(file);
            }
            #[cfg(not(windows))]
            locks.push(File::open(&current)?);
        }
        Ok(Dir {
            path,
            _locks: locks,
        })
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn handle(&self) -> &File {
        // open rejects roots and retains one file per normal component.
        self._locks.last().expect("checked directory")
    }
    pub fn names(&self, max: usize) -> Result<Vec<String>> {
        let mut names = vec![];
        for e in self.path.read_dir()? {
            ensure!(
                names.len() < max,
                "directory contains unexpected extra entries"
            );
            let e = e?;
            let name = e
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("non-text name"))?;
            ensure!(
                name.is_ascii() && !name.contains(['/', '\\', ':']),
                "unexpected name"
            );
            names.push(name)
        }
        names.sort();
        Ok(names)
    }
    pub fn open_file(&self, name: &str) -> Result<File> {
        self.file_handle(name, false)
    }
    /// SQLite holds its own database locks. This transient header check must
    /// coexist with a reader that has the database open read/write for WAL.
    pub(crate) fn database_header(&self, name: &str) -> Result<File> {
        self.file_handle(name, true)
    }
    fn file_handle(&self, name: &str, database: bool) -> Result<File> {
        let file = self.local_file(name, database)?;
        #[cfg(windows)]
        super::ntfs::single_stream(&self.path.join(name))?;
        Ok(file)
    }

    /// Output protection only. A downloaded document can have a Zone.Identifier
    /// stream. Check just the primary stream for a known header. No bytes or
    /// handles escape, and every evidence open still requires a single stream.
    pub(crate) fn has_storage_marker(&self, name: &str, prefix: &[u8]) -> Result<bool> {
        ensure!((1..=128).contains(&prefix.len()), "invalid marker length");
        let mut bytes = Vec::with_capacity(prefix.len());
        self.local_file(name, false)?
            .take(prefix.len() as u64)
            .read_to_end(&mut bytes)?;
        Ok(bytes == prefix)
    }

    // Shared local identity checks. Only file_handle may expose a file.
    fn local_file(&self, name: &str, database: bool) -> Result<File> {
        #[cfg(not(windows))]
        let _ = database;
        ensure!(
            !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':']),
            "invalid leaf"
        );
        let path = self.path.join(name);
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_file() && !meta.is_symlink(),
            "only regular files are allowed"
        );
        let mut opt = OpenOptions::new();
        opt.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
            ensure!(
                meta.file_attributes() & 0x441400 == 0,
                "refuse virtual or offline files"
            );
            opt.share_mode(if database { 3 } else { 1 })
                .custom_flags(0x00200000);
        }
        let f = opt.open(&path).context("cannot open a stable input")?;
        ensure!(f.metadata()?.is_file(), "unexpected input type");
        #[cfg(windows)]
        {
            let stat = winapi_util::file::information(&f)?;
            ensure!(
                stat.file_attributes() & 0x441400 == 0 && stat.number_of_links() == 1,
                "aliases and remote files are not permitted"
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let m = f.metadata()?;
            ensure!(
                m.nlink() == 1 && m.ino() == meta.ino() && m.dev() == meta.dev(),
                "file identity changed or aliased"
            );
        }
        Ok(f)
    }
}
pub(crate) fn safe_file_location(path: &Path) -> Result<(Dir, String)> {
    let p = check_components(path)?;
    let name = p
        .file_name()
        .and_then(|n| n.to_str())
        .context("expected a filename")?;
    let dir = Dir::open(p.parent().context("missing parent")?)?;
    Ok((dir, name.to_owned()))
}

pub(crate) fn regular(dir: &Dir, name: &str) -> Result<bool> {
    match dir.path.join(name).symlink_metadata() {
        Ok(meta) => Ok(meta.is_file()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// S5 rooms and pilot drills accept no unrelated entries. Check the pinned
/// parent before creating a file, directory, draft or SQLite sidecar. Only
/// probe metadata, since a live writer can hold room.lock exclusively.
pub(crate) fn outside_scale(dir: &Dir) -> Result<()> {
    if !regular(dir, "room.lock")? {
        return Ok(());
    }
    // Keep lock-only slots protected during recovery. A copied store may
    // have a different directory name but still contain a known member.
    let canonical = dir.path.canonicalize()?;
    let slot = canonical
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| {
            let name = s.to_ascii_lowercase();
            name.starts_with("room-") || name.starts_with("trial-")
        });
    ensure!(
        !slot
            && !regular(dir, "identity.json")?
            && !regular(dir, "pilot.sqlite3")?
            && !regular(dir, "catalog.sqlite3")?
            && !regular(dir, "observer.sqlite3")?,
        "choose a destination outside a stored S5 exercise"
    );
    Ok(())
}

/// Keep the checked parent pinned for the entire write. Readers continue
/// to use safe_file_location without any output-only inventory checks.
pub(crate) fn output_location(path: &Path) -> Result<(Dir, String)> {
    let (parent, leaf) = safe_file_location(path)?;
    outside_scale(&parent)?;
    Ok((parent, leaf))
}

/// Canonicalize the validated parent of a proposed fresh output. The leaf
/// does not exist yet. Relative and absolute spellings must use one slot.
pub fn planned_output_key(path: &Path) -> Result<String> {
    let (dir, name) = safe_file_location(path)?;
    let full = dir.path.canonicalize()?.join(name);
    let key = full.to_str().context("output path is not text")?;
    #[cfg(windows)]
    {
        Ok(key.to_lowercase())
    }
    #[cfg(not(windows))]
    {
        Ok(key.to_owned())
    }
}
pub(crate) fn read_pinned(file: &File, limit: usize) -> Result<Vec<u8>> {
    let before = file.metadata()?;
    ensure!(before.len() <= limit as u64, "input exceeds byte limit");
    let mut bytes = Vec::with_capacity(before.len() as usize);
    file.take(before.len() + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    ensure!(
        bytes.len() as u64 == before.len()
            && after.len() == before.len()
            && before.modified()? == after.modified()?,
        "source changed while staging"
    );
    Ok(bytes)
}
pub fn stage(path: &Path) -> Result<Sources> {
    stage_scope(path, twin_core::Audience::Full)
}
pub fn stage_scope(path: &Path, scope: twin_core::Audience) -> Result<Sources> {
    let set = Dir::open(path)?;
    if scope == twin_core::Audience::Limited {
        // The limited reader never enumerates or opens the inactive roles.
        let mut files = Sources::new();
        let mut handles = Vec::new();
        let mut room = MAX_BYTES;
        for role in Role::LIMITED {
            let f = set
                .open_file(&role.filename())
                .map_err(|_| anyhow::anyhow!("restricted operation unavailable"))?;
            let bytes = read_pinned(&f, room)
                .map_err(|_| anyhow::anyhow!("restricted operation unavailable"))?;
            room -= bytes.len();
            files.insert(role, bytes);
            handles.push(f);
        }
        ensure!(
            files == twin_core::exercise::example(10)?,
            "restricted operation unavailable"
        );
        return Ok(files);
    }
    let names = set.names(6)?;
    ensure!(!names.is_empty(), "empty folder");
    let mut files = Sources::new();
    let mut open = vec![];
    let mut remaining = MAX_BYTES;
    for name in &names {
        let Some(role) = Role::from_name(name) else {
            bail!("unsupported file. Select only the six lowercase Orders CSV names")
        };
        let f = set.open_file(name)?;
        let bytes = read_pinned(&f, remaining)?;
        remaining -= bytes.len();
        ensure!(files.insert(role, bytes).is_none(), "duplicate role");
        open.push(f);
    }
    ensure!(set.names(6)? == names, "selection changed while staging");
    Ok(files)
}
/// Reject both an exact input and a nested output. Parent locks reject links;
/// canonical parent names also cover Windows short directory aliases.
pub fn disjoint(source: &Path, output: &Path) -> Result<()> {
    let src = Dir::open(source)?;
    let (dest, leaf) = safe_file_location(output)?;
    let a = src.path.canonicalize()?;
    let b = dest.path.canonicalize()?.join(leaf);
    ensure!(!b.starts_with(&a), "output would modify the selected input");
    #[cfg(windows)]
    {
        let sep = std::path::MAIN_SEPARATOR;
        let left = a.to_string_lossy().to_lowercase();
        let right = b.to_string_lossy().to_lowercase();
        ensure!(
            left != right && !right.starts_with(&format!("{left}{sep}")),
            "output would modify the selected input"
        );
    }
    Ok(())
}
pub(crate) fn check_sidecar(p: &Path) -> Result<()> {
    match fs::symlink_metadata(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
        Ok(_) => {
            let (dir, name) = safe_file_location(p)?;
            let m = p.symlink_metadata()?;
            ensure!(
                m.is_file() && !m.is_symlink(),
                "catalog must be a regular file"
            );
            #[cfg(windows)]
            {
                use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
                ensure!(
                    m.file_attributes() & 0x441400 == 0,
                    "catalog aliases refused"
                );
                let handle = OpenOptions::new()
                    .access_mode(0x80)
                    .share_mode(7)
                    .custom_flags(0x00200000)
                    .open(dir.path.join(name))?;
                ensure!(
                    winapi_util::file::information(&handle)?.number_of_links() == 1,
                    "catalog hardlink refused"
                );
                super::ntfs::single_stream(p)?;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let _ = (dir, name);
                ensure!(m.nlink() == 1, "catalog hardlink refused");
            }
        }
    }
    Ok(())
}

/// Read only the two Q2 role names, without iterating unrelated directory entries.
pub fn stage_conversation(path: &Path) -> Result<Sources> {
    let set = Dir::open(path)?;
    let mut files = Sources::new();
    let mut handles = Vec::new();
    let mut room = MAX_BYTES;
    for r in twin_core::reason::EVENT_ROLES {
        let name = r.filename();
        match set.path.join(&name).symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }
        let handle = set.open_file(&name)?;
        let bytes = read_pinned(&handle, room)?;
        room -= bytes.len();
        files.insert(r, bytes);
        handles.push(handle);
    }
    ensure!(!files.is_empty(), "expected i1.csv or o1.csv");
    for r in twin_core::reason::EVENT_ROLES {
        ensure!(
            set.path.join(r.filename()).try_exists()? == files.contains_key(&r),
            "selection changed while staging"
        );
    }
    Ok(files)
}

/// A pre-existing Linux workspace. Check parents from the filesystem root
/// down so no directory writable by another account controls the next lookup.
#[cfg(target_os = "linux")]
pub fn private_directory(path: &Path) -> Result<PathBuf> {
    Ok(private_handle(path)?.path)
}

#[cfg(target_os = "linux")]
pub(crate) fn private_handle(path: &Path) -> Result<Dir> {
    use std::os::unix::fs::MetadataExt;
    let text = path.to_str().context("private path must be UTF-8")?;
    ensure!(
        path.is_absolute()
            && !text.contains(['\\', ':'])
            && !text.chars().any(char::is_control)
            && text[1..].split('/').all(|s| !matches!(s, "" | "." | "..")),
        "expected an absolute, non-root private path without aliases"
    );
    let owner = rustix::process::geteuid().as_raw();
    let mut current = PathBuf::from("/");
    ensure!(
        current.metadata()?.mode() & 0o022 == 0,
        "unsafe filesystem root"
    );
    for part in path.components().skip(1) {
        current.push(part);
        let m = current
            .symlink_metadata()
            .context("private directory missing or inaccessible")?;
        ensure!(
            m.is_dir(),
            "private path must contain only real directories"
        );
        if current == path {
            ensure!(
                m.uid() == owner && m.mode() & 0o7777 == 0o700,
                "private directory must be owned by the current user with mode 0700"
            );
        } else {
            ensure!(
                (m.uid() == 0 || m.uid() == owner) && m.mode() & 0o022 == 0,
                "unsafe private directory ancestor"
            );
        }
    }
    Dir::open(path)
}

/// Check the configured scratch base before creating any child.
pub fn private_temp() -> PathBuf {
    let path = std::env::temp_dir();
    #[cfg(target_os = "linux")]
    private_directory(&path).expect("set TMPDIR to a private scratch directory");
    path
}
