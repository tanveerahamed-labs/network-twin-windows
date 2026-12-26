//! Local attempt receipts for budget1. A restart always evaluates from zero.
//! Checksums detect corruption. They cannot authenticate a rewritten file or
//! detect rollback to a previously valid prefix without an external witness.
use crate::{
    input,
    ordered::{self, Progress, Status},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::Path,
};
use twin_core::{Audience, CONFIG, CUTOFF, EVENT, Inputs, MAX_ROWS, VERSION, digest};

const LIMIT: usize = 2 * 1024 * 1024;
const FRAME: usize = 2048;
const STRIDE: u64 = 128;

pub(crate) struct Plan<'a> {
    /// Digest of the already admitted source selection or canonical manifest.
    pub identity: &'a str,
    pub case: u16,
    pub scope: Audience,
    pub derived: bool,
    pub workers: usize,
    pub budget: u64,
    pub inputs: &'a Inputs,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
struct Header {
    format: u8,
    version: String,
    identity: String,
    case: u16,
    scope: Audience,
    derived: bool,
    cutoff: u32,
    config: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    event: Option<u32>,
    schedule: String,
    total: u64,
    workers: usize,
    budget: u64,
    replay_of: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Line {
    progress: Progress,
    previous: String,
}

#[derive(Serialize, Deserialize)]
struct Sealed<T> {
    #[serde(flatten)]
    data: T,
    checksum: String,
}

fn hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn encode(data: &impl Serialize) -> Result<Vec<u8>> {
    let checksum = digest(&serde_json::to_vec(data)?);
    let row = serde_json::to_vec(&Sealed { data, checksum })?;
    ensure!(row.len() < FRAME, "journal record limit");
    Ok(row)
}

fn decode<T: DeserializeOwned + Serialize>(bytes: &[u8]) -> Result<T> {
    ensure!(bytes.len() < FRAME, "oversized journal record");
    let sealed: Sealed<T> =
        serde_json::from_slice(bytes).map_err(|_| anyhow::anyhow!("invalid journal record"))?;
    // Also reject extra fields, omitted nulls, duplicate keys and noncanonical bytes.
    ensure!(encode(&sealed.data)? == bytes, "journal integrity failure");
    Ok(sealed.data)
}

// Retain only the original ordinals (at most 100,000 u32s), never facts,
// file locators or a second copy of the source. Gaps in ordinals are legal.
#[derive(Serialize)]
struct Slot {
    name: String,
    counts: Option<[u32; 7]>,
    ordinals: Vec<u32>,
}

struct Schedule {
    slots: Vec<Slot>,
    input_units: u64,
    fields: &'static [&'static str],
}

impl Schedule {
    fn prepare(plan: Plan<'_>) -> Result<(Self, Header)> {
        ensure!(hash(plan.identity), "invalid attempt identity");
        ensure!(matches!(plan.workers, 1 | 4 | 16), "invalid worker profile");
        let roles = plan.scope.roles();
        ensure!(
            plan.inputs.keys().all(|r| roles.contains(r)),
            "input outside scope"
        );
        let mut slots = Vec::with_capacity(roles.len());
        let mut input_units = roles.len() as u64;
        let mut received = 0u64;
        for &role in roles {
            let mut slot = Slot {
                name: role.id().into(),
                counts: None,
                ordinals: vec![],
            };
            if let Some(sheet) = plan.inputs.get(&role) {
                received += u64::from(sheet.counts.received);
                ensure!(
                    received <= MAX_ROWS as u64
                        && sheet.role == role
                        && sheet.counts.balanced()
                        && sheet.counts.admitted as usize == sheet.rows.len()
                        && (sheet.unbound.is_none() || sheet.rows.is_empty()),
                    "invalid attempt ledger"
                );
                slot.counts = Some(sheet.counts.list());
                slot.ordinals.reserve(sheet.rows.len());
                for row in &sheet.rows {
                    ensure!(
                        row.ordinal > slot.ordinals.last().copied().unwrap_or(0)
                            && row.ordinal <= sheet.counts.received,
                        "invalid original ordinal"
                    );
                    slot.ordinals.push(row.ordinal);
                }
                input_units += slot.ordinals.len() as u64;
            }
            slots.push(slot);
        }
        let fields = ordered::fields(plan.scope);
        let header = Header {
            format: 2,
            version: VERSION.into(),
            identity: plan.identity.into(),
            case: plan.case,
            scope: plan.scope,
            derived: plan.derived,
            cutoff: CUTOFF,
            config: CONFIG,
            event: (plan.scope == Audience::Full).then_some(EVENT),
            schedule: digest(&serde_json::to_vec(&slots)?),
            total: input_units + fields.len() as u64,
            workers: plan.workers,
            budget: plan.budget,
            replay_of: None,
        };
        Ok((
            Self {
                slots,
                input_units,
                fields,
            },
            header,
        ))
    }

    fn next(&self, prefix: u64) -> (u64, Option<String>) {
        let mut offset = prefix;
        for (i, slot) in self.slots.iter().enumerate() {
            if offset == 0 {
                return (i as u64, Some(slot.name.clone()));
            }
            offset -= 1;
            if let Some(n) = slot.ordinals.get(offset as usize) {
                return (i as u64 + 1, Some(format!("{}-{n}", slot.name)));
            }
            offset -= slot.ordinals.len() as u64;
        }
        (
            self.slots.len() as u64,
            self.fields.get(offset as usize).map(|s| (*s).to_owned()),
        )
    }

    // Persist every small-case step, the first 20, at most 128 units apart
    // thereafter, the evaluation boundary, every field and every interruption.
    fn checkpoint_after(&self, n: u64) -> u64 {
        if n < 20 || n >= self.input_units || self.input_units + self.fields.len() as u64 <= STRIDE
        {
            n + 1
        } else {
            ((n / STRIDE + 1) * STRIDE).min(self.input_units)
        }
    }
}

#[derive(Default)]
struct Cursor {
    prefix: u64,
    participants: usize,
    peak: usize,
    terminal: bool,
}

impl Cursor {
    fn accept(&mut self, h: &Header, s: &Schedule, p: &Progress, through: u64) -> Result<()> {
        ensure!(
            !self.terminal
                && p.derived == h.derived
                && p.total == h.total
                && (self.prefix..=through).contains(&p.prefix)
                && p.prefix <= h.total.min(h.budget),
            "unexpected attempt prefix"
        );
        let committed = p.prefix.min(s.input_units);
        let (slots, next) = s.next(p.prefix);
        ensure!(
            p.role_slots == slots && p.rows_verified == committed - slots && p.next_unit == next,
            "attempt does not match ordered units"
        );
        let participating = p.workers_participating;
        ensure!(
            p.workers_started <= h.workers
                && (h.budget != 0 || p.workers_started == 0)
                && (participating == 0 || p.workers_started == h.workers)
                && participating >= self.participants.max(h.workers.min(committed as usize))
                && participating <= h.workers.min(s.input_units.min(h.budget) as usize)
                && p.peak_active >= self.peak
                && p.peak_active <= participating.min(ordered::ACTIVE)
                && (p.peak_active == 0) == (participating == 0),
            "inconsistent attempt counters"
        );
        let complete = p.status == Status::Complete;
        ensure!(
            match p.status {
                Status::Running => p.prefix == through && p.prefix < h.total.min(h.budget),
                Status::Exhausted => p.prefix == h.budget && p.prefix < h.total,
                Status::Cancelled => true,
                Status::Complete => p.prefix == h.total,
            } && match &p.completed_digest {
                Some(d) => complete && hash(d),
                None => !complete,
            },
            "invalid terminal receipt"
        );
        self.prefix = p.prefix;
        self.participants = participating;
        self.peak = p.peak_active;
        self.terminal = p.status != Status::Running;
        Ok(())
    }
}

fn validate(bytes: &[u8], new: &Header, schedule: &Schedule) -> Result<String> {
    ensure!(bytes.len() <= LIMIT, "journal limit");
    let end = bytes
        .iter()
        .rposition(|&b| b == b'\n')
        .context("no durable attempt header")?;
    let mut records = bytes[..end].split(|&b| b == b'\n');
    let first = records.next().context("missing attempt header")?;
    let old: Header = decode(first)?;
    let expected = Header {
        workers: old.workers,
        budget: old.budget,
        replay_of: old.replay_of.clone(),
        ..new.clone()
    };
    ensure!(
        old == expected
            && matches!(old.workers, 1 | 4 | 16)
            && old.replay_of.as_deref().is_none_or(hash),
        "restart requires the identical admitted plan"
    );
    let mut cursor = Cursor::default();
    let mut previous = digest(first);
    let mut check = |raw: &[u8], cursor: &mut Cursor| -> Result<()> {
        let line: Line = decode(raw)?;
        ensure!(
            line.previous == previous && line.progress.status != Status::Complete,
            "broken chain or completed predecessor"
        );
        cursor.accept(
            &old,
            schedule,
            &line.progress,
            schedule.checkpoint_after(cursor.prefix),
        )?;
        previous = digest(raw);
        Ok(())
    };
    for raw in records {
        check(raw, &mut cursor)?;
    }
    let tail = &bytes[end + 1..];
    if !tail.is_empty() {
        // Only an interrupted final frame can lack LF. Never ignore a
        // malformed committed line or discard a parseable completion.
        let start = br#"{"progress":{"workers_started":"#;
        ensure!(
            !cursor.terminal
                && tail.len() < FRAME
                && (start.starts_with(tail) || tail.starts_with(start)),
            "invalid journal tail"
        );
        match serde_json::from_slice::<Sealed<Line>>(tail) {
            Ok(_) => check(tail, &mut cursor)?,
            Err(e) => ensure!(e.is_eof(), "invalid journal tail"),
        }
    }
    Ok(digest(&bytes[..=end]))
}

pub(crate) struct Journal {
    file: File,
    _dir: input::Dir,
    header: Header,
    schedule: Schedule,
    cursor: Cursor,
    previous: String,
    length: u64,
    failed: bool,
}

fn append(file: &mut File, length: &mut u64, mut row: Vec<u8>) -> Result<String> {
    let previous = digest(&row);
    row.push(b'\n');
    let end = *length + row.len() as u64;
    ensure!(
        file.metadata()?.len() == *length && end <= LIMIT as u64,
        "invalid journal length"
    );
    file.write_all(&row)?;
    file.sync_all()?;
    *length = end;
    Ok(previous)
}

impl Journal {
    /// The caller checks disjointness with source directories before creation.
    pub(crate) fn begin(path: &Path, resume: Option<&Path>, plan: Plan<'_>) -> Result<Self> {
        let (schedule, mut header) = Schedule::prepare(plan)?;
        if let Some(old) = resume {
            let (dir, name) = input::safe_file_location(old)?;
            let bytes = input::read_pinned(&dir.open_file(&name)?, LIMIT)?;
            header.replay_of = Some(validate(&bytes, &header, &schedule)?);
        }
        let (dir, name) = input::output_location(path)?;
        ensure!(name.ends_with(".jsonl"), "use a fresh .jsonl attempt file");
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Permit observers that share our write handle, never another writer.
            options.share_mode(1);
        }
        let mut file = options.open(dir.path.join(name))?;
        let mut length = 0;
        let previous = append(&mut file, &mut length, encode(&header)?)?;
        #[cfg(unix)]
        File::open(&dir.path)?.sync_all()?;
        Ok(Self {
            file,
            _dir: dir,
            header,
            schedule,
            cursor: Cursor::default(),
            previous,
            length,
            failed: false,
        })
    }

    /// Confirm both independent cursors before fencing the input boundary.
    pub(crate) fn cancel_during_replay(
        &mut self,
        at: &Progress,
        replay_prefix: u64,
        next: &str,
    ) -> Result<()> {
        ensure!(
            at.status == Status::Cancelled
                && at.prefix == self.schedule.input_units
                && at.completed_digest.is_none()
                && replay_prefix < at.prefix
                && self.schedule.next(replay_prefix).1.as_deref() == Some(next),
            "cancellation outside validated replay position"
        );
        self.record(at)
    }

    /// Pass every ordered callback except Complete. Submit that last receipt
    /// exactly once after validation and the caller's final cancellation check.
    pub(crate) fn record(&mut self, p: &Progress) -> Result<()> {
        ensure!(!self.failed, "attempt journal already failed");
        // Any error poisons this handle, including an ambiguous sync failure.
        self.failed = true;
        let next = self.cursor.prefix + 1;
        let persist = p.status != Status::Running
            || p.prefix == self.schedule.checkpoint_after(self.cursor.prefix);
        self.cursor.accept(&self.header, &self.schedule, p, next)?;
        if persist {
            let row = encode(&Line {
                progress: p.clone(),
                previous: self.previous.clone(),
            })?;
            self.previous = append(&mut self.file, &mut self.length, row)?;
        }
        self.failed = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::atomic::AtomicBool};

    fn plan<'a>(identity: &'a str, inputs: &'a Inputs, workers: usize, budget: u64) -> Plan<'a> {
        Plan {
            identity,
            case: 10,
            scope: Audience::Limited,
            derived: false,
            workers,
            budget,
            inputs,
        }
    }

    fn step(n: u64) -> Progress {
        Progress {
            workers_started: 1,
            workers_participating: 1,
            peak_active: 1,
            derived: false,
            role_slots: n.min(2),
            rows_verified: 0,
            prefix: n,
            total: 4,
            next_unit: ["i1", "l1", "listener", "members"]
                .get(n as usize)
                .map(|s| (*s).into()),
            completed_digest: (n == 4).then(|| digest(b"complete")),
            status: if n == 4 {
                Status::Complete
            } else {
                Status::Running
            },
        }
    }

    fn commit(bytes: &mut Vec<u8>, frame: &[u8]) -> String {
        bytes.extend_from_slice(frame);
        bytes.push(b'\n');
        digest(frame)
    }

    #[test]
    fn corruption_and_resealed_impossible_progress_are_both_refused() -> Result<()> {
        let (s, h) = Schedule::prepare(plan(&digest(b"a"), &Inputs::new(), 1, u64::MAX))?;
        let mut base = vec![];
        let previous = commit(&mut base, &encode(&h)?);
        let mut row = Line {
            progress: step(1),
            previous,
        };
        let mut frame = encode(&row)?;
        let mut good = base.clone();
        commit(&mut good, &frame);
        assert_eq!(validate(&good, &h, &s)?, digest(&good));
        let last = frame.len() - 3;
        frame[last] = if frame[last] == b'0' { b'1' } else { b'0' };
        let mut bad = base.clone();
        commit(&mut bad, &frame);
        assert!(validate(&bad, &h, &s).is_err());
        for alter in [
            (|p: &mut Progress| p.next_unit = Some("members".into())) as fn(&mut Progress),
            |p| p.total += 1,
            |p| p.role_slots = 0,
            |p| p.rows_verified += 1,
            |p| p.workers_participating = 0,
            |p| p.workers_started = 4,
            |p| p.peak_active = 2,
            |p| p.status = Status::Exhausted,
            |p| p.completed_digest = Some(digest(b"early")),
            |p| *p = step(2),
        ] {
            row.progress = step(1);
            alter(&mut row.progress);
            let mut bad = base.clone();
            commit(&mut bad, &encode(&row)?);
            assert!(validate(&bad, &h, &s).is_err());
        }
        assert!(serde_json::to_value(&h)?.get("event").is_none());
        for old in [
            Header {
                cutoff: h.cutoff + 1,
                ..h.clone()
            },
            Header {
                config: h.config + 1,
                ..h.clone()
            },
            Header {
                event: Some(EVENT),
                ..h.clone()
            },
            Header {
                case: 1,
                ..h.clone()
            },
            Header {
                scope: Audience::Full,
                ..h.clone()
            },
            Header {
                derived: true,
                ..h.clone()
            },
            Header {
                schedule: digest(b"different"),
                ..h.clone()
            },
            Header {
                workers: 3,
                ..h.clone()
            },
        ] {
            let mut bad = vec![];
            commit(&mut bad, &encode(&old)?);
            assert!(validate(&bad, &h, &s).is_err());
        }
        Ok(())
    }

    #[test]
    fn zero_budget_and_pre_start_cancellation_have_no_workers() -> Result<()> {
        for (budget, cancelled) in [(0, false), (0, true), (7, true)] {
            let inputs = Inputs::new();
            let (s, h) = Schedule::prepare(plan(&digest(b"a"), &inputs, 16, budget))?;
            let mut cursor = Cursor::default();
            let verification = ordered::verify(
                &inputs,
                h.scope,
                16,
                budget,
                &AtomicBool::new(cancelled),
                |p| cursor.accept(&h, &s, p, 1),
            )?;
            let p = verification.progress();
            assert_eq!(
                p.status,
                if cancelled {
                    Status::Cancelled
                } else {
                    Status::Exhausted
                }
            );
            assert_eq!((p.workers_started, p.prefix), (0, 0));
            assert!(cursor.terminal);
        }
        Ok(())
    }

    #[test]
    fn every_torn_offset_preserves_only_the_last_committed_prefix() -> Result<()> {
        let (s, h) = Schedule::prepare(plan(&digest(b"a"), &Inputs::new(), 1, 4))?;
        let mut bytes = vec![];
        let first = commit(&mut bytes, &encode(&h)?);
        let previous = commit(
            &mut bytes,
            &encode(&Line {
                progress: step(1),
                previous: first,
            })?,
        );
        let expected = digest(&bytes);
        let row = encode(&Line {
            progress: step(2),
            previous,
        })?;
        let cut = bytes.len();
        bytes.extend_from_slice(&row);
        for end in cut..=bytes.len() {
            assert_eq!(validate(&bytes[..end], &h, &s)?, expected);
        }
        bytes.truncate(cut);
        bytes.extend_from_slice(b"bad tail");
        assert!(validate(&bytes, &h, &s).is_err());
        bytes.push(b'\n');
        assert!(validate(&bytes, &h, &s).is_err());
        Ok(())
    }

    #[test]
    fn late_cancellation_is_partial_and_terminal() -> Result<()> {
        let (s, h) = Schedule::prepare(plan(&digest(b"a"), &Inputs::new(), 1, 4))?;
        let mut bytes = vec![];
        let mut previous = commit(&mut bytes, &encode(&h)?);
        for n in 1..4 {
            previous = commit(
                &mut bytes,
                &encode(&Line {
                    progress: step(n),
                    previous,
                })?,
            );
        }
        let mut done = bytes.clone();
        commit(
            &mut done,
            &encode(&Line {
                progress: step(4),
                previous: previous.clone(),
            })?,
        );
        assert!(validate(&done, &h, &s).is_err());
        let progress = Progress {
            status: Status::Cancelled,
            completed_digest: None,
            ..step(4)
        };
        let last = commit(&mut bytes, &encode(&Line { progress, previous })?);
        assert_eq!(validate(&bytes, &h, &s)?, digest(&bytes));
        commit(
            &mut bytes,
            &encode(&Line {
                progress: step(4),
                previous: last,
            })?,
        );
        assert!(validate(&bytes, &h, &s).is_err());
        Ok(())
    }

    #[test]
    fn saved_scale_refuses_attempt_journal() -> Result<()> {
        let inputs = Inputs::new();
        let root = digest(b"immutable selection");
        crate::scale_io::tests::refuses_saved_scale(|dir| {
            Journal::begin(&dir.join("attempt.jsonl"), None, plan(&root, &inputs, 1, 4))
        })
    }

    #[test]
    fn restart_changes_physical_profile_but_never_inherits_work() -> Result<()> {
        let path = crate::input::private_temp().join(format!(
            "twin-journal-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let (parent, name) = input::safe_file_location(&path)?;
        let dir = parent.path.join(name);
        fs::create_dir(&dir)?;
        let a = dir.join("a.jsonl");
        let b = dir.join("b.jsonl");
        let inputs = Inputs::new();
        let root = digest(b"immutable selection");
        let mut journal = Journal::begin(&a, None, plan(&root, &inputs, 4, 1))?;
        let result = ordered::verify(
            &inputs,
            Audience::Limited,
            4,
            1,
            &AtomicBool::new(false),
            |p| journal.record(p),
        )?;
        assert_eq!(result.progress().status, Status::Exhausted);
        assert!(journal.record(result.progress()).is_err());
        drop(journal);
        let original = fs::read(&a)?;
        assert!(Journal::begin(&b, Some(&a), plan(&digest(b"other"), &inputs, 1, 4)).is_err());
        assert!(!b.exists());
        let mut retry = Journal::begin(&b, Some(&a), plan(&root, &inputs, 1, 4))?;
        assert_eq!(retry.header.replay_of, Some(digest(&original)));
        assert_eq!(retry.cursor.prefix, 0);
        for n in 1..=4 {
            retry.record(&step(n))?;
        }
        assert!(retry.record(&step(4)).is_err());
        drop(retry);
        assert_eq!(fs::read(&a)?, original);
        assert!(Journal::begin(&a, None, plan(&root, &inputs, 1, 4)).is_err());
        assert!(
            Journal::begin(&dir.join("c.jsonl"), Some(&b), plan(&root, &inputs, 1, 4)).is_err()
        );
        fs::remove_file(a)?;
        fs::remove_file(b)?;
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn gaps_and_maximum_storage_are_bounded() {
        let mut schedule = Schedule {
            slots: vec![
                Slot {
                    name: "i1".into(),
                    counts: None,
                    ordinals: vec![1, 4],
                },
                Slot {
                    name: "l1".into(),
                    counts: None,
                    ordinals: vec![],
                },
            ],
            input_units: 4,
            fields: ordered::fields(Audience::Limited),
        };
        assert_eq!(schedule.next(2), (1, Some("i1-4".into())));
        assert_eq!(schedule.next(3), (1, Some("l1".into())));
        assert_eq!(schedule.next(4), (2, Some("listener".into())));
        schedule.input_units = MAX_ROWS as u64 + 6;
        schedule.fields = ordered::fields(Audience::Full);
        let mut prefix = 0;
        let mut upper = 2 * FRAME; // header and optional cancellation at the same prefix
        while prefix < schedule.input_units + schedule.fields.len() as u64 {
            let next = schedule.checkpoint_after(prefix);
            assert!((1..=STRIDE).contains(&(next - prefix)));
            prefix = next;
            upper += FRAME;
        }
        assert!(upper < LIMIT);
    }
}
