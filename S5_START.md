# S5 Scale and recovery

Windows x64, 0.6.0-local.1. Offline synthetic exercises.

From **S4 Extend**, choose **S5 Scale** or press **Ctrl+Shift+5**. To start here directly, run `NetworkTwin.exe --scale` from the paired application directory on C. Keep the worker and both WebAssembly readers with the application. Built-in studies do not require a device, external service or network account.

## See what survives a lost response

1. Scale opens in **Publication & recovery**. In **Recover after a lost acknowledgment**, find the single publication, the departure and the later receipt. The receipt lookup at the end does not cause a second delivery.
2. Select **Keep an uncovered head private**. The commit exists, but the reader still sees only the previous revision. Compare **Commit before cancellation** with **Cancel before publication**. Check when the next reader can actually see the new service view.
3. Open **Live session** with Ctrl+Shift+L. Choose **New session** and create a fresh room. Note the ID. Select **Advance one step**, close the app, reopen that ID and continue from the recorded position. You can also open the same room in a second window. Only an advance with the current revision can win. **Refresh** to see the winner. Keep the original room when an operation is held.
4. In the lost-acknowledgment flow, stop after step 8. The new revision has been committed. After step 9 its coverage allows it to be read. At step 12 a departure is recorded. Acknowledging a departure differs from starting one. Every dispatch in this exercise stays inside the local model.
5. After step 9 select **Inspect service**, then **New**, **Orders**, **Changed** and **History**. Select **Run query**. Compare subject 14 in both revisions. In **Billing** the same policy numbers have different meanings. Try **Gap** to see where evidence stops. Change the selection or advance a step to discard the page. Manual rooms use the explicit CLI grant path.

Live session saves the built-in tutorials. **Return to review** restores your last reviewed profile and its Revert state while you stay in this workspace. Save edited JSON outside the application and session folders before changing studies or closing the application.

A room is a persisted synthetic exercise. It has a catalog and a separate witness on this one PC. Both use local SQLite transactions. The witness can reconstruct a lost catalog when the retained history is complete. An unverifiable reservation or missing witness keeps the room closed. This setup cannot survive loss or undetected rollback of the whole computer. An additional folder on C: is not a backup.

## Nine studies

| Keys | Question | Comparison to try |
|---|---|---|
| Ctrl+1 | Which publication can a reader see? | Compare a missing acknowledgment, an earlier cancellation and an old generation. |
| Ctrl+2 | Who may resume the shared procedure? | Compare missing and restored evidence for B, then a revoked grant. |
| Ctrl+3 | Can two full queues settle a transfer? | Follow source, arrival and child credits. An acknowledgment can be lost after acceptance. |
| Ctrl+4 | Can an older copy restore a retired case? | Compare one shared held object with an unrelated, readable root. Review both expectation agreement and custody status. |
| Ctrl+5 | Can the work fit the stated budget? | Compare six, seven and eight items per batch. Inspect site limits separately from total capacity. |
| Ctrl+6 | Which scheduled items would still need acceptance? | Compare withheld and active crash models. Both retain original arrival times. |
| Ctrl+7 | What do readers experience during recovery? | A 45-second blackout can breach query deadlines even if the writer returns on time. |
| Ctrl+8 | Does every rolling window have enough correct completions? | See how fixed windows can appear sufficient while a rolling interval fails. |
| Ctrl+9 | Can the exact new index answer from its own records? | Compare a clean successor with a stale proof or a missing heavy subject. |

**Clear** supports the question asked by this synthetic case. **Hold** means evidence or work is incomplete. **Block** records a contradiction or failed obligation. A procedure or custody test can confirm that a refusal was correct. A passing test does not grant permission. Select a finding to see the field references. A chart shows quantities from that study, and **All values** shows precise metrics.

The capacity study checks two different clocks. Publication starts at the cut. Item age starts at the original scheduled offer and runs until covered acceptance. Both have a 900-second limit. A passing publication estimate can still leave item age unresolved. See [the capacity study](qa/scale/capacity.md) for the exact formula and a worked boundary case.

## Explore without overwriting

**Edit profile** changes an in-memory copy. **Review changes** evaluates the full edited document. **Revert** returns to the preceding review. **Save input** and **Export report** require new local JSON names. **Verify report** recomputes the exact bytes. The document limit is 1 MiB. A report is at most 2 MiB. A withheld procedure hides the input and report controls.

The CLI exposes 95 editable examples across nine studies. Use `scale list --json` to list them and `--emit` to write an example to a new file. The [study notes](qa/scale/) describe the inputs. Each example uses the JSON format `ntwin-scale/1`, a study kind and an input object. Field pointers are relative to the input. The source identity covers the exact file bytes. Field digests cover canonical JSON values. Previews mark any truncation.

Select **S4 Extend** or press **Ctrl+Shift+4** to return to the previous workspace. Start without a flag for Extend. Use `--compare`, `--tools` or `--explain` for earlier modes. Use the original reader when verifying a historical delivery.

## Reproduce a study

Run PowerShell in the application folder. All built-in inputs are synthetic. Use previously unused output names outside any saved archive.

~~~powershell
.\twin.exe scale list --json
.\twin.exe scale study capacity --case r77-six
.\twin.exe scale study ingest --case active-crash --json
.\twin.exe scale study interactive --case blackout --emit a-copy.json
.\twin.exe scale study interactive --input a-copy.json --export a-review.json
.\twin.exe scale study interactive --input a-copy.json --verify a-review.json
.\twin.exe scale query --root new --partition orders --focus heavy --probe membership --json
~~~

The last query uses the immutable public exercise. A continuation supplied through --after belongs to its exact revision, partition, subject and probe. In a tutorial use **room inspect** at its exact revision. Use **room query** with a scoped read request for a manual session. Both respect visibility and grants.

## Step a saved session from PowerShell

~~~powershell
$id = "review-" + (Get-Date -Format "yyMMddHHmmss")
$room = .\twin.exe scale room create $id --flow lost-ack --json | ConvertFrom-Json
$room = .\twin.exe scale room next $id --if-revision $room.revision --json | ConvertFrom-Json
.\twin.exe scale room status $id --json
.\twin.exe scale room inspect $id --if-revision $room.revision --root old --partition orders --focus changed --probe evidence --json
~~~

**room inspect** supports multiple simultaneous readers, each bound to the exact tutorial revision and a current grant. A writer may ask you to refresh if readers still hold the session. It never retries automatically. The old index is stored in the session header. The new index uses the staged bytes from both journals. The fixed training data in the reader checks those bytes.

Training IDs are 1–32 lowercase ASCII letters or digits. Hyphens are allowed after the first character. **room recover** is a separate action on a missing or older catalog. It checks current evidence before reopening. A room allows 512 work positions with separate space for 128 recovery fences. It reserves enough positions to settle outstanding work before accepting more. Do not manufacture a fault in a room you need. The separate automated tests use disposable rooms.

## Try the compact receipt drill

This optional CLI exercise writes an actual local receipt database. The fast tier stores 5,000 item identities. Use the same name and parameters across this sequence. Use a fresh ID for another drill.

~~~powershell
$trial = "trial-" + (Get-Date -Format "yyMMddHHmmss")
.\twin.exe scale pilot $trial prepare --active
.\twin.exe scale pilot $trial inspect --active
.\twin.exe scale pilot $trial takeover --active
.\twin.exe scale pilot $trial resolve --active
.\twin.exe scale pilot $trial finish --active
.\twin.exe scale pilot $trial publish --active
.\twin.exe scale pilot $trial verify --active
~~~

If preparation is interrupted before the cut is ready, keep the partial record and use a new ID. A partial setup cannot publish. **prepare** is a normal close. The fault supervisor instead stops a disposable writer with an open transaction. The full compact tier uses --tier full and stores 500,000 distinct receipt descriptors. Use --batch 6 or --batch 8 consistently. Each range is one physical acceptance transaction containing multiple logical batches. Raw source payloads, individual route-row bodies and the complete 30-day object history are not materialized.

## Limits

These are local training exercises with fictional roles and modeled time. See [Windows checks](VALIDATION.md) for storage and toolchain requirements. The separate TwinReplay program is outside the study workflow. This branch does not include any production workload qualification or authority to contact devices.
