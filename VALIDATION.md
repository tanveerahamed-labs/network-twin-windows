# Integration checks for S5 Scale

This integration starts from the S4 accessibility source and adds the S5 studies and standalone replay workspace. Keep the root build, the replay build and all earlier evidence distinct. Recheck the exact candidate whenever the source, test population or build conditions change.

## Windows checks

Use the pinned x64 GNU Rust toolchain and the WebAssembly target specified in `rust-toolchain.toml`. Supply the matching GNU assembler and import tools, the Windows system SQLite library, a populated dependency cache and a working Windows AppContainer. Use a fresh `CARGO_TARGET_DIR` outside the checkout on C for this build. Choose separate local temporary storage. The commands below do not install prerequisites.

The prepared Windows application uses private directories under `C:\NetworkTwin\Private\S5`. The intake journal requires `attempts`. Session and pilot exercises require `sessions` and `pilots` respectively. Keep those folders and their records out of version control. Do not substitute a temporary shared directory. Linux checks for the earlier S4 branch are diagnostic only. Persistent cross-process Scale rooms and pilots are scoped to Windows.

From the checkout root, run the integrated checks with locked dependencies.

~~~powershell
cargo fmt --all -- --check
cargo run --locked --offline -p xtask -- lint
cargo run --locked --offline -p xtask -- build
cargo run --locked --offline -p xtask -- test
~~~

Use the matching staged executables and WebAssembly modules produced by `xtask`. Exercise both navigation directions between S4 and S5, the older routes and the finder. Confirm the local input, exported report and reopened result refer to the same review. Keep native interaction checks distinct from headless layout tests.

### Windows presentation

Keep the ordinary package unchanged. Use a working interactive session. Observe startup without flags and on a plain copy at a different path. Confirm the initial view, changing painted content, keyboard and pointer operation, accessible focus, resize, minimize and restore, file dialogs, export and a fresh reopen. Check both ordinary timing and `--native-vsync`. Repeat on compatible GPU hardware as well as the [Windows software adapter](https://learn.microsoft.com/en-us/windows/win32/direct3darticles/directx-warp) when available.

The renderer records a bounded `NT_RENDERER` category at application creation. The Direct3D categories are `dx12-hardware`, `dx12-cpu` and `dx12-other`. A separately selected `--glow` session uses `glow`. A pre-start retry emits `NT_RENDERER_RETRY`. Neither an initialization message nor an error dialog proves a usable application. Keep any separately provisioned graphics environment distinct from an ordinary launch.

Windows uses the pinned eframe and WGPU versions, the DX12 backend and the system FXC shader compiler. Keep dependency versions, checksums and applicable license notices with any separately prepared distribution. A diagnostic OpenGL provider is outside the ordinary five-file runtime set.

### Saved reviews

Retain the original executable and inputs for historical evidence. A changed computation or reader can invalidate a stored result. Keep the original intact and evaluate its input into a fresh destination. Do not substitute a recomputed answer for a historical receipt. For the current paired CLI, compare the Warehouse subtotal to its underlying assignments, the cohort population to both dated bounds, and disputed device policy to both source witnesses after reopening.

## Separate replay workspace

These additional commands check TwinReplay from the same checkout. Provide the local SQLite import library through the build environment. Keep the controlled launcher and its inputs outside this source tree.

~~~powershell
cargo fmt --manifest-path qualification/Cargo.toml --all -- --check
cargo clippy --manifest-path qualification/Cargo.toml --locked --offline --release --all-targets -- -D warnings
cargo test --manifest-path qualification/Cargo.toml --locked --offline --release
~~~

Do not use study scores, worker unit tests or GitHub job timing as a substitute for an independently registered workload evaluation. The [transfer journal contract](qualification/TRANSFER.md) describes admission, cancellation, available journal space and upgrade behavior.

## What to verify

Section numbers in the study notes identify design references. Each study describes its own public, synthetic input and calculation. Private acceptance data and grading instructions are excluded.

| Boundary | Independent test | Limit |
|---|---|---|
| Study intake | Compare each built-in case with its file, report and input-relative witnesses. Include misbound, repeated-key and oversized documents. | Public examples use artificial evidence only. |
| Procedure | Compare permission refusals byte for byte. Verify a missing step stays open, a valid replacement reopens the right step, and saved evidence has the right version. | Role and clock labels exercise the policy model. No external identity provider. |
| Team | Compare step-by-step positions against an independent ledger. Test a racing revision, lease expiry, late observer, lost acknowledgment and missing witness. Reopen after interruption on either side of commit. | This machine holds both SQLite databases. Correlated rollback, machine loss and power-fail behavior require separate evidence. |
| Service evidence | Verify two old and two new partitions against the independent cards. Exercise every page and cursor. A current reader must have a matching grant, receipt and exact root. Several readers may pin the same revision while the writer waits for a fresh attempt. | The settled teaching fixture contains 28 reference rows. No live forwarding inference. |
| Transfer and retention | Cancel before and after settlement. Track both capacity buckets, lost replies, active pins, restoration fences and missing history. | Only the declared finite training vocabulary. |
| Load | Compare integer event schedules, rolling boundaries and exact identities. Count and check all actual receipt descriptors in a second implementation after releasing the writer. | Queues and workload clocks are modeled. The compact ledger records IDs and declared weights. No 52 GB replay, full 30-day history or network service benchmark. |
| Desktop | Exercise controls at both supported layouts, collect actual windows, reopen training rooms and run earlier workspaces. | Instrumented capture is a separate build. Use the ordinary app to work. |

The sections below describe historical builds and their original paths. They do not set the acceptance status of this branch.

---

# Historical S4 Local R2 engineering notes

R2 is based on the first verified S4 source inventory, identified by S4-PARENT-SOURCE.sha256. The original S4 added a Rust study library, an offline WebAssembly module and a native workspace to the verified S3 Local R6 inventory. S3 remains available as a separately identified baseline. Installed examples, both module files, the worker, desktop and CLI form one set. A new Extend reader has its own hash and cannot replace the Orders module.

## Input and storage checks

The public assessment path starts with the file reader. It validates explicit endpoint addresses before applying scope and eligibility rules. Preserve the original raw input and its byte offsets. Code using a directly constructed Rust workload without file intake has an additional conservative check. An unfit in-memory endpoint never contributes capacity. Those low-level checks are separate from validation of supplied files.

The reader binds the rules and the exact module to each save. Verify the checksum, origin metadata and rule version before treating a record as current. A complete but incompatible record requires its original reader. The raw input may be separately assessed under the current rules. The deployment is local and unsigned.

## Reproduce S4 on the prepared Windows host

Use the existing x64 GNU Rust 1.100.1 toolchain and its wasm32-unknown-unknown target. Use a fresh target directory on C for each checkout, a separate local temporary folder, the populated local Cargo cache, and the Windows user’s actual LocalAppData Packages directory. The isolated worker requires a working Windows AppContainer. Earlier intake workflows also require the prepared private C-drive S4 attempts folder and the inherited local fixtures and training ledger for those exercises. Preserve all previous saved records. No external package fetch is part of this procedure.

Run from the workspace root.

    cargo fmt --all -- --check
    cargo run --locked --offline -p xtask -- lint
    cargo run --locked --offline -p xtask -- build
    cargo run --locked --offline -p xtask -- capture
    cargo run --locked --offline -p xtask -- test
    cargo run --locked --offline -p xtask -- build

Use the ordinary **PAIR** emitted by build. The test invocation runs the workspace with real CLI pairs. The second build must reproduce the ordinary pair. Capture creates an instrumented desktop for local verification. It is excluded from distribution. Test-only desktop actions use the opt-in paired-actions feature, the three exact module and worker pins, and an isolated copy of the test executable beside those paired files. See the local verification bundle for the staging procedure.

The independent tests, private authority records and grade keys are outside the product source. Current S4 inputs, admission limits and stable finding IDs are described in the profile guides. Review guides stored in the source are under qa/extend and their packaged counterparts are under profiles. For a saved case, the parent link is a detached reference. Verify the parent and the transformation separately before relying on it. The package does not assert a trusted acquisition time, real device origin, disaster recovery or a complete environment census.

The desktop and CLI are two consumers of a single deterministic engine. A worker-count option controls bounded verification of source ranges. Each review sends a single file through the guest. Comparing user interfaces or repeating that same reader cannot establish independent device truth. Consult the separately issued verification report for every measured outcome and open boundary.

---

# Historical engineering notes · S3 Local R6

## Reproduce the local build

This package targets the prepared C: workspace. The earlier S2 Local R2 source, runtime and evidence files were verified and frozen separately. R6 starts from the verified 706-file R5 source in a separate workspace. The source inventories S3-R5-SOURCE.sha256 and SOURCE.sha256 identify the parent and the new tree. R5 and the original R4 evidence remain available separately. The local branch has no commits or remotes.

Use the prepared Rust 1.100.1 GNU toolchain for Windows x64, the wasm32-unknown-unknown target and the existing local Cargo cache. The development host provides the Windows reader environment and toolchain. Start at the extracted source workspace root. Keep a separate empty CARGO_TARGET_DIR for each checkout. Never promote a lone binary from a mutable debug directory.

```powershell
cargo fmt --all -- --check
cargo run --locked --offline -p xtask -- lint
cargo run --locked --offline -p xtask -- test
cargo run --locked --offline -p xtask -- build
```

The paired output directory has the ordinary desktop, CLI, interpreter host and reader module. The capture feature is for desktop verification only. The two application binaries use the same runtime and explanation engines. The reusable S3 crate contains typed inputs, deterministic calculations, workbooks, observations and recipient projections. The file boundary uses the paired reader for untrusted input. All S3 facilities are local synthetic exercises.

## Current storage and evidence

Run on the prepared Windows account with ordinary local and roaming application profile paths. S3 technical attempt journals and permitted cached training inputs use the existing C: workspace under `C:\NetworkTwin\Private\S3\R6\attempts`. The earlier signed reader continues to use its established S2 training profile to retain local validity observations. Keep that ledger intact. A separate X10 test on a fresh profile needs an existing empty profile folder. All clocks, owners, tickets and device observations in S3 are supplied synthetic fields. Tests use a CLI and worker paired with the ordinary desktop. The optional capture desktop is a separate QA build.

## R6 single-processor profile

**Input.** The trusted one-use worker first checks the whole staged frame against the integrity-checked bytes received through its pipe. It hashes each present role from the bytes actually staged in the interpreter. It uses the same SHA-256 library and supplies the offset, length and digest through a separate, fixed guest-owned table. The private orders_role_bindings_v1 export binds this worker to its matching reader. Neither input files nor the calling application supply the table. The native portion only decodes the six length prefixes. The reader has no imports. It still classifies all rows in WebAssembly. The parent independently verifies the source digests, physical spans, values and diagnostics before admitting a receipt. No saved answer replaces computation.

**Resource accounting.** The interpreter fuel ceiling, memory limits, process containment and time checks are unchanged. Native hashing remains inside the isolated worker and the end-to-end clock. It no longer consumes interpreter fuel. The metered instruction total therefore measures only the remaining guest work and cannot be treated as a whole-program speed ratio. An input previously refused for guest fuel exhaustion may now complete. On valid ordinary rows a bounded ASCII scan finds separators and validates the common character set together. Every exceptional token follows the general grammar and its original diagnostic precedence.

**Dispatch.** Windows process affinity is queried as a read-only hint. On an unambiguous single processor the first 16 units retain the per-unit worker rotation. Later groups contain at most eight units each. Only one request can be outstanding on a single processor. Other masks retain up to two. This prevents one worker being preempted mid-check from creating unnecessary overlap on a single CPU. The measured peak remains a real counter. At most 16 distinct ordinals can be uncommitted. Workers still check and hash each unit separately. The coordinator checks cancellation and the deterministic budget per unit, admits in canonical order and keeps every durable checkpoint. Telemetry such as peak simultaneous work varies with scheduling. It stays separate from the deterministic answer.

**Desktop.** Unfiltered evidence uses physical row numbers directly. A filtered ledger keeps a separate selection. The drawer uses a bounded preview and separately checks which source roles need attribution. Completion wakes the interface. On Windows, the read supervisor waits on the real child handle in short cancellable intervals. When Windows exposes exactly one logical processor at startup, the app requests nonblocking swap and yields the unspent part of a 60 Hz frame period before a new frame. First frames, idle gaps and repeated passes of a frame incur no extra wait. The limiter never schedules an update and never discards a submitted frame. Normal swap synchronization remains available with --native-vsync and is the default otherwise. The QA timer includes capture and lossless PNG encoding. A warm query waits through at least one visible, unclipped UI pass and a subsequent frame. The previous capture implementation could advance past an invisible sizing pass. This is a stricter QA check and does not establish physical monitor presentation.

## R5 performance boundaries

The decoder still analyzes every row of the supplied bytes in the isolated reader. If typed subjects strictly increase, the rows themselves establish uniqueness. For any other order, exact typed equality of the time and the full fact decides first admission. The reader counts distinct subjects separately. It retains physical order and never emits results by iterating a hash table. After parsing, the reply owns all its fields. The guest reuses the staged buffer to serialize those fields and falls back to the original encoder if more space is needed. The original physical order, all line spans and all diagnostics are retained. The host independently reconciles the reply against the selected files. Worker scratch buffers hold one row encoding at a time. They never cache a result or replace a ledger entry.

The measured QA desktop opens the six independent F25 files in a new process. Its cold marker remains after first-frame capture and PNG writing. This is a fresh process on a warmed Windows host. It does not imply that the operating system file cache was empty. Its sender and fresh receiving CLI must agree with the reference at every trial. The field threshold is graded on every series using its worst run, with no deletion of earlier failures. A successful local test does not certify physical presentation latency, other hardware or live operations.

A cancel signal can arrive while the evaluator is revisiting already verified inputs. In that case the journal preserves the verified input boundary, only after the application confirms the signal and checks the replay cursor against the scheduled unit. A cancelled attempt contains no completed answer digest. A retry verifies the prior attempt and recomputes from the start.

The Windows host checks the full content of each approved training object in 64 KiB blocks and keeps the verified handles until the final readback receipt is synchronized or the attempt stops. A first use writes and verifies a private draft before giving it its final name without overwriting an existing object. Another writer can win. The final bytes are checked in either case. A process interruption can leave an unused private draft. An existing mismatched object remains an error. No power-loss guarantee is implied.

## R4 verification boundaries

Reader intake parses each typed review document or Assets worksheet inside the paired WebAssembly module. A workspace history binds revisions to the previous record and replays the selected document. Save uses a new directory, synchronized files, readback and a directory rename. A command-line supervisor can request explicit progress checkpoints with `--confirm-stages`. On each JSON checkpoint on stderr, it writes one line `continue` to stdin or stops the worker in a disposable trial. This option is for testing publication order. It does not enable external execution.

Two decision contracts are permanent regression tests in `crates/twin-compare/tests/decision_contract.rs`. A disputed receipt alone cannot establish either completion or failure. A separately supported failure still blocks its affected scope. The technical record shared with a standalone study must be preserved. A saved proposal's own approval interval may impose additional findings. The approval boundary controls test independent issuance before, at and after the start.

Run the full suite through xtask to exercise real CLI transfers and the additional paired tests under `crates/twin-cli/tests/paired/tools.rs`. The controlled-clock schedule measures local work on a virtual timeline. Named Windows rules, the current operating system zone, and a replay after a machine-wide zone change represent different evidence. Treat a field that was never recorded as uncovered even when an older approval is otherwise valid.

## Retained R3 verification boundaries

New physical saves carry a typed phase. The reader accepts an earlier four-file save when recomputation and focus verification agree, and warns when it must choose a display tab for an older review. A separate interpretation is available only after the file and grant checks succeed and computation or guidance differs. The new local association and recorded origin are separate from recipient authority.

Within a change plan, socket declarations form a set keyed by unique socket ID. Reordering those declarations leaves the technical record unchanged. A changed destination, binding or other actual property is still material. Duplicate IDs are refused, and every independently saved review retains its own original input digest. Ordered traces keep their supplied sequence.

The current service-history guidance uses the latest event only. Earlier findings remain in the history. An installation receipt with a disputed ID cannot prove successful completion. Raw observation, forecast agreement, acceptance and continuation are separate. Recipient query releases end at the earliest applicable expiry. Limited totals require an explicit release and complete scoped evidence.

The optional installed-reader-smoke test verifies two synthetic operator handovers from a freshly extracted local CLI. It uses an ephemeral test key, the independent executable digest and exact case and recipient result digests. This test confers no production trust, external delivery claim or right to publish. The normal release contains no signing command. To run the opt-in check with a separately retained CLI digest, set TWIN_W63_EXE, TWIN_W63_SHA256 and TWIN_W63_REVIEW to the absolute extracted CLI path, lowercase retained hash and a fresh full-plan save produced by that CLI. Then run the following at the source root.

```powershell
cargo test --offline --locked -p twin-runtime --lib --features installed-reader-smoke -- installed_reader::tests::extracted_candidate_reopens_known_review --exact --nocapture
```

## Earlier decision rules

- **Approval time.** Positive votes must cover the full closed review interval. A valid rejection that intersects it is decisive. A newly disclosed incompatible observation inside a dependency’s validity window can invalidate a vote even if a later reading is already current. This is the explicit conservative review rule. It preserves the current field value separately. `eligible_until` is the common exclusive upper bound. `issue_before` records each step’s exclusive deadline after approval, evidence, intent and policy limits. An action outside one step’s permitted interval affects only that step and its dependents.
- **Historical and current evidence.** In a required cohort, `cohort_epoch_utc` specifies UTC seconds at tick zero. Omission means zero. A required capture cannot postdate the proposal seal. Current use ends at the first effective change of the qualifying rule or the question’s expiry. A historical capture remains inspectable. Service history uses a single time scale and requires a zero epoch.
- **Service history.** Later observations of the same reviewed change retain the original event and append the prior facts with their original receipt times. Changes to earlier measurements are rejected. A named later delivery may complete an outstanding proof or suspend reuse. A later generation cannot borrow a completed result. Failed workflow checks are retained by identifier alongside the installation, service, receipt and acceptance fields.
- **Workflow receipts.** An opted-in step seals `require_check_receipts`. Its `check_receipts` entries need an independent identifier, exact workflow scope and controller generation, phase, checkpoint, operation if applicable, named observer, measurement key, result, event time and delivery time. The precheck must be delivered before work begins. Later success cannot clear a failure already established for the original operation. In the waves study, `--bindings` exposes normalized measurement references and existing checkpoint keys. It does not issue approvals. A complete operation history through a prior tick can bound an otherwise undated issue only when it covers the known operation set. An unresolved lower bound leaves chronology open.
- **Queries.** Pages retain the decision, population and authorized gap categories even when they contain no rows. Unresolved predicate causes are separated from missing presentation fields. A predicate leaf index is zero-based in the normalized expression. A verified missing controller scope cannot produce a verified empty census.
- **Physical and shared resources.** Reservation demand is checked across each replacement interval. An unverified binding does not supply a definite power charge. A verified shortfall survives missing coverage elsewhere. A successful service test must fit the dated socket observation and complete cable trace. Address counts are exact unions within a realm and address family. Dated `free_evidence` covers only its supplied range and interval. A conflicting active occupancy takes precedence. Two endpoint observations can produce an advisory overlap without asserting a proven identity collision. Top-level record IDs must be unique within a table, including across realms. Qualify local IDs before import.
- **Timing.** The bounded search alternates between scenario families, trying complete histories before drawing an interval conclusion. Search stops at a decisive witness or a budget of 32,768 schedule nodes and 262,144 timed passages. A missing complete passage opportunity stays open. The discrete decision model admits a signal whose `available_at` is the choice tick, meaning it was already available when the choice was made. Where that ordering is uncertain, the signal cannot be assumed available. Only a strategy-mode evaluation qualifies as a mandatory common strategy.
- **Source authority.** The current journal head governs each inventory stream. A non-covering successor leaves a gap. Withdrawal cannot revive an earlier match. Multiple current notices ending support preserve the negative result. An affirmative lifecycle result still requires an unambiguous current notice.

## Meaning and limits

- **Comparison.** P39 retains before/after populations and compares two dated snapshots under two reader semantics. Gaps, invisible records and incomplete controller pages have explicit status. A minimum population cannot be proven by replacing a missing checked subject. Scoped unknowns share their assignment across comparable versions.
- **Review.** S3 evaluates the S2 Orders controls and the supplied additional components. A vote refers to the reviewed scope, render, target, inheritance, dependencies, effective controls, evaluation and generation. Configuration fidelity, accepted operation, measured delivery and recovery are separate. Reviewer roles and entitlements are synthetic. Custom fields use a fixed typed profile.
- **Typed records.** An incarnation matches when any observation in its group matches. Proof rows keep their individual truth values. For a field such as `inventory.operational_state.v1`, an absent vector has no reading, multiple conflicting values in one row are disputed, and explicit unknown or unsupported values retain their distinct reasons. Scoped keys include the realm. A projected result includes only the admitted fields. The query form checks the allowed field types, joins, grouping, order, page and access scope.
- **Approval and service history.** One proposal is an atomic review. Its eligibility combines the effective technical interpretation and prerequisites with distinct, still-current voters. Acceptance windows end at the earliest of quorum, evidence and intent expiry. Unrelated work that must survive a successor belongs to a separate scoped service in `continuity`. One synthetic history accepts up to eight declared services, 64 dependency roots and 16 complete chronological cuts, subject to the document limit. Shared dependencies use explicit external roots. Overlapping direct ownership of resources or selectors is refused. A stable service retains the precise earlier observed result only while its required roots, authority, generation and evidence age qualify. Later observations of a successor cannot rewrite the original result.
- **Named transactions.** The optional `transaction` on a wave subject pins an operation and separate before, candidate and recovery expectations. A supplied observation includes the transaction and a `path_reference`. These references are synthetic identities. Agreement requires matching identity, operation, observer, applicable peers, time, path and a conclusive service measurement. An earlier configuration and an open incident can coexist. Only the joint interval of supporting observations can support the sustained claim. This has no effect on any external incident.
- **Resources.** The physical exercise covers 144 sockets and separate observation children, including phones and their downstream endpoints. Ordered sightings on distinct sockets appear in `observed_changes`. The stronger `observed_moves` requires single-attachment evidence for the endpoint and, for a downstream identity, its parent. Neither field proves who moved anything or the exact move time. A scoped replacement checks resource and capability changes. The combined replacement exercise adds lifecycle evaluation of the same candidate incarnation. Address calculations use scoped IPv4 and IPv6 documentation prefixes and exact union bounds. Query prefix filtering is IPv4.
- **Transition.** The timed model uses one to six symbolic gates, integer horizons 1–12, adjacent delays 1–24 ticks, up to eight prior packet alternatives and explicit atomic evidence. It seeks a conclusive witness or full exhaustion within the stated bounds. Unsupported timing holds the wider claim unless a decisive failure exists. A model witness cannot establish actual traffic.
- **Receipt history.** Control events and sample windows carry their own evidence clocks. Arrival later than the chosen cut cannot change that cut. Recovery requires the applicable past actions to be settled or independently fenced, state and workload measurements to cover the stabilization period, and a current owner record. A retained failure still belongs to its earlier interval.
- **Guidance.** Replay uses the selected map element, direction and precise result revision. The local guide distinguishes missing evidence from contradictions and asks for a permitted source. Ticket fields are inert and cannot dispatch work. A global decision never follows from a filtered list.
- **Handovers.** The source stores its own case association. The recipient uses an opaque reference that depends on the audience binding and a fresh local nonce. The nonce is not an access credential. Report contents are reproducible under fixed visible inputs. Transport receipts can differ. Synthetic grant times can be supplied explicitly. Neither their clock nor the caller’s identity is authenticated by this local profile. A reporter may request an exact second copy only with explicit re-export permission. No real transfer authority is issued.
- **Physical visibility.** The authorized socket and observation records have audience-local keys. Each allowed cell family must be named. The default omits labels and addresses. An endpoint reference is a local alias, not a private incarnation or raw address. Unobserved, verified-empty, transit and multiple attached identities remain distinct. The recipient ledger provides a separate inventory and membership projection under an explicit selector without using or modifying S1's signed grants.
- **Input.** Question and measurement JSON are capped at one MiB per document. S3 reports are bounded to 24 MiB. Workbook input is a narrow two-sheet, inert-text profile with a 4 MiB file and normalized-data limit, 8 MiB per sheet XML, 64 columns and 4,096 data rows per sheet. Foreign formulas and unrecognized containers are rejected. The reader checks the exact seven-part workbook with inline text, fixed worksheet layout and DOS-format ZIP records using version 2.0, DEFLATE, no external attributes or discretionary metadata, and midnight on 1980-01-01. A library's default ZIP attributes or an editor's extra parts can make a resaved workbook incompatible. Keep the original. A supported text edit compares as a proposed difference. It cannot change the authoritative case. The export is usable as a report even when a later editor produces an unsupported re-save.

The application tests local replay, explicit case boundaries and synthetic receipt handling. It cannot observe a device, authenticate a real deployment, ensure recovery across a destroyed drive, guarantee performance at enterprise scale or transfer real authorization. The separate S3 verification record states which checks ran on the packaged artifacts. The prior-stage reference notes below remain specific to those stages.

---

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
