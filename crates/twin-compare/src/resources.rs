//! Private review of supplied synthetic records. Nothing allocates or releases a resource.
//! Windows are half-open. A closed census covers the supplied review horizon.
//! Supply is keyed by physical incarnation. All declared bindings coexist, including
//! standby reservations. There is no inferred load balancing or automatic failover.
use crate::{Finding, Verdict, valid_id};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod address;
mod capacity;
mod dependencies;
mod examples;
#[cfg(test)]
mod tests;

pub use address::*;
pub use capacity::*;
pub use dependencies::*;
pub use examples::{CASES, example};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Census {
    Closed,
    Open,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub start: u32,
    pub end: u32,
}
impl Window {
    fn validate(self) -> Result<()> {
        ensure!(
            self.start < self.end,
            "expected a nonempty half-open time window"
        );
        Ok(())
    }
    fn contains(self, tick: u32) -> bool {
        self.start <= tick && tick < self.end
    }
    fn intersection(self, other: Self) -> Option<Self> {
        let start = self.start.max(other.start);
        let end = self.end.min(other.end);
        (start < end).then_some(Self { start, end })
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub as_of: u32,
    pub scopes: Vec<AddressScope>,
    pub pools: Vec<Pool>,
    pub occupancies: Vec<Occupancy>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub free_evidence: Vec<FreeEvidence>,
    pub requests: Vec<Allocation>,
    pub resources: Vec<Resource>,
    pub reservations: Vec<Reservation>,
    pub obligations: Vec<Obligation>,
    pub retirements: Vec<Retirement>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    pub as_of: u32,
    pub utilization: Vec<Utilization>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub possible_duplicates: Vec<DuplicateEndpoint>,
    pub allocations: Vec<AllocationProof>,
    pub capacity: Vec<CapacityProof>,
    pub reservations: Vec<ReservationProof>,
    pub independence: Vec<ObligationProof>,
    pub references: Vec<ReferenceProof>,
    pub retirements: Vec<RetirementProof>,
}

pub fn evaluate(input: &Input) -> Result<Report> {
    let mut findings = Vec::new();
    let (utilization, allocations, possible_duplicates) = address::review(input, &mut findings)?;
    let ledger = capacity::Ledger::new(input)?;
    let (capacity, reservations) = ledger.review(&mut findings);
    let (independence, references, retirements) =
        dependencies::review(input, &ledger, &reservations, &mut findings)?;
    if findings.is_empty() {
        findings.push(finding(
            "scope",
            "inventory",
            Verdict::Hold,
            "No review subjects were supplied.",
            Vec::new(),
            "Supply the required review subjects.",
        ));
    }
    findings.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(Report {
        decision: Verdict::all(findings.iter().map(|f| f.verdict)),
        findings,
        as_of: input.as_of,
        utilization,
        possible_duplicates,
        allocations,
        capacity,
        reservations,
        independence,
        references,
        retirements,
    })
}

fn finding(
    stage: &str,
    subject: &str,
    verdict: Verdict,
    reason: &str,
    witnesses: Vec<String>,
    next: &str,
) -> Finding {
    Finding::new(
        format!("resources-{stage}-{subject}"),
        subject,
        stage,
        verdict,
        reason,
        witnesses,
        next,
    )
}

type Index<'a, T> = BTreeMap<&'a str, &'a T>;

/// Identical observations do not create additional capacity, demand or inventory.
/// Conflicting facts under one key are invalid, regardless of input ordering.
fn unique<'a, T: Eq, K: Ord>(
    rows: &'a [T],
    max: usize,
    key: impl Fn(&'a T) -> K,
) -> Result<BTreeMap<K, &'a T>> {
    ensure!(
        rows.len() <= max,
        "more than {max} records in a resource review table"
    );
    let mut records = BTreeMap::new();
    for row in rows {
        if let Some(prior) = records.insert(key(row), row) {
            ensure!(prior == row, "conflicting records with the same identity");
        }
    }
    Ok(records)
}

fn identifiers(values: &[String], max: usize) -> Result<BTreeSet<String>> {
    ensure!(
        values.len() <= max && values.iter().all(|v| valid_id(v)),
        "invalid or excessive resource identifiers"
    );
    Ok(values.iter().cloned().collect())
}

fn validate_owner(owner: &Option<String>) -> Result<()> {
    ensure!(
        owner.as_deref().is_none_or(valid_id),
        "invalid owner identifier"
    );
    Ok(())
}
