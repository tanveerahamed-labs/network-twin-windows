//! Shared vocabulary for deterministic synthetic change reviews.
#![forbid(unsafe_code)]
use serde::{Deserialize, Serialize};
pub use twin_explain::{Verdict, fingerprint, valid_id};
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub id: String,
    pub subject: String,
    pub stage: String,
    pub verdict: Verdict,
    pub reason: String,
    pub witnesses: Vec<String>,
    pub next: String,
}
impl Finding {
    pub fn new(
        id: impl Into<String>,
        subject: impl Into<String>,
        stage: impl Into<String>,
        verdict: Verdict,
        reason: impl Into<String>,
        witnesses: Vec<String>,
        next: impl Into<String>,
    ) -> Self {
        let mut witnesses = witnesses;
        witnesses.sort();
        witnesses.dedup();
        Self {
            id: id.into(),
            subject: subject.into(),
            stage: stage.into(),
            verdict,
            reason: reason.into(),
            witnesses,
            next: next.into(),
        }
    }
}

pub mod change;
pub mod cohorts;
pub mod continuity;
pub mod guide;
pub mod inventory;
pub mod physical;
pub mod resources;
pub mod transition;
pub mod waves;
pub mod workbook;

pub mod case;
pub mod query;

pub mod handoff;
pub mod intake;

pub mod asof;

pub mod ledger;

pub mod asset_book;
pub mod civil;
pub mod forwarding;
pub mod rollout;
pub mod schedule;
pub mod workspace;
