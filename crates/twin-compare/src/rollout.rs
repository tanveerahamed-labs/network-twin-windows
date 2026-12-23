//! Local synthetic rollout reviews. The inventory is the approval boundary.
//! An approval covers all inventory facts and the exact selection on that
//! inventory. It grants no device, workflow or deployment authority.
//!
//! Presentation order is preserved in rows but excluded from the binding.
//! All follows the live inventory. Explicit keys include physical identity,
//! so reusing an item ID for a different interface leaves a missing request.
use crate::{fingerprint, valid_id};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod examples;
mod project;
#[cfg(test)]
mod tests;
mod validate;
pub use examples::{CASES, example};
pub use project::evaluate;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub scope: String,
    pub phase: String,
    pub item: String,
    pub serial: String,
    pub interface_name: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub id: String,
    pub display_name: String,
    pub hostname: String,
    pub management_address: String,
    pub serial: String,
    pub interface_name: String,
    pub references: Vec<String>,
}

impl Item {
    pub fn key(&self, scope: &str, phase: &str) -> Key {
        Key {
            scope: scope.into(),
            phase: phase.into(),
            item: self.id.clone(),
            serial: self.serial.clone(),
            interface_name: self.interface_name.clone(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phase {
    pub id: String,
    pub items: Vec<Item>,
}

/// The source declares the observed subject independently of item references.
/// References to another scope, phase, item, chassis or interface cannot count.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub id: String,
    pub subject: Key,
    pub source: String,
    pub operational: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Selection {
    All,
    None,
    Keys(Vec<Key>),
}

impl Selection {
    pub fn policy(&self) -> &'static str {
        match self {
            Self::All => "All current items, including additions on restore.",
            Self::None => "No items, including additions on restore.",
            Self::Keys(_) => "Only the named identities. Missing requests stay listed.",
        }
    }
}

/// An exercise record. A generation changes on substantive restore or edit,
/// preventing an old approval from reviving after a change and its reversal.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub reviewer: String,
    pub scope: String,
    pub generation: u64,
    pub binding: String,
}

/// Compact comparison history. The saved raw sources remain independent.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub scope: String,
    pub binding: String,
    pub rows: Vec<(Key, String)>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub scope: String,
    pub phases: Vec<Phase>,
    pub observations: Vec<Observation>,
    pub selection: Selection,
    pub decisions: Vec<Decision>,
    pub generation: u64,
    pub previous: Option<Snapshot>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub key: Key,
    pub display_name: String,
    pub hostname: String,
    pub management_address: String,
    pub selected: bool,
    pub ready: bool,
    pub supporting: Vec<String>,
    pub opposing: Vec<String>,
    pub mismatched: Vec<String>,
    pub unresolved: Vec<String>,
    /// Exact-subject evidence left out of the item's reference list.
    pub unreferenced: Vec<String>,
    /// Includes the contents of resolved observations, even if IDs are reused.
    pub facts: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub scope: String,
    pub phases: Vec<String>,
    pub rows: Vec<Row>,
    pub observations: Vec<Observation>,
    pub selection: Selection,
    pub policy: String,
    pub requested: Vec<Key>,
    pub selected_count: usize,
    pub missing: Vec<Key>,
    pub added: Vec<Key>,
    pub removed: Vec<Key>,
    pub changed: Vec<Key>,
    pub previous_binding: Option<String>,
    pub binding: String,
    pub generation: u64,
    pub ready: bool,
    pub decisions: Vec<Decision>,
    pub approved: bool,
}

impl Report {
    fn snapshot(&self) -> Snapshot {
        let mut rows: Vec<_> = self
            .rows
            .iter()
            .map(|row| (row.key.clone(), row.facts.clone()))
            .collect();
        rows.sort();
        Snapshot {
            scope: self.scope.clone(),
            binding: self.binding.clone(),
            rows,
        }
    }
}

fn revision(prior: &Report, mut next: Input) -> Result<Input> {
    let current = evaluate(&next)?;
    if prior.binding != current.binding {
        next.generation = prior
            .generation
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("rollout generation exhausted"))?;
    }
    Ok(next)
}

/// Carry only the prior reviewer's intent and history. The replacement supplies
/// inventory and observations, never an alternative selection or approval.
pub fn restore(previous: &Input, replacement: &Input) -> Result<Input> {
    ensure!(previous.scope == replacement.scope, "rollout scope changed");
    let prior = evaluate(previous)?;
    let next = Input {
        previous: Some(prior.snapshot()),
        phases: replacement.phases.clone(),
        observations: replacement.observations.clone(),
        ..previous.clone()
    };
    revision(&prior, next)
}

/// UI edits can retain existing tombstones or explicitly dismiss them, but
/// cannot introduce a request for an identity absent from this review.
pub fn select(input: &Input, selection: Selection) -> Result<Input> {
    let prior = evaluate(input)?;
    let mut selection = selection;
    if let Selection::Keys(keys) = &mut selection {
        let known: BTreeSet<_> = prior
            .rows
            .iter()
            .map(|row| &row.key)
            .chain(&prior.missing)
            .collect();
        ensure!(
            keys.iter().all(|key| known.contains(key)),
            "unknown rollout selection"
        );
        keys.sort();
    }
    revision(
        &prior,
        Input {
            selection,
            ..input.clone()
        },
    )
}

/// Toggling an item in All makes the remaining selection explicit. A missing
/// request survives edits to other rows until the reviewer removes it.
pub fn toggle(input: &Input, key: &Key) -> Result<Input> {
    let mut keys = evaluate(input)?.requested;
    match keys.binary_search(key) {
        Ok(index) => {
            keys.remove(index);
        }
        Err(index) => keys.insert(index, key.clone()),
    }
    select(
        input,
        if keys.is_empty() {
            Selection::None
        } else {
            Selection::Keys(keys)
        },
    )
}

/// Record a local exercise decision. There is no external authority check.
pub fn approve(input: &Input, reviewer: &str) -> Result<Input> {
    let current = evaluate(input)?;
    ensure!(
        current.ready,
        "resolve the selected rollout items before approval"
    );
    let mut next = input.clone();
    next.decisions.push(Decision {
        reviewer: reviewer.into(),
        scope: current.scope,
        generation: current.generation,
        binding: current.binding,
    });
    validate::input(&next)?;
    Ok(next)
}
