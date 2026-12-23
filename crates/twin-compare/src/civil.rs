//! Validity of one piece of evidence over [from, until), on an explicit clock.
//! Source spellings stay in the input. Reports contain only canonical UTC values.
//! No operating-system zone, current time, or locale enters the calculation.
use crate::valid_id;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Deserializer, Serialize, de};
use std::{fmt, marker::PhantomData};

#[cfg(test)]
mod tests;
mod timestamp;

pub const CASES: &[&str] = &["fold-offset", "fold-utc", "millisecond"];
pub const MAX_AT: usize = 256;

/// Use YYYY-MM-DDTHH:MM:SS with optional 1–3 fractional digits followed by
/// Z or a numeric offset (e.g. -04:00). Query order and duplicates are retained.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub evidence: String,
    pub from: String,
    pub until: String,
    #[serde(deserialize_with = "samples")]
    pub at: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instant {
    pub utc: String,
    pub unix_ms: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Validity {
    BeforeStart,
    WithinInterval,
    AtOrAfterEnd,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub at: Instant,
    pub valid: bool,
    pub reason: Validity,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub evidence: String,
    pub from: Instant,
    pub until: Instant,
    #[serde(deserialize_with = "samples")]
    pub decisions: Vec<Decision>,
}

// Enforce the cap while reading arrays, even when no size hint is supplied.
fn samples<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> std::result::Result<Vec<T>, D::Error> {
    struct Samples<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> de::Visitor<'de> for Samples<T> {
        type Value = Vec<T>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(formatter, "between 1 and {MAX_AT} samples")
        }

        fn visit_seq<A: de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Vec<T>, A::Error> {
            let mut result = Vec::new();
            while let Some(value) = seq.next_element()? {
                if result.len() == MAX_AT {
                    return Err(de::Error::invalid_length(MAX_AT + 1, &self));
                }
                result.push(value);
            }
            if result.is_empty() {
                return Err(de::Error::invalid_length(0, &self));
            }
            Ok(result)
        }
    }
    deserializer.deserialize_seq(Samples(PhantomData))
}

pub fn evaluate(input: &Input) -> Result<Report> {
    ensure!(valid_id(&input.evidence), "invalid evidence identifier");
    ensure!(
        (1..=MAX_AT).contains(&input.at.len()),
        "expected 1 to {MAX_AT} query instants"
    );
    let from = timestamp::parse(&input.from).context("invalid inclusive start (from)")?;
    let until = timestamp::parse(&input.until).context("invalid exclusive end (until)")?;
    ensure!(
        from.unix_ms < until.unix_ms,
        "from must precede until in UTC"
    );
    let mut decisions = Vec::with_capacity(input.at.len());
    for (index, sample) in input.at.iter().enumerate() {
        let at = timestamp::parse(sample)
            .with_context(|| format!("invalid query instant at[{index}]"))?;
        let reason = if at.unix_ms < from.unix_ms {
            Validity::BeforeStart
        } else if at.unix_ms >= until.unix_ms {
            Validity::AtOrAfterEnd
        } else {
            Validity::WithinInterval
        };
        decisions.push(Decision {
            at,
            valid: reason == Validity::WithinInterval,
            reason,
        });
    }
    Ok(Report {
        evidence: input.evidence.clone(),
        from,
        until,
        decisions,
    })
}

pub fn example(name: &str) -> Result<Input> {
    let (from, until, at) = match name {
        "fold-offset" | "fold-utc" => {
            let (start, end) = if name == "fold-offset" {
                ("2026-11-01T01:15:00-04:00", "2026-11-01T01:15:00-05:00")
            } else {
                ("2026-11-01T05:15:00Z", "2026-11-01T06:15:00Z")
            };
            (
                start,
                end,
                [
                    "2026-11-01T05:14:59Z",
                    "2026-11-01T05:15:00Z",
                    "2026-11-01T06:14:59Z",
                    "2026-11-01T06:15:00Z",
                ],
            )
        }
        "millisecond" => (
            "2026-11-01T01:15:00.001-04:00",
            "2026-11-01T01:15:00.002-04:00",
            [
                "2026-11-01T05:15:00.000Z",
                "2026-11-01T05:15:00.001Z",
                "2026-11-01T05:15:00.002Z",
                "2026-11-01T01:15:00.001-05:00",
            ],
        ),
        _ => bail!("unknown civil time example"),
    };
    Ok(Input {
        evidence: "observation-1".into(),
        from: from.into(),
        until: until.into(),
        at: at.into_iter().map(String::from).collect(),
    })
}
