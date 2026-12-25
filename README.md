# Network Twin Windows qualification

This public repository contains the Windows verification workflows and separate development snapshots of Network Twin. The examples are synthetic. No supported release is available.

| Branch | Purpose |
| --- | --- |
| [main](https://github.com/tanveerahamed-labs/network-twin-windows/tree/main) | CI definitions, build and test controls, and reference hashes |
| [repair/S4](https://github.com/tanveerahamed-labs/network-twin-windows/tree/repair/S4) | Latest stage of the frozen reproducibility series |
| [accessibility/S4](https://github.com/tanveerahamed-labs/network-twin-windows/tree/accessibility/S4) | Latest desktop candidate, including earlier workspaces |
| repair/S1 through repair/S3 | Earlier frozen stage sources |
| accessibility/S1 through accessibility/S3 | Earlier desktop candidates |

The [reproducible Windows baseline](https://github.com/tanveerahamed-labs/network-twin-windows/tree/windows-reproducible-s1-s4-v1) records all four source commits and package hashes in the annotated tag.

## Public CI

The repository owner starts checks manually on the original main branch. Workflows reject forks, other users, other events and reruns. All jobs use standard Windows runners, read-only repository contents and a pinned checkout. Pull requests and pushes do not start jobs. Test only public synthetic data. All workflow logs are public.

Start with **Windows readiness** to check runner capabilities, dispatch restrictions and source references. Use **Interactive Windows candidate** for keyboard input, focus, accessibility observations, study views and regression tests. **Windows file exercise** checks the S1–S3 file workflows. The S4 interactive job also checks its files. **Windows row identity exercise** compares the ordinary desktop with a deliberately stale table in a disposable copy and checks the ordinary desktop again.

**Native Windows edit control** runs an isolated mixed-direction text experiment. That experiment is separate from the application. Native speech output, platform scaling, disconnected and remote sessions, and production workload acceptance require additional evidence.

## Run a stage

Use **Native Windows qualification** on `main` with one stage per dispatch. Choose `full-desktop` for a fresh build. Two standard `windows-2025` jobs independently build the entire desktop package. The native job checks the focused Windows tests, CLI behavior and strict lint. The package job checks every integrated test name, the ordinary and capture builds, and the repeat package identity. S4 also checks fresh recipient handoffs for both forms of the 25 MiB sample and four paired desktop actions.

A third read-only job compares SHA-256 hashes of the exact files exercised by the two jobs. It requires agreement with the worker-only reference, the separate reader reference and an independently built desktop reference for that stage. The comparison fails on a missing receipt, stale commit, unexpected time, failed step, repeated runner identity or a mismatch in any verified file or archive. The comparison also checks the compiler, input inventory, lockfile and reader hashes. It never strips fields from a worker or accepts a partial digest. Changing an expected value requires new evidence and review.

## Check the complete desktop package

The Windows packaging command selects both `twin-cli` and `twin-desktop` in one Cargo invocation. Both jobs now use that same selection and the application's ordinary `xtask build` output. The native tests operate on the actual staged CLI. Building the CLI on its own may produce a different executable because Cargo resolves shared dependency features across the selected packages. See the [CLI experiment](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51608079710) and [Cargo's feature unification rules](https://doc.rust-lang.org/cargo/reference/features.html#feature-unification).

For each native job and package job, `ci/distribution-pins.json` specifies the expected full hashes from the [independent reference run](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51619960076). It records both front ends, the ordinary and capture packages, inventory, sizes and the verification ZIP. A fresh reference is never written by a qualification job.

The historical file `ci/desktop-pins.json` preserves the previous ordinary and instrumented capture identities, original CLI and desktop hashes, file counts and a digest of the ordered named contents for each stage. It is based on the earlier [S1](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51555348735), [S2](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51557142661), [S3](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51560386157) and [S4](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51566514131) packages.

The original GNU import-library names included unstable build paths in the trailing COFF metadata. A [test that removed symbols](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51613340791) changed loaded data. Another [test with filenames alone](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51615882515) changed the desktop import table. Both approaches were rejected.

The [selected method](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51618073820) keeps symbols and uses a separate name per Cargo unit. In the disposable Windows build environment, the pinned Rust compiler builds `ci/import_paths.rs` and Cargo uses it through `RUSTC_WRAPPER`. It delegates to the compiler with an explicit [GNU import tool setting](https://doc.rust-lang.org/rustc/codegen-options/index.html#dlltool). The same GNU tool creates each import library inside the compiler's own scratch folder using stable arguments. The adapter places that library at the path requested by Rust. No executable is edited after linking. The helper has an explicit checkout line ending, and the application checkout continues to use the pinned source bytes.

**Measure Windows desktop distribution** is a separate, manual workflow. On a fresh VM per stage it builds standard and corrected packages in distinct clean trees at the same path. It requires the CLI, desktop and instrumented desktop to preserve every loaded section, header ranges other than the calculated checksum, entry point, subsystem, protection flags and COFF symbol count. The checksum is validated separately. All machine-to-machine acceptance uses the full hashes. The previous front-end hashes were unstable. The earlier packages remain identifiable by their original hashes. The historical manifest and both historical package identifiers must reconcile with every other current file.

Both jobs check all 205 indexed examples and approval files, the CLI, desktop program, worker and Windows package readers. They compare the regular package and its repeat build. The instrumented capture build stays separate and only its desktop executable may differ. Extra files, directories, links and unexpected file streams fail the checks.

Each job also creates a temporary verification ZIP from the ordinary package. It uses sorted names, fixed ZIP headers and uncompressed original bytes. The jobs extract to fresh directories, compare each restored file to the staged file and compare the answers from three synthetic CLI exercises. The reference workflow uses a separate archive writer. The final job requires identical full ZIP hashes and sizes, package identities and manifests across the two runners. This verification ZIP is separate from the application's package identity. It is never uploaded or published.

## Build a reproducible worker

The GNU linker records wall-clock time by default. Each build receives `SOURCE_DATE_EPOCH` from the repair's Git committer time before compilation. No system clock is changed. The build uses a fresh stage-specific directory on each disposable VM. This keeps run IDs out of the locations recorded by Rust. The job verifies that the finished executable has the expected timestamp and a valid PE checksum. The SHA-256 pin covers every byte including those fields.

The standalone **Independent Windows worker measurement** workflow runs on a separate machine. It creates a new checkout, compiler directory, Cargo home and build directory for each repair. It measures the workers and readers without depending on the test jobs. It verifies every rebuilt worker and reader against the saved references. It has no permission to edit the pins. The checked-in `ci/worker-pins.json` identifies the worker-only run, source revisions, compiler digest and raw image hashes. The file `ci/reader-pins.json` binds each reader and its worker to the second run. If a future compiler or runner image yields a different result, preserve the mismatch and diagnose it before considering a new reference.

The [controlled experiment](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51547803824) shows the effect of changing only the timestamp on the same S4 commit. Its partition hashes are for diagnosis only. The [reference run](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51549512110) supplies the worker measurements. The [reader reference run](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51550823809) supplies the matching input sets, including both S4 readers.

## Scheduling and boundaries

Keep the organization’s zero-dollar overage block enabled. Use only the standard GitHub-hosted Windows runner. [GitHub Actions billing](https://docs.github.com/en/billing/concepts/product-billing/github-actions) explains which public jobs are free. The workflows are manual, use a single concurrency group, and never self-retry. The readiness job allows five minutes. The worker and reader measurement allows 45 minutes for all four stages. The separate desktop reference jobs run one at a time and allow up to 25, 33, 52 and 54 minutes for S1 through S4. The default build limit is 30 minutes per job. The historical S3 recovery option allows 45 minutes for the [earlier timeout](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51520149399). The `cold-repro` option allows 55 minutes per job. The `full-desktop` option allows 30, 45, 60 and 70 minutes for each S1, S2, S3 and S4 job respectively. The comparison has a separate four-minute ceiling. These are job scheduling limits. All choices enforce the same tests and identity checks. Keep every timed-out or failed attempt visible.

Use the pinned toolchain and locked dependencies. Never import private grade keys, customer data or credentials. No compiled package, Actions cache or binary artifact is uploaded. The Windows evidence covers the tested hosted environment. Interactive accessibility, offline desktop acceptance, field timing and release authorization remain separate.
