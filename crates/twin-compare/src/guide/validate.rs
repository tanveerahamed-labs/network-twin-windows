use super::*;

fn text(value: &str) -> bool {
    !value.trim().is_empty() && value.len() <= 1024 && !value.chars().any(char::is_control)
}

fn ids(values: &[String], max: usize) -> bool {
    values.len() <= max
        && values.iter().all(|v| valid_id(v))
        && values.iter().collect::<BTreeSet<_>>().len() == values.len()
}

fn context(scope: &Scope) -> bool {
    [
        &scope.tenant,
        &scope.investigation,
        &scope.service,
        &scope.map,
        &scope.element,
        &scope.result_revision,
    ]
    .into_iter()
    .all(|v| valid_id(v))
}

fn valid_action(action: &Action) -> bool {
    valid_id(&action.id) && valid_id(&action.owner) && text(&action.operation)
}

fn conditions(terms: &[Condition]) -> bool {
    terms.len() <= 32
        && terms.iter().all(|term| valid_id(&term.step))
        && terms
            .iter()
            .map(|term| &term.step)
            .collect::<BTreeSet<_>>()
            .len()
            == terms.len()
}

fn validate_step(step: &Step) -> Result<()> {
    ensure!(
        valid_id(&step.id)
            && valid_id(&step.subject)
            && text(&step.question)
            && conditions(&step.requires),
        "invalid diagnostic step"
    );
    let Some(plan) = &step.plan else {
        return Ok(());
    };
    ensure!(
        plan.max_age > 0 && plan.deadline > 0,
        "invalid freshness or deadline"
    );
    ensure!(
        (1..=16).contains(&plan.actions.len())
            && plan.actions.iter().any(|a| a.purpose == Purpose::Observe)
            && plan.actions.iter().all(valid_action)
            && plan
                .actions
                .iter()
                .map(|a| &a.id)
                .collect::<BTreeSet<_>>()
                .len()
                == plan.actions.len(),
        "invalid observation actions"
    );
    ensure!(
        (1..=64).contains(&plan.outcomes.len())
            && plan
                .outcomes
                .iter()
                .all(|o| valid_id(&o.signal) && conditions(&o.requires))
            && plan
                .outcomes
                .iter()
                .map(|o| &o.signal)
                .collect::<BTreeSet<_>>()
                .len()
                == plan.outcomes.len(),
        "invalid result alternatives"
    );
    if let Some(subjects) = &plan.mandatory_subjects {
        ensure!(ids(subjects, 256), "invalid affected subjects");
    }
    Ok(())
}

pub(super) fn dependencies(step: &Step) -> impl Iterator<Item = &Condition> {
    step.requires.iter().chain(
        step.plan
            .iter()
            .flat_map(|plan| &plan.outcomes)
            .flat_map(|o| &o.requires),
    )
}

/// Stable topological order, including edges used to narrow outcomes.
pub(super) fn order(case: &Investigation) -> Result<Vec<&Step>> {
    let Procedure {
        focus,
        version,
        symptom,
        ticket_references,
        required_steps,
        steps,
    } = &case.procedure;
    ensure!(
        &case.selected == focus
            && context(focus)
            && valid_id(version)
            && text(symptom)
            && ids(ticket_references, 64)
            && case.now >= focus.as_of,
        "selected investigation unavailable"
    );
    if let Some(ticket) = &case.ticket {
        ensure!(
            &ticket.focus == focus
                && &ticket.version == version
                && ticket_references.contains(&ticket.reference),
            "selected investigation unavailable"
        );
    }
    ensure!(
        (1..=256).contains(&steps.len())
            && case.permits.len() <= 1024
            && case.evidence.len() <= 4096,
        "investigation outside supported bounds"
    );
    let mut all = BTreeMap::new();
    for step in steps {
        validate_step(step)?;
        ensure!(
            all.insert(&step.id, step).is_none(),
            "duplicate diagnostic step"
        );
    }
    ensure!(
        ids(required_steps, 256) && required_steps.iter().all(|s| all.contains_key(s)),
        "invalid required diagnostic steps"
    );
    let mut permits = BTreeSet::new();
    for p in &case.permits {
        ensure!(
            valid_id(&p.id)
                && permits.insert(&p.id)
                && context(&p.focus)
                && valid_id(&p.version)
                && all.contains_key(&p.step)
                && valid_id(&p.subject)
                && valid_action(&p.action)
                && p.starts < p.expires,
            "invalid observation permit"
        );
    }
    let mut observations = BTreeSet::new();
    let mut references = 0usize;
    for e in &case.evidence {
        ensure!(
            valid_id(&e.id)
                && observations.insert(&e.id)
                && context(&e.focus)
                && valid_id(&e.version)
                && all.contains_key(&e.step)
                && valid_id(&e.subject)
                && valid_id(&e.observer)
                && e.observed_at < e.expires
                && valid_id(&e.signal),
            "invalid observation"
        );
        if let Some(install) = &e.installation {
            references = references.saturating_add(install.resolves.len());
            ensure!(
                references <= 16_384
                    && valid_id(&install.installed_revision)
                    && install.resolves.len() >= 2
                    && ids(&install.resolves, 4096),
                "invalid installation record"
            );
        }
    }
    let mut pending = BTreeMap::new();
    for step in steps {
        let deps: BTreeSet<_> = dependencies(step).map(|c| &c.step).collect();
        ensure!(
            deps.iter().all(|id| all.contains_key(id)),
            "unknown procedure dependency"
        );
        pending.insert(&step.id, deps);
    }
    let mut ordered = Vec::with_capacity(steps.len());
    while !pending.is_empty() {
        let next = pending
            .iter()
            .find(|(_, deps)| deps.is_empty())
            .map(|(&id, _)| id)
            .ok_or_else(|| anyhow::anyhow!("cyclic procedure dependency"))?;
        pending.remove(next);
        for deps in pending.values_mut() {
            deps.remove(next);
        }
        ordered.push(all[next]);
    }
    Ok(ordered)
}

pub(super) fn findings(rows: &[Finding]) -> Result<()> {
    ensure!(
        (1..=4096).contains(&rows.len()),
        "expected 1 to 4096 computed findings"
    );
    let mut seen = BTreeSet::new();
    let mut bytes = 0usize;
    for row in rows {
        ensure!(
            !row.id.is_empty()
                && row.id.len() <= 96
                && row.id.bytes().all(|b| b.is_ascii_graphic())
                && seen.insert(&row.id),
            "invalid or duplicate computed finding ID"
        );
        ensure!(row.witnesses.len() <= 4096, "too many finding witnesses");
        for part in [&row.id, &row.subject, &row.stage, &row.reason, &row.next]
            .into_iter()
            .chain(&row.witnesses)
        {
            bytes = bytes.saturating_add(part.len().saturating_add(1));
            ensure!(
                part.len() <= 16384 && bytes <= 16 * 1024 * 1024,
                "finding data exceeds review bounds"
            );
        }
    }
    Ok(())
}
