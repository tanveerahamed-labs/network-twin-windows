//! Compact local receipt and restart drill. No live acquisition, independent
//! authority provider, physical history replay or performance qualification.
mod receipt;
mod schema;
#[cfg(test)]
mod tests;

use std::path::Path;

use anyhow::{Result, bail, ensure};
use rusqlite::{Connection, Transaction, TransactionBehavior, params};
use serde::Serialize;

type Word = [u8; 32];
const DAYS: u32 = 30;
const IMMEDIATE: TransactionBehavior = TransactionBehavior::Immediate;

#[derive(Clone, Copy, Debug)]
struct Spec {
    scheduled: u32,
    batch: u32,
    active: bool,
}

pub(crate) fn validate_spec(tier: &str, batch: u32, active: bool) -> Result<()> {
    Spec::new(tier, batch, active).map(|_| ())
}

impl Spec {
    fn new(tier: &str, batch: u32, active: bool) -> Result<Self> {
        let scheduled = match tier {
            "full" => 500_000,
            "fast" => 5_000,
            _ => bail!("unknown pilot tier"),
        };
        ensure!(matches!(batch, 6 | 8), "pilot accepts batch 6 or 8");
        Ok(Self {
            scheduled,
            batch,
            active,
        })
    }

    fn early(self) -> u32 {
        self.scheduled * 3 / 4
    }
    fn withheld(self) -> u32 {
        if self.active { 8 } else { 0 }
    }
    fn cut(self) -> u32 {
        self.early() + self.withheld()
    }

    fn checkpoint(self) -> Word {
        receipt::history(self)[(DAYS - 1) as usize]
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Report {
    pub profile: &'static str,
    pub tier: &'static str,
    pub batch_limit: u32,
    pub active: bool,
    pub outcome: &'static str,
    pub phase: &'static str,
    pub epoch: u32,
    pub history_revisions: u32,
    pub history_receipts_claimed: u64,
    pub history_checkpoint: String,
    pub scheduled: u32,
    pub accepted: u32,
    pub covered: u32,
    pub staged: u32,
    pub unresolved: u32,
    pub resolved: u32,
    pub logical_batches: u32,
    pub acceptance_commits: u32,
    pub claimed_rows: u64,
    pub claimed_bytes: u64,
    pub heavy_items: u32,
    pub verified_ids: u32,
    pub acceptance_digest: String,
    pub visible: bool,
    pub root: Option<String>,
}

fn seed(db: &mut Connection, spec: Spec) -> Result<()> {
    seed_parts(db, spec, |_| Ok(()))
}
fn seed_parts(
    db: &mut Connection,
    spec: Spec,
    mut after_commit: impl FnMut(u32) -> Result<()>,
) -> Result<()> {
    let checkpoint = spec.checkpoint();
    let tx = db.transaction_with_behavior(IMMEDIATE)?;
    tx.execute_batch(schema::SCHEMA)?;
    for (i, digest) in receipt::history(spec).iter().enumerate() {
        tx.execute(
            "INSERT INTO history(day,receipts,digest) VALUES(?1,?2,?3)",
            params![i as u32 + 1, spec.scheduled, digest.as_slice()],
        )?;
    }
    tx.execute(
        "INSERT INTO control VALUES(1,?1,?2,?3,1,'preparing',?4,0,0,0,NULL)",
        params![
            spec.scheduled,
            spec.batch,
            spec.active,
            checkpoint.as_slice()
        ],
    )?;
    tx.commit()?;
    for part in spec.parts(false) {
        let tx = db.transaction_with_behavior(IMMEDIATE)?;
        receipt::append(&tx, spec, part, &checkpoint)?;
        if part.end == spec.cut() {
            for id in spec.early()..spec.cut() {
                let lost = receipt::item(spec, id)?;
                let staged = receipt::item(spec, id + 8)?;
                tx.execute(
                    "INSERT INTO lost_ack(id,hash,resolved_epoch) VALUES(?1,?2,NULL)",
                    params![id, lost.hash.as_slice()],
                )?;
                tx.execute(
                    "INSERT INTO stage(id,hash) VALUES(?1,?2)",
                    params![id + 8, staged.hash.as_slice()],
                )?;
            }
            ensure!(
                tx.execute(
                    "UPDATE control SET phase='cut' WHERE phase='preparing' AND epoch=1
                     AND accepted=?1",
                    [spec.cut()],
                )? == 1,
                "cannot seal cut"
            );
        }
        tx.commit()?;
        after_commit(part.end)?;
    }
    Ok(())
}

fn check_history(db: &Connection, spec: Spec) -> Result<()> {
    let mut stmt = db.prepare("SELECT day,receipts,digest FROM history ORDER BY day")?;
    let mut rows = stmt.query([])?;
    for (i, hash) in receipt::history(spec).iter().enumerate() {
        let r = rows
            .next()?
            .ok_or_else(|| anyhow::anyhow!("missing history day"))?;
        ensure!(
            r.get::<_, u32>(0)? == i as u32 + 1
                && r.get::<_, u32>(1)? == spec.scheduled
                && r.get_ref(2)?.as_blob()? == hash,
            "history fixture mismatch"
        );
    }
    ensure!(rows.next()?.is_none(), "extra history day");
    Ok(())
}

// Look up withheld identities in the old epoch. A matching count with a
// different ID, staged hash or resolution epoch cannot consume a receipt.
fn check_replay(db: &Connection, spec: Spec, cut: bool, staged: u32) -> Result<()> {
    let mut stmt = db.prepare(
        "SELECT l.id,l.hash,l.resolved_epoch,r.hash,r.epoch FROM lost_ack l
         LEFT JOIN receipt r ON r.id=l.id ORDER BY l.id",
    )?;
    let mut rows = stmt.query([])?;
    for id in spec.early()..spec.cut() {
        let r = rows
            .next()?
            .ok_or_else(|| anyhow::anyhow!("missing withheld receipt"))?;
        let hash = receipt::item(spec, id)?.hash;
        ensure!(
            r.get::<_, u32>(0)? == id
                && r.get_ref(1)?.as_blob()? == hash
                && r.get::<_, Option<u32>>(2)? == (!cut).then_some(2)
                && r.get_ref(3)?.as_blob()? == hash
                && r.get::<_, u32>(4)? == 1,
            "withheld identity, version or resolution mismatch"
        );
    }
    ensure!(rows.next()?.is_none(), "extra withheld receipt");
    let mut stmt = db.prepare("SELECT id,hash FROM stage ORDER BY id")?;
    let mut rows = stmt.query([])?;
    for id in spec.cut()..spec.cut() + staged {
        let r = rows
            .next()?
            .ok_or_else(|| anyhow::anyhow!("missing staged item"))?;
        ensure!(
            r.get::<_, u32>(0)? == id && r.get_ref(1)?.as_blob()? == receipt::item(spec, id)?.hash,
            "staged identity or version mismatch"
        );
    }
    ensure!(rows.next()?.is_none(), "extra staged item");
    Ok(())
}

// Every report is reconstructed and checked on the current transaction's
// snapshot. A stored item or root hash alone cannot establish the row body.
fn checked_report(tx: &Transaction<'_>, spec: Spec, outcome: &'static str) -> Result<Report> {
    let db: &Connection = tx;
    check_history(db, spec)?;
    ensure!(
        db.query_row("SELECT count(*) FROM probe", [], |r| r.get::<_, u32>(0))? == 0,
        "uncommitted probe became visible"
    );
    let mut query = db.prepare(
        "SELECT scheduled,batch_limit,active,epoch,phase,checkpoint,accepted,claimed_rows,
                claimed_bytes,root,singleton FROM control",
    )?;
    let mut controls = query.query([])?;
    let c = controls
        .next()?
        .ok_or_else(|| anyhow::anyhow!("missing control"))?;
    let checkpoint = spec.checkpoint();
    ensure!(
        c.get::<_, u32>(0)? == spec.scheduled
            && c.get::<_, u32>(1)? == spec.batch
            && c.get::<_, u32>(2)? == u32::from(spec.active)
            && c.get_ref(5)?.as_blob()? == checkpoint
            && c.get::<_, u32>(10)? == 1,
        "pilot profile or checkpoint mismatch"
    );
    let phase = match c.get_ref(4)?.as_str()? {
        "cut" => "cut",
        "recovered" => "recovered",
        "covered" => "covered",
        "published" => "published",
        "preparing" => bail!(
            "The rehearsal stopped before the cut was complete. Preserve this partial trial and use a fresh ID."
        ),
        _ => bail!("pilot incomplete or unknown phase"),
    };
    let cut = phase == "cut";
    let complete = matches!(phase, "covered" | "published");
    let visible = phase == "published";
    let epoch = if cut { 1 } else { 2 };
    let accepted = if complete { spec.scheduled } else { spec.cut() };
    let staged = if complete { 0 } else { spec.withheld() };
    let heavy_items = accepted.saturating_sub(spec.scheduled * 98 / 100);
    let claimed_rows = 20 * u64::from(accepted) + 19_980 * u64::from(heavy_items);
    let tail = u64::from(accepted % 50);
    let claimed_bytes =
        claimed_rows * 150 + u64::from(accepted / 50) * 2_097_152 + tail * 41_943 + tail.min(2);
    ensure!(
        c.get::<_, u32>(3)? == epoch
            && c.get::<_, u32>(6)? == accepted
            && c.get::<_, u64>(7)? == claimed_rows
            && c.get::<_, u64>(8)? == claimed_bytes,
        "receipt count, claim or fence mismatch"
    );
    let stored_root: Option<Vec<u8>> = c.get(9)?;
    ensure!(controls.next()?.is_none(), "extra control record");
    check_replay(db, spec, cut, staged)?;
    let digest: Vec<u8> = db.query_row(
        "SELECT digest FROM cover WHERE position=?1",
        [accepted],
        |r| r.get(0),
    )?;
    ensure!(digest.len() == 32, "wrong coverage digest length");
    let expected_root = visible.then(|| receipt::root(spec, &checkpoint, &digest));
    ensure!(
        stored_root.as_deref() == expected_root.as_ref().map(|root| root.as_slice()),
        "missing, premature or incorrect publication"
    );
    receipt::audit(db, spec, complete, &checkpoint)?;
    let parts = spec.parts(complete);
    let logical_batches = parts
        .iter()
        .map(|p| (p.end - p.start).div_ceil(spec.batch))
        .sum();
    Ok(Report {
        profile: "compact_local_receipts_v1",
        tier: if spec.scheduled == 5_000 {
            "fast"
        } else {
            "full"
        },
        batch_limit: spec.batch,
        active: spec.active,
        outcome,
        phase,
        epoch,
        history_revisions: DAYS,
        history_receipts_claimed: u64::from(DAYS) * u64::from(spec.scheduled),
        history_checkpoint: hex::encode(checkpoint),
        scheduled: spec.scheduled,
        accepted,
        covered: accepted,
        staged,
        unresolved: if cut { spec.withheld() } else { 0 },
        resolved: if cut { 0 } else { spec.withheld() },
        logical_batches,
        acceptance_commits: parts.len() as u32,
        claimed_rows,
        claimed_bytes,
        heavy_items,
        verified_ids: accepted,
        acceptance_digest: hex::encode(digest),
        visible,
        root: stored_root.map(hex::encode),
    })
}

// A write must leave the intended phase and a valid complete image. Re-read
// after the last update, before commit, including any effects of SQL triggers.
fn transitioned(tx: &Transaction<'_>, spec: Spec, target: &'static str) -> Result<Report> {
    let report = checked_report(tx, spec, target)?;
    ensure!(
        report.phase == target,
        "pilot transition did not reach its target"
    );
    Ok(report)
}

struct Continuity {
    authority_epoch: Option<u32>,
    checkpoint: Word,
}

fn takeover(tx: &Transaction<'_>, spec: Spec, proof: Continuity) -> Result<Report> {
    let mut before = checked_report(tx, spec, "inspected")?;
    ensure!(before.phase == "cut", "takeover needs the original cut");
    let denial = if proof.authority_epoch != Some(before.epoch) {
        Some("suspended_no_authority")
    } else if hex::encode(proof.checkpoint) != before.history_checkpoint {
        Some("rejected_checkpoint")
    } else {
        None
    };
    if let Some(outcome) = denial {
        // A valid cut has no root. Neither refusal authorizes recovery or
        // earns verification credit, even though the cut itself was checked.
        ensure!(
            !before.visible && before.root.is_none(),
            "unexpected visible cut"
        );
        before.verified_ids = 0;
        before.outcome = outcome;
        return Ok(before);
    }
    ensure!(
        tx.execute(
            "UPDATE control SET epoch=2,phase='recovered'
             WHERE epoch=1 AND phase='cut' AND checkpoint=?1 AND accepted=?2",
            params![proof.checkpoint.as_slice(), spec.cut()],
        )? == 1,
        "control fence changed"
    );
    ensure!(
        tx.execute(
            "UPDATE lost_ack SET resolved_epoch=2 WHERE resolved_epoch IS NULL",
            []
        )? == spec.withheld() as usize,
        "incorrect withheld resolution count"
    );
    transitioned(tx, spec, "recovered")
}

fn finish(tx: &Transaction<'_>, spec: Spec) -> Result<Report> {
    let before = checked_report(tx, spec, "inspected")?;
    ensure!(before.phase == "recovered", "finish requires takeover");
    let part = spec
        .parts(true)
        .pop()
        .ok_or_else(|| anyhow::anyhow!("missing final part"))?;
    receipt::append(tx, spec, part, &spec.checkpoint())?;
    ensure!(
        tx.execute(
            "UPDATE control SET phase='covered' WHERE epoch=2 AND phase='recovered' AND accepted=?1",
            [spec.scheduled],
        )? == 1,
        "final coverage fence changed"
    );
    transitioned(tx, spec, "covered")
}

fn publish(tx: &Transaction<'_>, spec: Spec) -> Result<Report> {
    let before = checked_report(tx, spec, "inspected")?;
    ensure!(
        before.phase == "covered",
        "publication requires covered acceptance"
    );
    let root = receipt::root(
        spec,
        &spec.checkpoint(),
        &hex::decode(&before.acceptance_digest)?,
    );
    ensure!(
        tx.execute(
            "UPDATE control SET root=?1,phase='published'
             WHERE epoch=2 AND phase='covered' AND root IS NULL AND accepted=?2",
            params![root.as_slice(), spec.scheduled],
        )? == 1,
        "publication fence changed"
    );
    transitioned(tx, spec, "published")
}

fn read_only(action: &str) -> Result<bool> {
    match action {
        "inspect" | "no_authority" | "wrong_checkpoint" | "resolve" | "verify" => Ok(true),
        "takeover" | "finish" | "publish" => Ok(false),
        _ => bail!("unknown pilot action"),
    }
}

fn step(db: &mut Connection, spec: Spec, action: &str) -> Result<Report> {
    let behavior = if read_only(action)? {
        TransactionBehavior::Deferred
    } else {
        IMMEDIATE
    };
    let tx = db.transaction_with_behavior(behavior)?;
    let result = match action {
        "inspect" | "verify" => {
            let verify = action == "verify";
            let report = checked_report(&tx, spec, if verify { "verified" } else { "inspected" })?;
            if verify {
                ensure!(report.visible, "published root required");
                let check: String = tx.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
                ensure!(check == "ok", "SQLite quick check failed");
            }
            report
        }
        "no_authority" | "wrong_checkpoint" | "takeover" => {
            let mut proof = Continuity {
                authority_epoch: (action != "no_authority").then_some(1),
                checkpoint: spec.checkpoint(),
            };
            if action == "wrong_checkpoint" {
                proof.checkpoint[0] ^= 1;
            }
            takeover(&tx, spec, proof)?
        }
        "resolve" => {
            // Recheck every receipt and coverage boundary, even for a repeated
            // lookup that will produce no new effect.
            let report = checked_report(&tx, spec, "already_resolved")?;
            ensure!(report.epoch == 2, "resolve requires takeover");
            report
        }
        "finish" => finish(&tx, spec)?,
        "publish" => publish(&tx, spec)?,
        _ => bail!("unknown pilot action"),
    };
    tx.commit()?;
    Ok(result)
}

/// Prepare durable receipts in a fresh controller-owned directory. The
/// callback runs with an uncommitted probe insert and the writer lock held.
/// Returning normally rolls back the probe and is a non-crash control only.
pub fn arm(
    dir: &Path,
    tier: &str,
    batch: u32,
    active: bool,
    ready: impl FnOnce(&Report) -> Result<()>,
) -> Result<Report> {
    let spec = Spec::new(tier, batch, active)?;
    let mut writer = schema::open(dir, schema::Access::Create)?;
    seed(&mut writer, spec)?;
    let tx = writer.transaction_with_behavior(IMMEDIATE)?;
    tx.execute("INSERT INTO probe(id) VALUES(1)", [])?;
    let mut report = run(dir, tier, batch, active, "inspect")?;
    ensure!(report.phase == "cut", "expected a freshly prepared cut");
    report.outcome = "prepared";
    ready(&report)?;
    tx.rollback()?;
    Ok(report)
}

/// Perform one command in a new connection. The controller owns directory
/// validation, serial process handoff, wall-clock measurement and cleanup.
pub fn run(dir: &Path, tier: &str, batch: u32, active: bool, action: &str) -> Result<Report> {
    if action == "prepare" {
        return arm(dir, tier, batch, active, |_| Ok(()));
    }
    let spec = Spec::new(tier, batch, active)?;
    let access = if read_only(action)? {
        schema::Access::Read
    } else {
        schema::Access::Write
    };
    let mut db = schema::open(dir, access)?;
    step(&mut db, spec, action)
}
