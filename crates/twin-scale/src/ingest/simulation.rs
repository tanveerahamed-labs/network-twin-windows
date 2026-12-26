use super::{Fault, Grade, Input, Profile, Result, Study, ensure};
use sha2::{Digest, Sha256};

const S: u64 = 1_000_000;
const BURST: u64 = 3_300 * S;
const CUT: u64 = 3_600 * S;
const ACTIVE: u64 = CUT - 10 * S;
const ROOT_DUE: u64 = 4_500 * S;
const FLUSH: u64 = 75_000;
const FIRST_LATE: usize = 375_000;
const FIRST_HEAVY: usize = 490_000;
const TOTAL: usize = 500_000;
const TOTAL_BYTES: u64 = 52_441_520_000;
const TOTAL_ROWS: u64 = 209_800_000;
const LATE_BYTES: u64 = 35_587_880_000;
const LATE_ROWS: u64 = 202_300_000;
const DAYS: u64 = 30;
const HISTORY: u64 = DAYS * TOTAL as u64;

#[derive(Clone, Copy)]
struct Item {
    id: usize,
    scheduled: u64,
    released: u64,
    bytes: u64,
    rows: u64,
    first_row: u64,
}

fn item(profile: Profile, early: usize, id: usize) -> Item {
    let device = (id / 50) as u64;
    let scheduled = if profile == Profile::Uniform {
        device * 360_000
    } else if id < FIRST_LATE {
        device * 440_000
    } else {
        BURST + (device - 7_500) * 120_000
    };
    let released = if profile.interrupted() && id >= FIRST_LATE {
        if id < FIRST_LATE + early { ACTIVE } else { CUT }
    } else {
        scheduled
    };
    let (rows, first_row) = if id < FIRST_HEAVY {
        (20, 20 * id as u64)
    } else {
        (20_000, 9_800_000 + (id - FIRST_HEAVY) as u64 * 20_000)
    };
    Item {
        id,
        scheduled,
        released,
        bytes: 41_943 + u64::from(id % 50 < 2) + 150 * rows,
        rows,
        first_row,
    }
}

// Fixed-width little-endian records, in ascending ID order. The six quantities
// all fit in 32 bits, including the last release at 3,600,000,000 µs.
// Domain v1 fixes one partition, no dependencies, row identity by contiguous range.
fn ledger_hash() -> Sha256 {
    Sha256::new_with_prefix(b"twin.s5.ledger.v1\0")
}

fn bind(hash: &mut Sha256, slot: Item) {
    let mut record = [0u8; 24];
    record[..4].copy_from_slice(&(slot.id as u32).to_le_bytes());
    record[4..8].copy_from_slice(&(slot.scheduled as u32).to_le_bytes());
    record[8..12].copy_from_slice(&(slot.released as u32).to_le_bytes());
    record[12..16].copy_from_slice(&(slot.bytes as u32).to_le_bytes());
    record[16..20].copy_from_slice(&(slot.first_row as u32).to_le_bytes());
    record[20..].copy_from_slice(&(slot.rows as u32).to_le_bytes());
    hash.update(record);
}

// 30 contiguous, complete daily ID domains. These are range commitments, not a
// claim that 15 million historical payloads have been opened or stored here.
fn checkpoint(days: u64) -> [u8; 32] {
    let mut chain = Sha256::new_with_prefix(b"twin.s5.history.v1\0epoch1\0settled\0");
    for day in 0..days {
        chain.update((day + 1).to_le_bytes());
        chain.update((day * TOTAL as u64).to_le_bytes());
        chain.update(((day + 1) * TOTAL as u64).to_le_bytes());
    }
    chain.finalize().into()
}

struct Frozen {
    expected: [u8; 32],
    checkpoint: [u8; 32],
    expected_suffix: usize,
}

fn freeze(profile: Profile) -> Result<Frozen> {
    let mut ledger = ledger_hash();
    let (mut bytes, mut rows, mut tail_bytes, mut tail_rows) = (0, 0, 0, 0);
    for id in 0..TOTAL {
        let slot = item(profile, profile.early_items(), id);
        ensure!(
            slot.first_row == rows && slot.scheduled <= slot.released,
            "Invalid frozen range or time."
        );
        bind(&mut ledger, slot);
        rows += slot.rows;
        bytes += slot.bytes;
        if id >= FIRST_LATE {
            tail_bytes += slot.bytes;
            tail_rows += slot.rows;
        }
    }
    ensure!(
        (bytes, rows, tail_bytes, tail_rows) == (TOTAL_BYTES, TOTAL_ROWS, LATE_BYTES, LATE_ROWS),
        "The independent totals disagree with the generated ledger."
    );
    Ok(Frozen {
        expected: ledger.finalize().into(),
        checkpoint: checkpoint(DAYS),
        expected_suffix: FIRST_LATE
            + if profile == Profile::ActiveCrash {
                8
            } else {
                0
            },
    })
}

#[derive(Default)]
struct Cut {
    suffix: usize,
    lost_acks: usize,
    staged: usize,
    resolved: usize,
    elapsed: Option<u64>,
    reason: Option<&'static str>,
}

struct Replay<'a> {
    input: &'a Input,
    // One fixed cell per scheduled ID. Zero denotes no covered effect.
    covered: Vec<u64>,
    free_at: u64,
    early: usize,
    batches: u64,
    attempts: u64,
    duplicates: u64,
    conflicts: u64,
    reads: u64,
    after_reads: u64,
    after_attempts: u64,
    interrupted_batches: u64,
    max_wait: u64,
    cut: Option<Cut>,
}

impl<'a> Replay<'a> {
    fn new(input: &'a Input) -> Self {
        Self {
            input,
            covered: vec![0; TOTAL],
            free_at: 0,
            early: input.profile.early_items() + usize::from(input.fault == Fault::EarlyRelease),
            batches: 0,
            attempts: 0,
            duplicates: 0,
            conflicts: 0,
            reads: 0,
            after_reads: 0,
            after_attempts: 0,
            interrupted_batches: 0,
            max_wait: 0,
            cut: None,
        }
    }

    fn slot(&self, id: usize) -> Item {
        item(self.input.profile, self.early, id)
    }

    fn record_read(&mut self, start: u64, count: usize, bytes: u64) {
        self.attempts += count as u64;
        self.reads += bytes;
        if start >= CUT {
            self.after_reads += bytes;
            self.after_attempts += count as u64;
        }
    }

    fn observe(&mut self, id: usize, at: u64) {
        if self.covered[id] == 0 {
            self.covered[id] = at;
        } else {
            self.duplicates += 1;
        }
    }

    // The unconsumed schedule is represented by a cursor. Only one transaction
    // of at most eight descriptors can be in service. Backlog stays at source.
    fn segment(&mut self, first: usize, end: usize, cap: u8, stop: Option<u64>) {
        let mut cursor = first;
        while cursor < end {
            let head = self.slot(cursor);
            let ceiling = (cursor + usize::from(cap)).min(end);
            let full = ceiling - cursor == usize::from(cap);
            let oldest = head.released.max(
                if stop.is_none() && first >= FIRST_LATE && self.input.profile.interrupted() {
                    CUT
                } else {
                    0
                },
            );
            // The final source drain may flush a partial batch immediately.
            // A partition or cut boundary alone does not signal a drain.
            let eligible = if full || end == TOTAL {
                (oldest + FLUSH).min(self.slot(ceiling - 1).released.max(oldest))
            } else {
                oldest + FLUSH
            };
            let start = self.free_at.max(eligible);
            if stop.is_some_and(|cut| start >= cut) {
                break;
            }
            let mut last = cursor;
            let mut bytes = 0;
            while last < ceiling {
                let slot = self.slot(last);
                if slot.released > start {
                    break;
                }
                bytes += slot.bytes;
                last += 1;
            }
            debug_assert!(last > cursor);
            let read = (bytes * S).div_ceil(self.input.read_bytes_per_s);
            let cost = self.input.cycle_us.max(read);
            self.max_wait = self.max_wait.max(start - head.released);
            self.record_read(start, last - cursor, bytes);
            self.free_at = start + cost;
            if stop.is_some_and(|cut| self.free_at > cut) {
                self.interrupted_batches += 1;
                break;
            }
            if self.input.fault == Fault::AbortBatchOnce
                && self.conflicts == 0
                && cursor >= FIRST_HEAVY
            {
                // The failed transaction publishes no member. Retry the exact range.
                self.conflicts += 1;
                continue;
            }
            self.batches += 1;
            for id in cursor..last {
                if id == TOTAL - 1 {
                    match self.input.fault {
                        Fault::LostHeavy => continue,
                        Fault::DuplicateForLoss => {
                            self.observe(id - 1, self.free_at);
                            continue;
                        }
                        _ => {}
                    }
                }
                self.observe(id, self.free_at);
            }
            cursor = last;
        }
    }

    // Verify the independent observer's dense prefix, separately from its count.
    fn recover(&mut self, frozen: &Frozen) -> Cut {
        let active = self.input.profile == Profile::ActiveCrash;
        let ack_end = FIRST_LATE + if active { 8 } else { 0 };
        let mut cut = Cut::default();
        if active {
            self.segment(FIRST_LATE, ack_end, self.input.burst_slots, Some(CUT));
            cut.lost_acks = self.covered[FIRST_LATE..ack_end]
                .iter()
                .filter(|&&at| at != 0)
                .count();
        }
        for id in ack_end..FIRST_LATE + self.early {
            let slot = self.slot(id);
            let start = self.free_at.max(slot.released);
            if start >= CUT {
                break;
            }
            // Charge on dispatch even when the interruption prevents the
            // final staged item from finishing. Never count that item as ready.
            self.record_read(start, 1, slot.bytes);
            let staged_at = start + (slot.bytes * S).div_ceil(self.input.read_bytes_per_s);
            if staged_at > CUT {
                self.free_at = CUT;
                break;
            }
            self.free_at = staged_at;
            cut.staged += 1;
        }

        // Close the old epoch before any post-cut batch. No fallback to a
        // historical authority, even if its local receipt count looks plausible.
        let fault = self.input.fault;
        let authority = (fault != Fault::LostAuthority).then_some(1u64);
        let restored = checkpoint(DAYS - u64::from(fault == Fault::StaleCheckpoint));
        let outstanding = usize::from(fault == Fault::OpenTransfer);
        let mut previous = 0;
        let mut continuous = true;
        for (id, &at) in self.covered[..ack_end].iter().enumerate() {
            // A damaged standby record leaves the independent receipt intact.
            if at == 0 || (fault == Fault::MissingSuffix && id == FIRST_LATE / 2) {
                continuous = false;
                continue;
            }
            cut.suffix += 1;
            continuous &= at >= previous && at >= self.slot(id).released && at <= CUT;
            previous = at;
        }
        let standby = cut
            .suffix
            .saturating_sub(usize::from(fault == Fault::LaggingStandby));
        cut.reason = if authority != Some(1) {
            Some("Current authority is unavailable. The old writer stays fenced.")
        } else if restored != frozen.checkpoint {
            Some(
                "The checkpoint is from a different daily boundary. Restoring its suffix would skip history.",
            )
        } else if self.early != self.input.profile.early_items() {
            Some(
                "The driver released an extra burst item before 60:00. The interruption start is invalid.",
            )
        } else if outstanding != 0 {
            Some("An open transfer has no covered terminal outcome. Reconciliation is required.")
        } else if !continuous
            || cut.suffix != frozen.expected_suffix
            || self.interrupted_batches != 0
        {
            Some(
                "The covered prefix is incomplete or out of order at 60:00. A count alone cannot reopen it.",
            )
        } else if standby != cut.suffix {
            Some(
                "The standby has not replayed the final covered position. Zero lag is required at takeover.",
            )
        } else if active && (cut.staged != 8 || cut.lost_acks != 8) {
            Some(
                "The active cut requires eight missing acknowledgments and eight unaccepted staged items.",
            )
        } else {
            None
        };
        if cut.reason.is_some() {
            return cut;
        }

        let checking = (cut.suffix as u64 * S).div_ceil(self.input.suffix_receipts_per_s);
        let elapsed = checking + self.input.fence_and_reopen_us;
        cut.elapsed = Some(elapsed);
        self.free_at = CUT + elapsed;
        // Receipt lookup, never a second execution. The second group is fully
        // restaged from the source after reopening, charged to post-cut reads.
        for &marked in &self.covered[FIRST_LATE..ack_end] {
            if marked != 0 {
                cut.resolved += 1;
            }
        }
        cut
    }

    fn drive(&mut self, frozen: &Frozen) {
        let input = self.input;
        if input.profile == Profile::Uniform {
            self.segment(0, TOTAL, input.regular_slots, None);
        } else {
            let stop = input.profile.interrupted().then_some(CUT);
            self.segment(0, FIRST_LATE, input.regular_slots, stop);
            let mut begin = FIRST_LATE;
            if input.profile.interrupted() {
                let cut = self.recover(frozen);
                let suspended = cut.reason.is_some();
                begin += cut.resolved;
                self.cut = Some(cut);
                if suspended {
                    return;
                }
            }
            self.segment(begin, TOTAL, input.burst_slots, None);
        }
        if input.fault == Fault::ExactRetry {
            let slot = self.slot(TOTAL - 1);
            self.record_read(self.free_at, 1, slot.bytes);
            self.free_at += input
                .cycle_us
                .max((slot.bytes * S).div_ceil(input.read_bytes_per_s));
            self.observe(slot.id, self.free_at);
        }
    }
}

#[derive(Default)]
struct Ages {
    max: u64,
    missing: u64,
    late: u64,
}

impl Ages {
    fn display(&self) -> String {
        if self.missing != 0 {
            format!("infinite ({} unfinished)", self.missing)
        } else {
            format!("{} µs", self.max)
        }
    }
}

#[derive(Default)]
struct Audit {
    covered_hash: [u8; 32],
    covered: u64,
    heavy: u64,
    rows: u64,
    bytes: u64,
    regular: Ages,
    burst: Ages,
    early_late: u64,
    due_missing: u64,
    windows: [u64; 16],
    overflow: u64,
    first_missing: Option<usize>,
    latest_early: u64,
    last: u64,
}

impl Audit {
    fn exact(&self, frozen: &Frozen) -> bool {
        self.covered_hash == frozen.expected
            && self.covered == TOTAL as u64
            && self.heavy == 10_000
            && self.rows == TOTAL_ROWS
            && self.bytes == TOTAL_BYTES
    }
}

fn audit(replay: &Replay<'_>) -> Result<Audit> {
    let mut hash = ledger_hash();
    let mut audit = Audit::default();
    let uniform = replay.input.profile == Profile::Uniform;
    for (id, &covered) in replay.covered.iter().enumerate() {
        let slot = replay.slot(id);
        let burst = !uniform && id >= FIRST_LATE;
        let ages = if burst {
            &mut audit.burst
        } else {
            &mut audit.regular
        };
        if covered == 0 {
            ages.missing += 1;
            audit.first_missing.get_or_insert(id);
            audit.due_missing += 1;
            continue;
        }
        ensure!(covered >= slot.released, "Receipt predates release.");
        let age = covered - slot.scheduled;
        ages.max = ages.max.max(age);
        ages.late += u64::from(age > if burst { 900 * S } else { 120 * S });
        if !uniform && id < FIRST_LATE {
            audit.latest_early = audit.latest_early.max(covered);
            audit.early_late += u64::from(covered > BURST + S);
        }
        audit.covered += 1;
        audit.heavy += u64::from(id >= FIRST_HEAVY);
        audit.bytes += slot.bytes;
        audit.rows += slot.rows;
        audit.last = audit.last.max(covered);
        audit.due_missing += u64::from(covered > ROOT_DUE);
        let window = (covered - 1) / (300 * S);
        if window < 16 {
            audit.windows[window as usize] += slot.bytes;
        } else {
            audit.overflow += slot.bytes;
        }
        bind(&mut hash, slot);
    }
    audit.covered_hash = hash.finalize().into();
    ensure!(
        audit.windows.iter().sum::<u64>() + audit.overflow == audit.bytes,
        "Window accounting did not conserve bytes."
    );
    Ok(audit)
}

fn validation(input: &Input) -> u64 {
    input.validation_queue_us + input.validation_work_us
}

fn signal(failed: bool) -> Grade {
    if failed { Grade::Block } else { Grade::Clear }
}

fn paths(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| format!("/{key}")).collect()
}

fn deadline(at: u64, due: u64) -> String {
    if at > due {
        format!("{} µs late", at - due)
    } else {
        format!("{} µs left", due - at)
    }
}

pub(super) fn run(input: &Input) -> Result<Study> {
    let frozen = freeze(input.profile)?;
    let mut replay = Replay::new(input);
    replay.drive(&frozen);
    let audited = audit(&replay)?;
    let exact = audited.exact(&frozen);
    let indexing = (TOTAL_ROWS * S).div_ceil(input.rows_per_s);
    let suspended = replay.cut.as_ref().is_some_and(|cut| cut.reason.is_some());
    let root = (exact && !suspended).then(|| {
        let immutable = replay.free_at.max(CUT) + input.drain_us + indexing;
        immutable + validation(input)
    });
    Ok(report(&frozen, &replay, &audited, root))
}

fn report(frozen: &Frozen, replay: &Replay<'_>, a: &Audit, root: Option<u64>) -> Study {
    let input = replay.input;
    let mut r = Study::new(
        "ingest",
        "Can one ordered partition cover the scheduled intake?",
        "Virtual replay of 500,000 saved items. Ages start at the original device schedule. Bytes are weights, and all service times and coverage decisions are synthetic.",
        "Check identity and recovery first, then compare age and root deadlines. Use separate service and successor studies for requests, indexes and reader controls.",
    );
    r.metric("Unique covered IDs", a.covered);
    r.metric("Covered source bytes", a.bytes);
    r.metric("Covered route rows", a.rows);
    r.metric("Heavy IDs covered", a.heavy);
    r.metric("Attempts including staging", replay.attempts);
    r.metric("Source bytes charged", replay.reads);
    r.metric("Reads from 60:00 in bytes", replay.after_reads);
    r.metric("Attempts from 60:00", replay.after_attempts);
    r.metric("Duplicates suppressed", replay.duplicates);
    r.metric("Completed batches", replay.batches);
    r.metric("Aborted transactions", replay.conflicts);
    r.metric("Max release to batch start in µs", replay.max_wait);
    r.metric("Max nonburst age", a.regular.display());
    if input.profile != Profile::Uniform {
        r.metric("Max burst age", a.burst.display());
        r.metric("Last covered early item at µs", a.latest_early);
    }
    r.metric("Unfinished at 75:00", a.due_missing);
    r.metric("Covered bytes after 80:00", a.overflow);
    r.metric("Scheduled ledger SHA-256", hex::encode(frozen.expected));
    r.metric("Covered ledger SHA-256", hex::encode(a.covered_hash));
    r.metric("Day 30 reference SHA-256", hex::encode(frozen.checkpoint));
    r.metric("Settled history positions", HISTORY);
    if let Some(cut) = &replay.cut {
        r.metric("Suffix present at cut", cut.suffix);
        r.metric(
            "Lost acks / resolved / staged",
            format!("{} / {} / {}", cut.lost_acks, cut.resolved, cut.staged),
        );
        r.metric(
            "Writer recovery",
            cut.elapsed
                .map_or_else(|| "suspended".into(), |us| format!("{us} µs")),
        );
    }
    r.metric("Final covered receipt at µs", a.last);
    r.metric(
        "Validation budget used",
        if root.is_some() {
            format!("{} µs", validation(input))
        } else {
            "not reached".to_owned()
        },
    );
    r.metric("Modeled successor count", u64::from(root.is_some()));
    r.metric(
        "Checked root time",
        root.map_or_else(
            || "withheld".into(),
            |us| format!("{us} µs ({})", deadline(us, ROOT_DUE)),
        ),
    );

    for (i, bytes) in a.windows.iter().enumerate() {
        r.point(
            format!("Minutes {}–{} covered bytes", i * 5, (i + 1) * 5),
            *bytes,
            0,
            Grade::Clear,
        );
    }

    let missing = a
        .first_missing
        .map_or_else(|| "none".into(), |id| id.to_string());
    r.finding(
        "ledger",
        signal(!a.exact(frozen)),
        "Original IDs and row ranges must reconcile",
        format!(
            "§§31C and 32Y require {TOTAL} distinct IDs, {TOTAL_ROWS} rows and {TOTAL_BYTES} bytes. First absent ID is {missing}. Missing rows total {}. The sorted commitments bind schedule, release, per-item bytes and row ranges. {} repeat observations earned no extra credit.",
            TOTAL_ROWS - a.rows, replay.duplicates
        ),
        paths(&["profile", "fault"]),
    );
    r.finding(
        "batching",
        Grade::Clear,
        "One ordered owner and a bounded batch",
        format!(
            "§31A flushes a ready batch at its compatible limit, 75 ms or drain. Limits are {} regular and {} burst. A cycle takes the greater of {} µs and the byte-read floor. {} transaction conflicts forced complete retries. {} batches were interrupted. Each bar counts uniquely covered bytes in a five-minute interval ending at the named boundary.",
            input.regular_slots, input.burst_slots, input.cycle_us, replay.conflicts, replay.interrupted_batches
        ),
        paths(&["regular_slots", "burst_slots", "cycle_us", "read_bytes_per_s", "fault"]),
    );
    r.finding(
        "ages",
        signal(a.regular.missing + a.burst.missing + a.regular.late + a.burst.late + a.early_late > 0),
        "The scheduled clock never restarts",
        format!(
            "§§31B and 32 count {} nonburst IDs over 120 s and {} designated burst IDs over 900 s among completed items. {} unfinished IDs have infinite age. In skewed trials {} completed early IDs missed 55:01. Uniform gives every ID the 120 s limit.",
            a.regular.late, a.burst.late, a.regular.missing + a.burst.missing, a.early_late
        ),
        paths(&["profile", "fault", "regular_slots", "burst_slots", "cycle_us", "read_bytes_per_s", "fence_and_reopen_us", "suffix_receipts_per_s"]),
    );
    if let Some(cut) = &replay.cut {
        let status = cut.reason.map_or_else(
            || format!("Reopening took {} µs from 60:00, including a scan of the suffix. The hard limit is 45000000 µs.", cut.elapsed.unwrap_or_default()),
            |reason| format!("{reason} No new epoch or successor was authorized in this simulation."),
        );
        r.finding(
            "recovery",
            signal(cut.elapsed.is_none_or(|us| us > 45 * S) || cut.lost_acks != cut.resolved),
            "Reconcile the frozen checkpoint and suffix before restart",
            format!(
                "§§32U and 32V expect {} suffix receipts after 30 settled daily ranges. {} burst IDs were released at 59:50. {} lost acknowledgments resolved by receipt lookup. {} staged items required restaging. {status}",
                frozen.expected_suffix, replay.early, cut.resolved, cut.staged
            ),
            paths(&["profile", "fault", "fence_and_reopen_us", "suffix_receipts_per_s", "regular_slots", "burst_slots", "cycle_us", "read_bytes_per_s"]),
        );
    }
    let validation_status = if root.is_some() {
        format!(
            "Queue plus checks consume {} µs. The independent limit is 90000000 µs.",
            validation(input)
        )
    } else {
        "No complete immutable vector reached validation.".to_owned()
    };
    r.finding(
        "validation",
        signal(root.is_none() || validation(input) > 90 * S),
        "Validation starts before the activation queue",
        format!("§32Z starts this clock when the final vector becomes immutable. {validation_status} This allowance models duration only. It cannot prove the index or reader controls."),
        paths(&["validation_queue_us", "validation_work_us", "fault", "profile"]),
    );
    let timing = root.map_or_else(
        || "No eligible checked root.".to_owned(),
        |at| {
            format!(
                "The checked-root event is at {at} µs, {} against minute 75.",
                deadline(at, ROOT_DUE)
            )
        },
    );
    let six_us = ((TOTAL - FIRST_LATE) as u64 * S).div_ceil(480);
    let allowance = ROOT_DUE - CUT - 45 * S - S - (TOTAL_ROWS * S).div_ceil(400_000) - 90 * S;
    r.finding(
        "publication",
        signal(root.is_none_or(|at| at > ROOT_DUE)),
        "One modeled successor must finish by minute 75",
        format!(
            "§§31B–C and 32Z serialize drain, indexing all rows and final checks after both 60:00 and the last batch. {timing} The six-slot planning comparison at 480/s needs {six_us} µs for 125000 items, exceeding the reference {allowance} µs allowance. This run charges whole batches, including a partial last batch."
        ),
        paths(&["profile", "fault", "regular_slots", "burst_slots", "cycle_us", "read_bytes_per_s", "fence_and_reopen_us", "suffix_receipts_per_s", "drain_us", "rows_per_s", "validation_queue_us", "validation_work_us"]),
    );
    r
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
