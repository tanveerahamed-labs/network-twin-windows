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
const WORK: &str = r"C:\NetworkTwin\Private\S1\R2\attempts";
pub(crate) fn next(kind: &str) -> Result<PathBuf> {
    let dir = Dir::open(std::path::Path::new(WORK))?;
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
