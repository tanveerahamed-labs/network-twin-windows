# Transfer settlement under full queues

Architecture §§14B–14C, R62 and R64. This offline exercise answers one question. Can A and B settle competing handoffs, even while their ordinary worker queues stay full?

## First run

Open `opposite`. A and B each have one reserved handoff slot. Ordinary queue A is full at four workers and B at three. The trace reserves both directions. A's first transfer wins acceptance and B's wins abort. The acceptance acknowledgment is lost. After a covered replay, the opposite requests must each return the original winner. Both lanes fill again with fresh IDs. Retrying the old IDs must still return their decisions.

The expected totals are four unique reservations, two acceptances, two aborts, two finished children, one lost acknowledgment, six covered winners returned, two covered recoveries and zero open credits. Each peak should be one. These are synthetic expectations for the supplied input.

## Change one thing

Open `shortage`. The second A-to-B parent cannot acquire its pair of credits. B-to-A still progresses. The unadmitted parent stays with the caller. The study preserves that refusal even though admitted work drains. Raise `a_to_b` to 2. The refusal disappears but transfer `c` now owns a pair. Append the following two steps to retire that pair and cover the decision.

```json
[
  {"step":"submit","command":{"action":"abort","id":"c","direction":"a_to_b","payload":"input_c"}},
  {"step":"cover"}
]
```

In `cancel`, acceptance before cancellation survives. A new acceptance after cancellation is blocked. Existing accounting may still settle. In `failure`, a failed child closes its credit and prevents successful completion despite a drained ledger. In `gap`, recovery stops at an uncovered decision and leaves the tail unexecuted.

## Read the controls

- `a_to_b` and `b_to_a` set independent receiving limits. `workers_a` and `workers_b` set the fixed size of each full ordinary queue. All four values range from 1 to 64. Changing ordinary queue sizes cannot enlarge the reserved lanes.
- Use 1 through 160 steps, including at most eight recoveries. Setup is ordered at position 1. Each step advances the position by one. A `cover` step represents independent coverage through the preceding position. A `recover` step requires coverage of every prior change, rebuilds the ledger by applying the original mutations, checks equality and advances both epoch and generation. A `cancel` step closes new work.
- `submit` applies the embedded ledger command. `lose_ack` takes a `receipt` lookup and discards its covered terminal answer. Resolve that loss with an identical lookup or another covered retry for the same winning transfer. A missing acknowledgment never frees or reissues a credit.
- Each transfer command binds a stable `id`, `direction` (`a_to_b` or `b_to_a`) and `payload`. IDs and synthetic payload tokens accept 1 through 48 ASCII letters, digits, underscores or hyphens. Content and direction must match on every retry. Configure the embedded ledger once before admission or use its one-slot defaults.

| Command | Credit movement |
| --- | --- |
| `reserve` | Atomically acquire a source credit and a receiving slot. A full lane acquires neither. |
| `accept` | Retire the source once and turn the arrival slot into one child credit. |
| `abort` | Retire the source once and release the arrival slot with no child. |
| `finish` or `fail` | Close a child credit once after covered acceptance. Failure remains recorded. |
| `receipt` | Read the original transfer winner. Until the decision exists, its outcome remains unknown. |

A prior transfer decision wins even over a competing request made after cancellation, recovery, failure or reuse of the lane. Retrying child closure returns its first child outcome separately. New ordered changes report pending coverage. A covered duplicate returns the original decision position with no mutation.

## Interpret the result

The study checks that each reserved source is either open, accepted or aborted. Every acceptance owns one open, finished or failed child. The two lane peaks include live children. Clear requires at least one transfer, covered effects, no outstanding credits or lost receipts, and no refused steps or failed children. Hold identifies incomplete evidence or a capacity refusal. Block identifies a contradiction, forbidden operation or failed child. Invalid input returns an error.

The embedded ledger retains up to 512 ordered mutations and never evicts a winner. `drained()` answers only whether allocated credits have settled. Check `failed()`, scheduler completeness, cancellation, current permissions and independently covered publication separately. The enclosing service owns the authority order, including cancellations and epoch fencing between transfer operations. The exercise models those controls in memory. It does not establish actual worker throughput, replication durability, delivery, process recovery or permission to publish.
