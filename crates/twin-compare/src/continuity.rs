//! Bounded history of separately reviewed synthetic services.
//!
//! Every cut supplies the complete roster and current evidence. A continuation
//! reuses only its own frozen proposal and decision ledger. A successor names
//! its exact predecessor. A series of observations replays cumulative evidence
//! against one named earlier review. Later cuts cannot rewrite earlier results.
//! The manifest describes the supplied dependency boundary. Neither identities
//! nor completeness outside that boundary are authenticated.
use crate::{Finding, Verdict, change, cohorts, fingerprint, valid_id, waves};
use Verdict::{Block, Clear, Hold};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod evidence;
mod examples;
mod observations;
mod scope;
#[cfg(test)]
mod tests;
pub use examples::{CASES, example};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub services: Vec<Service>,
    pub roots: Vec<Root>,
    /// Supplied order is significant. An event cannot be inserted in the past.
    pub events: Vec<Event>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Service {
    pub id: String,
    pub scope: cohorts::Scope,
    pub incarnation: String,
    pub environment: String,
    pub owner: String,
    pub controller: String,
    pub workflow: String,
    pub purpose: String,
    pub policy: String,
    pub reviewers: Vec<String>,
    pub quorum: usize,
    pub required: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Membership,
    Control,
    Resource,
    External,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Root {
    pub id: String,
    pub issuer: String,
    pub kind: Kind,
    pub requires: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub id: String,
    pub at: u64,
    /// Exact preceding frame identity, absent only at the first cut.
    pub previous: Option<String>,
    pub services: Vec<State>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub service: String,
    pub review: Review,
    pub observation: Option<Observation>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "input",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Review {
    /// Initial proposal, new generation, or additional supplied decisions.
    Proposal(Box<change::Input>),
    /// No new decisions. The plan and original decisions remain immutable.
    Continue(change::Current),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    /// The same service's original review, possibly several cuts earlier.
    pub reviewed_event: String,
    pub record: String,
    /// Repeat every supplied fact unchanged, then append new deliveries.
    /// A checkpoint awaiting an owner may gain its first owner record.
    pub facts: waves::Input,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Completion {
    pub event: String,
    pub observed_at: u64,
    /// Inclusive age limit of the accepted installation and workload evidence.
    pub supported_through: u64,
    pub record: String,
    /// Digest of the actual measured report at the original observation cut.
    pub result: String,
    /// Exact owner-accepted candidate checkpoint tokens in step order.
    pub checkpoints: Vec<String>,
}

/// Append-only links to the measured results, including unsuccessful attempts.
/// Each entry names the earlier row where the evidence was actually verified.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Measurement {
    pub event: String,
    pub at: u64,
    pub record: String,
    pub result: String,
    pub verdict: Verdict,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<StepEvidence>,
}

/// The latest post-action checkpoint and, when relevant, one adverse witness
/// of each kind. The result digest still binds the full measured report.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepEvidence {
    pub step: String,
    pub decision: Verdict,
    pub reported: Verdict,
    pub checkpoint: Option<String>,
    pub operation: Option<String>,
    pub installed: Verdict,
    pub service: Verdict,
    pub measured: Verdict,
    /// Raw supplied vote, distinct from acceptance of this exact measured result.
    pub owner_verdict: Option<Verdict>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_workflow_checks: Vec<waves::CheckReceipt>,
    pub accepted: Verdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<ReceiptEvidence>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transaction: Option<TransactionEvidence>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReceiptEvidence {
    pub id: String,
    pub operation: String,
    pub outcome: waves::Outcome,
    pub issued_at: u64,
    pub at: u64,
    pub received_at: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransactionEvidence {
    pub checkpoint: String,
    pub subject: String,
    pub operation: String,
    pub observed_operation: Option<String>,
    pub identity: Verdict,
    pub operation_matches: Verdict,
    pub path_matches: Verdict,
    pub path: Verdict,
    pub service: Verdict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub id: String,
    pub issuer: String,
    pub kind: Kind,
    pub requires: Vec<String>,
    pub expected: String,
    /// Independently derived where this service supplies the modeled content.
    pub modeled: Option<String>,
    pub observed: Vec<String>,
    pub evidence: Vec<String>,
    pub verdict: Verdict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub event: String,
    pub at: u64,
    pub frame: String,
    pub service: String,
    pub scope: cohorts::Scope,
    pub incarnation: String,
    pub generation: u64,
    pub members: Vec<String>,
    pub membership: String,
    pub record: String,
    pub technical: Verdict,
    pub dependencies: Verdict,
    pub current: Verdict,
    pub approval: Verdict,
    pub stale: Vec<String>,
    pub approvals: Vec<String>,
    pub rejected: Vec<String>,
    pub required: Vec<String>,
    pub closure: Vec<Dependency>,
    /// Changed dependencies and the reverse closure within this service.
    pub changed: Vec<String>,
    pub affected: Vec<String>,
    pub eligibility: Verdict,
    pub history: Vec<Measurement>,
    /// These fields describe only this technical record. An earlier
    /// generation stays in history and cannot supply its completion.
    pub observation: Option<Verdict>,
    pub observation_result: Option<String>,
    pub completion: Option<Completion>,
    pub reusable: bool,
    pub decision: Verdict,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    /// Latest cut only. All earlier decisions remain visible in rows.
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    pub rows: Vec<Row>,
}

struct Active {
    input: change::Input,
    row: Row,
}

fn revision(state: &State, previous: Option<&Active>, at: u64) -> Result<change::Input> {
    let input = match &state.review {
        Review::Proposal(i) => *i.clone(),
        Review::Continue(now) => {
            let old = previous.context("a continuation needs its own earlier review")?;
            let mut x = old.input.clone();
            x.current.clone_from(now);
            x
        }
    };
    let now = &input.current;
    ensure!(
        now.now_from == at && now.now_through == at && input.plan.observation_plan.sealed_at <= at,
        "current evidence must name the exact event cut"
    );
    ensure!(now.reads.len() <= 128, "service history read limit");
    if state.observation.is_some()
        || previous.is_some_and(|p| p.row.observation.is_some() && p.input.plan == input.plan)
    {
        ensure!(
            matches!(state.review, Review::Continue(_)),
            "an observed record is immutable and any successor needs a new generation"
        );
    }
    let mut decisions = BTreeSet::new();
    ensure!(
        input
            .decisions
            .iter()
            .all(|d| d.at <= at && decisions.insert(&d.id)),
        "future or duplicate decision"
    );
    if let Some(prior) = previous {
        let p = &prior.input;
        let last = prior.row.at;
        if p.plan != input.plan {
            let c = &input.plan.context;
            ensure!(
                p.plan.context.generation.checked_add(1) == Some(c.generation)
                    && c.parent == prior.row.record
                    && input.plan.observation_plan.sealed_at > last,
                "successor must name the immediate earlier technical record, generation and a later seal"
            );
        }
        ensure!(
            input.decisions.starts_with(&p.decisions)
                && input.decisions[p.decisions.len()..]
                    .iter()
                    .all(|d| d.at > last)
                && p.current.revoked.iter().all(|id| now.revoked.contains(id)),
            "prior decisions or revocations were changed or backdated"
        );
        ensure!(
            now.reads.starts_with(&p.current.reads)
                && now.reads[p.current.reads.len()..]
                    .iter()
                    .all(|r| r.known > last),
            "a current snapshot cannot omit, replace or backdate evidence"
        );
    }
    Ok(input)
}

fn summarize(row: &Row) -> String {
    let status = match (&row.completion, row.reusable, row.observation) {
        (Some(_), true, _) => "Original accepted result retained.",
        (Some(_), false, _) => "Historical result retained. Reuse suspended.",
        (None, _, Some(_)) => "Observation did not establish an accepted completion.",
        (None, _, None) if !row.history.is_empty() => {
            "Earlier observations belong to prior records. No completion for this generation."
        }
        _ => "No observed completion.",
    };
    let gate = if row.dependencies != Clear {
        "Required dependency evidence is missing, conflicting, expired or changed."
    } else if row.current != Clear {
        "The supplied state does not establish current scope."
    } else if row.technical != Clear {
        "The technical review has an unresolved requirement."
    } else if row.approval != Clear {
        "Current approval is absent, stale or rejected. Earlier votes cannot move to a successor."
    } else {
        "Current review is eligible."
    };
    format!(
        "Tick {}. Generation {}. {gate} {status}",
        row.at, row.generation
    )
}

fn finding(row: &Row, index: usize) -> Finding {
    let mut witnesses = vec![
        row.record.clone(),
        row.frame.clone(),
        row.membership.clone(),
    ];
    witnesses.extend(row.observation_result.clone());
    witnesses.extend(row.affected.iter().cloned());
    witnesses.extend(row.stale.iter().cloned());
    let next = if row.decision == Clear {
        ""
    } else if row.dependencies != Clear {
        "Verify every affected dependency with its declared issuer before a new review."
    } else if row.eligibility != Clear {
        "Check this generation and obtain an eligible decision for its exact record."
    } else {
        "Review the original observations and collect fresh evidence for the current generation."
    };
    Finding::new(
        format!("continuity-{index:03}"),
        &row.service,
        "Service history",
        row.decision,
        &row.reason,
        witnesses,
        next,
    )
}

pub fn evaluate(input: &Input) -> Result<Report> {
    ensure!(
        serde_json::to_vec(input)?.len() <= crate::case::INPUT_LIMIT,
        "history exceeds one MiB"
    );
    ensure!(
        (1..=16).contains(&input.events.len()),
        "history must contain one to sixteen cuts"
    );
    let graph = scope::Graph::validate(input)?;
    let mut prior = BTreeMap::<String, Active>::new();
    let mut observations = BTreeMap::<&str, observations::Series>::new();
    let mut rows = Vec::new();
    let mut frame = None;
    let mut ids = BTreeSet::new();
    let mut captures = BTreeMap::new();
    let mut last = 0;
    for event in &input.events {
        ensure!(
            event.at > last
                && valid_id(&event.id)
                && ids.insert(&event.id)
                && event.previous == frame,
            "event chronology or parent frame is invalid"
        );
        last = event.at;
        let digest = fingerprint(&("s3-service-frame/1", &input.services, &input.roots, event))?;
        frame = Some(digest.clone());
        let mut current = BTreeMap::new();
        let mut evidence = evidence::Ledger::default();
        ensure!(
            event.services.len() == input.services.len(),
            "event must cover every service"
        );
        for state in &event.services {
            let id = &state.service;
            let service = graph.service(id)?;
            let previous = prior.get(id);
            let proposal = revision(state, previous, event.at)?;
            let mut review = change::evaluate(&proposal)?;
            scope::check_captures(id, &proposal.plan, previous, &mut captures)?;
            let retained = previous.map_or(0, |p| p.input.decisions.len());
            ensure!(proposal.decisions[retained..].iter()
                .all(|d| d.record == review.record && d.at >= review.observation_plan.sealed_at),
                "new decisions must refer to this service's sealed technical record");
            let mut row =
                graph.project(service, &proposal, &mut review, previous, event, &digest)?;
            evidence.check(&proposal, &row)?;
            observations.entry(id).or_default().advance(
                &mut row,
                review,
                state.observation.as_ref(),
            )?;
            row.reason = summarize(&row);
            ensure!(
                current
                    .insert(
                        id.clone(),
                        Active {
                            input: proposal,
                            row
                        }
                    )
                    .is_none(),
                "a service cannot have two current reviews"
            );
        }
        rows.extend(current.values().map(|a| a.row.clone()));
        prior = current;
    }
    let result = Report {
        decision: Verdict::all(prior.values().map(|v| v.row.decision)),
        findings: rows
            .iter()
            .enumerate()
            .map(|(i, r)| finding(r, i))
            .collect(),
        rows,
    };
    ensure!(
        serde_json::to_vec(&result)?.len() <= crate::case::RESULT_LIMIT,
        "history result outside budget"
    );
    Ok(result)
}
