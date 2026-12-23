//! S2 synthetic explanation domain. No file, framework or network access.
#![forbid(unsafe_code)]
use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub mod assessment;
pub mod capacity;
pub mod case;
pub mod schedule;
pub fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"-_.".contains(&x))
}
pub mod cohort;
pub mod direct;
pub mod flow;
pub mod history;
pub mod linkage;
pub mod restore;
pub mod service;
pub mod worlds;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Clear,
    Block,
    Hold,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Block => "Block",
            Self::Hold => "Hold",
        }
    }
    /// A known failed requirement dominates unrelated uncertainty.
    pub fn all(outcomes: impl IntoIterator<Item = Self>) -> Self {
        let mut seen = false;
        let mut open = false;
        for item in outcomes {
            if item == Self::Block {
                return Self::Block;
            }
            open |= item == Self::Hold;
            seen = true;
        }
        if !seen || open {
            Self::Hold
        } else {
            Self::Clear
        }
    }
    /// A statement about an installed, but partly observed, world must
    /// have the same truth value in every admitted completion.
    pub fn across(outcomes: impl IntoIterator<Item = Self>) -> Self {
        let mut it = outcomes.into_iter();
        let Some(first) = it.next() else {
            return Self::Hold;
        };
        if it.all(|v| v == first) {
            first
        } else {
            Self::Hold
        }
    }
}
pub fn fingerprint(value: &impl Serialize) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(value)?)))
}

// The sandbox parses bounded synthetic JSON and returns normalized typed
// input only. It never receives a reference answer or an expected grade.
pub const S2_PROTOCOL: &[u8] = b"ntwin-s2-case/1\0";
pub const OBS_PROTOCOL: &[u8] = b"ntwin-s2-observations/1\0";
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Intake {
    pub source: String,
    pub data: Vec<u8>,
}
pub fn receive(bytes: &[u8], observation: bool) -> anyhow::Result<Intake> {
    anyhow::ensure!((1..=case::BOUND).contains(&bytes.len()), "input limit");
    let normal = if observation {
        let d: assessment::Evidence = serde_json::from_slice(bytes)?;
        d.bounds()?;
        serde_json::to_vec(&d)?
    } else {
        serde_json::to_vec(&case::Document::parse(bytes)?)?
    };
    anyhow::ensure!(normal.len() <= case::BOUND, "normalized input limit");
    Ok(Intake {
        source: hex::encode(Sha256::digest(bytes)),
        data: normal,
    })
}
