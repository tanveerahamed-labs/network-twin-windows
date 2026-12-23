//! Ordered S1 verification of an already admitted, cutoff-filtered receipt.
//! The caller establishes custody and passes the same immutable receipt to the
//! evaluator. This local witness is distinct from a signed package or replay.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fmt::Write as _,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{RecvTimeoutError, sync_channel},
    },
    thread,
    time::Duration,
};
use twin_core::{
    Audience, CONFIG, EVENT, Fact, Inputs, MAX_BYTES, MAX_CELL, MAX_LINE, MAX_ROWS, Role, Row,
    Sheet, Valid,
    reason::{Field, Inspection},
    wire,
};

const WINDOW: usize = 16;
pub(crate) const ACTIVE: usize = 2;
const FULL: &[&str] = &[
    "owner", "firewall", "listener", "members", "bindings", "events",
];
const LIMITED: &[&str] = &["listener", "members"];
type Hash = [u8; 32];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Running,
    Cancelled,
    Exhausted,
    Complete,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Progress {
    pub workers_started: usize,
    /// Physical participants may include discarded speculation.
    pub workers_participating: usize,
    pub peak_active: usize,
    pub derived: bool,
    pub role_slots: u64,
    pub rows_verified: u64,
    pub prefix: u64,
    pub total: u64,
    pub next_unit: Option<String>,
    pub completed_digest: Option<String>,
    pub status: Status,
}

pub(crate) fn fields(scope: Audience) -> &'static [&'static str] {
    match scope {
        Audience::Full => FULL,
        Audience::Limited => LIMITED,
    }
}

fn frame(hash: &mut Sha256, value: &[u8]) {
    hash.update((value.len() as u64).to_be_bytes());
    hash.update(value);
}

/// Fixed-size provenance for matching the evaluator's role ledger. Derived
/// sheets have no raw bytes, hashes or locators and never make a raw claim.
#[derive(Clone, Copy, Eq, PartialEq)]
struct Ledger {
    counts: [u32; 7],
    unbound: bool,
    raw: Option<(u64, Hash)>,
}

fn ledgers(inputs: &Inputs, scope: Audience, derived: bool) -> Result<[Option<Ledger>; 6]> {
    let mut out = [None; 6];
    let mut lines = 0u64;
    let mut bytes = 0usize;
    for (&role, sheet) in inputs {
        ensure!(
            scope.roles().contains(&role) && sheet.role == role,
            "outside authorized roles"
        );
        lines += u64::from(sheet.counts.received);
        ensure!(lines <= MAX_ROWS as u64, "receipt line limit");
        ensure!(
            sheet.counts.balanced()
                && sheet.rows.len() == sheet.counts.admitted as usize
                && (sheet.unbound.is_none() || sheet.rows.is_empty()),
            "invalid admitted ledger"
        );
        let raw = if derived {
            ensure!(
                sheet.lines.is_empty() && sheet.bytes == 0 && sheet.sha256.is_empty(),
                "unexpected raw proof in derived sheet"
            );
            None
        } else {
            ensure!(
                sheet.lines.len() == sheet.counts.received as usize
                    && sheet.bytes > 0
                    && sheet.bytes <= MAX_BYTES - bytes
                    && sheet.sha256.len() == 64
                    && sheet
                        .sha256
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
                "invalid raw proof envelope"
            );
            bytes += sheet.bytes;
            let mut hash = [0; 32];
            hex::decode_to_slice(&sheet.sha256, &mut hash)?;
            Some((sheet.bytes as u64, hash))
        };
        out[role as usize] = Some(Ledger {
            counts: sheet.counts.list(),
            unbound: sheet.unbound.is_some(),
            raw,
        });
    }
    Ok(out)
}

#[derive(Clone, Copy)]
enum Unit<'a> {
    Slot(Role, Option<Ledger>),
    Row {
        sheet: &'a Sheet,
        index: usize,
        columns: usize,
    },
}

impl Unit<'_> {
    fn write_name(self, out: &mut String) {
        out.clear();
        match self {
            Self::Slot(role, _) => out.push_str(role.id()),
            Self::Row { sheet, index, .. } => {
                write!(out, "{}-{}", sheet.role, sheet.rows[index].ordinal)
                    .expect("writing to String");
            }
        }
    }
}

struct Plan<'a> {
    // Only the admitted sheets and their schema widths, indexed by role.
    sheets: [Option<(&'a Sheet, usize)>; 6],
    scope: Audience,
    derived: bool,
    ledger: [Option<Ledger>; 6],
    len: usize,
}

impl Plan<'_> {
    // At most six role probes. Never build a per-row task list.
    fn unit(&self, mut n: usize) -> Unit<'_> {
        for &role in self.scope.roles() {
            if n == 0 {
                return Unit::Slot(role, self.ledger[role as usize]);
            }
            n -= 1;
            if let Some((sheet, columns)) = self.sheets[role as usize] {
                if n < sheet.rows.len() {
                    return Unit::Row {
                        sheet,
                        index: n,
                        columns,
                    };
                }
                n -= sheet.rows.len();
            }
        }
        unreachable!("ordinal outside preflighted input plan")
    }
}

fn cell(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_CELL
        && s.bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b',' | b'"' | b'?'))
}

fn valid_fact(role: Role, row: &Row) -> bool {
    if row.fact.role() != role {
        return false;
    }
    match (role, row.time) {
        (Role::L1 | Role::F1, Valid::Point(CONFIG)) | (Role::O1, Valid::Point(EVENT)) => {}
        (Role::D1 | Role::I1 | Role::W1, Valid::Span(a, b)) if a < b && b < 86_400 => {}
        _ => return false,
    }
    match &row.fact {
        Fact::Owner { owner } => cell(owner),
        Fact::Firewall => true,
        Fact::Listener {
            dns,
            protocol,
            port,
            realm,
            ..
        } => *port != 0 && cell(dns) && cell(protocol) && cell(realm),
        Fact::Member(m) => cell(&m.native) && cell(&m.instance),
        Fact::Binding { member, workload } => {
            cell(&member.native) && cell(&member.instance) && cell(workload)
        }
        Fact::Frontend {
            event,
            realm,
            sport,
            dport,
            protocol,
            ..
        } => realm == "W" && *sport != 0 && *dport != 0 && cell(event) && cell(protocol),
    }
}

fn witness(unit: Unit<'_>, derived: bool, scratch: &mut wire::RowBuffer) -> Option<Hash> {
    let mut h = Sha256::new();
    match unit {
        Unit::Slot(role, ledger) => {
            h.update(b"S1/slot/1");
            h.update(role.id());
            h.update([u8::from(ledger.is_some())]);
            if let Some(l) = ledger {
                h.update([u8::from(l.unbound)]);
                for count in l.counts {
                    h.update(count.to_be_bytes());
                }
                if let Some((bytes, sha)) = l.raw {
                    h.update(bytes.to_be_bytes());
                    h.update(sha);
                }
            }
        }
        Unit::Row {
            sheet,
            index,
            columns,
        } => {
            let row = sheet.rows.get(index)?;
            if row.ordinal == 0
                || row.ordinal > sheet.counts.received
                || (index > 0 && sheet.rows[index - 1].ordinal >= row.ordinal)
                || !valid_fact(sheet.role, row)
            {
                return None;
            }
            h.update(b"S1/row/1");
            // The wire encoder canonicalizes typed IPs, intervals, scopes and
            // field values. "file" is a neutral revision for this pre-evaluation pass.
            frame(&mut h, scratch.encode(row, "file"));
            if !derived {
                let loc = sheet.lines.get(row.ordinal as usize - 1)?;
                let line = &loc.line;
                if line.start == 0
                    || line.end as usize > sheet.bytes
                    || line.end.checked_sub(line.start)? as usize > MAX_LINE
                    || loc.cells.len() != columns
                {
                    return None;
                }
                let mut pos = line.start;
                for (i, c) in loc.cells.iter().enumerate() {
                    if i != 0 {
                        pos = pos.checked_add(1)?;
                    }
                    if c.start != pos || c.end <= c.start || (c.end - c.start) as usize > MAX_CELL {
                        return None;
                    }
                    h.update(c.start.to_be_bytes());
                    h.update(c.end.to_be_bytes());
                    pos = c.end;
                }
                if pos != line.end {
                    return None;
                }
            }
        }
    }
    Some(h.finalize().into())
}

/// State retained between the parallel input pass and serial field evaluation.
pub struct Verified {
    progress: Progress,
    budget: u64,
    scope: Audience,
    ledger: [Option<Ledger>; 6],
    hash: Sha256,
}

impl Verified {
    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    pub fn ready(&self) -> bool {
        self.progress.status == Status::Running
            && self.progress.prefix + fields(self.scope).len() as u64 == self.progress.total
    }

    fn stop(&mut self, cancel: &AtomicBool) -> bool {
        if cancel.load(Ordering::Acquire) {
            self.progress.status = Status::Cancelled;
        } else if self.progress.prefix >= self.budget && self.progress.prefix < self.progress.total
        {
            self.progress.status = Status::Exhausted;
        }
        self.progress.status != Status::Running
    }

    /// Record cancellation observed while the deterministic evaluator was running.
    pub fn cancelled(
        mut self,
        mut checkpoint: impl FnMut(&Progress) -> Result<()>,
    ) -> Result<Progress> {
        self.progress.status = Status::Cancelled;
        checkpoint(&self.progress)?;
        Ok(self.progress)
    }

    /// Persist a core interruption immediately before an answer field. The
    /// reported prefix includes the input units already verified by this pass.
    /// Exhaustion must occur exactly at the requested budget. Cancellation
    /// can stop earlier, including before the first answer.
    pub fn interrupted(
        mut self,
        prefix: u64,
        next: &str,
        cancelled: bool,
        mut checkpoint: impl FnMut(&Progress) -> Result<()>,
    ) -> Result<Progress> {
        ensure!(self.ready(), "input verification incomplete");
        let first = self.progress.prefix;
        ensure!(
            (first..self.progress.total).contains(&prefix),
            "interruption outside answer field range"
        );
        ensure!(
            prefix <= self.budget && (cancelled || prefix == self.budget),
            "interruption inconsistent with work budget"
        );
        let expected = fields(self.scope)[(prefix - first) as usize];
        ensure!(next == expected, "interruption field does not match prefix");
        // The core stopped at the next unentered output field. Only the
        // previous fields form the completed prefix; no answer hash escapes.
        for n in first + 1..prefix {
            self.progress.prefix = n;
            self.progress.next_unit = Some(fields(self.scope)[(n - first) as usize].to_owned());
            checkpoint(&self.progress)?;
        }
        self.progress.prefix = prefix;
        self.progress.next_unit = Some(expected.to_owned());
        self.progress.status = if cancelled {
            Status::Cancelled
        } else {
            Status::Exhausted
        };
        self.progress.completed_digest = None;
        checkpoint(&self.progress)?;
        Ok(self.progress)
    }

    /// Supply the result for the same immutable receipt. Checkpoint failures
    /// abort publication. The caller owns the durable cancellation fence.
    pub fn finish(
        mut self,
        view: &Inspection,
        cancel: &AtomicBool,
        mut checkpoint: impl FnMut(&Progress) -> Result<()>,
    ) -> Result<Progress> {
        ensure!(self.ready(), "input verification incomplete");
        let names = fields(self.scope);
        ensure!(
            view.scope == self.scope
                && view.units == self.progress.total
                && view
                    .answers
                    .iter()
                    .map(|f| f.name.as_str())
                    .eq(names.iter().copied())
                && ledgers(&view.sources, self.scope, self.progress.derived)? == self.ledger,
            "evaluation scope, ledger, cost or field order changed"
        );
        for (index, field) in view.answers.iter().enumerate() {
            if self.stop(cancel) {
                checkpoint(&self.progress)?;
                break;
            }
            let Some(digest) = field_witness(field, view, cancel)? else {
                return self.cancelled(checkpoint);
            };
            if self.stop(cancel) {
                checkpoint(&self.progress)?;
                break;
            }
            self.hash.update(digest);
            self.progress.prefix += 1;
            self.progress.next_unit = names.get(index + 1).map(|s| (*s).to_owned());
            if self.progress.next_unit.is_none() {
                self.progress.status = Status::Complete;
                self.progress.completed_digest = Some(hex::encode(self.hash.clone().finalize()));
            } else if self.stop(cancel) {
                checkpoint(&self.progress)?;
                break;
            }
            checkpoint(&self.progress)?;
        }
        Ok(self.progress)
    }
}

fn field_witness(field: &Field, view: &Inspection, cancel: &AtomicBool) -> Result<Option<Hash>> {
    ensure!(
        field.values.len() <= MAX_ROWS
            && field.witnesses.len() <= MAX_ROWS + view.scope.roles().len(),
        "field exceeds admitted envelope"
    );
    let mut h = Sha256::new();
    h.update(b"S1/answer/1");
    frame(&mut h, field.name.as_bytes());
    frame(&mut h, field.state.label().as_bytes());
    h.update([u8::from(field.file_only)]);
    for (is_witness, items) in [(false, &field.values), (true, &field.witnesses)] {
        h.update((items.len() as u64).to_be_bytes());
        for value in items {
            if cancel.load(Ordering::Acquire) {
                return Ok(None);
            }
            ensure!(value.len() <= MAX_LINE, "oversized field item");
            if is_witness {
                let (id, ordinal) = value
                    .split_once('-')
                    .map_or((value.as_str(), None), |(id, n)| (id, Some(n)));
                let sheet = view
                    .scope
                    .roles()
                    .iter()
                    .find(|r| r.id() == id)
                    .and_then(|r| view.sources.get(r))
                    .filter(|s| s.unbound.is_none())
                    .context("field witness outside admitted roles")?;
                if let Some(n) = ordinal {
                    let n = n.parse::<u32>().context("invalid witness ordinal")?;
                    ensure!(
                        sheet.rows.binary_search_by_key(&n, |r| r.ordinal).is_ok(),
                        "unadmitted field witness"
                    );
                }
            }
            frame(&mut h, value.as_bytes());
        }
    }
    Ok(Some(h.finalize().into()))
}

#[derive(Default)]
struct Meters(std::sync::Mutex<Counters>);
#[derive(Default)]
struct Counters {
    participants: usize,
    active: usize,
    peak: usize,
}
impl Meters {
    fn start(&self, worker: usize) {
        let mut c = self.0.lock().expect("worker counters");
        c.participants |= 1 << worker;
        c.active += 1;
        c.peak = c.peak.max(c.active);
    }
    fn end(&self) {
        self.0.lock().expect("worker counters").active -= 1;
    }
    fn read(&self, progress: &mut Progress) {
        let c = self.0.lock().expect("worker counters");
        progress.peak_active = c.peak;
        progress.workers_participating = c.participants.count_ones() as usize;
    }
}

/// Verify raw sheets after core admission and before deterministic evaluation.
pub fn verify(
    inputs: &Inputs,
    scope: Audience,
    workers: usize,
    budget: u64,
    cancel: &AtomicBool,
    mut checkpoint: impl FnMut(&Progress) -> Result<()>,
) -> Result<Verified> {
    execute(
        inputs,
        scope,
        (false, workers, budget),
        cancel,
        &mut checkpoint,
        &|_, _| {},
    )
}

/// Typed-only variant. Never supplies missing raw evidence on behalf of a caller.
pub fn verify_derived(
    inputs: &Inputs,
    scope: Audience,
    workers: usize,
    budget: u64,
    cancel: &AtomicBool,
    mut checkpoint: impl FnMut(&Progress) -> Result<()>,
) -> Result<Verified> {
    execute(
        inputs,
        scope,
        (true, workers, budget),
        cancel,
        &mut checkpoint,
        &|_, _| {},
    )
}

/// Verify a previously evaluated, scoped inspection.
pub fn inspect(
    view: &Inspection,
    workers: usize,
    budget: u64,
    cancel: &AtomicBool,
    mut checkpoint: impl FnMut(&Progress) -> Result<()>,
) -> Result<Progress> {
    let verified = verify(
        &view.sources,
        view.scope,
        workers,
        budget,
        cancel,
        &mut checkpoint,
    )?;
    if !verified.ready() {
        return Ok(verified.progress);
    }
    verified.finish(view, cancel, checkpoint)
}

pub fn inspect_derived(
    view: &Inspection,
    workers: usize,
    budget: u64,
    cancel: &AtomicBool,
    mut checkpoint: impl FnMut(&Progress) -> Result<()>,
) -> Result<Progress> {
    let verified = verify_derived(
        &view.sources,
        view.scope,
        workers,
        budget,
        cancel,
        &mut checkpoint,
    )?;
    if !verified.ready() {
        return Ok(verified.progress);
    }
    verified.finish(view, cancel, checkpoint)
}

fn execute(
    inputs: &Inputs,
    scope: Audience,
    config: (bool, usize, u64),
    cancel: &AtomicBool,
    checkpoint: &mut impl FnMut(&Progress) -> Result<()>,
    observe: &(impl Fn(usize, bool) + Sync),
) -> Result<Verified> {
    if crate::single_processor_mask() {
        // A second in-flight request cannot use another CPU. Rotate the real
        // workers one request at a time. Each check still updates the meters.
        return execute_grouped::<{ WINDOW / ACTIVE }, 1>(
            inputs, scope, config, cancel, checkpoint, observe,
        );
    }
    execute_grouped::<1, ACTIVE>(inputs, scope, config, cancel, checkpoint, observe)
}

fn execute_grouped<const N: usize, const IN_FLIGHT: usize>(
    inputs: &Inputs,
    scope: Audience,
    (derived, workers, budget): (bool, usize, u64),
    cancel: &AtomicBool,
    checkpoint: &mut impl FnMut(&Progress) -> Result<()>,
    observe: &(impl Fn(usize, bool) + Sync),
) -> Result<Verified> {
    ensure!(matches!(workers, 1 | 4 | 16), "expected 1, 4 or 16 workers");
    let ledger = ledgers(inputs, scope, derived)?;
    let mut sheets = [None; 6];
    let mut len = scope.roles().len();
    for (&role, sheet) in inputs {
        sheets[role as usize] = Some((sheet, role.header().split(',').count()));
        len += sheet.rows.len();
    }
    let plan = Plan {
        sheets,
        scope,
        derived,
        ledger,
        len,
    };
    let mut hash = Sha256::new();
    hash.update(b"S1/ordered/1");
    hash.update([u8::from(derived)]);
    frame(&mut hash, scope.name().as_bytes());
    let mut next_unit = String::new();
    plan.unit(0).write_name(&mut next_unit);
    let mut verified = Verified {
        progress: Progress {
            workers_started: 0,
            workers_participating: 0,
            peak_active: 0,
            derived,
            role_slots: 0,
            rows_verified: 0,
            prefix: 0,
            total: (plan.len + fields(scope).len()) as u64,
            next_unit: Some(next_unit),
            completed_digest: None,
            status: Status::Running,
        },
        budget,
        scope,
        ledger,
        hash,
    };
    if verified.stop(cancel) {
        checkpoint(&verified.progress)?;
        return Ok(verified);
    }
    let meters = Meters::default();
    let limit = budget.min(plan.len as u64) as usize;
    // Give the first window to individual workers, including on very short
    // receipts. Then rotate bounded contiguous groups over those same workers.
    // The two endpoints derive the same width from a single ordinal.
    const {
        assert!(N > 0 && N <= WINDOW / ACTIVE);
        assert!(IN_FLIGHT > 0 && IN_FLIGHT <= ACTIVE);
    }
    let width = move |i: usize| if i < WINDOW { 1 } else { N.min(limit - i) };
    thread::scope(|threads| -> Result<()> {
        // At most two requests are queued, running or waiting for collection.
        // A worker executes only one primitive at a time. A missing head owns
        // a request and its reply always has space, even when its peer finishes.
        let (replies, received) = sync_channel::<(usize, [Option<Hash>; N])>(IN_FLIGHT);
        let mut senders = Vec::with_capacity(workers);
        for worker in 0..workers {
            if verified.stop(cancel) {
                break;
            }
            let (send, inbox) = sync_channel::<usize>(1);
            let (ready, started) = sync_channel(0);
            let output = replies.clone();
            let plan = &plan;
            let meters = &meters;
            thread::Builder::new()
                .name(format!("orders-{worker}"))
                .spawn_scoped(threads, move || {
                    if ready.send(()).is_err() {
                        return;
                    }
                    // Worker-private storage is reused only after the previous
                    // witness has consumed the entire canonical row.
                    let mut scratch = wire::RowBuffer::default();
                    while let Ok(first) = inbox.recv() {
                        let mut results = [None; N];
                        for (offset, slot) in results[..width(first)].iter_mut().enumerate() {
                            if cancel.load(Ordering::Acquire) {
                                return;
                            }
                            let i = first + offset;
                            meters.start(worker);
                            // Faults stay attached to their ordinal. Only the
                            // coordinator can reject a proof at its proper turn.
                            *slot = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                observe(i, false);
                                witness(plan.unit(i), plan.derived, &mut scratch)
                            }))
                            .ok()
                            .flatten();
                            meters.end();
                        }
                        if output.send((first, results)).is_err() {
                            break;
                        }
                    }
                })?;
            started.recv().context("worker startup interrupted")?;
            verified.progress.workers_started += 1;
            senders.push(send);
        }
        drop(replies);
        // At most WINDOW distinct ordinals are ever in flight or parked.
        // A reply must start at an actual pending request, never in its body.
        let mut parked: [Option<Option<Hash>>; WINDOW] = [None; WINDOW];
        let mut pending = [false; WINDOW];
        let mut issued = 0usize;
        let mut requests = 0usize;
        let mut outstanding = 0usize;
        'drive: while verified.progress.prefix < plan.len as u64 {
            if verified.stop(cancel) {
                break;
            }
            let head = verified.progress.prefix as usize;
            if let Some(result) = parked[head % WINDOW].take() {
                let digest = result.context("invalid admitted row or worker failure")?;
                verified.hash.update(digest);
                match plan.unit(head) {
                    Unit::Slot(..) => verified.progress.role_slots += 1,
                    Unit::Row { .. } => verified.progress.rows_verified += 1,
                }
                verified.progress.prefix += 1;
                let next = verified.progress.next_unit.get_or_insert_default();
                if head + 1 == plan.len {
                    fields(scope)[0].clone_into(next);
                } else {
                    plan.unit(head + 1).write_name(next);
                }
                meters.read(&mut verified.progress);
                if verified.stop(cancel) {
                    break;
                }
                checkpoint(&verified.progress)?;
                continue;
            }
            while outstanding < IN_FLIGHT && issued < limit {
                let window = if N == 1 || issued < WINDOW {
                    workers
                } else if head < WINDOW {
                    // Drain the individual requests before changing width.
                    break;
                } else {
                    workers.min(IN_FLIGHT) * N
                };
                let count = width(issued);
                if issued - head + count > window {
                    break;
                }
                if verified.stop(cancel) {
                    break 'drive;
                }
                senders[requests % workers]
                    .send(issued)
                    .context("worker unavailable")?;
                pending[issued % WINDOW] = true;
                outstanding += 1;
                requests += 1;
                issued += count;
            }
            match received.recv_timeout(Duration::from_millis(10)) {
                Ok((first, results)) => {
                    ensure!(
                        first >= head && first < issued && pending[first % WINDOW],
                        "invalid worker reply"
                    );
                    pending[first % WINDOW] = false;
                    outstanding -= 1;
                    for (offset, proof) in results.into_iter().take(width(first)).enumerate() {
                        if verified.stop(cancel) {
                            break 'drive;
                        }
                        let i = first + offset;
                        ensure!(
                            i < issued && parked[i % WINDOW].is_none(),
                            "invalid worker reply"
                        );
                        parked[i % WINDOW] = Some(proof);
                        observe(i, true);
                    }
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) if cancel.load(Ordering::Acquire) => break,
                Err(RecvTimeoutError::Disconnected) => anyhow::bail!("workers disconnected"),
            }
        }
        // Fence the ordered prefix before joining scoped workers. The callback
        // can durably record cancellation even while a started head is blocked.
        // Dropping both channel ends here discards speculative and late replies.
        drop(senders);
        drop(received);
        meters.read(&mut verified.progress);
        if verified.stop(cancel) {
            checkpoint(&verified.progress)?;
        }
        Ok(())
    })?;
    // Catch cancellation during a successful drain. Never modify or publish
    // a second copy of an already fenced terminal receipt.
    if verified.progress.status == Status::Running && verified.stop(cancel) {
        checkpoint(&verified.progress)?;
    }
    Ok(verified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, atomic::AtomicUsize};
    use twin_core::{
        Counts, Locator, Member, Sources, Span, digest,
        reason::{self, Mode},
    };

    // Synthetic admitted receipts exercise the actual core evaluator and
    // locator checks. No fixture-specific package identities are assumed.
    fn receipt(members: u32, scope: Audience) -> Inspection {
        let mut inputs = Inputs::new();
        let mut sources = Sources::new();
        for role in Role::LIMITED {
            let mut data = format!("{}\n", role.header()).into_bytes();
            let mut rows = Vec::new();
            let mut lines = Vec::new();
            let mut append = |row: Row, text: String| {
                let start = data.len() as u32;
                let mut pos = start;
                let cells = text
                    .split(',')
                    .map(|value| {
                        let end = pos + value.len() as u32;
                        let span = Span { start: pos, end };
                        pos = end + 1;
                        span
                    })
                    .collect();
                data.extend_from_slice(text.as_bytes());
                lines.push(Locator {
                    line: Span {
                        start,
                        end: data.len() as u32,
                    },
                    cells,
                });
                data.push(b'\n');
                rows.push(row);
            };
            if role == Role::I1 {
                append(
                    Row {
                        ordinal: 1,
                        time: Valid::Span(28_800, 39_600),
                        fact: Fact::Listener {
                            dns: "shop.test".into(),
                            protocol: "tcp".into(),
                            port: 443,
                            vip: [192, 0, 2, 1],
                            realm: "W".into(),
                        },
                    },
                    "ADC1,P,L,shop.test,tcp,443,192.0.2.1,W,08:00:00,11:00:00".into(),
                );
            } else {
                for n in 1..=members {
                    append(
                        Row {
                            ordinal: n,
                            time: Valid::Point(CONFIG),
                            fact: Fact::Member(Member {
                                native: format!("m{n}"),
                                instance: format!("i{n}"),
                            }),
                        },
                        format!("ADC1,P,L,Shop,m{n},i{n},10:00:00"),
                    );
                }
            }
            let count = rows.len() as u32;
            inputs.insert(
                role,
                Sheet {
                    role,
                    sha256: digest(&data),
                    bytes: data.len(),
                    unbound: None,
                    lines,
                    rows,
                    diagnostics: vec![],
                    counts: Counts {
                        received: count,
                        admitted: count,
                        distinct: count,
                        ..Counts::default()
                    },
                },
            );
            sources.insert(role, data);
        }
        reason::inspect(&sources, inputs, Mode::Files, scope).unwrap()
    }

    #[test]
    fn reused_storage_preserves_each_checkpoint_and_the_input_digest() {
        let mut view = receipt(101, Audience::Full);
        let cancel = AtomicBool::new(false);
        for derived in [false, true] {
            if derived {
                for sheet in view.sources.values_mut() {
                    sheet.lines.clear();
                    sheet.sha256.clear();
                    sheet.bytes = 0;
                }
            }
            // Walk the original input directly, including missing role slots.
            // Each row uses the owned encoder and its own raw locator frames.
            let ledger = ledgers(&view.sources, view.scope, derived).unwrap();
            let mut names = Vec::new();
            let mut expected = Sha256::new();
            expected.update(b"S1/ordered/1");
            expected.update([u8::from(derived)]);
            frame(&mut expected, view.scope.name().as_bytes());
            for &role in view.scope.roles() {
                names.push(role.id().to_owned());
                let slot = Unit::Slot(role, ledger[role as usize]);
                expected.update(witness(slot, derived, &mut wire::RowBuffer::default()).unwrap());
                let Some(sheet) = view.sources.get(&role) else {
                    continue;
                };
                for row in &sheet.rows {
                    names.push(row.id());
                    let mut h = Sha256::new();
                    h.update(b"S1/row/1");
                    frame(&mut h, &wire::row_bytes(row, "file"));
                    if !derived {
                        for cell in &sheet.lines[row.ordinal as usize - 1].cells {
                            h.update(cell.start.to_be_bytes());
                            h.update(cell.end.to_be_bytes());
                        }
                    }
                    expected.update(h.finalize());
                }
            }
            let digest = expected.finalize();
            names.push(fields(view.scope)[0].to_owned());
            for workers in [1, 4, 16] {
                let mut prefix = 0;
                let verified = execute(
                    &view.sources,
                    view.scope,
                    (derived, workers, u64::MAX),
                    &cancel,
                    &mut |p| {
                        prefix += 1;
                        assert_eq!(p.prefix, prefix as u64);
                        assert_eq!(p.next_unit.as_ref(), Some(&names[prefix]));
                        Ok(())
                    },
                    &|_, _| {},
                )
                .unwrap();
                assert!(verified.ready());
                assert_eq!(prefix + 1, names.len());
                assert_eq!(verified.hash.finalize(), digest);
            }
        }
    }

    #[test]
    fn grouped_transport_keeps_the_full_prefix_and_real_worker_counts() {
        let mut view = receipt(42, Audience::Full);
        let cancel = AtomicBool::new(false);
        // Six roles, one listener and 42 members. The last packet is short.
        let units = 49usize;
        for derived in [false, true] {
            if derived {
                for sheet in view.sources.values_mut() {
                    sheet.lines.clear();
                    sheet.sha256.clear();
                    sheet.bytes = 0;
                }
            }
            for workers in [1, 4, 16] {
                for budget in [0, 1, 15, 16, 17, 23, 24, 25, 31, 32, 33, 48, 49, u64::MAX] {
                    let expected = budget.min(units as u64) as usize;
                    let run = |grouped: bool, single: bool| {
                        let mut trace = Vec::new();
                        let mut checkpoint = |p: &Progress| {
                            assert!(p.completed_digest.is_none());
                            trace.push((
                                p.prefix,
                                p.role_slots,
                                p.rows_verified,
                                p.next_unit.clone(),
                                p.status,
                            ));
                            Ok(())
                        };
                        let started = Mutex::new(Vec::new());
                        let observe = |i: usize, parked: bool| {
                            if !parked {
                                started.lock().unwrap().push((i, thread::current().id()));
                            }
                        };
                        let config = (derived, workers, budget);
                        let v = if single {
                            execute_grouped::<{ WINDOW / ACTIVE }, 1>(
                                &view.sources,
                                view.scope,
                                config,
                                &cancel,
                                &mut checkpoint,
                                &observe,
                            )
                        } else if grouped {
                            execute_grouped::<{ WINDOW / ACTIVE }, ACTIVE>(
                                &view.sources,
                                view.scope,
                                config,
                                &cancel,
                                &mut checkpoint,
                                &observe,
                            )
                        } else {
                            execute_grouped::<1, ACTIVE>(
                                &view.sources,
                                view.scope,
                                config,
                                &cancel,
                                &mut checkpoint,
                                &observe,
                            )
                        }
                        .unwrap();
                        let p = v.progress();
                        assert_eq!(p.prefix as usize, expected);
                        assert_eq!(p.workers_started, if budget == 0 { 0 } else { workers });
                        assert_eq!(p.workers_participating, expected.min(workers));
                        assert_eq!(p.peak_active == 0, expected == 0);
                        assert!(p.peak_active <= ACTIVE.min(workers));
                        let mut starts = started.into_inner().unwrap();
                        if single {
                            assert_eq!(p.peak_active, usize::from(expected != 0));
                            assert!(starts.iter().map(|&(i, _)| i).eq(0..expected));
                        }
                        starts.sort_by_key(|&(i, _)| i);
                        assert!(starts.iter().map(|&(i, _)| i).eq(0..expected));
                        let ids: std::collections::HashSet<_> =
                            starts.iter().map(|&(_, id)| id).collect();
                        assert_eq!(ids.len(), p.workers_participating);
                        (trace, v.hash.finalize())
                    };
                    let reference = run(false, false);
                    assert_eq!(reference, run(true, false));
                    assert_eq!(reference, run(true, true));
                }
            }
        }
    }

    #[test]
    fn single_request_policy_preserves_order_during_preemption() {
        let view = receipt(42, Audience::Full);
        let cancel = AtomicBool::new(false);
        for workers in [1, 4, 16] {
            let mut expected = None;
            for _ in 0..4 {
                let active = AtomicUsize::new(0);
                let order = Mutex::new(Vec::new());
                let mut seen = 0;
                let v = execute_grouped::<{ WINDOW / ACTIVE }, 1>(
                    &view.sources,
                    view.scope,
                    (false, workers, u64::MAX),
                    &cancel,
                    &mut |p| {
                        seen += 1;
                        assert_eq!(p.prefix, seen);
                        assert_eq!(p.peak_active, 1);
                        Ok(())
                    },
                    &|ordinal, parked| {
                        if !parked {
                            assert_eq!(active.fetch_add(1, Ordering::AcqRel), 0);
                            if ordinal % 7 == 0 {
                                thread::yield_now();
                            }
                            order
                                .lock()
                                .unwrap()
                                .push((ordinal, thread::current().id()));
                            assert_eq!(active.fetch_sub(1, Ordering::AcqRel), 1);
                        }
                    },
                )
                .unwrap();
                assert_eq!(seen, 49);
                assert_eq!(active.load(Ordering::Acquire), 0);
                let order = order.into_inner().unwrap();
                let ids: std::collections::HashSet<_> = order.iter().map(|q| q.1).collect();
                assert_eq!(ids.len(), workers);
                for (i, (ordinal, id)) in order.iter().enumerate() {
                    let request = if i < WINDOW {
                        i
                    } else {
                        WINDOW + (i - WINDOW) / (WINDOW / ACTIVE)
                    };
                    assert_eq!(i, *ordinal);
                    assert_eq!(*id, order[request % workers].1);
                }
                let p = v.finish(&view, &cancel, |_| Ok(())).unwrap();
                assert_eq!(p.peak_active, 1);
                assert_eq!(p.workers_started, workers);
                assert_eq!(p.workers_participating, workers);
                assert_eq!(p.status, Status::Complete);
                let encoded = serde_json::to_vec(&p).unwrap();
                if let Some(reference) = &expected {
                    assert_eq!(reference, &encoded);
                }
                expected = Some(encoded);
            }
        }
    }

    #[test]
    fn single_request_cancel_fences_an_unreturned_group() {
        let view = receipt(42, Audience::Full);
        let cancel = AtomicBool::new(false);
        let (release, waiting) = sync_channel(1);
        let waiting = Mutex::new(waiting);
        let acknowledged = AtomicBool::new(false);
        let mut last = 0;
        let mut terminal = Vec::new();
        let v = execute_grouped::<{ WINDOW / ACTIVE }, 1>(
            &view.sources,
            view.scope,
            (false, 4, u64::MAX),
            &cancel,
            &mut |p| {
                if p.status == Status::Cancelled {
                    terminal.push(p.clone());
                    release.try_send(()).unwrap();
                } else {
                    last = p.prefix;
                }
                Ok(())
            },
            &|i, parked| {
                assert!(i <= 19);
                if !parked && i == 19 {
                    cancel.store(true, Ordering::Release);
                    let ok = waiting
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(5))
                        .is_ok();
                    acknowledged.store(ok, Ordering::Release);
                }
            },
        )
        .unwrap();
        assert!(acknowledged.load(Ordering::Acquire));
        assert_eq!(last, 16);
        assert_eq!(terminal.as_slice(), std::slice::from_ref(v.progress()));
        assert_eq!(v.progress().prefix, 16);
        assert_eq!(v.progress().peak_active, 1);
        assert!(v.progress().completed_digest.is_none());
        assert!(!v.ready());
    }

    #[test]
    fn grouped_fault_and_refused_checkpoint_stop_in_order() {
        grouped_fault::<ACTIVE>();
        grouped_fault::<1>();
    }

    fn grouped_fault<const REQUESTS: usize>() {
        let view = receipt(42, Audience::Full);
        for fail_worker in [false, true] {
            let mut last = 0;
            let result = execute_grouped::<{ WINDOW / ACTIVE }, REQUESTS>(
                &view.sources,
                view.scope,
                (false, 4, u64::MAX),
                &AtomicBool::new(false),
                &mut |p| {
                    assert!(p.completed_digest.is_none());
                    last = p.prefix;
                    ensure!(fail_worker || last != 23, "checkpoint refused");
                    Ok(())
                },
                &|i, parked| {
                    assert!(!fail_worker || parked || i != 23, "planned worker fault");
                },
            );
            assert_eq!(last, 23);
            let err = result.err().expect("fault must be reported");
            assert_eq!(
                err.to_string(),
                if fail_worker {
                    "invalid admitted row or worker failure"
                } else {
                    "checkpoint refused"
                }
            );
        }
    }

    #[test]
    fn grouped_cancel_fences_a_stalled_partial_packet_before_join() {
        let view = receipt(42, Audience::Full);
        let cancel = AtomicBool::new(false);
        let (holding, held) = sync_channel(1);
        let held = Mutex::new(held);
        let (release, wait) = sync_channel(1);
        let wait = Mutex::new(wait);
        let released_after_cancel = AtomicBool::new(false);
        let mut terminal = Vec::new();
        let v = execute_grouped::<{ WINDOW / ACTIVE }, ACTIVE>(
            &view.sources,
            view.scope,
            (false, 4, u64::MAX),
            &cancel,
            &mut |p| {
                if p.status == Status::Cancelled {
                    terminal.push(p.clone());
                    release.try_send(()).unwrap();
                } else {
                    assert!(p.prefix <= WINDOW as u64);
                }
                Ok(())
            },
            &|i, parked| {
                if i == 19 && !parked {
                    holding.send(()).unwrap();
                    let ok = wait
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(5))
                        .is_ok();
                    released_after_cancel.store(ok, Ordering::Release);
                } else if i == 31 && parked {
                    held.lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(5))
                        .unwrap();
                    cancel.store(true, Ordering::Release);
                }
            },
        )
        .unwrap();
        assert!(released_after_cancel.load(Ordering::Acquire));
        assert_eq!(terminal.as_slice(), std::slice::from_ref(v.progress()));
        assert_eq!(v.progress().prefix, WINDOW as u64);
        assert!(v.progress().completed_digest.is_none());
        assert!(!v.ready());
    }

    #[test]
    fn seven_units_do_not_imply_sixteen_participants() {
        let view = receipt(2, Audience::Limited);
        let cancel = AtomicBool::new(false);
        let mut serial = None;
        for workers in [1, 4, 16] {
            let p = inspect(&view, workers, 7, &cancel, |_| Ok(())).unwrap();
            assert_eq!(p.status, Status::Complete);
            assert_eq!(
                (p.prefix, p.total, p.rows_verified, p.role_slots),
                (7, 7, 3, 2)
            );
            assert!(p.next_unit.is_none());
            assert_eq!(p.workers_started, workers);
            assert_eq!(p.workers_participating, workers.min(5));
            assert!((1..=ACTIVE).contains(&p.peak_active));
            let got = p.completed_digest.unwrap();
            assert_eq!(serial.get_or_insert_with(|| got.clone()), &got);
        }
    }

    #[test]
    fn fixed_budget_has_exact_next_unit_and_no_digest() {
        let view = receipt(2, Audience::Limited);
        let cancel = AtomicBool::new(false);
        for (n, next) in ["i1", "i1-1", "l1", "l1-1", "l1-2", "listener", "members"]
            .iter()
            .enumerate()
        {
            let mut saved = None;
            let p = inspect(&view, 4, n as u64, &cancel, |p| {
                assert!(p.completed_digest.is_none());
                saved = Some(p.clone());
                Ok(())
            })
            .unwrap();
            assert_eq!(p.status, Status::Exhausted);
            assert_eq!(p.prefix, n as u64);
            assert_eq!(p.next_unit.as_deref(), Some(*next));
            assert_eq!(saved, Some(p));
        }
    }

    #[test]
    fn cancellation_and_storage_failure_stop_publication() {
        let view = receipt(2, Audience::Limited);
        for n in [0, 2, 5, 6] {
            let cancel = AtomicBool::new(n == 0);
            let mut saved = None;
            let p = inspect(&view, 4, 7, &cancel, |p| {
                assert!(p.completed_digest.is_none());
                saved = Some(p.clone());
                if p.prefix == n {
                    cancel.store(true, Ordering::Release);
                }
                Ok(())
            })
            .unwrap();
            assert_eq!(p.status, Status::Cancelled);
            assert_eq!(p.prefix, n);
            assert_eq!(saved, Some(p));
        }
        let result = inspect(&view, 16, 7, &AtomicBool::new(false), |p| {
            assert!(p.completed_digest.is_none());
            anyhow::bail!("checkpoint refused")
        });
        assert!(result.is_err());
    }

    #[test]
    fn first_unit_can_wait_until_all_other_reply_slots_fill() {
        let view = receipt(40, Audience::Full);
        let cancel = AtomicBool::new(false);
        let serial = inspect(&view, 1, u64::MAX, &cancel, |_| Ok(())).unwrap();
        let (release, wait) = sync_channel(1);
        let wait = Mutex::new(wait);
        let buffered = AtomicUsize::new(0);
        let delay = |i: usize, parked: bool| {
            if i == 0 && !parked {
                wait.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
            }
            if i != 0 && parked && buffered.fetch_add(1, Ordering::AcqRel) == WINDOW - 2 {
                release.send(()).unwrap();
            }
        };
        // This fault requires two outstanding requests, even on one CPU.
        let verified = execute_grouped::<1, ACTIVE>(
            &view.sources,
            view.scope,
            (false, 16, u64::MAX),
            &cancel,
            &mut |_| Ok(()),
            &delay,
        )
        .unwrap();
        let p = verified.finish(&view, &cancel, |_| Ok(())).unwrap();
        assert_eq!(p.peak_active, 2);
        assert_eq!(p.role_slots, 6);
        assert_eq!(p.prefix, serial.prefix);
        assert_eq!(p.completed_digest, serial.completed_digest);
    }

    #[test]
    fn cancellation_receipt_precedes_join_and_discards_late_head() {
        let view = receipt(40, Audience::Full);
        let cancel = AtomicBool::new(false);
        let (holding, held) = sync_channel(1);
        let held = Mutex::new(held);
        let (release, wait) = sync_channel(1);
        let wait = Mutex::new(wait);
        let released_by_checkpoint = AtomicBool::new(false);
        let buffered = AtomicUsize::new(0);
        let schedule = |i: usize, parked: bool| {
            if i == 0 && !parked {
                holding.send(()).unwrap();
                // The timeout turns a join-before-checkpoint regression into
                // a failed assertion instead of hanging the test process.
                let released = wait
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .is_ok();
                released_by_checkpoint.store(released, Ordering::Release);
            }
            if i != 0 && parked && buffered.fetch_add(1, Ordering::AcqRel) == WINDOW - 2 {
                held.lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
                cancel.store(true, Ordering::Release);
            }
        };
        let mut saved = Vec::new();
        // This fault requires two outstanding requests, even on one CPU.
        let verified = execute_grouped::<1, ACTIVE>(
            &view.sources,
            view.scope,
            (false, 16, u64::MAX),
            &cancel,
            &mut |p| {
                saved.push(p.clone());
                if p.status == Status::Cancelled {
                    // Nothing else can release the head. This signal comes
                    // strictly after recording the terminal receipt.
                    release.try_send(()).unwrap();
                }
                Ok(())
            },
            &schedule,
        )
        .unwrap();
        assert!(released_by_checkpoint.load(Ordering::Acquire));
        assert_eq!(buffered.load(Ordering::Acquire), WINDOW - 1);
        assert_eq!(saved.as_slice(), std::slice::from_ref(verified.progress()));
        let p = verified.progress();
        assert_eq!(p.status, Status::Cancelled);
        assert_eq!((p.prefix, p.role_slots, p.rows_verified), (0, 0, 0));
        assert_eq!(p.next_unit.as_deref(), Some("d1"));
        assert!(p.completed_digest.is_none());
        assert!(!verified.ready());
    }

    #[test]
    fn budget_nineteen_stops_before_events_without_a_completed_digest() {
        // Six slots, eight admitted rows and six fields. The final field
        // still costs one unit when there are no event observations.
        let view = receipt(7, Audience::Full);
        assert_eq!(view.units, 20);
        let cancel = AtomicBool::new(false);
        for workers in [1, 4, 16] {
            let verified =
                verify(&view.sources, view.scope, workers, 19, &cancel, |_| Ok(())).unwrap();
            assert!(verified.ready());
            assert_eq!(verified.progress().prefix, 14);
            let mut saved = Vec::new();
            let p = verified
                .interrupted(19, "events", false, |p| {
                    saved.push(p.clone());
                    Ok(())
                })
                .unwrap();
            assert_eq!(saved.len(), 5);
            assert_eq!(
                saved.iter().map(|s| s.prefix).collect::<Vec<_>>(),
                [15, 16, 17, 18, 19]
            );
            assert_eq!(
                saved
                    .iter()
                    .map(|s| s.next_unit.as_deref().unwrap())
                    .collect::<Vec<_>>(),
                ["firewall", "listener", "members", "bindings", "events"]
            );
            assert!(saved.iter().take(4).all(|s| s.status == Status::Running));
            assert!(saved.iter().all(|s| s.completed_digest.is_none()));
            assert_eq!(saved.last(), Some(&p));
            assert_eq!(p.status, Status::Exhausted);
            assert_eq!(
                (p.prefix, p.total, p.role_slots, p.rows_verified),
                (19, 20, 6, 8)
            );
            assert_eq!(p.next_unit.as_deref(), Some("events"));
            assert!(p.completed_digest.is_none());
            let replay = inspect(&view, workers, 19, &cancel, |_| Ok(())).unwrap();
            assert_eq!(replay.status, p.status);
            assert_eq!(replay.prefix, p.prefix);
            assert_eq!(replay.next_unit, p.next_unit);
            assert!(replay.completed_digest.is_none());
        }
    }

    #[test]
    fn interruption_requires_an_exact_scoped_field_and_budget() {
        let view = receipt(7, Audience::Full);
        let cancel = AtomicBool::new(false);
        let verified =
            |budget| verify(&view.sources, view.scope, 1, budget, &cancel, |_| Ok(())).unwrap();
        for (budget, prefix, field, cancelled) in [
            (19, 13, "owner", true),     // inside the input pass
            (20, 20, "events", true),    // already complete
            (19, 18, "bindings", false), // budget still available
            (18, 19, "events", true),    // beyond the budget
            (19, 19, "bindings", false), // wrong next field
            (14, 14, "owner", false),    // already stopped at end of inputs
        ] {
            assert!(
                verified(budget)
                    .interrupted(prefix, field, cancelled, |_| {
                        panic!("invalid interruption reached checkpoint")
                    })
                    .is_err()
            );
        }
        let p = verified(19)
            .interrupted(14, "owner", true, |_| Ok(()))
            .unwrap();
        assert_eq!(p.status, Status::Cancelled);
        assert_eq!(p.prefix, 14);
        assert!(p.completed_digest.is_none());
        let limited = receipt(2, Audience::Limited);
        let typed = verify(&limited.sources, limited.scope, 1, 7, &cancel, |_| Ok(())).unwrap();
        assert!(
            typed
                .interrupted(5, "owner", true, |_| panic!("unauthorized field"))
                .is_err()
        );
        assert!(
            verified(19)
                .interrupted(19, "events", false, |_| { anyhow::bail!("storage failed") })
                .is_err()
        );
    }

    #[test]
    fn raw_proofs_derived_gaps_and_scope_are_independent() {
        let mut view = receipt(2, Audience::Limited);
        let cancel = AtomicBool::new(false);
        let raw = inspect(&view, 4, 7, &cancel, |_| Ok(())).unwrap();
        assert!(inspect_derived(&view, 4, 7, &cancel, |_| Ok(())).is_err());
        view.sources.get_mut(&Role::L1).unwrap().lines[0].cells[0].end += 1;
        assert!(inspect(&view, 4, 7, &cancel, |_| Ok(())).is_err());
        for sheet in view.sources.values_mut() {
            sheet.lines.clear();
            sheet.sha256.clear();
            sheet.bytes = 0;
        }
        assert!(inspect(&view, 4, 7, &cancel, |_| Ok(())).is_err());
        let typed = inspect_derived(&view, 4, 7, &cancel, |_| Ok(())).unwrap();
        assert_ne!(typed.completed_digest, raw.completed_digest);
        let sheet = view.sources.get_mut(&Role::L1).unwrap();
        sheet.rows[1].ordinal = 3;
        sheet.counts.received += 1;
        sheet.counts.rejected += 1;
        let p = verify_derived(&view.sources, view.scope, 4, 4, &cancel, |_| Ok(())).unwrap();
        assert_eq!(p.progress().next_unit.as_deref(), Some("l1-3"));
        let p = verify_derived(&view.sources, view.scope, 4, 7, &cancel, |_| Ok(())).unwrap();
        assert!(p.ready());
        view.sources.get_mut(&Role::L1).unwrap().rows[1].ordinal = 1;
        assert!(verify_derived(&view.sources, view.scope, 4, 7, &cancel, |_| Ok(())).is_err());
        let mut hidden = view.sources[&Role::I1].clone();
        hidden.role = Role::D1;
        view.sources.insert(Role::D1, hidden);
        assert!(
            verify_derived(&view.sources, view.scope, 4, 7, &cancel, |_| panic!(
                "hidden role scheduled"
            ))
            .is_err()
        );
    }
}
