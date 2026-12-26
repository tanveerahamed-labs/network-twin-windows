# Retention and recovery rehearsal

Start with **shared-held**. Deleting one case must hide that case immediately, even while a second case needs the same bytes. Reclaiming a particular version takes another decision and independent coverage. Restoring yesterday's catalog cannot undo either decision.

The exercise follows Twin 3.3 Engineering Architecture §§14A–B, 15–15B and 44, and traceability tests R50 and R63. The Hybrid R1 Implementation Plan keeps S5 P46–P48 conditional. This is a synthetic decision model. It never reads, exports or removes files. It provides no installed, team, host-loss or workload qualification.

## What is in the backup

The immutable `tutorial_v1` inventory has one synthetic tenant, one retention domain and five fixed acquisitions. Each case is one immutable root. Its manifest names its direct objects and all parent roots.

| Case | Direct versions | Dependency and access |
|---|---|---|
| `primary` | `shared_v1`, `private_v1` | Deletion suppresses the case even if its shared bytes remain. |
| `held` | `shared_v1` | A permanent custody hold forbids ordinary access, deletion and reclamation. |
| `source` | `source_v1` | Losing this exact version also affects `derived`. |
| `derived` | `derived_v1` | Requires the complete `source` root. Its own bytes alone are insufficient. |
| `independent` | `source_v2` | A different immutable revision of the same logical source. Its complete manifest has no parent. |

The tutorial custodian owns this training inventory. The policy `tutorial_expiry_v1` takes an accepted deletion as the case expiry event. All covered retirement proof stays in the simulated authority. The only modeled copies are the catalog, the pre-erasure backup and the replay history. There is no uncontrolled delivery, physical inventory scan, scratch store, separate device or independent verifier. Real custody would have to establish every such obligation.

## Edit a study

A study accepts 1–64 ordered steps. Their positions start at 1, including refusals. A positive `epoch` is a simulated writer generation for recovery. The separate operation generation is fixed at 1 in the study. Both `epoch` and `covered` are nondecreasing. The covered prefix must end strictly before the current event. Each `expect` is the stable snake-case outcome code for one decision.

```json
{
  "steps": [
    {"epoch":1,"covered":0,"operation":{"action":"delete","case":"primary"},"expect":"deleted"},
    {"epoch":1,"covered":1,"operation":{"action":"retire","version":"private_v1"},"expect":"retirement_recorded"},
    {"epoch":1,"covered":1,"operation":{"action":"reclaim","version":"private_v1"},"expect":"need_coverage"},
    {"epoch":1,"covered":2,"operation":{"action":"reclaim","version":"private_v1"},"expect":"reclaimed"}
  ]
}
```

At step 3 only the deletion is covered. At step 4 the prefix reaches the terminal decision at position 2. Try changing step 3 to `covered = 2`. It now reclaims the exact version. Step 4 becomes a duplicate. The study reports both mismatches.

Every finding links to its input step. **Clear** in this standalone study means the actual decision matches the supplied expectation, including a correctly expected refusal. **Block** means a mismatch. The individual operation still has its own grade. A hold or block changes no retention state. Counts distinguish decisions, expected outcomes, refusals and accepted changes. Final coverage and epoch come from the last step. No grade grants access.

Read the two unscored metrics separately. **Custody obligations** reports pending when replay encounters an open pin, an isolated backup, unexplained object loss or a missing manifest. **Uncovered changes** counts accepted retention changes beyond the final covered prefix. Editing only an expectation cannot change either metric. In **lost-history**, all expected refusals can match while isolation continues. In **pin-race**, the final export closes its pin and still awaits coverage. A later observation with a covered prefix through the export records that distinction.

## Operations in the local ledger

| Action | Additional fields | Meaning |
|---|---|---|
| `inspect` | `case` | Check eligibility across the entire dependency closure. `available` discloses no bytes. |
| `retrieve` | `case`, `version` | Also require an exact direct reference. Historical, sibling and parent versions cannot substitute. |
| `delete` | `case` | Suppress a case and dependent reads immediately. Custody and reservations survive. |
| `pin`, `export`, `unpin` | `case`, `pin` | Reserve a root, record one simulated completion, or explicitly release the reservation. IDs 1–512 cannot be rebound. |
| `retire`, `reclaim` | `version` | Record a terminal decision, then model removal only after coverage and a fresh reference check. |
| `restore`, `reconcile` | `history` equal to `complete` or `missing` | Import the original backup into isolation and independently replay the covered history in a newer epoch. |
| `lose` | `version` | Model unexplained loss. A later retirement cannot retroactively explain it. |
| `lose_manifest` | `case` | Withdraw dependency proof. The root and its descendants cannot prove eligibility. Reclamation loses the global reverse-reference proof. |

The embedded service supplies the event position, covered prefix, scope authorization, epoch, operation generation and cancellation flag. A pin fixes a root and its initiating epoch and generation. Export needs a covered pin and current access. A deleted case may still release an existing reservation. A completed export retry resolves to `prior_export` only after coverage. An interrupted pin requires a fresh ID.

### Closing a live session after cancellation

Pin `primary` with ID 7 at position 1, cancel at position 2, then cover through 2. The coverage marker takes position 3. The session still has a live reader. An authorized custodian may now use `unpin` with the same case and ID. It records a cleanup receipt at position 4. Cover through 4 to include that receipt. If no other work remains, custody and coverage are both settled.

Cancellation still forbids new work, inspection and export. A wrong case, unknown ID, ended pin or isolated backup receives the same cancellation refusal. The ordinary role, grant, scope, time and writer checks still apply. A revoked custodian cannot release a pin. Settling a transfer leaves the separate reader reservation intact.

The team exercise checks `Ledger::pending()` together with journal coverage and other outstanding work. Invalid retention history fails closed. Coverage cannot repair missing history. An imported backup with `history = missing` stays isolated after its coverage marker. A valid custody hold and an intentionally retained version with a covered retirement decision can remain in a settled session. Physical reclamation is optional.

A retirement receipt binds the policy, exact version, reason, decision position, affected roots and deletion positions, settled reader obligations, and retained references at decision time. `Ledger::check` reconstructs every transition and compares that receipt against the original prefix. Structural checks cannot authenticate a replaced or truncated authority.

## Try the failures

- **shared-held** covers a deletion and an unshared retirement. After importing the backup, advance the service epoch with Takeover and cover the import. Reconcile with complete history and cover that reconciliation. The erased case stays suppressed, the held copy stays restricted, the retired version cannot be retrieved and the unrelated root is available.
- **pin-race** races deletion with an active reader. Reclamation must wait. After recovery, a completed export resolves without repeating it. An interrupted reader must restart.
- **lost-history** permanently isolates a backup lacking erasure history. A later assertion of complete history cannot replace the missing original cut.
- **dependency-loss** quarantines the source and its derivative. The second revision remains usable until its own dependency proof is withdrawn.
- **version-boundary** requires both the source and its descendant to be erased before retiring the first revision. The second revision remains intact.
- **uncovered-work** freezes the prefix before an export receipt. Later coverage cannot settle that unknown outcome. The tutorial intentionally offers no repair or override.

Use the service's actual positions, which may also include control events. A closed prefix must cover every prior accepted retention change when importing the backup. The model assumes those typed history and coverage inputs. A real restore additionally needs independent custody, complete object verification, current grants and authoritative resolution of ambiguous effects.
