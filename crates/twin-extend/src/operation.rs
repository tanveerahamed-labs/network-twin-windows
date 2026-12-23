//! Fixed-card compatibility for one saved synthetic read. No acquisition is verified.
//! The carried job and file declarations have no authority over the card table.
use crate::{Assessment, Decision, reader};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

mod cards;
mod examples;
#[cfg(test)]
mod tests;

pub use examples::{EXAMPLES, example};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub card: Option<String>,
    pub environment: Option<String>,
    pub tenant: Option<String>,
    pub actor: Option<String>,
    pub work: Option<String>,
    pub generation: Option<u32>,
    pub grant_id: Option<String>,
    pub purpose: Option<String>,
    pub read: reader::Input,
}

impl Input {
    fn claims(&self) -> [(&'static str, Option<&str>); 6] {
        [
            ("environment", self.environment.as_deref()),
            ("tenant", self.tenant.as_deref()),
            ("actor", self.actor.as_deref()),
            ("work", self.work.as_deref()),
            ("grant_id", self.grant_id.as_deref()),
            ("purpose", self.purpose.as_deref()),
        ]
    }

    fn validate_tokens(&self) -> Result<()> {
        let card = ("card", self.card.as_deref());
        for (name, value) in self.claims().into_iter().chain([card]) {
            if let Some(s) = value {
                ensure!(
                    (1..=48).contains(&s.len())
                        && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')),
                    "Invalid operation token for {name}"
                );
            }
        }
        Ok(())
    }

    // Missing and null properties cannot be distinguished after typed decoding.
    // Cite their containing object, which is present in either case.
    fn evidence<'a>(
        &self,
        fields: impl IntoIterator<Item = (&'a str, bool)>,
        first: Vec<String>,
    ) -> Vec<String> {
        let mut paths = BTreeSet::new();
        for (field, present) in fields.into_iter().chain([("card", self.card.is_some())]) {
            let path = match (present, field.rsplit_once('/')) {
                (true, _) => format!("/input/{field}"),
                (false, Some((parent, _))) => format!("/input/{parent}"),
                (false, None) => "/input".to_string(),
            };
            paths.insert(path);
        }
        // Lead with the exact conflicting values in diagnostic order. Keep
        // every original witness, including containers for absent claims.
        let mut seen = BTreeSet::new();
        first
            .into_iter()
            .chain(paths)
            .filter(|path| seen.insert(path.clone()))
            .collect()
    }
}

fn nest_file(file: &mut Assessment) -> Result<()> {
    for finding in &mut file.findings {
        for path in &mut finding.witnesses {
            let suffix = path
                .strip_prefix("/input")
                .filter(|s| s.is_empty() || s.starts_with('/'))
                .context("Invalid reader evidence path")?;
            *path = format!("/input/read{suffix}");
        }
    }
    Ok(())
}

pub fn evaluate(input: &Input) -> Result<Assessment> {
    input.validate_tokens()?;
    let mut file = reader::evaluate(&input.read)?;
    nest_file(&mut file)?;

    let mut report = Assessment::new(
        Decision::Hold,
        "Does this saved read match the card?",
        "",
        "",
    );
    let card = cards::lookup(input.card.as_deref());
    let (decision, detail) = match card {
        Some(c) => (
            Decision::Clear,
            format!(
                "Installed exercise card {} covers target {} only. Its rules are fixed outside this input.",
                c.id, c.target
            ),
        ),
        None if input.card.is_none() => (Decision::Hold, "The card name is missing.".into()),
        None => (
            Decision::Hold,
            "Unsupported card name. No other card was substituted.".into(),
        ),
    };
    report.finding(
        "operation-card",
        decision,
        "Installed exercise card",
        detail,
        input.evidence([], Vec::new()),
    );

    let [job, period, source, object] = match card {
        Some(c) => c.compare(input),
        None => std::array::from_fn(|_| {
            cards::Verdict {
            decision: Decision::Hold,
            detail: "No installed card is available for this comparison. The file review stands on its own."
                .to_string(),
            first: Vec::new(),
        }
        }),
    };
    let claims = input.claims().into_iter().map(|(k, v)| (k, v.is_some()));
    report.finding(
        "operation-job",
        job.decision,
        "Saved job and grant",
        job.detail,
        input.evidence(
            claims.chain([("generation", input.generation.is_some())]),
            job.first,
        ),
    );
    let grant = ("read/grant", input.read.grant.is_some());
    let receipt = ("read/receipt", input.read.receipt.is_some());
    report.finding(
        "operation-period",
        period.decision,
        "Grant and read times",
        period.detail,
        input.evidence(
            [
                grant,
                receipt,
                ("read/review_tick", input.read.review_tick.is_some()),
            ],
            period.first,
        ),
    );
    report.finding(
        "operation-source",
        source.decision,
        "Permitted source and operation",
        source.detail,
        input.evidence([grant, receipt], source.first),
    );
    report.finding(
        "operation-object",
        object.decision,
        "Original exercise file",
        object.detail,
        input.evidence([grant, receipt, ("read/payload", true)], object.first),
    );

    report.decision = report
        .findings
        .iter()
        .fold(file.decision, |d, f| d.max(f.decision));
    let (status, summary, next) = match report.decision {
        Decision::Clear => (
            "Corroborated",
            "The fixed exercise card corroborates only the compatibility of this declared synthetic read.",
            "Review the cited file observations. A separate witness would be needed to establish population coverage.",
        ),
        Decision::Hold => (
            "Withheld",
            "Attribution is withheld. The evidence is incomplete or unsupported.",
            "Check the card name, missing job claims and receipt completion. Keep the original file for review.",
        ),
        Decision::Block => (
            "Blocked",
            "Attribution is blocked by conflicting evidence.",
            "Compare the saved job, source, grant period and original bytes with the installed card. Keep any file observations separate.",
        ),
    };
    let assignment = if report.decision == Decision::Clear {
        card.and_then(|c| c.assignment(&input.read))
            .context("Missing installed object for the synthetic assignment")?
    } else {
        "No synthetic sub-operation is assigned.".to_string()
    };
    report.summary = format!(
        "{summary} This check verifies no independent acquisition or capture time, real job, current grant or attempt identity. It establishes no external authority, dispatch or source population closure."
    );
    report.next = next.into();
    report.metric("Exercise attribution", status);
    report.metric("Source population", "Unverified");
    report.metrics.extend(file.metrics);
    report.finding(
        "operation-attribution",
        report.decision,
        "Synthetic assignment",
        format!("{assignment} {}", report.summary),
        vec!["/input".into()],
    );
    report.findings.extend(file.findings);
    Ok(report)
}
