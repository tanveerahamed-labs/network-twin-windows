//! The Orders parser. In production of this local build its only entry point
//! is a capability-free wasm32 module. No filesystem or device interface.
#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;
use twin_core::*;

fn decode_row(role: Role, v: &[&str]) -> columns::Parsed<(Valid, Fact)> {
    use columns::NetworkFields as Network;
    let (time, network) = columns::validate(role, v)?;
    let fact = match (role, network) {
        (Role::D1, Network::None) => Fact::Owner { owner: v[1].into() },
        (Role::F1, Network::None) => Fact::Firewall,
        (Role::L1, Network::None) => Fact::Member(Member {
            native: v[4].into(),
            instance: v[5].into(),
        }),
        (Role::W1, Network::None) => Fact::Binding {
            member: Member {
                native: v[3].into(),
                instance: v[4].into(),
            },
            workload: v[5].into(),
        },
        (Role::I1, Network::Listener { port, vip }) => Fact::Listener {
            dns: v[3].into(),
            protocol: v[4].into(),
            port,
            vip,
            realm: v[7].into(),
        },
        (
            Role::O1,
            Network::Observation {
                bound,
                src,
                sport,
                dst,
                dport,
            },
        ) => Fact::Frontend {
            event: v[1].into(),
            bound,
            realm: v[6].into(),
            src,
            sport,
            dst,
            dport,
            protocol: v[11].into(),
        },
        _ => return Err(("syntax", 0)),
    };
    Ok((time, fact))
}
fn decode(role: Role, bytes: &[u8], total: &mut usize) -> Result<Sheet> {
    ensure!(bytes.len() <= MAX_BYTES, "{role}: source too large");
    ensure!(bytes.is_ascii(), "{role}: ASCII training alphabet only");
    ensure!(bytes.ends_with(b"\n"), "{role}: expected a terminal LF");
    let data = std::str::from_utf8(bytes)?;
    let mut sheet = Sheet {
        role,
        sha256: digest(bytes),
        bytes: bytes.len(),
        unbound: None,
        lines: vec![],
        rows: vec![],
        diagnostics: vec![],
        counts: Counts::default(),
    };
    let mut seen = BTreeSet::new();
    let mut pos = 0;
    let mut crlf = false;
    for (j, full) in data.split_inclusive('\n').enumerate() {
        let lf = &full[..full.len() - 1];
        if j == 0 {
            crlf = lf.ends_with('\r')
        }
        ensure!(
            lf.ends_with('\r') == crlf,
            "{role}: mixed line endings at line {}",
            j + 1
        );
        let s = lf.strip_suffix('\r').unwrap_or(lf);
        ensure!(!s.contains('\r'), "{role}: invalid carriage return");
        ensure!(
            s.len() <= MAX_LINE,
            "{role}: physical line exceeds 4096 bytes"
        );
        let start = pos;
        pos += full.len();
        if j == 0 {
            ensure!(
                s.split(',').all(|v| v.len() <= MAX_CELL),
                "{role}: header cell exceeds 512 bytes"
            );
            if s != role.header() {
                sheet.unbound = Some("unrecognized header or mismatched role".into());
            }
            continue;
        }
        *total += 1;
        ensure!(*total <= MAX_ROWS, "combined row limit exceeded");
        let ordinal = j as u32;
        sheet.counts.received += 1;
        let width = role.header().split(',').count();
        let mut fields = Vec::with_capacity(width);
        let mut cells = Vec::with_capacity(width);
        let mut local = start;
        for c in s.split(',') {
            ensure!(
                c.len() <= MAX_CELL,
                "{role}: cell exceeds 512 bytes at row {j}"
            );
            if fields.len() <= width {
                fields.push(c);
                cells.push(Span {
                    start: local as u32,
                    end: (local + c.len()) as u32,
                });
            }
            local += c.len() + 1;
        }
        // Preserve at most the declared width and one excess token. The full
        // physical range is always retained, including for an over-wide row.
        sheet.lines.push(Locator {
            line: Span {
                start: start as u32,
                end: (start + s.len()) as u32,
            },
            cells,
        });
        if sheet.unbound.is_some() {
            sheet.counts.rejected += 1;
            sheet
                .diagnostics
                .push(Diagnostic::new(ordinal, 0, "syntax"));
            continue;
        }
        match decode_row(role, &fields) {
            Err((reason, key)) => {
                sheet.counts.rejected += 1;
                sheet
                    .diagnostics
                    .push(Diagnostic::new(ordinal, key, reason));
            }
            Ok((time, fact)) => {
                if !seen.insert((time, fact.clone())) {
                    sheet.counts.duplicates += 1;
                    sheet
                        .diagnostics
                        .push(Diagnostic::new(ordinal, 0, "duplicate"));
                    continue;
                }
                if matches!(fact, Fact::Frontend { bound: false, .. }) {
                    sheet
                        .diagnostics
                        .push(Diagnostic::new(ordinal, 11, "unbound"));
                }
                sheet.counts.admitted += 1;
                sheet.rows.push(Row {
                    ordinal,
                    time,
                    fact,
                });
            }
        }
    }
    drop(seen);
    sheet.counts.distinct = sheet
        .rows
        .iter()
        .map(|r| r.fact.subject())
        .collect::<BTreeSet<_>>()
        .len() as u32;
    Ok(sheet)
}
pub fn read(mut buf: &[u8]) -> Result<Inputs> {
    ensure!(
        buf.len() <= MAX_BYTES + PROTOCOL.len() + 24,
        "total size limit exceeded"
    );
    buf = buf
        .strip_prefix(PROTOCOL.as_bytes())
        .context("worker protocol mismatch")?;
    let mut result = Inputs::new();
    let mut total = 0;
    for role in Role::ALL {
        let len = u32::from_be_bytes(buf.get(..4).context("truncated input length")?.try_into()?);
        buf = &buf[4..];
        if len == u32::MAX {
            continue;
        }
        let data = buf.get(..len as usize).context("truncated role")?;
        result.insert(role, decode(role, data, &mut total)?);
        buf = &buf[len as usize..];
    }
    ensure!(
        buf.is_empty() && !result.is_empty(),
        "empty packet or trailing bytes"
    );
    Ok(result)
}
/// Inert unbound text. The only product of this guest path is a locator
/// index. There is no format detection or interpretation as network facts.
pub fn unbound(data: &[u8]) -> Result<TextReceipt> {
    ensure!(
        !data.is_empty() && data.len() <= 8 * 1024 * 1024,
        "text size outside local preview"
    );
    let text = std::str::from_utf8(data)?;
    let mut lines = Vec::new();
    let mut pos = 0;
    for record in text.split_inclusive('\n') {
        let line = if let Some(end) = record.strip_suffix('\n') {
            end.strip_suffix('\r').unwrap_or(end)
        } else {
            record
        };
        ensure!(
            line.len() <= MAX_LINE && lines.len() < MAX_ROWS,
            "unbound text limit"
        );
        ensure!(
            !line.chars().any(|ch| ch.is_control() && ch != '\t'),
            "binary or control content"
        );
        lines.push(Span {
            start: pos as u32,
            end: (pos + line.len()) as u32,
        });
        pos += record.len();
    }
    ensure!(pos == data.len(), "unaccounted bytes");
    Ok(TextReceipt {
        bytes: data.len(),
        sha256: digest(data),
        lines,
    })
}
#[cfg(target_arch = "wasm32")]
mod abi {
    use super::*;
    use std::cell::RefCell;
    thread_local! {
     static BUFFER:RefCell<Vec<u8>>=const {RefCell::new(Vec::new())};
    }
    // These exports live only in this one-use Wasm image. Addresses are offsets
    // into guest memory. Rust code never dereferences a caller-supplied pointer.
    #[unsafe(no_mangle)]
    pub extern "C" fn stage(len: u32) -> u32 {
        if len as usize > MAX_BYTES + PROTOCOL.len() + 24 {
            return 0;
        }
        BUFFER.with(|b| {
            let mut slot = b.borrow_mut();
            slot.resize(len as usize, 0);
            slot.as_ptr() as u32
        })
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn parse_frame() -> u32 {
        BUFFER.with(|b| {
            let mut slot = b.borrow_mut();
            let encoded = if slot.starts_with(twin_explain::S2_PROTOCOL)
                || slot.starts_with(twin_explain::OBS_PROTOCOL)
            {
                let (is_observation, raw) =
                    if let Some(raw) = slot.strip_prefix(twin_explain::S2_PROTOCOL) {
                        (false, raw)
                    } else {
                        (true, &slot[twin_explain::OBS_PROTOCOL.len()..])
                    };
                let reply = twin_explain::receive(raw, is_observation)
                    .map_err(|_| "Invalid or unsupported synthetic records".to_owned());
                postcard::to_allocvec(&reply).ok()
            } else if let Some(raw) = slot.strip_prefix(TEXT_PROTOCOL.as_bytes()) {
                serde_json::to_vec(&TextReply {
                    protocol: TEXT_PROTOCOL.into(),
                    result: unbound(raw).map_err(|e| e.to_string()),
                })
                .ok()
            } else {
                postcard::to_allocvec(&WorkerReply {
                    protocol: PROTOCOL.into(),
                    result: read(&slot).map_err(|e| e.to_string()),
                })
                .ok()
            };
            let Some(v) = encoded else {
                return 0;
            };
            if v.len() > REPLY_LIMIT {
                return 0;
            }
            *slot = v;
            slot.len() as u32
        })
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn response_ptr() -> u32 {
        BUFFER.with(|b| b.borrow().as_ptr() as u32)
    }
}
