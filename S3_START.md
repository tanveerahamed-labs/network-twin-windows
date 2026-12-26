# Network Twin · S3 Compare · Local R6

**Windows x64 development build 0.4.0-local.6**

See the [current application guide](R6_START.md) for the additional Review tools workspace.  
Use a saved case to answer three different questions. What does the proposed change do? What was reported or measured? Which evidence can another person verify?

Extract the Windows archive to a new folder on C: and open **NetworkTwin.exe**. Keep the worker, reader and examples alongside it. The first screen opens **S3 Compare**. Use the sidebar for **S2 Explain** and **S1 Evidence**. The S2 workspace is also available through `NetworkTwin.exe --explain`. The earlier signed Reader2 exercise still uses `--reader2`.

This is an unsigned local development build for synthetic inputs on the prepared Windows computer. No controller, live equipment, online service, paid runner or account is required. The app cannot deploy, change a device, book a resource, update a ticket or authorize a rollback.

## What to check first

1. In **Port moves → Baseline**, select socket 050, **After** and **Reverse**. Save to a new folder. Save a second version with **Before** selected. Reopen both. After shows meter-v3 attached. Before shows an empty socket. The grid shows the exact finding ID as well as the selected socket. If they refer to different ports, choose the suggested matching finding when present, or select it in **Evidence**. A reservation ID is separate from the selected finding. The finding and the display phase can also differ. A notice identifies that difference. Older saves do not have a recorded grid phase.
2. In **Change review → Baseline**, save the forecast. Choose **Retry success** and save the example file. Switch to **Failed transaction** and save the other file. Confirm each sample name before saving. Assess each file separately. The first clears. The second blocks even with a successful installation.
3. In **Change review → Workflow checks**, save a separate forecast. **Check late** and **Check conflict** both hold. Expand the evidence to compare delivery timing with conflicting event IDs. A failed precheck blocks even if the postcheck succeeds.
4. In **S2 Explain → Request timeline**, use the commit event time and deadline to judge timeliness. **Reported later** shows an on-time commit that became known later. **No response deadline** removes the response requirement only. A separate commit deadline can still apply. The knowledge time tells you when the record was available. In **Connection reuse**, inspect the number of attempts on each distinct peer.
5. In **Recipient ledger**, compare **Membership total** and **Membership total labeled** in the limited preview. Each permits the count of 12 memberships with no original rows. Neither proves delivery to another person.

Use the arrow keys to navigate lists. Home and End move to the first and last items. Enter selects. Escape cancels. Long lists scroll inside the window. Each row in a long list shows its position and the total. Both Flow forecast and Compare policies have 46 cases, ending in Retry uncertain.

## More examples

**Shared resources → Free and unknown.** In the blue child pool, 18 addresses are occupied, 10 have explicit evidence of availability and 34 are unresolved. Open **Closed census** from the case menu to change only the coverage claim. **Overlapping claims** retains both observations but counts one address. Confirm endpoint identities before treating a possible duplicate as a collision.

**Transitions → Checkpoints only.** The two checkpoints pass while the interval fails. The headline states which requirement governs the decision. A strategy requires one choice for all states that look the same to the chooser. A single-attempt result answers a narrower question.

**Change review → Workflow checks.** Select the case from the case menu and save the review. Select **Failed precheck**, save the example receipts and assess that file. Inspect the pilot's checkpoint evidence. Its job completed and the later measurement passed, yet the earlier failed receipt still blocks the change. Repeat with **Verified checks** using a new file. A missing required receipt leaves the decision open.

## A short first investigation

1. **Change review → Full proposal.** Inspect B's first changed control and the original versus proposed outcomes. Open each of the six supporting reviews. A successful proposal leaves actual recovery unresolved.
2. **Overbroad fix.** B now succeeds, but X reaches the protected interface. An unrelated translation gap cannot erase a conclusive failure. **Stale approval** changes the inherited decision inputs and invalidates earlier votes.
3. **Port moves → Endpoint swap.** Select socket 49. Compare the expected endpoint identities with those found after cutover. The totals can match while one endpoint is missing and another is unexpected.
4. **Transitions → In flight.** Look at the two gate crossings and the rule effective at each tick. Neither isolated endpoint proves safe passage throughout the change. The witness represents a possible history, not an observation of real traffic.
5. **Waves and recovery → Late change.** A measurement can prove recovery at one instant even while an old operation can still act. Compare **Verified barrier**. The application needs new measurements after the relevant barrier and an appropriate stability interval before accepting the recovery claim.
6. **Guided investigation → Missing evidence.** Open **Next check**. A missing prerequisite pauses the dependent question. Independent results stay visible. A suggested request ends at the local screen.

7. **Service history → Restored member.** Follow Billing and Orders from the approved cut to the restored membership. The old Billing votes stay stale. Orders keeps its original measured result and checkpoint references. **Disjoint services** keeps one member stable while another changes on a separate service with no shared dependency. **Shared change** shows how common evidence can affect more than one service.
8. **Saved questions → Operational state.** Open the query table. Two separate observations can report different states for the same identity. A question about whether any observation matched can still be answered. In **All observations**, inspect a disputed value inside a single observation. Compare **Realm filter** to see the same identity counted only within the selected realm.
9. **Port moves → Observed move.** The named endpoint appears at different sockets across separate verified intervals. **Two sightings** preserves that observation without assuming single attachment. **Uncertain clock** shows why apparent ordering can remain unresolved. A transit sighting has a follow-up check. It cannot identify the access socket by itself.

### Save the precise investigation

Select **Evidence** and choose a finding. On the physical map you can also select a socket. Choose the phase tab and **Forward** or **Reverse**, then **Save review** to a fresh folder. **Reopen** checks the stored inventory, reevaluates the full input, compares the result and the investigation, and restores the selected evidence, direction and saved phase. The **Review tick** is the synthetic time used for the next open or example. The receiver uses its own clock.

A new selection is local until saved. A handover uses the saved focus. Store successors in a new folder. A review contains the complete local input, including private fields. Never distribute that folder as a limited report.

### Reopening an earlier S3 review

Keep the four original files together. Reopen checks their contents and recomputes the result and guidance. A changed reader may reach a different conclusion or recommend a different next check. In that case, **Keep the previous review** preserves the last accepted selection. **Re-evaluate saved input** opens a fresh interpretation with fresh checks of the approval evidence. Save it to a separate folder. The reader links it to the earlier revision without copying the earlier decision, selected focus or handover reference. In the CLI, use the following only after a recomputation mismatch.

```powershell
.\twin.exe review reinterpret --review earlier-review --save separate-review --at 100 --json
```

If the folder is incomplete or a file was altered, obtain the intact original. This recovery path does not repair damaged records. **Open input** on a standalone question computes a new review without verifying the saved folder.

### Compare a forecast with a later report

In **Change review**, save the ordinary **Baseline**. Choose a later history such as **Late change** or **Failed transaction**, write a synthetic receipt set, then select **Assess receipts**. Use **Workflow checks** for prechecks and postchecks and **Known incident** for **Failed restoration**. The workflow, step, attempt, forecast and result must agree. Eligibility, installation, application outcome, ownership, sustained recovery and the combined decision are separate. A synthetically reported completion does not prove installation.

### Export and check a workbook

In **Port moves**, choose **Reports → Write socket workbook**. There are two sheets. **Sockets** holds one row per physical socket. **Observations** keeps multiple endpoint sightings separate, joined by the socket reference. Labels and all other cell contents are inert text. Full and permitted-only versions have different fields and population sizes.

The **Reconcile workbook** command checks column names, row order, identities, counts and every value against the current projection. A changed sheet is a proposal only. A different spreadsheet application's save operation can change the document grammar. Unsupported structures are refused even when a workbook viewer opens the file. Keep the original export for a direct replay.

### Send nothing externally

**Reports → Preview permitted view** shows the intended report. The desktop selects **Limited recipient** by default where a permitted view is available. Check the displayed scope before writing a report. Clearing that option selects the full operator view. On the command line, add `--limited` explicitly for a restricted export. **Prepare handover** writes a new local folder, reopens it, checks its contents and returns a receipt. Retain the receipt separately. **Verify handover** checks the delivered folder against the original saved case and the selected scope. A valid operator folder cannot satisfy a limited check. On the CLI, use `--expect-scope limited` or `--expect-scope operator` to require a particular view. **Receive** checks the independent receipt, audience, grant version and current synthetic tick.

The supplied limited example uses audience `customer-demo`, version `1`, and tick `100`. Its interval is [1, 1000). Permission to view, export and re-export are separate. The default re-export policy is off. Each saved source carries an opaque local association for its recipients. Identical permitted reports can have distinct transfer receipts. A report carries no ability to change the source case.

## The thirteen studies

| Workspace | CLI name | Focus |
|---|---|---|
| Change review | `change` | Effective differences, independent prerequisites, exact review scope and measured follow-up |
| Cohort comparison | `cohorts` | Original subjects, current selectors, two captures under two interpretations and paired alternatives |
| Saved questions | `query` | Typed fields, permitted joins, missing or conflicting values, counted units and stable pages |
| Inventory and intent | `inventory` | Field-level reconciliation, revision checks, current authority and exact dated product notices |
| Port moves | `physical` | 144-socket map, cable path, test scope, endpoint substitutions, power and reversal |
| Shared resources | `resources` | Address intervals, common physical supply, joint reservations and surviving dependencies |
| Transitions | `transition` | Ordered changes, checkpoint scope, exposure in transit and timing uncertainty |
| Decision strategy | `strategy` | Same choice wherever the actor has identical information |
| Waves and recovery | `waves` | Reported attempts, peer installations, service measurements, late effects and owner acceptance |
| Service history | `continuity` | Independent approvals and verified completions across changes of membership, shared dependencies and fresh decisions |
| Incident history | `asof` | Identity at an incident, membership, request, dispatch, return evidence and later knowledge |
| Guided investigation | `guide` | Visible dependencies, ranked evidence requests, inert ticket references and changed evidence |
| Recipient ledger | `ledger` | Separate inventory and membership rows, permitted values, local identities and report-only revision |

**Clear** indicates that the named predicate is established within its modeled scope. **Block** means a required property fails. **Hold** preserves an unresolved question. A completed computation can include Hold. A permitted projection deliberately omits the global verdict.

### Read a cohort minimum

The saved question requires its minimum in both captures. A complete, nonempty population below that minimum blocks the comparison even if the other capture is incomplete. For example, one confirmed member and no other possible member cannot satisfy a minimum of two. A missing page or an unsettled second identity leaves that shortfall unproved. An empty selection or an expired question cannot establish a passing check.

Read the paired assignments together. If every assignment falls short on one side, the population fails even if the failing side varies. A minimum shortfall alone does not establish a change in forwarding behavior. Keep the two dated scopes, their rules and the subject findings with the comparison.

### Understand a recovery result

A service check belongs to one workload, terminal, operation, phase and declared path when the transaction plan supplies all those fields. The checkpoint lists expected and observed paths separately. The measured result can disagree with a forecast in either direction. That disagreement is a separate finding from the success of the transaction. Automatically protected members without a named plan have only their stated identity, path, isolation and workload checks.

**Verified barrier** can show sustained restoration as Clear while the change stays on Hold. The proposed deployment has no successful installation result. **Accepted rollback** retains its failed candidate even when restoration succeeds. **Failed restoration** distinguishes restored peer configuration from an earlier incident whose transaction still fails.

The review interval concerns simulated approvals and action times. The separate grant tick concerns access to a saved file. An observation made at one tick can become available to the investigation later. A prior vote needs matching evidence when it was cast. A later matching observation cannot repair an invalid vote.

## PowerShell examples

Run in the extracted package directory. All output names below must be fresh.

```powershell
.\twin.exe review --list --json
.\twin.exe review change --case baseline --save proposal --json
.\twin.exe review measure --review proposal --case late-effect --emit reported.json
.\twin.exe review measure --review proposal --input reported.json --json
.\twin.exe review change --case translation-gap --json
.\twin.exe review cohorts --case reader-drift --json
.\twin.exe review transition --case in-flight --json
.\twin.exe review waves --case delayed-receipt-before --json
.\twin.exe review waves --case delayed-receipt-after --json
.\twin.exe review waves --case failed-restoration --json
.\twin.exe review continuity --case member-restored --json
.\twin.exe review continuity --case disjoint-restored --json
.\twin.exe review query --case operational-realm --json
.\twin.exe review query --case missing-controller --page --json
.\twin.exe review resources --case known-free-open --json
.\twin.exe review resources --case possible-duplicate --json
.\twin.exe review transition --case checkpoint-only --json
.\twin.exe review change --case reviewed-checks --save checked-proposal --json
.\twin.exe review measure --review checked-proposal --case check-before-failed --emit checks.json
.\twin.exe review measure --review checked-proposal --input checks.json --json
.\twin.exe review physical --case observed-move --json
.\twin.exe review asof --case after-correction --json
.\twin.exe review query --case baseline --page --next-cursor page.json --json
.\twin.exe review query --case baseline --page --cursor page.json --json
.\twin.exe review guide --case ticket-context --json
```

The following exercise saves a socket and checks two authorized views.

```powershell
.\twin.exe review physical --case baseline --element port-050 --focus ph-after-move-2 --phase after --reverse --save moves --json
.\twin.exe review reopen --review moves --json
.\twin.exe review workbook --review moves --emit socket-review.xlsx --json
.\twin.exe review workbook --review moves --input socket-review.xlsx --json
.\twin.exe review preview --review moves --limited --at 100 --json
$receipt = .\twin.exe review handover --review moves --limited --save field-copy --at 100 --json | ConvertFrom-Json
.\twin.exe review receive --handover field-copy --receipt $receipt.receipt --audience $receipt.audience --version $receipt.version --at 100 --json
.\twin.exe review verify --review moves --handover field-copy --expect-scope limited --at 100 --json
```

For the signed S1 sample, keep the existing local training profile and use the separate S1 instructions. The application requires its usual Windows account environment. New S3 technical attempt records go under `C:\NetworkTwin\Private\S3\R6\attempts`. They do not replace a saved study or a backup.

Use `--list` after any study to discover other cases. Use `--emit new-file.json` with an example and `--input new-file.json` with your own synthetic copy. The **Bindings** lookup (`--bindings`) on change, inventory and waves returns the exact review reference keys needed by a synthetic issuer. It never supplies reviewer assent.

## Check a fixed investigation plan

In **Guided investigation → Three check plan**, compare step limits 3 and 2. The same three checks are required. A shorter list cannot satisfy this particular plan. A request also has a cost, eligibility conditions and a separate permission. Fitting the count does not establish those conditions for a future action.

## Trace a service history and one attempt

Run in the extracted package directory with fresh paths. The history index lives next to the review. Its schema 3 stores each link to the previous cut. Interpretation 4 shows per-cut decisions. Interpretation 5 adds technical changes and stale decision counts. Both are local history views introduced in R3. They do not emulate an older installed application. A renamed tab or a filtered row does not alter the verified chain.

```powershell
.\twin.exe review continuity --case member-changed --save history --json
.\twin.exe lineage --review history --baseline map-continuity --reader 4 --save history-index --json
.\twin.exe lineage --review history --baseline map-continuity --reader 5 --verify history-index --json
.\twin.exe review change --case baseline --save plan --json
.\twin.exe review measure --review plan --case retry-success --emit retry.json
.\twin.exe attempt --review plan --input retry.json --step pilot --operation op-pilot-retry --number 2 --deadline 20 --json
.\twin.exe review guide --case three-check-plan --save fixed-plan --json
.\twin.exe step-fit --review fixed-plan --limit 3 --json
.\twin.exe step-fit --review fixed-plan --limit 2 --json
.\twin.exe review ledger --case membership-total --limited --json
.\twin.exe review ledger --case baseline --save left --json
.\twin.exe review ledger --case additional-member --save right --json
.\twin.exe compare-scope --left left --right right --json
```

**Attempt** uses the recorded cancellation sequence, receipt observation cut and exclusive deadline. A recovery request needs the version reported by the latest complete scoped controller history. The supplied current version and the request’s expected version must both match that record. A version match alone cannot prove recovery. The attempt status describes the first publication. Read the current step decision and any mandatory failures as well. A disputed receipt can leave publication unverified while an independent failure still blocks the step. A disputed history cannot establish the version or settlement required for a recovery check. An owner decision covers the operation and the measured result within one supplied history. It does not independently attest a retry number across different input files. A failure that becomes known later can block continuation after an earlier completion. Use `--notified-at` and `--display-name` to examine how the same decision appears to the operator. Neither setting changes the recorded outcome. **Compare-scope** compares the saved selection and grants. **Step-fit** takes a saved guided investigation, the declared required steps or a set of currently eligible step IDs supplied with repeated `--step` options and a step limit. It answers only whether those distinct requests fit that count. It does not reserve budget or execute a request.

## Numeric readings and identity

For the finite-world question, a plain equality such as `"equals":"04"` refers to the exact label. Use `"equals":{"unsigned_decimal":"04"}` when the source explicitly supplies an unsigned integer. Only that typed reading is normalized to 4. Textual identifiers retain their spelling.

## Use the right boundary

These are artificial, bounded models. Case permissions, clocks, reviewer roles, observations and issuer records are synthetic declarations. The handover receipt detects differences against a separately retained reference. It is unsigned and cannot establish real identity, revocation freshness or deployment authority. S1’s separately authorized transfer exercises keep their original requirements. The physical workbook is the application's text-only XLSX dialect. Real equipment and operational recovery remain untested.
