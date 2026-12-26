//! Q5 transaction stream v1. A returned frame is locally durable only.
//! Caller controls authorization, descriptor custody, the independent checkpoint,
//! raw-object attestation and external visibility after standby confirmation.

use crate::compiler::{length, rows};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

const IDS: usize = 500_000;
const LIGHT: usize = 490_000;
const CUT: u32 = 375_000;
const LOST: u32 = 8;
const MAX_BATCH: usize = 8;
const HEADER: usize = 128;
const PREFIX: usize = 64;
const DIGEST: usize = 32;
const SLOT: usize = 80;
const SMALL: usize = 20 * 4;
const LARGE: usize = 20_000 * 4;
const VECTOR: usize = LIGHT * SMALL + (IDS - LIGHT) * LARGE;
const MAX_BODY: usize = MAX_BATCH * (SLOT + LARGE);
const MAX_FILE: u64 =
    (HEADER + VECTOR + IDS * (SLOT + PREFIX + DIGEST) + 2 * (PREFIX + DIGEST) + 48 + 64) as u64;
const IO_BUFFER: usize = 512 * 1024;
const ACCEPT: u32 = 1;
const FENCE: u32 = 2;
const PUBLICATION: u32 = 3;
type Hash = [u8; DIGEST];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    pub seed: u32,
    pub run: u32,
    pub cap: u32,
    pub history: Hash,
    pub previous: Hash,
}

impl Header {
    pub fn bytes(&self) -> Result<Vec<u8>> {
        ensure!(matches!(self.cap, 6 | 8), "batch cap must be 6 or 8");
        let mut bytes = Vec::with_capacity(HEADER);
        bytes.extend_from_slice(b"NTJNL001");
        for value in [self.seed, self.run, self.cap, 1] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&(IDS as u64).to_le_bytes());
        bytes.extend_from_slice(&self.history);
        bytes.extend_from_slice(&self.previous);
        seal(&mut bytes);
        Ok(bytes)
    }
}

pub struct Slot {
    pub id: u32,
    pub raw: Hash,
    pub words: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub position: u64,
    pub seq: u32,
    pub epoch: u32,
    pub count: u32,
    pub hash: Hash,
    pub root: Option<Hash>,
}

impl Status {
    fn initial(bytes: &[u8]) -> Self {
        Self {
            position: HEADER as u64,
            seq: 0,
            epoch: 1,
            count: 0,
            hash: field(bytes, HEADER - DIGEST),
            root: None,
        }
    }
}

/// All members of the same transaction have the same actual end position.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Receipt {
    pub raw: Hash,
    pub compiled: Hash,
    pub position: u64,
    pub seq: u32,
    pub epoch: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Entry {
    receipt: Receipt,
    offset: u64,
}

impl Entry {
    fn present(&self) -> bool {
        self.receipt.position != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Writer {
    Primary,
    Standby,
}

pub struct Journal {
    file: File,
    header: Header,
    state: Status,
    entries: Vec<Entry>,
    writer: Option<Writer>,
    poisoned: bool,
    // Keep the immutable successor under write exclusion until publication.
    staged: Option<(Hash, File)>,
    exclusive_ns: u64,
    vector_open_ns: u64,
}

impl Journal {
    pub fn create(path: &Path, header: Header) -> Result<Self> {
        let bytes = header.bytes()?;
        let t = std::time::Instant::now();
        let mut file = open_writer(path, true)?;
        let cost = t.elapsed().as_nanos() as u64;
        let mut state = Status::initial(&bytes);
        state.position = persist(&mut file, 0, &bytes)?;
        Ok(Self::new(
            file,
            header,
            state,
            vec![Entry::default(); IDS],
            cost,
        ))
    }

    pub fn resume(path: &Path, expected: Header) -> Result<Self> {
        let t = std::time::Instant::now();
        let mut file = open_writer(path, false)?;
        let cost = t.elapsed().as_nanos() as u64;
        let mut entries = vec![Entry::default(); IDS];
        let (state, light) = scan(&mut file, &expected, &mut entries, Scan::Restore)?;
        if let Some(root) = state.root {
            let actual = assemble(&mut file, &entries, &light, io::sink())?;
            ensure!(actual == root, "published vector digest mismatch");
        }
        // A well-formed suffix alone does not authorize a takeover. The
        // controller compares this exact status to the frozen coverage witness.
        Ok(Self::new(file, expected, state, entries, cost))
    }

    pub fn exclusive_times_ns(&self) -> [u64; 2] {
        [self.exclusive_ns, self.vector_open_ns]
    }
    fn new(
        file: File,
        header: Header,
        state: Status,
        entries: Vec<Entry>,
        exclusive_ns: u64,
    ) -> Self {
        Self {
            file,
            header,
            state,
            entries,
            writer: None,
            poisoned: false,
            staged: None,
            exclusive_ns,
            vector_open_ns: 0,
        }
    }

    pub fn status(&self) -> Status {
        self.state.clone()
    }

    pub fn has(&self, id: u32) -> bool {
        self.receipt(id).is_some()
    }

    pub fn receipt(&self, id: u32) -> Option<Receipt> {
        let entry = self.entries.get(id as usize)?;
        entry.present().then_some(entry.receipt)
    }

    // A failed attempt may have passed the OS write boundary. No further
    // mutation, including a replacement frame, is allowed on this handle.
    fn begin(&mut self, writer: Writer) -> Result<()> {
        ensure!(!self.poisoned, "journal stopped after an earlier error");
        self.poisoned = true;
        ensure!(self.state.root.is_none(), "journal already published");
        ensure!(
            *self.writer.get_or_insert(writer) == writer,
            "writer direction changed"
        );
        Ok(())
    }

    pub fn append(&mut self, slots: &[Slot]) -> Result<Vec<u8>> {
        self.begin(Writer::Primary)?;
        ensure!(
            (1..=self.header.cap as usize).contains(&slots.len()),
            "invalid batch count"
        );
        let mut size = 0;
        for slot in slots {
            let (n, _) = shape(slot.id)?;
            ensure!(
                slot.words.len() == n * 4,
                "wrong compiled length for {}",
                slot.id
            );
            size += SLOT + n * 4;
        }
        let mut frame = prefix(&self.state, ACCEPT, slots.len() as u32, size);
        for slot in slots {
            let (n, raw_len) = shape(slot.id)?;
            for value in [slot.id, n as u32, raw_len as u32, 1] {
                frame.extend_from_slice(&value.to_le_bytes());
            }
            frame.extend_from_slice(&slot.raw);
            frame.extend_from_slice(&Sha256::digest(&slot.words));
            frame.extend_from_slice(&slot.words);
        }
        self.commit_primary(frame)
    }

    pub fn fence(&mut self, active: bool) -> Result<Vec<u8>> {
        self.begin(Writer::Primary)?;
        ensure!(self.state.epoch == 1, "epoch already fenced");
        let body = fence_body(&self.state, active)?;
        // Read the entire frozen prefix under the writer lock before promotion.
        self.recheck()?;
        let mut frame = prefix(&self.state, FENCE, 0, body.len());
        frame.extend_from_slice(&body);
        self.commit_primary(frame)
    }

    pub fn materialize(&mut self, new_path: &Path) -> Result<Hash> {
        self.begin(Writer::Primary)?;
        ensure!(self.staged.is_none(), "successor already staged");
        ensure!(self.state.count as usize == IDS, "incomplete vector");
        let light = self.recheck()?;
        let started = std::time::Instant::now();
        let mut out = open_writer(new_path, true)?;
        self.vector_open_ns = started.elapsed().as_nanos() as u64;
        let root = {
            let mut writer = BufWriter::with_capacity(IO_BUFFER, &mut out);
            let hash = assemble(&mut self.file, &self.entries, &light, &mut writer)?;
            writer.flush()?;
            hash
        };
        drop(light);
        out.sync_all()?;
        ensure!(
            out.metadata()?.len() == VECTOR as u64,
            "wrong staged length"
        );
        // Verify the actual stored vector under the same write exclusion.
        out.rewind()?;
        let mut hasher = Sha256::new();
        let mut buffer = vec![0; IO_BUFFER];
        let mut total = 0;
        while total < VECTOR {
            let take = (VECTOR - total).min(IO_BUFFER);
            out.read_exact(&mut buffer[..take])?;
            hasher.update(&buffer[..take]);
            total += take;
        }
        ensure!(out.read(&mut buffer[..1])? == 0, "trailing successor bytes");
        ensure!(
            Hash::from(hasher.finalize()) == root,
            "successor readback mismatch"
        );
        self.staged = Some((root, out));
        self.poisoned = false;
        Ok(root)
    }

    pub fn publish(&mut self, root: Hash) -> Result<Vec<u8>> {
        self.begin(Writer::Primary)?;
        let (verified, file) = self.staged.as_ref().context("successor not staged")?;
        ensure!(
            *verified == root && file.metadata()?.len() == VECTOR as u64,
            "wrong successor"
        );
        let mut frame = prefix(&self.state, PUBLICATION, 0, 64);
        frame.extend_from_slice(&self.header.previous);
        frame.extend_from_slice(&root);
        self.commit_primary(frame)
    }

    fn commit_primary(&mut self, mut frame: Vec<u8>) -> Result<Vec<u8>> {
        seal(&mut frame);
        let end = self.state.position + frame.len() as u64;
        self.commit(&frame, end)?;
        Ok(frame)
    }

    pub fn replicate(&mut self, frame: &[u8], end: u64) -> Result<()> {
        self.begin(Writer::Standby)?;
        self.commit(frame, end)
    }

    fn commit(&mut self, frame: &[u8], end: u64) -> Result<()> {
        let mut pending = inspect(
            frame,
            &self.header,
            &self.state,
            &self.entries,
            Scan::Restore,
        )?;
        ensure!(pending.next.position == end, "wrong primary end");
        if self.writer == Some(Writer::Standby) {
            if let Some(root) = pending.next.root {
                let light = self.recheck()?;
                let actual = assemble(&mut self.file, &self.entries, &light, io::sink())?;
                ensure!(root == actual, "standby successor digest mismatch");
            } else if pending.next.epoch != self.state.epoch {
                self.recheck()?;
            }
        }
        pending.next.position = persist(&mut self.file, self.state.position, frame)?;
        pending.install(&mut self.entries);
        self.state = pending.next;
        self.poisoned = false;
        Ok(())
    }

    fn recheck(&mut self) -> Result<Vec<u8>> {
        let (actual, light) = scan(
            &mut self.file,
            &self.header,
            &mut self.entries,
            Scan::Recheck,
        )?;
        ensure!(
            actual == self.state,
            "durable prefix disagrees with in-memory receipts"
        );
        Ok(light)
    }
}

fn open_writer(path: &Path, fresh: bool) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(fresh);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ. Acquisition and exclusion are a single CreateFile
        // operation. A byte-range lock would also exclude prefix observers.
        options.share_mode(1);
    }
    let file = options.open(path).context("exclusive writer open")?;
    #[cfg(not(windows))]
    file.try_lock().context("exclusive writer lock")?;
    ensure!(file.metadata()?.is_file(), "not a regular file");
    Ok(file)
}

fn persist(file: &mut File, start: u64, bytes: &[u8]) -> Result<u64> {
    ensure!(
        file.seek(SeekFrom::End(0))? == start,
        "unexpected pre-commit EOF"
    );
    file.write_all(bytes)?;
    file.sync_all()?;
    let actual = file.metadata()?.len();
    ensure!(actual == start + bytes.len() as u64, "wrong post-sync EOF");
    Ok(actual)
}

fn seal(bytes: &mut Vec<u8>) {
    let hash = Sha256::digest(bytes.as_slice());
    bytes.extend_from_slice(&hash);
}

fn prefix(state: &Status, kind: u32, count: u32, body: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(PREFIX + body + DIGEST);
    bytes.extend_from_slice(b"NTFRM001");
    let epoch = if kind == FENCE { 2 } else { state.epoch };
    for value in [kind, epoch, state.seq + 1, count] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(&(body as u64).to_le_bytes());
    bytes.extend_from_slice(&state.hash);
    bytes
}

fn fence_body(state: &Status, active: bool) -> Result<Vec<u8>> {
    let lost = if active { LOST } else { 0 };
    ensure!(state.count == CUT + lost, "wrong recovery cut");
    let mut body = Vec::with_capacity(16 + 4 * lost as usize);
    body.extend_from_slice(&state.position.to_le_bytes());
    body.extend_from_slice(&state.count.to_le_bytes());
    body.extend_from_slice(&lost.to_le_bytes());
    for id in CUT..CUT + lost {
        body.extend_from_slice(&id.to_le_bytes());
    }
    Ok(body)
}

// Every use is preceded by the corresponding fixed-width bound check.
fn field<const N: usize>(bytes: &[u8], offset: usize) -> [u8; N] {
    let mut value = [0; N];
    value.copy_from_slice(&bytes[offset..offset + N]);
    value
}

fn number(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(field(bytes, offset))
}

fn shape(id: u32) -> Result<(usize, usize)> {
    ensure!((id as usize) < IDS, "id outside workload");
    let n = rows(id)?;
    let len = length(id)?;
    let bytes = if (id as usize) < LIGHT { SMALL } else { LARGE };
    ensure!(
        n == bytes / 4 && len <= u32::MAX as usize,
        "invalid slot shape"
    );
    Ok((n, len))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scan {
    Restore,
    Recheck,
}

struct Pending {
    next: Status,
    slots: [(usize, Entry); MAX_BATCH],
    used: usize,
}

impl Pending {
    fn install(&self, entries: &mut [Entry]) {
        for &(id, entry) in &self.slots[..self.used] {
            entries[id] = entry;
        }
    }
}

fn body_len(prefix: &[u8]) -> Result<usize> {
    let bytes = u64::from_le_bytes(field(prefix, 24));
    ensure!(bytes <= MAX_BODY as u64, "oversize body");
    Ok(bytes as usize)
}

fn inspect(
    frame: &[u8],
    header: &Header,
    state: &Status,
    entries: &[Entry],
    mode: Scan,
) -> Result<Pending> {
    ensure!(state.root.is_none(), "data after publication");
    ensure!(frame.len() >= PREFIX + DIGEST, "short frame");
    ensure!(&frame[..8] == b"NTFRM001", "bad frame magic");
    let kind = number(frame, 8);
    let epoch = number(frame, 12);
    let seq = number(frame, 16);
    let count = number(frame, 20);
    let size = body_len(frame)?;
    ensure!(
        frame.len() == PREFIX + size + DIGEST,
        "frame length mismatch"
    );
    ensure!(seq == state.seq + 1, "sequence gap");
    ensure!(frame[32..PREFIX] == state.hash, "previous digest mismatch");
    let hash = field(frame, PREFIX + size);
    ensure!(
        Hash::from(Sha256::digest(&frame[..PREFIX + size])) == hash,
        "bad frame digest"
    );
    let body = &frame[PREFIX..PREFIX + size];
    let mut pending = Pending {
        next: Status {
            position: state.position + frame.len() as u64,
            hash,
            epoch,
            seq,
            count: state.count,
            root: None,
        },
        slots: [(0, Entry::default()); MAX_BATCH],
        used: 0,
    };
    match kind {
        ACCEPT => {
            ensure!(epoch == state.epoch, "stale or premature acceptance epoch");
            ensure!(
                (1..=header.cap).contains(&count),
                "invalid acceptance count"
            );
            ensure!(state.count + count <= IDS as u32, "acceptance overflow");
            let mut at = 0;
            for _ in 0..count {
                ensure!(body.len() >= at + SLOT, "short slot");
                let slot = &body[at..];
                let id = number(slot, 0);
                let (n, len) = shape(id)?;
                ensure!(number(slot, 4) == n as u32, "incorrect row count for {id}");
                ensure!(
                    number(slot, 8) == len as u32,
                    "incorrect source length for {id}"
                );
                ensure!(number(slot, 12) == 1, "wrong disposition for {id}");
                let end = SLOT + n * 4;
                ensure!(slot.len() >= end, "short words for {id}");
                let compiled = field(slot, 48);
                let words = &slot[SLOT..end];
                ensure!(
                    Hash::from(Sha256::digest(words)) == compiled,
                    "bad word digest for {id}"
                );
                let entry = Entry {
                    receipt: Receipt {
                        raw: field(slot, 16),
                        compiled,
                        position: pending.next.position,
                        seq,
                        epoch,
                    },
                    offset: state.position + (PREFIX + at + SLOT) as u64,
                };
                let index = id as usize;
                ensure!(
                    !pending.slots[..pending.used]
                        .iter()
                        .any(|&(other, _)| other == index),
                    "duplicate slot {id} in batch"
                );
                match mode {
                    Scan::Restore => ensure!(!entries[index].present(), "duplicate effect {id}"),
                    Scan::Recheck => ensure!(entries[index] == entry, "receipt mismatch for {id}"),
                }
                pending.slots[pending.used] = (index, entry);
                pending.used += 1;
                at += end;
            }
            ensure!(at == body.len(), "trailing acceptance bytes");
            pending.next.count += count;
        }
        FENCE => {
            ensure!(
                state.epoch == 1 && epoch == 2 && count == 0,
                "invalid recovery fence"
            );
            let expected = fence_body(state, state.count == CUT + LOST)?;
            ensure!(body == expected, "recovery cut or lost replies mismatch");
            ensure!(
                entries[..state.count as usize].iter().all(|entry| {
                    entry.present()
                        && entry.receipt.position <= state.position
                        && entry.receipt.epoch == 1
                }),
                "recovery suffix is not dense"
            );
            if state.count == CUT + LOST {
                // The withheld replies belong to separately released work.
                // Their frames may split at either cap, but no early member
                // may be interleaved with this suffix.
                let first_lost_end = entries[CUT as usize..state.count as usize]
                    .iter()
                    .map(|entry| entry.receipt.position)
                    .min()
                    .context("missing lost-reply coverage")?;
                ensure!(
                    entries[..CUT as usize]
                        .iter()
                        .all(|entry| entry.receipt.position < first_lost_end),
                    "withheld replies are not a separate suffix"
                );
            }
        }
        PUBLICATION => {
            ensure!(
                count == 0 && epoch == state.epoch,
                "invalid publication metadata"
            );
            ensure!(
                body.len() == 64 && body[..32] == header.previous,
                "wrong publication parent"
            );
            ensure!(
                state.count as usize == IDS && entries.iter().all(Entry::present),
                "incomplete vector"
            );
            pending.next.root = Some(field(body, 32));
        }
        _ => anyhow::bail!("unknown frame kind"),
    }
    Ok(pending)
}

// Recheck is deliberately independent of the live sequence cursor. Every
// receipt must reproduce its original offset, end, epoch, sequence and hashes.
// Light slots may be arbitrarily permuted, so gather them in one bounded pass.
fn scan(
    file: &mut File,
    header: &Header,
    entries: &mut [Entry],
    mode: Scan,
) -> Result<(Status, Vec<u8>)> {
    let expected = header.bytes()?;
    let end = file.metadata()?.len();
    ensure!(
        (HEADER as u64..=MAX_FILE).contains(&end),
        "invalid journal length"
    );
    file.rewind()?;
    let mut reader = BufReader::with_capacity(IO_BUFFER, &mut *file);
    let mut bytes = [0; HEADER];
    reader.read_exact(&mut bytes)?;
    ensure!(
        bytes.as_slice() == expected,
        "journal or checkpoint identity mismatch"
    );
    let mut state = Status::initial(&bytes);
    let mut frame = Vec::with_capacity(PREFIX + MAX_BODY + DIGEST);
    let mut light = if end >= (HEADER + IDS * SLOT + VECTOR) as u64 {
        vec![0; LIGHT * SMALL]
    } else {
        Vec::new()
    };
    while state.position < end {
        ensure!(state.seq <= IDS as u32 + 1, "excess frame count");
        frame.resize(PREFIX, 0);
        reader.read_exact(&mut frame)?;
        let size = PREFIX + body_len(&frame)? + DIGEST;
        ensure!(
            state.position + size as u64 <= end,
            "torn frame at {}",
            state.position
        );
        frame.resize(size, 0);
        reader.read_exact(&mut frame[PREFIX..])?;
        let pending = inspect(&frame, header, &state, entries, mode)
            .with_context(|| format!("journal frame at offset {}", state.position))?;
        if !light.is_empty() {
            for &(id, entry) in &pending.slots[..pending.used] {
                if id < LIGHT {
                    let start = (entry.offset - state.position) as usize;
                    light[id * SMALL..(id + 1) * SMALL]
                        .copy_from_slice(&frame[start..start + SMALL]);
                }
            }
        }
        if mode == Scan::Restore {
            pending.install(entries);
        }
        state = pending.next;
    }
    ensure!(reader.read(&mut bytes[..1])? == 0, "trailing journal data");
    ensure!(
        state.position == file.metadata()?.len(),
        "journal EOF changed"
    );
    Ok((state, light))
}

// The light vector occupies 39,200,000 bytes. Heavy slots use one 80,000-byte
// scratch buffer and at most 10,000 indexed reads, even in worst-case order.
fn assemble(file: &mut File, entries: &[Entry], light: &[u8], target: impl Write) -> Result<Hash> {
    ensure!(light.len() == LIGHT * SMALL, "missing light vector");
    ensure!(
        entries.len() == IDS && entries.iter().all(Entry::present),
        "missing receipt"
    );
    emit_ordered(file, &entries[LIGHT..], light, target)
}

fn emit_ordered(
    file: &mut File,
    heavy: &[Entry],
    light: &[u8],
    mut target: impl Write,
) -> Result<Hash> {
    let mut hasher = Sha256::new();
    hasher.update(light);
    target.write_all(light)?;
    let mut words = vec![0; LARGE];
    for entry in heavy {
        file.seek(SeekFrom::Start(entry.offset))?;
        file.read_exact(&mut words)?;
        ensure!(
            Hash::from(Sha256::digest(&words)) == entry.receipt.compiled,
            "heavy slot changed"
        );
        hasher.update(&words);
        target.write_all(&words)?;
    }
    Ok(hasher.finalize().into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::path::{Component, PathBuf, Prefix};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    // Keep allocations for the full-size receipt tables from overlapping.
    static SERIAL: Mutex<()> = Mutex::new(());
    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Owned(PathBuf);

    impl Drop for Owned {
        fn drop(&mut self) {
            // No directory traversal or removal of preexisting names.
            std::fs::remove_file(&self.0).expect("remove test-owned journal");
        }
    }

    fn local(path: &Path) -> bool {
        path.has_root()
            && matches!(path.components().next(), Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(b'C' | b'c') | Prefix::VerbatimDisk(b'C' | b'c')))
    }

    fn fresh(header: &Header) -> Result<(Owned, Journal)> {
        let temp = std::env::temp_dir();
        ensure!(local(&temp), "test temp path must be local to C");
        let root = temp.canonicalize()?;
        ensure!(local(&root), "test temp resolves outside C");
        let path = root.join(format!(
            "q5-journal-test-{}-{}-{}.bin",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        let journal = Journal::create(&path, header.clone())?;
        Ok((Owned(path), journal))
    }

    fn fixture(cap: u32) -> Header {
        Header {
            seed: 0x1234_5678,
            run: 17,
            cap,
            history: [0x1a; DIGEST],
            previous: [0x2b; DIGEST],
        }
    }

    fn item(id: u32) -> Slot {
        let mut words = vec![5; if (id as usize) < LIGHT { SMALL } else { LARGE }];
        words[1] = id as u8;
        Slot {
            id,
            raw: Sha256::digest(id.to_le_bytes()).into(),
            words,
        }
    }

    fn reseal(frame: &mut Vec<u8>) {
        frame.truncate(frame.len() - DIGEST);
        seal(frame);
    }

    #[test]
    fn header_layout_and_bounded_inventory() -> Result<()> {
        let header = fixture(6);
        let bytes = header.bytes()?;
        assert_eq!(bytes.len(), 128);
        assert_eq!(&bytes[..8], b"NTJNL001");
        assert_eq!(&bytes[8..12], &[0x78, 0x56, 0x34, 0x12]);
        assert_eq!(&bytes[12..16], &17_u32.to_le_bytes());
        assert_eq!(&bytes[16..20], &6_u32.to_le_bytes());
        assert_eq!(&bytes[20..24], &1_u32.to_le_bytes());
        assert_eq!(&bytes[24..32], &500_000_u64.to_le_bytes());
        assert_eq!(&bytes[32..64], &header.history);
        assert_eq!(&bytes[64..96], &header.previous);
        assert_eq!(bytes[96..], Sha256::digest(&bytes[..96])[..]);
        assert!(fixture(7).bytes().is_err());
        assert_eq!(VECTOR, 839_200_000);
        let allocated = IDS * size_of::<Entry>() + LIGHT * SMALL + MAX_BODY + 2 * IO_BUFFER + LARGE;
        assert!(allocated < 90 * 1024 * 1024);
        Ok(())
    }

    #[test]
    fn exact_primary_replica_and_immutable_receipts() -> Result<()> {
        let _guard = SERIAL.lock().expect("journal tests");
        let header = fixture(8);
        let (path, mut primary) = fresh(&header)?;
        assert!(Journal::create(&path.0, header.clone()).is_err());
        assert!(Journal::resume(&path.0, header.clone()).is_err());
        assert_eq!(std::fs::read(&path.0)?, header.bytes()?);
        let slots = [item(499_999), item(7), item(490_000)];
        let frame = primary.append(&slots)?;
        let state = primary.status();
        assert_eq!((state.epoch, state.seq, state.count), (1, 1, 3));
        assert_eq!(state.position, (128 + frame.len()) as u64);
        assert_eq!(frame.len(), 64 + 3 * 80 + 2 * 80_000 + 80 + 32);
        assert_eq!(frame[32..64], header.bytes()?[96..]);
        assert_eq!(frame[frame.len() - 32..], state.hash);
        assert_eq!(state.position, std::fs::metadata(&path.0)?.len());
        let receipt = primary.receipt(7).context("missing committed receipt")?;
        assert_eq!(receipt.position, state.position);
        assert_eq!(receipt.raw, slots[1].raw);
        assert_eq!(
            receipt.compiled,
            Hash::from(Sha256::digest(&slots[1].words))
        );
        assert!(!primary.has(499_998) && !primary.has(500_000));

        // Two heavy payloads arrived in reverse order with a small slot between.
        let mut heavy = [primary.entries[490_000], primary.entries[499_999]];
        let mut ordered = Vec::new();
        let digest = emit_ordered(&mut primary.file, &heavy, &slots[1].words, &mut ordered)?;
        assert_eq!(
            ordered,
            [&slots[1].words[..], &slots[2].words, &slots[0].words].concat()
        );
        assert_eq!(digest, Hash::from(Sha256::digest(&ordered)));
        heavy[1].receipt.compiled[0] ^= 1;
        assert!(emit_ordered(&mut primary.file, &heavy, &[], io::sink()).is_err());

        // Rejection is atomic. Neither an unaffected new member nor a retry is recorded.
        assert!(primary.append(&[item(8), item(7)]).is_err());
        assert!(!primary.has(8));
        assert!(primary.append(&[item(8)]).is_err());
        assert_eq!(primary.status(), state);
        drop(primary);
        let restored = Journal::resume(&path.0, header.clone())?;
        assert_eq!(restored.receipt(7), Some(receipt));
        assert_eq!(restored.status(), state);
        drop(restored);

        let (copy, mut standby) = fresh(&header)?;
        standby.replicate(&frame, state.position)?;
        assert_eq!(std::fs::read(&path.0)?, std::fs::read(&copy.0)?);
        assert_eq!(standby.status(), state);
        assert!(standby.append(&[item(8)]).is_err());
        assert_eq!(standby.status(), state);
        drop(standby);
        let (wrong, mut lagged) = fresh(&header)?;
        assert!(lagged.replicate(&frame, state.position + 1).is_err());
        assert!(lagged.replicate(&frame, state.position).is_err());
        assert_eq!(std::fs::metadata(&wrong.0)?.len(), 128);
        Ok(())
    }

    #[test]
    fn malformed_frames_do_not_pass_even_with_recomputed_outer_hash() -> Result<()> {
        let _guard = SERIAL.lock().expect("journal tests");
        let header = fixture(6);
        let (_path, mut writer) = fresh(&header)?;
        let before = writer.status();
        let frame = writer.append(&[item(2), item(5)])?;
        let blank = [Entry::default(); 6];
        let check = |bytes: &[u8]| inspect(bytes, &header, &before, &blank, Scan::Restore);
        assert!(check(&frame).is_ok());
        for len in 0..frame.len() {
            assert!(check(&frame[..len]).is_err());
        }
        for at in [
            0,
            8,
            12,
            16,
            20,
            24,
            32,
            64 + 4,
            64 + 8,
            64 + 12,
            64 + 48,
            64 + 80,
        ] {
            let mut bad = frame.clone();
            bad[at] ^= 1;
            reseal(&mut bad);
            assert!(check(&bad).is_err(), "accepted corruption at {at}");
        }
        let mut bad = frame.clone();
        bad[24..32].fill(0xff);
        reseal(&mut bad);
        assert!(check(&bad).is_err());
        let mut bad = frame.clone();
        bad[64..68].copy_from_slice(&500_000_u32.to_le_bytes());
        reseal(&mut bad);
        assert!(check(&bad).is_err());
        let mut duplicate = frame.clone();
        duplicate[224..228].copy_from_slice(&2_u32.to_le_bytes());
        reseal(&mut duplicate);
        assert!(check(&duplicate).is_err());
        let mut extra = frame.clone();
        extra.push(0);
        assert!(check(&extra).is_err());
        let mut bad = frame.clone();
        bad[80] ^= 1;
        assert!(check(&bad).is_err());
        // A changed raw hash with a resealed frame cannot satisfy pinned receipts.
        reseal(&mut bad);
        assert!(inspect(&bad, &header, &before, &writer.entries, Scan::Recheck).is_err());
        assert!(
            writer
                .append(&(10..17).map(item).collect::<Vec<_>>())
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn damaged_suffix_wrong_checkpoint_and_early_publication_stop() -> Result<()> {
        let _guard = SERIAL.lock().expect("journal tests");
        let header = fixture(8);
        let (path, mut writer) = fresh(&header)?;
        writer.append(&[item(3)])?;
        let before = writer.status();
        assert!(writer.fence(false).is_err());
        drop(writer);
        for change in 0..5 {
            let mut other = header.clone();
            match change {
                0 => other.history[0] ^= 1,
                1 => other.previous[0] ^= 1,
                2 => other.seed ^= 1,
                3 => other.run ^= 1,
                _ => other.cap = 6,
            }
            assert!(Journal::resume(&path.0, other).is_err());
        }
        let mut writer = Journal::resume(&path.0, header.clone())?;
        assert!(writer.publish([3; DIGEST]).is_err());
        drop(writer);
        let mut writer = Journal::resume(&path.0, header.clone())?;
        assert!(writer.materialize(&path.0).is_err());
        assert_eq!(writer.status(), before);
        drop(writer);

        let mut trailer = OpenOptions::new().append(true).open(&path.0)?;
        trailer.write_all(b"NTF")?;
        trailer.sync_all()?;
        drop(trailer);
        assert!(Journal::resume(&path.0, header).is_err());
        assert_eq!(std::fs::metadata(&path.0)?.len(), before.position + 3);
        Ok(())
    }

    #[test]
    fn both_caps_and_both_recovery_cuts_reject_gaps_and_stale_epochs() -> Result<()> {
        let _guard = SERIAL.lock().expect("journal tests");
        // Synthetic prior positions isolate the fence validator. This does not
        // stand in for an interrupted process or a full persisted replay.
        for cap in [6, 8] {
            let header = fixture(cap);
            for lost in [0, LOST] {
                let count = CUT + lost;
                let end = |n: u32| 128 + u64::from(n) * 160 + u64::from(n.div_ceil(cap)) * 96;
                let mut entries = vec![Entry::default(); count as usize];
                for (index, entry) in entries.iter_mut().enumerate() {
                    let seq = index as u32 / cap + 1;
                    entry.receipt.position = end((seq * cap).min(count));
                    entry.receipt.seq = seq;
                    entry.receipt.epoch = 1;
                }
                let state = Status {
                    position: end(count),
                    seq: count.div_ceil(cap),
                    epoch: 1,
                    count,
                    hash: [0x44; 32],
                    root: None,
                };
                let body = fence_body(&state, lost != 0)?;
                assert_eq!(body.len(), 16 + 4 * lost as usize);
                let mut marker = prefix(&state, FENCE, 0, body.len());
                marker.extend_from_slice(&body);
                seal(&mut marker);
                let next = inspect(&marker, &header, &state, &entries, Scan::Restore)?.next;
                assert_eq!(
                    (next.seq, next.epoch, next.count),
                    (state.seq + 1, 2, count)
                );
                for at in [
                    12,
                    20,
                    PREFIX,
                    PREFIX + 8,
                    PREFIX + 12,
                    PREFIX + body.len() - 1,
                ] {
                    let mut bad = marker.clone();
                    bad[at] ^= 1;
                    reseal(&mut bad);
                    assert!(inspect(&bad, &header, &state, &entries, Scan::Restore).is_err());
                }
                if lost != 0 {
                    entries.swap(0, CUT as usize);
                    assert!(inspect(&marker, &header, &state, &entries, Scan::Restore).is_err());
                    entries.swap(0, CUT as usize);
                }
                entries[42] = Entry::default();
                assert!(inspect(&marker, &header, &state, &entries, Scan::Restore).is_err());
                let mut repeated = prefix(&next, FENCE, 0, body.len());
                repeated.extend_from_slice(&body);
                seal(&mut repeated);
                assert!(inspect(&repeated, &header, &next, &entries, Scan::Restore).is_err());
                let mut stale = prefix(&next, ACCEPT, 1, 0);
                stale[12..16].copy_from_slice(&1_u32.to_le_bytes());
                seal(&mut stale);
                let rejected = inspect(&stale, &header, &next, &entries, Scan::Restore)
                    .err()
                    .context("accepted stale epoch")?;
                assert!(rejected.to_string().contains("epoch"));
            }
        }
        Ok(())
    }
}
