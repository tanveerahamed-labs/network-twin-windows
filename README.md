# Network Twin for Windows

This branch integrates S5 Scale with the S4 accessibility candidate and the earlier S1–S3 workspaces. It is an engineering snapshot for offline exercises with synthetic inputs. There is no supported release or production capacity claim.

## Opening Scale

On Windows the ordinary desktop uses Direct3D 12. It prefers a compatible GPU and can use the Windows software adapter when available. No additional graphics files are part of the application package. For an OpenGL 2.0 or later display, use `NetworkTwin.exe --glow` to select the previous renderer explicitly. The same option works with a workspace flag such as `--scale`. If Direct3D initialization fails before the application opens, the desktop can try OpenGL once. It never restarts an initialized review. If neither path opens, check the interactive display session and graphics driver.

Start the desktop as usual to open **S4 Extend**. Choose **S5 Scale** or press **Ctrl+Shift+5**. Start directly in Scale with `NetworkTwin.exe --scale`. **Ctrl+Shift+4** returns to Extend. **F6** opens the control finder. The other launch flags and workspaces remain available.

To try the command line, use the paired Windows build described in [Validation](VALIDATION.md). These commands run built-in examples without creating a saved session.

~~~powershell
.\twin.exe scale list --json
.\twin.exe scale study team --case lost-ack --json
.\twin.exe scale study interactive --case steady --json
~~~

Read [the Scale walkthrough](S5_START.md), [session behavior](qa/scale/room.md) and [reference notes](qa/scale/scale.md). The nine studies examine publication, procedure access, transfer, retention, capacity, ingestion, interactive service, bulk processing and successor state. They use synthetic records and modeled clocks.

## Source boundaries

- The root Cargo workspace includes the desktop, CLI and Scale library at 0.6.0-local.1. The earlier libraries retain their own versions. The application runs without a hosted service, GitHub access or an AI runtime.
- The [TwinReplay workspace](qualification/Cargo.toml) contains the separate 0.6.2 replay program and its own lockfile. It requires a controlled test environment for workload execution. The desktop does not start it.
- Private supervisors, acceptance data, timing receipts, saved cases and binaries are outside this branch. Passing source tests does not establish service performance, release approval or trust in an installed package.

The notes below describe earlier versions. Their build and acceptance records apply only to their original packages.

---

# Historical reference · S4 Local R2

Start with [S4 Extend](S4_START.md) and [current build checks](VALIDATION.md). The native Windows app and CLI run eleven deterministic studies. They use generated examples or local training files. The app contacts no devices. Only the explicitly named synthetic formats are supported.

S3 Local R6 and the earlier S2 and S1 workflows are accessible from the S4 desktop. The prior guide below describes those earlier workspaces. Use **S3 Compare** to enter them. The separately delivered S3 Local R6 package remains the baseline.

---

# Historical reference · S3 Local R6

For S3, use the [R6 guide](R6_START.md). It covers phased inventory, actual local slot transitions, typed workbook identity, time windows and stopping points in a synthetic forwarding model. Review tools and the three existing workspaces are part of one Windows application.

## S3 Compare

See [the S3 application guide](S3_START.md) for the default workspace, [S2 Explain](S2_START.md) for detailed synthetic packet and service analysis, and [the validation notes](VALIDATION.md) for the build contract. All three workspaces are part of one application. Earlier guides describe their own original build.

---

# Network Twin · S2 Local R2

Start with [the S2 guide](S2_START.md) for the Orders exercises, then [the engineering notes](VALIDATION.md) for the local build and evidence limits. This source snapshot is for synthetic analysis in the prepared Windows environment.

The following reference is retained for the earlier S1 Evidence workspace.

---

# Network Twin • S1 local R2

**Windows x64 development snapshot 0.2.0-local.2**  
This deterministic Rust application answers two questions about a synthetic service called Orders. Which members are configured at 10:00 UTC, and what does an earlier 09:00 observation establish?

Use synthetic exercises only. The application itself is unsigned. Some exercises have separately signed test data and external training approvals. The application contains public verification keys only. It cannot enroll production issuers, guarantee trusted offline time or give a real recipient access to protected data. No release or redistribution decision has been made.

## Start here

Keep the four runtime files and the `examples` directory together on C:. This working copy uses the prepared private area under `C:\NetworkTwin\Private\S1\R2`. Double-click **NetworkTwin.exe**. No model, GitHub account, device credentials, server or lab is needed. A first start or a large inspection may take several seconds. Read the [verification notes](VALIDATION.md) before rebuilding or moving to another machine.

1. **Inspection** opens X01. The listener 192.0.2.10 on TCP 443 is associated with the Shop pool. At 10:00 on 20 December 2026, A1 maps to WA and B1 maps to WB. The knowledge cutoff is 10:15. FW1/W is firewall inventory context. The earlier E1 conversation has no established serving backend.
2. Click **B1** and follow the L1 and W1 references. In **Source ledger**, select a row to inspect its cells and half-open byte ranges. A pointer of [10,13) covers bytes 10 through 12.
3. Choose **X02**. B1 remains configured. Its workload needs a further observation. Compare X04, X05 and X13 to distinguish a missing listing, a confirmed empty listing and the same empty file without an independent closure witness.
4. Try **X201**. E2 qualifies. E1 remains visible with a port conflict. **X26** shows a workload changing at exactly 10:00. The expired mapping remains available as evidence.
5. In **History**, full-scope local notes can record a reviewer, open question, unresolved step, next owner and completed work. Choose **Save** outside the source folder. Reopen from History to recompute the revision and restore its view. A bookmark does not change the technical answer. Reopening after an editing conflict offers **Restore unsaved draft**. The draft is kept in memory only until you save or exit. Reader2 bookmarks exclude notes, event position and filter text.
6. Open **Signed evidence**. Choose **New member · derived**, then **New member · original**. Both show B1/WB and Z7/WZ. The derived view uses supplied typed roles. The original view also reconstructs the CSV rows. Expand the receipt list and select a row for its evidence.
7. **Handoff** builds a new training folder for an approved exercise, reopens it against the external authority, and publishes it only after agreement. Use X10 for the limited transfer. The separate unsigned practice comparison remains available for learning the wire format. It grants no rights.

Ctrl+O opens a source folder. Ctrl+S saves. Ctrl+1 through Ctrl+4 navigate the main workspace. During a slow read you can choose a different exercise. The previous result stays applied while the earlier reader drains. Closing the application discards unsaved edits.

## Three kinds of evidence

| Input or command | What is checked |
|---|---|
| Operator files · `inspect` | Statements in the selected files. Syntax, scope, timing and locations are checked. Completeness requires independent evidence. |
| Training · `inspect --training` | Exact roles use the installed X01 card. Modified, parseable inputs can contribute explicitly labeled file statements. |
| Matched only · `inspect --matched-only` | Excludes changed roles before decoding. Size limits still cover the whole selection. Failure and absence stay distinct. A saved exclusion retains a fingerprint and size. |
| F25 · `inspect --exercise-card 2501` | All six files must match the separately specified 25 MiB corpus. The built-in X2501 exercise regenerates it without a download. |
| Signed T1 · `verify` | Validates a detached package signature and separate source and grant signatures. Recomputes from supplied evidence. Original additionally reparses raw objects and reconciles their classifications. |
| Unsigned · `compare` | Compares every byte against an installed public exercise. Derived and Intake CSV details here come from that reference. Only a separately authorized signed replay can establish transfer agreement. |

A full directory contains one to six exact lowercase names. Use a fresh flat folder without links or other files. Headers, columns and spelling follow `examples\orders`. Use ASCII, consistent LF or CRLF, unquoted values, a final newline, HH:MM:SS times and canonical IPv4 and port spelling. Keep all generated catalogs, profiles, journals and transfers outside the input folder.

| File | Evidence |
|---|---|
| d1.csv | Service owner declaration |
| f1.csv | Firewall context |
| i1.csv | Listener inventory and validity |
| l1.csv | Pool membership at the requested instant |
| o1.csv | Observed conversations |
| w1.csv | Member-to-workload validity intervals |

## Command line

Use PowerShell in the runtime directory. The commands below select only synthetic examples. Use fresh file names for each optional journal or output.

```powershell
.\twin.exe demo
.\twin.exe inspect .\examples\orders --training
.\twin.exe conversation .\examples\orders --training --json
.\twin.exe demo --case 201 --json
.\twin.exe demo --limited
.\NetworkTwin.exe --reader2
```

An inspection writes local technical attempt records. It leaves the selected data files unchanged. The standalone conversation question opens only i1 and o1. Limited operations request only i1 and l1. Reader2 is an isolated training view in this application. It provides no production account authentication. The data contains no protected customer material.

```powershell
$private = 'C:\NetworkTwin\Private\S1\R2'
$profile = Join-Path $private 'training-ledger'
$case = '.\examples\t1\n7001-derived'
.\twin.exe verify "$case\bundle" --authority "$case\authority" --profile $profile --form derived --workers 4 --json
$limited = '.\examples\t1\x10-limited'
.\twin.exe verify "$limited\bundle" --authority "$limited\authority" --profile $profile --form derived --limited
```

To reproduce a public limited transfer, use the detached approval that matches that exact manifest. No private key is needed or present.

```powershell
.\twin.exe handoff .\examples\orders --case 10 --form derived --approval "$limited\bundle" --authority "$limited\authority" --profile $profile --to "$private\Reader2-new"
.\twin.exe verify "$private\Reader2-new" --authority "$limited\authority" --profile $profile --form derived --limited
```

The verified sample authority contains three independent public signing roles. This application checks signatures, identity, the full role inventory, current permission and local clock continuity before revealing the result. A recognized issuer cannot make a false projected answer true. The original CSV and typed roles must also agree for Original replay.

The shipped signed fixtures have a finite exercise window from 1 December 2026 UTC until 1 December 2027 UTC, with an exclusive end. The reader checks the whole uncertainty interval (one second on either side) and the maximum offline age. Do not change the computer clock to make a fixture pass. A stale fixture needs a new independent issuer.

The CLI accepts 1, 4 or 16 workers. At most two primitive checks run at once. Each verification records a prefix in canonical order. A stopped run is deliberately incomplete. In the following example the first command exits unsuccessfully after 19 units. It records the next field without producing a completed answer. The second command verifies the previous attempt and independently reevaluates the same input under a new budget. A completed predecessor cannot serve as an interrupted run.

```powershell
.\twin.exe run .\examples\orders --workers 4 --budget 19 --journal "$private\partial.jsonl" --json
.\twin.exe run .\examples\orders --workers 16 --resume "$private\partial.jsonl" --journal "$private\retry.jsonl" --json
.\twin.exe demo --save "$private\Orders.sqlite3"
.\twin.exe reopen "$private\Orders.sqlite3" --selection --json
```

## Inspect other synthetic text

Choose **Open evidence → Open text**. UTF-8 text files with a .txt, .cfg or .log extension can be inspected as inert lines. The text has no assigned role, completeness claim or network verdict. Raw text cannot be used as a verified Orders input. The file must be nonempty. The limit is 8 MiB, 100,000 lines and 4,096 bytes per line.

An optional **Archive a copy** writes the original text and its receipt in a new directory outside the input folder. A failed write may leave an incomplete folder. The app refuses a partial archive. Reopen checks the saved bytes and all line ranges. This verifies consistency only. A coordinated replacement of both files cannot be detected without an independent receipt.

```powershell
.\twin.exe text .\samples\example.txt --line 1
.\twin.exe text .\samples\example.txt --archive "$private\new-text-record"
.\twin.exe text "$private\new-text-record" --reopen --line 2
```

## Privacy and local state

An import uses a transient zero-capability Windows AppContainer for the pinned reader, a kill-on-close Windows job and an import-free WebAssembly parser. The runtime checks its pairing, the private pipe sequence and a terminal receipt. Local technical records are written under the private attempts folder. They include digests, role counts and completion state. Only byte-identical pinned public inputs are cached there as raw recovery objects. Selected catalogs store their admitted original data and local bookmarks in SQLite. These stores are unencrypted. A signature provides no encryption.

In the technical logs, a first entry marked incomplete is followed by a terminal entry only after a complete response is reconciled. Retrying always gets a different attempt. Do not use a partial receipt as a result.

The selected training profile stores local time and withdrawal observations. A workspace shared across windows checks the last observed bookmark before replacing a selection. Open an existing revision in History before editing its notes. `reopen --selection --json` includes earlier versions. Local notes never grant more visibility. Use that same profile across operations. Grant validity and the 2026 evidence cutoff answer different questions. A clock discontinuity, a withheld role, competing authority or a known withdrawal can stop disclosure. Restoring the whole computer or replacing a profile cannot establish continuity. Use no real secrets, device captures or protected materials.
