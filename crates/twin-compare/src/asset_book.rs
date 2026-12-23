//! One visible Assets worksheet for synthetic, read-only lookups. The first row
//! is A=name, B=site, C=asset_id. Supply a name or asset ID on every data row.
//! Missing and explicitly empty cells supply no constraint. Each supplied text
//! key must agree exactly. The format describes presentation only.
//!
//! Use ordinary openpyxl inline strings, e.g. append ["edge-01", None, None].
//! Supported number formats are General, @ (text) and 0000. A numeric 12 with
//! 0000 displays 0012 but supplies no authoritative textual ID. No inference,
//! edits or writeback. This dialect is separate from the physical port report.

mod package;
mod profile;
#[cfg(test)]
mod tests;
mod xml;

use crate::{fingerprint, valid_id};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use profile::{CASES, example};

pub const MAX_ROWS: usize = 256;
pub const MAX_DEVICES: usize = 128;
const POLICY: &str = "Require one device satisfying every supplied text key exactly, including case and leading zeros. No numeric conversion or matching by display. Blank cells impose no restriction.";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub devices: Vec<Device>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    /// Immutable inventory identity, distinct from the textual asset label.
    pub id: String,
    pub name: String,
    pub site: String,
    pub asset_id: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoredType {
    Missing,
    Blank,
    Text,
    Number,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    pub stored_type: StoredType,
    /// Literal text or the original decimal token. Never derived from display.
    pub data: String,
    /// Logical formatted value before layout. Column clipping, font colors
    /// and viewer-specific rendering are outside this comparison.
    pub displayed: String,
    pub number_format: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    /// One-based physical worksheet row. Columns A, B and C are fixed.
    pub row: u32,
    pub name: Cell,
    pub site: Cell,
    pub asset_id: Cell,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workbook {
    /// Fingerprint of the exact ZIP input. The intake caller binds the bytes.
    pub source_sha256: String,
    pub rows: Vec<Row>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Exact,
    Ambiguous,
    NoMatch,
    Withheld,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lookup {
    pub row: u32,
    pub name: Cell,
    pub site: Cell,
    pub asset_id: Cell,
    pub verdict: Verdict,
    pub matched_id: Option<String>,
    pub candidate_ids: Vec<String>,
    pub reason: String,
    pub unknown: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub source_sha256: String,
    /// Fingerprint of the inventory JSON in immutable-ID order.
    pub inventory_sha256: String,
    pub sheet: String,
    pub policy: String,
    pub rows: Vec<Lookup>,
}

// Reject Excel escape tokens rather than make an ambiguous literal assertion.
fn key(value: &str) -> bool {
    valid_id(value)
        && !value.as_bytes().windows(7).any(|w| {
            w[0] == b'_'
                && matches!(w[1], b'x' | b'X')
                && w[6] == b'_'
                && w[2..6].iter().all(u8::is_ascii_hexdigit)
        })
}

impl Cell {
    fn new(stored_type: StoredType, data: &str, format: &str) -> Result<Self> {
        use StoredType::*;
        ensure!(
            if stored_type == Missing {
                format.is_empty()
            } else {
                matches!(format, "General" | "@" | "0000")
            },
            "unsupported number format"
        );
        let displayed = match stored_type {
            Missing | Blank => {
                ensure!(data.is_empty(), "unexpected blank cell value");
                String::new()
            }
            Text => {
                ensure!(key(data), "expected a 1-64 byte literal identifier");
                data.to_owned()
            }
            Number => {
                ensure!(
                    format != "@"
                        && (1..=9).contains(&data.len())
                        && data.bytes().all(|b| b.is_ascii_digit()),
                    "expected unsigned integer with up to nine digits"
                );
                let n = data.parse::<u32>()?;
                if format == "0000" {
                    format!("{n:04}")
                } else {
                    n.to_string()
                }
            }
        };
        Ok(Self {
            stored_type,
            data: data.into(),
            displayed,
            number_format: format.into(),
        })
    }
}

impl Row {
    fn check(&self) -> Result<()> {
        for cell in [&self.name, &self.site, &self.asset_id] {
            ensure!(
                *cell == Cell::new(cell.stored_type, &cell.data, &cell.number_format)?,
                "inconsistent cell presentation on row {}",
                self.row
            );
        }
        ensure!(
            !self.name.data.is_empty() || !self.asset_id.data.is_empty(),
            "row {} needs a name or asset_id",
            self.row
        );
        Ok(())
    }

    fn lookup(&self, devices: &[Device]) -> Lookup {
        let numeric = [&self.name, &self.site, &self.asset_id]
            .iter()
            .any(|c| c.stored_type == StoredType::Number);
        let mut candidate_ids = Vec::new();
        if !numeric {
            for device in devices {
                if [
                    (&self.name, &device.name),
                    (&self.site, &device.site),
                    (&self.asset_id, &device.asset_id),
                ]
                .into_iter()
                .all(|(cell, value)| cell.data.is_empty() || &cell.data == value)
                {
                    candidate_ids.push(device.id.clone());
                }
            }
        }
        let (verdict, reason, unknown) = match candidate_ids.len() {
            _ if numeric => (
                Verdict::Withheld,
                "Numeric key. No authorized conversion to a text identifier.",
                Some("The intended text and any original leading zeros are unknown."),
            ),
            0 => (
                Verdict::NoMatch,
                "No device in this inventory satisfies every supplied text key.",
                Some("The intended device is unknown outside this exact lookup."),
            ),
            1 => (
                Verdict::Exact,
                "Exactly one inventory device satisfies every supplied text key.",
                None,
            ),
            _ => (
                Verdict::Ambiguous,
                "More than one inventory device satisfies the supplied text keys.",
                Some(
                    "The author's intended device is unknown. Supply a distinguishing site or textual asset ID.",
                ),
            ),
        };
        Lookup {
            row: self.row,
            name: self.name.clone(),
            site: self.site.clone(),
            asset_id: self.asset_id.clone(),
            verdict,
            matched_id: if verdict == Verdict::Exact {
                candidate_ids.first().cloned()
            } else {
                None
            },
            candidate_ids,
            reason: reason.into(),
            unknown: unknown.map(str::to_owned),
        }
    }
}

/// Parse only data and its provenance. No inventory or expected verdict is
/// available to the bounded workbook reader.
pub fn read(bytes: &[u8]) -> Result<Workbook> {
    let parts = package::unpack(bytes)?;
    let rows = profile::read(&parts)?;
    Ok(Workbook {
        source_sha256: hex::encode(Sha256::digest(bytes)),
        rows,
    })
}

pub fn evaluate(input: &Input, book: &Workbook) -> Result<Report> {
    ensure!(
        (1..=MAX_DEVICES).contains(&input.devices.len()),
        "expected 1-128 devices"
    );
    for d in &input.devices {
        ensure!(
            valid_id(&d.id) && key(&d.name) && key(&d.site) && key(&d.asset_id),
            "invalid device or inventory key"
        );
    }
    let mut inventory = input.clone();
    inventory.devices.sort_unstable_by(|a, b| a.id.cmp(&b.id));
    ensure!(
        inventory.devices.windows(2).all(|w| w[0].id != w[1].id),
        "duplicate immutable device ID"
    );
    ensure!(
        book.source_sha256.len() == 64
            && book
                .source_sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "invalid workbook digest"
    );
    ensure!(
        (1..=MAX_ROWS).contains(&book.rows.len()),
        "expected 1-256 data rows"
    );
    let mut rows = Vec::with_capacity(book.rows.len());
    for (i, row) in book.rows.iter().enumerate() {
        ensure!(row.row == i as u32 + 2, "noncontiguous worksheet rows");
        row.check()?;
        rows.push(row.lookup(&inventory.devices));
    }
    Ok(Report {
        source_sha256: book.source_sha256.clone(),
        inventory_sha256: fingerprint(&inventory)?,
        sheet: "Assets".into(),
        policy: POLICY.into(),
        rows,
    })
}
