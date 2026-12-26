# Can a new service view answer from its own evidence?

Open the **clean** successor study. In Orders, route subject 14 changes from a rule that allows to one that denies. Billing changes in the opposite direction. Both services use the same subject IDs. The service and root must travel with every lookup. A rule result alone says nothing about packet delivery.

The complete local fixture contains two revisions of two service indexes. Orders has eight rows per revision, Billing six. A separate hand-written answer table specifies all 28 rows, all four ordered heavy lists, raw object sizes and digests, counts, gaps and expected root identities. The example compiler reads fictional route and policy tables. The grader uses the answer table independently of the compiler, including when someone rewrites the candidate seal. All controls run in memory.

## Read the changes

| Focus | Subject | Earlier cut | Successor |
| --- | --- | --- | --- |
| added | 11 | Absent in closed scope | Present under rule 2 |
| withdrawn | 12 | Present under rule 1 | Absent in closed scope |
| unchanged | 13 | Rule 1 | Rule 1 with a fresh proof |
| changed | 14 | Rule 1 | Rule 2 |
| gap | 15 | Unsupported policy | Still unknown |
| heavy | Ordered list | 12, 21, 22 and in Orders also 23, 24 | 11 replaces 12. All other members remain. |

A closed route population can contain an unsupported policy. The closure proves which route subjects exist. It cannot make rule 3 interpretable. In the **open-scope** example even a missing route cannot establish a withdrawal. In **stale-proof** the unchanged Billing claim is correct, but its proof names the earlier root. In **heavy-swap** a substituted member preserves the count. Each blocks the successor.

## What the input controls

- `old` and `new` contain the candidate partitions, model, expected parent, commit and coverage. Model 1 uses fictional history 7, epoch 3 and exact positions 410 and 420. The earlier parent is 64 zeroes. The successor names the earlier content ID.
- Each partition supplies the closed-scope flag, exact source descriptor, declared row, heavy and gap counts, compiled rows and the ordered heavy posting list. Each row carries a scoped reference to a route and its policy. Each object digest binds the original policy table, route records, root, service and scope. Both root digests cover the canonical typed partition vector, including all references. Row storage and service order are irrelevant. Heavy list order is significant.
- `old_route` and `new_route` select the actual revisions used for those aliases. Swapping either alias fails its check. A dependent successor cannot open if its parent is unavailable.
- `clock.vector_ready_ms` and `clock.checks_finished_ms` are declared elapsed milliseconds since run start. The first marks completion of the immutable vector before activation queues. The second includes queueing, coverage, validation and reader controls. The clean values 4,410,000 and 4,500,000 meet both inclusive limits. Starting 1,000 ms earlier with the same finish fails the 90 second check. Finishing at 4,500,001 fails the minute 75 check even for a short interval.
- The fixture admits at most four submitted partitions per cut and 32 rows or heavy positions per partition for diagnosis. Only one of each required service can pass. Subject, route and policy IDs must be 1–4,096. Digests use 64 lowercase hexadecimal digits. Object sizes are bounded at 1 MiB. The clock horizon ends at 5,100,000 ms. Malformed ranges or unknown fields are errors.

**Clear** means the tiny fixture, its reader controls and declared clock limits agree. **Hold** means an otherwise matching coverage marker has not reached the required position. A wrong history, epoch, later position, omitted service, stale proof, unsupported conclusion, mismatched alias or late check yields **Block**. A withheld successor cannot be queried. The old view remains available if independently valid. A malformed whole input cannot open either view.

A finish timestamp earlier than vector readiness rejects the entire input. Neither view is returned. A nonnegative duration that exceeds an allowed deadline is instead a failed timing check, which can leave the earlier root independently readable.

## Reuse the Rust reader

```rust
use twin_scale::successor;

let input = successor::example("clean")?;
let reader = successor::open(&input)?;
let mut q = successor::request("new", "orders", "heavy", "evidence", None)?;
let first = reader.query(&q)?;
q.continuation = first.continuation;
let second = reader.query(&q)?;
assert_eq!(second.results[0].subject, 22);
q.root = successor::Root::Old;
assert!(reader.query(&q).is_err());
```

For a single request use `successor::query(&input, &q)?`. The request takes `old` or `new`, `orders` or `billing`, a focus from the table, a probe and an optional continuation. A pinned reader owns immutable copies of checked revisions. Changing the input later cannot alter a prior reader.

**Membership** returns presence, scope, source, root ID and any compiled row with its proof. **Evidence** also resolves the raw route and the policy it depends on. **History** anchors the current result to the requested root and includes the earlier result only for the new view. A closed absence has no row. Each page reports total matching subjects and at most two results. A nonempty continuation belongs to this exact root, model, service, focus, probe, page size and position. The token binds a question and a boundary. It is public and grants no authority.

The clean comparison expects 45 pages per root. Each covers five single-subject focuses in both services and three Orders plus two Billing heavy pages, repeated across three probes. Eight negative controls change the root, service, focus or probe on each root's first heavy continuation. The study reports the pages and refusals actually checked. Additional tests change every proof in turn, reseal the candidate, reorder storage, remove dependencies, duplicate keys and exercise both timing edges.

## Evidence boundary

This is a local §32Z correctness rehearsal under the publication rules in §§14–15B. The fixed reference and example compiler share a binary. There is no independently protected grader, external recovery copy, measured wall clock, real publication, clean-process validation or durability trial. Content identities use deterministic typed JSON for this fixture. They are private study IDs, without a claim of canonical CBOR interchange.

R51 still requires the full 500,000-item, 209.8-million-row workload and durable visibility. R80 requires 6,000 successor-bound requests through minute 80 with the 3/1/0 continuation miss limits. R120 requires the same 67 frozen final classes after different earlier completions while retaining in-flight obligations. The controls here cannot substitute for those runs.
