//! Normalize identities and finite bounds before enumerating anything.
//! Hard evidence joins the factors mentioned by the same constraint.
//! Only independent, satisfiable components survive a contradictory join.
use super::*;
use anyhow::ensure;
use std::collections::BTreeSet;

fn ids<'a>(items: impl IntoIterator<Item = &'a String>) -> Result<()> {
    let mut used = BTreeSet::new();
    for item in items {
        ensure!(
            crate::valid_id(item) && used.insert(item),
            "invalid or repeated identity"
        );
    }
    Ok(())
}
fn source(s: &Source) -> Result<()> {
    ensure!(
        [&s.source, &s.locator]
            .iter()
            .all(|x| !x.trim().is_empty() && x.len() <= 128 && !x.chars().any(char::is_control)),
        "missing or invalid evidence locator"
    );
    Ok(())
}

type Vocabulary = BTreeMap<String, Vec<String>>;
fn sort_row(row: &mut Row, vocabulary: &Vocabulary) -> Result<()> {
    ensure!(row.len() <= 12, "condition width limit");
    row.sort_by(|a, b| a.field.cmp(&b.field));
    ensure!(
        row.windows(2).all(|w| w[0].field != w[1].field),
        "a condition assigns the same field twice"
    );
    for test in row {
        ensure!(
            vocabulary
                .get(&test.field)
                .is_some_and(|values| values.contains(&test.equals)),
            "condition refers to an unavailable field or value"
        );
    }
    Ok(())
}
fn sort_predicate(p: &mut Predicate, vocabulary: &Vocabulary) -> Result<()> {
    ensure!(
        (1..=16).contains(&p.len()) && p.iter().all(|r| !r.is_empty()),
        "a predicate needs 1 to 16 nonempty alternatives"
    );
    for row in p.iter_mut() {
        sort_row(row, vocabulary)?;
    }
    p.sort_by(|a, b| row_key(a).cmp(row_key(b)));
    p.dedup();
    Ok(())
}
fn row_key(row: &[Test]) -> impl Iterator<Item = (&str, &str)> {
    row.iter().map(|t| (t.field.as_str(), t.equals.as_str()))
}

pub(super) fn canonical(input: &Input) -> Result<Input> {
    ensure!(
        crate::valid_id(&input.attempt) && input.horizon == 1,
        "declare one exclusive attempt with a one-choice horizon"
    );
    ensure!(
        input.factors.len() <= 8
            && input.subjects.len() <= 32
            && input.constraints.len() <= 32
            && input.signals.len() <= 8
            && input.actions.len() <= 8
            && input.requirements.len() <= 16
            && input.scenarios.len() <= 8,
        "finite model width limit"
    );
    ensure!(
        (input.mode == Mode::Robustness) != input.scenarios.is_empty(),
        "only robustness requires explicitly named scenarios"
    );
    ensure!(
        matches!(input.mode, Mode::Fixed | Mode::Robustness) == input.installed.is_some(),
        "fixed and robustness modes require a witnessed installed action"
    );
    let mut i = input.clone();
    for s in [&i.bounds.states, &i.bounds.actions, &i.bounds.population]
        .into_iter()
        .flatten()
    {
        source(s)?;
    }
    macro_rules! ordered {
        ($list:expr) => {{
            ids($list.iter().map(|x| &x.id))?;
            $list.sort_by(|a, b| a.id.cmp(&b.id));
        }};
    }
    ordered!(i.factors);
    ordered!(i.subjects);
    ordered!(i.constraints);
    ordered!(i.signals);
    ordered!(i.actions);
    ordered!(i.requirements);
    ids(&i.scenarios)?;
    i.scenarios.sort();
    for subject in &i.subjects {
        source(&subject.evidence)?;
        ensure!(crate::valid_id(&subject.scope), "missing subject scope");
    }
    let mut vocab = Vocabulary::new();
    let mut states = 1;
    for factor in &mut i.factors {
        ensure!(
            (1..=8).contains(&factor.values.len()),
            "declare a bounded factor domain"
        );
        ids(&factor.values)?;
        factor.values.sort();
        states *= factor.values.len();
        ensure!(states <= 64, "at most 64 state assignments");
        vocab.insert(factor.id.clone(), factor.values.clone());
    }
    for c in &mut i.constraints {
        source(&c.evidence)?;
        sort_predicate(&mut c.allowed, &vocab)?;
    }
    for signal in &mut i.signals {
        source(&signal.evidence)?;
        ensure!(
            signal.acquired_at <= signal.available_at && (1..=64).contains(&signal.mapping.len()),
            "invalid signal timing or mapping length"
        );
        for r in &mut signal.mapping {
            ensure!(crate::valid_id(&r.value), "invalid observation symbol");
            sort_row(&mut r.when, &vocab)?;
        }
        signal.mapping.sort_by(|a, b| {
            a.value
                .cmp(&b.value)
                .then_with(|| row_key(&a.when).cmp(row_key(&b.when)))
        });
        signal.mapping.dedup();
    }
    if let Some(fixed) = &i.installed {
        source(&fixed.evidence)?;
        ensure!(
            i.actions.iter().any(|a| a.id == fixed.action),
            "installed action is absent from the action definitions"
        );
    }
    if !i.scenarios.is_empty() {
        vocab.insert("$scenario".into(), i.scenarios.clone());
    }
    let mut outcomes = Vec::new();
    for action in &mut i.actions {
        ensure!(
            (1..=4).contains(&action.outcomes.len()),
            "declare the uncontrollable outcomes of each action"
        );
        ids(&action.outcomes)?;
        action.outcomes.sort();
        outcomes.extend(action.outcomes.iter().cloned());
        sort_row(&mut action.when, &vocab)?;
    }
    let cells = (states + usize::from(i.bounds.states.is_none()))
        * i.scenarios.len().max(1)
        * outcomes.len().max(1)
        * i.requirements.len().max(1);
    ensure!(cells <= 4096, "proof exceeds 4096 predicate evaluations");
    for r in &mut i.requirements {
        ensure!(crate::valid_id(&r.scope), "invalid requirement scope");
        sort_row(&mut r.when, &vocab)?;
    }
    vocab.insert(
        "$action".into(),
        i.actions.iter().map(|a| a.id.clone()).collect(),
    );
    vocab.insert("$outcome".into(), outcomes);
    for r in &mut i.requirements {
        sort_predicate(&mut r.satisfies, &vocab)?;
    }
    Ok(i)
}

pub(super) fn test(row: &[Test], values: &Values) -> Grade {
    if row.iter().any(|t| !values.contains_key(&t.field)) {
        Grade::Unknown
    } else if row.iter().all(|t| values[&t.field] == t.equals) {
        Grade::Satisfied
    } else {
        Grade::Violated
    }
}
pub(super) fn predicate(p: &Predicate, values: &Values) -> Grade {
    // A referenced factor has no assignment after a contradictory join.
    // Withhold this predicate before quantification. Separate predicates
    // that do not depend on the component can still establish a failure.
    if p.iter().flatten().any(|t| !values.contains_key(&t.field)) {
        Grade::Unknown
    } else if p.iter().any(|row| test(row, values) == Grade::Satisfied) {
        Grade::Satisfied
    } else {
        Grade::Violated
    }
}

// Co-mention alone is insufficient for coupling. Evaluate each sourced
// constraint over the full product *before* applying any observations.
// A factor belongs to its support exactly when changing that factor alone
// can change the truth value. In particular a tautology has no support.
fn components<'a>(i: &'a Input, raw: &[Values]) -> Vec<(BTreeSet<&'a str>, Vec<&'a Constraint>)> {
    let mut groups: Vec<(BTreeSet<&str>, Vec<&Constraint>)> = Vec::new();
    for constraint in &i.constraints {
        let truth: Vec<_> = raw
            .iter()
            .map(|s| predicate(&constraint.allowed, s))
            .collect();
        let mut connected: BTreeSet<_> = constraint
            .allowed
            .iter()
            .flatten()
            .map(|t| t.field.as_str())
            .collect();
        connected.retain(|field| {
            let mut by_context = BTreeMap::new();
            raw.iter().zip(&truth).any(|(state, value)| {
                let context: Vec<_> = state
                    .iter()
                    .filter(|(k, _)| k.as_str() != *field)
                    .map(|(_, v)| v)
                    .collect();
                by_context
                    .insert(context, value)
                    .is_some_and(|prior| prior != value)
            })
        });
        if connected.is_empty() {
            continue;
        }
        let mut evidence = vec![constraint];
        groups.retain(|(old, observations)| {
            if connected.is_disjoint(old) {
                true
            } else {
                connected.extend(old.iter().copied());
                evidence.extend(observations.iter().copied());
                false
            }
        });
        evidence.sort_by(|a, b| a.id.cmp(&b.id));
        groups.push((connected, evidence));
    }
    groups
}

pub(super) fn states(i: &Input) -> (usize, Vec<Values>, Vec<Conflict>) {
    let mut raw = vec![Values::new()];
    for factor in &i.factors {
        raw = raw
            .into_iter()
            .flat_map(|state| {
                factor.values.iter().map(move |v| {
                    let mut world = state.clone();
                    world.insert(factor.id.clone(), v.clone());
                    world
                })
            })
            .collect();
    }
    let count = raw.len();
    let mut conflicts = Vec::new();
    let mut disputed = BTreeSet::new();
    for (component, evidence) in components(i, &raw) {
        let consistent = |state: &Values| {
            evidence
                .iter()
                .all(|e| predicate(&e.allowed, state) == Grade::Satisfied)
        };
        if raw.iter().any(consistent) {
            raw.retain(consistent);
            continue;
        }
        // No complete state exists on this component. Keep *no* chosen
        // value for it, even if one source arrived before another source.
        disputed.extend(component.iter().copied());

        let mentions = |t: &Test| component.contains(t.field.as_str());
        let choice_affected = i
            .actions
            .iter()
            .filter(|a| i.installed.as_ref().is_none_or(|s| a.id == s.action))
            .any(|a| a.when.iter().any(mentions));
        let (affected, independent): (Vec<_>, Vec<_>) = i.requirements.iter().partition(|r| {
            choice_affected
                || r.when
                    .iter()
                    .chain(r.satisfies.iter().flatten())
                    .any(mentions)
        });
        let ids = |v: Vec<&Requirement>| v.into_iter().map(|r| r.id.clone()).collect();
        conflicts.push(Conflict {
            factors: component.into_iter().map(str::to_owned).collect(),
            observations: evidence.into_iter().cloned().collect(),
            affected_requirements: ids(affected),
            independent_requirements: ids(independent),
        });
    }
    // Project only after checking all constraints. A logically irrelevant
    // field can still occur in the source syntax of a separate constraint.
    for state in &mut raw {
        state.retain(|k, _| !disputed.contains(k.as_str()));
    }
    raw.sort();

    raw.dedup();
    conflicts.sort_by(|a, b| a.factors.cmp(&b.factors));
    (count, raw, conflicts)
}
