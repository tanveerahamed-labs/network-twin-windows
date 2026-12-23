# Local telemetry playback and alarm correlation

This synthetic file study asks whether the selected signal failed during the requested history and how much of that history is supported. It never subscribes, sends notifications or claims hardware qualification. Each replay uses only supplied evidence. Retain earlier cuts by adding them to "earlier" when selecting a successor.

## Valid document

The snapshots bracket an observed failure. The first heartbeat is missing and the later healthy snapshot does not repair the gap. The two external alarms share a window with that failure. The cause stays unknown.

~~~json
{
  "format": "ntwin-extend/1",
  "kind": "stream",
  "input": {
    "signal": {"tenant":"a","source":"sensor","scope":"site1","observer":"west","subscription":"s","generation":1,"path":"/ports/1","filter":"all","service":"booking","identity":"port1-v1","dependency":"uplink1"},
    "start": 0, "stop": 50, "mode": "fixed", "sample_period": 10,
    "heartbeat_period": 10, "grace": 1, "max_age": 5, "sequenced": true,
    "cut": {"event":20,"known":24},
    "earlier": [{"event":10,"known":11}],
    "rows": [
      {"id":"first","signal":{"tenant":"a","source":"sensor","scope":"site1","observer":"west","subscription":"s","generation":1,"path":"/ports/1","filter":"all","service":"booking","identity":"port1-v1","dependency":"uplink1"},"kind":"snapshot","event":0,"known":0,"uncertainty":0,"state":"up"},
      {"id":"outage","signal":{"tenant":"a","source":"sensor","scope":"site1","observer":"west","subscription":"s","generation":1,"path":"/ports/1","filter":"all","service":"booking","identity":"port1-v1","dependency":"uplink1"},"kind":"sample","event":10,"known":12,"uncertainty":0,"seq":1,"state":"down","counter":0},
      {"id":"steady","signal":{"tenant":"a","source":"sensor","scope":"site1","observer":"west","subscription":"s","generation":1,"path":"/ports/1","filter":"all","service":"booking","identity":"port1-v1","dependency":"uplink1"},"kind":"sample","event":20,"known":20,"uncertainty":0,"seq":2,"state":"up","counter":1},
      {"id":"pulse","signal":{"tenant":"a","source":"sensor","scope":"site1","observer":"west","subscription":"s","generation":1,"path":"/ports/1","filter":"all","service":"booking","identity":"port1-v1","dependency":"uplink1"},"kind":"heartbeat","event":20,"known":21,"uncertainty":0,"seq":3},
      {"id":"last","signal":{"tenant":"a","source":"sensor","scope":"site1","observer":"west","subscription":"s","generation":1,"path":"/ports/1","filter":"all","service":"booking","identity":"port1-v1","dependency":"uplink1"},"kind":"snapshot","event":20,"known":22,"uncertainty":0,"state":"up"}
    ],
    "alarms": [
      {"id":"external1","signal":{"tenant":"a","source":"sensor","scope":"site1","observer":"west","subscription":"s","generation":1,"path":"/ports/1","filter":"all","service":"booking","identity":"port1-v1","dependency":"uplink1"},"start":9,"end":11,"known":12,"uncertainty":0},
      {"id":"external2","signal":{"tenant":"a","source":"sensor","scope":"site1","observer":"west","subscription":"s","generation":1,"path":"/ports/1","filter":"all","service":"booking","identity":"port1-v1","dependency":"uplink1"},"start":10,"end":12,"known":13,"uncertainty":0}
    ]
  }
}
~~~

## Wire fields and bounds

All objects reject extra fields. Fields are required except those marked optional, which permit omission or null. Times are unsigned 32-bit integer seconds on a single synthetic clock. Zero is a valid time. Arithmetic is widened for deadlines. IDs are opaque, case-sensitive, nonblank text without control characters or surrounding whitespace, up to 64 UTF-8 bytes. Signal strings follow the same rule with a 128-byte limit. Use an explicit filter such as "all" and the full path including its prefix.

- The input selects one exact "signal". Every row and alarm repeats that signal shape. Its strings are "tenant", "source", "scope" (authority realm), "observer", "subscription", "path", "filter", "service", "identity" (an incarnation asserted for this lifetime), "dependency". "generation" is an unsigned 32-bit number. An alarm names its affected signal. Another scope, dependency, identity, generation or observer never substitutes. No address-based identity inference.
- "start" and "stop" are inclusive lifetime bounds. "cut" and up to three "earlier" cuts each contain "event" and "known". Require start <= event <= stop and event <= known. Each earlier cut must precede the selected cut in at least one coordinate and cannot exceed it in either. No repeats. Omitted "earlier" defaults to an empty list.
- "mode" is "fixed" or "on_change". "sample_period" and "heartbeat_period" are optional positive seconds. A fixed signal needs a sample period. An on-change signal needs independent heartbeat and sequence coverage for continuity. "grace" is an unsigned delivery allowance and "max_age" is the maximum current-state age in seconds. "sequenced" is a boolean. Expected ticks begin one period after start. An exact tick is due at known >= tick + grace when tick <= event. A missing tick with time left is pending. No allocation depends on the number of elapsed ticks.
- "rows" is an array of 0 to 48 records. Each has "id", "signal", "kind", "event", "known", optional "uncertainty" (unsigned seconds of clock error), optional "seq" and "counter" (unsigned 64-bit integers), and optional "state" ("up" or "down"). Kinds "sample", "snapshot" and "update" can carry measurements. "snapshot" is an independent full observation. "heartbeat", "sync" and "restart" carry no measurements. A sync cannot supply a baseline. Sequences apply to sample, update, sync and heartbeat within a restart epoch. A measured zero counter is an observation. A decrease breaks counter continuity. No rate is inferred across a gap or reset.
- "alarms" is an array of 0 to 24 records with "id", "signal", inclusive "start" and "end", "known" and optional "uncertainty". A group requires distinct, consistent external IDs and a common guaranteed window on the selected signal. Overlap chains do not prove a common window. An alarm alone cannot prove failure. No notifications are emitted.

## Replay and reason IDs

Playback excludes receipts whose nominal delivery follows the knowledge cut. For the selected signal, a row time or an alarm end time outside the event window is excluded before comparing IDs only if its source bound proves it lies outside. Distinct receipt times for the same payload represent repeated delivery. Count it once, keep its witnesses, and use the first known time. Conflicting IDs or conflicting sequence slots are quarantined. Other established failures remain visible. A missing clock bound or an ambiguous boundary cannot certify coverage. Earlier summaries are informational, ordered deterministically, and retain their own cut and evidence. Original rows stay available through pointers. The selected cut controls the decision.

**Block** means an admitted down observation at this cut even after a later up. **Hold** means incomplete coverage, ambiguity, unsupported expectations or lack of a fresh state without an established failure. **Clear** means a fresh up and supported coverage for the declared synthetic obligations only. It cannot rule out an unmeasured transition. A malformed shape, invalid lifetime, inverted interval, oversized input or zero period returns an error.

Stable finding IDs include "stream.history", "stream.current", "stream.playback", "stream.cause", "stream.failure", "stream.sample_gap", "stream.heartbeat_gap", "stream.sequence_gap", "stream.counter_reset", "stream.baseline", "stream.restart", "stream.pending", "stream.clock", "stream.duplicate", "stream.conflict", "stream.excluded", "stream.coverage", "stream.alarm_group", "stream.alarm_unmatched", "stream.earlier", "stream.late" and "stream.empty". Conditional findings appear only when applicable.

The checks cover R17 and R30 in the local synthetic profile. Preserve the original failure and later health, split historical coverage from freshness, distinguish missing from zero, expose late delivery and resets, avoid accidental joins and replay earlier knowledge without future evidence.

A stream.liveness finding identifies on-change silence without an independent heartbeat after the epoch start. A disputed counter does not invalidate an independently agreed condition.

## Interpretation notes

A later sample can fill historical event coverage, but a late heartbeat cannot retroactively satisfy liveness. A known time interval crossing either cut remains ambiguous. If the state agrees but the counter conflicts, only the counter is disputed.

The summary, earlier views and `stream.failure` give an exact second only
when the source error is zero. A down reading at 10 ± 1 s is one observation
somewhere in [9, 11] s. Its receipt time and the duration of the outage are
separate questions.

## Disputed readings

Reuse of a sequence number is only conclusive when a visible restart has a complete time interval strictly between the two complete reading intervals. An ambiguous boundary cannot separate epochs. A visible same-slot conflict can invalidate a reading even if its own clock cannot support a positive claim. Later knowledge and unrelated signals remain outside the comparison. Independent observations are preserved.

When agreeing readings share a nominal time, the strongest supported lower time bound establishes freshness. A heartbeat must meet its earliest possible deadline to prove timely delivery. Between possible deadlines, timeliness remains open. Alarm identifiers with separators or whitespace are quoted to preserve their boundaries.

## Receipt time in stream and incident studies

This amendment applies to synthetic `ntwin-extend/1` stream inputs and to the
stream object inside an incident. All times and errors are whole seconds.
The source observation and the time the study learned of it have separate
checks.

### Declaring the receipt clock

The optional study-level field `receipt_error_seconds` belongs at
`/input/receipt_error_seconds` or `/input/stream/receipt_error_seconds`.
It accepts an unsigned 32-bit integer, null or omission.

| Value | Bound used for each receipt |
| --- | --- |
| Omitted or null | Use that row or alarm's own `uncertainty`. An unknown value gives no usable receipt bound. |
| 0 | The study declares an exact local receipt clock. |
| Positive integer | The study declares this independent error bound for every row and alarm receipt. |

The built-in synthetic examples explicitly declare zero to preserve their
exact local delivery times. An input file that omits the field uses the
shared bound. An older file with nonzero uncertainty may therefore need a
later knowledge cut before the same evidence qualifies. Declare a separate
bound only when the receipt clock supports it. The file supplies the assertion.
This study cannot verify the underlying clock.

### Interpreting one cut

Let `E` and `K` be the inclusive event and knowledge cuts, `t` the nominal
source time, `e` the source uncertainty, `k` the nominal `known` time and
`r` the receipt error from the table.

* A receipt with `k > K` stays invisible even if its possible interval reaches
  back across the cut. It cannot change an earlier summary.
* A relevant receipt with `k <= K` and either an unknown `r` or `k + r > K`
  appears in the ledger as unsettled. Its `stream.clock` finding leaves
  history partial. It cannot establish a reading, denial, counter, restart,
  tick, alarm group or incident link. It cannot dispute another receipt by
  ID or sequence. A possible competing latest state can leave freshness
  unresolved. A repeated copy of an admitted payload cannot displace it.
* Once `k + r <= K`, the existing source checks still apply. A reading
  needs `t − e >= start`, `t + e <= E` and `t + e <= k`. An alarm uses
  its earliest possible start and latest possible end for these checks.
  Its guaranteed core `[alarm.start + e, alarm.end − e]` must be nonempty.
  A missing source bound cannot establish a reading or an alarm even with
  an exact receipt clock. A settled but source-limited claim can still
  challenge its own visible ID or sequence slot under the existing rules.
* The first qualifying delivery supplies a repeated observation once.
  Original receipts keep their own times and witnesses. Every earlier cut
  reruns the same checks. A separate admitted down reading still gives Block.

Consider a snapshot at 21, received exactly at 23, with E = 20 and K = 24.
With zero source error the snapshot is outside the window. With ±1 s it
might be at 20. Omitting the source error or supplying null also leaves that
possibility open. In these last cases the ledger and `stream.clock` cite the
snapshot, but it cannot establish a down reading. The same rule applies to an
alarm ending at 21. A clock-limited alarm alone leaves the current reading
unchanged. At K = 22 neither receipt is visible.

An unsettled observation that agrees with a fresh admitted state leaves the
freshness finding unchanged. It cannot supply a newer timestamp, cure a stale
reading or provide a baseline. For example, take exact up snapshots A at 1
and B at 2 with nominal receipts 2 and 3, each with ±1 s receipt error.
At E = 2 and K = 3, A qualifies and B is unsettled. With a maximum age of
5 s and no other gaps, `stream.current` is Clear on A alone. History and the
overall replay stay on Hold. A possible down reading or restart at 2 instead
would also put the current state on Hold.

For example, take a down update at second 10 with source error 1, nominal
receipt 14 and event cut 13. Two alarm intervals from 8 through 12 carry
the same error and receipt time. Their guaranteed cores both span 9 through
11. With the default shared bound the receipt interval is 13 through 15.

| Knowledge cut | What the study can establish |
| --- | --- |
| 13 | The nominal receipts are still in the future. No ledger entries. |
| 14 | The receipts are visible and unsettled. No admitted down reading or alarm group. |
| 15 | The receipt bound fits. The down reading and the alarm group now qualify. |

An independently exact receipt clock moves eligibility to 14 in this example.
Source time and the alarm cores remain unchanged. The incident study uses
only the selected replay's admitted evidence. Its client result still comes
from the journey, and comparison still requires the common clock and binding.
In an incident link, the printed `known` value is nominal. The stream ledgers
give the applicable receipt errors and the original witnesses.

## Delivery deadlines

To prove timeliness, the latest possible receipt must meet the earliest
possible deadline, `k + r <= t − e + grace`. A definite delay requires
`k − r > t + e + grace`. Between these cases timeliness is unresolved.
A nominal reversal of delivery order establishes an inversion only when
the source intervals and receipt intervals separately prove that order.
Upper endpoints and deadlines use widened arithmetic. Lower receipt endpoints
below zero cannot establish delay against any nonnegative deadline.

For a heartbeat at 10 with an exact source clock and one second of grace,
receipt 11 ± 1 is compatible with arrival on either side of the deadline.
It cannot certify independent liveness or fill that scheduled heartbeat.
A missing heartbeat count identifies an obligation without proven timely
delivery. A settled late sample can still supply its own historical value.
No missing tick implies a zero, an outage or a cause.

## Ordering overlapping observations

Independent readings at the same nominal second establish simultaneous values only when both source times are exact. If either time has a nonzero error, keep both admitted observations and check their possible order. A shared receipt ID or sequence slot still requires agreement about the same observation.

For agreeing states, take the strongest supported lower time bound when judging freshness. A wider interval cannot make a separate, recent reading older. An opposite observation that might be as recent keeps the latest state unresolved. A repeated receipt of the same observation cannot change its agreed state just because its counter is disputed. The disputed counter cannot prove a measured zero.

A snapshot and heartbeat after a restart must be later than every applicable restart interval. An intervening uncertain counter cannot conceal an earlier, provably larger reading. Compare supported counts in the same epoch and keep an ambiguous ordering open. A confirmed restart prevents a decrease across epochs from being attributed to one uninterrupted counter.

### Possible restarts

A restart receipt can leave continuity open even when its source interval
crosses the lifetime boundary or its delivery is unsettled. Only an admitted
restart can establish a new epoch. A visible marker that could fall between
two counts prevents a definite same-epoch decrease. A separate admitted down
reading stays in the history.

For example, consider an on-change stream starting with a snapshot at 10.
A restart at 11 ± 2 s could follow that snapshot even though its range
[9, 13] starts outside the lifetime. An update at 20 alone cannot restore
freshness. A new snapshot at 13 could coincide with the restart. A snapshot
at 14 is strictly later and can supply the new baseline. The same strict
ordering applies to a timely heartbeat. A tick can be recorded on time while
`stream.liveness` remains unresolved if a restart might follow it.

### Reading identifiers and time

A telemetry identifier can contain punctuation or a time phrase. The report quotes complex names as JSON strings so that one reading named "east at 9, west" is distinguishable from two independent observations. The ledger, alarm associations, current state and failure details use the same label. Simple identifiers made of letters, digits, dots, underscores and hyphens appear without quotes. The source still contains the original ID.
