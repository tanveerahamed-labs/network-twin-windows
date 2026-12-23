use super::*;

const MAX_ITEMS: usize = 1024;

fn literal(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value == value.trim()
        && !value.chars().any(char::is_control)
}

fn key(value: &Key) -> bool {
    valid_id(&value.scope)
        && valid_id(&value.phase)
        && valid_id(&value.item)
        && literal(&value.serial)
        && literal(&value.interface_name)
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn input(i: &Input) -> Result<()> {
    ensure!(
        valid_id(&i.scope)
            && i.phases.len() <= 128
            && i.phases.iter().map(|p| p.items.len()).sum::<usize>() <= MAX_ITEMS
            && i.observations.len() <= 4096
            && i.decisions.len() <= 256,
        "invalid rollout scope or size"
    );
    let mut phases = BTreeSet::new();
    for phase in &i.phases {
        ensure!(
            valid_id(&phase.id) && phases.insert(&phase.id),
            "invalid or duplicate rollout phase"
        );
        let mut items = BTreeSet::new();
        for item in &phase.items {
            ensure!(
                valid_id(&item.id) && items.insert(&item.id),
                "invalid or duplicate item in phase {}",
                phase.id
            );
            ensure!(
                literal(&item.display_name)
                    && literal(&item.hostname)
                    && item.management_address.parse::<std::net::IpAddr>().is_ok()
                    && literal(&item.serial)
                    && literal(&item.interface_name),
                "incomplete or invalid item in phase {}",
                phase.id
            );
            let mut references = BTreeSet::new();
            ensure!(
                item.references.len() <= 64
                    && item
                        .references
                        .iter()
                        .all(|id| valid_id(id) && references.insert(id)),
                "invalid or duplicate evidence reference"
            );
        }
    }

    let mut observations = BTreeSet::new();
    for obs in &i.observations {
        ensure!(
            valid_id(&obs.id)
                && observations.insert(&obs.id)
                && key(&obs.subject)
                && literal(&obs.source),
            "invalid or duplicate rollout observation"
        );
    }
    if let Selection::Keys(keys) = &i.selection {
        let mut seen = BTreeSet::new();
        ensure!(!keys.is_empty(), "use None for an empty selection");
        ensure!(
            keys.len() <= 2 * MAX_ITEMS
                && keys
                    .iter()
                    .all(|k| key(k) && k.scope == i.scope && seen.insert(k)),
            "invalid, foreign or duplicate selection"
        );
    }
    if let Some(previous) = &i.previous {
        let mut seen = BTreeSet::new();
        ensure!(
            previous.scope == i.scope
                && digest(&previous.binding)
                && previous.rows.len() <= MAX_ITEMS
                && previous.rows.iter().all(|(k, facts)| k.scope == i.scope
                    && key(k)
                    && digest(facts)
                    && seen.insert((&k.phase, &k.item))),
            "invalid rollout comparison history"
        );
    }
    let mut generation = 0;
    for decision in &i.decisions {
        ensure!(
            decision.scope == i.scope
                && valid_id(&decision.reviewer)
                && digest(&decision.binding)
                && (generation..=i.generation).contains(&decision.generation),
            "invalid rollout decision history"
        );
        generation = decision.generation;
    }
    Ok(())
}
