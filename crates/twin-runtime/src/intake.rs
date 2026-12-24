//! Private per-attempt records. Only independently pinned public example
//! bytes can enter the raw archive. An operator preview never archives
//! arbitrary input. A terminal receipt follows complete host reconciliation.
use crate::input::{self, Dir};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use twin_core::{reason::Mode, *};
static SERIAL: AtomicU64 = AtomicU64::new(1);
#[cfg(windows)]
const WORK: &str = r"C:\NetworkTwin\Private\S1\R2\attempts";
fn attempt_directory() -> Result<Dir> {
    #[cfg(windows)]
    {
        Dir::open(std::path::Path::new(WORK))
    }
    #[cfg(target_os = "linux")]
    {
        let path = std::env::var_os("TWIN_ATTEMPTS")
            .ok_or_else(|| anyhow::anyhow!("TWIN_ATTEMPTS is required"))?;
        input::private_handle(std::path::Path::new(&path))
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    anyhow::bail!("private attempts unsupported on this platform")
}

pub(crate) fn next(kind: &str) -> Result<PathBuf> {
    let dir = attempt_directory()?;
    let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let counter = SERIAL.fetch_add(1, Ordering::Relaxed);
    Ok(dir.path.join(format!(
        "{kind}-{time}-{}-{counter}.jsonl",
        std::process::id()
    )))
}
fn record(f: &mut File, data: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec(data)?;
    bytes.push(b'\n');
    f.write_all(&bytes)?;
    f.sync_all()?;
    Ok(())
}
#[cfg(target_os = "linux")]
fn publish(dir: &Dir, object: &str, data: &[u8]) -> Result<()> {
    use std::io::Seek;
    publish_new(dir, object, |file| {
        file.write_all(data)?;
        file.sync_all()?;
        file.rewind()?;
        verify_public(file, data)
    })
}

/// Prepare a private file under the checked directory handle. A concurrent
/// winner is never overwritten. The caller reopens and verifies its bytes.
#[cfg(target_os = "linux")]
fn publish_new(
    dir: &Dir,
    object: &str,
    prepare: impl FnOnce(&mut File) -> Result<()>,
) -> Result<()> {
    use rustix::fs::{AtFlags, Mode, OFlags, RenameFlags, openat, renameat_with, unlinkat};
    let parent = dir.handle();
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let id = SERIAL.fetch_add(1, Ordering::Relaxed);
    let part = format!(".intake-{}-{nonce}-{id}.part", std::process::id());
    let flags = OFlags::CREATE | OFlags::EXCL | OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let mut file = File::from(openat(
        parent,
        part.as_str(),
        flags,
        Mode::RUSR | Mode::WUSR,
    )?);
    let result = prepare(&mut file).and_then(|()| {
        match renameat_with(
            parent,
            part.as_str(),
            parent,
            object,
            RenameFlags::NOREPLACE,
        ) {
            Ok(()) => Ok(true),
            Err(rustix::io::Errno::EXIST) => Ok(false),
            Err(e) => Err(e.into()),
        }
    });
    if !matches!(result, Ok(true)) {
        unlinkat(parent, part.as_str(), AtFlags::empty())?;
    }
    result?;
    parent.sync_all()?;
    Ok(())
}
#[cfg(target_os = "linux")]
fn verify_public(mut file: &File, data: &[u8]) -> Result<()> {
    use std::io::Read;
    let before = file.metadata()?;
    ensure!(before.len() == data.len() as u64, "public archive differs");
    let mut buffer = vec![0; 65536];
    for chunk in data.chunks(buffer.len()) {
        let bytes = &mut buffer[..chunk.len()];
        file.read_exact(bytes)?;
        ensure!(bytes == chunk, "public archive differs");
    }
    ensure!(file.read(&mut [0])? == 0, "public archive differs");
    let after = file.metadata()?;
    ensure!(
        before.len() == after.len() && before.modified()? == after.modified()?,
        "source changed while staging"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
fn public_file(dir: &Dir, object: &str, data: &[u8]) -> Result<File> {
    let handle = match dir.open_file(object) {
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound) =>
        {
            publish(dir, object, data)?;
            dir.open_file(object)?
        }
        other => other?,
    };
    verify_public(&handle, data)?;
    Ok(handle)
}

pub(crate) struct Intake {
    file: File,
    _dir: Dir,
}
impl Intake {
    pub(crate) fn begin(files: &Sources) -> Result<Self> {
        let path = next("intake")?;
        let (dir, name) = input::safe_file_location(&path)?;
        let mut roles = Vec::new();
        let mut staged = vec![];
        for (&role, data) in files {
            let hash = digest(data);
            let known = exercise::CARD[role as usize].0 == hash
                || (role == Role::O1 && hash == exercise::F25_O1);
            let archive = if known {
                let object = format!("{hash}.public");
                #[cfg(target_os = "linux")]
                let handle = public_file(&dir, &object, data)?;
                #[cfg(not(target_os = "linux"))]
                let handle = {
                    let location = dir.path.join(&object);
                    if !location.try_exists()? {
                        let mut out = OpenOptions::new()
                            .create_new(true)
                            .write(true)
                            .open(&location)?;
                        out.write_all(data)?;
                        out.sync_all()?;
                    }
                    let handle = dir.open_file(&object)?;
                    ensure!(
                        input::read_pinned(&handle, data.len())? == *data,
                        "public archive differs"
                    );
                    handle
                };
                staged.push(handle);
                Some(object)
            } else {
                None
            };
            roles.push(json!({"role":role.id(),"bytes":data.len(),"sha256":hash,"object":archive,"state":"incomplete"}));
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dir.path.join(name))?;
        record(
            &mut file,
            &json!({"kind":"intake","reader":crate::reader_digest(),"protocol":PROTOCOL,"roles":roles,"terminal":false}),
        )?;
        Ok(Self { file, _dir: dir })
    }
    pub(crate) fn finish(mut self, answer: &Inputs) -> Result<()> {
        let rows:Vec<_>=answer.iter().map(|(r,s)|json!({"role":r.id(),"counts":s.counts.list(),"unbound":s.unbound.is_some()})).collect();
        record(
            &mut self.file,
            &json!({"kind":"readback","terminal":true,"roles":rows}),
        )?;
        Ok(())
    }
}
/// Standalone Q2 does not reuse the full schedule, even for progress.
pub fn conversation(
    files: &Sources,
    mode: Mode,
    budget: u64,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<reason::Conversation> {
    let path = next("conversation")?;
    let (dir, name) = input::safe_file_location(&path)?;
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.path.join(name))?;
    let key = reason::input_identity(files, mode, Audience::Full, CUTOFF);
    let identity = digest(format!("local-q2\0{key}").as_bytes());
    record(
        &mut f,
        &json!({"question":"Q2","identity":identity,"roles":["i1","o1"],"cutoff":CUTOFF,"budget":budget,"prefix":0,"terminal":false}),
    )?;
    let parsed = crate::decode_review(files, mode, cancel)?;
    match reason::conversation(files, parsed, mode, budget, cancel) {
        Ok(result) => {
            ensure!(result.identity == identity, "Q2 identity mismatch");
            record(
                &mut f,
                &json!({"terminal":true,"prefix":result.units,"identity":identity}),
            )?;
            Ok(result)
        }
        Err(e) => {
            if let Some(p) = e.downcast_ref::<reason::Interrupted>() {
                record(
                    &mut f,
                    &json!({"terminal":false,"prefix":p.prefix,"next":p.next,"cancelled":p.cancelled}),
                )?;
            }
            Err(e.context("Q2 incomplete"))
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    use super::*;

    #[test]
    fn publication_is_exclusive_complete_and_rechecked() -> Result<()> {
        use std::{fs, sync::Barrier, thread};
        let path = input::private_temp().join(format!("publish-{}", std::process::id()));
        fs::create_dir(&path)?;
        let dir = Dir::open(&path)?;
        let data = vec![17; 256 * 1024];
        let barrier = Barrier::new(4);
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    barrier.wait();
                    publish(&dir, "test.public", &data).unwrap();
                    public_file(&dir, "test.public", &data).unwrap();
                });
            }
        });
        assert_eq!(fs::read(path.join("test.public"))?, data);
        assert!(public_file(&dir, "test.public", &vec![18; data.len()]).is_err());
        fs::write(path.join("short.public"), b"short")?;
        assert!(public_file(&dir, "short.public", &data).is_err());
        assert_eq!(fs::read(path.join("short.public"))?, b"short");
        assert_eq!(dir.names(2)?, ["short.public", "test.public"]);
        Ok(())
    }

    #[test]
    fn interrupted_publication_preserves_unfinished_and_refused_entries() -> Result<()> {
        use std::{fs, os::unix::fs::symlink};
        let path = input::private_temp().join(format!("abandon-{}", std::process::id()));
        fs::create_dir(&path)?;
        let dir = Dir::open(&path)?;
        let abandoned = path.join(".intake-abandoned.part");
        fs::write(&abandoned, b"incomplete")?;
        let result = publish_new(&dir, "card.public", |file| {
            file.write_all(b"partial")?;
            file.sync_all()?;
            assert!(!path.join("card.public").try_exists()?);
            anyhow::bail!("interrupted")
        });
        assert_eq!(result.unwrap_err().to_string(), "interrupted");
        assert_eq!(dir.names(1)?, [".intake-abandoned.part"]);
        let blocked = path.join("card.public");
        symlink(&abandoned, &blocked)?;
        assert!(public_file(&dir, "card.public", b"expected").is_err());
        assert!(blocked.is_symlink());
        assert_eq!(fs::read(&abandoned)?, b"incomplete");
        assert_eq!(dir.names(2)?.len(), 2);
        Ok(())
    }
}
