//! The reader checks ASCII once for the whole sheet. For ordinary rows,
//! collect field boundaries and check the printable alphabet in one pass.
//! A miss is never a rejection. The ordinary decoder still owns the grammar,
//! all diagnostics and all exceptional forms, including unknown bindings.
use std::net::Ipv4Addr;
use twin_core::{EVENT, MAX_CELL, Valid, columns::NetworkFields};

const ONES: u64 = 0x0101_0101_0101_0101;
const HIGH: u64 = ONES * 128;
const LOW: u64 = ONES * 127;

// For ASCII bytes, (byte ^ target) + 127 fits in a byte. Its high bit
// stays clear exactly for equality. No carry can cross a byte boundary.
#[inline]
fn matching(word: u64, target: u8) -> u64 {
    !((word ^ (ONES * u64::from(target))).wrapping_add(LOW)) & HIGH
}

pub(super) fn plain<'a>(line: &'a str, width: usize, fields: &mut Vec<&'a str>) -> bool {
    fields.clear();
    let mut start = 0;
    let mut field = |end: usize| {
        if end == start || end - start > MAX_CELL || fields.len() >= width {
            return false;
        }
        fields.push(&line[start..end]);
        start = end + 1;
        true
    };
    let (words, tail) = line.as_bytes().as_chunks::<8>();
    for (index, bytes) in words.iter().enumerate() {
        let word = u64::from_le_bytes(*bytes);
        // The first byte below '!' borrows, setting its high bit. Any
        // following borrow is immaterial since we test the whole word.
        // Adding one detects DEL. A question mark needs role-specific checks.
        let bad = word.wrapping_sub(ONES * 33)
            | word.wrapping_add(ONES)
            | matching(word, b'"')
            | matching(word, b'?');
        if bad & HIGH != 0 {
            return false;
        }
        let mut commas = matching(word, b',');
        while commas != 0 {
            let offset = index * 8 + commas.trailing_zeros() as usize / 8;
            if !field(offset) {
                return false;
            }
            commas &= commas - 1;
        }
    }
    for (index, &byte) in tail.iter().enumerate() {
        if !byte.is_ascii_graphic() || matches!(byte, b'"' | b'?') {
            return false;
        }
        if byte == b',' && !field(words.len() * 8 + index) {
            return false;
        }
    }
    field(line.len()) && fields.len() == width
}

// These helpers only return a value for canonical spellings. On any failure
// the original validator decides syntax before range before scope.
fn port(text: &str) -> Option<u16> {
    if text.is_empty() || text.len() > 5 || text.starts_with('0') {
        return None;
    }
    let mut value = 0_u32;
    for byte in text.bytes() {
        let digit = byte.wrapping_sub(b'0');
        if digit > 9 {
            return None;
        }
        value = value * 10 + u32::from(digit);
    }
    u16::try_from(value).ok()
}

fn time(text: &str) -> Option<u32> {
    let [a, b, b':', c, d, b':', e, f] = *text.as_bytes() else {
        return None;
    };
    let pair = |x: u8, y: u8| {
        let x = x.wrapping_sub(b'0');
        let y = y.wrapping_sub(b'0');
        (x < 10 && y < 10).then_some(10 * u32::from(x) + u32::from(y))
    };
    let (h, m, s) = (pair(a, b)?, pair(c, d)?, pair(e, f)?);
    (h < 24 && m < 60 && s < 60).then_some(h * 3600 + m * 60 + s)
}

// Called only after plain() proves nonempty tokens with no '?'. All O1
// bindings eligible here must therefore be complete. Use the same standard
// IPv4 parser as columns::validate. It requires four canonical decimal octets.
pub(super) fn observation(fields: &[&str]) -> Option<(Valid, NetworkFields)> {
    let [
        "Obs1",
        _,
        "ADC1",
        "P",
        "L",
        "inbound",
        "W",
        src,
        sport,
        dst,
        dport,
        _,
        at,
    ] = fields
    else {
        return None;
    };
    let point = time(at)?;
    if point != EVENT {
        return None;
    }
    Some((
        Valid::Point(point),
        NetworkFields::Observation {
            bound: true,
            src: src.parse::<Ipv4Addr>().ok()?.octets(),
            sport: port(sport)?,
            dst: dst.parse::<Ipv4Addr>().ok()?.octets(),
            dport: port(dport)?,
        },
    ))
}
