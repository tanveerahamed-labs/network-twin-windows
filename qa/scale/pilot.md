# Compact local receipt drill

Can a restarted writer tell which items already have a durable effect? Try the active cut. It leaves eight accepted items without an acknowledgment and eight different items staged. An uninterrupted rehearsal and a controller-observed process kill answer different questions. If preparation stops before the active cut is complete, preserve the partial database and use a fresh ID. That partial trial cannot take over or publish. A successful cut requires the full prepared-state receipt. This profile exercises the receipt portion of Twin 3.3 §§31A–C, 32U, 32V, 32Y and 32Z.

## Inputs and interpretation

Use a fresh private directory per case. The controller verifies the directory and serializes process ownership. The module uses only `pilot.sqlite3` and SQLite sidecars there. It checks WAL and FULL synchronization, uses bounded page caches, and requests memory for temporary work. Keep the same tier, batch limit and active flag across all commands.

| Tier | Devices / heavy | Scheduled IDs | Ordinary cut | Active cut + staged | Claimed rows | Claimed bytes |
|---|---:|---:|---:|---:|---:|---:|
| fast | 100 / 2 | 5,000 | 3,750 | 3,758 + 8 | 2,098,000 | 524,415,200 |
| full | 10,000 / 200 | 500,000 | 375,000 | 375,008 + 8 | 209,800,000 | 52,441,520,000 |

IDs are zero-based. Each device owns 50 slots. The last 2% of devices claim 20,000 rows per slot. Other devices claim 20. Each slot claims 150 bytes per row plus 41,943 other bytes, with one extra byte in each of slots 0 and 1. For example, full ID 490,000 is device 9,800, slot 0, claiming 20,000 rows and 3,041,944 bytes. SQLite stores one typed descriptor and hash per accepted ID. Raw payloads and row objects are absent.

Batch size is 8 or 6. Each sequential range drains its final partial batch. The active full run with limit 6 groups the extra eight acceptances as six and two. One SQLite transaction contains every logical batch of a range. This gives two acceptance commits for an ordinary run and three for an active run. A failed member rolls back its entire range, including its counters, staged consumption and markers. The database also commits setup, recovery and publication separately. The logical batch count cannot be used to estimate per-batch synchronization cost.

## Exercise

Call `run(dir, tier, batch, active, action)` for each step. To exercise interruption replace `prepare` with `arm(dir, tier, batch, active, ready)`. The callback runs after a fresh read-only connection has audited the committed cut, while an immediate writer transaction holds an uncommitted probe insert. The external controller can observe the callback and terminate the process there. A normal return rolls back the probe. Only the controller can establish that a kill occurred. A standalone database snapshot cannot prove it.

| Action | Expected effect |
|---|---|
| `prepare` | Seed a fresh case and return `prepared` at epoch 1. Selecting an existing database fails. |
| `inspect` | Audit every accepted ID, batch, coverage boundary, stage and history digest in the current phase. A committed probe is an error. |
| `no_authority` or `wrong_checkpoint` | At a valid, unpublished cut, present absent epoch continuity or a different checkpoint. Expect `suspended_no_authority` or `rejected_checkpoint` with no mutation, no visible root and zero credit. An altered stored checkpoint or damaged receipt causes an error. |
| `takeover` | Check the original cut under the writer lock, fence epoch 1, advance to epoch 2 and resolve exactly the old withheld IDs. Stage IDs stay pending. |
| `resolve` | Recheck all accepted receipt bodies, identities, hashes, batches, coverage boundaries and the persisted resolution in one fresh snapshot. Repeated calls return `already_resolved` without changing any records. This applies after publication too. |
| `finish` | Consume exact staged versions, accept the suffix, audit all scheduled IDs and commit `covered` with no visible root. |
| `publish` | Recheck all IDs under the fence and commit a single visible receipt root. Premature or repeated publication fails. |
| `verify` | Open a fresh read-only connection, require the published root, run SQLite quick check and independently recompute all scheduled item weights and hashes, markers and prefix links. |

At the active full cut, IDs 375,000–375,007 are already covered. IDs 375,008–375,015 are staged only. After takeover, the first group has resolution epoch 2 and its original receipt epoch 1. The second group receives epoch 2 only at finish.

Before returning a report, the reader reconstructs each item and verifies the whole accepted prefix within the transaction. `takeover`, `finish` and `publish` check both the starting image and the resulting image. If the final phase is wrong or a row changes during the update, the transaction rolls back. Repeating any of these three writes after success is an error. Use `resolve` to recheck the earlier decision.

Report `accepted` and `covered` describe the same local durable prefix. `verified_ids` counts unique accepted IDs in the returned snapshot, once per ID even if a transition required two scans. It equals `accepted` on every positive result, including repeated `resolve`. Both negative controls check the cut and receive zero credit. `logical_batches` and `acceptance_commits` refer to acceptance ranges only. `claimed_rows`, `claimed_bytes` and `heavy_items` describe the accepted prefix. Only `published` has `visible=true` and a non-null `root`. An error returns no report or root.

For a concrete corruption test, the fast active fixture withholds receipt 3,750. A unit test adds one to its stored byte weight while keeping the original receipt and acknowledgment hashes. Every command on that damaged snapshot must refuse the report before making changes. Other tests alter an unrelated heavy item, a previous coverage boundary and a batch marker, and exercise rollback after the last control update.

## Independent comparison

All hashes use SHA-256 over concatenated binary fields. Tags are literal ASCII without a terminator. U encodes each number as unsigned 32-bit little endian. SQLite stores 32-byte blobs. The report uses lowercase hex. S denotes the scheduled item count, B the batch limit and F the active flag as 0 or 1.

- History stores 30 daily summaries. D0 is 32 zero bytes. For day 1 through 30, D = H(`pilot-day-v1` + U(day,S) + previous D). D30 is the checkpoint.
- Each item hash is H(`pilot-item-v1` + U(S,id,device,slot,rows,raw_bytes)). Staged and withheld hashes use the identical descriptor.
- Each batch digest is H(`pilot-batch-v1` + U(batch_id,first_id,n,epoch,commit_id) + all member hashes in ID order). Batch and acceptance commit IDs start at 1 and continue across ranges.
- Starting at D30, update A = H(`pilot-link-v1` + previous A + batch digest). Record A at the exclusive end position of each acceptance range. The final A is the acceptance digest for that phase.
- The visible receipt root is H(`pilot-root-v1` + U(S,B,F) + D30 + final A). A separate verifier can reconstruct the exact expected contents directly from the three inputs.

## Limits

This is a compact, single-host developer exercise. Thirty summary rows represent the earlier revisions. The full profile claims 15 million prior receipts without materializing them. Local coverage markers share the writer's database. Authority is a synthetic input. A separate grader can check content, but the fixture provides no independent custody, replica, distributed lease, physical history or network model. A process kill does not demonstrate power-loss durability. The drill excludes actual 52 GB payload replay, 209.8 million compiled rows, timed arrivals, service competition, external acknowledgments, and the 45-second, 90-second or 75-minute qualification gates. Record observed duration and disk use as measurements of this compact profile only.
