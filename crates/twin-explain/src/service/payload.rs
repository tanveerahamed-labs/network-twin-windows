//! Equality of opaque synthetic IDs on admitted records only. No payload
//! content, replay, cache status or inference from operation keys.
use super::*;

#[cfg(test)]
mod tests;

fn observed(event: &Event) -> Option<&str> {
    match &event.fact {
        Fact::Accepted { payload_id, .. } | Fact::Commit { payload_id, .. } => {
            payload_id.as_deref()
        }
        _ => None,
    }
}

pub(crate) fn bounds(input: &Input) -> Result<()> {
    ensure!(
        input
            .requests
            .iter()
            .filter_map(|r| r.expected_payload_id.as_deref())
            .chain(input.events.iter().filter_map(observed))
            .all(crate::valid_id),
        "invalid synthetic payload ID"
    );
    Ok(())
}

pub(crate) fn hold() -> Verdict {
    Hold
}

pub(crate) fn unasked() -> Claim {
    claim(
        Hold,
        "No expected payload identity was specified",
        &[],
        "Specify a synthetic payload ID independently of the operation key",
    )
}

pub(crate) fn bound(expected: Option<&str>, base: Verdict, identity: &Claim) -> Verdict {
    if expected.is_none() {
        Hold
    } else {
        Verdict::all([base, identity.verdict])
    }
}

// Reports of the same acceptance or transaction describe a single identity.
// Do not vote across copies, or treat a conflicting copy as a second effect.
fn compare(records: &[&Event], expected: &str) -> Verdict {
    let ids: BTreeSet<_> = records.iter().filter_map(|e| observed(e)).collect();
    if ids.len() != 1 {
        Hold
    } else if !ids.contains(expected) {
        Block
    } else if records.iter().any(|e| observed(e).is_none()) {
        Hold
    } else {
        Clear
    }
}

/// Only the service's admitted events and reconciled transactions enter here.
/// Coverage is for all declared attempts and the observed effects. Journal
/// closure, timeliness and uniqueness remain separate operation questions.
pub(super) fn evaluate(
    request: &Request,
    attempts: &[AttemptOutcome],
    transactions: &[Transaction],
    groups: &BTreeMap<&str, Vec<&Event>>,
    all: &[&Event],
) -> Claim {
    let Some(expected) = request.expected_payload_id.as_deref() else {
        return unasked();
    };
    let mut evidence = Vec::new();
    let mut accepted = BTreeSet::new();
    let mut results = Vec::new();
    for attempt in attempts {
        let records: Vec<_> = all
            .iter()
            .copied()
            .filter(|e| matches!(&e.fact, Fact::Accepted { key, .. } if key == &attempt.key))
            .collect();
        // Retry Block here means an observed initial attempt. Hold means
        // missing, cyclic, contradictory or temporally inconsistent lineage.
        if attempt.retry.verdict == Hold || records.is_empty() {
            results.push(Hold);
        } else {
            accepted.insert(&attempt.key);
            results.push(compare(&records, expected));
        }
        evidence.extend(records);
    }
    if transactions.is_empty() {
        results.push(Hold);
    }
    for tx in transactions {
        let records = &groups[tx.transaction.as_str()];
        evidence.extend_from_slice(records);
        // A discarded attempt key cannot borrow a surviving key's identity.
        // The reconciler counts duplicates only for compatible times,
        // producer identities and principal/account/target reports.
        let linked = matches!(tx.attempts.as_slice(), [key]
            if accepted.contains(key) && records.iter().all(|e| e.fact.key() == Some(key)));
        if !linked
            || tx.identity.verdict != Clear
            || tx.time.is_none()
            || tx.duplicate_reports + 1 != records.len()
        {
            results.push(Hold);
        } else {
            results.push(compare(records, expected));
        }
    }
    match Verdict::all(results) {
        Clear => claim(
            Clear,
            "All declared attempts and observed authorized effects carry the expected payload ID",
            &evidence,
            "",
        ),
        Block => claim(
            Block,
            "An accepted attempt or authorized effect carries a different payload ID",
            &evidence,
            "Investigate the mismatched acceptance or journal entry",
        ),
        Hold => claim(
            Hold,
            "Missing or conflicting acceptance, payload or authorized transaction evidence",
            &evidence,
            "Reconcile each accepted attempt and its journal reports with the expected payload ID",
        ),
    }
}

pub(super) fn example(name: &str) -> Result<Input> {
    let mut input = super::example("journal-complete")?;
    let request = &mut input.requests[0];
    request.expected_payload_id = Some("payload-7".into());
    for event in &mut input.events {
        match &mut event.fact {
            Fact::Accepted {
                key, payload_id, ..
            }
            | Fact::Commit {
                key, payload_id, ..
            } if key.request == request.id => {
                let other = match name {
                    "payload-mismatch" => event.id == "accepted-T7.2",
                    "payload-conflict" => event.id == "journal-observation-copy",
                    _ => false,
                };
                *payload_id = Some(if other { "payload-8" } else { "payload-7" }.into());
            }
            _ => {}
        }
    }
    Ok(input)
}
