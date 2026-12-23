# Recovery · modeled service deadline and separate opinions

Study kind `recovery`. Synthetic evidence only. One independent trial starts with disruption at 0 ms. All intervals are closed and relative to that instant. Time is supplied, never read from the computer. The only graded requirement is recovery of the declared effects by the inclusive deadline. Route timing and optional model opinions have separate findings and never supply an effect, owner acceptance, installation, production qualification or a physical measurement.

## Valid wire example

```json
{
  "format":"ntwin-extend/1","kind":"recovery",
  "input":{
    "seconds":3,"load":1,"deadline_ms":3000,"as_of_ms":4000,
    "route":{"earliest_ms":500,"latest_ms":600,"known_ms":700},
    "buckets":[
      {"second":1,"complete":true,"offered":1,"known_ms":1000,"attempts":[
        {"slot":1,"attempt_id":1,"effect_id":11,"outcome":"correct","time":{"earliest_ms":990,"latest_ms":1000,"known_ms":1000}}]},
      {"second":2,"complete":true,"offered":1,"known_ms":2000,"attempts":[
        {"slot":1,"attempt_id":2,"effect_id":12,"outcome":"correct","time":{"earliest_ms":1990,"latest_ms":2000,"known_ms":2000}}]},
      {"second":3,"complete":true,"offered":1,"known_ms":3000,"attempts":[
        {"slot":1,"attempt_id":3,"effect_id":13,"outcome":"correct","time":{"earliest_ms":3000,"latest_ms":3000,"known_ms":3000}}]}
    ]
  }
}
```

## Schema

All structs reject extra keys. Integers are unsigned. Optional values may be omitted or null.

* Input requires `seconds` (u8, 3 through 48), `load` (u8, 1 through 32 per second), `deadline_ms` (u32, 3000 through seconds × 1000), `as_of_ms` (u32 knowledge cutoff), and `buckets` (array). Optional `route` is a Time for route return. Optional `comparison` is a Comparison.
* Each Bucket has unique `second` (u8, 1 through seconds), optional `complete` (bool), optional `offered` (u16 actual offered count), optional `known_ms` (u32 time the bucket control became known), and required `attempts` (array of 0 through 64 Attempt records). Omit a whole bucket for an evidence gap. A positive control needs a complete feed, offered equal to load and knowledge at or after bucket end through the cutoff. A control cannot certify a still-open interval. Individual terminal failures remain usable even where the control is absent.
* Each Attempt has `slot` (u8, 1 through load), `attempt_id` (u32, nonzero), optional `effect_id` (u32, nonzero if present), `outcome` (correct, failed or unknown) and optional `time` (Time). Slot means one scheduled transaction inside the stated second. IDs name independent attempts and effects across the entire trial, in separate namespaces. A correct terminal observation needs an effect ID. Failed means a definitive failed transaction, never an inferred loss from silence. Unknown carries no proof. Retries are not extra scheduled slots.
* Time has `earliest_ms`, `latest_ms`, `known_ms` (all required u32). Reversed bounds are malformed. Evidence absent, known after the cutoff, possibly before the slot opens or with an upper time later than knowledge is unresolved. For a scheduled slot the opening instant is (second − 1) × 1000 and the inclusive closing instant is second × 1000. A terminal correct effect strictly after closing is a miss. A range straddling closing is unresolved. Event time controls delivery. A report learned after delivery can count when known by the cutoff.
* Identical visible rows for a slot collapse. Different visible rows competing for one slot or reuse of an attempt or effect across different slots makes affected observations ambiguous. Future reports are withheld from attribution at this cutoff. A separate unambiguous failed slot remains decisive. Duplicate bucket numbers, range violations, excessive lengths, unknown fields and unsupported enum values are invalid documents.
* Comparison has optional `reference` and `external` Claim objects. Each Claim has optional string fields `tool`, `version`, `input_id`, `scope`, `population`, `ingress`, `boundary`, `terminal`, `mode`, `assumptions`, `exclusions`, `predicate`, `branch`, `quantifier`, `witness`, optional u32 `at_ms` and optional `answer` (yes, no or unknown). Strings are opaque up to 96 UTF-8 bytes each. Blank is missing. Use a value such as `none` for a known empty exclusion set. Reference specifies the pinned tool and version for comparison and the local modeled answer. All question fields including tool, version and time must match exactly and be present, time must be within cutoff and both witnesses must be present. Witness labels need not match. Only yes/no answers can agree or disagree. This is a comparison of the two supplied modeled claims, independent of timed effects.

## Construct the 12-second trials independently

Set seconds to 12, load to 10, deadline_ms to 10000, as_of_ms to 13000. Set all route times to 3000. For second s from 1 through 12, use a complete bucket with offered 10 and known_ms = 1000 × s. For each slot k from 1 through 10, set attempt_id and effect_id to 10 × (s − 1) + k. Set outcome to correct and all three time fields to 1000 × s. For each specified failure second change slot 1 to failed and remove its effect_id. Reset between trials.

| Failure seconds | Additional change | First possible | First guaranteed by | Decision |
|---|---|---|---|---|
| 1 through 9 | None | 12000 ms | 12000 ms | Block |
| 1 through 7 | None | 10000 ms | 10000 ms | Clear |
| 1 through 7 | Omit bucket 9 entirely | 10000 ms | 12000 ms | Hold |
| 1 through 9 | Omit bucket 4 | 12000 ms | 12000 ms | Block |

## Decisions and evidence

Each bucket is successful with its complete positive control and every distinct slot correct on time. Any confirmed terminal miss breaks every three-bucket window containing it. All other buckets are unresolved. First possible recovery ends the first three adjacent seconds without a confirmed miss. First guaranteed recovery ends the first three adjacent fully successful seconds. Different bounds leave the exact first event open. A guaranteed window by the inclusive deadline gives Clear for this synthetic predicate. No possible window by the deadline gives Block even with unrelated gaps. Otherwise Hold. A gap outside a sufficient window remains visible but cannot invalidate that window. Later success cannot fill an earlier gap.

Reason IDs are `deadline-met`, `deadline-missed` or `deadline-open`, `bucket-N` for every scheduled second N, `route-return` or `route-open`, and, when comparison is supplied, `opinion-agrees`, `opinion-disagrees`, `opinion-incomparable` or `opinion-open`. Bucket findings describe local transitions and limitations. Route and opinion findings are independent diagnostics. The top-level decision grades only the modeled service deadline. Original witness pointers follow the supplied array order. Coverage retains every scheduled slot even when a source omits a bucket.

The early example card had no upper bound for the third row. Buckets 10 through 12 establish an upper bound at second 12. Removing 11 or 12 as well leaves that bound unproved. This correction preserves the original deadline Hold.

## Interpretation notes

Reports of one identical attempt and effect with distinct knowledge times count once at the earliest visible receipt. Distinct versions remain incomparable.

A dated report becomes visible for ID reuse as soon as its own `time.known_ms` is at or before the cutoff, even if the slot opens later or the control is missing. Impossible event timing cannot prove success or failure. A bucket still needs its closing control for success. Withhold an undated row while its slot is unopened or its bucket control is dated after the cutoff. Once visible, an undated row can reveal ID reuse but cannot establish an event. “Reports after cutoff” counts withheld rows, including those undated rows while withheld.

To check this boundary, extend the wire example to five seconds, keep the 3000 ms deadline and omit bucket 4. Add a complete fifth bucket with offered 1, control known at 5000 ms and one correct report for slot 1, attempt 1, effect 15. Give it event bounds 4000–5000 ms and a receipt at 1000 ms. Both 3999 and 4000 ms cutoffs give Hold. Buckets 1 and 5 share attempt 1, and zero reports are withheld. Move only the receipt to 3500 ms. At 3499 ms the earlier window is Clear. At 3500 ms the reuse becomes visible and the decision changes to Hold.
