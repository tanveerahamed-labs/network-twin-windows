# Interactive requests under load

A writer can reopen on time while readers fail. In **blackout** the model holds displays for 45 seconds from minute 60. Of 10,800 inventory requests scheduled in the next 15 minutes, **480** miss the five-second deadline. That phase allows ten. Another three inventory requests were already waiting when the blackout began. They count against the first hour.

The study evaluates one fictional timing and answer scenario against Twin 3.3 Engineering Architecture §§32, 32W, 32X–Z. A Clear result applies only to the supplied model. No clock, device, live service, storage, real user response or publication is measured here. Team qualification still needs the independent inputs, actual reader and successor validation, concurrent ingest and bulk work, resource controls and worst of five retained runs per profile.

## Read the nine results

In each row, p95 and p99 must be **strictly below** their limits. Display **at** the deadline is on time. Each phase is scored independently by original scheduled arrival. Results may cross a phase or publication boundary without changing that assignment.

| Class | p95 | p99 | Deadline | 0–60 min requests / misses allowed | 60–75 min | 75–80 min |
|---|---:|---:|---:|---:|---:|---:|
| Inventory | <1 s | <3 s | ≤5 s | 43,200 / 43 | 10,800 / 10 | 3,600 / 3 |
| Exact flow | <3 s | <8 s | ≤12 s | 18,000 / 18 | 4,500 / 4 | 1,500 / 1 |
| History | <2 s | <6 s | ≤10 s | 10,800 / 10 | 2,700 / 2 | 900 / 0 |

Sort every scheduled latency in the cell. Use one-based rank `ceil(n × percent / 100)`. Timeouts, refusals, rejections, cancellations, incomplete work and late displays each cost one miss at infinity. The maximum miss count is `floor(n / 1000)`. An incorrect answer, wrong client or root, stale proof, misbound cursor, impossible time, missing record, duplicate record or unknown ID blocks the rehearsal. An incorrect late answer still blocks it. The nine bars show **miss counts only**. Check the findings for the percentile, identity and mandatory probe decisions. A zero budget for final history means no misses allowed.

Try **percentile**. Of 10,800 recovery inventory replies, 541 take exactly one second. Rank 10,260 is one second, which fails even with zero misses. Edit the count to 540 and rank 10,260 falls to 220,000 µs. Try **mandatory**. A single late successor insertion check at ID 90,001 blocks the run despite two inventory misses left. Set `first` to 4 to move that same delay to ordinary inventory ID 90,007.

## Edit a scenario

All timing fields are integer microseconds. The three base delays are `inventory_us`, `exact_flow_us` and `history_us`. The default uses 220,000, 760,000 and 400,000 µs. Set `blackout_start_us` and `blackout_duration_us` to hold displays due in the half-open interval until its end. Zero duration disables it. The model releases them together and assumes no further queue. Each delay and the blackout end must be in 0 through 4,812,000,000 µs.

Use up to 256 disjoint ranges in `edits`. Each selects a phase (`first_hour`, `recovery`, `continuation`) and a class (`inventory`, `exact_flow`, `history`). The first ordinal is one-based within that pair. A count must be positive and fit in the cell. This is the input for **mandatory**.

```json
{
  "inventory_us": 220000,
  "exact_flow_us": 760000,
  "history_us": 400000,
  "blackout_start_us": 3600000000,
  "blackout_duration_us": 0,
  "edits": [{
    "phase": "continuation",
    "class": "inventory",
    "first": 1,
    "count": 1,
    "effect": {"kind": "display_after", "elapsed_us": 5000001}
  }]
}
```

`display_after` replaces the base delay before the blackout. All other effects take only `kind`. Choose `timeout`, `refused`, `rejected`, `canceled`, `incomplete`, `wrong_root`, `incorrect`, `stale_proof`, `misbound_cursor`, `wrong_history_anchor` (history only), `missing_id`, `duplicate_id` or `unknown_id`. A timeout supplies a terminal observation. A missing ID removes that observation entirely.

## Reproduce the ledger

The following are local fixture choices. Each second uses the same 20 slots, spaced 50 ms apart, in order `IFIHIFIIHIFIIFIHIIIF` for inventory, exact flow and history. ID is one plus the zero-based slot across the whole run. Client is `1 + (second + slot_in_second) % 20`. Every client gets 2,880 inventory, 1,200 flow and 720 history requests regardless of latency. The first 90,000 IDs request the previous root. The last 6,000 use the successor, including history. The last flow arrives at 79:59.950 and is due at 80:11.950, inside the 80:12 drain horizon.

The fixed successor controls cover 200 fictional heavy Orders subjects and one Billing subject. These are query fixtures independent of the ingest device counts. In the final 300 seconds use the first two seconds of each three-second group plus the last second. Each selected second carries inserted, closed deletion and unchanged inventory checks in slots 0, 2 and 4, anchored history in slot 3 and a 20-transition flow in slot 19. These 603 inventory, 201 history and 201 flow checks are included in the final denominator. Any failed control independently blocks the run.

Rust callers can iterate `schedule()` and supply their own terminal `Record` stream to `score(records)`. Use `simulate(&input)?` for the editable generator. At most 192,000 records are admitted in any order. Each display supplies an absolute `at_us` and typed answer. The grader reconstructs the schedule, root and reference by ID and computes every count, issue and latency. The answer key models 100 contiguous inventory rows, flows of 1–20 transitions, 30 historical revisions, control witnesses and synthetic proof bindings. Its scope is limited to these fields. It cannot establish real result contents or proof validity. The desktop input carries compact edits only.
