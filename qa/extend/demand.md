# Demand and protected coverage

P44 R35 models one bounded, offline replay of synthetic checks. Only the declared checks define coverage. No score, silence or measurement can remove a check. Every time is an unsigned, absolute logical tick on the same synthetic time axis. No wall clock, commands, dispatch, live verification or claim of optimality.

## Wire example

```json
{
  "format": "ntwin-extend/1",
  "kind": "demand",
  "input": {
    "policy": {
      "start": 10, "ticks": 2, "workers": 2, "interactive_workers": 1,
      "memory": 8, "interactive_memory": 2, "retry_gap": 0, "age_after": 4,
      "tenants": [{"id":"west","slots":2}], "sites": [{"id":"pier","slots":2}]
    },
    "checks": [
      {
        "id":"rare", "tenant":"west", "site":"pier", "service":"controller",
        "band":"mandatory", "release":10, "deadline":12, "margin":0,
        "criticality":1, "uncovered":1, "memory":3, "last_verified":5,
        "missed":[], "attempts":[{"duration":2,"outcome":"pass"}]
      },
      {
        "id":"busy", "tenant":"west", "site":"pier", "service":"catalog",
        "band":"optional", "release":10, "deadline":12, "margin":0,
        "criticality":9, "uncovered":0, "memory":2, "last_verified":8,
        "missed":[{"id":"earlier","due":7}],
        "attempts":[{"duration":1,"outcome":"pass"}]
      }
    ],
    "demand": {
      "method":"sampled", "probability_ppm":10000, "point":"meter",
      "from":0, "until":10, "drops":0, "censored":false,
      "counts":[{"tenant":"west","site":"pier","service":"catalog","observed":900}]
    }
  }
}
```

The example gives Hold. The unseen mandatory controller fits. The optional catalog check is displaced and its earlier miss stays visible.

## Fields and limits

All objects deny unknown keys. A question mark means the field may be absent or null. Numbers are unsigned integers. Each ID, tenant, site, service and point is a case-sensitive 1 to 48 character ASCII token made of letters, digits, dots, underscores or hyphens. Identities are separate fields.

If a string breaks the token rules, the refusal identifies its exact input path, the UTF-8 byte count and the allowed format. It omits the rejected value. Array indices start at zero, so `/input/checks/1/missed/0/id` identifies the first earlier miss of the second check.

* Input has policy, checks (0 to 128), demand?.
* Policy has start u32, ticks u16 (1 to 256, end = start + ticks must fit u32), workers u16 (1 to 64), interactive_workers u16 (1 to workers), memory u16 (1 to 65535 abstract units), interactive_memory u16 (1 to memory), retry_gap u16, age_after u16 (positive), tenants and sites (each 0 to 128 unique caps). A cap has id and slots u16 (0 to 64). Zero is a known refusal. Missing caps are unknown. Site IDs identify shared sites across tenants.
* Each check has globally unique id, tenant, site, service, band (mandatory, interactive, optional), release u32, deadline? u32, margin u16, criticality u8, uncovered u16 (declared uncovered mandatory units, zero outside mandatory), memory u16 (positive), last_verified? u32 (at or before start), missed and attempts. An absent last verification stays unknown. A miss has id (unique within this check) and due u32 (at or before start), at most eight per check. History is distinct from the current logical check.
* Each check supplies 0 to 8 consecutive synthetic attempts with duration u16 (positive) and outcome (pass, fail, unknown). Only fail permits a subsequent attempt. A failure pays its full duration. The next attempt becomes eligible after retry_gap. A retry consumes capacity again and earns no extra check. No attempt means unknown evidence.
* Demand describes one past bucket with method (census, sampled, unsupported), probability_ppm? u32 (1 to 1000000, a census must use 1000000 when supplied), point? token, from and until u32 (from < until <= start), drops? u32, censored? boolean, counts (0 to 256). Each count has tenant, site, service and observed u32, unique by that triple. Absence and explicit zero are distinct. Counts are never extrapolated. Only an identified supported bucket with known probability, zero drops and no censoring can boost an optional check with a positive count. Sampled data retains its sampling limitation. Missing or impaired demand leaves optional priority uncertain, without changing protected work. Unrelated counts add no work.

## Replay and decisions

The first pass covers the entire window, tick by tick, for eligible protected checks (mandatory and interactive together). The second fills only residual background capacity with optional work. Interactive workers and memory are exclusive. Both lanes share explicit per-tenant and per-site concurrency caps. Each attempt occupies one worker, its memory and one of each cap throughout [start, finish). It may finish exactly at deadline minus margin. Overdue or underflowing safe deadlines have no placement. No partial attempt crosses the replay end. After each tick, waiting checks can compete again. In each permitted band, sort by earliest safe deadline, higher criticality, larger uncovered scope, older release then ascending check ID. Optional bands are aged first (at least age_after ticks since release), then measured positive, then ordinary. Age never overrides a protected reservation. The result describes only this deterministic replay.

The worst finding governs. Clear means all declared checks fit and pass in the model, with no open limitations. Hold covers an empty population, unknown evidence, unknown outcomes, an incomplete horizon, an impaired supplied bucket, absent counts for an optional check, unknown last verification, earlier optional misses or displaced or failed optional work. Protected checks can pass without a demand bucket or a matching count. Block covers an earlier protected miss or a protected check that fails its supplied attempts or misses its safe deadline in this replay. A known zero cap or insufficient pool still proves exclusion when the safe deadline falls within the window, even if another limit is unknown. A prior miss survives a later pass. Malformed shapes, invalid bounds, duplicate identities, future history or invalid attempt sequences return an error.

Stable finding IDs are `population` for no checks, `demand` for measurement quality, `check-<id>` for each replay outcome and original verification time, `history-<id>` for earlier missed checks when present. Current per-check findings name the tenant, site and service, replayed intervals, attempt outcomes, relevant contention or missing evidence and the scoped demand signal. A retained historic miss and current coverage are counted separately.

### Reading the deadline counts

`Missed deadlines` counts current checks that cannot finish by their safe deadline. Earlier misses, exhausted attempts and unresolved checks have their own counts. The following measures are subsets of current deadline misses. Each check appears in at most one subset, using the first applicable rule.

1. `Misses from timing` counts checks that could never fit even with immediate capacity. Start at the later of release and replay start. Add every supplied duration and the retry gaps between attempts. An empty list still requires at least one tick. A finish exactly at the safe deadline fits.
2. `Misses from fixed limits` counts checks for which a known zero cap or insufficient pool rules out the necessary starts inside the replay window.
3. `Displaced checks` counts checks that lose their safe starts to confirmed bookings, including reservations inside the window. A possible booking alone cannot establish displacement. These are counts of affected checks. Several conflicts can affect one check.

For example, change only `retry_gap` to 1 in `one-retry`. The first attempt fails at 11, the retry becomes eligible at 12 and its earliest finish is 13. The safe deadline is 12. That gives Block, one miss from timing and zero displaced checks. A recorded denial or a fixed limit can still appear as supporting detail when the timing alone already proves a miss.

## Interpretation notes

A protected interval crossing the replay boundary can hold capacity inside the window without receiving completion credit. A fixed refusal applies only inside that window. For a pending sequence the replay looks for the first open interval for each remaining attempt in turn, adding the retry gaps. Only confirmed bookings can delay this lower bound. Beyond the window the bound assumes immediate availability. A protected check is blocked when even this optimistic finish exceeds its safe deadline.

An unlisted tenant or site leaves admission uncertain. At each priority decision the replay checks confirmed use of the worker pool, memory, tenant and site wherever that limit is known. An occupied resource can still prove that a start is impossible. A possible start with incomplete capacity evidence earns no attempt, outcome, reservation or coverage credit. The replay tracks where the check could run, including possible retries. If one of those intervals could change another check's admission, that start also remains uncertain. Independent bookings retain their credit. Protected checks are evaluated before any optional interval can influence them.

For example, keep only `a` and `rare` in `shared-cap`. Set the site of `rare` to `inland` and leave its cap unlisted. With one west slot, `a` wins the tie and occupies [10, 12). The two ticks needed by `rare` put its earliest finish at 14. Safe deadlines of 12 and 13 give Block. At 14 the evidence gives Hold. Giving `rare` higher criticality at equal deadlines makes either winner possible depending on the inland cap.

If the attempt list is empty, the outcome stays unknown. Every legal duration is positive, so a check with a safe deadline still needs at least one tick. At that check's turn in the priority order, only confirmed occupancy rules out a start. The first open tick ends this search. The search books no capacity, creates no possible interval and leaves supplied attempts unchanged.

In the same example, empty the attempt list of `rare`. When `a` wins the tie, even one tick cannot finish before 13. A safe deadline of 12 gives Block and a safe deadline of 13 gives Hold. At equal deadlines of 12, raising the criticality of `rare` above `a` leaves tick 10 open when `rare` is considered. Its finding stays Hold. The supplied attempt of `a` still runs in [10, 12).

This is a conservative check of the supplied replay. Possible intervals can include mutually exclusive choices. A Hold can remain when the evidence cannot identify a particular displaced check. Supplying the missing caps resolves the ordering for another offline replay.
