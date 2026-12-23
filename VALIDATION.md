# S2 Local R2 engineering notes

The workbook uses one deterministic Rust domain crate, `twin-explain`. The desktop and CLI open questions through the same runtime and re-evaluate saved reviews. The pinned Windows reader runs an import-free WebAssembly parser in a disposable, bounded worker. Runtime evidence import is confined to the prepared Windows environment. This release has no automatic background jobs or device integrations.

## Interpret evidence carefully

- A question and its later observations travel through separate typed envelopes. A review binds original bytes, study, scope, applied work budget, result and result commitment. Reopening recomputes the result from the stored input before comparing bytes.
- Blank forms do not carry authority. A detailed form separates a model digest from each observed record's time, exercise, observer, trial, actual branch, endpoint, direction and phase. An observation must reach its own required terminal. An unrelated connection, a control permit, a missing packet in a lossy capture and an absent trial are insufficient.
- An evidence family is a declared synthetic identity. Repeated copies are not independent confirmations. The application can check local consistency and conflicting reuse of known locators. It cannot establish the independence of an actual organization or observer.
- Context, authority and clock declarations are modeling assumptions. The local records are unsigned. The application provides neither verified production access control nor an external time authority.
- The same rule applies to limited receipts. The restricted interface constrains fields in the response. Opening a full file on the same computer does not establish a new privacy boundary.

## Local profiles

| Profile | Explicit limits and interpretation |
|---|---|
| Card | Four required subjects A, B, G and X in W. Z cannot fill missing W evidence. Documentation IPv4 addresses, explicit TCP sockets, independently bound proxy, member and database legs. A member can have separate data size, encapsulation, MTU, fragment, recovery and retry evidence. |
| Policy | Up to 24 policy editions and 64 instructions per table. Six binary uncertainty keys at most. Location, chain, priority and continuation determine the winner. Unknown insertion order and an unknown suffix remain distinguishable. |
| Direct | One or two ordered mappings with port changes. One pair or a complete five-phase exercise. At most 16 stages per leg and four shared binary choices. Every required return binding needs its own owner and epoch. A logical translation device may name a physical peer through the supplied pipeline. |
| Time | A UTC second in one synthetic day, or exact decimal-string nanosecond instants for the precision study. A point is distinct from a half-open interval. A label or address alone does not establish incarnation. Up to 96 visible, scoped origins and 1,024 intake entries. |
| Service | Up to 32 requests, 512 attempts and 512 events. One request may have multiple attempts sharing an upstream connection. Keep connection, generation, stream, cache origin, request, operation and transaction distinct. Deadlines for effect and fulfillment are separate. |
| Capacity | One concurrent-slot resource dimension. Up to 32 demand reports, eight server aliases, 16 implementations and 128 vectors per implementation. Up to 256 worlds and 1,024 joint checks. Physical identity, release evidence, selector order, competing grants and possible supply snapshots affect different claims. |
| Cohort | One network model, one resource ledger, explicit server bindings and either independent alternatives or an admitted relation between the two. Up to 256 joint rows. The selected service check and the requirement for every branch are shown separately. |
| Decisions | One exclusive choice per attempt. Up to 64 finite assignments, eight actions, four outcomes per action and eight named scenarios. A strategy uses the same action throughout each indistinguishable group. The bounded model does not synthesize adaptive retry policies. |
| Assessment | Up to 512 observed events. A transaction join requires operation and attempt keys, scoped selector and service identities, common event references, the measured branch and an independent journal. The result concerns that specific attempt. |

Use `--list` to discover the public exercises for a study. Use `--emit` to inspect the exact input shape. Question intake and normalized JSON each have a 512 KiB bound. A full saved answer is limited to 16 MiB. Fresh names are required for exports. Record identity and native priority are different from a file's array order.

## How to construct a new synthetic measurement

The network forecast must already be saved. The operation binding resides in `linkage.binding` in the observation form. Only the expected request and transaction context are inputs to its trial locator. The matching acceptance and measurement records must supply that locator independently. Reassigning an existing observation to a different question is invalid.

For the synthetic issuer, use the public Rust `Binding::qualified_trial()` method. It returns the lowercase SHA-256 of a compact UTF-8 JSON array in the declared serializer field order, without whitespace. With `b` denoting the binding, the following lists the fields in order.

```text
["linked-trial/1", b.forecast, b.subject, b.utc_day_ns, b.scope,
 b.service_scope, b.key, [b.member, b.member_principal],
 [b.principal, b.account, b.target], [b.bridge, b.reply]]
```

Preserve the nested key order from the emitted example. UTC nanoseconds are decimal strings. The same value must identify the original acceptance event and the trial in the measured records. This construction checks internal consistency only. It establishes no authority. A second issuer needs a separate scoped grant and direct registry evidence. Payload samples compare opaque synthetic identifiers. No raw payload, receipt signature or causal acknowledgment is inferred.

For a service dispatch window, define the issuer, tenant, service, exact day, attempt namespace and routing scope in the profile. The qualifying window and each event must be covered by its own observer at the relevant time. A half-open nanosecond window may be narrower than the inclusive client-attempt interval. The service and historical clock use the same knowledge cut. A single alias across unrelated issuers carries no identity proof.

## Work and failure semantics

A completed answer can have unresolved claims. A partial computation has no completed digest. The flow work unit is a bounded trajectory for one subject in a shared assignment. Cohort work also charges one bounded capacity evaluation and each joined row. The order exercise has its own declared units. Studies without a prefix profile reject shortened budgets. The worker profiles are 1, 4 or 16 with at most two physical evaluations active in the ordered scheduler. Work order is deterministic. These examples do not establish the architecture's full-scale expansion or timing targets.

## Reproduction from source

Use the prepared C: development environment, pinned Rust 1.100.1 GNU toolchain, Windows libraries, the installed wasm32-unknown-unknown target and existing local Cargo cache. Keep the checkout and target directory on C:. Run from this checkout’s root with its own target directory. The build helper checks its source checkout before starting the paired build. The included xtask builds the reader first and binds the desktop, CLI and worker to the companion binaries.

```powershell
cargo fmt --all -- --check
cargo run --offline --locked -p xtask -- lint
cargo run --offline --locked -p xtask -- test
cargo run --offline --locked -p xtask -- build
```

The emitted `PAIR=` directory is the runnable set. Keep the files together. The capture build is reserved for QA. The shipping development archive contains the ordinary desktop. Results and qualification boundaries belong to the accompanying verification report.

---

# S1 evidence workspace reference

The historical notes below apply to the original workspace included in this build.

# Engineering notes | S1 local R2

This is an unsigned Windows development build for the synthetic Orders training environment. Data signatures authenticate the included test records against their pinned exercise issuers. They do not sign the application or prove production deployment.

## How the implementation works

| Component | Responsibility |
|---|---|
| twin-core | Typed facts, shared column constraints, immutable evidence identities, coverage, canonical work order, point and half-open interval queries, compact CBOR writer and bounded indexed lookups |
| twin-channel | Per-attempt private pipe frames with selection binding, 64 KiB chunks, sequence checks, digests, an explicit trailer and EOF. [Postcard](https://docs.rs/postcard/1.1.3/postcard/) carries private typed CSV replies. The text preview reply stays JSON |
| twin-reader | Rust WebAssembly decoder for selected CSVs or inert unbound UTF-8. The guest receives no imports or file paths |
| twin-worker | Single-use interpreter with fixed module pin, guest memory, fuel and response size limits |
| twin-runtime | Pinned local input, AppContainer and Job Object management, evidence admission, transactional catalogs, notes, ordered verification, signed replay and handoff |
| twin-cli and twin-desktop | Front ends for the same runtime. The separate conversation question is available from the CLI |
| xtask | Binds the specific worker and module into the front ends. Validates and stages 205 sample and approval files through a fixed index |

### Input and recovery

Input selection is confined to C:. The flat Orders limit is six regular files, 32 MiB total, 100,000 physical data rows, 4,096 bytes per line and 512 bytes per cell. Limits apply even to unmatched roles. The isolated text profile accepts up to 8 MiB of UTF-8 with a separate line ledger. It cannot create a network fact or workflow step.

The [Windows AppContainer](https://learn.microsoft.com/en-us/windows/win32/secauthz/appcontainer-isolation) reader process is created suspended with an explicit pipe handle list, a one-process Windows job, a 768 MiB process commit limit and a temporary AppContainer requested with zero capabilities. The runtime checks the identity, capability count and job affiliation before resuming it. Temporary profile storage is removed before evidence is sent. A start or verification failure holds the operation. The WebAssembly guest budget includes 256 MiB of memory, a fuel ceiling and a 128 MiB response cap. The read path applies a 60-second deadline. These are implementation ceilings, not promises of throughput. An OS failure before setup cleanup or an abrupt parent failure during profile creation may leave empty temporary profile state. Avoid removing unfamiliar profiles manually.

The desktop and CLI must be used on a prepared Windows account. AppContainer setup relies on ordinary Windows per-user local profile paths and a C: system volume. The process creates a disposable per-app profile only for its own reader and releases it during startup. [Microsoft describes the per-user profile lifecycle](https://learn.microsoft.com/en-us/windows/win32/api/userenv/nf-userenv-createappcontainerprofile). This is separate from the application's training grant journal.

The private Windows training workspace is `C:\NetworkTwin\Private\S1\R2`. It contains the prepared `attempts` and `training-ledger` directories. Attempts begin as incomplete. A positive readback receipt follows only after process completion and reconciliation. Raw recovery copies in this cache are restricted to pinned public exercise objects. A failed operator import does not silently archive arbitrary input bytes. Technical records can still contain file digests, sizes, role IDs, ordinals, counters and timing. The selected original remains the recovery source for other files.

New catalogs use [SQLite WAL](https://www.sqlite.org/wal.html), full synchronous writes and a passive checkpoint. A long reader can retain the previous generation while the next one becomes visible. Older version-3 rollback catalogs stay in their prior journal mode. There is no automatic migration for internal development schemas 1 or 2. The catalog places raw objects, immutable revision, selection and head in an admission transaction. The previous visible result survives a rejected successor. Reopening recomputes the answer. Local bookmark edits check the previously observed value and retain earlier selections. The local data is unencrypted.

### Ordered work

Role slots and their rows are committed in ASCII role and original ordinal order. Output fields follow the selected question order. Exact X01 costs 20 units, the limited exercise costs seven and the 25 MiB exercise costs 65,554. Verification workers can finish out of order. Bounded speculation reserves the earliest unfinished item, with a two-operation CPU cap. Starting 16 worker threads on X10 cannot create 16 distinct contributions. Query evaluation and final answers are deterministic, with ordered parallel verification of the admitted input. The complete evaluator is not a 16-way parallel solver.

Durable journals are separate from the evidence root. A small run records each prefix. A large run amortizes checkpoints in blocks of at most 128 units. Interrupted runs have no completed replay digest. A damaged last record, impossible slot, wrong root or completed predecessor blocks resumption. An incomplete trailing write can lose only the uncommitted suffix. A restart recomputes from the start. Checksums cannot detect malicious replacement of the whole local history. The GUI's pending selection cannot replace the applied revision with a late answer.

### Signed synthetic replay

The receiver enforces the frozen Orders 1.0 dictionary, profile and operation order. The manifest, independent source authority and grant each require a different pinned public key. The implementation uses coset 0.4.2 and RustCrypto p256 0.13.2 for detached [COSE Sign1](https://www.rfc-editor.org/rfc/rfc9052.html#section-4.2) and the [ESP256 profile](https://www.rfc-editor.org/rfc/rfc9864.html#section-2.1). The application contains no private signing material. New signed content needs an independent issuer. Public examples do not authorize working with private production evidence.

The grant binds the exact manifest and source-record digest, purpose and recipient. A duplicate, disputed or withdrawn source blocks the affected authority slot in the same local profile. A revoked transfer cannot be reopened by restoring an older grant within that profile. Full Original and Derived examples share one external source record. Only Original replay verifies the underlying CSV classifications. Limited replay has only i1 and l1 and no raw pointers. Authority and private clock state remain outside the transfer. In a synthetic exercise, a system clock with an assumed one-second error bound and persisted high-water mark limits disclosure. That cannot replace independent trusted time or current online revocation. Replacing the whole profile or restoring the whole computer defeats local continuity evidence.

A valid replay receives a freshly computed answer. Intake deliberately omits any result and is independently evaluated. For the large exercise, the separately generated reference approvals are only manifests, signatures and external records. Handoff constructs the data files from the actual exercise and verifies them again before making a new destination visible.

## Local results • 21 December 2026 UTC

The ordinary build passed 92 Rust tests, including 29 full CLI integration tests. Format and lint checks passed. The independent fixture producer supplied 32 signed scenarios, including unfamiliar members, duplicate and malformed source records and a deliberately false signed result. Across 62 invocations, all 13 eligible scenarios and 19 failure scenarios behaved as expected, as did the extra continuity controls. Acceptance is for this synthetic trust domain only.

The independent custodian exercised 19 previously committed cases. The final private transport update was checked against the custodian's frozen outputs in 110 fresh invocations. Results, diagnostics and exit codes agreed. The two new history timestamps differed. A catalog from the prior build also reopened identically.

The first series used JSON between the isolated reader and host. All 1,000 warm answers matched but one launch took 30.43 seconds, above the local 30-second target. The private typed response now uses a compact encoding. It preserves the public CSVs, canonical CBOR, external grants, question results, saved evidence identities and JSON CLI contract. Tests after this change gave the following local results on the same Windows development host.

| Fresh process | Launch to rendered answer | Render to full handoff agreement | Warm answers |
|---|---:|---:|---:|
| 1 | 23.89 s | 20.31 s | 200 / 200 |
| 2 | 23.39 s | 19.85 s | 200 / 200 |
| 3 | 23.00 s | 20.96 s | 200 / 200 |
| 4 | 23.37 s | 19.87 s | 200 / 200 |
| 5 | 23.07 s | 20.78 s | 200 / 200 |

| Warm question | Worst p95 |
|---|---:|
| Membership | 48.52 ms |
| Workload binding | 48.75 ms |
| Event page | 48.37 ms |
| Original cell | 56.43 ms |

The app was built and exercised on Windows 11 Pro with 12 physical cores, 14 logical processors and 15,804 MiB reported visible memory. Work used BelowNormal priority, one compilation job, one test thread, and at most two active ordered primitive checks. Timed tests used the instrumented desktop and the same CLI, worker and module as the deliverable. The system file cache was not forcibly cleared. The receiver used a fresh profile on the same computer. No independent disconnected computer or field installation was used. The largest sampled desktop process peak was about 530 MiB. The largest reader peak fell from about 427 MiB to 218 MiB. Each measured trial retained about 145 MiB of output including the captured receiver JSON. These are per-process and per-directory measurements.

As a separate diagnostic, the delivered CLI regenerated a full-size Original packet, validated it and opened it again under a new receiver profile in 51.68 seconds total. Independent checking of all IDs and witness pointers followed. Original and Derived yielded the same projected answer. The final size of this diagnostic directory was 209,474,137 bytes, including the 87 MB raw-detail report. The end-of-run footprint does not establish a disk ceiling.

Cancelling a live import returned the previous applied view in 46.13 ms. Independent termination of the parent or reader yielded zero partial answer bytes. Both left the saved evidence and original source intact. A controlled test stopped the actual WAL writer on both sides of commit, then repeated the admission. A separate test worker stopped after writing the body and before the final receipt. All three recovered with the expected head and one logical effect. A real long-reader test retained its prior generation until release. SQLite's page limit produced a database-full condition without filling the volume.

The source archive includes test-only features and negative data. The ordinary Windows package excludes those instruments, the test-only helper scripts, all private keys, source code, private catalogs, developer logs and Git metadata.

## Build and test locally

The verified toolchain is Rust 1.100.1 for `x86_64-pc-windows-gnu`, the matching `wasm32-unknown-unknown` standard library, Cargo, Clippy, rustfmt and GNU assembler and DLL tools. Windows supplies winsqlite3. Compiled outputs use the development profile. The WebAssembly module uses the workspace reader profile. Environment-specific paths below refer to the existing private tool folder on this computer. No global PATH change is required. The archive does not embed the compiler or Cargo cache.

Run these commands in a fresh PowerShell session from the source folder. Settings apply to that session only.

```powershell
$ErrorActionPreference = 'Stop'
$local = 'C:\NetworkTwin\Private\S1'
$target = "$local\toolchain\lib\rustlib\x86_64-pc-windows-gnu\bin"
$systemPath = ($env:Path -split ';' | Where-Object { $_ -match '^C:\\' }) -join ';'
$env:Path = "$local\w64devkit\bin;$target\self-contained;$local\toolchain\bin;$target;$systemPath"
$env:CARGO_HOME = "$local\cargo-home"
$env:CARGO_TARGET_DIR = "$local\target"
$env:CARGO_NET_OFFLINE = 'true'
$env:CARGO_BUILD_JOBS = '1'
$env:RUST_TEST_THREADS = '1'
$env:RAYON_NUM_THREADS = '2'
$env:CARGO_INCREMENTAL = '0'
$env:LIBRARY_PATH = 'C:\Windows\System32'
$env:TEMP = "$local\tmp"
$env:TMP = $env:TEMP
[System.Diagnostics.Process]::GetCurrentProcess().PriorityClass = 'BelowNormal'

cargo.exe fmt --all -- --check
if ($LASTEXITCODE -ne 0) { throw 'Formatting check failed' }
cargo.exe run --locked --offline -p xtask -- lint
if ($LASTEXITCODE -ne 0) { throw 'Lint failed' }
cargo.exe run --locked --offline -p xtask -- test
if ($LASTEXITCODE -ne 0) { throw 'Test failed' }
```

Use the printed `PAIR=` folder. The build pairs the exact worker and module with the CLI and desktop and stages independent copies. Raw target files may be linked or unpaired. They are unsuitable for the local artifact. Keep the complete four-file runtime and indexed examples together.


### Development-only checks

The ordinary executable never reads fault-test switch variables. The `xtask` targets `capture`, `fault-db` and `fault-reply` are separate, explicit QA builds. Do not distribute or use them for ordinary work. The capture harness drives real egui states and renders the native window. The two failure builds interrupt a disposable writer before or after commit and stop a separate reader after the data but before the completion frame. None of these modes is proof of physical power-loss durability.

The supplied T1 examples are synthetic. Their 13 positive packets are under `examples/t1` and their 19 deliberate refusal cases remain in `qa/denials` in the private source archive. The two compact F25 approval folders are under `examples/f25-approval`. The build stages exactly the files listed in `examples/INDEX.sha256`. A changed witness, an omitted role in the wrong scope or a self-consistent false projection cannot be promoted by a valid signature.

### Field measurement method

The independent workload producer generated six source files totaling 26,214,400 bytes. The event file has 65,535 distinct IDs. The final ID is shorter than the others. Hold the question and source clocks fixed. The external oracle computes an ordered stream of all event IDs and another of all 65,538 witness IDs. Both must agree byte for byte. The identity check covers more than a count.

A trial starts from a new process with a fresh private result directory and a new receiver profile. It includes a screenshot of the first correct rendered desktop result. The timer continues through independently approved Derived output, complete local readback, reopening the transfer in a separate CLI process and comparing the full ordered streams. The warm series then interleaves 50 membership, 50 mapping, 50 paged event and 50 original cell requests in that same loaded desktop. The harness verifies contents and measures through the subsequent UI frame. The 48th fastest of 50 is the nearest-rank p95. The maximum p95 across five runs is reported separately per question class. QA uses the actual application binaries and product code paths with programmatic selection and timing in a separately compiled desktop. An independently observed, signed field installation remains unverified.

### Open boundaries

Independent training fixtures do not replace a separately authorized code signer, real recipient identity, independent trusted time, encryption, external rollback evidence, a disconnected installation, or physical transfer. Neither the local Windows development host nor the independent-agent replay is a separately administered blind field trial. Remote desktop, Narrator, full scale/localization coverage and power removal need separate tests. No lab, router login, traffic injection, device change, public workflow or unattended release was used. The evidence supports the synthetic Orders profile only.
