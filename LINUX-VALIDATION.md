# S3 Linux diagnostic checks

G11 retains native Windows desktop and CLI acceptance. Linux execution here
uses synthetic inputs, a real paired worker and pinned Wasm. It establishes
neither AppContainer isolation nor Windows capture or release approval.
The review remains held for native and independent qualification.

Run at the S3 checkout root in a clean shell with the existing offline cache.
The four directories below are separate, pre-created and owned by this account.
Use real absolute directories, mode 0700, with no links or writable-by-others
ancestors. Do not reset a training ledger between reviews.

```sh
umask 077
export PATH=/workspace/T03/tooling/rust/bin:/usr/bin:/bin
export LD_LIBRARY_PATH=/workspace/T03/tooling/rust/lib
export CARGO_HOME=/workspace/T03/tooling/cargo CARGO_NET_OFFLINE=true
export CARGO_BUILD_JOBS=3 RUST_TEST_THREADS=1
export CARGO_TARGET_DIR=/workspace/T03/phase2/S3/c1/target
export TMPDIR=/workspace/T03/phase2/S3/c1/tmp
export TMP="$TMPDIR" TEMP="$TMPDIR"
export TWIN_ATTEMPTS=/workspace/T03/phase2/S3/c1/attempts
export TWIN_PROFILE=/workspace/T03/phase2/S3/c1/profile
cargo run --locked --offline -p xtask -- build
cargo run --locked --offline -p xtask -- test
```

Use the printed PAIR directory as a unit. A joint Cargo build can produce
a worker with different dependency features. Never substitute it for the
worker pinned by the staged consumer. The Linux desktop uses XDG Portal.
Its compilation and headless tests do not exercise an interactive portal.
Validity defaults to portable UTC. Explicit UTC uses the same instants. Named Windows rules require native Windows.
