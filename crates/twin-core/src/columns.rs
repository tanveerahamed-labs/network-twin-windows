//! Pure column constraints for Orders 1.0. No file access, line splitting or
//! fact construction. The reader uses these before admitting a fact. The host
//! uses them to verify the exact reason and key for a rejected physical line.
use crate::{CONFIG, EVENT, Role, Valid};
use std::net::Ipv4Addr;
#[derive(Debug)]
pub enum NetworkFields {
    None,
    Listener {
        port: u16,
        vip: [u8; 4],
    },
    Observation {
        bound: bool,
        src: [u8; 4],
        sport: u16,
        dst: [u8; 4],
        dport: u16,
    },
}
pub type Problem = (&'static str, u8);
pub type Parsed<T> = std::result::Result<T, Problem>;

fn time_syntax(s: &str) -> Parsed<()> {
    let b = s.as_bytes();
    if b.len() != 8
        || b[2] != b':'
        || b[5] != b':'
        || ![0, 1, 3, 4, 6, 7].iter().all(|&i| b[i].is_ascii_digit())
    {
        return Err(("syntax", 3));
    }
    Ok(())
}
fn decimal_syntax(s: &str, key: u8) -> Parsed<()> {
    if s.is_empty() || s.len() > 1 && s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(("syntax", key));
    }
    Ok(())
}
fn address_syntax(s: &str, key: u8) -> Parsed<()> {
    if s.split('.').count() != 4 {
        return Err(("syntax", key));
    }
    for part in s.split('.') {
        decimal_syntax(part, key)?;
    }
    Ok(())
}
fn syntax(role: Role, v: &[&str]) -> Parsed<()> {
    match role {
        Role::I1 => {
            time_syntax(v[8])?;
            time_syntax(v[9])?;
            decimal_syntax(v[5], 15)?;
            address_syntax(v[6], 16)?;
        }
        Role::D1 => {
            time_syntax(v[5])?;
            time_syntax(v[6])?;
        }
        Role::F1 => time_syntax(v[3])?,
        Role::L1 => time_syntax(v[6])?,
        Role::W1 => {
            time_syntax(v[6])?;
            time_syntax(v[7])?;
        }
        Role::O1 => {
            time_syntax(v[12])?;
            if !matches!(v[2..5].iter().filter(|&&x| x == "?").count(), 0 | 3) {
                return Err(("syntax", 11));
            }
            address_syntax(v[7], 15)?;
            decimal_syntax(v[8], 16)?;
            address_syntax(v[9], 17)?;
            decimal_syntax(v[10], 18)?;
        }
    }
    Ok(())
}
fn stamp(s: &str) -> Parsed<u32> {
    let b = s.as_bytes();
    time_syntax(s)?;
    let pair = |i: usize| u32::from(b[i] - 48) * 10 + u32::from(b[i + 1] - 48);
    let (h, m, s) = (pair(0), pair(3), pair(6));
    if h > 23 || m > 59 || s > 59 {
        return Err(("range", 3));
    }
    Ok(3600 * h + 60 * m + s)
}
fn interval(a: &str, b: &str) -> Parsed<Valid> {
    let (a, b) = (stamp(a)?, stamp(b)?);
    if a >= b {
        return Err(("range", 3));
    }
    Ok(Valid::Span(a, b))
}
fn port(s: &str, k: u8) -> Parsed<u16> {
    s.parse::<u16>()
        .ok()
        .filter(|v| *v != 0)
        .ok_or(("range", k))
}
fn ip(s: &str, k: u8) -> Parsed<[u8; 4]> {
    s.parse::<Ipv4Addr>()
        .map(|v| v.octets())
        .map_err(|_| ("range", k))
}
fn in_scope(yes: bool) -> Parsed<()> {
    if yes { Ok(()) } else { Err(("scope", 0)) }
}
pub fn validate(role: Role, v: &[&str]) -> Parsed<(Valid, NetworkFields)> {
    if v.len() != role.header().split(',').count()
        || v.iter()
            .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_graphic() && b != b'"'))
    {
        return Err(("syntax", 0));
    }
    if v.iter()
        .enumerate()
        .any(|(i, s)| s.contains('?') && !(role == Role::O1 && (2..5).contains(&i) && *s == "?"))
    {
        return Err(("syntax", 0));
    }
    syntax(role, v)?;
    use NetworkFields::{Listener, None, Observation};
    Ok(match role {
        Role::D1 => {
            let time = interval(v[5], v[6])?;
            in_scope(v[0] == "Orders" && v[2..5] == ["ADC1", "P", "L"])?;
            (time, None)
        }
        Role::I1 => {
            let time = interval(v[8], v[9])?;
            let port = port(v[5], 15)?;
            let vip = ip(v[6], 16)?;
            in_scope(v[..3] == ["ADC1", "P", "L"])?;
            (time, Listener { port, vip })
        }
        Role::F1 => {
            let time = stamp(v[3])?;
            in_scope(v[..3] == ["FW1", "W", "firewall"] && time == CONFIG)?;
            (Valid::Point(time), None)
        }
        Role::L1 => {
            let time = stamp(v[6])?;
            in_scope(v[..4] == ["ADC1", "P", "L", "Shop"] && time == CONFIG)?;
            (Valid::Point(time), None)
        }
        Role::W1 => {
            let time = interval(v[6], v[7])?;
            in_scope(v[..3] == ["ADC1", "P", "Shop"])?;
            (time, None)
        }
        Role::O1 => {
            let time = stamp(v[12])?;
            let bound = v[2] != "?";
            let src = ip(v[7], 15)?;
            let sport = port(v[8], 16)?;
            let dst = ip(v[9], 17)?;
            let dport = port(v[10], 18)?;
            in_scope(v[0] == "Obs1" && v[5] == "inbound" && v[6] == "W" && time == EVENT)?;
            if bound && v[2..5] != ["ADC1", "P", "L"] {
                return Err(("scope", 11));
            }
            (
                Valid::Point(time),
                Observation {
                    bound,
                    src,
                    sport,
                    dst,
                    dport,
                },
            )
        }
    })
}
