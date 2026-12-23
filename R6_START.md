# Network Twin · S3 Local R6

**Windows x64 · 0.4.0-local.6 · Synthetic evidence only**

Open **NetworkTwin.exe**. Maximize the window if the inspector is clipped. The app opens on S3 Compare. Choose **Review tools** in the left sidebar, or start the app with `--tools`. The earlier default Compare studies, S2 Explain and S1 Evidence remain available. This local development build runs on the prepared Windows account and does not contact equipment, make changes, book infrastructure or verify real-world delivery.

## Large evidence review

1. In **S3 Compare**, choose **S1 Evidence**. Under **Public exercises**, open the Orders menu and select **X2501 · 25 MiB event exercise**. This generates the example locally.
2. To repeat the measured input path on the prepared PC, choose **Open evidence…**, select **F25 · exact 25 MiB event exercise**, and choose **Select folder…**. Open the six-file folder at `C:\NetworkTwin\Private\S1\R2\review\f25-expected\corpus`. The automated measurement starts with a fresh application process and includes a full image capture.
3. Check the event total and its qualification in the result. The file import retains the source positions. The built-in exercise and the external file check are separate ways to open the same workload.

The app keeps the applied review visible until a new result is complete. The loading indicator updates on a timer. A completed job wakes the window immediately. Use **Cancel** to stop a pending import. A loaded result still needs its independent checks before publication.

The result for this example includes 65,535 observed events. That is a lower bound. An open total does not identify a backend or establish dispatch. This build uses the prepared local Windows workspace. Keep the full application folder and its worker, reader and examples together.

## Working with one available processor

Use the complete R6 folder. The desktop and CLI are paired to a specific worker and WebAssembly reader. A worker or reader from an earlier release cannot be mixed into this build. No processor affinity, priority or power-setting change is required. When Windows reports one logical processor, the app can group adjacent verification work. Workers take turns with one request outstanding. Each worker still verifies each assigned unit. The verified result, checkpoint order and evidence remain independent of this hint.

If the app starts with only one logical processor available, it requests nonblocking graphics presentation. It waits only for the remaining part of a 60 Hz frame interval during bursts. This leaves more processor time for work. It does not synchronize updates to the monitor. If you notice tearing or other display problems, close the app and start it with `.\NetworkTwin.exe --native-vsync` to use the standard graphics setting. The desktop chooses the display mode at startup. Changing processor availability later does not change that choice in an open window.

When comparing times, a saved review and an export have different purposes. Wait for checks to complete. Do not assume that a result has been saved because it appears on screen. A sleeping or heavily occupied computer may interrupt a read. If there is a save error, check for an already published revision before retrying. A partial verification is never a completed result.

## Try these first

| Question | Where to look | What to check |
|---|---|---|
| Which of two switches named SW-01 did I choose? | Phased inventory · Second | Only the phase-2 item with serial B is selected. Check the requested identity above the phase cards. |
| What if my selected item disappears? | Phased inventory · Only x | Apply an inventory that replaces X with Y using **Restore on inventory**. X stays visible as a missing request. Y stays unselected. |
| How do I distinguish old evidence from a fresh approval? | Approval coverage | Compare two saved Change reviews. An older missing field stays distinct from an explicit empty set. Use Swap and Compare for the reverse direction. |
| Does a retry still own the slot? | Slot schedule · Retry replay | At 10:04 the original failure has returned. A2 retains the slot. B waits at 10:05 until 10:08. |
| Where does justified traversal stop? | Forwarding path · Adjacency absent | The route is still selected at B. No adjacency proves the next transition. Compare Bound 2 with Bound 3. |
| Which occurrence of 01:15 was used? | Time windows · Fold offset | Compare Eastern with UTC. The opening and closing instants are one hour apart and the end is excluded. One timestamp without its offset cannot settle the repeated hour. |
| Are the two printed identifiers the same? | Asset workbook | Compare Asset text 0012 with Asset number 0012. The row records the stored type. The formatted number is withheld from exact text matching. |
| Who recognizes the package signer? | Signer recognition | Choose a private C-drive training profile folder. One limited handover is replayed under two local recognition policies. Verification reads the same signed bytes in both views. |
| Is a missing interface count zero? | Interfaces ≥ 2 and Interfaces ≥ 10 | The known counts are 2 and 10. The third observation stays unknown in both questions. |

## Open and save the right kind of record

1. **Open history** reads a review-tools history folder. Revision 0 selects the latest complete entry. To inspect an older intact prefix, enter its positive revision number first. **Open input** reads an independent JSON study. An asset study needs its associated workbook, so choose **Asset workbook → Open asset pair**.
2. **Save new** creates a new history. **Append** adds a revision only to the head that you actually opened. An earlier edition remains independently readable. A stale version cannot reinstate its approval just because its contents once matched. The desktop does not autosave.
3. **Compare previous** compares a reopened revision to its immediate predecessor. **Before inventory restore** shows the inventory binding used for the last restore. Saving the same state again advances the revision while that binding stays the same. **Compare** asks you to choose a reference history. The comparison distinguishes selected identities, the selection policy, evidence, approval and membership. **Export result** writes the current evidence view as a new JSON file. An export is distinct from a reopenable history.
4. **All** follows the current inventory and surfaces additions. **None** stays empty. Explicit keys include the scope, phase, item, serial and interface. An absent key remains listed until deliberately dismissed. An approval is a local exercise decision tied to that revision's facts. Editing a selection or changing evidence can invalidate it.
5. In the main **S3 Compare** screen, **Reopen** reads an original four-file S3 review, including a saved query or a change approval. **Change review → Site coverage** exposes practice examples with an empty or populated approval declaration. Save these using the standard S3 **Save review** command. Return to **Review tools → Approval coverage** to compare verified folders.

Keep review folders intact. Use fresh writable destinations outside those folders for additional output. S3 refuses to add unrelated exports, profiles and nested reviews to a saved history or four-file review. Keep other programs and unrelated files out of both formats. The first save publishes the complete folder at once. An interrupted writer can leave an uncommitted draft next to the proposed history or inside an existing history. Names of the form `.compare-<process>-<time>.part` are reserved for drafts. A draft is never combined with a committed review. A published revision survives an interruption before acknowledgement. These are local process-interruption guarantees, not a backup or proof of power-loss recovery.

## CLI walkthrough

Run from the extracted application folder using PowerShell. Choose a fresh working directory on C for your outputs. The commands below use relative destinations. All examples operate on synthetic records. The `tools` commands return JSON.

~~~powershell
.\twin.exe tools list
.\twin.exe tools run rollout --case second --save sw01
.\twin.exe tools run rollout --case reordered --emit reordered.json
.\twin.exe tools open sw01 --replace reordered.json --save restored --export restored.json
.\twin.exe tools compare --left sw01 --right restored
.\twin.exe tools run rollout --case only-x --save one-item
.\twin.exe tools run rollout --case replace-x --emit replacement.json
.\twin.exe tools open one-item --replace replacement.json
.\twin.exe tools run rollout --case serial-a
.\twin.exe tools run rollout --case serial-b
~~~

For an additional revision the caller supplies the exact previously opened head. To express an explicit subset, repeat `--select phase-1/X` and `--select phase-2/switch` as needed. Use `--all` or `--none` as an alternative.

~~~powershell
$first = .\twin.exe tools run rollout --case approved-a --save changes | ConvertFrom-Json
.\twin.exe tools run rollout --case changed-b --append changes --expect $first.stored.seal
.\twin.exe tools open changes --version 1
.\twin.exe tools compare --left changes --left-version 1 --right changes
~~~

Check time and evidence boundaries without changing Windows settings.

~~~powershell
.\twin.exe tools run validity --case fold-offset --zone "Eastern Standard Time" --save clock
.\twin.exe tools open clock --zone UTC
.\twin.exe tools open clock
.\twin.exe tools run schedule --case approval-blocked
.\twin.exe tools run schedule --case before-release
.\twin.exe tools run schedule --case retry-replay
.\twin.exe tools run forwarding --case adjacency-absent
.\twin.exe tools run forwarding --case bound-2
.\twin.exe tools run forwarding --case bound-3
~~~

The first two time commands call Windows with different installed rule sets. The third uses current system rules. This changes the projection only. The four UTC validity decisions and the saved record stay fixed.

~~~powershell
.\twin.exe tools run assets --case site-blank --emit inventory.json --emit-workbook proposed.xlsx
.\twin.exe tools run assets --input inventory.json --workbook proposed.xlsx --save asset-review
.\twin.exe tools run assets --case site-b
.\twin.exe tools run assets --case asset-text-0012
.\twin.exe tools run assets --case asset-number-0012
.\twin.exe tools count --lower 2 --emit count.json
.\twin.exe review query --input count.json --page --json
.\twin.exe tools count --lower 10
.\twin.exe tools coverage --case empty --save empty-sites
.\twin.exe tools coverage --case known --save east-west
.\twin.exe tools coverage --case known-reordered --save west-east
.\twin.exe tools compare-coverage --left empty-sites --right east-west
.\twin.exe tools compare-coverage --left east-west --right west-east
~~~

For the trust comparison choose an existing, dedicated training profile. It will receive a local clock and journal. The example uses the bundled limited training handover. The independent recognition policy does not install keys or change Windows trust settings.

~~~powershell
.\twin.exe tools trust --profile .\training-profile
.\twin.exe tools trust --profile .\training-profile --none
~~~

## Limits that matter

- A history holds at most 128 revisions and 128 MiB of replay data. Keep separate backups. Reopening validates the selected prefix and recomputes the selected result from the original input, including workbook bytes where applicable.
- The slot scheduler runs inert local jobs on a deterministic millisecond clock. Durations and requested outcomes come from the exercise. At most 32 requests and 16 slots are supported. The worker and allocator separately record entry and release. No production scheduler or infrastructure is controlled.
- The forwarding exercise supports scoped documentation IPv4 data, prefix lengths 24–32 and at most 128 transitions. The policy is supplied for a specific destination. A modeled terminal never proves delivery.
- The supported asset dialect has one visible worksheet named **Assets** with headers **name**, **site**, **asset_id**. It accepts bounded, inert inline text and a limited set of integer formats. It is not a general spreadsheet renderer. Numeric identifiers remain numeric even when formatting adds leading zeros. The separate physical inventory workbook keeps its own format.
- A valid local training signature and a matching signer policy do not establish real-world authority or the completeness of the observations.
- See [S3 Compare](S3_START.md), [S2 Explain](S2_START.md) and [the validation notes](VALIDATION.md) for the other workspaces and the build contract.
