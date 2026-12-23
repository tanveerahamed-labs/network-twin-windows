//! Trusted, disposable interpreter host. The parser module gets no imports,
//! no host filesystem, no network, no environmental data and bounded memory.
#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use wasmi::{Config, Engine, Linker, Module, Store, StoreLimitsBuilder};

fn run() -> Result<()> {
    let mut input = io::stdin().lock();
    let mut len = [0u8; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    ensure!(
        (1..=8 * 1024 * 1024).contains(&len),
        "module size out of range"
    );
    let mut image = vec![0; len];
    input.read_exact(&mut image)?;
    let expected = std::env::args().nth(1).context("missing reader identity")?;
    ensure!(
        hex::encode(Sha256::digest(&image)) == expected,
        "reader identity mismatch"
    );
    let (ticket, frame) = twin_channel::receive(&mut input)?;
    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);
    let module = Module::new(&engine, &image[..])?;
    ensure!(module.imports().count() == 0, "unexpected guest capability");
    let limits = StoreLimitsBuilder::new()
        .memory_size(256 * 1024 * 1024)
        .instances(1)
        .memories(1)
        .tables(1)
        .build();
    let mut store = Store::new(&engine, limits);
    store.limiter(|s| s);
    store.set_fuel(6_000_000_000)?;
    let instance = Linker::new(&engine)
        .instantiate(&mut store, &module)?
        .start(&mut store)?;
    let mem = instance
        .get_memory(&store, "memory")
        .context("missing guest memory")?;
    let stage = instance.get_typed_func::<u32, u32>(&store, "stage")?;
    let parse = instance.get_typed_func::<(), u32>(&store, "parse_frame")?;
    let response = instance.get_typed_func::<(), u32>(&store, "response_ptr")?;
    let offset = stage.call(&mut store, frame.len() as u32)? as usize;
    ensure!(offset > 0, "guest refused input");
    mem.write(&mut store, offset, &frame)
        .map_err(|_| anyhow::anyhow!("invalid guest input range"))?;
    drop(frame);
    let n = parse.call(&mut store, ())? as usize;
    ensure!((1..=128 * 1024 * 1024).contains(&n), "guest refused result");
    let addr = response.call(&mut store, ())? as usize;
    let output = mem
        .data(&store)
        .get(addr..addr.checked_add(n).context("overflow")?)
        .context("invalid guest output range")?;
    twin_channel::respond(&mut io::stdout().lock(), ticket, output)?;
    Ok(())
}
fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Reader held: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
