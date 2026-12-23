//! Read-only projections over locally verified saved questions. None can
//! authorize execution, infer operator intent, or advance the source clock.
use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use serde_json::json;
use std::{path::PathBuf, sync::atomic::AtomicBool};
use twin_compare::{
    case::{Analysis, Evidence},
    guide, ledger,
};
use twin_runtime::{
    compare::{
        Review,
        lifecycle::{self, RecoveryCheck},
    },
    lineage::{Frozen, Reader},
};

#[derive(Args)]
pub struct Lineage {
    /// Saved Service history review containing all original cuts.
    #[arg(long)]
    review: PathBuf,
    /// Exact map identity from the independently expected review.
    #[arg(long)]
    baseline: String,
    /// Interpretation 4 shows decisions. 5 also compares technical records.
    #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u8).range(4..=5))]
    reader: u8,
    /// Highest supported local index schema, independent of the interpretation.
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u8).range(1..=3))]
    schema_max: u8,
    /// Verify an existing index directory, including a relocated copy.
    #[arg(long, conflicts_with = "save")]
    verify: Option<PathBuf>,
    /// Save a new index directory alongside the original review.
    #[arg(long)]
    save: Option<PathBuf>,
    /// Filter a single row for display only, after the whole history verifies.
    #[arg(long)]
    hide_event: Option<String>,
    /// Local display heading, independent of the baseline.
    #[arg(long, default_value = "Service history")]
    tab: String,
    #[arg(long, default_value_t = 100)]
    at: u64,
}
impl Lineage {
    pub fn run(self, stop: &AtomicBool) -> Result<()> {
        ensure!(
            !self.tab.trim().is_empty()
                && self.tab.len() <= 96
                && !self.tab.chars().any(char::is_control),
            "invalid view label"
        );
        let reader = if self.reader == 4 {
            Reader::V4
        } else {
            Reader::V5
        };
        let frozen = Frozen::open(&self.review, self.at, stop)?;
        let proof = if let Some(path) = &self.verify {
            frozen.verify_folder(path, &self.baseline, self.schema_max, reader)?
        } else {
            frozen.replay(&self.baseline, self.schema_max, reader)?
        };
        if let Some(id) = &self.hide_event {
            ensure!(
                proof.events.iter().any(|e| e.id == *id),
                "event outside this review"
            );
        }
        if let Some(path) = &self.save {
            Review::reopen(&self.review, self.at, stop)?.save_lineage(path, &frozen, stop)?;
            ensure!(
                frozen.verify_folder(path, &self.baseline, self.schema_max, reader)? == proof,
                "saved history changed"
            );
        }
        super::json(&json!({
            "schema": proof.schema, "reader_revision": proof.reader_revision,
            "baseline": proof.baseline, "selection": proof.selection,
            "source_sha256": proof.source_sha256, "lineage_sha256": proof.lineage_sha256,
            "verified_events": proof.events.len(), "filtered": self.hide_event.is_some(),
            "view": proof.view(&self.tab, self.hide_event.as_deref()), "can_execute":false
        }))
    }
}

#[derive(Args)]
pub struct Attempt {
    #[arg(long)]
    review: PathBuf,
    /// Independently assessed measurement file for this forecast.
    #[arg(long)]
    input: PathBuf,
    #[arg(long)]
    step: String,
    #[arg(long)]
    operation: String,
    #[arg(long)]
    number: u32,
    /// Exclusive boundary for recorded completion, in synthetic ticks.
    #[arg(long)]
    deadline: u64,
    /// Cancellation recorded on this attempt, independent of UI notification time.
    #[arg(long)]
    cancelled_at: Option<u64>,
    /// Optional consumer delivery tick. It changes display lag only.
    #[arg(long)]
    notified_at: Option<u64>,
    /// Presentation label, independent of the selected operation ID.
    #[arg(long)]
    display_name: Option<String>,
    #[arg(long, requires = "expected_version")]
    current_version: Option<u64>,
    #[arg(long, requires = "current_version")]
    expected_version: Option<u64>,
    #[arg(long, default_value_t = 100)]
    at: u64,
}
impl Attempt {
    pub fn run(self, stop: &AtomicBool) -> Result<()> {
        let source = Review::reopen(&self.review, self.at, stop)?;
        let measured = source.measure(&self.input, stop)?;
        let recovery = self.current_version.zip(self.expected_version).map(
            |(current_version, expected_version)| RecoveryCheck {
                current_version,
                expected_version,
            },
        );
        let result = measured.replay_attempt(lifecycle::Attempt {
            step: &self.step,
            operation: &self.operation,
            number: self.number,
            deadline: self.deadline,
            cancelled_at: self.cancelled_at,
            recovery,
        })?;
        if self.notified_at.is_some() || self.display_name.is_some() {
            super::json(&result.present(
                self.display_name.as_deref().unwrap_or(&self.operation),
                source.focus.direction,
                self.notified_at,
            )?)
        } else {
            super::json(&result)
        }
    }
}

#[derive(Args)]
pub struct CompareScope {
    /// Saved ledger review on each side, including its original evidence.
    #[arg(long)]
    left: PathBuf,
    #[arg(long)]
    right: PathBuf,
    #[arg(long, default_value_t = 100)]
    at: u64,
}
impl CompareScope {
    pub fn run(self, stop: &AtomicBool) -> Result<()> {
        fn selected(r: &Review) -> Result<(&ledger::Input, &ledger::Projection)> {
            let (Evidence::Ledger(i), Analysis::Ledger(result)) =
                (&r.document.evidence, &r.output.analysis)
            else {
                bail!("select a pair of saved ledger reviews")
            };
            twin_compare::handoff::Permit::for_document(
                &r.document,
                twin_compare::handoff::Audience::Limited,
                r.now,
            )?;
            let projection = result
                .projection
                .as_ref()
                .context("a complete permitted row projection is required")?;
            ensure!(
                i.audience == r.document.access.audience,
                "ledger audience differs"
            );
            Ok((i, projection))
        }
        let left = Review::reopen(&self.left, self.at, stop)?;
        let right = Review::reopen(&self.right, self.at, stop)?;
        let scope = ledger::compare_export_scope(selected(&left)?, selected(&right)?)?;
        super::json(
            &json!({"selection_scope":scope,"compared":"saved selection and row grants","delivery_verified":false, "left":left.output.revision, "right":right.output.revision, "can_execute":false}),
        )
    }
}

#[derive(Args)]
pub struct StepFit {
    /// Saved Guided investigation. Only currently eligible steps can be counted.
    #[arg(long)]
    review: PathBuf,
    /// Defaults to all steps of a declared fixed objective.
    #[arg(long)]
    step: Vec<String>,
    #[arg(long)]
    limit: usize,
    #[arg(long, default_value_t = 100)]
    at: u64,
}
impl StepFit {
    pub fn run(self, stop: &AtomicBool) -> Result<()> {
        let r = Review::reopen(&self.review, self.at, stop)?;
        let (Evidence::Guide(q), Analysis::Guide(report)) =
            (&r.document.evidence, &r.output.analysis)
        else {
            bail!("select a saved Guided investigation")
        };
        let guide::Input::Investigation(q) = q.as_ref() else {
            bail!("select an investigation with eligible requests")
        };
        ensure!(
            self.step.len() <= report.ranked.len(),
            "too many requests for this investigation"
        );
        let steps = if self.step.is_empty() {
            &report.required_steps
        } else {
            &self.step
        };
        let requests = steps
            .iter()
            .map(|id| {
                report
                    .ranked
                    .iter()
                    .find(|r| &r.step == id)
                    .cloned()
                    .context("step outside eligible set")
            })
            .collect::<Result<Vec<_>>>()?;
        let fits = guide::assess_step_limit(q, &requests, self.limit)?;
        super::json(
            &json!({"review":r.output.revision, "steps":steps,"required_steps":report.required_steps,"objective":report.symptom,"limit":self.limit,
            "fits_selected_steps":fits,"other_strategies_evaluated":false,"can_execute":false}),
        )
    }
}
