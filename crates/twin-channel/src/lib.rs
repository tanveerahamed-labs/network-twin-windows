//! Single-attempt framing for anonymous pipes. These are consistency
//! checks between locally pinned binaries, not identity credentials.
#![forbid(unsafe_code)]
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
pub const IN_LIMIT: usize = 32 * 1024 * 1024 + 64;
pub const OUT_LIMIT: usize = 128 * 1024 * 1024;
const CHUNK: usize = 65536;
const MAGIC: &[u8; 8] = b"TWININ03";
const END: &[u8; 8] = b"TWINOK03";
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Ticket {
    serial: [u8; 16],
    root: [u8; 32],
}
impl Ticket {
    pub fn bind(input: &[u8]) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let mut serial = [0u8; 16];
        serial[..4].copy_from_slice(&std::process::id().to_be_bytes());
        let ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|t| t.subsec_nanos())
            .unwrap_or(0);
        serial[4..8].copy_from_slice(&ns.to_be_bytes());
        serial[8..].copy_from_slice(&COUNTER.fetch_add(1, Ordering::Relaxed).to_be_bytes());
        Self {
            serial,
            root: Sha256::digest(input).into(),
        }
    }
}
fn bytes<const N: usize>(r: &mut impl Read) -> Result<[u8; N]> {
    let mut x = [0u8; N];
    r.read_exact(&mut x)?;
    Ok(x)
}
fn write(w: &mut impl Write, kind: u8, limit: usize, t: Ticket, data: &[u8]) -> Result<()> {
    ensure!(!data.is_empty() && data.len() <= limit, "message size");
    for b in [
        MAGIC.as_slice(),
        &[kind],
        &t.serial,
        &t.root,
        &(limit as u32).to_be_bytes(),
        &(data.len() as u32).to_be_bytes(),
    ] {
        w.write_all(b)?
    }
    let mut total = 0u32;
    for (i, part) in data.chunks(CHUNK).enumerate() {
        w.write_all(&(i as u32).to_be_bytes())?;
        w.write_all(&(part.len() as u32).to_be_bytes())?;
        w.write_all(part)?;
        w.write_all(&Sha256::digest(part))?;
        total += 1;
    }
    #[cfg(all(feature = "fault-reply", not(test)))]
    if kind == 2 {
        w.flush()?;
        std::process::exit(83)
    }
    w.write_all(END)?;
    w.write_all(&total.to_be_bytes())?;
    w.write_all(&(data.len() as u32).to_be_bytes())?;
    w.write_all(&Sha256::digest(data))?;
    w.flush()?;
    Ok(())
}
fn read(
    r: &mut impl Read,
    kind: u8,
    limit: usize,
    expected: Option<Ticket>,
) -> Result<(Ticket, Vec<u8>)> {
    ensure!(
        &bytes::<8>(r)? == MAGIC && bytes::<1>(r)? == [kind],
        "unexpected operation"
    );
    let ticket = Ticket {
        serial: bytes(r)?,
        root: bytes(r)?,
    };
    ensure!(
        expected.is_none_or(|t| t == ticket),
        "wrong response attempt"
    );
    ensure!(
        u32::from_be_bytes(bytes(r)?) as usize == limit,
        "reader limit differs"
    );
    let length = u32::from_be_bytes(bytes(r)?) as usize;
    ensure!((1..=limit).contains(&length), "reader length");
    let mut data = vec![0; length];
    let mut total = 0u32;
    for chunk in data.chunks_mut(CHUNK) {
        ensure!(
            u32::from_be_bytes(bytes(r)?) == total
                && u32::from_be_bytes(bytes(r)?) as usize == chunk.len(),
            "out-of-sequence chunk"
        );
        r.read_exact(chunk)?;
        ensure!(
            bytes::<32>(r)?[..] == Sha256::digest(&*chunk)[..],
            "bad chunk digest"
        );
        total += 1;
    }
    ensure!(
        &bytes::<8>(r)? == END
            && u32::from_be_bytes(bytes(r)?) == total
            && u32::from_be_bytes(bytes(r)?) as usize == length,
        "missing reader completion"
    );
    let digest: [u8; 32] = Sha256::digest(&data).into();
    ensure!(
        bytes::<32>(r)? == digest && r.read(&mut [0])? == 0,
        "corrupt or trailing data"
    );
    if kind == 1 {
        ensure!(ticket.root == digest, "input selection changed");
    }
    Ok((ticket, data))
}
pub fn request(w: &mut impl Write, t: Ticket, data: &[u8]) -> Result<()> {
    write(w, 1, IN_LIMIT, t, data)
}
pub fn receive(r: &mut impl Read) -> Result<(Ticket, Vec<u8>)> {
    read(r, 1, IN_LIMIT, None)
}
pub fn respond(w: &mut impl Write, t: Ticket, data: &[u8]) -> Result<()> {
    write(w, 2, OUT_LIMIT, t, data)
}
pub fn response(r: &mut impl Read, t: Ticket) -> Result<Vec<u8>> {
    Ok(read(r, 2, OUT_LIMIT, Some(t))?.1)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_terminal_receipt_and_stale_attempt_are_not_results() {
        let t = Ticket::bind(b"selection");
        let mut stream = vec![];
        respond(&mut stream, t, b"positive rows").unwrap();
        for end in 0..stream.len() {
            assert!(response(&mut &stream[..end], t).is_err());
        }
        assert!(response(&mut stream.as_slice(), Ticket::bind(b"selection")).is_err());
        assert_eq!(
            response(&mut stream.as_slice(), t).unwrap(),
            b"positive rows"
        );
        stream.push(0);
        assert!(response(&mut stream.as_slice(), t).is_err());
    }
    #[test]
    fn chunk_sequence_digest_and_serial_must_agree() {
        let data = vec![17u8; CHUNK * 2 + 3];
        let t = Ticket::bind(&data);
        let mut stream = vec![];
        request(&mut stream, t, &data).unwrap();
        assert_eq!(receive(&mut stream.as_slice()).unwrap(), (t, data));
        for i in [0, 8, 25, 57, 61, 65, 69, 73, 73 + CHUNK, stream.len() - 1] {
            stream[i] ^= 1;
            assert!(receive(&mut stream.as_slice()).is_err());
            stream[i] ^= 1;
        }
    }
}
