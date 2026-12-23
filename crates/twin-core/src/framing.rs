//! Internal boundary between the disposable interpreter host and its one-use
//! reader. Only framing is shared. CSV parsing remains inside the guest.
//! The outer application independently checks every digest against its input.
use super::{MAX_BYTES, PROTOCOL, Role, digest};
use anyhow::{Context, Result, ensure};

pub const BINDING_EXPORT: &str = "orders_role_bindings_v1";
const HEADER: usize = 8;
const WIDTH: usize = HEADER + 64;
const COMPLETE: u8 = 1 << 7;
const _: () = assert!(Role::ALL.len() <= 7);
pub type Bindings = [u8; 1 + WIDTH * Role::ALL.len()];

/// Visit in protocol order. Decode each complete body before inspecting the
/// next length, so an invalid CSV still wins over a later truncated frame.
pub fn visit(buf: &[u8], mut body: impl FnMut(Role, usize, &[u8]) -> Result<()>) -> Result<u8> {
    ensure!(
        buf.len() <= MAX_BYTES + PROTOCOL.len() + 24,
        "total size limit exceeded"
    );
    let mut rest = buf
        .strip_prefix(PROTOCOL.as_bytes())
        .context("worker protocol mismatch")?;
    let mut present = 0u8;
    for role in Role::ALL {
        let len = u32::from_be_bytes(
            rest.get(..4)
                .context("truncated input length")?
                .try_into()?,
        );
        rest = &rest[4..];
        if len == u32::MAX {
            continue;
        }
        let data = rest.get(..len as usize).context("truncated role")?;
        body(role, buf.len() - rest.len(), data)?;
        present |= 1 << role as u8;
        rest = &rest[data.len()..];
    }
    ensure!(
        rest.is_empty() && present != 0,
        "empty packet or trailing bytes"
    );
    Ok(present)
}

fn slot(role: Role) -> std::ops::Range<usize> {
    let start = 1 + role as usize * WIDTH;
    start..start + WIDTH
}

/// Only the pinned worker constructs this table, directly from the verified
/// guest memory. There is no digest field in the input channel. Complete
/// prefix entries survive a framing error for exact first-error diagnostics.
pub fn bind_staged(buf: &[u8]) -> Bindings {
    let mut table = [0; size_of::<Bindings>()];
    let outcome = visit(buf, |role, start, raw| {
        let entry = &mut table[slot(role)];
        // The 32 MiB framing limit places both values comfortably below u32::MAX.
        entry[..4].copy_from_slice(&(start as u32).to_be_bytes());
        entry[4..HEADER].copy_from_slice(&(raw.len() as u32).to_be_bytes());
        entry[HEADER..].copy_from_slice(digest(raw).as_bytes());
        table[0] |= 1 << role as u8;
        Ok(())
    });
    if outcome.is_ok() {
        table[0] |= COMPLETE;
    }
    table
}

pub fn identity(table: &Bindings, role: Role, start: usize, len: usize) -> Result<String> {
    let entry = &table[slot(role)];
    ensure!(
        table[0] & (1 << role as u8) != 0
            && start == u32::from_be_bytes(entry[..4].try_into()?) as usize
            && len == u32::from_be_bytes(entry[4..HEADER].try_into()?) as usize
            && entry[HEADER..]
                .iter()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')),
        "worker role binding differs"
    );
    Ok(std::str::from_utf8(&entry[HEADER..])?.to_owned())
}

pub fn finish(table: &Bindings, present: u8) -> Result<()> {
    ensure!(
        table[0] == (COMPLETE | present)
            && present != 0
            && Role::ALL.iter().all(|&role| {
                present & (1 << role as u8) != 0 || table[slot(role)].iter().all(|&v| v == 0)
            }),
        "incomplete worker role bindings"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Sources, frame};

    #[test]
    fn all_slot_subsets_keep_exact_offsets_and_distinguish_empty_from_absent() {
        for mask in 1..64u8 {
            let mut files = Sources::new();
            for r in Role::ALL {
                if mask & (1 << r as u8) != 0 {
                    let raw = if r == Role::I1 {
                        Vec::new()
                    } else {
                        format!("{}\r\nbad\r\n", r.header()).into_bytes()
                    };
                    files.insert(r, raw);
                }
            }
            let bytes = frame(&files).unwrap();
            let table = bind_staged(&bytes);
            let mut position = PROTOCOL.len();
            for role in Role::ALL {
                position += 4;
                if let Some(raw) = files.get(&role) {
                    assert_eq!(
                        identity(&table, role, position, raw.len()).unwrap(),
                        digest(raw)
                    );
                    assert!(identity(&table, role, position + 1, raw.len()).is_err());
                    assert!(identity(&table, role, position, raw.len() + 1).is_err());
                    position += raw.len();
                } else {
                    assert!(identity(&table, role, position, 0).is_err());
                    let mut wrong = table;
                    wrong[slot(role).start] = 1;
                    assert!(finish(&wrong, mask).is_err());
                }
            }
            assert_eq!(position, bytes.len());
            finish(&table, mask).unwrap();
            let mut unfinished = table;
            unfinished[0] &= !COMPLETE;
            assert!(finish(&unfinished, mask).is_err());
            assert!(finish(&table, mask ^ 1).is_err());
        }
    }

    #[test]
    fn structural_damage_never_makes_a_complete_table() {
        let files = Sources::from([(Role::D1, b"a,b\n".to_vec()), (Role::W1, b"x,y\n".to_vec())]);
        let mut bytes = frame(&files).unwrap();
        for end in 0..bytes.len() {
            let sample = &bytes[..end];
            assert!(visit(sample, |_, _, _| Ok(())).is_err());
            assert_eq!(bind_staged(sample)[0] & COMPLETE, 0);
        }
        bytes.push(1);
        assert_eq!(bind_staged(&bytes)[0] & COMPLETE, 0);
        let mut all_missing = PROTOCOL.as_bytes().to_vec();
        all_missing.extend([255; 24]);
        assert!(finish(&bind_staged(&all_missing), 0).is_err());
    }
}
