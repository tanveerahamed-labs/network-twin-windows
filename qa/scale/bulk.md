# Bulk study — eight slots through handover

Use **steady** to ask whether a proposed service budget leaves room for all 1,000 original classes, the required 67 successor classes and continuous replacement work. Twin 3.3 §§32, 32U, 32W, 32Y and 32Z define the schedule. R79 covers rolling progress and deadlines. R120 covers the fixed successor replay.

**Try window-trap next.** Eight jobs dispatched at 504 seconds take 192 seconds instead of 24. All 16 fixed windows still have at least 72 valid results. The interval (384, 684] contains only 40. A total or a five-minute dashboard alone would miss the failure.

## Edit the two schedules

Enter whole microseconds. A is the selected primary trial. B is the comparison without an injected fault. Both use the same cost profile and successor. The inputs are assumptions about virtual time.

| Field | Meaning and inclusive range |
|---|---|
| `primary_us`, `comparison_us` | A and B base computation times before minute 75, each 5,000,000–600,000,000 |
| `successor_us` | Both schedules’ base computation time for new work from minute 75, same range |
| `stratum_step_us` | Each tier above the first adds this much computation, 0–30,000,000 |
| `validation_us` | Time from computation to checked answer, 0–60,000,000 |
| `refill_us` | Delay after each terminal event, 0–300,000,000. Try 100,000 then 100,001 |
| `trial` | Choose the control below. Changing timings can remove its target. An unreached control cannot clear |

| Example | Trial | Change in A |
|---|---|---|
| steady | `steady` | No fault |
| window-trap | `window_gap` | Add 168 seconds to dispatches in [504, 520) seconds |
| slow-refill | `pause_replacement` | First replacement leaves one slot empty for at least 100,001 microseconds |
| missing-proof | `missing_proof` | Original 67 lacks the last witness and retains an unresolved frontier |
| stale-root | `stale_root` | Required 1 answers from the old root |
| substitution | `substitute_class` | Replace Required 67 with an otherwise unused class of the same tier |
| lost-inflight | `lose_in_flight` | Cancel the first earlier job spanning minute 75 |
| timeout | `timeout` | First replacement times out 300 seconds after dispatch |
| drain | `undrained` | The first job that would finish after minute 80 remains pending at minute 85 |

A requested fault that never occurs holds the exercise. A completion exactly at minute 75 does not span the cut. A completion exactly at minute 80 is not a late job. Timing retains unrounded microseconds.

## Read the evidence

The eight slots start at time zero. Each next dispatch uses the earliest available slot, breaking ties by slot number. Its release includes validation. The driver may leave each slot empty for at most 100 ms through minute 80. Earlier jobs keep their root and deadlines. New dispatches from minute 75 use the successor. The first 67 must be Required 1 through 67 in order. They have a separate ID space. Replacements then continue.

All original classes wait from time zero. Classes 1–67 are due by minute 5, the next 67 by minute 10 and so on through 938 by minute 70. Classes 939–1,000 are due by minute 75. All dispatches also have a 300-second lifetime. An earlier deadline always wins. Original wait measures dispatch time from zero. If any original lacks a valid dispatch binding, the study reports that the full wait cannot be established. Each of the four repeating difficulty tiers needs 250 valid original results.

The first 16 bars show A’s distinct verified completions in fixed windows. The final two show the weakest rolling count in each schedule. Every (t − 300 s, t] must contain at least 67 for t from 300 through 4,800 seconds. Each arrival and expiry is checked at its exact integer microsecond. Events exactly at the right edge enter while those at the left edge leave. Tied completions from different classes all count. No dispatch starts at or after minute 80. Remaining work may finish through minute 85 within its own deadline, with zero rolling credit.

For the default settings the model predicts 1,446 and 1,246 valid completions strictly before minute 75, rolling minima of 94 and 80, and eight outstanding jobs at each cut in each schedule. Both required sets must contain all 67 matching, verified results. Equal early counts leave this comparison unproven. A failed, canceled, refused, late, unproved or pending dispatch blocks its schedule even if enough other classes complete.

## What the fixture proves

`simulate` returns a bounded ordered ledger, one `Dispatch` per job with its slot, class, root, tier and terminal result or pending state. `grade_trace` accepts the same typed records independently of the input or example, in dispatch order including ties, up to 8,000 rows. It reconstructs the required class sequence and clocks. `Audit` carries the full required answer map, first failure, tier totals, gaps and timing results. Keep the ledger to inspect every frontier, timeout and trailing job. `rolling_floor` alone expects prequalified timestamps and cannot verify identity.

The synthetic fixture encodes four eight-way choices and four members as 16,384 consecutive branch labels per class. Every label has one return and one to four witness labels according to tier. Three disjoint ID streams and two root labels select separate ranges. The grader checks exact range endpoints, the sum of all forward labels using the endpoint formula, the root and absence of an open frontier. A proof covers this compact fixture only. It supplies no measured solver timing, network-path validity, independently captured production answers, storage checks, live concurrency or five-run qualification.
