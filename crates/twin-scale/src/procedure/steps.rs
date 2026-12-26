//! §13A. Three independent obligations, one evidence cut, no automatic retries.
use crate::Grade;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    A,
    B,
    Guest,
}

pub const STEPS: [Step; 3] = [Step::A, Step::B, Step::Guest];

impl Step {
    pub fn key(self) -> &'static str {
        match self {
            Self::A => "a",
            Self::B => "b",
            Self::Guest => "guest",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::Guest => "Guest",
        }
    }

    pub fn question(self) -> &'static str {
        match self {
            Self::A => "Does ingress permit the warehouse class for A?",
            Self::B => "Does ingress permit the warehouse class for B?",
            Self::Guest => "Does rule G deny the guest class at ingress?",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Permit,
    DenyByG,
    DenyOther,
    Missing,
    Conflicting,
    Unsupported,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    EffectiveAtCut,
    UnboundSummary,
    OtherRealm,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub revision: u16,
    pub effect: Effect,
    pub source: Source,
    pub budget_units: u8,
    pub elapsed_s: u16,
    pub stored_source: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub a: Record,
    pub b: Record,
    pub guest: Record,
    pub unrelated_timer_s: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Branch {
    Pass,
    Violation,
    Missing,
    Conflict,
    InsufficientBudget,
    TimedOut,
    Unsupported,
}

impl Branch {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::Violation => "violation",
            Self::Missing => "missing evidence",
            Self::Conflict => "conflicting summaries",
            Self::InsufficientBudget => "insufficient budget",
            Self::TimedOut => "timeout",
            Self::Unsupported => "unsupported",
        }
    }

    pub fn grade(self) -> Grade {
        match self {
            Self::Pass => Grade::Clear,
            Self::Violation => Grade::Block,
            _ => Grade::Hold,
        }
    }
}

impl Record {
    pub fn observation(self) -> &'static str {
        match (self.source, self.effect) {
            (Source::OtherRealm, _) => "The input belongs to another realm.",
            (_, Effect::Missing) => "No effective input is present.",
            (_, Effect::Conflicting) => "The summaries disagree.",
            (_, Effect::Unsupported) => "The supplied policy form is unsupported.",
            (Source::UnboundSummary, _) => "The summary lacks an effective binding.",
            (_, Effect::Permit) => "The installed action permits.",
            (_, Effect::DenyByG) => "Installed rule G denies.",
            (_, Effect::DenyOther) => "A different installed rule denies.",
        }
    }

    pub fn check(self, prior: Self) -> Result<()> {
        ensure!(
            self.revision > 0 && self.budget_units <= 10 && self.elapsed_s <= 3600,
            "Invalid evidence revision, step budget or elapsed time."
        );
        ensure!(
            self.revision > prior.revision
                || (self.revision == prior.revision
                    && self.effect == prior.effect
                    && self.source == prior.source),
            "Changed evidence needs a newer source revision."
        );
        Ok(())
    }

    fn decide(self, step: Step) -> Branch {
        if self.budget_units == 0 {
            return Branch::InsufficientBudget;
        }
        if self.elapsed_s >= 30 {
            return Branch::TimedOut;
        }
        match (self.source, self.effect) {
            (Source::OtherRealm, _) | (_, Effect::Missing) => Branch::Missing,
            (_, Effect::Conflicting) => Branch::Conflict,
            (_, Effect::Unsupported) => Branch::Unsupported,
            (Source::UnboundSummary, _) => Branch::Missing,
            (Source::EffectiveAtCut, effect) => match (step, effect) {
                (Step::Guest, Effect::DenyByG) | (Step::A | Step::B, Effect::Permit) => {
                    Branch::Pass
                }
                _ => Branch::Violation,
            },
        }
    }

    fn observation_cost(self) -> u8 {
        if self.stored_source { 1 } else { 2 }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    pub a: Branch,
    pub b: Branch,
    pub guest: Branch,
    pub stop: Stop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case", deny_unknown_fields)]
pub enum Stop {
    Complete,
    Observation { step: Step, stored: bool, units: u8 },
    Budget { step: Step },
    Timeout { step: Step },
    Unsupported { step: Step },
}

impl Progress {
    pub fn stop_label(self) -> String {
        match self.stop {
            Stop::Complete => "Complete".into(),
            Stop::Observation { step, stored, .. } => {
                let method = if stored {
                    "stored source"
                } else {
                    "scoped file"
                };
                format!("{} / {method}", step.name())
            }
            Stop::Budget { step } => format!("{} / budget", step.name()),
            Stop::Timeout { step } => format!("{} / timeout", step.name()),
            Stop::Unsupported { step } => format!("{} / unsupported", step.name()),
        }
    }

    pub fn branch(self, step: Step) -> Branch {
        match step {
            Step::A => self.a,
            Step::B => self.b,
            Step::Guest => self.guest,
        }
    }

    pub fn grade(self) -> Grade {
        self.a.grade().max(self.b.grade()).max(self.guest.grade())
    }

    pub fn conclusive(self) -> u64 {
        STEPS.into_iter().fold(0, |n, step| {
            n + u64::from(self.branch(step).grade() != Grade::Hold)
        })
    }

    pub fn next(self) -> String {
        match self.stop {
            Stop::Complete if self.grade() == Grade::Block =>
                "Stop and retain the failed predicate for review by the policy owner. No change was made.".into(),
            Stop::Complete =>
                "Stop. All three ingress checks pass at the selected cut. Actual request delivery remains unverified.".into(),
            Stop::Observation { step, stored, units } => {
                let action = if stored { "Review the stored source" } else { "Request a scoped file" };
                let need = if self.branch(step) == Branch::Conflict {
                    "installation state, observer identity and the effective rule order"
                } else {
                    "the exact effective policy, attachment and source context"
                };
                format!(
                    "{action} for {} from the policy owner. Require {need} at 10:00 in West for this Orders ingress check only. This can separate pass from violation. Cost {units} in local units. Stop here. No request was sent.",
                    step.name()
                )
            }
            Stop::Budget { step } => format!(
                "Stop at {}. Ask the case owner to review the local allowance for this step before retrying.", step.name()
            ),
            Stop::Timeout { step } => format!(
                "Stop at {}. The 30 second window closed. The case owner must choose whether to open a fresh window.", step.name()
            ),
            Stop::Unsupported { step } => format!(
                "Stop at {}. This evidence form needs a supported reader or a separate manual review.", step.name()
            ),
        }
    }

    fn choose(self, evidence: Evidence) -> Stop {
        // Each eligible request separates pass and violation for one
        // mandatory subject. Cost and stable step ID break that exact tie.
        let candidate = STEPS
            .into_iter()
            .filter(|&s| matches!(self.branch(s), Branch::Conflict | Branch::Missing))
            .filter(|&s| {
                let record = evidence.record(s);
                record.budget_units > record.observation_cost()
            })
            .min_by_key(|&s| (evidence.record(s).observation_cost(), s));
        if let Some(step) = candidate {
            let record = evidence.record(step);
            return Stop::Observation {
                step,
                stored: record.stored_source,
                units: record.observation_cost(),
            };
        }
        for step in STEPS {
            match self.branch(step) {
                Branch::Missing | Branch::Conflict | Branch::InsufficientBudget => {
                    return Stop::Budget { step };
                }
                Branch::TimedOut => return Stop::Timeout { step },
                Branch::Unsupported => return Stop::Unsupported { step },
                Branch::Pass | Branch::Violation => {}
            }
        }
        Stop::Complete
    }
}

impl Evidence {
    pub fn record(self, step: Step) -> Record {
        match step {
            Step::A => self.a,
            Step::B => self.b,
            Step::Guest => self.guest,
        }
    }

    pub fn check(self, prior: Self) -> Result<()> {
        for step in STEPS {
            self.record(step).check(prior.record(step))?;
        }
        Ok(())
    }

    pub fn replay(self, saved: Option<(Self, Progress)>) -> Progress {
        let outcome = |step| {
            if let Some((prior, progress)) = saved
                && prior.record(step) == self.record(step)
            {
                return progress.branch(step);
            }
            self.record(step).decide(step)
        };
        let mut result = Progress {
            a: outcome(Step::A),
            b: outcome(Step::B),
            guest: outcome(Step::Guest),
            stop: Stop::Complete,
        };
        result.stop = result.choose(self);
        result
    }
}
