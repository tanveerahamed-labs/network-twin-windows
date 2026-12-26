# Transfer journal behavior

This applies to the transfer profile of the separately controlled TwinReplay service. The Scale desktop study uses a different ledger. Its simulation and limits do not qualify this service.

## Admission and retry

A receiving lane may have zero, one or two slots. AB arrives at B. BA arrives at A. While a lane is full, a successful `queue` binds one ID, its direction, its first queue position and space for one future reservation row. It allocates neither a paired source and arrival credit nor a future job, child or arbitrary command payload. The controller still supplies complete, valid terms when it retries `reserve` with that ID and direction.

The first queued ID for the receiving lane goes first. Its position survives repeat offers and journal replay. A newer arrival on that lane can receive `QUEUE_ORDER`. The opposite lane remains independently eligible. A caller that abandons a queued request must submit `abort` for that ID. It must not leave a missing head waiting for nonexistent work.

* Reservation rows, active waits and withdrawn waits share a budget of 128 distinct identities. Converting a wait uses its previously claimed row. A new ID without room is refused before acknowledgment with `RESERVATION_LIMIT`. The additional bounds are eight active waiters and three offers per waiting ID.
* `accounting.transfers` and `ledger` count actual reservation rows, including their durable winners. `accounting.queued` gives the turn count by active waiting ID. When waits or withdrawals exist, `remaining_ids` reports the remaining total budget. A nonempty `withdrawn` list records closed waiting IDs. Do not infer remaining capacity solely from the ledger page count.
* Use `transfer` with an ID to read a waiting or withdrawn disposition. Check direction, `queued_end`, coverage and the terminal marker and end when available. Unreserved withdrawals have zero executions. A repeated abort returns the original result. Reservation retries require identical terms. After acceptance, a child can finish or lend its credit only under the applicable coverage rules.
* New global cancellation withdraws all waits in the same durable decision and fences new admissions. Settle outstanding reservations by abort and finish canceled children without execution. Already completed results stay intact. A request to advance the head must wait for unresolved work and coverage.

A transfer admission reserves journal space for ordinary settlement. The primary checks a maximum-size record per remaining command. The observer accounts for reservation, observation and coverage, and charges unresolved bodies conservatively until covered. When a waiting destination has no slots, allow for one capacity change restoring both directions. New work that leaves an equal or larger settlement obligation also leaves space for one publication, a reserve and rejection, and a close and reopen. Settlement can use that margin. A `SETTLEMENT_SPACE` refusal does not create an admission. Preserve incomplete history on any storage or authority failure.

For a canceled or permanently unserviceable waiter, budget only the withdrawal. A canceled live reservation needs only its abort. Earlier histories may have promised more IDs than fit. Allow for conversion only across feasible prefixes of the two queues combined, counting withdrawals against the same limit. An explicit abort or finish can proceed if room remains for a terminal command for each other obligation. This does not cancel the others. New work must still satisfy the full admission check.

Progress assumes valid grants and lease times, healthy writable journals, delivery of outstanding coverage, restored capacity, and eventual service or explicit withdrawal of each queued head. These checks do not guarantee progress through unrestricted control churn, repeated interruptions or device loss. They grant no timing credit.

## Upgrading an ordered history

Upgrade the primary and observer together. Preserve both journals and the current checkpoint. The new transfer intent and transaction bind `queue_policy` to `reserved-fifo`. A previously committed unversioned prefix replays under its original admission rules. A return to unversioned decisions after versioned history is refused. Never resume a new history with an earlier writer.

A waiter admitted under the old rules can survive without a free reservation row or after an earlier cancellation. It stays visible. If it can no longer reserve, submit a new `abort` and verify the covered withdrawal. Recovery does not assign that withdrawal to an old cancellation or rewrite an old completed execution.

Prefer settling in-flight tickets before switching versions. If the observer already reserved an older ticket, preserve it. With the matching live proof from an open observer, locked primary and exact unchanged tip, the primary can provide a sealed before-append `QUEUE_POLICY` refusal. Only the matching pending observer accepts that receipt via `reject`. Check the new proof before restaging. If the primary advanced, recover the record and use normal observation or reconciliation. A closed observer with an outstanding ticket and no recoverable commit remains on hold. A missing, stale or uncertain result is never permission to discard a ticket.
