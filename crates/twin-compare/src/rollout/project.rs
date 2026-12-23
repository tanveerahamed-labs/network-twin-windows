use super::*;

fn row(
    key: Key,
    item: &Item,
    observations: &BTreeMap<&str, &Observation>,
    same_subject: &[&Observation],
) -> Result<Row> {
    let references: BTreeSet<_> = item.references.iter().map(String::as_str).collect();
    let mut supporting = Vec::new();
    let mut opposing = Vec::new();
    let mut mismatched = Vec::new();
    let mut unresolved = Vec::new();
    let mut resolved = Vec::new();
    for id in &references {
        let Some(obs) = observations.get(id).copied() else {
            unresolved.push((*id).to_owned());
            continue;
        };
        resolved.push(obs);
        if obs.subject != key {
            mismatched.push(obs.id.clone());
        } else if obs.operational {
            supporting.push(obs.id.clone());
        } else {
            opposing.push(obs.id.clone());
        }
    }
    // No credit for an unlinked positive. A contradictory reading must also
    // remain visible when a source omits its ID from an item's references.
    let omitted: Vec<_> = same_subject
        .iter()
        .copied()
        .filter(|obs| !references.contains(obs.id.as_str()))
        .collect();
    let ready = !supporting.is_empty()
        && opposing.is_empty()
        && mismatched.is_empty()
        && unresolved.is_empty()
        && omitted.is_empty();
    let facts = fingerprint(&(
        "rollout-row/1",
        &key,
        &item.display_name,
        &item.hostname,
        &item.management_address,
        references,
        resolved,
        &omitted,
        ready,
    ))?;
    Ok(Row {
        key,
        display_name: item.display_name.clone(),
        hostname: item.hostname.clone(),
        management_address: item.management_address.clone(),
        selected: false,
        ready,
        supporting,
        opposing,
        mismatched,
        unresolved,
        unreferenced: omitted.iter().map(|obs| obs.id.clone()).collect(),
        facts,
    })
}

pub fn evaluate(input: &Input) -> Result<Report> {
    validate::input(input)?;
    let by_id: BTreeMap<_, _> = input
        .observations
        .iter()
        .map(|obs| (obs.id.as_str(), obs))
        .collect();
    let mut by_subject: BTreeMap<&Key, Vec<&Observation>> = BTreeMap::new();
    for obs in by_id.values().copied() {
        by_subject.entry(&obs.subject).or_default().push(obs);
    }
    let observations: Vec<_> = by_id.values().copied().cloned().collect();
    let mut phases = Vec::new();
    let mut rows = Vec::new();
    let mut inventory = BTreeMap::new();
    for phase in &input.phases {
        phases.push(phase.id.clone());
        for item in &phase.items {
            let key = item.key(&input.scope, &phase.id);
            let exact = by_subject.get(&key).map(Vec::as_slice).unwrap_or_default();
            let row = row(key, item, &by_id, exact)?;
            inventory.insert(row.key.clone(), row.facts.clone());
            rows.push(row);
        }
    }
    let mut selection = input.selection.clone();
    let requested: Vec<_> = match &mut selection {
        Selection::All => inventory.keys().cloned().collect(),
        Selection::None => vec![],
        Selection::Keys(keys) => {
            keys.sort();
            keys.clone()
        }
    };
    let missing: Vec<_> = requested
        .iter()
        .filter(|key| !inventory.contains_key(*key))
        .cloned()
        .collect();
    let mut selected_count = 0;
    let mut ready = !requested.is_empty() && missing.is_empty();
    for row in &mut rows {
        row.selected = requested.binary_search(&row.key).is_ok();
        if row.selected {
            selected_count += 1;
            ready &= row.ready;
        }
    }

    // Include empty phase identities and all evidence, including observations
    // that no current row references. Structured tuples keep IDs unambiguous.
    let canonical_phases: BTreeSet<_> = phases.iter().collect();
    let canonical_rows: Vec<_> = inventory.iter().collect();
    let binding = fingerprint(&(
        "rollout-review/1",
        &input.scope,
        canonical_phases,
        canonical_rows,
        &observations,
        &selection,
        &requested,
        &missing,
        ready,
    ))?;
    let approved = ready
        && input.decisions.last().is_some_and(|decision| {
            decision.generation == input.generation && decision.binding == binding
        });

    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    if let Some(previous) = &input.previous {
        let prior: BTreeMap<_, _> = previous.rows.iter().cloned().collect();
        for (key, facts) in &inventory {
            match prior.get(key) {
                None => added.push(key.clone()),
                Some(old) if old != facts => changed.push(key.clone()),
                _ => {}
            }
        }
        removed.extend(
            prior
                .keys()
                .filter(|key| !inventory.contains_key(*key))
                .cloned(),
        );
    }
    Ok(Report {
        scope: input.scope.clone(),
        phases,
        rows,
        observations,
        policy: selection.policy().into(),
        selection,
        requested,
        selected_count,
        missing,
        added,
        removed,
        changed,
        previous_binding: input.previous.as_ref().map(|p| p.binding.clone()),
        binding,
        generation: input.generation,
        ready,
        decisions: input.decisions.clone(),
        approved,
    })
}
