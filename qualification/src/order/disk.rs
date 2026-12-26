//! Each journal is locked for the lifetime of its process. No side files, compaction,
//! truncation or silent recovery. An incomplete frame makes the store unverified.
use super::*;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const DISK_LIMIT: u64 = 32 * 1024 * 1024;
const TRANSACTIONS: usize = 8192;

fn node(path: &str, directory: bool) -> Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e).context("FILE_METADATA"),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(meta.file_attributes() & 0x400 == 0, "REPARSE_REFUSED");
    }
    ensure!(
        !meta.is_symlink()
            && if directory {
                meta.is_dir()
            } else {
                meta.is_file()
            },
        "WRONG_FILE_TYPE"
    );
    Ok(true)
}

fn read_small(path: &str, max: u64) -> Result<Vec<u8>> {
    ensure!(node(path, false)?, "MISSING_FILE");
    let mut out = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut out)?;
    ensure!(out.len() as u64 <= max, "FILE_LIMIT");
    Ok(out)
}
pub(super) fn role() -> Result<String> {
    ensure!(node("data", true)? && node("inputs", true)?, "MISSING_DIR");
    let bytes = read_small("inputs/order-role.txt", 32)?;
    let role = std::str::from_utf8(&bytes)?.trim_end_matches(['\n', '\r']);
    ensure!(matches!(role, P | W | S), "ROLE");
    Ok(role.to_string())
}
pub(super) fn file_input() -> Result<Vec<u8>> {
    let input = read_small("inputs/FILE-F8.bin", 64)?;
    ensure!(input == b"FILE-F8", "INPUT_IDENTITY");
    Ok(input)
}
pub(super) fn initial(scope: &Scope) -> Vec<&'static str> {
    let mut ids = vec!["E0", "H0"];
    match scope.profile.as_str() {
        "retention" => ids.extend(["F@1", "O@1", "O@2", "Q@1", "D@1", "V20", "V21"]),
        "team" | "local" => ids.extend(["V5", "V6", "Z"]),
        _ => (),
    }
    ids
}
fn expected(name: &str) -> Result<&[u8]> {
    match name {
        "F8" => Ok(b"FILE-F8"),
        "H0" | "H1" | "Hx" | "H2" | "E0" | "Z" | "V5" | "V6" | "F@1" | "O@1" | "O@2" | "Q@1"
        | "D@1" | "V20" | "V21" => Ok(name.as_bytes()),
        _ => bail!("UNKNOWN_BLOB"),
    }
}
pub(super) fn path(name: &str) -> Result<String> {
    expected(name)?;
    Ok(format!("data/blob_{name}.dat"))
}
pub(super) fn actual(name: &str) -> Result<Option<Vec<u8>>> {
    let path = path(name)?;
    let reference = expected(name)?;
    if !node(&path, false)? || fs::metadata(&path)?.len() != reference.len() as u64 {
        return Ok(None);
    }
    let data = read_small(&path, 64)?;
    Ok((data == reference).then_some(data))
}
pub(super) fn verify(name: &str) -> Result<bool> {
    Ok(actual(name)?.is_some())
}
/// Exclusive repair uses only bytes read by the peer. Never replace a conflicting copy.
pub(super) fn install(name: &str, data: &[u8]) -> Result<()> {
    ensure!(data == expected(name)?, "REPLICA_CONTENT");
    let path = path(name)?;
    if !node(&path, false)? {
        let mut file = File::create_new(&path)?;
        file.write_all(data)?;
        file.sync_all()?;
    }
    ensure!(actual(name)?.as_deref() == Some(data), "REPLICA_CONFLICT");
    Ok(())
}
pub(super) fn audit_exists() -> Result<bool> {
    node("data/v5-loss.log", false)
}
pub(super) fn descriptor(name: &str) -> Result<V> {
    let buf = expected(name)?;
    Ok(json!({"id":name,"length":buf.len(),"sha256":sha(buf),"placement":path(name)?}))
}
pub(super) fn create(name: &str) -> Result<()> {
    let path = path(name)?;
    if !node(&path, false)? {
        let mut file = File::create_new(&path)?;
        file.write_all(expected(name)?)?;
        file.sync_all()?;
    }
    ensure!(verify(name)?, "OBJECT_MISMATCH");
    Ok(())
}
pub(super) fn objects(cmd: &V) -> Result<V> {
    let ids = match s(cmd, "kind")? {
        "head" => vec![s(cmd, "id")?],
        "assign" | "consume" => vec!["F8"],
        "pin" | "hold" => vec![s(cmd, "id")?],
        _ => Vec::new(),
    };
    Ok(V::Array(
        ids.into_iter().map(descriptor).collect::<Result<_>>()?,
    ))
}
/// Only a first synthetic publication may create its bytes here. A reference,
/// retry, successor assignment or covered version must find the existing file.
fn can_generate(name: &str, cmd: &V, required: &BTreeSet<String>) -> bool {
    if required.contains(name) {
        return false;
    }
    match name {
        "H1" | "Hx" | "H2" => cmd["kind"] == "head" && cmd["id"] == name,
        "F8" => cmd["kind"] == "assign" && cmd["generation"] == 1,
        _ => false,
    }
}
pub(super) fn place(objects: &V, publication: Option<(&V, &BTreeSet<String>)>) -> Result<()> {
    for item in objects.as_array().context("OBJECT_LIST")? {
        let name = s(item, "id")?;
        ensure!(item == &descriptor(name)?, "OBJECT_MISMATCH");
        if publication.is_some_and(|(cmd, required)| can_generate(name, cmd, required)) {
            create(name)?;
        } else {
            ensure!(verify(name)?, "MISSING_OBJECT");
        }
    }
    Ok(())
}
fn header(scope: &Scope, role: &str) -> Result<Vec<u8>> {
    let mut buf = bytes(&seal(
        json!({"type":"order-v1","scope":scope,"role":role,"epoch":7,
        "genesis":scope.genesis()?,"base":BASE}),
        "stamp",
    )?)?;
    ensure!(buf.len() < BASE as usize, "HEADER_LIMIT");
    buf.resize(BASE as usize - 1, b' ');
    buf.push(b'\n');
    Ok(buf)
}

pub(super) struct Log {
    file: File,
    pub scope: Scope,
    pub end: u64,
    pub last: String,
    count: usize,
    faulted: bool,
}
impl Log {
    pub fn open(
        role: &str,
        create: Option<Scope>,
        restoring: bool,
    ) -> Result<(Self, Vec<V>, bool)> {
        let path = match role {
            P => "data/catalog.log",
            W => "data/checkpoint.log",
            S => "data/transport.log",
            repair::AUDIT => "data/v5-loss.log",
            _ => bail!("ROLE"),
        };
        let existing = node(path, false)?;
        ensure!(existing || create.is_some(), "NO_JOURNAL");
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(!existing)
            .open(Path::new(path))?;
        file.try_lock()
            .map_err(|_| anyhow::anyhow!("JOURNAL_BUSY"))?;
        if !existing {
            let scope = create.as_ref().context("MISSING_HEADER")?;
            if !restoring && matches!(role, P | W) {
                for name in initial(scope) {
                    create_blob(name)?;
                }
            }
            file.write_all(&header(scope, role)?)?;
            file.sync_all()?;
        }
        let (log, events) = Self::decode(file, role, create)?;
        Ok((log, events, !existing))
    }
    /// Read-only application sessions never acquire a writable journal or create
    /// an audit file. A missing or busy read during append fails conservatively.
    pub fn read_audit(scope: &Scope) -> Result<Option<(String, Vec<V>)>> {
        if !audit_exists()? {
            return Ok(None);
        }
        let file = File::open("data/v5-loss.log")?;
        let (log, events) = Self::decode(file, repair::AUDIT, Some(scope.clone()))?;
        ensure!(!events.is_empty(), "LOSS_LOG");
        Ok(Some((log.last, events)))
    }
    fn decode(mut file: File, role: &str, create: Option<Scope>) -> Result<(Self, Vec<V>)> {
        ensure!(
            (BASE..=DISK_LIMIT).contains(&file.metadata()?.len()),
            "JOURNAL_LENGTH"
        );
        file.seek(SeekFrom::Start(0))?;
        let mut buf = Vec::new();
        (&mut file).take(DISK_LIMIT + 1).read_to_end(&mut buf)?;
        ensure!(
            buf.len() as u64 == file.metadata()?.len() && buf.len() >= BASE as usize,
            "JOURNAL_CHANGED"
        );
        let first = &buf[..BASE as usize];
        let value: V = serde_json::from_slice(first).context("DAMAGED_HEADER")?;
        let scope = Scope::parse(&value["scope"])?;
        ensure!(
            first == header(&scope, role)? && create.as_ref().is_none_or(|c| *c == scope),
            "HEADER_MISMATCH"
        );
        let mut log = Self {
            last: scope.genesis()?,
            end: BASE,
            file,
            scope,
            count: 0,
            faulted: false,
        };
        let mut events = Vec::new();
        for row in buf[BASE as usize..].split_inclusive(|b| *b == b'\n') {
            ensure!(
                row.len() <= MAX_RECORD
                    && row.last() == Some(&b'\n')
                    && events.len() < TRANSACTIONS,
                "DAMAGED_TAIL"
            );
            let value: V = serde_json::from_slice(row).context("DAMAGED_RECORD")?;
            ensure!(
                bytes(&value)? == row[..row.len() - 1],
                "NONCANONICAL_RECORD"
            );
            log.validate(&value, row.len())?;
            log.advance(&value)?;
            events.push(value);
        }
        Ok((log, events))
    }
    fn validate(&self, event: &V, length: usize) -> Result<()> {
        check(event, "marker")?;
        ensure!(
            event["prev"] == self.last
                && event["begin"] == self.end
                && event["end"] == self.end + length as u64,
            "MISSING_PREDECESSOR"
        );
        Ok(())
    }
    fn advance(&mut self, event: &V) -> Result<()> {
        self.last = s(event, "marker")?.into();
        self.end = n(event, "end")?;
        self.count += 1;
        Ok(())
    }
    pub fn event(&self, data: V) -> Result<V> {
        Self::frame(self.end, &self.last, data)
    }
    pub(super) fn frame(begin: u64, previous: &str, mut data: V) -> Result<V> {
        data["begin"] = json!(begin);
        data["prev"] = json!(previous);
        data["marker"] = json!(EMPTY);
        data["end"] = json!(begin);
        for _ in 0..4 {
            let end = begin + bytes(&data)?.len() as u64 + 1;
            if data["end"] == end {
                data.as_object_mut().context("EVENT")?.remove("marker");
                return seal(data, "marker");
            }
            data["end"] = json!(end);
        }
        bail!("POSITION_OVERFLOW")
    }
    pub fn unchanged(&self) -> Result<()> {
        ensure!(
            !self.faulted && self.file.metadata()?.len() == self.end,
            "JOURNAL_CHANGED"
        );
        Ok(())
    }
    pub fn require_frames(&self, frames: usize) -> Result<()> {
        ensure!(fits(self.count, self.end, frames), "SETTLEMENT_SPACE");
        Ok(())
    }
    pub fn append(&mut self, event: &V) -> Result<()> {
        self.unchanged()?;
        let mut buf = bytes(event)?;
        buf.push(b'\n');
        ensure!(
            buf.len() <= MAX_RECORD
                && self.count < TRANSACTIONS
                && self.end + buf.len() as u64 <= DISK_LIMIT,
            "JOURNAL_FULL"
        );
        self.validate(event, buf.len())?;
        self.faulted = true;
        self.file.seek(SeekFrom::Start(self.end))?;
        self.file.write_all(&buf)?;
        self.file.sync_all()?;
        ensure!(
            self.file.metadata()?.len() == n(event, "end")?,
            "END_MISMATCH"
        );
        self.file.seek(SeekFrom::Start(self.end))?;
        let mut readback = vec![0; buf.len()];
        self.file.read_exact(&mut readback)?;
        ensure!(readback == buf, "DURABILITY_READBACK");
        self.advance(event)?;
        self.faulted = false;
        Ok(())
    }
}

// A bound on the future encoded sizes, not an estimate from past averages.
fn fits(used: usize, end: u64, frames: usize) -> bool {
    frames <= TRANSACTIONS.saturating_sub(used)
        && frames as u64 <= DISK_LIMIT.saturating_sub(end) / MAX_RECORD as u64
}

fn create_blob(name: &str) -> Result<()> {
    create(name)
}

#[cfg(test)]
mod obligation_tests {
    use super::*;
    #[test]
    fn settlement_requires_both_remaining_slots_and_bytes() {
        let end = DISK_LIMIT - 9 * MAX_RECORD as u64;
        assert!(fits(TRANSACTIONS - 9, end, 9));
        assert!(!fits(TRANSACTIONS - 8, end, 9));
        assert!(!fits(TRANSACTIONS - 9, end + 1, 9));
        // A reserve and an observation alone cannot certify room for cover.
        assert!(!fits(8190, BASE, 3));
    }

    #[test]
    fn only_a_genuine_first_publication_can_create_material() {
        let mut required = BTreeSet::new();
        let assign = json!({"kind":"assign","generation":1});
        let head = json!({"kind":"head","id":"H1"});
        assert!(can_generate("F8", &assign, &required));
        assert!(can_generate("H1", &head, &required));
        assert!(!can_generate("H2", &head, &required));
        assert!(!can_generate(
            "F8",
            &json!({"kind":"assign","generation":2}),
            &required
        ));
        assert!(!can_generate(
            "F8",
            &json!({"kind":"consume","generation":1}),
            &required
        ));
        assert!(!can_generate(
            "V5",
            &json!({"kind":"pin","id":"V5"}),
            &required
        ));
        required.extend(["H1".to_owned(), "F8".to_owned()]);
        assert!(!can_generate("H1", &head, &required));
        assert!(!can_generate("F8", &assign, &required));
    }
}
