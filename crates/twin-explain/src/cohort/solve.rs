use super::*;

pub(super) fn row(
    worlds: &[NetworkWorld],
    ledger: &capacity::VectorReview,
    aliases: &[(flow::Subject, String)],
    work: &model::Work,
    group: usize,
    vector: usize,
) -> Row {
    let w = &worlds[work.flow_world];
    let slots = &ledger.worlds[work.ledger_world];
    let selection = &slots.selections[vector];
    let members: Vec<_> = selection
        .positions
        .iter()
        .enumerate()
        .map(|(source, &position)| {
            let (subject, member, physical_id, verdict) = match position {
                capacity::Position::Reject => (None, None, None, Block),
                capacity::Position::Server(n) => {
                    let s = aliases[n].0;
                    let verdict = w
                        .traces
                        .iter()
                        .find(|t| t.subject == s)
                        .map_or(Hold, |t| t.packet);
                    let pool = &ledger.supply[slots.evidence].snapshot.servers[n];
                    (
                        Some(s),
                        Some(aliases[n].1.clone()),
                        Some(pool.physical_id.clone()),
                        verdict,
                    )
                }
            };
            let request = &ledger.sources[source];
            Member {
                source,
                request_id: request.request_id.clone(),
                tenant: request.tenant.clone(),
                subject,
                member,
                physical_id,
                verdict,
            }
        })
        .collect();
    let network = Verdict::all(
        members
            .iter()
            .filter(|m| m.subject.is_some())
            .map(|m| m.verdict),
    );
    let delivery = Verdict::all([network, selection.feasibility.into()]);
    Row {
        implementation: slots.implementation.clone(),
        flow_world: work.flow_world,
        evidence: slots.evidence,
        group,
        vector,
        members,
        selection: selection.clone(),
        network,
        controls: w.controls,
        delivery,
        result: Verdict::all([delivery, w.controls]),
    }
}

fn summarize(report: &Report, work: &model::Work, slots: &capacity::VectorWorld) -> Group {
    let network = &report.network_worlds[work.flow_world];
    let first_row = work.first_row;
    let declared_rows = slots.selections.len();
    let start = first_row.min(report.rows.len());
    let end = (first_row + declared_rows).min(report.rows.len());
    let rows = &report.rows[start..end];
    let open = !slots.complete || rows.len() < declared_rows;
    let delivery = Verdict::all(rows.iter().map(|r| r.delivery).chain(open.then_some(Hold)));
    let universal = Verdict::all([delivery, network.controls]);
    let possible = if rows.iter().any(|r| r.delivery == Clear) {
        Clear
    } else if open || rows.iter().any(|r| r.delivery == Hold) {
        Hold
    } else {
        Block
    };
    Group {
        flow_world: work.flow_world,
        evidence: slots.evidence,
        implementation: slots.implementation.clone(),
        installed: work.installed,
        guaranteed: work.guaranteed,
        scheduled: slots.scheduled.clone(),
        intervals: slots.intervals.clone(),
        retained: slots.retained.clone(),
        selector_complete: slots.complete,
        declared_rows,
        first_row,
        evaluated_rows: rows.len(),
        delivery,
        universal,
        existence: Verdict::all([possible, network.controls]),
        prescribed: Verdict::all([universal, network.all_branches]),
    }
}

pub(super) fn reduce(report: &mut Report, plan: &model::Plan, ledger: &capacity::VectorReview) {
    report.groups = plan
        .groups
        .iter()
        .map(|work| summarize(report, work, &ledger.worlds[work.ledger_world]))
        .collect();
    let installed = || report.groups.iter().filter(|g| g.installed);
    report.current = Verdict::across(installed().map(|g| g.universal));
    report.delivery = Verdict::across(installed().map(|g| g.delivery));
    report.prescribed = Verdict::across(installed().map(|g| g.prescribed));
    report.existence = Verdict::across(installed().map(|g| g.existence));
    // Installation and timing are universally quantified only for the
    // explicit guarantee. Competing network/supply observations are evidence
    // alternatives. Preserve their correlation and compare whole answers.
    let mut guarantees = BTreeMap::new();
    for g in report.groups.iter().filter(|g| g.guaranteed) {
        let result = guarantees
            .entry((g.flow_world, g.evidence))
            .or_insert(Clear);
        *result = Verdict::all([*result, g.universal]);
    }
    report.robust = Verdict::across(guarantees.into_values());
    report.limitations.extend([
        "All consumers use one frozen warehouse network profile. Tenant and request identify each reservation. No queue, migration, substitution or extra delivery attempt.",
        "Current requires every permitted dispatch, its selected paths, slot admission, guest denial, X isolation and explicit named controls. Prescribed also requires both A and B.",
        "Existence asks for a satisfying vector per possible installation and observation. Robust covers named guarantees across all declared timing and release alternatives within each network and supply observation.",
        "The network cut and the ledger cut are fixed independently. Only the declared observations and timing alternatives are modeled. Actual delivery, commit and fulfillment need separate evidence.",
    ].map(str::to_owned));
    if ledger.guarantee.is_empty() {
        report
            .limitations
            .push("No robustness guarantee was requested.".into());
    }
    if ledger.supply[0].status == capacity::SupplyUse::StaleGeneration {
        report
            .limitations
            .push("The primary generation is stale. No usable supply is inferred.".into());
    }
    report.next_steps.push(match report.current {
        Clear => "Verify the installed selector and actual outcomes before relying on this modeled result.",
        Block => "Inspect the failing vector, its bound members, controls and physical peaks.",
        Hold => "Resolve the open selector, network, supply or timing evidence and replay.",
    }.into());
}
