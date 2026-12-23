//! Compare two supplied claims only after testing that their questions match.

use super::{Assessment, Decision, Deserialize, Result, Serialize, ensure};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comparison {
    pub reference: Option<Claim>,
    pub external: Option<Claim>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub tool: Option<String>,
    pub version: Option<String>,
    pub input_id: Option<String>,
    pub scope: Option<String>,
    pub population: Option<String>,
    pub ingress: Option<String>,
    pub boundary: Option<String>,
    pub terminal: Option<String>,
    pub mode: Option<String>,
    pub assumptions: Option<String>,
    pub exclusions: Option<String>,
    pub predicate: Option<String>,
    pub branch: Option<String>,
    pub quantifier: Option<String>,
    pub at_ms: Option<u32>,
    pub witness: Option<String>,
    pub answer: Option<Answer>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Yes,
    No,
    Unknown,
}

impl Answer {
    fn label(self) -> &'static str {
        match self {
            Self::Yes => "yes",
            Self::No => "no",
            Self::Unknown => "unknown",
        }
    }
}

impl Claim {
    fn fields(&self) -> [(&'static str, Option<&str>); 14] {
        [
            ("tool", self.tool.as_deref()),
            ("version", self.version.as_deref()),
            ("input_id", self.input_id.as_deref()),
            ("scope", self.scope.as_deref()),
            ("population", self.population.as_deref()),
            ("ingress", self.ingress.as_deref()),
            ("boundary", self.boundary.as_deref()),
            ("terminal", self.terminal.as_deref()),
            ("mode", self.mode.as_deref()),
            ("assumptions", self.assumptions.as_deref()),
            ("exclusions", self.exclusions.as_deref()),
            ("predicate", self.predicate.as_deref()),
            ("branch", self.branch.as_deref()),
            ("quantifier", self.quantifier.as_deref()),
        ]
    }
}

fn supplied(value: Option<&str>) -> Option<&str> {
    value.filter(|value| !value.trim().is_empty())
}

impl Comparison {
    pub(super) fn validate(&self) -> Result<()> {
        for claim in self.reference.iter().chain(self.external.iter()) {
            for (_, field) in claim
                .fields()
                .into_iter()
                .chain([("witness", claim.witness.as_deref())])
            {
                ensure!(
                    field.is_none_or(|s| s.len() <= 96),
                    "Opinion field exceeds 96 bytes"
                );
            }
        }
        Ok(())
    }

    fn compare(&self, cutoff: u32) -> (&'static str, Decision, &'static str, String) {
        let open = |detail| ("opinion-open", Decision::Hold, "Incomplete opinion", detail);
        let (Some(reference), Some(external)) = (&self.reference, &self.external) else {
            return open("Both a pinned reference and an external claim are needed.".to_string());
        };
        if reference.at_ms.is_some_and(|t| t > cutoff) || external.at_ms.is_some_and(|t| t > cutoff)
        {
            return open("A claim is dated after the knowledge cutoff.".into());
        }
        let mut missing = Vec::new();
        let mut different = Vec::new();
        for ((name, left), (_, right)) in reference.fields().into_iter().zip(external.fields()) {
            match (supplied(left), supplied(right)) {
                (Some(a), Some(b)) if a != b => different.push(name),
                (Some(_), Some(_)) => {}
                _ => missing.push(name),
            }
        }
        match (reference.at_ms, external.at_ms) {
            (Some(a), Some(b)) if a != b => different.push("at_ms"),
            (Some(_), Some(_)) => {}
            _ => missing.push("at_ms"),
        }
        if supplied(reference.witness.as_deref()).is_none()
            || supplied(external.witness.as_deref()).is_none()
        {
            missing.push("witness");
        }
        let left = reference.answer.unwrap_or(Answer::Unknown);
        let right = external.answer.unwrap_or(Answer::Unknown);
        let mut detail = format!(
            "The reference says {} and the external model says {}.",
            left.label(),
            right.label()
        );
        if !missing.is_empty() {
            detail.push_str(&format!(
                " Incomplete fields include {}.",
                missing.join(", ")
            ));
        }
        if !different.is_empty() {
            detail.push_str(&format!(
                " The questions differ in {}.",
                different.join(", ")
            ));
            (
                "opinion-incomparable",
                Decision::Hold,
                "Incomparable questions",
                detail,
            )
        } else if !missing.is_empty() || left == Answer::Unknown || right == Answer::Unknown {
            open(detail)
        } else if left == right {
            detail.push_str(" The supplied answers corroborate only the stated modeled predicate.");
            (
                "opinion-agrees",
                Decision::Clear,
                "Comparable models agree",
                detail,
            )
        } else {
            detail.push_str(" Keep both model answers for discrepancy review.");
            (
                "opinion-disagrees",
                Decision::Hold,
                "Comparable models disagree",
                detail,
            )
        }
    }

    pub(super) fn assess(&self, cutoff: u32, report: &mut Assessment) {
        let (id, decision, label, detail) = self.compare(cutoff);
        report.metric("Model opinions", label);
        report.finding(
            id, decision, label,
            format!("{detail} Source independence is unverified. Neither claim proves a transaction effect."),
            vec!["/input/comparison".into(), "/input/as_of_ms".into()],
        );
    }
}
