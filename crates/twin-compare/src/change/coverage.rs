//! Compare the actual review scopes and their evidence after reopening.
//! A valid v1 approval says nothing about sites. Missing information on
//! either side, including two v1 reviews, cannot establish equivalence.
use super::{Current, Decision, Input, Verdict, canonical, evaluate, id_list, synthetic_example};
use Verdict::{Block, Clear, Hold};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Deserializer, Serialize};

pub(super) const V1: &str = "s3-effective-review/1";
pub(super) const V2: &str = "s3-effective-review/2";

// Only an absent key receives the serde default. A present null, scalar
// or partial set cannot stand in for a historical omission or an empty set.
pub(super) fn read_sites<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<String>>, D::Error> {
    let sites = Vec::<String>::deserialize(deserializer)?;
    validate(&sites).map_err(serde::de::Error::custom)?;
    Ok(Some(sites))
}

fn validate(sites: &[String]) -> Result<()> {
    ensure!(
        id_list(sites, 128, false),
        "covered_sites requires up to 128 distinct site identifiers"
    );
    Ok(())
}

pub(super) fn canonical_sites(input: &Input) -> Result<Option<Vec<String>>> {
    let Some(sites) = &input.covered_sites else {
        return Ok(None);
    };
    validate(sites)?;
    let mut sites = sites.clone();
    sites.sort();
    Ok(Some(sites))
}

/// Describe the declaration alone. Only the evaluator can say whether
/// the votes bind it, including after somebody edits an example.
pub fn describe(input: &Input) -> String {
    match canonical_sites(input) {
        Ok(None) => "v1 covered_sites missing (outside this approval)".into(),
        Ok(Some(sites)) if sites.is_empty() => "v2 covered_sites explicitly empty []".into(),
        Ok(Some(sites)) => format!("v2 covered_sites declared [{}]", sites.join(", ")),
        Err(_) => "invalid covered_sites".into(),
    }
}

/// Separate fixtures leave the published legacy study and its cases intact.
pub const EXAMPLES: &[&str] = &["empty", "known", "known-reordered", "different"];

/// Only fixed synthetic examples mint votes. There is no path from a user's
/// supplied review or site list to a new decision.
pub fn example(name: &str) -> Result<Input> {
    let sites = match name {
        "empty" => vec![],
        "known" => vec!["east".into(), "west".into()],
        "known-reordered" => vec!["west".into(), "east".into()],
        "different" => vec!["east".into(), "north".into()],
        _ => bail!("unknown site coverage example"),
    };
    synthetic_example("baseline", Some(sites))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Evidence {
    pub record_version: &'static str,
    pub record: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub covered_sites: Option<Vec<String>>,
    pub decision: Verdict,
    pub approval: Verdict,
    pub counted_votes: Vec<Decision>,
    pub stale: Vec<String>,
    pub rejected: Vec<String>,
    pub waivers: Vec<String>,
    pub current: Current,
}

impl Evidence {
    fn review(input: &Input) -> Result<Self> {
        let report = evaluate(input)?;
        // The ledger is unordered. Keep every observation and every value,
        // including observations which do not alter the technical record.
        let mut current = input.current.clone();
        current.reads.sort();
        current.revoked.sort();
        Ok(Self {
            record_version: if report.covered_sites.is_some() {
                V2
            } else {
                V1
            },
            record: report.record,
            covered_sites: report.covered_sites,
            decision: report.decision,
            approval: report.approval,
            counted_votes: report.counted_votes,
            stale: report.stale,
            rejected: report.rejected,
            waivers: report.waivers,
            current,
        })
    }

    fn eligible(&self) -> bool {
        self.decision == Clear
            && self.approval == Clear
            && self.stale.is_empty()
            && self.rejected.is_empty()
            && self.waivers.is_empty()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Comparison {
    pub decision: Verdict,
    pub reason: String,
    pub left: Evidence,
    pub right: Evidence,
}

/// Compare two independently reopened inputs. Re-evaluate both before
/// comparing. No saved assertion of approval or precomputed display label
/// can substitute for the typed plan, current evidence and counted votes.
pub fn compare(left: &Input, right: &Input) -> Result<Comparison> {
    let a = Evidence::review(left)?;
    let b = Evidence::review(right)?;
    let (decision, reason) = if a.covered_sites.is_none() || b.covered_sites.is_none() {
        (
            Hold,
            "Missing covered_sites coverage. An older approval cannot establish site equivalence.",
        )
    } else if !a.eligible() || !b.eligible() {
        (
            Hold,
            "Both reviews require current evidence and valid approval without outstanding decisions.",
        )
    } else if a.covered_sites != b.covered_sites {
        (Block, "The approved covered_sites sets differ.")
    } else if a.record != b.record || canonical(&left.plan)? != canonical(&right.plan)? {
        (Block, "The reviewed plans or effective records differ.")
    } else if a.current != b.current {
        (Block, "The review intervals or dependency evidence differ.")
    } else if a.counted_votes != b.counted_votes {
        (Block, "The counted approval decisions differ.")
    } else {
        (
            Clear,
            "Equal approved scope, including covered_sites, plan, evidence and votes.",
        )
    };
    Ok(Comparison {
        decision,
        reason: reason.into(),
        left: a,
        right: b,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{case, change, intake};
    use serde_json::{json, to_vec};
    use std::sync::atomic::AtomicBool;

    fn document(input: Input) -> Result<Vec<u8>> {
        let mut doc = case::Document::example(case::Study::Change, "baseline")?;
        doc.evidence = case::Evidence::Change(Box::new(input));
        Ok(to_vec(&doc)?)
    }

    fn reopen(bytes: &[u8]) -> Result<Input> {
        let read = intake::receive(intake::QUESTION, bytes)?;
        assert_eq!(read.normal, bytes);
        let doc = case::Document::parse(&read.normal)?;
        let output = case::Output::evaluate(&doc, &AtomicBool::new(false))?;
        assert_eq!(output.decision, Clear);
        assert!(output.synthetic_only && !output.approval_to_execute && !output.external_actions);
        let case::Evidence::Change(input) = doc.evidence else {
            bail!("unexpected study");
        };
        let report = output.change()?;
        assert_eq!(report.covered_sites, canonical_sites(&input)?);
        assert_eq!(report.approval, Clear);
        assert_eq!(report.counted_votes.len(), 2);
        assert_eq!(report.observation_plan.preflight, report.record);
        assert!(
            report
                .counted_votes
                .iter()
                .all(|d| d.record == report.record)
        );
        Ok(*input)
    }

    fn both(a: &Input, b: &Input, expected: Verdict) -> Result<Comparison> {
        let forward = compare(a, b)?;
        let backward = compare(b, a)?;
        assert_eq!(forward.decision, expected);
        assert_eq!(backward.decision, expected);
        assert_eq!(forward.reason, backward.reason);
        assert_eq!(forward.left, backward.right);
        assert_eq!(forward.right, backward.left);
        Ok(forward)
    }

    #[test]
    fn legacy_is_read_twice_without_upgrading_or_equating_it_to_empty() -> Result<()> {
        let old = case::Document::example(case::Study::Change, "baseline")?;
        let bytes = to_vec(&old)?;
        let first = reopen(&bytes)?;
        let second = reopen(&bytes)?;
        assert_eq!(first, second);
        assert!(!serde_json::to_string(&first)?.contains("covered_sites"));
        assert!(!serde_json::to_string(&evaluate(&first)?)?.contains("covered_sites"));
        let empty = reopen(&document(example("empty")?)?)?;
        assert_eq!(first.plan, empty.plan);
        assert_eq!(first.current, empty.current);
        assert_ne!(describe(&first), describe(&empty));
        let gap = both(&first, &empty, Hold)?;
        assert_eq!(
            (gap.left.record_version, gap.right.record_version),
            (V1, V2)
        );
        assert_eq!(gap.left.covered_sites, None);
        assert_eq!(gap.right.covered_sites, Some(vec![]));
        assert_ne!(gap.left.record, gap.right.record);
        assert_ne!(gap.left.counted_votes[0].id, gap.right.counted_votes[0].id);
        both(&first, &second, Hold)?;
        both(&empty, &empty, Clear)?;
        assert_eq!(document(first)?, bytes);
        assert_eq!(document(second)?, bytes);
        Ok(())
    }

    #[test]
    fn independently_read_equal_site_sets_match_and_known_changes_do_not() -> Result<()> {
        let a = reopen(&document(example("known")?)?)?;
        let b = reopen(&document(example("known-reordered")?)?)?;
        assert_ne!(a.covered_sites, b.covered_sites);
        let equal = both(&a, &b, Clear)?;
        assert_eq!(equal.left, equal.right);
        let different = reopen(&document(example("different")?)?)?;
        let changed = both(&a, &different, Block)?;
        assert_ne!(changed.left.record, changed.right.record);
        both(&a, &example("empty")?, Block)?;
        both(&a, &change::example("baseline")?, Hold)?;
        Ok(())
    }

    #[test]
    fn edited_fields_never_refresh_or_transfer_votes() -> Result<()> {
        let old = change::example("baseline")?;
        let empty = example("empty")?;
        let known = example("known")?;
        let other = example("different")?;
        for (source, target) in [
            (&old, &empty),
            (&empty, &old),
            (&empty, &known),
            (&known, &empty),
            (&known, &other),
        ] {
            let mut edited = source.clone();
            edited.covered_sites.clone_from(&target.covered_sites);
            let before = to_vec(&edited)?;
            let result = evaluate(&edited)?;
            assert_eq!(result.record, evaluate(target)?.record);
            assert_eq!(result.approval, Hold);
            assert!(result.counted_votes.is_empty());
            assert_eq!(result.stale.len(), 2);
            both(&edited, target, Hold)?;
            assert_eq!(before, to_vec(&edited)?);
        }
        Ok(())
    }

    #[test]
    fn matching_records_alone_cannot_establish_equal_approval_or_evidence() -> Result<()> {
        let a = example("known")?;
        let mut b = a.clone();
        b.current.reads[0].evidence = "different-observation".into();
        let reads = both(&a, &b, Block)?;
        assert_eq!(reads.left.record, reads.right.record);
        b = a.clone();
        b.decisions[0].until -= 1;
        let votes = both(&a, &b, Block)?;
        assert_eq!(votes.left.record, votes.right.record);
        b.decisions.clear();
        both(&b, &b, Hold)?;
        b = a.clone();
        b.current.reads.clear();
        both(&b, &b, Hold)?;
        Ok(())
    }

    #[test]
    fn an_explicit_null_or_invalid_site_list_is_never_legacy() -> Result<()> {
        let mut doc =
            serde_json::to_value(case::Document::example(case::Study::Change, "baseline")?)?;
        for invalid in [
            json!(null),
            json!(""),
            json!([""]),
            json!(["east", "east"]),
            json!([null]),
        ] {
            doc["evidence"]["input"]["covered_sites"] = invalid;
            assert!(intake::receive(intake::QUESTION, &to_vec(&doc)?).is_err());
        }
        let mut typed = example("known")?;
        typed.covered_sites = Some((0..129).map(|i| format!("site-{i}")).collect());
        assert!(evaluate(&typed).is_err());
        assert!(compare(&typed, &typed).is_err());
        Ok(())
    }
}
