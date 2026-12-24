# Network Twin Windows qualification

This private repository checks the exact commits on `repair/S1` through `repair/S4`. The `main` branch contains only verification files. These development builds use synthetic examples only.

## Run a stage

Use **Native Windows qualification** on `main` with one stage per dispatch. The two standard `windows-2025` jobs build independently. The native job checks the focused Windows tests, CLI behavior and strict lint. The package job checks every integrated test name, the ordinary and capture builds, and the repeat package identity. S4 also checks fresh recipient handoffs for both forms of the 25 MiB sample and four paired desktop actions.

A third read-only job compares the files actually used in both jobs against a standalone reference from an earlier workflow. A missing receipt, stale commit, unexpected time, failed step, repeated runner identity or changed full worker hash fails the comparison. The comparison also checks the compiler, input inventory, lockfile and reader hashes. It never strips fields from a worker or accepts a partial digest. Changing an expected value requires new evidence and review.

## Build a reproducible worker

The GNU linker records wall-clock time by default. Each build receives `SOURCE_DATE_EPOCH` from the repair's Git committer time before compilation. No system clock is changed. The build uses a fresh stage-specific directory on each disposable VM. This keeps run IDs out of the locations recorded by Rust. The job verifies that the finished executable has the expected timestamp and a valid PE checksum. The SHA-256 pin covers every byte including those fields.

The standalone **Independent Windows worker measurement** workflow runs on a separate machine. It creates a new checkout, compiler directory, Cargo home and build directory for each repair. It measures the workers and readers without depending on the test jobs. It verifies every rebuilt worker against the earlier worker-only run. It has no permission to edit the pins. The checked-in `ci/worker-pins.json` identifies the exact standalone run, source revisions, compiler digest and raw image digests. If a future compiler or runner image yields a different result, preserve the mismatch and diagnose it before considering a new reference.

The [controlled experiment](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51547803824) shows the effect of changing only the timestamp on the same S4 commit. Its partition hashes are for diagnosis only. The [reference run](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51549512110) supplies the independent build measurements.

## Scheduling and boundaries

Keep the organization’s zero-dollar overage block enabled. Check the remaining included allowance before each dispatch. The workflows are manual, use a single concurrency group, and never self-retry. The readiness job allows five minutes. The separate reference measurement allows 45 minutes for all four stages. The default build limit is 30 minutes per job. The historical S3 recovery option allows 45 minutes for the [earlier timeout](https://github.com/tanveerahamed-labs/network-twin-windows/actions/runs/51520149399). Use `cold-repro` to allow up to 55 minutes per clean build with an additional four-minute comparison ceiling. These are job scheduling limits. All choices enforce the same tests and identity checks. Keep every timed-out or failed attempt visible.

Use the pinned toolchain and locked dependencies. Never import private grade keys, customer data or credentials. No compiled package, Actions cache or binary artifact is uploaded. The Windows evidence covers the tested hosted environment. Interactive accessibility, offline desktop acceptance, field timing and release authorization remain separate.
