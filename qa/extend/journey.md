# Journey study · synthetic offline input, revision 1

This study asks whether the listed client attempts passed every required stage, with complete supporting records. All records are invented software examples. A client denotes a modeled user session. A synthetic denotes an independent monitor. No live data, commands, traffic, executable filters, real packet bytes, link following, cause assignment, service-wide guarantee or device action is supported.

The local profile accepts explicit scoped assertions on a shared clock. It cannot establish a binding from an alias, independently verify an observer, infer a missing result from silence, calculate service deadlines or determine business fulfillment. A resource is a label supplied by the case. The assessment does not authenticate its source. A packet filter label describes only the supplied view. A complete descriptor does not certify a complete capture.

## Wire example

```json
{
  "format": "ntwin-extend/1",
  "kind": "journey",
  "input": {
    "attempts": [
      {
        "id":"try-1", "kind":"client", "access":"wan",
        "scope":{"realm":"lab","subject":"desk-1-v2","service":"orders-read-v1","vantage":"branch-a"},
        "from_us":100, "until_us":200
      }
    ],
    "observations": [
      {
        "id":"obs-1", "attempt":"try-1",
        "scope":{"realm":"lab","subject":"desk-1-v2","service":"orders-read-v1","vantage":"branch-a"},
        "stage":"application", "outcome":"fail", "observer":"desk-log",
        "from_us":150, "until_us":160, "sent":2, "lost":0
      }
    ],
    "packets": [
      {
        "id":"note-1", "attempt":"try-1",
        "scope":{"realm":"lab","subject":"desk-1-v2","service":"orders-read-v1","vantage":"branch-a"},
        "observer":"tap-1", "interface":"link-2", "format":"synthetic_v1",
        "offset":1200, "at_us":155, "resolution_us":1, "filter":"orders-only",
        "original_bytes":90, "captured_bytes":64, "dropped":0, "truncated":true
      }
    ]
  }
}
```

This example returns Block. The application failed in the named attempt. The earlier stages are unresolved. The packet note is partial.

## Complete schema

All objects reject extra fields. All listed fields are required except fields marked optional, which may be omitted or null. Integers are unsigned, with no floating point. Every identifier is a case-sensitive string of 1–48 ASCII letters, digits, hyphens, periods or underscores, with a letter or digit first. No whitespace. All times are microseconds on the same synthetic clock, u64 in 0 through 9007199254740991, with half-open, nonempty windows [from_us, until_us). Row IDs are unique within each array. Each attempt ID denotes a single run or retry, never a group.

* Input has arrays `attempts` (0–16 Attempt), `observations` (0–192 Observation) and `packets` (0–64 Packet). Empty arrays are legal.
* Scope has four identifiers `realm`, `subject`, `service`, `vantage`. Use a tenant and environment namespace, a subject incarnation, a service operation revision and a location respectively. These are asserted scoped identities, never resolved from aliases.
* Attempt has identifier `id`, `kind` (client or synthetic), `access` (wired, wireless, wan or unsupported), `scope` (Scope), `from_us`, `until_us`.
* Observation has identifiers `id` and `attempt`, optional `scope` (Scope), `stage` (one of the stage tokens below or unsupported), `outcome` (pass, fail or unknown), optional identifier `observer` (the source of this direct result), optional identifier `resource` (the specific port, assignment, path or other stage subject), optional times `from_us`, `until_us`, optional u32 `sent` and `lost`. Both counts describe sampling of that record. A directly observed result is independent of missing samples. A zero denominator is unmeasured. Lost cannot exceed sent when both are supplied. There are no implied defaults. A statement of failure is a direct, positive stage observation, never inferred from absence or loss.
* Packet is an inert synthetic descriptor only. It has identifiers `id`, `attempt`, optional `scope` (Scope), optional identifiers `observer`, `interface`, `filter` (an opaque filter label, use all for no filter), required `format` (synthetic_v1 or unsupported), optional `offset` (source byte offset, u64 up to 9007199254740991), optional `at_us` (time), optional `resolution_us` (positive u32), optional positive u32 `original_bytes`, optional u32 `captured_bytes`, optional u32 `dropped`, optional boolean `truncated`. Captured bytes must not exceed original bytes. The timestamp uncertainty interval is [at_us, at_us + resolution_us). Loss, truncation, short capture, unknown fields, unsupported format or imprecise scope or time prevent complete support. No packet descriptor supplies a stage outcome, proves absence or certifies universal success.

## Grading and reason IDs

The following stage orders are fixed. The common tail is `dns`, `transport`, `application`. For each access stage before the tail, a pass also needs a resource naming the specific observed object. For example use the authorized session for authorization and the selected egress or path for WAN. The association and roam records include their stage intervals. For no roam, use a resource identifying the observed stable association.

* wired uses `port`, `authorization`, `vlan`, `policy`, `lease`, `gateway` then the common tail.
* wireless uses `ap`, `association`, `roam`, `authentication`, `segment` then the common tail.
* wan uses `egress`, `path` then the common tail.
* unsupported has no supported stages.

Matching requires the exact attempt, all four scope keys, a named observer, a supported stage and a window contained in the attempt. Another scope, another run, an outside interval or an unrelated stage cannot fill a gap. Completely disjoint or orphan rows are reported as context only. Incomplete scope, missing bounds, missing observer or a straddling interval with otherwise compatible evidence leaves uncertainty. Ordered stages use the declared stage order. When comparing stages, a later stage wholly before an earlier one prevents Clear. Overlap alone is allowed. Records are grouped by stable IDs, never array order. Loss denominators, observers and windows stay separate. Different access assignments for a single stage leave its pass unresolved.

* **Block** if any qualified client observation reports fail. Missing earlier evidence, partial sampling, a contradictory pass, another location, a healthy synthetic or a later retry cannot erase that observation. Retain the conflict and any gaps.
* **Hold** if there is no client, or absent a client failure any listed client has unsupported access, missing, unknown or ambiguous evidence, incomplete sampling, reversed stage timing or partial applicable packet support. A fully supported pass requires sent greater than zero and lost equal to zero. Packet descriptors are optional as a population. An incomplete attached descriptor limits that attempt. Synthetic findings describe that monitor only and do not settle the overall client decision.
* **Clear** only for one or more clients all meeting the above requirements. It applies just to the specified client attempts. An independent monitor failure is shown separately.
* **Error** for unknown JSON keys or enum tokens, malformed fields, duplicate IDs, reversed or empty windows, range or count violations. Missing optional evidence is data.

Finding IDs use stable prefixes and exact row IDs. `journey-no-client` marks an empty client population. `journey-attempt-{id}` gives each attempt's decision, last observed stage, last supported pass before the first observed failure, first supported failure and next observation. `journey-stage-{attempt}-{stage}` grades each supported stage. `journey-observation-{id}` gives each result, its scope, time, observer, loss and limitations. `journey-packet-{id}` states the descriptor, limits and applicability. `journey-order-{attempt}` marks inconsistent stage order when present. Conclusions are confined to these assertions. The next step names a scoped, offline observation, without assigning root cause.
