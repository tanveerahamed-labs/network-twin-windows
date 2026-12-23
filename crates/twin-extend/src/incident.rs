//! A client answer with a separate signal history and explicit incident links.
//! The two source studies own admission, conflicts, cutoffs and grading.

use crate::{Assessment, Decision, journey, stream};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

mod examples;
mod links;
#[cfg(test)]
mod tests;

pub use examples::{EXAMPLES, example};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub journey: journey::Input,
    pub stream: stream::Input,
    pub shared_clock: Option<bool>,
    pub binding: Option<Binding>,
}

/// One explicit permission to compare a named observation source at a
/// particular vantage with one complete signal key, including its observer.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub scope: journey::Scope,
    pub observer: String,
    pub signal: stream::Signal,
}

impl Input {
    fn validate_profile(&self) -> Result<()> {
        ensure!(
            self.journey.attempts.len() <= 8
                && self.journey.observations.len() <= 64
                && self.journey.packets.len() <= 16
                && self.stream.rows.len() <= 24
                && self.stream.alarms.len() <= 12,
            "Incident limits are 8 attempts, 64 observations, 16 packet notes, 24 signal rows and 12 alarm receipts"
        );
        // Only display-safe IDs may enter the combined ledgers. The source
        // studies still enforce their own stricter field and count checks.
        ensure!(
            self.stream
                .rows
                .iter()
                .map(|r| &r.id)
                .chain(self.stream.alarms.iter().map(|a| &a.id))
                .all(|id| crate::valid_text(id, 64)),
            "Invalid incident receipt ID"
        );
        if let Some(binding) = &self.binding {
            binding.scope.validate()?;
            journey::identifier(&binding.observer)?;
            binding.signal.validate()?;
            ensure!(
                crate::valid_text(&binding.signal.observer, 128)
                    && crate::valid_text(&binding.signal.dependency, 128),
                "Invalid incident display field"
            );
        }
        Ok(())
    }

    fn permission(&self) -> std::result::Result<&Binding, &'static str> {
        if self.shared_clock != Some(true) {
            return Err("A common clock is unconfirmed.");
        }
        let b = self.binding.as_ref().ok_or("No binding was supplied.")?;
        if b.signal != self.stream.signal {
            return Err("The selected signal differs from the full permitted signal key.");
        }
        if b.scope.subject != b.signal.identity {
            return Err("The client incarnation differs from the signal identity.");
        }
        if b.scope.realm != b.signal.scope {
            return Err("The client realm differs from the signal scope.");
        }
        if b.scope.service != b.signal.service {
            return Err("The client operation differs from the signal service.");
        }
        Ok(b)
    }

    fn context(&self) -> Vec<String> {
        let mut pointers = vec![
            "/input/stream/signal".into(),
            "/input/stream/start".into(),
            "/input/stream/cut".into(),
        ];
        if self.binding.is_some() {
            pointers.push("/input/binding".into());
        }
        if self.shared_clock.is_some() {
            pointers.push("/input/shared_clock".into());
        }
        if self.binding.is_none() || self.shared_clock.is_none() {
            // Null and omitted optional fields both refer to the whole object.
            pointers.push("/input".into());
        }
        pointers
    }
}

fn append_study(
    report: &mut Assessment,
    mut study: Assessment,
    field: &str,
    labels: &[&str],
) -> Result<()> {
    report.metrics.extend(
        study
            .metrics
            .into_iter()
            .filter(|m| labels.contains(&m.label.as_str())),
    );
    for finding in &mut study.findings {
        for pointer in &mut finding.witnesses {
            let tail = pointer
                .strip_prefix("/input")
                .filter(|p| p.is_empty() || p.starts_with('/'))
                .context("Unrecognized nested evidence path")?;
            *pointer = format!("/input/{field}{tail}");
        }
    }
    report.findings.extend(study.findings);
    Ok(())
}

pub fn evaluate(input: &Input) -> Result<Assessment> {
    input.validate_profile()?;
    let client = journey::evaluate(&input.journey)?;
    let history = stream::evaluate(&input.stream)?;
    let mut report = Assessment::new(
        client.decision,
        "Did every client attempt pass? Which signals overlap a failure?",
        "",
        format!("{} {}", client.next, history.next),
    );
    let links = links::review(input, &client, &mut report)?;
    let overlap = if links.failed == 0 {
        "No qualified client failure to link.".to_owned()
    } else {
        format!(
            "{} of {} failed client observations share a window with an admitted down reading.",
            links.linked, links.failed
        )
    };
    // Reuse the replay's qualified count after deduplication and counter
    // conflict handling. A missing scheduled measurement remains a gap.
    let zeros = history
        .metrics
        .iter()
        .find(|m| m.label == "Measured zeros")
        .context("Missing replay zero count")?;
    report.summary = format!(
        "{}\n{overlap} Only the client attempts determine the client answer.\nSignal history at its own cut. {} Measured zeros in the admitted readings total {}. Missing samples remain unknown.",
        client.summary, history.summary, zeros.value
    );
    report.metric("Client decision", format!("{:?}", client.decision));
    report.metric("Signal decision", format!("{:?}", history.decision));
    report.metric("Failed client observations", links.failed);
    report.metric("Linked client observations", links.linked);
    report.metric("Linked down readings", links.readings.len());
    report.metric("Linked external alarms", links.alarms.len());
    report.metric("Cause", "Unknown");
    append_study(
        &mut report,
        client,
        "journey",
        &[
            "Client attempts",
            "Client failures",
            "Unresolved clients",
            "Synthetic passes",
        ],
    )?;
    append_study(
        &mut report,
        history,
        "stream",
        &[
            "Event cut",
            "Knowledge cut",
            "Current reading",
            "History",
            "Down readings",
            "Missing samples",
            "Missing heartbeats",
            "Alarm groups",
            "Earlier cuts",
        ],
    )?;
    Ok(report)
}
