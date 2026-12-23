use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Clear,
    Hold,
    Block,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metric {
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub id: String,
    pub decision: Decision,
    pub title: String,
    pub detail: String,
    pub witnesses: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assessment {
    pub decision: Decision,
    pub title: String,
    pub summary: String,
    pub next: String,
    pub metrics: Vec<Metric>,
    pub findings: Vec<Finding>,
}

impl Assessment {
    pub fn new(
        decision: Decision,
        title: impl Into<String>,
        summary: impl Into<String>,
        next: impl Into<String>,
    ) -> Self {
        Self {
            decision,
            title: title.into(),
            summary: summary.into(),
            next: next.into(),
            metrics: Vec::new(),
            findings: Vec::new(),
        }
    }
    pub fn metric(&mut self, label: impl Into<String>, value: impl ToString) {
        self.metrics.push(Metric {
            label: label.into(),
            value: value.to_string(),
        });
    }
    pub fn finding(
        &mut self,
        id: impl Into<String>,
        decision: Decision,
        title: impl Into<String>,
        detail: impl Into<String>,
        witnesses: Vec<String>,
    ) {
        self.findings.push(Finding {
            id: id.into(),
            decision,
            title: title.into(),
            detail: detail.into(),
            witnesses,
        });
    }
}
