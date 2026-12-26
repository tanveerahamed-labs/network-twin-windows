//! C:-local training adapter. Neither front end links the CSV decoder.
#![deny(unsafe_code)]
pub mod compare;
mod envelope;
pub mod exchange;
pub mod explain;
pub mod extend;
pub mod installed_reader;
mod intake;
#[allow(unsafe_code)]
mod interrupt;
mod journal;
pub use intake::conversation;
pub mod lineage;
pub mod ordered;
pub mod recipient_trust;
pub mod replay;
mod role_decode;
pub mod runs;
mod training;
pub mod windows_time;
pub use interrupt::cli_cancel;
pub mod input;
#[cfg(windows)]
#[allow(unsafe_code)]
mod job;
#[cfg(windows)]
#[allow(unsafe_code)]
mod ntfs;
pub mod scale_io;
pub mod store;
pub mod text_capture;
use anyhow::{Context, Result, ensure};
use std::{
    env,
    io::{Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use twin_core::{
    reason::{Inspection, Mode},
    *,
};

/// True only if Windows reports a single allowed logical processor in
/// one processor group. This hint never changes the host configuration.
pub fn single_processor_mask() -> bool {
    #[cfg(windows)]
    {
        job::one_logical_processor()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn reader_digest() -> &'static str {
    option_env!("TWIN_MODULE_PIN").unwrap_or("unpaired")
}
pub(crate) fn worker_exchange(packet: Vec<u8>, cancel: &AtomicBool) -> Result<Vec<u8>> {
    exchange_with(packet, cancel, false)
}
fn exchange_with(packet: Vec<u8>, cancel: &AtomicBool, extension: bool) -> Result<Vec<u8>> {
    let parent = env::current_exe()?
        .parent()
        .context("missing application folder")?
        .to_path_buf();
    let folder = input::Dir::open(&parent)?;
    let worker_name = format!("twin-worker{}", env::consts::EXE_SUFFIX);
    let worker = folder
        .open_file(&worker_name)
        .context("Paired worker missing. Use xtask to prepare the local distribution.")?;
    let expected = option_env!("TWIN_WORKER_PIN").context("Use xtask to build a paired worker")?;
    let (name, pin) = if extension {
        ("extend-reader.wasm", option_env!("TWIN_EXTEND_PIN"))
    } else {
        ("orders-reader.wasm", option_env!("TWIN_MODULE_PIN"))
    };
    let pin = pin.context("Use xtask to pair the isolated module")?;
    ensure!(
        digest(&input::read_pinned(&worker, 64 * 1024 * 1024)?) == expected,
        "worker integrity check failed"
    );
    let guest = folder.open_file(name).context("paired reader missing")?;
    let wasm = input::read_pinned(&guest, 8 * 1024 * 1024)?;
    ensure!(digest(&wasm) == pin, "reader integrity check failed");
    let start = Instant::now();
    ensure!(!cancel.load(Ordering::Relaxed), "cancelled");
    #[cfg(windows)]
    let child = job::Reader::start(&folder.path.join(worker_name), pin)?;
    #[cfg(not(windows))]
    let child = {
        use std::process::{Command, Stdio};
        Command::new(folder.path.join(worker_name))
            .env_clear()
            .current_dir(&folder.path)
            .arg(pin)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("start local reader")?
    };
    let ticket = twin_channel::Ticket::bind(&packet);
    let response = thread::scope(|threads| -> Result<Vec<u8>> {
        // The owning process handle and job drop before scoped drains can
        // join on an error. No thread can inherit the next attempt's pipes.
        let mut reader = child;
        let stderr = reader.stderr.take().context("reader diagnostic channel")?;
        let mut tx = reader.stdin.take().context("reader stdin")?;
        let mut rx = reader.stdout.take().context("reader stdout")?;
        let messages = thread::Builder::new()
            .name("reader-stderr".into())
            .spawn_scoped(threads, move || -> std::io::Result<_> {
                let mut data = Vec::new();
                stderr.take(8193).read_to_end(&mut data)?;
                Ok(data)
            })?;
        let receive = thread::Builder::new()
            .name("reader-reply".into())
            .spawn_scoped(threads, move || twin_channel::response(&mut rx, ticket))?;
        let send = thread::Builder::new()
            .name("reader-input".into())
            .spawn_scoped(threads, move || -> Result<()> {
                tx.write_all(&(wasm.len() as u32).to_be_bytes())?;
                tx.write_all(&wasm)?;
                twin_channel::request(&mut tx, ticket, &packet)
            })?;
        let status = loop {
            if cancel.load(Ordering::Acquire) || start.elapsed() > Duration::from_secs(60) {
                let killed = reader.kill();
                let exited = reader.wait();
                // Close the kill-on-close job even if a graceful wait failed.
                drop(reader);
                exited.context("reader cleanup unconfirmed")?;
                if let Err(e) = killed {
                    anyhow::bail!("cancellation reached an exited reader: {e}")
                }
                anyhow::bail!("reading cancelled or timed out. Nothing admitted")
            }
            #[cfg(windows)]
            if let Some(status) = reader.wait_for_completion()? {
                break status;
            }
            #[cfg(not(windows))]
            {
                if let Some(status) = reader.try_wait()? {
                    break status;
                }
                thread::sleep(Duration::from_millis(8))
            }
        };
        drop(reader);
        let sent = send
            .join()
            .map_err(|_| anyhow::anyhow!("reader send failed"))?;
        let diagnostics = messages
            .join()
            .map_err(|_| anyhow::anyhow!("reader diagnostic failure"))??;
        let decoded = receive
            .join()
            .map_err(|_| anyhow::anyhow!("reader reply failed"))?;
        ensure!(diagnostics.len() <= 8192, "reader diagnostics too long");
        ensure!(
            status.success(),
            "reader failed before its terminal record ({status})"
        );
        sent?;
        decoded
    })?;
    ensure!(
        !cancel.load(Ordering::Acquire) && start.elapsed() <= Duration::from_secs(60),
        "late reader completion"
    );
    ensure!(response.len() <= REPLY_LIMIT, "reader response too large");
    Ok(response)
}
pub fn decode(files: &Sources, cancel: &AtomicBool) -> Result<Inputs> {
    let start = Instant::now();
    let packet = frame(files)?;
    let intake = intake::Intake::begin(files)?;
    let response = worker_exchange(packet, cancel)?;
    let (reply, tail) = postcard::take_from_bytes::<WorkerReply>(&response)
        .map_err(|_| anyhow::anyhow!("invalid reader response"))?;
    ensure!(tail.is_empty(), "trailing data after typed answer");
    ensure!(reply.protocol == PROTOCOL, "incompatible reader");
    let decoded = reply.result.map_err(anyhow::Error::msg)?;
    reason::check_receipt(files, &decoded)?;
    ensure!(
        !cancel.load(Ordering::Acquire) && start.elapsed() <= Duration::from_secs(60),
        "late reconciliation"
    );
    intake.finish(&decoded)?;
    Ok(decoded)
}

/// Preselect before content decoding. Even an invalid encoding in a stale
/// role cannot replace a valid independent answer in strict mode.
pub fn decode_review(files: &Sources, mode: Mode, cancel: &AtomicBool) -> Result<Inputs> {
    if mode != Mode::MatchedOnly {
        return decode(files, cancel);
    }
    let retained = reason::matched_sources(files)?;
    if retained.is_empty() {
        return Ok(Inputs::new());
    }
    decode(&retained, cancel)
}

/// Failed card matches retain only a length and digest. Neither the original
/// bytes nor any parsed content enters the catalog or a later export.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Admission {
    mode: Mode,
    omitted: std::collections::BTreeMap<Role, reason::Fingerprint>,
}
impl Admission {
    fn identity(&self, files: &Sources, scope: Audience, cutoff: u32) -> Result<String> {
        let mut stamps = self.omitted.clone();
        ensure!(
            stamps.is_empty() || (self.mode == Mode::MatchedOnly && scope == Audience::Full),
            "exclusions outside matched review"
        );
        for (&r, s) in &self.omitted {
            ensure!(
                !files.contains_key(&r)
                    && scope.roles().contains(&r)
                    && s.length <= MAX_BYTES as u64
                    && hex::encode(s.sha256) != exercise::CARD[r as usize].0,
                "invalid exclusion receipt"
            );
        }
        for (&r, bytes) in files {
            stamps.insert(r, reason::Fingerprint::of(bytes));
        }
        ensure!(
            stamps.values().map(|s| s.length).sum::<u64>() <= MAX_BYTES as u64,
            "exclusion budget exceeded"
        );
        Ok(reason::receipt_identity(&stamps, self.mode, scope, cutoff))
    }
}
#[derive(Clone)]
pub struct Draft {
    files: Arc<Sources>,
    view: Arc<Inspection>,
    admission: Arc<Admission>,
}
impl Draft {
    pub fn view(&self) -> &Inspection {
        &self.view
    }
    pub fn files(&self) -> &Sources {
        &self.files
    }
    pub fn read(
        mut files: Sources,
        mode: Mode,
        scope: Audience,
        cutoff: u32,
        budget: u64,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let reply = decode_review(&files, mode, cancel)?;
        let view = if cutoff == CUTOFF {
            let identity = reason::input_identity(&files, mode, scope, cutoff);
            let case = if let Mode::Card(n) = mode { n } else { 0 };
            let location = intake::next("inspection")?;
            let mut trace = journal::Journal::begin(
                &location,
                None,
                journal::Plan {
                    identity: &identity,
                    case,
                    scope,
                    derived: false,
                    workers: 4,
                    budget,
                    inputs: &reply,
                },
            )?;
            let mut result = runs::evaluate(
                reply,
                scope,
                (false, 4, budget),
                cancel,
                &mut trace,
                |data, limit| reason::evaluate(&files, data, mode, scope, cutoff, limit, cancel),
            )?;
            result.commit(&mut trace, cancel)?;
            result.answer.with_context(||format!("incomplete after {} units, before {}. Partial progress saved without a result.",result.step.prefix,result.step.next_unit.as_deref().unwrap_or("commit")))?
        } else {
            reason::evaluate(&files, reply, mode, scope, cutoff, budget, cancel)?
        };
        let mut admission = Admission {
            mode,
            omitted: Default::default(),
        };
        if mode == Mode::MatchedOnly {
            for (&r, why) in &view.omissions {
                if why == "failed" {
                    let dropped = files.remove(&r).context("failed role was not selected")?;
                    admission
                        .omitted
                        .insert(r, reason::Fingerprint::of(&dropped));
                }
            }
        }
        Ok(Self {
            files: Arc::new(files),
            view: Arc::new(view),
            admission: Arc::new(admission),
        })
    }
    fn restore(
        files: Sources,
        admission: Admission,
        scope: Audience,
        cutoff: u32,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let identity = admission.identity(&files, scope, cutoff)?;
        let mut draft = Self::read(files, admission.mode, scope, cutoff, u64::MAX, cancel)?;
        ensure!(
            draft.admission.omitted.is_empty(),
            "a stored source lost its card match"
        );
        let review = Arc::get_mut(&mut draft.view).context("unexpected shared draft")?;
        for r in admission.omitted.keys() {
            ensure!(
                review.omissions.get(r).is_some_and(|s| s == "missing"),
                "exclusion overlaps evidence"
            );
            review.omissions.insert(*r, "failed".into());
        }
        review.identity = identity;
        draft.admission = Arc::new(admission);
        Ok(draft)
    }
    pub fn example(n: u16, cancel: &AtomicBool) -> Result<Self> {
        Self::read(
            exercise::example(n)?,
            Mode::Card(n),
            if n == 10 {
                Audience::Limited
            } else {
                Audience::Full
            },
            CUTOFF,
            u64::MAX,
            cancel,
        )
    }
    pub fn open(path: &std::path::Path, mode: Mode, cancel: &AtomicBool) -> Result<Self> {
        Self::read(
            input::stage(path)?,
            mode,
            Audience::Full,
            CUTOFF,
            u64::MAX,
            cancel,
        )
    }
    pub fn can_save(&self) -> bool {
        !self.view.sources.is_empty() && self.view.sources.values().all(|s| s.unbound.is_none())
    }
    pub fn can_limit(&self) -> bool {
        Role::LIMITED.into_iter().all(|r| {
            self.view
                .origin
                .get(&r)
                .is_some_and(|o| o.matched && o.revision == "r1" && o.closed)
                && self
                    .files
                    .get(&r)
                    .is_some_and(|bytes| digest(bytes) == exercise::CARD[r as usize].0)
        })
    }
    pub fn limited(&self, cancel: &AtomicBool) -> Result<Self> {
        ensure!(self.can_limit(), "restricted operation unavailable");
        let mut subset = Sources::new();
        for r in Role::LIMITED {
            let Some(b) = self.files.get(&r) else {
                anyhow::bail!("restricted operation unavailable")
            };
            subset.insert(r, b.clone());
        }
        ensure!(
            subset == exercise::example(10)?,
            "restricted operation unavailable"
        );
        Self::read(
            subset,
            Mode::Card(10),
            Audience::Limited,
            CUTOFF,
            u64::MAX,
            cancel,
        )
    }
}

#[derive(Default, Debug)]
pub struct Selection {
    epoch: u64,
    pending: Option<u64>,
    applied: Option<String>,
}
impl Selection {
    pub fn start(&mut self) -> u64 {
        self.epoch += 1;
        self.pending = Some(self.epoch);
        self.epoch
    }
    pub fn accept(&mut self, epoch: u64, root: &str) -> bool {
        if self.pending != Some(epoch) {
            return false;
        }
        self.pending = None;
        self.applied = Some(root.into());
        true
    }
    pub fn abort(&mut self, epoch: u64) -> bool {
        if self.pending == Some(epoch) {
            self.pending = None;
            true
        } else {
            false
        }
    }
    pub fn applied(&self) -> Option<&str> {
        self.applied.as_deref()
    }
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn can_export(&self, root: &str) -> bool {
        self.pending.is_none() && self.applied() == Some(root)
    }
}

#[cfg(test)]
mod tests {
    use super::Selection;
    #[test]
    fn late_reply_and_cancellation_cannot_change_applied_revision() {
        let mut s = Selection::default();
        let base = s.start();
        assert!(s.accept(base, "r0"));
        let delayed = s.start();
        assert!(!s.can_export("r0"));
        assert_eq!(s.applied(), Some("r0"));
        let current = s.start();
        assert!(!s.accept(delayed, "r1"));
        assert!(!s.abort(delayed));
        assert!(s.is_pending());
        assert!(s.accept(current, "r2"));
        assert!(!s.accept(delayed, "r1"));
        assert!(!s.can_export("r0"));
        assert!(s.can_export("r2"));
        let abandoned = s.start();
        assert!(s.abort(abandoned));
        assert!(!s.accept(abandoned, "r3"));
        assert!(s.can_export("r2"));
    }
}
