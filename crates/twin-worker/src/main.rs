//! Trusted, disposable interpreter host. The parser module gets no imports,
//! no host filesystem, no network, no environmental data and bounded memory.
#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use twin_core::framing;
use wasmi::{Config, Engine, Linker, Module, Store, StoreLimitsBuilder};

fn check_ranges(start: usize, len: usize, dest: usize, capacity: usize) -> Result<()> {
    let input_end = start.checked_add(len).context("input overflow")?;
    let dest_end = dest
        .checked_add(size_of::<framing::Bindings>())
        .context("binding overflow")?;
    ensure!(
        start > 0
            && dest > 0
            && input_end <= capacity
            && dest_end <= capacity
            && (dest_end <= start || input_end <= dest),
        "invalid or overlapping reader storage"
    );
    Ok(())
}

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
    // The private table is guest-owned fixed storage, disjoint from the
    // exact input. Finish all guest calls before comparing or hashing memory.
    let binding_address = if frame.starts_with(twin_core::PROTOCOL.as_bytes()) {
        let export = instance.get_typed_func::<(), u32>(&store, framing::BINDING_EXPORT)?;
        let address = export.call(&mut store, ())? as usize;
        check_ranges(offset, frame.len(), address, mem.data(&store).len())?;
        Some(address)
    } else {
        None
    };
    mem.write(&mut store, offset, &frame)
        .map_err(|_| anyhow::anyhow!("invalid guest input range"))?;
    if let Some(address) = binding_address {
        let end = offset.checked_add(frame.len()).context("input overflow")?;
        let staged = mem
            .data(&store)
            .get(offset..end)
            .context("unstaged frame")?;
        ensure!(staged == frame, "worker input copy differs");
        let digests = framing::bind_staged(staged);
        mem.write(&mut store, address, &digests)
            .map_err(|_| anyhow::anyhow!("invalid guest binding range"))?;
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn role_table_must_be_writable_and_disjoint_from_every_staged_byte() {
        let n = size_of::<framing::Bindings>();
        assert!(check_ranges(1, 500, 501, 501 + n).is_ok());
        assert!(check_ranges(n + 1, 500, 1, n + 501).is_ok());
        for args in [
            (0, 500, 501, 1024),
            (1, 500, 0, 1024),
            (1, 500, 500, 1024),
            (n, 1, 1, 1024),
            (1, 500, 501, 500 + n),
            (usize::MAX, 1, 2, usize::MAX),
            (1, 1, usize::MAX, usize::MAX),
        ] {
            assert!(check_ranges(args.0, args.1, args.2, args.3).is_err());
        }
    }
}
