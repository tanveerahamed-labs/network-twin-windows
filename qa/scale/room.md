# Live local rehearsal

Use this panel to see which checkpoint a second window can read after a simulated operator acts. Sessions persist on this computer. The roles, publications, transfers and deliveries are synthetic. The exercise contacts no equipment and sends nothing externally.

## Try a handoff

1. Choose **New session**, keep the suggested ID or enter an unused ID such as `review-041`, and choose the first scenario. Only **Create session** requests a new record. Save the exact ID for reopening.
2. Read the next instruction, then use **Advance one step**. The local service receives the displayed revision and records at most one ordered attempt for that request. Read the returned actor, operation, grade, code and explanation. A planned refusal can be an expected part of the exercise.
3. Open the same ID in a second window. Advance in one window and use **Refresh** in the other to read the new checkpoint. If an advance from an older revision fails, reopen the ID before deciding what to do next. The panel clears the old result and never retries the operation automatically.

IDs accept 1–32 lowercase ASCII letters or digits, with hyphens allowed after the first character. The suggestion comes from the local clock. Only exclusive creation can establish whether that ID is free.

## Read the checkpoint

The step counter tracks progress through the scenario. Position is the service’s event sequence. Covered through is the independently verified prefix. For example, position 5 with coverage 4 leaves the fifth event outside that prefix. The epoch, generation, visible root, starts and publications are separate service values. The revision identifies the checkpoint submitted for an advance. A count of starts alone cannot establish publication or delivery. Read each status line for what the service recorded.

**Review recovery** appears only after an explicit **Open session** fails. Check spelling first. For a restored session, **Recover this session** asks the service to reconstruct a checkpoint from the covered ledger if authority is complete. That action fences the old epoch. Missing authority cannot be recreated here. Cancel returns to the failed open without requesting recovery.

## Inspect the service evidence

Choose **Inspect service** at a loaded checkpoint. The controls start at Old, Orders, Changed and Evidence. **Run query** asks the local service for one page using the session ID and full opened revision. The heading shows a short revision prefix for orientation. The checkpoint below retains the full revision. These are synthetic records at that checkpoint. They say nothing about live traffic or packet delivery.

- **Membership** shows the service's observation for each subject. **Evidence** also resolves the source route and policy when a row exists. **History** on New can put the previous and current roots side by side.
- **Old / Orders / Added / Membership** requests subject 11 before its addition. A closed Old scope can establish absence for that subject. **Gap** requests subject 15, where a route exists but the policy falls outside the model. An empty page or a failed request alone cannot establish absence.
- Once New is visible, try **New / Orders / Changed / History**. For subject 14, route 104 changes from policy 1 allowing to policy 2 denying. Change to **Billing** and run again. The same two policy numbers have the opposite meanings there. These examples describe the fixed teaching fixture. Visibility and access still determine which reads are available.
- **Heavy** requests the indexed heavy class. **Next page** reads one more page for the same selection and opened revision. **Restart query** returns to the first page. The service supplies the continuation internally.

Changing any selection, hiding inspection, leaving the room, refreshing or advancing discards the page and pending reply. A refused or stale read clears the result. Check the saved checkpoint with **Refresh** and explicitly choose what to read next. The panel never retries a read or substitutes another root automatically.

This panel uses a tutorial analyst. Manual rooms require the explicit CLI read protocol. Desktop inspection never advances the session or its time floor. CLI queries that supply their own analyst interval can advance both stored clocks. The service refuses a time beyond the next pending tutorial step. For a manual room the panel counts recorded changes only. Lookups and refusals remain CLI results. If you came here from a reviewed profile, Return to review restores it and its prior review. The session itself uses the selected built-in tutorial. Save any edits as JSON before closing or switching studies.
