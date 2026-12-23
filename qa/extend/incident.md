# Incident study · client failures and signal history

The incident study asks which admitted down readings coincide with a failed client stage. The headline decision grades the supplied clients. The signal decision describes one selected history at its own event and knowledge cut. A link gives a window for investigation. Cause, source authority, live behavior and actual delivery remain unknown.

All input is synthetic and offline. The study never opens a connection, sends an alarm, follows a path or collects evidence. The comparison permission and the common clock are assertions in the file.

## Start with the shared-window example

The morning client observes an application failure from 10,000,000 µs up to but excluding 10,180,000 µs. The independent monitor passes at another branch. A later client retry also passes. Both passes remain visible alongside the original Block.

A down update at second 10 becomes known at second 12. The update leaves the scheduled sample and heartbeat at second 10 missing. A fresh up at second 20 cannot reconstruct those gaps. Two distinct external alarms cover the down reading. The earlier signal cut at event 10 and knowledge 11 has no admitted down reading.

| Example | Client decision | What to inspect |
| --- | --- | --- |
| `shared-window` | Block | One linked failure, one down reading, two external alarms, missing sample and heartbeat, later health |
| `wrong-scope` | Block | Only the permitted vantage changed. No incident link |
| `no-overlap` | Block | The failed stage ends exactly at second 10. The down instant is outside it |
| `earlier-cut` | Block | The reading has yet to arrive at the selected knowledge cut |
| `client-clear` | Clear | Both clients pass. The independent signal history remains Block |
| `unbound` | Block | No permitted mapping. Matching labels and times cannot join these studies |

## A proven link alongside a possible overlap

This smaller case supplies only an application observation. The failed client stage remains established even though earlier stages are missing. Both unsequenced down readings have nominal source time 10 s and nominal receipt time 12 s. Only `outage` lies wholly inside the failed stage. Its receipt is exact. The possible source time of `edge-down` spans seconds 9 through 11. Its one-second error also applies to its receipt, so the replay needs a knowledge cut of at least 13 s to admit it. Open `incident.uncertain.failed` to see that reading and its original row. Its Hold leaves the proven `incident.group.failed` and the client Block intact.

The single alarm covers the linked reading. The separate signal study requires two distinct compatible alarm IDs to form an alarm group. The update includes one measured zero counter. The scheduled sample is still missing.

~~~json
{
  "format": "ntwin-extend/1",
  "kind": "incident",
  "input": {
    "shared_clock": true,
    "binding": {
      "scope": {"realm":"lab","subject":"desk-v2","service":"orders","vantage":"east"},
      "observer": "client-log",
      "signal": {"tenant":"a","source":"sensor","scope":"lab","observer":"watch","subscription":"s","generation":1,"path":"/api/status","filter":"all","service":"orders","identity":"desk-v2","dependency":"orders-api"}
    },
    "journey": {
      "attempts": [
        {"id":"morning","kind":"client","access":"wan","scope":{"realm":"lab","subject":"desk-v2","service":"orders","vantage":"east"},"from_us":8000000,"until_us":13000000}
      ],
      "observations": [
        {"id":"failed","attempt":"morning","scope":{"realm":"lab","subject":"desk-v2","service":"orders","vantage":"east"},"observer":"client-log","resource":"orders-api","stage":"application","outcome":"fail","from_us":10000000,"until_us":10180000}
      ],
      "packets": []
    },
    "stream": {
      "signal": {"tenant":"a","source":"sensor","scope":"lab","observer":"watch","subscription":"s","generation":1,"path":"/api/status","filter":"all","service":"orders","identity":"desk-v2","dependency":"orders-api"},
      "start":0, "stop":30, "mode":"fixed", "sample_period":10,
      "grace":1, "max_age":5, "sequenced":false,
      "cut":{"event":12,"known":13},
      "rows": [
        {"id":"outage","signal":{"tenant":"a","source":"sensor","scope":"lab","observer":"watch","subscription":"s","generation":1,"path":"/api/status","filter":"all","service":"orders","identity":"desk-v2","dependency":"orders-api"},"kind":"update","event":10,"known":12,"uncertainty":0,"state":"down","counter":0},
        {"id":"edge-down","signal":{"tenant":"a","source":"sensor","scope":"lab","observer":"watch","subscription":"s","generation":1,"path":"/api/status","filter":"all","service":"orders","identity":"desk-v2","dependency":"orders-api"},"kind":"update","event":10,"known":12,"uncertainty":1,"state":"down"}
      ],
      "alarms": [
        {"id":"external1","signal":{"tenant":"a","source":"sensor","scope":"lab","observer":"watch","subscription":"s","generation":1,"path":"/api/status","filter":"all","service":"orders","identity":"desk-v2","dependency":"orders-api"},"start":9,"end":11,"known":12,"uncertainty":0}
      ]
    }
  }
}
~~~

Change only the state of `edge-down` to `up` in this example. That update
could precede or follow the exact down reading at 10. The signal history
remains Block, with one linked down reading and one linked alarm.
`stream.clock` cites both rows and `stream.current` stays on Hold.
`incident.group.failed` cites only `outage` and `external1` as signal receipts.
The up update supplies no possible down link, so `incident.uncertain.failed`
no longer appears. Setting its uncertainty to zero as well would establish
a simultaneous disagreement and remove the link.

## Input contract

Use the ordinary `ntwin-extend/1` envelope. Its kind is `incident`. The input object has four named fields.

* `journey` is the required input object from [Client journeys](journey.md), without another envelope. Supply 0–8 attempts, 0–64 observations and 0–16 packet descriptors.
* `stream` is the required input object from [Signal history](stream.md), without another envelope. Supply 0–24 rows and 0–12 external alarm receipts. Up to three earlier cuts retain their own signal summaries.
* `shared_clock` is an optional Boolean. Only true permits a comparison. It declares the same epoch and time base. No offset, drift correction or implicit time conversion between unrelated clocks is available.
* `binding` is optional. When present, all three fields are required. `scope` is a complete journey Scope. `observer` is a journey identifier naming the client observation source. `signal` is a complete stream Signal. The binding explicitly maps this client vantage and observer to the named signal observer. The two observer labels can differ.

Optional fields accept null or omission. Extra fields, malformed objects and invalid source records are rejected. Empty evidence arrays are allowed. The source profiles still validate identifiers, counts, times, shapes and cuts. Receipt IDs and the binding's displayed signal observer and dependency must be safe report text. Directional override and isolate characters in those fields are rejected. String limits are measured in UTF-8 bytes. The overall input limit is 1 MiB.

## Decision and comparison rules

The journey study determines the client answer. Any qualified direct client failure gives Block. With no client or with unresolved required support and no qualified client failure, the answer is Hold. All required client evidence must support passage for Clear. An unsupported stage, synthetic result, alarm, packet descriptor or signal reading cannot substitute for the direct client observation. Missing sampling support stays visible even when a direct failure is established.

The stream study separately replays only the selected history. Its event and knowledge cut, exact signal key, uncertainty checks, duplicate handling, conflict isolation and restart semantics apply before any link. Repeated deliveries count once. An agreed state can survive a disputed counter. The earlier stream views do not contribute additional incident evidence. Journey records have no knowledge timestamp. The client answer covers all supplied attempts, including any later retries. It cannot establish what was known about those attempts at a past signal cut.

A comparison requires all of the following.

1. The file declares a common clock and supplies one binding. Its full signal key equals the selected signal, including tenant, source, scope, observer, subscription, generation, path, filter, service, identity and dependency.
2. The binding's subject equals the signal identity, its realm equals signal scope and its service equals signal service. These equalities are case-sensitive. No aliases or shared addresses establish an incarnation.
3. The journey grades this exact client observation Block. Its complete scope, including vantage, and its client observer match the binding. Its resource equals the signal dependency, even for an application failure where the standalone journey can establish failure without a resource.
4. For a down reading at second `t` with error `e`, convert both inclusive bounds `t − e` and `t + e` to microseconds by multiplying by 1,000,000 using widened integers. The lower bound must be at least `from_us` and the upper bound strictly less than `until_us` of the failed observation. An overlapping attempt alone is insufficient. A partially overlapping uncertainty interval leaves that individual comparison unresolved, even when a different reading is wholly contained.
5. Each admitted external alarm applies only to readings wholly inside its guaranteed inclusive core `[start + error, end − error]`. Each alarm lists the reading numbers it covers. A chain of partial overlaps never creates a common window. An alarm without an admitted down reading cannot link a client. Signal alarm groups remain visible independently.

A missing clock or mapping, an unequal scope or observer, an absent resource, an uncertain crossing or a disjoint interval leaves the client answer intact. A signal gap is a coverage limitation. No outage duration, packet delivery or causal relationship follows from the coincidence.

## Drill-down and limits

* `incident.binding` identifies the permitted comparison or why it is unavailable.
* `incident.group.{observation-id}` retains the failed client's Block. Open its pointers to the exact attempt, observation, binding, clock, selected signal and cut, admitted down rows and linked alarms. Reading numbers are local to that finding. Linked down readings and linked external alarms count distinct admitted receipts across all client observations.
* `incident.uncertain.{observation-id}` marks possible overlap as Hold. It cites only the admitted down rows whose timing crosses the failed stage boundary, together with the client and comparison context. These rows never count as proven links to this observation. They can appear beside a proven group or a separate finding.
* `incident.separate.{observation-id}` places the link on Hold and explains the missing support. The independent direct failure remains Block.
* Every original `journey-*` and `stream.*` finding retains its grade and detail. Pointers are rooted at `/input/journey` and `/input/stream`. Inspect `stream.playback`, `stream.alarms`, `stream.duplicate` and `stream.conflict` for original receipts. Inspect `stream.sample_gap`, `stream.heartbeat_gap`, `stream.current` and `stream.earlier` for coverage, fresh state and earlier knowledge. Conditional findings appear only when applicable.

The summary carries the selected replay's measured-zero count after duplicate handling and counter dispute checks. An agreed down state can remain visible even when the counter is disputed. A missing tick remains unknown.

The joint limits keep the combined report within the existing study budgets. For each failed observation, the proven and uncertain findings divide up to 24 down readings between them. Only the proven finding can cite up to 12 alarm receipts. Each comparison cites at most eight additional context fields, including the receipt clock bound when supplied. The alarm list refers to local reading numbers so repeated long identifiers do not expand across every pairing. No findings or original receipts are truncated to meet the limits.

## Reading alarm assignments

The scope belongs to one failed client observation. Down readings are numbered within that observation. Each attached alarm names the exact readings that its own guaranteed window covers. When more than one reading is present, the reader also shows the alarm IDs on each reading line when that duplicate index fits within 2,048 encoded bytes. For dense assignments the complete numbered alarm map remains available. Neighbouring lines never merge transitively.

## Receipt and source times

The [receipt clock rules in Signal history](stream.md) apply separately to each reading and alarm. The inclusive source interval locates one observation. An alarm's guaranteed window describes the interval it covers. Neither establishes an outage duration. The receipt clock determines when the replay can use that evidence.

An exact receipt reads `known at 12 s.` A bounded receipt reads `receipt 12 ± 1 s (latest 13 s).` Try `shared-window` with `stream.receipt_error_seconds` set to `1` and `stream.cut.event` set to `12`. At `stream.cut.known` equal to `12`, the down reading is visible in the signal ledger but cannot support a link. At `13`, the reading and `external1` can link. The source time remains `[10, 10] s` throughout. The latest possible receipt for `external2` is 14 s.

Omitting `receipt_error_seconds` or setting it to `null` uses each record's source error for its receipt. A numeric value supplies an independent receipt bound. Use `0` only for an exact receipt clock. Linked, possible-overlap and separate findings cite `/input/stream/receipt_error_seconds` whenever a number is supplied. Each reading keeps its own source interval even when its receipt is exact.
