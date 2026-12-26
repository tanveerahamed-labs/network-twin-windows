//! Private per-attempt records. Only independently pinned public example
//! bytes can enter the raw archive. An operator preview never archives
//! arbitrary input. A terminal receipt follows complete host reconciliation.
use crate::input::{self, Dir};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use twin_core::{reason::Mode, *};
static SERIAL: AtomicU64 = AtomicU64::new(1);
#[cfg(windows)]
const WORK: &str = r"C:\NetworkTwin\Private\S5\attempts";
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
const CHUNK: usize = 64 * 1024;
fn compare_bytes(mut reader: impl Read, expected: &[u8]) -> Result<()> {
    let mut buf = vec![0; expected.len().min(CHUNK)];
    for chunk in expected.chunks(CHUNK) {
        let actual = &mut buf[..chunk.len()];
        reader.read_exact(actual)?;
        ensure!(actual == chunk, "public archive differs");
    }
    ensure!(reader.read(&mut [0])? == 0, "public archive differs");
    Ok(())
}
fn verify_public(file: &File, expected: &[u8]) -> Result<()> {
    let before = file.metadata()?;
    ensure!(
        before.len() == expected.len() as u64,
        "public archive differs"
    );
    compare_bytes(file, expected)?;
    let after = file.metadata()?;
    ensure!(
        before.len() == after.len() && before.modified()? == after.modified()?,
        "source changed while staging"
    );
    Ok(())
}
#[cfg(windows)]
fn publish(dir: &Dir, object: &str, data: &[u8]) -> Result<()> {
    use std::io::Seek;
    let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let counter = SERIAL.fetch_add(1, Ordering::Relaxed);
    let scratch = dir.path.join(format!(
        ".intake-{}-{time}-{counter}.part",
        std::process::id()
    ));
    crate::ntfs::publish_new(&scratch, &dir.path.join(object), |mut file| {
        file.write_all(data)?;
        file.sync_all()?;
        file.rewind()?;
        verify_public(file, data)
    })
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
#[cfg(not(any(windows, target_os = "linux")))]
fn publish(_: &Dir, _: &str, _: &[u8]) -> Result<()> {
    anyhow::bail!("private publication unsupported on this platform")
}
/// Only the card-matched branch in begin can archive a role. Always reopen
/// and check the final object, including a concurrent publisher's winner.
fn public_file(dir: &Dir, object: &str, data: &[u8]) -> Result<File> {
    let mut attempted = false;
    #[cfg(windows)]
    let mut retries = 0;
    let file = loop {
        match dir.open_file(object) {
            Ok(f) => break f,
            Err(e) => {
                let cause = e.downcast_ref::<io::Error>();
                if !attempted && cause.is_some_and(|err| err.kind() == io::ErrorKind::NotFound) {
                    attempted = true;
                    publish(dir, object, data)?;
                    continue;
                }
                // A winner can briefly still own its exclusive rename handle.
                #[cfg(windows)]
                if retries < 8
                    && cause.and_then(io::Error::raw_os_error)
                        == Some(windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION as i32)
                {
                    retries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                }
                return Err(e);
            }
        }
    };
    verify_public(&file, data)?;
    Ok(file)
}
pub(crate) struct Intake {
    file: File,
    // A terminal record refers to the exact copy verified at begin. Keep
    // these read handles until that record is durable or the attempt stops.
    _public: Vec<File>,
    _dir: Dir,
}
impl Intake {
    pub(crate) fn begin(files: &Sources) -> Result<Self> {
        Self::begin_at(&next("intake")?, files)
    }
    fn begin_at(path: &std::path::Path, files: &Sources) -> Result<Self> {
        let (dir, name) = input::output_location(path)?;
        let mut roles = Vec::new();
        let mut staged = vec![];
        for (&role, data) in files {
            let hash = digest(data);
            let known = exercise::CARD[role as usize].0 == hash
                || (role == Role::O1 && hash == exercise::F25_O1);
            let archive = if known {
                let object = format!("{hash}.public");
                staged.push(public_file(&dir, &object, data)?);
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
        Ok(Self {
            file,
            _public: staged,
            _dir: dir,
        })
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
    let (dir, name) = input::output_location(&path)?;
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

#[test]
fn saved_scale_refuses_intake_before_archiving_any_role() -> Result<()> {
    let files = exercise::example(10)?;
    crate::scale_io::tests::refuses_saved_scale(|dir| {
        Intake::begin_at(&dir.join("intake.jsonl"), &files)
    })
}

#[cfg(test)]
mod tests;
