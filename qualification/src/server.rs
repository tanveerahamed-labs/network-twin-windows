//! Framed local service. The trusted controller owns the manifests and release
//! clocks. No paths are supplied in any message. All request data is fictional.
use crate::{
    compiler,
    journal::{Header, Journal, Slot, Status},
    reads::Reader,
};
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufRead, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::Instant;

const LOG: &str = "data/ledger.bin";
const OLD: &str = "inputs/prev.bin";
const DAYS: &str = "inputs/history.bin";
const NEW: &str = "data/new.bin";
const N: u32 = 500_000;
const EARLY: u32 = 375_000;
const STATUS: usize = 84;

fn read<const M: usize>(i: &mut impl Read) -> Result<[u8; M]> {
    let mut bytes = [0; M];
    i.read_exact(&mut bytes)?;
    Ok(bytes)
}
fn n32(i: &mut impl Read) -> Result<u32> {
    Ok(u32::from_le_bytes(read(i)?))
}
fn n64(i: &mut impl Read) -> Result<u64> {
    Ok(u64::from_le_bytes(read(i)?))
}
fn fixed<const M: usize>(path: &str) -> Result<[u8; M]> {
    let mut f = File::open(path)?;
    ensure!(f.metadata()?.len() == M as u64, "record size");
    read(&mut f)
}
// The controller may provision one protected, immutable day-30 checkpoint
// for identical worlds. Only the two fixed book names are selectable. All
// readers and recovering writers still verify every byte against the header.
fn checkpoint_file(name: &str) -> Result<std::path::PathBuf> {
    let component = match name {
        OLD => "prev.bin",
        DAYS => "history.bin",
        _ => bail!("unknown checkpoint object"),
    };
    if !Path::new("inputs/books.id").try_exists()? {
        return Ok(name.into());
    }
    let token = fixed::<32>("inputs/books.id")?;
    let key = std::str::from_utf8(&token)?;
    let dir = book_scope(key)?;
    let file = dir.join(component);
    for p in [dir.as_path(), file.as_path()] {
        let meta = std::fs::symlink_metadata(p)?;
        ensure!(!meta.is_symlink(), "redirected book");
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(meta.file_attributes() & 0x400 == 0, "redirected book");
        }
    }
    Ok(file)
}
fn book_scope(key: &str) -> Result<std::path::PathBuf> {
    ensure!(
        key.len() == 32
            && key
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "invalid book scope"
    );
    Ok(Path::new(r"C:\NetworkTwin\Private\S5\Q\sandbox").join(format!("books-{key}")))
}
fn config() -> Result<Header> {
    let stored = fixed::<128>("inputs/run.bin")?;
    let mut raw = &stored[8..];
    let h = Header {
        seed: n32(&mut raw)?,
        run: n32(&mut raw)?,
        cap: n32(&mut raw)?,
        history: stored[32..64].try_into()?,
        previous: stored[64..96].try_into()?,
    };
    ensure!(stored[..] == h.bytes()? && h.run > 0, "wrong identity");
    Ok(h)
}
// Sent by the trusted controller only when the first applicable IDs are
// released or when a cut actually occurs. No profile byte at initial open.
fn release(h: &Header) -> Result<u8> {
    let permit = fixed::<33>("inputs/release.bin").context("no release authority")?;
    control_header(h, &permit)?;
    ensure!(matches!(permit[32], 1 | 3 | 4), "unsupported release");
    Ok(permit[32])
}
fn costs(j: &Journal, o: &mut impl Write) -> Result<()> {
    for value in j.exclusive_times_ns() {
        o.write_all(&value.to_le_bytes())?;
    }
    o.flush()?;
    Ok(())
}
fn state(s: &Status) -> [u8; STATUS] {
    let mut a = [0; STATUS];
    a[..8].copy_from_slice(&s.position.to_le_bytes());
    a[8..12].copy_from_slice(&s.seq.to_le_bytes());
    a[12..16].copy_from_slice(&s.epoch.to_le_bytes());
    a[16..20].copy_from_slice(&s.count.to_le_bytes());
    a[20..52].copy_from_slice(&s.hash);
    a[52..].copy_from_slice(&s.root.unwrap_or_default());
    a
}
fn hash_file(name: impl AsRef<Path>, len: u64, expected: [u8; 32]) -> Result<()> {
    let mut f = File::open(name)?;
    hash_open_file(&mut f, len, expected)
}
fn hash_open_file(f: &mut File, len: u64, expected: [u8; 32]) -> Result<()> {
    f.rewind()?;
    ensure!(f.metadata()?.len() == len, "checkpoint length");
    let mut h = Sha256::new();
    let mut buf = vec![0; 2 << 20];
    let mut got = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        got += n as u64;
    }
    ensure!(
        got == len && <[u8; 32]>::from(h.finalize()) == expected,
        "checkpoint mismatch"
    );
    Ok(())
}
fn control_header(h: &Header, proof: &[u8]) -> Result<()> {
    ensure!(
        proof.len() >= 32 && proof[..32] == Sha256::digest(h.bytes()?)[..],
        "unrecognized history"
    );
    Ok(())
}
fn validate_stage(h: &Header) -> Result<()> {
    let mut f = File::open("data/stage.bin")?;
    let mut d = Sha256::new();
    for id in EARLY + 8..EARLY + 16 {
        let mut bytes = vec![0; compiler::length(id)?];
        f.read_exact(&mut bytes)?;
        compiler::compile(&bytes, id, h.seed)?;
        d.update(&bytes);
    }
    ensure!(
        read::<32>(&mut f)? == <[u8; 32]>::from(d.finalize()) && f.read(&mut [0])? == 0,
        "incomplete staging"
    );
    Ok(())
}
fn write_stage(i: &mut impl Read, h: &Header, j: &Journal) -> Result<[u8; 32]> {
    let mut f = File::create_new("data/stage.bin")?;
    let mut d = Sha256::new();
    for id in EARLY + 8..EARLY + 16 {
        ensure!(!j.has(id), "staged ID already accepted");
        let mut bytes = vec![0; compiler::length(id)?];
        i.read_exact(&mut bytes)?;
        compiler::compile(&bytes, id, h.seed)?;
        d.update(&bytes);
        f.write_all(&bytes)?;
    }
    let seal = d.finalize();
    f.write_all(&seal)?;
    f.sync_all()?;
    drop(f);
    validate_stage(h)?;
    Ok(seal.into())
}
fn validate_cut(h: &Header, j: &Journal, mode: u8) -> Result<()> {
    ensure!(mode >= 3, "this profile has no restart");
    let permit = fixed::<116>("inputs/recover.bin").context("authority unavailable")?;
    control_header(h, &permit)?;
    let s = j.status();
    let active = mode == 4;
    ensure!(
        s.epoch == 1
            && s.count == EARLY + if active { 8 } else { 0 }
            && s.root.is_none()
            && permit[32..] == state(&s),
        "standby not current"
    );
    hash_file(checkpoint_file(DAYS)?, 960000000, h.history)?;
    hash_file(checkpoint_file(OLD)?, 839200000, h.previous)?;
    if active {
        validate_stage(h)?;
        let receipts = fixed::<640>("inputs/missing.bin")?;
        let mut records = &receipts[..];
        for expected in EARLY..EARLY + 8 {
            let m = j.receipt(expected).context("missing lost reply")?;
            ensure!(
                m.epoch == 1
                    && n32(&mut records)? == expected
                    && n32(&mut records)? == m.seq
                    && n64(&mut records)? == m.position
                    && read::<32>(&mut records)? == m.raw
                    && read::<32>(&mut records)? == m.compiled
                    && (h.cap != 8
                        || j.receipt(EARLY)
                            .is_some_and(|base| base.seq == m.seq && base.position == m.position)),
                "receipt proof mismatch"
            );
        }
    } else {
        ensure!(
            !Path::new("data/stage.bin").try_exists()?,
            "unexpected stage"
        );
    }
    Ok(())
}
fn process_group(i: &mut impl Read, h: &Header, j: &mut Journal, mode: &mut u8) -> Result<u64> {
    let s = j.status();
    let count = n32(i)?;
    ensure!((1..=h.cap).contains(&count), "batch limit");
    let mut slots = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let id = n32(i)?;
        ensure!(!j.has(id), "receipt already exists");
        if id >= EARLY && *mode == 0 {
            *mode = release(h)?;
        }
        if *mode >= 3 && s.epoch == 1 {
            ensure!(
                id < EARLY || (*mode == 4 && s.count >= EARLY && id < EARLY + 8),
                "release before fence"
            );
        }
        let len = n32(i)? as usize;
        ensure!(len == compiler::length(id)?, "wrong source length");
        let expected = read::<32>(i)?;
        let mut raw = vec![0; len];
        i.read_exact(&mut raw)?;
        let actual: [u8; 32] = Sha256::digest(&raw).into();
        ensure!(expected == actual, "source binding");
        let words = compiler::compile(&raw, id, h.seed)?;
        slots.push(Slot {
            id,
            raw: actual,
            words,
        })
    }
    let t = Instant::now();
    j.append(&slots)?;
    Ok(t.elapsed().as_nanos() as u64)
}
fn writer(resume: bool, h: Header, i: &mut impl BufRead, o: &mut impl Write) -> Result<()> {
    let mut j = if resume {
        Journal::resume(Path::new(LOG), h.clone())?
    } else {
        Journal::create(Path::new(LOG), h.clone())?
    };
    let mut mode = if resume { release(&h)? } else { 0 };
    let mut fenced = !resume;
    if resume {
        validate_cut(&h, &j, mode)?;
    }
    o.write_all(&state(&j.status()))?;
    o.flush()?;
    loop {
        let code = read::<1>(i)?[0];
        if code == b'L' {
            costs(&j, o)?;
            continue;
        }
        if code == b'X' {
            return Ok(());
        }
        let old = j.status();
        ensure!(
            read::<STATUS>(i)? == state(&old),
            "missing or stale predecessor coverage"
        );
        ensure!(fenced || code == b'F', "fence required");
        let t = Instant::now();
        let elapsed = match code {
            b'A' => process_group(i, &h, &mut j, &mut mode)?,
            b'S' => {
                ensure!(
                    mode == 4 && old.count == EARLY + 8 && old.epoch == 1 && release(&h)? == mode,
                    "wrong active cut"
                );
                o.write_all(&write_stage(i, &h, &j)?)?;
                o.flush()?;
                // The cut happens while the old writer is still alive. No release
                // or further admission is possible through the abandoned handle.
                ensure!(read::<1>(i)? == *b"X", "staged cut is quiescent");
                return Ok(());
            }
            b'F' => {
                ensure!(resume && !fenced, "duplicate or unsolicited fence");
                j.fence(mode == 4)?;
                fenced = true;
                t.elapsed().as_nanos() as u64
            }
            b'V' => {
                ensure!(
                    old.count == N && old.root.is_none(),
                    "incomplete object set"
                );
                ensure!(
                    release(&h)? == mode && old.epoch == if mode >= 3 { 2 } else { 1 },
                    "unbound publication"
                );
                let root = j.materialize(Path::new(NEW))?;
                o.write_all(&root)?;
                o.flush()?;
                continue;
            }
            b'P' => {
                j.publish(read(i)?)?;
                t.elapsed().as_nanos() as u64
            }
            _ => bail!("invalid writer command"),
        };
        o.write_all(&state(&j.status()))?;
        o.write_all(&elapsed.to_le_bytes())?;
        o.flush()?;
    }
}
fn standby(h: Header, i: &mut impl BufRead, o: &mut impl Write) -> Result<()> {
    let mut j = Journal::create(Path::new(LOG), h.clone())?;
    o.write_all(&state(&j.status()))?;
    o.flush()?;
    loop {
        match read::<1>(i)?[0] {
            b'X' => return Ok(()),
            b'L' => costs(&j, o)?,
            b'C' => {
                o.write_all(&state(&j.status()))?;
                o.flush()?;
            }
            b'R' => {
                let end = n64(i)?;
                let length = n32(i)? as usize;
                ensure!((96..=641000).contains(&length), "invalid coverage frame");
                let mut bytes = vec![0; length];
                i.read_exact(&mut bytes)?;
                let kind = u32::from_le_bytes(bytes[8..12].try_into()?);
                let s = j.status();
                if kind == 2 {
                    let mode = release(&h)?;
                    ensure!(
                        mode >= 3 && s.count == EARLY + if mode == 4 { 8 } else { 0 },
                        "unauthorized recovery"
                    );
                }
                if kind == 3 {
                    let mode = release(&h)?;
                    ensure!(
                        s.epoch == if mode >= 3 { 2 } else { 1 },
                        "publication epoch"
                    );
                }
                let t = Instant::now();
                j.replicate(&bytes, end)?;
                let us = t.elapsed().as_nanos() as u64;
                o.write_all(&state(&j.status()))?;
                o.write_all(&us.to_le_bytes())?;
                o.flush()?;
            }
            _ => bail!("invalid observation request"),
        }
    }
}
type Publication = [u8; 148];
fn exposed(h: &Header) -> Result<([u8; 32], Publication)> {
    let permit = fixed::<148>("inputs/covered.bin").context("no visible publication")?;
    control_header(h, &permit)?;
    let mode = release(h)?;
    let mut s = &permit[32..];
    let size = n64(&mut s)?;
    let sequence = n32(&mut s)?;
    let epoch = n32(&mut s)?;
    ensure!(
        n32(&mut s)? == N && epoch == if mode >= 3 { 2 } else { 1 },
        "publication scope"
    );
    let hash = read::<32>(&mut s)?;
    let root = read::<32>(&mut s)?;
    let covered_file = read::<32>(&mut s)?;
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Readers share this handle's content while excluding mutation
        // and replacement for the entire publication check.
        options.share_mode(1);
    }
    let mut f = options.open(LOG)?;
    // The release authority independently binds the complete copy after both
    // confirmations. Validate the immutable prefix as well as the final marker.
    hash_open_file(&mut f, size, covered_file)?;
    ensure!(f.metadata()?.len() == size && size >= 288, "not current");
    f.seek(SeekFrom::End(-160))?;
    let rec = read::<160>(&mut f)?;
    ensure!(
        &rec[..8] == b"NTFRM001"
            && rec[8..12] == 3u32.to_le_bytes()
            && rec[12..16] == epoch.to_le_bytes()
            && rec[16..20] == sequence.to_le_bytes()
            && rec[20..24] == 0u32.to_le_bytes()
            && rec[24..32] == 64u64.to_le_bytes()
            && rec[64..96] == h.previous
            && rec[96..128] == root
            && rec[128..] == hash
            && Sha256::digest(&rec[..128])[..] == hash,
        "stale publication"
    );
    f.rewind()?;
    ensure!(
        read::<128>(&mut f)?[..] == h.bytes()?,
        "wrong publication history"
    );
    Ok((root, permit))
}
fn visible(expected: &Publication, observed: &Publication) -> Result<()> {
    ensure!(expected == observed, "visibility changed");
    Ok(())
}
fn pinned_open<T>(
    marker: &Option<Publication>,
    open: impl FnOnce() -> Result<T>,
    read_marker: impl FnOnce() -> Result<Publication>,
) -> Result<T> {
    let reader = open()?;
    if let Some(initial) = marker {
        visible(initial, &read_marker()?)?;
    }
    Ok(reader)
}
fn reader(day: u32, h: Header, i: &mut impl BufRead, o: &mut impl Write) -> Result<()> {
    let old = day == 30;
    let (root, marker) = if old {
        (h.previous, None)
    } else {
        let (next, pinned) = exposed(&h)?;
        (next, Some(pinned))
    };
    let selected = if old {
        checkpoint_file(OLD)?
    } else {
        std::path::PathBuf::from(NEW)
    };
    let archive = checkpoint_file(DAYS)?;
    let mut reader = pinned_open(
        &marker,
        || Reader::open(&selected, &archive, day, h.seed, root, h.history),
        || fixed::<148>("inputs/covered.bin"),
    )?;
    o.write_all(&root)?;
    o.flush()?;
    while !i.fill_buf()?.is_empty() {
        let serial = n32(i)?;
        let requested = n32(i)?;
        let kind = n32(i)?;
        let id = n32(i)?;
        let b = n32(i)?;
        let tail = n32(i)?;
        ensure!(requested == day, "wrong root");
        if let Some(stamp) = &marker {
            visible(stamp, &fixed::<148>("inputs/covered.bin")?)?;
        }
        let bytes = if kind == 4 {
            reader.bulk(id, serial, tail, b)?
        } else {
            reader.answer(kind, id, b, tail)?
        };
        ensure!(bytes.len() <= 524348, "reply budget");
        if let Some(stamp) = &marker {
            visible(stamp, &fixed::<148>("inputs/covered.bin")?)?;
        }
        o.write_all(&(bytes.len() as u32).to_le_bytes())?;
        o.write_all(&bytes)?;
        o.flush()?;
    }
    Ok(())
}
pub fn run(role: &str, i: &mut impl BufRead, o: &mut impl Write) -> Result<()> {
    let h = config()?;
    match role {
        "primary" => writer(false, h, i, o),
        "resume" => writer(true, h, i, o),
        "observer" => standby(h, i, o),
        "read30" => reader(30, h, i, o),
        "read31" => reader(31, h, i, o),
        _ => bail!("unknown local role"),
    }
}

#[cfg(test)]
mod publication_controls {
    use super::*;
    #[test]
    fn only_a_fixed_opaque_book_id_is_allowed() {
        assert!(book_scope("12345678901234567890123456789abc").is_ok());
        for key in [
            "",
            "abcdef",
            "12345678901234567890123456789../",
            "12345678901234567890123456789Abc",
        ] {
            assert!(book_scope(key).is_err());
        }
        assert!(checkpoint_file("unknown").is_err());
    }
    use std::cell::Cell;
    #[test]
    fn validated_publication_is_pinned_before_open_and_through_delivery() -> Result<()> {
        let expected = [37u8; 148];
        let observed = Cell::new(expected);
        assert_eq!(
            pinned_open(&Some(expected), || Ok(31), || Ok(observed.get()))?,
            31
        );
        assert_eq!(
            pinned_open(
                &None,
                || Ok(30),
                || bail!("old root incorrectly asked for successor")
            )?,
            30
        );
        for byte in 0..148 {
            observed.set(expected);
            let mut altered = expected;
            altered[byte] ^= 1;
            let result = pinned_open(
                &Some(expected),
                || {
                    observed.set(altered);
                    Ok(31)
                },
                || Ok(observed.get()),
            );
            assert_eq!(result.unwrap_err().to_string(), "visibility changed");
            assert!(visible(&expected, &observed.get()).is_err());
        }
        Ok(())
    }
    #[test]
    fn missing_publication_after_loading_never_grants_readiness() {
        assert!(pinned_open(&Some([19; 148]), || Ok(31), || bail!("withdrawn")).is_err());
    }
}
