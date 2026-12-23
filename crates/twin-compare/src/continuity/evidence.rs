//! Append-only issuer reads, independent review decisions and observations.
use super::*;

#[derive(Default)]
pub(super) struct Ledger {
    shared: BTreeMap<String, Vec<change::Read>>,
    votes: BTreeSet<String>,
    reads: BTreeMap<String, change::Read>,
}

impl Ledger {
    /// A shared dependency has one evidence history. A service cannot hide a
    /// later revision, nor use one witness ID for two different observations.
    pub(super) fn check(&mut self, input: &change::Input, row: &Row) -> Result<()> {
        ensure!(
            input
                .decisions
                .iter()
                .all(|d| self.votes.insert(d.id.clone())),
            "decision identifier reused across services"
        );
        let mut ids = BTreeSet::new();
        for r in &input.current.reads {
            ensure!(
                r.known <= row.at
                    && ids.insert(&r.evidence)
                    && row
                        .closure
                        .iter()
                        .any(|d| d.id == r.dependency && d.issuer == r.issuer),
                "undeclared, duplicate or future read"
            );
            ensure!(
                self.reads
                    .entry(r.evidence.clone())
                    .or_insert_with(|| r.clone())
                    == r,
                "evidence identity refers to different readings"
            );
        }
        for d in &row.closure {
            let reads: Vec<_> = input
                .current
                .reads
                .iter()
                .filter(|r| r.dependency == d.id)
                .cloned()
                .collect();
            ensure!(
                self.shared
                    .entry(d.id.clone())
                    .or_insert_with(|| reads.clone())
                    == &reads,
                "shared dependency has different supplied histories"
            );
        }
        Ok(())
    }
}

fn latest<'a>(input: &'a change::Input, d: &change::Dependency, at: u64) -> Vec<&'a change::Read> {
    let mut latest: Vec<&change::Read> = vec![];
    for read in &input.current.reads {
        if read.dependency != d.id
            || read.issuer != d.issuer
            || read.known > at
            || read.at < d.valid_from
            || read.at >= d.valid_until
        {
            continue;
        }
        if let Some(old) = latest.first() {
            if read.at < old.at {
                continue;
            }
            if read.at > old.at {
                latest.clear();
            }
        }
        latest.push(read);
    }
    latest
}

fn status(d: &change::Dependency, rows: &[&change::Read], at: u64) -> Verdict {
    if at < d.valid_from
        || at >= d.valid_until
        || rows.is_empty()
        || rows
            .iter()
            .any(|r| r.expires <= at || r.revision != rows[0].revision)
    {
        Hold
    } else if rows[0].revision != d.revision {
        Block
    } else {
        Clear
    }
}

pub(super) fn at_cut(input: &change::Input, d: &change::Dependency, root: &Root) -> Dependency {
    let now = input.current.now_through;
    let rows = latest(input, d, now);
    Dependency {
        id: d.id.clone(),
        issuer: d.issuer.clone(),
        kind: root.kind,
        requires: root.requires.clone(),
        expected: d.revision.clone(),
        modeled: None,
        observed: rows
            .iter()
            .map(|r| r.revision.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        evidence: rows.iter().map(|r| r.evidence.clone()).collect(),
        verdict: status(d, &rows, now),
    }
}

/// Recheck the discrete points where evidence could change. A fresh matching
/// read cannot retroactively bridge an interval with no eligible evidence.
pub(super) fn uninterrupted(input: &change::Input, d: &change::Dependency, start: u64) -> bool {
    let end = input.current.now_through;
    if start > end || start < d.valid_from || end >= d.valid_until {
        return false;
    }
    let mut cuts = BTreeSet::from([start, end]);
    for r in &input.current.reads {
        if r.dependency != d.id
            || r.issuer != d.issuer
            || !(d.valid_from..d.valid_until).contains(&r.at)
        {
            continue;
        }
        if r.known >= start && r.known <= end && r.revision != d.revision {
            return false;
        }
        for t in [r.known, r.expires] {
            if t > start && t <= end {
                cuts.insert(t);
            }
        }
    }
    cuts.into_iter()
        .all(|t| status(d, &latest(input, d, t), t) == Clear)
}

pub(super) fn votes(
    input: &change::Input,
    review: &mut change::Report,
    dependencies: Verdict,
    previous: Option<&Active>,
    selector: (&str, u64),
) -> Result<Vec<String>> {
    let mut stale: BTreeSet<String> = review.stale.iter().cloned().collect();
    if let Some(p) = previous {
        stale.extend(p.row.stale.iter().cloned());
    }
    for d in &input.decisions {
        if d.action != change::Action::Approve || stale.contains(&d.id) {
            continue;
        }
        if dependencies != Clear
            || !review.approvals.contains(&d.reviewer)
            || !input.plan.dependencies.iter().all(|dep| {
                // A valid old read of the same population does not prove
                // the new capture was supported when this reviewer voted.
                uninterrupted(input, dep, d.at)
                    && (dep.id != selector.0
                        || latest(input, dep, d.at).iter().all(|r| r.at >= selector.1))
            })
        {
            stale.insert(d.id.clone());
        }
    }
    // Recompute the quorum, vetoes and action deadline together. The original
    // decision ledger remains immutable. Staleness belongs to a decision ID,
    // never to another vote or rejection made by the same reviewer.
    if stale.len() > review.stale.len() {
        let mut eligible = input.clone();
        eligible.decisions.retain(|d| !stale.contains(&d.id));
        let filtered = change::evaluate(&eligible)?;
        ensure!(
            filtered.record == review.record,
            "filtering decisions changed the technical record"
        );
        *review = filtered;
    }
    Ok(stale.into_iter().collect())
}
