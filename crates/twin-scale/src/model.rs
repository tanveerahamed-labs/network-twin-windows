//! The host supplies a bounded fictional case. No external resource is addressed by an input.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grade {
    Clear,
    Hold,
    Block,
}
impl Grade {
    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Hold => "Hold",
            Self::Block => "Block",
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Metric {
    pub label: String,
    pub value: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub label: String,
    pub value: u64,
    pub limit: u64,
    pub grade: Grade,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    pub id: String,
    pub grade: Grade,
    pub title: String,
    pub detail: String,
    pub witnesses: Vec<String>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Study {
    pub kind: String,
    pub title: String,
    pub summary: String,
    pub next: String,
    pub grade: Grade,
    pub metrics: Vec<Metric>,
    pub findings: Vec<Finding>,
    pub points: Vec<Point>,
}
impl Study {
    pub fn new(
        kind: impl Into<String>,
        title: impl Into<String>,
        summary: impl Into<String>,
        next: impl Into<String>,
    ) -> Self {
        Self {
            kind: kind.into(),
            title: title.into(),
            summary: summary.into(),
            next: next.into(),
            grade: Grade::Clear,
            metrics: vec![],
            findings: vec![],
            points: vec![],
        }
    }
    pub fn metric(&mut self, label: impl Into<String>, value: impl ToString) {
        self.metrics.push(Metric {
            label: label.into(),
            value: value.to_string(),
        });
    }
    pub fn point(&mut self, label: impl Into<String>, value: u64, limit: u64, grade: Grade) {
        self.points.push(Point {
            label: label.into(),
            value,
            limit,
            grade,
        });
    }
    pub fn finding(
        &mut self,
        id: impl Into<String>,
        grade: Grade,
        title: impl Into<String>,
        detail: impl Into<String>,
        witnesses: Vec<String>,
    ) {
        self.grade = self.grade.max(grade);
        self.findings.push(Finding {
            id: id.into(),
            grade,
            title: title.into(),
            detail: detail.into(),
            witnesses,
        });
    }
    pub(crate) fn validate(&self, kind: &str) -> Result<()> {
        let text = |s: &str, n: usize| {
            !s.trim().is_empty() && s.len() <= n && !s.chars().any(|c| c.is_control() && c != '\n')
        };
        ensure!(
            self.kind == kind
                && text(&self.title, 150)
                && text(&self.summary, 1000)
                && text(&self.next, 1000),
            "invalid study"
        );
        ensure!(
            self.metrics.len() <= 28
                && self.points.len() <= 20
                && (1..=128).contains(&self.findings.len()),
            "invalid study size"
        );
        ensure!(
            Some(self.grade) == self.findings.iter().map(|f| f.grade).max(),
            "invalid rollup"
        );
        let mut ids = BTreeSet::new();
        let mut labels = BTreeSet::new();
        for f in &self.findings {
            ensure!(
                text(&f.id, 80)
                    && f.id.bytes().all(|b| b.is_ascii_lowercase()
                        || b.is_ascii_digit()
                        || matches!(b, b'.' | b'_' | b'-'))
                    && ids.insert(&f.id),
                "invalid or duplicate reason"
            );
            ensure!(
                text(&f.title, 150) && text(&f.detail, 4000),
                "invalid reason description"
            );
            ensure!(
                (1..=32).contains(&f.witnesses.len())
                    && f.witnesses.iter().collect::<BTreeSet<_>>().len() == f.witnesses.len(),
                "invalid evidence references"
            );
        }
        for row in &self.metrics {
            ensure!(
                text(&row.label, 80) && text(&row.value, 250) && labels.insert(&row.label),
                "metric label or text"
            );
        }
        for p in &self.points {
            ensure!(text(&p.label, 42), "point label");
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct LocalContext {
    pub epoch: u64,
    pub generation: u64,
    pub position: u64,
    pub covered: u64,
    pub cancelled: bool,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub code: String,
    pub grade: Grade,
    pub detail: String,
    pub changed: bool,
}
impl Change {
    pub fn new(
        code: impl Into<String>,
        grade: Grade,
        detail: impl Into<String>,
        changed: bool,
    ) -> Self {
        Self {
            code: code.into(),
            grade,
            detail: detail.into(),
            changed,
        }
    }
}
