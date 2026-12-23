//! The Orders parser. In production of this local build its only entry point
//! is a capability-free wasm32 module. No filesystem or device interface.
#![cfg_attr(not(target_arch = "wasm32"), forbid(unsafe_code))]
use anyhow::{Result, ensure};
use twin_core::*;

#[cfg(test)]
mod decode_tests;

mod scan;

fn decode_row(role: Role, v: &[&str]) -> columns::Parsed<(Valid, Fact)> {
    typed_row(role, v, columns::validate(role, v)?)
}

fn typed_row(
    role: Role,
    v: &[&str],
    (time, network): (Valid, columns::NetworkFields),
) -> columns::Parsed<(Valid, Fact)> {
    use columns::NetworkFields as Network;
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

// If subjects increase strictly, the input itself proves both uniqueness and
// distinctness. On disorder use borrowed typed keys. A hash only selects a
// bucket. Exact equality decides admission. No set is iterated to emit output.
fn finish_rows(sheet: &mut Sheet, increasing: bool) {
    if increasing {
        sheet.counts.distinct = sheet.counts.admitted;
        return;
    }
    use std::{collections::HashSet, hash::BuildHasherDefault};
    type Seen<K> = HashSet<K, BuildHasherDefault<std::hash::DefaultHasher>>;

    let mut seen = Seen::with_capacity_and_hasher(sheet.rows.len(), Default::default());
    let mut repeated = vec![false; sheet.lines.len()];
    for row in &sheet.rows {
        if !seen.insert((row.time, &row.fact)) {
            repeated[row.ordinal as usize - 1] = true;
        }
    }
    // Remove later admissions without changing any physical line or ordinal.
    sheet.counts.duplicates = sheet.counts.admitted - seen.len() as u32;
    drop(seen);
    if sheet.counts.duplicates != 0 {
        sheet.rows.retain(|row| !repeated[row.ordinal as usize - 1]);
        sheet.counts.admitted = sheet.rows.len() as u32;
        // A repeated unbound event is diagnosed only as a duplicate.
        sheet
            .diagnostics
            .retain(|d| !repeated[d.ordinal as usize - 1]);
        for (position, duplicate) in repeated.into_iter().enumerate() {
            if duplicate {
                sheet
                    .diagnostics
                    .push(Diagnostic::new(position as u32 + 1, 0, "duplicate"));
            }
        }
        sheet.diagnostics.sort_unstable_by_key(|d| d.ordinal);
    }
    let mut subjects = Seen::with_capacity_and_hasher(sheet.rows.len(), Default::default());
    for row in &sheet.rows {
        subjects.insert(row.fact.subject());
    }
    sheet.counts.distinct = subjects.len() as u32;
}

#[cfg(test)]
fn decode(role: Role, bytes: &[u8], total: &mut usize) -> Result<Sheet> {
    decode_bound(role, bytes, total, digest(bytes))
}

fn decode_bound(role: Role, bytes: &[u8], total: &mut usize, sha256: String) -> Result<Sheet> {
    ensure!(bytes.len() <= MAX_BYTES, "{role}: source too large");
    ensure!(bytes.is_ascii(), "{role}: ASCII training alphabet only");
    ensure!(bytes.ends_with(b"\n"), "{role}: expected a terminal LF");
    let data = std::str::from_utf8(bytes)?;
    let mut sheet = Sheet {
        role,
        sha256,
        bytes: bytes.len(),
        unbound: None,
        lines: vec![],
        rows: vec![],
        diagnostics: vec![],
        counts: Counts::default(),
    };
    let width = role.header().split(',').count();
    let mut fields = Vec::with_capacity(width + 1);
    let mut increasing = true;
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
        // A plain row proves the absence of embedded CR as well as its
        // complete field boundaries. Misses take the original error order.
        let plain = j != 0
            && s.len() <= MAX_LINE
            && sheet.unbound.is_none()
            && scan::plain(s, width, &mut fields);
        ensure!(
            plain || !s.contains('\r'),
            "{role}: invalid carriage return"
        );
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
        if !plain {
            fields.clear();
            for c in s.split(',') {
                ensure!(
                    c.len() <= MAX_CELL,
                    "{role}: cell exceeds 512 bytes at row {j}"
                );
                if fields.len() <= width {
                    fields.push(c);
                }
            }
        }
        let mut cells = Vec::with_capacity(fields.len());
        let mut local = start;
        for c in &fields {
            cells.push(Span {
                start: local as u32,
                end: (local + c.len()) as u32,
            });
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
        let decision = if plain
            && role == Role::O1
            && let Some(parsed) = scan::observation(&fields)
        {
            typed_row(role, &fields, parsed)
        } else {
            decode_row(role, &fields)
        };
        match decision {
            Err((reason, key)) => {
                sheet.counts.rejected += 1;
                sheet
                    .diagnostics
                    .push(Diagnostic::new(ordinal, key, reason));
            }
            Ok((time, fact)) => {
                let unbound = matches!(fact, Fact::Frontend { bound: false, .. });
                if increasing && let Some(last) = sheet.rows.last() {
                    increasing = last.fact.subject() < fact.subject();
                }
                sheet.rows.push(Row {
                    time,
                    fact,
                    ordinal,
                });
                if unbound {
                    sheet
                        .diagnostics
                        .push(Diagnostic::new(ordinal, 11, "unbound"));
                }
                sheet.counts.admitted += 1;
            }
        }
    }
    finish_rows(&mut sheet, increasing);
    Ok(sheet)
}

/// Direct library callers have no external digest authority.
pub fn read(buf: &[u8]) -> Result<Inputs> {
    read_frame(buf, None)
}

fn read_frame(buf: &[u8], table: Option<&framing::Bindings>) -> Result<Inputs> {
    let mut result = Inputs::new();
    let mut total = 0;
    let present = framing::visit(buf, |role, start, raw| {
        let id = match table {
            Some(bindings) => framing::identity(bindings, role, start, raw.len())?,
            None => digest(raw),
        };
        result.insert(role, decode_bound(role, raw, &mut total, id)?);
        Ok(())
    })?;
    if let Some(bindings) = table {
        framing::finish(bindings, present)?;
    }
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
// The Orders reply owns its facts, classifications and offsets. Once it is
// complete the one-use guest can recycle its input allocation. Reserve while
// the frame is still the most recent allocation. This is a capacity hint,
// never an acceptance bound. The ordinary encoder handles larger replies.
#[cfg(test)]
fn encode_orders(slot: &mut Vec<u8>) -> Option<Vec<u8>> {
    let table = framing::bind_staged(slot);
    encode_bound(slot, &table)
}

#[cfg(any(test, target_arch = "wasm32"))]
fn encode_bound(slot: &mut Vec<u8>, table: &framing::Bindings) -> Option<Vec<u8>> {
    const EXTRA_PER_ROW: usize = 128;
    let extra = slot.len().min(MAX_ROWS * EXTRA_PER_ROW);
    let reuse = slot.starts_with(PROTOCOL.as_bytes()) && slot.try_reserve_exact(extra).is_ok();
    let reply = WorkerReply {
        protocol: PROTOCOL.into(),
        result: read_frame(slot, Some(table)).map_err(|e| e.to_string()),
    };
    if reuse && reply.result.is_ok() {
        slot.resize(slot.len() + extra, 0);
        match postcard::to_slice(&reply, slot) {
            Ok(bytes) => {
                let used = bytes.len();
                slot.truncate(used);
                return Some(std::mem::take(slot));
            }
            Err(postcard::Error::SerializeBufferFull) => {}
            Err(_) => return None,
        }
    }
    postcard::to_allocvec(&reply).ok()
}

#[cfg(target_arch = "wasm32")]
mod abi {
    use super::*;
    use std::cell::RefCell;
    thread_local! {
     static BUFFER:RefCell<Vec<u8>>=const {RefCell::new(Vec::new())};
     static BINDINGS:RefCell<framing::Bindings>=const {RefCell::new([0; size_of::<framing::Bindings>()])};
    }
    // The worker writes a fixed table of offsets, lengths and per-role
    // digests only after the frame and both memory ranges are checked.
    #[unsafe(no_mangle)]
    pub extern "C" fn orders_role_bindings_v1() -> u32 {
        BINDINGS.with(|b| b.borrow_mut().as_mut_ptr() as u32)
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
            let encoded = if let Some(frame) = slot.strip_prefix(twin_compare::intake::PREFIX) {
                let (&kind, raw) = match frame.split_first() {
                    Some(v) => v,
                    None => return 0,
                };
                let reply = twin_compare::intake::receive(kind, raw).map_err(|_| {
                    "S3 input unavailable or outside the supported profile".to_owned()
                });
                postcard::to_allocvec(&reply).ok()
            } else if slot.starts_with(twin_explain::S2_PROTOCOL)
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
                BINDINGS.with(|table| encode_bound(&mut slot, &table.borrow()))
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
