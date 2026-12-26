# Capacity | Will the work fit?

Use the **Eight items with a heavy tail** example, then change one assumption at a time. This is an offline calculation under Twin 3.3 §§30–31C. The example limits are invented for comparison. No equipment, storage, transfer, timing or permission has been checked.

## Where to look first

| Example | Decision | What changes |
|---|---|---|
| `heavy-late` | Clear | The selected eight-item case has 44.1875 seconds left. The failure at six is a comparison. |
| `four-slot-site` | Block | Fleet slots still fit. One site needs 54 whole-visit slots and has four. At least 420 visits would be missing even if the shortest went first. |
| `missing-limits` | Hold | Account and uplink evidence is absent. A supplied zero blocks positive demand. |
| `r77-six` | Block | Six handle the offered peak but miss publication by 20.9167 seconds. |
| `seven` | Clear | The serial budget has 16.2857 seconds left. |
| `cycle-edge`, `cycle-over` | Clear, Block | Eight fit at 12,262,400 ns per cycle. One more nanosecond costs 19.531250 microseconds over the late group. |
| `light-tail` | Clear | The same 125,000 late items imply 2.5 million rows instead of 202.3 million. Heavy devices move earlier. |

The worst selected finding wins. **Clear** applies to the stated arithmetic only. **Hold** means evidence is missing or a conservative bound cannot decide the limit. **Block** identifies a violated planning constraint. Malformed inputs cause errors. The chart compares publication times in milliseconds rounded upward. Decisions use integer ratios before rounding.

## Edit the source assumptions

Use whole numbers. A field ending in `_bp` uses basis points, so 8,000 means 80%. All percentages range from zero to 10,000 except where noted.

- **fleet**, **site** and **late** each contain light and heavy device counts. The fleet holds up to 100,000 devices. Site and late are nonempty subsets by class and may overlap. Leave at least one early device. The groups describe counts, with no device identities.
- **visit** sets light seconds (1–3,600), heavy duration in whole light units (1–100), light and heavy rows (1–10 million each, heavy at least light), and items per device (1–1,000). Other raw bytes are 0–100 million per device. Raw and derived bytes per row are each 1–1,000.
- **source** sets the window (2–86,400 seconds), the final segment (at least one second, shorter than the window) and positive utilization. Retry work consumes time. Retry payload adds raw bytes to both storage and transfer. Wire overhead multiplies transfer only.
- **storage** uses 1–366 captures, 1–8 total copies, free space below 100% and optional costs entered as `extra_retained_bytes` across all captures and copies before free space. Enter zero to exclude those costs. Include logs, indexes, quarantine and staging explicitly if material.
- **supply** has separate fleet, account and site limits (0–100,000 slots each), longest serial prerequisite time in seconds (up to one billion), usable uplink in decimal bits per second and total storage in bytes. Byte and bit-rate inputs cap at 9 quadrillion. Use `null` or omit a supply member when unknown. Keep the supply object.

For 10,000 devices the raw work is 708,000 seconds. The raw floor is 197 slots. Applying retry and utilization before rounding gives 259 pooled slots. A reserved slot holds 45 light units, including at most four ten-unit heavy visits. Taking the larger of the total-unit and heavy-count ceilings gives 263. If one required visit cannot fit, adding slots cannot help. Fixed ceilings are checked separately and never added together. A real schedule still needs site assignments, dependencies and a compatible ordering.

Storage includes full raw and derived captures with no compression. Free space is reserved by dividing by the usable fraction. GiB and TiB use powers of two. The link check takes the largest whole bit-per-second floor across the full, early and late intervals. Shorter peaks can require more.

## Read the recovery calculation

**replay** separates a single-item comparison hold (1–1,000,000 microseconds) from the selected batch (1–8 compatible items, 1–1 billion ns per full cycle). Efficiency must be positive. Enter 1–1 billion rows per second for the complete processing path. Reopen, drain and validation inputs cover 0–3,600,000 ms each. Reopen and validation have independent 45 and 90 second limits.

The replay assumes saved items, even if collection fails. All late bytes wait until the cut. Effective pace equals unique covered items per cycle times efficiency divided by cycle time. Include reads, waits, conflicts, commit and durable coverage in that cycle. Apply the reserve once. Use 10,000 basis points for an already effective rate represented by a cycle.

For R77, subtract 45 seconds to reopen, 1 to drain, 524.5 to process all rows and 90 to validate from 900 seconds. Covering 125,000 late items in 239.5 seconds requires about 521.921 per second. Six every 10 ms at 80% yield 480 per second. That beats 416.67 offered but misses recovery. The formula uses mean throughput with a separate partial-flush allowance. If the final partial batch costs more than the declared drain, a second check adds only the uncovered fraction. The selected estimate can no longer clear if this minimum complete-cycle cost would exceed the window.

## The two 900-second checks

The selected publication estimate starts at the replay cut. Include reopening, late acceptance, drain, all rows and validation. Exactly 900 seconds passes the publication check. A mean-rate estimate over the limit blocks. If it fits but the uncovered final cycle alone would overrun, the whole-cycle finding holds pending a compatible replay. The selected time, margin, finding and chart all include that correction. The recovery finding gives both the mean-rate cycle ceiling and the tighter limit that also admits a complete final cycle.

The burst age clock starts at the original scheduled offer (§32). The planning input does not identify the order in which late items finish. To cover the oldest possible item, add the full final segment, reopening, late acceptance and drain, including any uncovered fraction of the last cycle. This upper bound excludes later indexing and validation. It clears at or below 900 seconds. A larger bound leaves age on Hold because actual acceptance order can still decide it. An upper bound that is too loose does not prove an observed miss. The overall result uses the worst selected finding.

For 120,000 late items in complete groups of four at 8.75 ms per cycle and 75% efficiency, acceptance takes 350 seconds. Reopening takes 45 s and drain takes 1 s. Processing all 105 million rows at 250,000/s takes 420 s. Validation takes 84 s. Publication at 45 + 350 + 1 + 420 + 84 = 900 seconds clears. For a 600-second final segment the separate age bound is 600 + 45 + 350 + 1 = 996 seconds. The age finding holds. With a 504-second final segment and the same costs this bound is exactly 900 seconds. At 505 it is 901 seconds.

Individual ages, item compatibility, identity conservation, contention, actual recovery and publication still need the independent replay and load tests in §§32–32Z. The planning result grants no concurrency or release authority.
