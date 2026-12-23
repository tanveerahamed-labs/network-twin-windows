//! The worker returns a typed normal form only. No evaluation or UI work
//! takes place in the reader. Files supplied to a saved case stay immutable.
use super::{case, handoff, query, waves, workbook};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
pub const PREFIX: &[u8] = b"ntwin-s3-review/1\0";
pub const SHEET: u8 = 1;
pub const QUESTION: u8 = 2;
pub const MEASUREMENTS: u8 = 3;
pub const CURSOR: u8 = 4;
pub const REPORT: u8 = 5;
pub const WORKSPACE: u8 = 6;
pub const ASSETS: u8 = 7;
pub const MAX: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Intake {
    pub source: String,
    pub normal: Vec<u8>,
}

pub fn receive(kind: u8, bytes: &[u8]) -> Result<Intake> {
    ensure!((1..=MAX).contains(&bytes.len()), "S3 input limit");
    let normal = match kind {
        SHEET => serde_json::to_vec(&workbook::read(bytes)?)?,
        QUESTION => serde_json::to_vec(&case::Document::parse(bytes)?)?,
        MEASUREMENTS => {
            ensure!(bytes.len() <= case::INPUT_LIMIT, "evidence input limit");
            let records: waves::Input = serde_json::from_slice(bytes)?;
            case::shape(&serde_json::to_value(&records)?, 0)?;
            serde_json::to_vec(&records)?
        }
        CURSOR => {
            ensure!(bytes.len() <= 4096, "page token limit");
            let cursor: query::Cursor = serde_json::from_slice(bytes)?;
            serde_json::to_vec(&cursor)?
        }
        REPORT => serde_json::to_vec(&serde_json::from_slice::<handoff::Report>(bytes)?)?,
        WORKSPACE => {
            ensure!(bytes.len() <= case::INPUT_LIMIT, "workspace input limit");
            let document: crate::workspace::Document = serde_json::from_slice(bytes)?;
            document.check()?;
            serde_json::to_vec(&document)?
        }
        ASSETS => serde_json::to_vec(&crate::asset_book::read(bytes)?)?,
        _ => anyhow::bail!("unsupported S3 document kind"),
    };
    ensure!(normal.len() <= MAX, "normalized input outside limits");
    Ok(Intake {
        source: hex::encode(Sha256::digest(bytes)),
        normal,
    })
}
