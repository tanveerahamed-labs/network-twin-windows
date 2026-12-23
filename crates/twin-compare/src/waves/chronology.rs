use super::*;

/// Both replay and proposal review use the admitted event set, never future rows.
/// Keep issue timing independent of whether the work has since settled.
pub(crate) fn issue_windows<'a>(
    step: &Step,
    receipts: &'a [Receipt],
    histories: &'a [History],
    disputed: impl Fn(&str) -> bool,
) -> Vec<IssueWindow<'a>> {
    let mut rows: Vec<_> = receipts
        .iter()
        .filter(|r| {
            r.step == step.id && r.scope == step.scope && r.actor == step.actor && !disputed(&r.id)
        })
        .collect();
    rows.sort_by_key(|r| (r.issued_at, r.received_at.unwrap_or(r.at), &r.id));
    let mut windows = BTreeMap::new();
    for &r in &rows {
        let issue = windows.entry(r.operation.as_str()).or_insert(IssueWindow {
            operation: &r.operation,
            lower: Some(r.issued_at),
            upper: r.issued_at,
            lower_witness: Some(&r.id),
            upper_witness: &r.id,
            known: r.received_at.unwrap_or(r.at),
        });
        // Two asserted issue times conflict even if both preceded the sample.
        if issue.lower != Some(r.issued_at) {
            issue.lower = Some(r.issued_at);
            issue.lower_witness = Some(&r.id);
            issue.known = issue.known.max(r.received_at.unwrap_or(r.at));
        }
    }
    let mut snapshots: Vec<_> = histories
        .iter()
        .filter(|h| {
            h.step == step.id
                && h.scope == step.scope
                && h.observer == step.controller_observer
                && !disputed(&h.id)
        })
        .collect();
    snapshots.sort_by_key(|h| (h.at, h.received_at.unwrap_or(h.at), &h.id));
    let mut receipts = rows.into_iter().peekable();
    let mut seen = BTreeSet::new();
    let mut through: Option<&History> = None;
    for group in snapshots.chunk_by(|a, b| a.at == b.at) {
        let first = group[0];
        while receipts.peek().is_some_and(|r| r.issued_at <= first.at) {
            let r = receipts.next().expect("checked receipt");
            seen.insert(r.operation.as_str());
        }
        for &h in group {
            let known = h.received_at.unwrap_or(h.at);
            for op in &h.operations {
                seen.insert(op.id.as_str());
                let issue = windows
                    .entry(op.id.as_str())
                    .or_insert_with(|| IssueWindow {
                        operation: &op.id,
                        // The earlier snapshot strictly precedes this observation.
                        lower: through.map(|b| b.at + 1),
                        upper: h.at,
                        lower_witness: through.map(|b| b.id.as_str()),
                        upper_witness: &h.id,
                        known: through.map_or(known, |b| known.max(b.received_at.unwrap_or(b.at))),
                    });
                if h.at < issue.upper {
                    issue.upper = h.at;
                    issue.upper_witness = &h.id;
                    issue.known = issue.known.max(known);
                }
            }
        }
        // History operation IDs are unique within a validated snapshot. Since
        // seen is cumulative, equal counts prove coverage of the entire union,
        // including work known from receipts and previously settled operations.
        // Simultaneous competing snapshots cannot establish absence.
        if group.len() == 1 && first.complete && seen.len() == first.operations.len() {
            through = Some(first);
        }
    }
    windows.into_values().collect()
}
