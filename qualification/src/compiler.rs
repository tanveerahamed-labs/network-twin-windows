// The caller binds the source bytes to a slot. This module checks the full day-31
// object and returns only that slot's little-endian words in evidence order.
use anyhow::{Result, ensure};

const OBJECTS: u32 = 500_000;
const SLOTS: u32 = 50;
const FIRST_HEAVY: u32 = 490_000;
const DAY: u32 = 31;
const ROW_BYTES: usize = 150;
const AUX_FIELDS: usize = 32;

pub fn rows(id: u32) -> Result<usize> {
    ensure!(id < OBJECTS, "object id {id} outside the inventory");
    Ok(if id >= FIRST_HEAVY { 20_000 } else { 20 })
}

fn aux_length(id: u32) -> usize {
    41_943 + usize::from(id % SLOTS < 2)
}

pub fn length(id: u32) -> Result<usize> {
    Ok(aux_length(id) + rows(id)? * ROW_BYTES)
}

// Only called on complete fixed-size records after the exact length check.
#[inline]
fn le32(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn valid_fill(bytes: &[u8], value: u8) -> bool {
    let block = [value; 64];
    let mut chunks = bytes.chunks_exact(block.len());
    chunks.all(|chunk| chunk == block) && chunks.remainder().iter().all(|&v| v == value)
}

struct Route {
    decision: u8,
    hops: u8,
    service: u16,
    rule: u16,
    weight: u8,
}

impl Route {
    #[inline]
    fn parse(row: &[u8]) -> Self {
        Self {
            decision: row[24],
            hops: row[25],
            service: u16::from_le_bytes([row[26], row[27]]),
            rule: u16::from_le_bytes([row[28], row[29]]),
            weight: row[30],
        }
    }

    #[inline]
    fn in_domain(&self) -> bool {
        self.decision <= 2
            && (1..=20).contains(&self.hops)
            && self.service <= 1023
            && self.rule <= 4095
            && self.weight <= 7
    }

    // This predicate catches substitutions even when all fields are in range.
    // It never supplies a replacement field or a word to the encoder.
    #[inline]
    fn matches_subject(&self, base: u32, subject: u32) -> bool {
        let class = subject % 5;
        let variant = if class == 2 { DAY } else { 0 };
        let mix = base
            .wrapping_add(subject.wrapping_mul(0x85eb_ca6b))
            .wrapping_add(variant.wrapping_mul(0xc2b2_ae35));
        let decision = if class == 3 { 0 } else { 1 + (mix & 1) };
        u32::from(self.decision) == decision
            && u32::from(self.hops) == 1 + ((mix >> 3) % 20)
            && u32::from(self.service) == ((mix >> 10) & 1023)
            && u32::from(self.rule) == ((mix >> 20) & 4095)
            && u32::from(self.weight) == (mix & 7)
    }

    #[inline]
    fn word(&self) -> u32 {
        u32::from(self.decision)
            | (u32::from(self.hops) << 2)
            | (u32::from(self.service) << 7)
            | (u32::from(self.rule) << 17)
            | (u32::from(self.weight) << 29)
    }
}

pub fn compile(raw: &[u8], id: u32, seed: u32) -> Result<Vec<u8>> {
    let expected_len = length(id)?;
    ensure!(
        raw.len() == expected_len,
        "object {id} has {} bytes, expected {expected_len}",
        raw.len()
    );
    let (aux, data) = raw.split_at(aux_length(id));
    let count = data.len() / ROW_BYTES;
    let device = id / SLOTS;
    let slot = id % SLOTS;
    let heavy = u8::from(id >= FIRST_HEAVY);
    ensure!(
        &aux[..8] == b"NTAUX001",
        "object {id} invalid auxiliary tag"
    );
    ensure!(
        le32(aux, 8) == id
            && le32(aux, 12) == DAY
            && le32(aux, 16) == count as u32
            && le32(aux, 20) == device
            && le32(aux, 24) == slot
            && le32(aux, 28) == seed,
        "object {id} inconsistent auxiliary fields"
    );
    let fill = ((u64::from(id) + u64::from(seed)) % 251) as u8;
    ensure!(
        valid_fill(&aux[AUX_FIELDS..], fill),
        "object {id} invalid auxiliary fill"
    );

    let base = id.wrapping_mul(0x9e37_79b1).wrapping_add(seed);
    let mut words = Vec::with_capacity(count * 4);
    // The exact length enforces an integral row count, with no ignored suffix.
    for (j, row) in data.as_chunks::<ROW_BYTES>().0.iter().enumerate() {
        let subject = le32(row, 8);
        ensure!(
            &row[..4] == b"NTR1"
                && le32(row, 4) == id
                && subject == j as u32 + 1
                && le32(row, 12) == DAY
                && le32(row, 16) == device
                && le32(row, 20) == slot
                && row[31] == heavy,
            "object {id} row {j} inconsistent identity or class"
        );
        ensure!(
            le32(row, 32) == j as u32 && le32(row, 36) == (aux.len() + j * ROW_BYTES) as u32,
            "object {id} row {j} invalid evidence coordinate"
        );
        ensure!(
            row[40..] == [b'C'; ROW_BYTES - 40],
            "object {id} row {j} invalid reserved cells"
        );
        let route = Route::parse(row);
        ensure!(route.in_domain(), "object {id} row {j} field out of range");
        ensure!(
            route.matches_subject(base, subject),
            "object {id} row {j} inconsistent routing fields"
        );
        words.extend_from_slice(&route.word().to_le_bytes());
    }
    Ok(words)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: u32 = 489_951;
    const SEED: u32 = u32::MAX;
    const AUX: usize = 41_944;
    // Literal wire fields and expected words. Includes unsupported decisions,
    // both hop extrema, and an id + seed sum that overflows a u32.
    const VECTORS: [([u8; 7], u32); 20] = [
        ([2, 16, 157, 2, 73, 14, 1], 0x3c93_4ec2),
        ([2, 18, 85, 2, 226, 15, 7], 0xffc5_2aca),
        ([0, 10, 130, 0, 7, 15, 7], 0xfe0e_4128),
        ([1, 12, 116, 3, 101, 7, 2], 0x4ecb_ba31),
        ([2, 5, 103, 2, 196, 15, 5], 0xbf89_3396),
        ([1, 7, 90, 1, 35, 8, 0], 0x1046_ad1d),
        ([1, 9, 18, 1, 188, 9, 6], 0xd378_8925),
        ([0, 1, 63, 3, 224, 8, 6], 0xd1c1_9f84),
        ([2, 3, 49, 2, 63, 1, 1], 0x227f_188e),
        ([1, 16, 36, 1, 158, 9, 4], 0x933c_9241),
        ([2, 17, 23, 0, 253, 1, 7], 0xe3fa_0bc6),
        ([2, 20, 207, 3, 149, 3, 5], 0xa72b_e7d2),
        ([0, 12, 252, 1, 186, 2, 5], 0xa574_fe30),
        ([1, 6, 239, 0, 25, 11, 0], 0x1632_7799),
        ([2, 7, 225, 3, 119, 3, 3], 0x66ef_f09e),
        ([1, 20, 212, 2, 214, 11, 6], 0xd7ad_6a51),
        ([1, 3, 140, 2, 111, 13, 4], 0x9adf_460d),
        ([0, 15, 185, 0, 148, 12, 4], 0x9928_5cbc),
        ([2, 16, 172, 3, 242, 4, 7], 0xe9e5_d642),
        ([1, 10, 158, 2, 81, 13, 2], 0x5aa3_4f29),
    ];

    fn fixture() -> Vec<u8> {
        let mut raw = Vec::from(*b"NTAUX001");
        for field in [ID, 31, 20, 9_799, 1, SEED] {
            raw.extend_from_slice(&field.to_le_bytes());
        }
        raw.resize(AUX, 121);
        for (j, (wire, _)) in VECTORS.iter().enumerate() {
            let offset = raw.len();
            raw.extend_from_slice(b"NTR1");
            for field in [ID, j as u32 + 1, 31, 9_799, 1] {
                raw.extend_from_slice(&field.to_le_bytes());
            }
            raw.extend_from_slice(wire);
            raw.push(0);
            raw.extend_from_slice(&(j as u32).to_le_bytes());
            raw.extend_from_slice(&(offset as u32).to_le_bytes());
            raw.resize(offset + 150, b'C');
        }
        raw
    }

    #[test]
    fn boundaries_and_lengths() -> Result<()> {
        assert_eq!(rows(0)?, 20);
        assert_eq!(rows(489_999)?, 20);
        assert_eq!(rows(490_000)?, 20_000);
        assert_eq!(rows(499_999)?, 20_000);
        assert_eq!(length(0)?, 44_944);
        assert_eq!(length(1)?, 44_944);
        assert_eq!(length(2)?, 44_943);
        assert_eq!(length(489_999)?, 44_943);
        assert_eq!(length(490_000)?, 3_041_944);
        assert_eq!(length(499_999)?, 3_041_943);
        for invalid in [500_000, u32::MAX] {
            assert!(rows(invalid).is_err());
            assert!(length(invalid).is_err());
            assert!(compile(&[], invalid, SEED).is_err());
        }
        Ok(())
    }

    #[test]
    fn exact_little_endian_words_including_unknowns() -> Result<()> {
        let expected: Vec<u8> = VECTORS
            .iter()
            .flat_map(|(_, word)| word.to_le_bytes())
            .collect();
        assert_eq!(compile(&fixture(), ID, SEED)?, expected);
        Ok(())
    }

    #[test]
    fn rejects_wrong_binding_and_non_exact_frames() {
        let mut raw = fixture();
        assert!(compile(&raw, ID - 1, SEED).is_err());
        assert!(compile(&raw, ID, SEED - 1).is_err());
        for size in [0, 7, 31, AUX - 1, AUX, raw.len() - 150, raw.len() - 1] {
            assert!(compile(&raw[..size], ID, SEED).is_err());
        }
        raw.push(b'C');
        assert!(compile(&raw, ID, SEED).is_err());
    }

    #[test]
    fn rejects_corruption_at_every_row_byte_and_across_auxiliary_blocks() {
        let mut raw = fixture();
        let last = raw.len() - 150;
        for offset in (0..33)
            .chain([95, 96, AUX / 2, AUX - 1])
            .chain(last..raw.len())
        {
            raw[offset] ^= 1;
            assert!(
                compile(&raw, ID, SEED).is_err(),
                "accepted change at {offset}"
            );
            raw[offset] ^= 1;
        }
    }

    #[test]
    fn rejects_in_range_substitutions_overflows_and_duplicate_rows() {
        let mut raw = fixture();
        for (field, substitute) in [
            (24, 1),
            (25, 15),
            (26, 156),
            (28, 72),
            (30, 0),
            (24, 3),
            (25, 0),
            (25, 21),
            (27, 4),
            (29, 16),
            (30, 8),
        ] {
            let old = raw[AUX + field];
            raw[AUX + field] = substitute;
            assert!(
                compile(&raw, ID, SEED).is_err(),
                "accepted field {field} = {substitute}"
            );
            raw[AUX + field] = old;
        }
        raw.copy_within(AUX..AUX + 150, AUX + 150);
        assert!(compile(&raw, ID, SEED).is_err());
    }
}
