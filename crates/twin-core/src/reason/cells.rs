//! Compare every admitted column with its exact canonical bytes. Text borrows
//! the fact. The remaining fields have small, fixed bounds on their width.
use super::*;

// Write from the right, including a single digit for zero. The only callers
// reserve five digits for u16 or three digits per IPv4 octet plus separators.
fn decimal(mut value: u16, out: &mut [u8], mut end: usize) -> usize {
    loop {
        end -= 1;
        out[end] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            return end;
        }
    }
}

fn port(value: u16, out: &mut [u8; 5]) -> &[u8] {
    let start = decimal(value, out, 5);
    &out[start..]
}

fn address(value: [u8; 4], out: &mut [u8; 15]) -> &[u8] {
    let mut start = 15;
    for (i, octet) in value.into_iter().enumerate().rev() {
        start = decimal(octet.into(), out, start);
        if i != 0 {
            start -= 1;
            out[start] = b'.';
        }
    }
    &out[start..]
}

// Called only after validating the point or interval.
fn stamp(seconds: u32) -> [u8; 8] {
    let mut out = *b"00:00:00";
    for (index, pair) in [
        (0, seconds / 3600),
        (3, seconds / 60 % 60),
        (6, seconds % 60),
    ] {
        out[index] += (pair / 10) as u8;
        out[index + 1] += (pair % 10) as u8;
    }
    out
}

pub(super) fn verify(row: &Row, loc: &Locator, data: &[u8]) -> Result<()> {
    ensure!(
        matches!(row.time, Valid::Point(_))
            == matches!(row.fact.role(), Role::F1 | Role::L1 | Role::O1),
        "time shape outside role"
    );
    let (mut src_buf, mut dst_buf) = ([0; 15], [0; 15]);
    let (mut sport_buf, mut dport_buf) = ([0; 5], [0; 5]);
    let values: &[&[u8]] = match &row.fact {
        Fact::Owner { owner } => &[b"Orders", owner.as_bytes(), b"ADC1", b"P", b"L"],
        Fact::Firewall => &[b"FW1", b"W", b"firewall"],
        Fact::Listener {
            dns,
            protocol,
            port: number,
            vip,
            realm,
        } => {
            ensure!(*number != 0, "invalid listener port");
            &[
                b"ADC1",
                b"P",
                b"L",
                dns.as_bytes(),
                protocol.as_bytes(),
                port(*number, &mut dport_buf),
                address(*vip, &mut dst_buf),
                realm.as_bytes(),
            ]
        }
        Fact::Member(m) => &[
            b"ADC1",
            b"P",
            b"L",
            b"Shop",
            m.native.as_bytes(),
            m.instance.as_bytes(),
        ],
        Fact::Binding { member, workload } => &[
            b"ADC1",
            b"P",
            b"Shop",
            member.native.as_bytes(),
            member.instance.as_bytes(),
            workload.as_bytes(),
        ],
        Fact::Frontend {
            event,
            bound,
            realm,
            src,
            sport,
            dst,
            dport,
            protocol,
        } => {
            ensure!(
                realm == "W" && *sport != 0 && *dport != 0,
                "invalid event fields"
            );
            let [a, p, l]: [&[u8]; 3] = if *bound {
                [b"ADC1", b"P", b"L"]
            } else {
                [b"?", b"?", b"?"]
            };
            &[
                b"Obs1",
                event.as_bytes(),
                a,
                p,
                l,
                b"inbound",
                realm.as_bytes(),
                address(*src, &mut src_buf),
                port(*sport, &mut sport_buf),
                address(*dst, &mut dst_buf),
                port(*dport, &mut dport_buf),
                protocol.as_bytes(),
            ]
        }
    };

    // Keep grammar, marker, and time validation ahead of any byte mismatch.
    ensure!(
        values.iter().all(|value| !value.is_empty()
            && value.len() <= MAX_CELL
            && value
                .iter()
                .all(|&b| b.is_ascii_graphic() && b != b',' && b != b'"')),
        "inadmissible cell"
    );
    for (i, &value) in values.iter().enumerate() {
        ensure!(
            !value.contains(&b'?')
                || matches!(row.fact, Fact::Frontend { bound: false, .. })
                    && (2..5).contains(&i)
                    && value == b"?",
            "reserved unknown marker outside the listener triple"
        );
    }
    let times: &[[u8; 8]] = match row.time {
        Valid::Point(s) => {
            ensure!(
                s == if row.fact.role() == Role::O1 {
                    EVENT
                } else {
                    CONFIG
                },
                "unexpected point"
            );
            &[stamp(s)]
        }
        Valid::Span(a, b) => {
            ensure!(a < b && b < 86400, "invalid interval");
            &[stamp(a), stamp(b)]
        }
    };
    let mut pos = loc.line.start as usize;
    ensure!(
        loc.cells.len() == values.len() + times.len(),
        "missing field"
    );
    let expected = values
        .iter()
        .copied()
        .chain(times.iter().map(|t| t.as_slice()));
    for (index, (value, cell)) in expected.zip(&loc.cells).enumerate() {
        if index > 0 {
            ensure!(data.get(pos) == Some(&b','), "missing field separator");
            pos += 1;
        }
        ensure!(
            pos == cell.start as usize && data.get(pos..cell.end as usize) == Some(value),
            "cell and observation disagree"
        );
        pos = cell.end as usize;
    }
    ensure!(pos == loc.line.end as usize, "row length mismatch");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn numeric_cells_match_standard_rendering() {
        let mut port_buf = [0; 5];
        for v in 0..=u16::MAX {
            assert_eq!(port(v, &mut port_buf), v.to_string().as_bytes());
        }
        let mut address_buf = [0; 15];
        for octet in 0..=u8::MAX {
            for ip in [[octet; 4], [0, octet, 255, 1], [octet, 10, 99, 100]] {
                assert_eq!(
                    address(ip, &mut address_buf),
                    Ipv4Addr::from(ip).to_string().as_bytes()
                );
            }
        }
        for second in 0..86400 {
            assert_eq!(stamp(second).as_slice(), clock(second).as_bytes());
        }
    }
}
