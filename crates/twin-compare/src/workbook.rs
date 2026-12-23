//! Inert, report-only XLSX interchange. Read accepts only the two-sheet
//! export dialect emitted here. A successful decode confers no authority,
//! integrity or identity. The caller compares every field to its case.

mod package;
mod sheet;
mod template;

#[cfg(test)]
mod tests;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_JSON_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_SHEET_BYTES: usize = 8 * 1024 * 1024;
pub const MAX_COLUMNS: usize = 64;
/// The header is separate from these data rows.
pub const MAX_ROWS: usize = 4096;
pub const MAX_CELL_UNITS: usize = 32_767;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workbook {
    pub sockets: Table,
    pub observations: Table,
}

/// Empty strings occupy explicit cells. Distinct empty, unknown and missing
/// states belong in caller-supplied fields, never inferred from a blank.
pub fn write(data: &Workbook) -> Result<Vec<u8>> {
    validate(data)?;
    package::encode(data)
}

/// Returns untrusted report data. An edited or re-saved file with unsupported
/// structures is rejected, even if a desktop viewer can display it.
pub fn read(bytes: &[u8]) -> Result<Workbook> {
    ensure!(bytes.len() <= MAX_FILE_BYTES, "XLSX exceeds 4 MiB");
    let data = package::decode(bytes)?;
    validate(&data)?;
    Ok(data)
}

fn validate(data: &Workbook) -> Result<()> {
    let mut remaining_text = MAX_JSON_BYTES;
    for table in [&data.sockets, &data.observations] {
        let count = table.columns.len();
        ensure!((1..=MAX_COLUMNS).contains(&count), "Expected 1–64 columns");
        ensure!(table.rows.len() <= MAX_ROWS, "More than 4096 data rows");
        for row in std::iter::once(&table.columns).chain(&table.rows) {
            ensure!(row.len() == count, "Missing or extra cell");
            for text in row {
                remaining_text = remaining_text
                    .checked_sub(text.len())
                    .context("Normalized workbook exceeds 4 MiB")?;
                validate_text(text)?;
            }
        }
        let mut labels = BTreeSet::new();
        for label in &table.columns {
            ensure!(
                !label.trim().is_empty() && labels.insert(label),
                "Missing or duplicate column label"
            );
        }
    }
    // Count the actual wire representation, including escaping and structure,
    // without allocating the potentially larger rejected JSON document.
    struct Budget(usize);
    impl std::io::Write for Budget {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_sub(bytes.len())
                .ok_or_else(|| std::io::Error::other("Normalized workbook exceeds 4 MiB"))?;
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    serde_json::to_writer(Budget(MAX_JSON_BYTES), data)?;
    Ok(())
}

fn validate_text(text: &str) -> Result<()> {
    ensure!(
        text.len() <= MAX_CELL_UNITS * 3 && text.encode_utf16().count() <= MAX_CELL_UNITS,
        "Cell exceeds 32767 UTF-16 units"
    );
    ensure!(
        text.chars().all(
            |ch| matches!(ch, '\t' | '\n' | '\r' | ' '..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
        ),
        "Invalid XML text"
    );
    Ok(())
}
