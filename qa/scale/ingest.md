# Intake and restart under a fixed clock

**What this answers**

Could a single ordered writer keep up with the synthetic ledger if it actually had the specified service times? A Clear finding concerns this calculation only. No source payloads, reader, durable store, authority, worker processes, or hardware timings enter it. It does not qualify S5. Use the authority and successor studies for those separate checks.

Start with `withheld`, then try `six-cap`. Both cover all items before minute 75 under the example assumptions. A six-item limit leaves too little time for the rest of the work. It finishes 20.9242 seconds late. The eight-item baseline has 44.1883 seconds to spare. In `serial-hot`, even receipt coverage runs past minute 75, with 5,000 items still waiting at the deadline.

## Frozen workload

Twin 3.3 §§30, 31A–C and 32U/V/Y/Z provide the totals and thresholds. These choices specify the synthetic fixture where the architecture leaves room.

- Device and slot numbers start at zero. The ID is `device × 50 + slot`. All 50 items share their device's scheduled instant. One partition, tenant, run and authority generation start the study. Slots have no parent dependencies or children.
- Devices 0–9,799 have 1,000 rows each. The last 200 have 1,000,000 each. Divide rows evenly across slots and number them consecutively from zero. Each slot has 41,943 other bytes plus 150 per row. Slots 0 and 1 receive one extra byte each. This gives exactly 2 MiB of other bytes per device.
- The 500,000 IDs cover 209,800,000 rows and 52,441,520,000 source bytes. In skewed profiles the last 125,000 items contain 202,300,000 rows and 35,587,880,000 bytes.
- The frozen and covered SHA-256 commitments both start with the ASCII domain `twin.s5.ledger.v1` plus one zero byte. Append each record in ascending ID order as six little-endian unsigned 32-bit words. They represent ID, scheduled microseconds, released microseconds, bytes, first row, and row count. The covered set includes the first observation of each original ID. Missing work has infinite age. A repeated ID earns no replacement credit.
- History is a range reference. The digest starts with `twin.s5.history.v1\0epoch1\0settled\0` where each `\0` denotes a zero byte. For each day 1 through 30 append the day number, inclusive first position and exclusive end as little-endian 64-bit words. Each day spans 500,000 positions. The 15,000,000 historical receipts and their objects are assumed settled. The calculation checks this reference and scans the current suffix. It does not recreate the historical objects.

| Input profile | Device schedule | Source release |
|---|---|---|
| `uniform` | Every 360 ms from zero | On schedule. Every item has a 120 s age limit. |
| `heavy_late` | First 7,500 every 440 ms, then 2,500 every 120 ms from 55:00 | On schedule |
| `withheld` | Same skew | All burst bytes held until 60:00. Stop the old writer at that cut. Require 375,000 covered suffix positions. |
| `active_crash` | Same skew | Release only IDs 375000–375015 at 59:50. Cover eight and lose their acknowledgments. Stage eight more. Stop the writer at 60:00 with 375,008 covered suffix positions. |

Only a complete, ordered suffix with the right checkpoint, zero lag, current authority and no open transfer can reopen. The active trial resolves the first eight by lookup. It reads the next eight again after restart. Their 359,544 bytes count twice in charged reads and once in coverage. No clock is reset. The five-minute bars use intervals open on the left and closed on the right, from zero through minute 80. Later bytes are reported separately.

## Edit the clock

All quantities are integers. A rate calculation rounds upward to the next whole microsecond when necessary. One cursor retains pending source demand and one fixed array of 500,000 coverage times records the outcomes. At most eight slots can enter one transaction. No full payloads are allocated.

| Field | Accepted range and meaning |
|---|---|
| `regular_slots`, `burst_slots` | 1–8 compatible items. Only skewed profiles use the burst limit. The owner flushes on the limit, after 75 ms of ready wait or at final drain. Eligibility can precede service. |
| `cycle_us` | 1–1,000,000 µs per transaction, including verification and covered commit. The 12,500 µs example already includes the planning reserve on a 10 ms cycle. Partial batches cost a full cycle. |
| `read_bytes_per_s` | 1,000,000–1,000,000,000,000 bytes/s. Take the larger of cycle duration and read time for each batch. Reads are charged when attempted, including aborted work. Standalone staging pays the byte-read time. A staging read starting before the cut counts as a full attempt. A finish after the cut earns no staged credit. |
| `suffix_receipts_per_s`, `rows_per_s` | 1–1,000,000,000 per second. The former applies to the interruption scan and the latter to indexing the entire ledger. |
| `fence_and_reopen_us` | 0–900,000,000 µs added to the suffix scan. The example uses 7,499,200 µs. At 10,000 checks/s the active suffix costs 800 µs more than the withheld suffix. |
| `drain_us` | 0–900,000,000 µs of final work before indexing, starting after minute 60 and the last transaction. |
| `validation_queue_us`, `validation_work_us` | 0–900,000,000 µs each. Both count from completion of the final immutable vector. |

The first 375,000 skewed items must be covered by 55:01. Each regular item has 120 seconds and each designated burst item has 900 seconds from schedule. A safe restart must take at most 45 seconds. Validation has at most 90 seconds and a checked root is due by 75:00. Equality passes. A complete but late root still appears in the results and fails its deadline. A missing item or a suspended restart withholds the root.

## Fault controls

Set `fault` to `none` for baseline operation. Use one control at a time.

- `stale_checkpoint`, `missing_suffix`, `lagging_standby`, `open_transfer`, `lost_authority` and `early_release` require an interruption. They respectively restore day 29, omit one suffix entry, leave one position unreplayed, leave a transfer pending, remove the current authority, or release one extra item at 59:50. Safe suspension still blocks a successful recovery claim.
- `lost_heavy` removes the last receipt. `duplicate_for_loss` replaces it with the preceding equal-weight ID. Both leave 20,000 rows without coverage even when all scheduled bytes were charged.
- `exact_retry` repeats the final covered ID. `abort_batch_once` aborts the first transaction beginning in the heavy range and retries its entire contents. Both consume time and additional bytes. A complete replay still covers each identity once.

The observation array represents simulated receipt coverage. Authority, object durability, independent reference custody, per-lock timing, realistic contention, five retained repetitions, service throughput and correct reader answers all need separate evidence. The virtual successor event accounts for time and intake eligibility alone.
