//! Q5 format 1. The caller authenticates publication and supplies the bound digests.
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const OBJECTS: u32 = 500_000;
const LARGE_START: u32 = 490_000;
const SMALL_ROWS: u32 = 20;
const LARGE_ROWS: u32 = 20_000;
const HEAVY_SLOTS: usize = (OBJECTS - LARGE_START) as usize;
const HISTORY_DAYS: u32 = 30;
const RECORD_BYTES: usize = 64;
const INDEX_BYTES: u64 = 4 * base(OBJECTS);
const HISTORY_BYTES: u64 = HISTORY_DAYS as u64 * OBJECTS as u64 * RECORD_BYTES as u64;
const BUCKET: u32 = 100;
const HEADER_BYTES: usize = 5 * 4 + 2 * 32;
const BULK_HEADER_BYTES: usize = 7 * 4 + 32;
const WITNESSES: usize = 16_384;
const WITNESS_BYTES: usize = 8 * 4;

// Only the three actual little-endian words per heavy object. No headers,
// bucket identities, query keys, transitions or serialized replies are kept.
type HeavySamples = Box<[[u32; 3]]>;

/// Each instance retains the exact read-only handles that passed the digest checks.
pub struct Reader(Books<File, File>);

struct Books<I, H> {
    index: I,
    heavy: HeavySamples,
    history: H,
    day: u32,
    seed: u32,
    root: [u8; 32],
    checkpoint: [u8; 32],
}

impl Reader {
    pub fn open(
        path: &Path,
        history: &Path,
        day: u32,
        seed: u32,
        root: [u8; 32],
        checkpoint: [u8; 32],
    ) -> Result<Self> {
        ensure!(matches!(day, 30 | 31), "unsupported anchor day");
        let mut scratch = vec![0u8; 4 * 1024 * 1024];
        let (index, heavy) = open_book(path, INDEX_BYTES, &root, &mut scratch, HEAVY_SLOTS)
            .context("opening bound Q5 index")?;
        let (history, _) = open_book(history, HISTORY_BYTES, &checkpoint, &mut scratch, 0)
            .context("opening bound Q5 history")?;
        Ok(Self(Books {
            index,
            heavy,
            history,
            day,
            seed,
            root,
            checkpoint,
        }))
    }

    pub fn answer(&mut self, kind: u32, id: u32, b: u32, lookback: u32) -> Result<Vec<u8>> {
        self.0.answer(kind, id, b, lookback)
    }

    pub fn bulk(&mut self, id: u32, key: u32, tier: u32, b: u32) -> Result<Vec<u8>> {
        self.0.bulk(id, key, tier, b)
    }
}

fn open_book(
    path: &Path,
    len: u64,
    digest: &[u8; 32],
    scratch: &mut [u8],
    heavy_slots: usize,
) -> Result<(File, HeavySamples)> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Allow readers and atomic pathname replacement, exclude in-place writers.
        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_DELETE: u32 = 4;
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
    }
    let mut file = options.open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && meta.len() == len,
        "wrong book type or length"
    );
    let samples = verify_digest(&mut file, len, digest, scratch, heavy_slots)?;
    Ok((file, samples))
}

// The full index ends with consecutive LARGE_ROWS objects. Walk the 30,000
// sample coordinates in stream order, skipping all intervening bytes in O(1).
// History has no such suffix. Nothing escapes a failed digest check.
struct SampleScan {
    start: u64,
    slots: HeavySamples,
    next: usize,
    partial: [u8; 4],
    filled: usize,
}

impl SampleScan {
    fn new(len: u64, heavy_slots: usize) -> Result<Self> {
        ensure!(heavy_slots <= HEAVY_SLOTS, "too many heavy objects");
        let start = len
            .checked_sub(heavy_slots as u64 * u64::from(LARGE_ROWS) * 4)
            .context("short heavy suffix")?;
        Ok(Self {
            start,
            slots: vec![[0; 3]; heavy_slots].into_boxed_slice(),
            next: 0,
            partial: [0; 4],
            filled: 0,
        })
    }

    fn observe(&mut self, offset: u64, block: &[u8]) -> Result<()> {
        let positions = sample_positions(LARGE_ROWS);
        while self.next < self.slots.len() * 3 {
            let slot = self.next / 3;
            let column = self.next % 3;
            let row = slot as u64 * u64::from(LARGE_ROWS) + u64::from(positions[column]);
            let target = self.start + row * 4 + self.filled as u64;
            ensure!(target >= offset, "skipped heavy sample");
            let at = (target - offset) as usize;
            if at >= block.len() {
                break;
            }
            // read_exact handles short underlying reads. The scratch buffer
            // itself can also end in the middle of a little-endian word.
            let count = (4 - self.filled).min(block.len() - at);
            self.partial[self.filled..self.filled + count].copy_from_slice(&block[at..at + count]);
            self.filled += count;
            if self.filled == 4 {
                self.slots[slot][column] = u32::from_le_bytes(self.partial);
                self.next += 1;
                self.filled = 0;
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<HeavySamples> {
        ensure!(
            self.next == self.slots.len() * 3,
            "incomplete heavy samples"
        );
        Ok(self.slots)
    }
}

fn verify_digest(
    input: &mut impl Read,
    len: u64,
    expected: &[u8; 32],
    scratch: &mut [u8],
    heavy_slots: usize,
) -> Result<HeavySamples> {
    ensure!(!scratch.is_empty(), "empty digest buffer");
    let mut scan = SampleScan::new(len, heavy_slots)?;
    let mut remaining = len;
    let mut sha = Sha256::new();
    while remaining != 0 {
        let count = remaining.min(scratch.len() as u64) as usize;
        let block = &mut scratch[..count];
        input.read_exact(block)?;
        sha.update(&*block);
        scan.observe(len - remaining, block)?;
        remaining -= count as u64;
    }
    ensure!(input.read(&mut [0u8; 1])? == 0, "trailing book bytes");
    let actual: [u8; 32] = sha.finalize().into();
    ensure!(&actual == expected, "book digest mismatch");
    scan.finish()
}

const fn base(id: u32) -> u64 {
    if id < LARGE_START {
        id as u64 * SMALL_ROWS as u64
    } else {
        LARGE_START as u64 * SMALL_ROWS as u64 + (id - LARGE_START) as u64 * LARGE_ROWS as u64
    }
}

fn rows(id: u32) -> Result<u32> {
    ensure!(id < OBJECTS, "object outside Q5 inventory");
    Ok(if id < LARGE_START {
        SMALL_ROWS
    } else {
        LARGE_ROWS
    })
}

fn read_at(input: &mut (impl Read + Seek), offset: u64, bytes: &mut [u8]) -> Result<()> {
    input.seek(SeekFrom::Start(offset))?;
    input.read_exact(bytes)?;
    Ok(())
}

fn field(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(
        bytes[offset..offset + 4]
            .try_into()
            .expect("fixed-width Q5 field"),
    )
}

fn put(out: &mut Vec<u8>, fields: &[u32]) {
    for value in fields {
        out.extend_from_slice(&value.to_le_bytes());
    }
}

fn hops(w: u32) -> u32 {
    (w >> 2) & 31
}

fn checked_word(w: u32) -> Result<u32> {
    ensure!(
        w & 3 != 3 && (1..=20).contains(&hops(w)),
        "invalid decision or hop count"
    );
    Ok(w)
}

fn sample_positions(n: u32) -> [u32; 3] {
    [0, n / 2 + 2, n - 1]
}

impl<I: Read + Seek, H: Read + Seek> Books<I, H> {
    fn answer(&mut self, kind: u32, id: u32, b: u32, lookback: u32) -> Result<Vec<u8>> {
        let n = rows(id)?;
        ensure!(b <= n, "subject outside closed scope");
        let body_capacity = match kind {
            1 => {
                ensure!(b == 0 && lookback == 0, "invalid inventory arguments");
                BUCKET as usize * 20
            }
            2 => {
                ensure!(lookback == 0, "unexpected exact lookback");
                12 + 20 * 8
            }
            3 => {
                ensure!(
                    (1..=HISTORY_DAYS).contains(&lookback),
                    "invalid historical day"
                );
                RECORD_BYTES + 12 + 20 * 8
            }
            _ => anyhow::bail!("unknown Q5 query kind"),
        };
        let mut out = Vec::with_capacity(HEADER_BYTES + body_capacity);
        put(&mut out, &[self.day, kind, id, b, lookback]);
        out.extend_from_slice(&self.root);
        out.extend_from_slice(&self.checkpoint);
        if kind == 1 {
            self.inventory(id, n, &mut out)?;
        } else {
            if kind == 3 {
                out.extend_from_slice(&self.receipt(lookback, id, n)?);
            }
            if let Some((j, w)) = self.select(id, n, b)? {
                put(&mut out, &[j, w, hops(w)]);
                walk(&mut out, b, w);
            } else {
                put(&mut out, &[u32::MAX, 0, 0]);
            }
        }
        Ok(out)
    }

    fn select(&mut self, id: u32, n: u32, b: u32) -> Result<Option<(u32, u32)>> {
        let shift = u32::from(self.day == 31);
        let Some(j) = b.checked_sub(shift).filter(|&j| j < n) else {
            return Ok(None);
        };
        let mut bytes = [0u8; 4];
        read_at(&mut self.index, (base(id) + u64::from(j)) * 4, &mut bytes)?;
        Ok(Some((j, checked_word(u32::from_le_bytes(bytes))?)))
    }

    fn inventory(&mut self, id: u32, n: u32, out: &mut Vec<u8>) -> Result<()> {
        // The size boundary is a bucket boundary. One contiguous 8,000-byte
        // read covers a light bucket. Heavy buckets need only their samples.
        let first = id / BUCKET * BUCKET;
        let end = first + BUCKET;
        let [_, middle, last] = sample_positions(n);
        if n == SMALL_ROWS {
            let mut block = [0u8; (BUCKET * SMALL_ROWS * 4) as usize];
            read_at(&mut self.index, base(first) * 4, &mut block)?;
            for (object, chunk) in (first..end).zip(block.chunks_exact(n as usize * 4)) {
                let a = checked_word(field(chunk, 0))?;
                let m = checked_word(field(chunk, middle as usize * 4))?;
                let z = checked_word(field(chunk, last as usize * 4))?;
                put(out, &[object, n, a, m, z]);
            }
        } else {
            let begin = (first - LARGE_START) as usize;
            let bucket = self
                .heavy
                .get(begin..begin + BUCKET as usize)
                .context("missing heavy inventory samples")?;
            for (object, &[a, m, z]) in (first..end).zip(bucket) {
                let a = checked_word(a)?;
                let m = checked_word(m)?;
                let z = checked_word(z)?;
                put(out, &[object, n, a, m, z]);
            }
        }
        Ok(())
    }

    fn receipt(&mut self, day: u32, id: u32, n: u32) -> Result<[u8; RECORD_BYTES]> {
        let ordinal = u64::from(day - 1) * u64::from(OBJECTS) + u64::from(id);
        let mut record = [0u8; RECORD_BYTES];
        read_at(
            &mut self.history,
            ordinal * RECORD_BYTES as u64,
            &mut record,
        )?;
        ensure!(
            field(&record, 0) == day && field(&record, 4) == id && field(&record, 8) == n,
            "history identity or size mismatch"
        );
        for offset in [12, 16, 20] {
            checked_word(field(&record, offset))?;
        }
        let raw = u64::from_le_bytes(record[24..32].try_into()?);
        let aux = 41_943 + u64::from(id % 50 < 2);
        ensure!(
            raw == aux + u64::from(n) * 150,
            "history raw length mismatch"
        );
        let receipt = Sha256::new()
            .chain_update(b"NT-HISTORY-1")
            .chain_update(self.seed.to_le_bytes())
            .chain_update(&record[..32])
            .finalize();
        ensure!(record[32..] == receipt[..], "history receipt mismatch");
        Ok(record)
    }

    fn bulk(&mut self, id: u32, key: u32, tier: u32, b: u32) -> Result<Vec<u8>> {
        let n = rows(id)?;
        ensure!(
            tier <= 3 && (1..n).contains(&b),
            "invalid bulk tier or subject"
        );
        let (j, w) = self.select(id, n, b)?.context("missing bulk subject")?;
        let mut out = Vec::with_capacity(BULK_HEADER_BYTES + WITNESSES * WITNESS_BYTES);
        put(&mut out, &[self.day, id, key, tier, b, j, w]);
        out.extend_from_slice(&self.root);
        out.resize(BULK_HEADER_BYTES + WITNESSES * WITNESS_BYTES, 0);
        let records = &mut out[BULK_HEADER_BYTES..];
        let query = Traversal { id, key, b, j, w };
        match tier {
            0 => query.witnesses::<1>(records),
            1 => query.witnesses::<2>(records),
            2 => query.witnesses::<3>(records),
            3 => query.witnesses::<4>(records),
            _ => unreachable!("validated tier"),
        }
        Ok(out)
    }
}

fn walk(out: &mut Vec<u8>, b: u32, w: u32) {
    let mut service = (w >> 7) & 1023;
    let count = hops(w);
    for k in 0..count {
        let rule = ((w >> 17) + service + 17 * k) & 4095;
        let member = ((w >> 29) + k + b) & 7;
        let verdict = if k + 1 == count { w & 3 } else { 1 };
        out.extend_from_slice(&(service as u16).to_le_bytes());
        out.extend_from_slice(&(rule as u16).to_le_bytes());
        out.push(verdict as u8);
        out.push(member as u8);
        out.extend_from_slice(&(k as u16).to_le_bytes());
        service = (service + rule + member + 1) & 1023;
    }
}

struct Traversal {
    id: u32,
    key: u32,
    b: u32,
    j: u32,
    w: u32,
}

impl Traversal {
    fn witnesses<const PASSES: u32>(&self, records: &mut [u8]) {
        let Self { id, key, b, j, w } = *self;
        let initial = key ^ w ^ id ^ (b << 17);
        for (p, bytes) in (0u32..).zip(records.as_chunks_mut::<WITNESS_BYTES>().0.iter_mut()) {
            let member = p >> 12;
            let choices = [p & 7, (p >> 3) & 7, (p >> 6) & 7, (p >> 9) & 7];
            let mut x = initial ^ member.wrapping_mul(0x9e37_79b1);
            for t in 0..PASSES {
                for (k, choice) in choices.iter().copied().enumerate() {
                    let k = k as u32;
                    x = x.wrapping_add(choice + (k + 1) * 65_537 + t).rotate_left(5)
                        ^ w.wrapping_add(17 * k);
                }
            }
            let mut y = x ^ (member + 0x243f_6a88);
            for t in 0..PASSES {
                for (k, choice) in choices.iter().copied().enumerate().rev() {
                    y = (y ^ (choice + 17 * k as u32 + t))
                        .rotate_right(7)
                        .wrapping_add(w)
                        .wrapping_add(0x0102_0304);
                }
            }
            let fields = [p, id, b, j, w, x, y, w & 3];
            for (dest, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(fields) {
                dest.copy_from_slice(&value.to_le_bytes());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::io;

    // Only bytes a test explicitly supplies exist. Unexpected reads hit EOF.
    #[derive(Default)]
    struct Sparse {
        position: u64,
        bytes: BTreeMap<u64, u8>,
        reads: usize,
        seeks: usize,
    }

    impl Sparse {
        fn insert(&mut self, position: u64, data: &[u8]) {
            self.bytes.extend((position..).zip(data.iter().copied()));
        }
    }

    impl Read for Sparse {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.reads += 1;
            let mut copied = 0;
            for dest in buf {
                let Some(&byte) = self.bytes.get(&self.position) else {
                    break;
                };
                *dest = byte;
                self.position += 1;
                copied += 1;
            }
            Ok(copied)
        }
    }

    impl Seek for Sparse {
        fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
            self.seeks += 1;
            let SeekFrom::Start(offset) = pos else {
                return Err(io::ErrorKind::InvalidInput.into());
            };
            self.position = offset;
            Ok(offset)
        }
    }

    fn fixture(day: u32) -> Books<Sparse, Sparse> {
        Books {
            index: Sparse::default(),
            heavy: vec![[0; 3]; HEAVY_SLOTS].into_boxed_slice(),
            history: Sparse::default(),
            day,
            seed: 987,
            root: [0xa3; 32],
            checkpoint: [0x5c; 32],
        }
    }

    #[test]
    fn complete_stream_must_match_length_and_digest() {
        assert_eq!(INDEX_BYTES, 839_200_000);
        assert_eq!(HISTORY_BYTES, 960_000_000);
        let digest: [u8; 32] = Sha256::digest(b"book").into();
        let verify = |mut input: &[u8]| verify_digest(&mut input, 4, &digest, &mut [0u8; 3], 0);
        verify(b"book").unwrap();
        assert!(verify(b"boo").is_err());
        assert!(verify(b"books").is_err());
        assert!(verify(b"took").is_err());
    }

    #[test]
    fn presence_absence_and_unsupported_remain_distinct() {
        for (day, j, missing, present) in [(30, 3u32, 20, 0), (31, 2u32, 0, 20)] {
            let mut reader = fixture(day);
            let w: u32 = (7 << 29) | (4094 << 17) | (1023 << 7) | (2 << 2);
            reader.index.insert(4 * u64::from(j), &w.to_le_bytes());
            let answer = reader.answer(2, 0, 3, 0).unwrap();
            assert_eq!(answer.len(), 84 + 12 + 16);
            assert_eq!(field(&answer, 0), day);
            assert_eq!(field(&answer, 4), 2);
            assert_eq!(field(&answer, 12), 3);
            assert_eq!(&answer[20..52], &reader.root);
            assert_eq!(&answer[52..84], &reader.checkpoint);
            assert_eq!(field(&answer, 84), j);
            assert_eq!(field(&answer, 88), w);
            assert_eq!(field(&answer, 92), 2);
            assert_eq!(&answer[96..104], &[255, 3, 253, 3, 1, 2, 0, 0]);
            assert_eq!(&answer[104..], &[255, 3, 14, 4, 0, 3, 1, 0]);
            let absent = reader.answer(2, 0, missing, 0).unwrap();
            assert_eq!(absent.len(), 96);
            assert_eq!(field(&absent, 84), u32::MAX);
            assert_eq!(&absent[88..], &[0u8; 8]);
            // Missing bytes for a present subject must never be reported as absence.
            assert!(reader.answer(2, 0, present, 0).is_err());
            let offset = if day == 30 { 0 } else { 76 };
            reader.index.insert(offset, &5u32.to_le_bytes());
            assert_eq!(field(&reader.answer(2, 0, present, 0).unwrap(), 88), 5);
            reader.index.insert(offset, &9u32.to_le_bytes());
            assert_eq!(field(&reader.answer(2, 0, present, 0).unwrap(), 88), 9);
            for invalid in [0u32, 7, (21 << 2) | 1] {
                reader.index.insert(offset, &invalid.to_le_bytes());
                assert!(reader.answer(2, 0, present, 0).is_err());
            }
        }
    }

    #[test]
    fn inventory_samples_both_sides_of_size_boundary_and_final_bucket() {
        for (first, n, start) in [
            (489_900u32, 20u32, 39_192_000u64),
            (490_000, 20_000, 39_200_000),
            (499_900, 20_000, 831_200_000),
        ] {
            let mut reader = fixture(31);
            if n == 20 {
                reader.index.insert(start, &[0u8; 8_000]);
            }
            for i in 0..100u32 {
                let offset = start + u64::from(i * n * 4);
                let mid = if n == 20 { 12 } else { 10_002 };
                reader.index.insert(offset, &((i << 7) | 5).to_le_bytes());
                reader.index.insert(offset + 4 * mid, &8u32.to_le_bytes());
                reader
                    .index
                    .insert(offset + u64::from(n - 1) * 4, &13u32.to_le_bytes());
            }
            if n == LARGE_ROWS {
                // Feed the same independently placed sparse bytes through
                // the scanner, deliberately splitting every word four ways.
                let mut scan = SampleScan::new(start + 8_000_000, 100).unwrap();
                for (&position, &byte) in &reader.index.bytes {
                    scan.observe(position, &[byte]).unwrap();
                }
                let begin = (first - LARGE_START) as usize;
                reader.heavy[begin..begin + 100].copy_from_slice(&scan.finish().unwrap());
            }
            let answer = reader.answer(1, first + 77, 0, 0).unwrap();
            let expected_io = usize::from(n == SMALL_ROWS);
            assert_eq!(reader.index.seeks, expected_io);
            assert_eq!(reader.index.reads, expected_io);
            assert_eq!(answer.len(), 2_084);
            for (i, chunk) in (0..100u32).zip(answer[84..].as_chunks::<20>().0.iter()) {
                assert_eq!(field(chunk, 0), first + i);
                assert_eq!(field(chunk, 4), n);
                assert_eq!(field(chunk, 8), (i << 7) | 5);
                assert_eq!(field(chunk, 12), 8);
                assert_eq!(field(chunk, 16), 13);
            }
        }
    }

    #[test]
    fn full_layout_collects_exactly_three_words_per_heavy_slot() {
        let mut scan = SampleScan::new(INDEX_BYTES, HEAVY_SLOTS).unwrap();
        assert_eq!(scan.start, 39_200_000);
        for slot in 0..10_000u32 {
            for (column, at) in [0u64, 40_008, 79_996].into_iter().enumerate() {
                let offset = 39_200_000 + 80_000 * u64::from(slot) + at;
                let word = (slot << 16) | (column as u32 * 128) | 5;
                scan.observe(offset, &word.to_le_bytes()).unwrap();
            }
        }
        let samples = scan.finish().unwrap();
        assert_eq!(std::mem::size_of_val(&*samples), 120_000);
        for (slot, words) in samples.iter().enumerate() {
            let high = (slot as u32) << 16;
            assert_eq!(*words, [high | 5, high | 133, high | 261]);
        }
    }

    #[test]
    fn heavy_replies_equal_direct_source_bytes_without_additional_io() {
        // A forward-only source that fragments even the scratch-buffer reads.
        struct ShortInput<'a> {
            remaining: &'a [u8],
            eof_checks: usize,
        }
        impl Read for ShortInput<'_> {
            fn read(&mut self, dest: &mut [u8]) -> io::Result<usize> {
                if self.remaining.is_empty() {
                    self.eof_checks += 1;
                }
                let count = dest.len().min(353);
                self.remaining.read(&mut dest[..count])
            }
        }

        // Fixture has a short prefix and one full heavy bucket. Distinct
        // words and nonzero filler expose address, byte-order or stride errors.
        let prefix = 4_092;
        let mut source = vec![0xabu8; prefix + 8_000_000];
        let mut body = Vec::new();
        for slot in 0..100u32 {
            body.extend_from_slice(&(490_000 + slot).to_le_bytes());
            body.extend_from_slice(&20_000u32.to_le_bytes());
            for (column, at) in [0usize, 40_008, 79_996].into_iter().enumerate() {
                let offset = prefix + 80_000 * slot as usize + at;
                let word = (slot << 24) | 0x00bc_de00 | (column as u32 * 128) | (4 + column as u32);
                source[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
                body.extend_from_slice(&source[offset..offset + 4]);
            }
        }
        let root: [u8; 32] = Sha256::digest(&source).into();
        let mut input = ShortInput {
            remaining: &source,
            eof_checks: 0,
        };
        let mut reader = fixture(30);
        reader.root = root;
        reader.heavy =
            verify_digest(&mut input, source.len() as u64, &root, &mut [0; 4_093], 100).unwrap();
        assert!(input.remaining.is_empty());
        assert_eq!(input.eof_checks, 1);
        for (day, id) in [(30u32, 490_000u32), (31, 490_077), (31, 490_099)] {
            reader.day = day;
            let mut expected = Vec::new();
            for value in [day, 1, id, 0, 0] {
                expected.extend_from_slice(&value.to_le_bytes());
            }
            expected.extend_from_slice(&root);
            expected.extend_from_slice(&reader.checkpoint);
            expected.extend_from_slice(&body);
            assert_eq!(reader.answer(1, id, 0, 0).unwrap(), expected);
        }
        assert_eq!((reader.index.seeks, reader.index.reads), (0, 0));
        assert_eq!((reader.history.seeks, reader.history.reads), (0, 0));
        // Even for a sampled row, exact lookup must still use the bound file.
        assert!(reader.answer(2, 490_000, 1, 0).is_err());
        assert_eq!((reader.index.seeks, reader.index.reads), (1, 1));
    }

    #[test]
    fn sampled_digest_rejects_wrong_root_and_changes_outside_samples() {
        let mut source = vec![0x5au8; 80_000];
        let root: [u8; 32] = Sha256::digest(&source).into();
        let verify = |mut bytes: &[u8], expected: &[u8; 32]| {
            verify_digest(&mut bytes, 80_000, expected, &mut [0; 101], 1)
        };
        assert!(verify(&source, &root).is_ok());
        let mut wrong = root;
        wrong[31] ^= 1;
        assert!(verify(&source, &wrong).is_err());
        assert!(verify(&source[..79_999], &root).is_err());
        source[10_000] ^= 1;
        assert!(verify(&source, &root).is_err());
        source[10_000] ^= 1;
        source.push(0);
        assert!(verify(&source, &root).is_err());
    }

    #[test]
    fn digest_matching_invalid_sample_fails_closed_in_each_column() {
        for (at, invalid) in [(0usize, 7u32), (40_008, 0), (79_996, 21 << 2)] {
            let mut source = vec![0u8; 80_000];
            for pos in [0usize, 40_008, 79_996] {
                source[pos..pos + 4].copy_from_slice(&5u32.to_le_bytes());
            }
            source[at..at + 4].copy_from_slice(&invalid.to_le_bytes());
            let mut reader = fixture(31);
            reader.root = Sha256::digest(&source).into();
            let sample =
                verify_digest(&mut &source[..], 80_000, &reader.root, &mut [0; 3], 1).unwrap();
            reader.heavy.fill([5; 3]);
            reader.heavy[99] = sample[0];
            let err = reader.answer(1, 490_000, 0, 0).unwrap_err();
            assert_eq!(err.to_string(), "invalid decision or hop count");
        }
    }

    #[test]
    fn history_returns_original_receipt_then_anchor_body() {
        let mut reader = fixture(31);
        for (day, id, n, raw, offset) in [
            (1u32, 0u32, 20u32, 44_944u64, 0u64),
            (30, 499_999, 20_000, 3_041_943, 959_999_936),
        ] {
            let mut record = Vec::new();
            put(&mut record, &[day, id, n, 5, 9, 13]);
            record.extend_from_slice(&raw.to_le_bytes());
            let mut sha = Sha256::new();
            sha.update(b"NT-HISTORY-1");
            sha.update(reader.seed.to_le_bytes());
            sha.update(&record);
            record.extend_from_slice(&sha.finalize());
            reader.history.insert(offset, &record);
            let answer = reader.answer(3, id, 0, day).unwrap();
            assert_eq!(answer.len(), 160);
            assert_eq!(field(&answer, 16), day);
            assert_eq!(&answer[84..148], record.as_slice());
            assert_eq!(field(&answer, 148), u32::MAX);
            assert_eq!(&answer[152..], &[0u8; 8]);
            reader.seed ^= 1;
            assert!(reader.answer(3, id, 0, day).is_err());
            reader.seed ^= 1;
            for byte in [0usize, 4, 8, 24, 63] {
                reader
                    .history
                    .insert(offset + byte as u64, &[record[byte] ^ 1]);
                assert!(reader.answer(3, id, 0, day).is_err());
                reader.history.insert(offset + byte as u64, &[record[byte]]);
            }
        }
    }

    #[test]
    fn arguments_reject_out_of_scope_requests() {
        let mut reader = fixture(31);
        for (kind, id, subject, lookback) in [
            (0, 0, 0, 0),
            (4, 0, 0, 0),
            (1, 0, 1, 0),
            (1, 0, 0, 1),
            (2, 500_000, 0, 0),
            (2, 0, 21, 0),
            (2, 0, 0, 1),
            (3, 0, 0, 0),
            (3, 0, 0, 31),
        ] {
            assert!(reader.answer(kind, id, subject, lookback).is_err());
        }
        for (id, tier, subject) in [(0, 4, 1), (0, 0, 0), (0, 0, 20), (500_000, 0, 1)] {
            assert!(reader.bulk(id, 0, tier, subject).is_err());
        }
    }

    #[test]
    fn every_bulk_witness_inverts_to_its_own_rank_and_selected_row() {
        let mut reader = fixture(31);
        let w = 0xffff_ffd2u32;
        let key = 0xbad0_0123u32;
        let id = 499_999;
        let b = 19_999;
        reader.index.insert(839_199_992, &w.to_le_bytes());
        for tier in 0..=3 {
            let answer = reader.bulk(id, key, tier, b).unwrap();
            assert_eq!(answer.len(), 524_348);
            for (i, expected) in [31, id, key, tier, b, 19_998, w].into_iter().enumerate() {
                assert_eq!(field(&answer, 4 * i), expected);
            }
            assert_eq!(&answer[28..60], &reader.root);
            for (p, bytes) in (0u32..).zip(answer[60..].as_chunks::<32>().0.iter()) {
                assert_eq!(field(bytes, 0), p);
                assert_eq!(field(bytes, 4), id);
                assert_eq!(field(bytes, 8), b);
                assert_eq!(field(bytes, 12), 19_998);
                assert_eq!(field(bytes, 16), w);
                assert_eq!(field(bytes, 28), 2);
                // Invert each pass, starting at the returned evidence. No answer table.
                let member = p / 4096;
                let choice = |k: u32| (p / 8u32.pow(k)) % 8;
                let mut back = field(bytes, 24);
                for pass in (0..=tier).rev() {
                    for k in 0..4 {
                        back = back
                            .wrapping_sub(0x0102_0304)
                            .wrapping_sub(w)
                            .rotate_left(7)
                            ^ (choice(k) + 17 * k + pass);
                    }
                }
                let mut forward = back ^ (member + 0x243f_6a88);
                assert_eq!(forward, field(bytes, 20));
                for pass in (0..=tier).rev() {
                    for k in (0..4).rev() {
                        forward = (forward ^ w.wrapping_add(17 * k))
                            .rotate_right(5)
                            .wrapping_sub(65_537 * (k + 1) + pass + choice(k));
                    }
                }
                assert_eq!(
                    forward,
                    key ^ w ^ id ^ (b << 17) ^ member.wrapping_mul(0x9e37_79b1)
                );
            }
        }
    }
}
