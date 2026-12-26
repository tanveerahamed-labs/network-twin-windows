//! The fixture hashes a small typed descriptor for each scheduled item.
//! Weight is a claim. No raw route payload is read, generated or timed.
use anyhow::{Result, ensure};
use rusqlite::{Connection, Transaction, params};
use sha2::{Digest, Sha256};

use super::{Spec, Word};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ItemId(u32);

#[derive(Clone, Debug)]
pub(super) struct Item {
    id: ItemId,
    device: u32,
    slot: u32,
    rows: u32,
    raw_bytes: u32,
    pub hash: Word,
}

fn prefix(tag: &[u8], numbers: &[u32]) -> Sha256 {
    let mut hash = Sha256::new();
    hash.update(tag);
    for n in numbers {
        hash.update(n.to_le_bytes());
    }
    hash
}

pub(super) fn item(spec: Spec, ordinal: u32) -> Result<Item> {
    ensure!(ordinal < spec.scheduled, "item outside schedule");
    let id = ItemId(ordinal);
    let device = id.0 / 50;
    let slot = id.0 % 50;
    let devices = spec.scheduled / 50;
    let heavy = device >= devices - devices / 50;
    let rows = if heavy { 1_000_000 / 50 } else { 1_000 / 50 };
    let other = 2 * 1024 * 1024;
    let raw_bytes = 150 * rows + other / 50 + u32::from(slot < other % 50);
    let hash = prefix(
        b"pilot-item-v1",
        &[spec.scheduled, id.0, device, slot, rows, raw_bytes],
    )
    .finalize()
    .into();
    Ok(Item {
        id,
        device,
        slot,
        rows,
        raw_bytes,
        hash,
    })
}

pub(super) fn history(spec: Spec) -> Vec<Word> {
    let mut last = [0u8; 32];
    (1..=super::DAYS)
        .map(|day| {
            let mut hash = prefix(b"pilot-day-v1", &[day, spec.scheduled]);
            hash.update(last);
            last = hash.finalize().into();
            last
        })
        .collect()
}

pub(super) fn root(spec: Spec, checkpoint: &Word, accepted: &[u8]) -> Word {
    let mut hash = prefix(
        b"pilot-root-v1",
        &[spec.scheduled, spec.batch, u32::from(spec.active)],
    );
    hash.update(checkpoint);
    hash.update(accepted);
    hash.finalize().into()
}

fn link(previous: &[u8], batch: &[u8]) -> Word {
    let mut hash = Sha256::new();
    hash.update(b"pilot-link-v1");
    hash.update(previous);
    hash.update(batch);
    hash.finalize().into()
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Part {
    pub start: u32,
    pub end: u32,
    pub epoch: u32,
    pub block: u32,
    pub first_batch: u32,
}

impl Spec {
    pub(super) fn parts(self, complete: bool) -> Vec<Part> {
        let mut parts = vec![Part {
            start: 0,
            end: self.early(),
            epoch: 1,
            block: 1,
            first_batch: 1,
        }];
        let mut first_batch = 1 + self.early().div_ceil(self.batch);
        if self.active {
            parts.push(Part {
                start: self.early(),
                end: self.cut(),
                epoch: 1,
                block: 2,
                first_batch,
            });
            first_batch += 8u32.div_ceil(self.batch);
        }
        if complete {
            parts.push(Part {
                start: self.cut(),
                end: self.scheduled,
                epoch: 2,
                block: 2 + u32::from(self.active),
                first_batch,
            });
        }
        parts
    }
}

// One physical transaction per part. Marker, membership, claims, coverage,
// and stage consumption all roll back together on any failed insert.
pub(super) fn append(
    tx: &Transaction<'_>,
    spec: Spec,
    part: Part,
    checkpoint: &Word,
) -> Result<()> {
    let phase = if part.epoch == 1 {
        "preparing"
    } else {
        "recovered"
    };
    ensure!(
        tx.query_row(
            "SELECT count(*) FROM control WHERE accepted=?1 AND epoch=?2 AND phase=?3
             AND scheduled=?4 AND batch_limit=?5 AND active=?6 AND checkpoint=?7 AND root IS NULL",
            params![
                part.start,
                part.epoch,
                phase,
                spec.scheduled,
                spec.batch,
                spec.active,
                checkpoint.as_slice(),
            ],
            |row| row.get::<_, u32>(0),
        )? == 1,
        "stale receipt fence"
    );
    let mut chain = if part.start == 0 {
        *checkpoint
    } else {
        let old: Vec<u8> = tx.query_row(
            "SELECT digest FROM cover WHERE position=?1",
            [part.start],
            |r| r.get(0),
        )?;
        old.try_into()
            .map_err(|_| anyhow::anyhow!("invalid receipt chain"))?
    };
    let mut marker = tx.prepare(
        "INSERT INTO batch(batch_id,first_id,n,epoch,commit_id,digest)
         VALUES(?1,?2,?3,?4,?5,?6)",
    )?;
    let mut insert = tx.prepare(
        "INSERT INTO receipt(id,device,slot,rows,raw_bytes,hash,batch_id,epoch)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
    )?;
    let mut rows = 0u64;
    let mut bytes = 0u64;
    let mut first = part.start;
    let mut batch_id = part.first_batch;
    let mut members = Vec::with_capacity(8);
    while first < part.end {
        let n = spec.batch.min(part.end - first);
        members.clear();
        let mut hash = prefix(
            b"pilot-batch-v1",
            &[batch_id, first, n, part.epoch, part.block],
        );
        for ordinal in first..first + n {
            let entry = item(spec, ordinal)?;
            hash.update(entry.hash);
            members.push(entry);
        }
        let digest: Word = hash.finalize().into();
        marker.execute(params![
            batch_id,
            first,
            n,
            part.epoch,
            part.block,
            digest.as_slice()
        ])?;
        for entry in &members {
            if part.epoch == 2 && spec.active && entry.id.0 < spec.cut() + 8 {
                ensure!(
                    tx.execute(
                        "DELETE FROM stage WHERE id=?1 AND hash=?2",
                        params![entry.id.0, entry.hash.as_slice()],
                    )? == 1,
                    "staged version mismatch"
                );
            }
            insert.execute(params![
                entry.id.0,
                entry.device,
                entry.slot,
                entry.rows,
                entry.raw_bytes,
                entry.hash.as_slice(),
                batch_id,
                part.epoch,
            ])?;
            rows += u64::from(entry.rows);
            bytes += u64::from(entry.raw_bytes);
        }
        chain = link(&chain, &digest);
        batch_id += 1;
        first += n;
    }
    tx.execute(
        "INSERT INTO cover(position,digest) VALUES(?1,?2)",
        params![part.end, chain.as_slice()],
    )?;
    ensure!(
        tx.execute(
            "UPDATE control SET accepted=?1,claimed_rows=claimed_rows+?2,claimed_bytes=claimed_bytes+?3
             WHERE accepted=?4 AND epoch=?5 AND phase=?6",
            params![part.end, rows, bytes, part.start, part.epoch, phase],
        )? == 1,
        "receipt fence changed"
    );
    Ok(())
}

// Walk both tables in key order. Derive weights independently from the
// schedule and compare each supplied column before hashing its representation.
// All arithmetic here is bounded by Spec::new and by the expected ordinal.
pub(super) fn audit(db: &Connection, spec: Spec, complete: bool, checkpoint: &Word) -> Result<()> {
    let mut receipts = db.prepare(
        "SELECT id,device,slot,rows,raw_bytes,hash,batch_id,epoch FROM receipt ORDER BY id",
    )?;
    let mut markers = db.prepare(
        "SELECT batch_id,first_id,n,epoch,commit_id,digest FROM batch ORDER BY batch_id",
    )?;
    let mut covers = db.prepare("SELECT position,digest FROM cover ORDER BY position")?;
    let mut items = receipts.query([])?;
    let mut batches = markers.query([])?;
    let mut seals = covers.query([])?;
    let mut chain = *checkpoint;
    let mut batch_id = 0u32;
    let mut ordinal = 0u32;
    for part in spec.parts(complete) {
        while ordinal < part.end {
            batch_id += 1;
            let b = batches
                .next()?
                .ok_or_else(|| anyhow::anyhow!("missing batch"))?;
            let n = (part.end - ordinal).min(spec.batch);
            ensure!(
                b.get::<_, u32>(0)? == batch_id
                    && b.get::<_, u32>(1)? == ordinal
                    && b.get::<_, u32>(2)? == n
                    && b.get::<_, u32>(3)? == part.epoch
                    && b.get::<_, u32>(4)? == part.block,
                "incorrect batch membership or fence"
            );
            let mut digest = prefix(
                b"pilot-batch-v1",
                &[batch_id, ordinal, n, part.epoch, part.block],
            );
            for _ in 0..n {
                let r = items
                    .next()?
                    .ok_or_else(|| anyhow::anyhow!("missing receipt"))?;
                let device = r.get::<_, u32>(1)?;
                let slot = r.get::<_, u32>(2)?;
                let rows = r.get::<_, u32>(3)?;
                let raw_bytes = r.get::<_, u32>(4)?;
                let expected = if ordinal >= spec.scheduled * 98 / 100 {
                    20_000
                } else {
                    20
                };
                ensure!(
                    r.get::<_, u32>(0)? == ordinal
                        && device == ordinal / 50
                        && slot == ordinal % 50
                        && rows == expected
                        && raw_bytes == 150 * expected + 41_943 + u32::from(slot < 2)
                        && r.get::<_, u32>(6)? == batch_id
                        && r.get::<_, u32>(7)? == part.epoch,
                    "receipt identity, weight or batch mismatch at item {ordinal}"
                );
                let hash = prefix(
                    b"pilot-item-v1",
                    &[spec.scheduled, ordinal, device, slot, rows, raw_bytes],
                )
                .finalize();
                ensure!(
                    r.get_ref(5)?.as_blob()? == &hash[..],
                    "receipt content mismatch at item {ordinal}"
                );
                digest.update(hash);
                ordinal += 1;
            }
            let digest = digest.finalize();
            ensure!(
                b.get_ref(5)?.as_blob()? == &digest[..],
                "batch digest mismatch"
            );
            chain = link(&chain, &digest);
        }
        let seal = seals
            .next()?
            .ok_or_else(|| anyhow::anyhow!("missing coverage marker"))?;
        ensure!(
            seal.get::<_, u32>(0)? == ordinal && seal.get_ref(1)?.as_blob()? == chain,
            "coverage prefix mismatch"
        );
    }
    ensure!(
        items.next()?.is_none() && batches.next()?.is_none() && seals.next()?.is_none(),
        "extra receipt, marker or coverage"
    );
    Ok(())
}
