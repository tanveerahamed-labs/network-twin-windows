//! Scoped synthetic interface walks and a whole-scope selective refresh.
//! An independently supplied reference is read only after selecting the candidate.

use crate::{Assessment, Decision};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod examples;
pub use examples::{EXAMPLES, example};

#[cfg(test)]
mod tests;

const MAX_SCOPES: usize = 8;
const MAX_PAGES: u8 = 8;
const MAX_ROWS: usize = 32;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub scopes: Vec<Scope>,
    pub original: Cut,
    pub refresh: Option<Refresh>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub id: String,
    pub origin: Origin,
    pub issuer: String,
    pub subject: String,
    pub context: String,
    pub max_age: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Device,
    Controller,
    Unsupported,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cut {
    pub at: u32,
    pub tables: Vec<Table>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refresh {
    pub at: u32,
    pub replace: Vec<String>,
    pub replacements: Vec<Table>,
    pub reference: Option<Vec<Table>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    pub scope: String,
    pub receipt: String,
    pub epoch: String,
    pub snapshot: String,
    pub observed: u32,
    pub view: View,
    pub reported: Option<u32>,
    pub pages: Vec<Page>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    Full,
    Filtered,
    Denied,
    Unsupported,
    Failed,
    Partial,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub number: u8,
    pub snapshot: String,
    pub terminal: bool,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub ordinal: u16,
    pub if_index: u32,
    pub port: String,
    pub state: State,
    pub basis: Option<String>,
    pub depends_on: Option<Binding>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Up,
    Down,
    Unknown,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub scope: String,
    pub epoch: String,
    pub if_index: u32,
}

fn token(value: &str) -> Result<()> {
    ensure!(
        (1..=48).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')),
        "Inventory tokens must contain 1 to 48 ASCII letters, digits, dots, underscores or hyphens"
    );
    Ok(())
}

fn check_tables(tables: &[Table], roster: &BTreeSet<&str>) -> Result<()> {
    ensure!(
        tables.len() <= MAX_SCOPES,
        "At most eight table receipts per set"
    );
    for table in tables {
        ensure!(
            roster.contains(table.scope.as_str()),
            "Table outside the frozen roster"
        );
        for value in [&table.receipt, &table.epoch, &table.snapshot] {
            token(value)?;
        }
        ensure!(
            table.pages.len() <= usize::from(MAX_PAGES),
            "At most eight pages per table"
        );
        let mut physical = 0;
        for page in &table.pages {
            ensure!(
                (1..=MAX_PAGES).contains(&page.number),
                "Page numbers run from 1 to 8"
            );
            token(&page.snapshot)?;
            ensure!(
                page.rows.len() <= MAX_ROWS - physical,
                "At most 32 rows per table"
            );
            physical += page.rows.len();
            for row in &page.rows {
                ensure!(
                    row.ordinal > 0 && row.if_index > 0,
                    "Row ordinal and interface index must be positive"
                );
                token(&row.port)?;
                if let Some(basis) = &row.basis {
                    token(basis)?;
                }
                if let Some(binding) = &row.depends_on {
                    ensure!(
                        roster.contains(binding.scope.as_str()),
                        "Dependency outside the frozen roster"
                    );
                    ensure!(binding.if_index > 0, "Dependency index must be positive");
                    token(&binding.epoch)?;
                }
            }
        }
    }
    Ok(())
}

fn validate(input: &Input) -> Result<()> {
    ensure!(
        (1..=MAX_SCOPES).contains(&input.scopes.len()),
        "Inventory requires one to eight scopes"
    );
    let mut roster = BTreeSet::new();
    let mut identities = BTreeSet::new();
    for scope in &input.scopes {
        for value in [&scope.id, &scope.issuer, &scope.subject, &scope.context] {
            token(value)?;
        }
        ensure!(
            roster.insert(scope.id.as_str()),
            "Repeated inventory scope ID"
        );
        ensure!(
            identities.insert((scope.origin, &scope.issuer, &scope.subject, &scope.context)),
            "Repeated source identity in the roster"
        );
    }
    check_tables(&input.original.tables, &roster)?;
    if let Some(refresh) = &input.refresh {
        ensure!(
            refresh.at > input.original.at,
            "The refresh cut must follow the original cut"
        );
        ensure!(
            (1..=MAX_SCOPES).contains(&refresh.replace.len()),
            "Select one to eight replacement scopes"
        );
        let mut selected = BTreeSet::new();
        for id in &refresh.replace {
            ensure!(
                roster.contains(id.as_str()) && selected.insert(id),
                "Replacement IDs must be distinct roster entries"
            );
        }
        check_tables(&refresh.replacements, &roster)?;
        if let Some(reference) = &refresh.reference {
            check_tables(reference, &roster)?;
        }
    }
    Ok(())
}

type Inventory<'a> = BTreeMap<&'a str, Census<'a>>;

// A completed walk establishes what was reported. It does not by itself
// establish index continuity. Check each successor independently against the
// original before tracing any path, including paths from inherited scopes.
#[derive(Clone)]
struct Continuity {
    reset: bool,
    shared: usize,
    changed: BTreeSet<u32>,
}

// Physical rows for one disagreement, always in candidate, reference order.
type PeerRows = [String; 2];

fn cite_conflicts<'a>(refs: &mut Vec<String>, conflicts: impl Iterator<Item = &'a PeerRows>) {
    refs.sort();
    refs.dedup();
    for rows in conflicts {
        let pair = rows
            .iter()
            .flat_map(|path| [path.clone(), format!("{path}/port")])
            .filter(|path| !refs.contains(path))
            .collect::<Vec<_>>();
        // Keep both sides of each example together. The containing tables
        // remain available when many indices conflict at the same time.
        if refs.len() + pair.len() <= 64 {
            refs.extend(pair);
        }
    }
    refs.sort();
}

#[derive(Clone)]
struct Census<'a> {
    scope: &'a Scope,
    at: u32,
    table: Option<&'a Table>,
    rows: BTreeMap<u32, &'a Row>,
    physical: usize,
    age: Option<u32>,
    gaps: BTreeSet<String>,
    witnesses: Vec<String>,
    roots: Vec<String>,
    inherited: bool,
    continuity: Option<Continuity>,
    peer_conflicts: BTreeMap<u32, PeerRows>,
}

impl<'a> Census<'a> {
    fn closed(&self) -> bool {
        self.table.is_some() && self.gaps.is_empty()
    }

    fn check_continuity(&mut self, old: &Self) {
        let (Some(before), Some(after)) = (old.table, self.table) else {
            return;
        };
        if !old.closed() || !self.closed() {
            return;
        }
        let mut review = Continuity {
            reset: before.epoch != after.epoch,
            shared: 0,
            changed: BTreeSet::new(),
        };
        for (index, prior) in &old.rows {
            if let Some(row) = self.rows.get(index) {
                review.shared += 1;
                if prior.port != row.port {
                    review.changed.insert(*index);
                }
            }
        }
        if !review.reset && !review.changed.is_empty() {
            // A dependent explanation must cite both contradictory receipts.
            self.witnesses.extend(old.roots.iter().cloned());
            self.roots.extend(old.roots.iter().cloned());
        }
        self.continuity = Some(review);
    }

    fn disputed(&self, index: u32) -> bool {
        self.peer_conflicts.contains_key(&index)
            || self
                .continuity
                .as_ref()
                .is_some_and(|review| !review.reset && review.changed.contains(&index))
    }

    fn row_path(&self, index: u32) -> Option<String> {
        let root = self.roots.first()?;
        self.table?.pages.iter().enumerate().find_map(|(p, page)| {
            let r = page.rows.iter().position(|row| row.if_index == index)?;
            Some(format!("{root}/pages/{p}/rows/{r}"))
        })
    }

    // Cross-check only independently usable bindings. A rejected historical
    // rebind cannot invalidate its peer's corroborated original assignment.
    // Keep these disputes separate from walk gaps so raw facts remain comparable.
    fn check_peer(&mut self, other: &mut Self) -> Result<()> {
        let (Some(left), Some(right)) = (self.table, other.table) else {
            return Ok(());
        };
        if !self.closed() || !other.closed() || left.epoch != right.epoch {
            return Ok(());
        }
        for (&index, row) in &self.rows {
            let Some(peer) = other.rows.get(&index) else {
                continue;
            };
            if row.port == peer.port || self.disputed(index) || other.disputed(index) {
                continue;
            }
            let (Some(a), Some(b)) = (self.row_path(index), other.row_path(index)) else {
                anyhow::bail!("Missing source row for a successor binding conflict");
            };
            let rows = [a, b];
            self.peer_conflicts.insert(index, rows.clone());
            other.peer_conflicts.insert(index, rows);
        }
        if !self.peer_conflicts.is_empty() {
            self.witnesses.extend(other.roots.iter().cloned());
            other.witnesses.extend(self.roots.iter().cloned());
        }
        Ok(())
    }

    fn observe_at(&mut self, at: u32, cut: &str) {
        self.at = at;
        if let Some(table) = self.table {
            self.age = at.checked_sub(table.observed);
            match self.age {
                None => {
                    // An inherited receipt keeps this gap even if the next cut
                    // now has a valid age. Name the cut that actually failed.
                    self.gaps
                        .insert(format!("observation after the {cut} cut at second {at}"));
                }
                Some(age) if age > self.scope.max_age => {
                    self.gaps.insert(format!(
                        "expired observation at the {cut} cut at second {at}"
                    ));
                }
                _ => {}
            }
        }
    }

    fn walk(&mut self, table: &'a Table, root: &str) {
        self.table = Some(table);
        if table.view != View::Full {
            self.gaps
                .insert(format!("{:?} view", table.view).to_ascii_lowercase());
        }
        let mut pages = BTreeSet::new();
        let mut terminals = Vec::new();
        let mut ordinals = BTreeSet::new();
        let mut ports = BTreeSet::new();
        for (p, page) in table.pages.iter().enumerate() {
            let page_path = format!("{root}/pages/{p}");
            self.witnesses.push(page_path.clone());
            if !pages.insert(page.number) {
                self.gaps.insert(format!("repeated page {}", page.number));
            }
            if page.snapshot != table.snapshot {
                self.gaps
                    .insert(format!("snapshot changed on page {}", page.number));
            }
            if page.terminal {
                terminals.push(page.number);
            }
            for (r, row) in page.rows.iter().enumerate() {
                self.physical += 1;
                self.witnesses.push(format!("{page_path}/rows/{r}"));
                if !ordinals.insert(row.ordinal) {
                    self.gaps.insert(format!(
                        "repeated locator {}#{}",
                        table.receipt, row.ordinal
                    ));
                }
                if !ports.insert(row.port.as_str()) {
                    self.gaps.insert(format!("duplicate port {}", row.port));
                }
                if self.rows.insert(row.if_index, row).is_some() {
                    self.gaps
                        .insert(format!("duplicate index {}", row.if_index));
                }
            }
        }
        if let Some(last) = pages.last() {
            for number in 1..=*last {
                if !pages.contains(&number) {
                    self.gaps.insert(format!("missing page {number}"));
                }
            }
            if terminals.as_slice() != [*last] {
                self.gaps.insert("missing or disputed terminal page".into());
            }
        } else {
            self.gaps.insert("no first or terminal page".into());
        }
        if let Some(total) = table.reported
            && total as usize != self.rows.len()
        {
            self.gaps.insert(format!(
                "reported total {total} disagrees with distinct indices"
            ));
        }
    }
}

// Earlier receipts cannot be invalidated retroactively by a later reused token.
// Disputed acquisitions within the same batch have no ordering priority.
struct Batch<'a> {
    tables: &'a [Table],
    root: &'static str,
    at: u32,
    original: bool,
    prior: Vec<(&'a [Table], &'static str)>,
}

impl<'a> Batch<'a> {
    fn read(&self, scope: &'a Scope, position: usize) -> Census<'a> {
        let time = if self.original {
            "/input/original/at"
        } else {
            "/input/refresh/at"
        };
        let mut census = Census {
            scope,
            at: self.at,
            table: None,
            rows: BTreeMap::new(),
            physical: 0,
            age: None,
            gaps: BTreeSet::new(),
            witnesses: vec![format!("/input/scopes/{position}"), time.into()],
            roots: Vec::new(),
            inherited: false,
            continuity: None,
            peer_conflicts: BTreeMap::new(),
        };
        if scope.origin == Origin::Unsupported {
            census.gaps.insert("unsupported origin".into());
        }
        let matching = self
            .tables
            .iter()
            .enumerate()
            .filter(|(_, t)| t.scope == scope.id)
            .collect::<Vec<_>>();
        for (i, _) in &matching {
            census.roots.push(format!("{}/{i}", self.root));
        }
        match matching.as_slice() {
            [] => {
                census.gaps.insert("missing receipt".into());
                census.roots.push(self.root.into());
            }
            [(i, table)] => {
                let root = format!("{}/{i}", self.root);
                for (tables, path) in self
                    .prior
                    .iter()
                    .copied()
                    .chain(std::iter::once((self.tables, self.root)))
                {
                    if tables.iter().enumerate().any(|(n, other)| {
                        other.receipt == table.receipt && (path != self.root || n != *i)
                    }) {
                        census
                            .gaps
                            .insert(format!("reused receipt {}", table.receipt));
                        census.witnesses.push(path.into());
                    }
                }
                census.walk(table, &root);
                let cut = if self.original {
                    "original"
                } else {
                    "successor"
                };
                census.observe_at(self.at, cut);
            }
            _ => {
                census.gaps.insert(format!(
                    "{} disputed receipts for one scope",
                    matching.len()
                ));
            }
        }
        census.witnesses.extend(census.roots.iter().cloned());
        census
    }
}

// Each answer is recomputed from its own cut. Semantic paths exclude acquisition
// labels and physical row positions. Only the evidence links retain those.
#[derive(Debug, Eq, PartialEq)]
struct Step<'a> {
    scope: &'a str,
    epoch: &'a str,
    index: u32,
    port: &'a str,
    state: State,
    basis: Option<&'a str>,
    // The originating row proves its declared edge even if following that
    // edge later encounters a missing table, disputed binding or cycle.
    outgoing: Option<&'a Binding>,
}

#[derive(Default)]
struct Projection<'a> {
    epoch: Option<&'a str>,
    age: Option<u32>,
    facts: BTreeMap<u32, (&'a str, State)>,
    dependencies: BTreeMap<u32, &'a Binding>,
    gaps: BTreeSet<String>,
    traces: BTreeMap<u32, Vec<Step<'a>>>,
    unresolved: BTreeSet<u32>,
    peer_holds: BTreeMap<u32, PeerRows>,
    targets: BTreeSet<&'a str>,
}

impl<'a> Projection<'a> {
    fn new(source: &Census<'a>, inventory: &Inventory<'a>) -> Self {
        let mut result = Self {
            gaps: source.gaps.clone(),
            age: source.age,
            ..Self::default()
        };
        if !source.closed() {
            return result;
        }
        result.epoch = source.table.map(|t| t.epoch.as_str());
        for (&index, &row) in &source.rows {
            result.facts.insert(index, (&row.port, row.state));
            if let Some(binding) = &row.depends_on {
                result.dependencies.insert(index, binding);
            }
            result.trace(source.scope.id.as_str(), index, inventory);
        }
        result
    }

    fn trace(&mut self, origin: &'a str, first: u32, inventory: &Inventory<'a>) {
        let mut path = Vec::new();
        let mut seen = BTreeSet::new();
        let mut scope = origin;
        let mut index = first;
        let mut expected: Option<&str> = None;
        // There is at most one outgoing dependency per interface, with at
        // most MAX_SCOPES * MAX_ROWS distinct nodes. Never recurse on input.
        let missing = loop {
            self.targets.insert(scope);
            let Some(source) = inventory.get(scope).filter(|s| s.closed()) else {
                break Some(format!("unavailable scope {scope}"));
            };
            let Some(table) = source.table else {
                break Some(format!("missing table for {scope}"));
            };
            if let Some(epoch) = expected
                && epoch != table.epoch
            {
                break Some(format!("obsolete epoch {epoch} for {scope}/{index}"));
            }
            if source.disputed(index) {
                if let Some(rows) = source.peer_conflicts.get(&index) {
                    self.peer_holds.insert(first, rows.clone());
                }
                break Some(format!(
                    "conflicting binding for {scope}/{}/{index}",
                    table.epoch
                ));
            }
            if !seen.insert((scope, index)) {
                break Some(format!("dependency cycle at {scope}/{index}"));
            }
            let Some(&row) = source.rows.get(&index) else {
                break Some(format!("no binding for {scope}/{index}"));
            };
            path.push(Step {
                scope,
                epoch: &table.epoch,
                index,
                port: &row.port,
                state: row.state,
                basis: row.basis.as_deref(),
                outgoing: row.depends_on.as_ref(),
            });
            if row.state == State::Unknown {
                self.unresolved.insert(first);
                self.gaps
                    .insert(format!("index {first} needs state at {scope}/{index}"));
            }
            let Some(binding) = &row.depends_on else {
                break None;
            };
            scope = &binding.scope;
            index = binding.if_index;
            expected = Some(&binding.epoch);
        };
        if let Some(reason) = missing {
            self.unresolved.insert(first);
            self.gaps.insert(format!("index {first} has {reason}"));
        }
        self.traces.insert(first, path);
    }

    fn decision(&self) -> Decision {
        if self.gaps.is_empty() {
            Decision::Clear
        } else {
            Decision::Hold
        }
    }

    fn rows(&self, source: &Census<'a>) -> String {
        let Some(table) = source.table else {
            return String::new();
        };
        if source.rows.is_empty() {
            return String::new();
        }
        if !source.closed() {
            // Show the submitted rows even when the table cannot support a
            // census. Read every occurrence, including both sides of a tie.
            let mut raw = table
                .pages
                .iter()
                .flat_map(|page| &page.rows)
                .map(|row| {
                    format!(
                        "{}#{} index {} {} {:?}",
                        table.receipt, row.ordinal, row.if_index, row.port, row.state
                    )
                })
                .collect::<Vec<_>>();
            raw.sort();
            return format!(" Unverified source rows include {}.", raw.join(", "));
        }
        let mut descriptions = Vec::new();
        for (index, row) in &source.rows {
            let state = match row.state {
                State::Up => "up",
                State::Down => "down",
                State::Unknown => "unknown",
            };
            let mut text = format!(
                "{}#{} index {index} {} {state}",
                table.receipt, row.ordinal, row.port
            );
            if let Some(basis) = &row.basis {
                text.push_str(&format!(" via {basis}"));
            }
            if source.disputed(*index) {
                text.push_str(" with disputed identity");
            }
            if let Some(binding) = &row.depends_on {
                let chain = if self.unresolved.contains(index) {
                    "open"
                } else if self
                    .traces
                    .get(index)
                    .is_some_and(|path| path.iter().any(|step| step.state == State::Down))
                {
                    "down"
                } else {
                    "up"
                };
                text.push_str(&format!(
                    " needs {}/{}/{} with chain {chain}",
                    binding.scope, binding.epoch, binding.if_index
                ));
            }
            descriptions.push(text);
        }
        format!(" {}.", descriptions.join(". "))
    }

    fn witnesses(&self, source: &Census<'a>, inventory: &Inventory<'a>) -> Vec<String> {
        let mut refs = source.witnesses.clone();
        // Refer to a dependent scope's whole table, or its containing array
        // for absent or disputed receipts. The scope finding expands the rows.
        for id in &self.targets {
            if let Some(other) = inventory.get(id)
                && other.scope.id != source.scope.id
            {
                refs.extend(other.roots.iter().cloned());
            }
        }
        cite_conflicts(&mut refs, self.peer_holds.values());
        refs
    }
}

fn describe_gaps(gaps: &BTreeSet<String>) -> String {
    let visible = gaps
        .iter()
        .take(5)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    if gaps.len() > 5 {
        format!("{visible} and {} more", gaps.len() - 5)
    } else {
        visible
    }
}

fn report_scope<'a>(
    report: &mut Assessment,
    stage: &str,
    source: &Census<'a>,
    profile: &Projection<'a>,
    inventory: &Inventory<'a>,
) {
    let scope = source.scope;
    let origin = match scope.origin {
        Origin::Device => "device",
        Origin::Controller => "controller",
        Origin::Unsupported => "unsupported source",
    };
    let mut detail = format!(
        "At second {} the {origin} {} covers {} in {}. Maximum age {} s.",
        source.at, scope.issuer, scope.subject, scope.context, scope.max_age
    );
    if let Some(t) = source.table {
        let kind = if source.inherited {
            "Inherited receipt"
        } else {
            "Receipt"
        };
        let age = source
            .age
            .map_or_else(|| "unknown".to_owned(), |n| format!("{n} s"));
        detail.push_str(&format!(
            " {kind} {} observed at {}, age {age}, epoch {}, snapshot {}. {} pages, {} rows, {} distinct indices.",
            t.receipt, t.observed, t.epoch, t.snapshot, t.pages.len(), source.physical, source.rows.len()
        ));
        if let Some(reported) = t.reported {
            detail.push_str(&format!(" Source reported {reported}."));
        }
    }
    if source.closed() {
        detail.push_str(&format!(" Scoped total {}.", source.rows.len()));
    } else {
        detail.push_str(" Scoped total unknown. No withdrawal inferred.");
    }
    if !profile.gaps.is_empty() {
        detail.push_str(&format!(
            " Open evidence includes {}.",
            describe_gaps(&profile.gaps)
        ));
    }
    detail.push_str(&profile.rows(source));
    report.finding(
        format!("{stage}-{}", scope.id),
        profile.decision(),
        format!("{stage} inventory for {}", scope.id),
        detail,
        profile.witnesses(source, inventory),
    );
}

fn transition(old: &Census<'_>, new: &Census<'_>) -> (Decision, String) {
    let (Some(before), Some(after)) = (old.table, new.table) else {
        return (
            Decision::Hold,
            "Missing or disputed receipt. No withdrawal inferred.".into(),
        );
    };
    let Some(review) = &new.continuity else {
        let reset = if before.epoch == after.epoch {
            ""
        } else {
            " The new epoch cannot inherit old bindings."
        };
        return (
            Decision::Hold,
            format!("Open census. No withdrawal inferred.{reset}"),
        );
    };
    let shared = review.shared;
    let changed = review.changed.len();
    let example = if let Some(index) = review.changed.first()
        && let (Some(prior), Some(row)) = (old.rows.get(index), new.rows.get(index))
    {
        format!(
            " Index {index} names {} at {}#{} and {} at {}#{}.",
            prior.port, before.receipt, prior.ordinal, row.port, after.receipt, row.ordinal
        )
    } else {
        String::new()
    };
    let binding = if review.reset {
        format!(
            "Epoch {} replaced {}. All {} prior bindings reset. {shared} indices reused, {changed} with changed ports.{example}",
            after.epoch,
            before.epoch,
            old.rows.len()
        )
    } else if changed != 0 {
        return (
            Decision::Block,
            format!(
                "Within epoch {} the port changed at {changed} shared indices.{example}",
                before.epoch
            ),
        );
    } else {
        format!("Epoch {} retains {shared} bindings.", before.epoch)
    };
    (
        Decision::Clear,
        format!("{binding} New scoped total {}.", new.rows.len()),
    )
}

// An omitted port is a statement about one submitted walk. Never promote it
// to a withdrawal on the strength of an index reset or a candidate count.
fn withdrawals(
    old: &Census<'_>,
    candidate: &Census<'_>,
    reference: &Census<'_>,
    comparison: Decision,
) -> (Decision, String) {
    let current = candidate
        .rows
        .values()
        .map(|row| row.port.as_str())
        .collect::<BTreeSet<_>>();
    let absent = old
        .rows
        .values()
        .map(|row| row.port.as_str())
        .filter(|port| !current.contains(port))
        .collect::<BTreeSet<_>>();
    if absent.is_empty() {
        return (
            Decision::Clear,
            " No prior port is missing from the candidate.".into(),
        );
    }
    let names = absent
        .iter()
        .copied()
        .take(4)
        .collect::<Vec<_>>()
        .join(", ");
    if let Some(table) = reference.table.filter(|_| reference.closed()) {
        let present = reference
            .rows
            .values()
            .filter(|row| absent.contains(row.port.as_str()))
            .map(|row| {
                format!(
                    "{} at index {} in {}#{}",
                    row.port, row.if_index, table.receipt, row.ordinal
                )
            })
            .collect::<Vec<_>>();
        if !present.is_empty() {
            return (
                Decision::Block,
                format!(
                    " Candidate-only absences conflict with the reference. It still lists {}. No withdrawal accepted for this scope.",
                    present.into_iter().take(4).collect::<Vec<_>>().join(", ")
                ),
            );
        }
        if comparison == Decision::Clear {
            return (
                Decision::Clear,
                format!(
                    " Both successor tables confirm {} scoped withdrawals. Absent ports include {names}.",
                    absent.len()
                ),
            );
        }
        return (
            Decision::Hold,
            format!(
                " Both tables omit prior ports including {names}. The successor comparison is unsettled. No withdrawal accepted for this scope."
            ),
        );
    }
    (
        Decision::Hold,
        format!(
            " Candidate-only evidence of missing ports includes {names}. The reference is open. No withdrawal accepted for this scope."
        ),
    )
}

fn report_bindings(
    report: &mut Assessment,
    old: &Census<'_>,
    candidate: &Census<'_>,
    reference: &Census<'_>,
    comparison: Decision,
) {
    let (mut decision, mut detail) = transition(old, candidate);
    let mut refs = vec![
        "/input/refresh/replace".to_owned(),
        "/input/original/at".to_owned(),
        "/input/refresh/at".to_owned(),
    ];
    refs.extend(old.roots.iter().chain(&candidate.roots).cloned());
    // A reference can contradict the original even when the attempted refresh
    // is incomplete. It must never authorize a candidate-side withdrawal.
    let (check, evidence) = transition(old, reference);
    if check == Decision::Block {
        decision = check;
        detail.push_str(&format!(" Independent reference conflict. {evidence}"));
        refs.extend(reference.roots.iter().cloned());
    }
    if let Some(&index) = candidate.peer_conflicts.keys().next()
        && let (Some(a), Some(b)) = (candidate.table, reference.table)
        && let (Some(one), Some(two)) = (candidate.rows.get(&index), reference.rows.get(&index))
    {
        decision = Decision::Block;
        let indices = candidate
            .peer_conflicts
            .keys()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        detail.push_str(&format!(
            " Successor binding conflict in epoch {} at indices {indices}. Index {index} names {} at {}#{} and {} at {}#{}. No withdrawal accepted for this scope.",
            a.epoch, one.port, a.receipt, one.ordinal,
            two.port, b.receipt, two.ordinal
        ));
        refs.extend(reference.roots.iter().cloned());
    }
    if decision == Decision::Clear {
        let (status, note) = withdrawals(old, candidate, reference, comparison);
        decision = status;
        detail.push_str(&note);
        refs.extend(reference.roots.iter().cloned());
    }
    cite_conflicts(&mut refs, candidate.peer_conflicts.values());
    report.finding(
        format!("bindings-{}", old.scope.id),
        decision,
        format!("Index continuity for {}", old.scope.id),
        detail,
        refs,
    );
}

// The decision and the displayed example share one proof. Row and trace
// positions are semantic until each cut resolves its own physical pointers.
#[derive(Clone, Copy)]
enum Evidence {
    Table(&'static str),
    Row(u32, &'static str),
    Step(u32, usize, &'static str),
}

impl Evidence {
    fn cite<'a>(
        self,
        source: &Census<'a>,
        profile: &Projection<'a>,
        cut: &Inventory<'a>,
        pointers: &mut Vec<String>,
    ) {
        let (owner, index, field) = match self {
            Self::Table(field) => {
                if let Some(root) = source.roots.first() {
                    pointers.push(format!("{root}/{field}"));
                }
                return;
            }
            Self::Row(index, field) => (source, index, field),
            Self::Step(start, depth, field) => {
                let Some(step) = profile.traces.get(&start).and_then(|path| path.get(depth)) else {
                    return;
                };
                let Some(owner) = cut.get(step.scope) else {
                    return;
                };
                (owner, step.index, field)
            }
        };
        // A missing row is witnessed by the closed table already cited. A
        // missing optional field can be witnessed only by its containing row.
        if let (Some(row), Some(path)) = (owner.rows.get(&index), owner.row_path(index)) {
            if !((field == "basis" && row.basis.is_none())
                || (field == "depends_on" && row.depends_on.is_none()))
            {
                pointers.push(format!("{path}/{field}"));
            }
            pointers.push(path);
        }
    }
}

type Difference = (Evidence, String);

fn known_state_change(a: State, b: State) -> bool {
    a != State::Unknown && b != State::Unknown && a != b
}

fn fact_difference(left: &Projection<'_>, right: &Projection<'_>) -> Option<Difference> {
    if let (Some(a), Some(b)) = (left.epoch, right.epoch)
        && a != b
    {
        return Some((
            Evidence::Table("epoch"),
            format!("Candidate epoch {a}, reference epoch {b}."),
        ));
    }
    let indices = left
        .facts
        .keys()
        .chain(right.facts.keys())
        .collect::<BTreeSet<_>>();
    for &index in indices {
        let (field, candidate, reference) = match (left.facts.get(&index), right.facts.get(&index))
        {
            (Some((a, _)), Some((b, _))) if a != b => {
                ("port", format!("port {a}"), format!("port {b}"))
            }
            (Some((_, a)), Some((_, b))) if known_state_change(*a, *b) => {
                ("state", format!("state {a:?}"), format!("state {b:?}"))
            }
            (Some((a, _)), None) => ("if_index", format!("port {a}"), "no row".into()),
            (None, Some((b, _))) => ("if_index", "no row".into(), format!("port {b}")),
            _ => continue,
        };
        return Some((
            Evidence::Row(index, field),
            format!(
                "At index {index} the candidate reports {candidate} and the reference reports {reference}."
            ),
        ));
    }
    None
}

fn dependency_difference(left: &Projection<'_>, right: &Projection<'_>) -> Option<Difference> {
    let label = |binding: Option<&&Binding>| match binding {
        Some(b) => format!("requires {}/{}/{}", b.scope, b.epoch, b.if_index),
        None => "has no dependency".into(),
    };
    // A missing row is a fact difference, never evidence for an absent edge.
    for &index in left.facts.keys().filter(|&i| right.facts.contains_key(i)) {
        let a = left.dependencies.get(&index);
        let b = right.dependencies.get(&index);
        if a != b {
            return Some((
                Evidence::Row(index, "depends_on"),
                format!(
                    "At index {index} the candidate {} and the reference {}.",
                    label(a),
                    label(b)
                ),
            ));
        }
    }
    None
}

fn path_difference(left: &Projection<'_>, right: &Projection<'_>) -> Option<Difference> {
    let basis = |value: Option<&str>| match value {
        Some(token) => format!("basis \"{token}\""),
        None => "no basis".into(),
    };
    let next = |edge: Option<&Binding>, followed: bool| match edge {
        Some(b) if followed => format!("continues to {}/{}/{}", b.scope, b.epoch, b.if_index),
        Some(b) => format!(
            "declares {}/{}/{} but the next step is unresolved",
            b.scope, b.epoch, b.if_index
        ),
        None => "ends here".into(),
    };
    for (&index, a) in &left.traces {
        let Some(b) = right.traces.get(&index) else {
            continue;
        };
        // Even an unresolved suffix cannot erase an observed disagreement
        // earlier on the path. Unknown states alone are never a contradiction.
        for (depth, (one, two)) in a.iter().zip(b).enumerate() {
            let (field, candidate, reference) = if one.port != two.port {
                (
                    "port",
                    format!("port {}", one.port),
                    format!("port {}", two.port),
                )
            } else if known_state_change(one.state, two.state) {
                (
                    "state",
                    format!("state {:?}", one.state),
                    format!("state {:?}", two.state),
                )
            } else if one.basis != two.basis {
                ("basis", basis(one.basis), basis(two.basis))
            } else {
                // Compare facts at the two owning rows. Traversal length
                // alone cannot tell absence from an unresolved target.
                if one.outgoing == two.outgoing {
                    continue;
                }
                return Some((
                    Evidence::Step(index, depth, "depends_on"),
                    format!(
                        "For index {index} at {}/{}/{}, the candidate path {} and the reference path {}.",
                        one.scope,
                        one.epoch,
                        one.index,
                        next(one.outgoing, a.get(depth + 1).is_some()),
                        next(two.outgoing, b.get(depth + 1).is_some())
                    ),
                ));
            };
            return Some((
                Evidence::Step(index, depth, field),
                format!(
                    "For index {index} at {}/{}/{}, the candidate reports {candidate} and the reference reports {reference}.",
                    one.scope, one.epoch, one.index
                ),
            ));
        }
    }
    None
}

fn compare(left: &Projection<'_>, right: &Projection<'_>) -> (Decision, String, Option<Evidence>) {
    let ready = left.epoch.is_some() && right.epoch.is_some();
    let facts = left.epoch == right.epoch && left.facts == right.facts;
    let ages = left.age == right.age;
    let dependencies = left.dependencies == right.dependencies;
    let gaps = left.gaps == right.gaps;
    let explanations = left.traces == right.traces;
    let fact = ready.then(|| fact_difference(left, right)).flatten();
    let path = ready.then(|| path_difference(left, right)).flatten();
    let classify = |same: bool, available: bool| {
        if !available {
            "unknown"
        } else if same {
            "match"
        } else {
            "differ"
        }
    };
    let mut detail = format!(
        "Facts {}, ages {}, dependencies {}, gaps {}, explanations {}.",
        classify(facts, ready && (facts || fact.is_some())),
        classify(ages, left.age.is_some() && right.age.is_some()),
        classify(dependencies, ready),
        classify(gaps, true),
        classify(
            explanations,
            ready
                && (explanations
                    || path.is_some()
                    || (left.unresolved.is_empty() && right.unresolved.is_empty())),
        ),
    );
    let difference = if !ready {
        None
    } else if let (Some(a), Some(b)) = (left.age, right.age)
        && a != b
    {
        Some((
            Evidence::Table("observed"),
            format!("Candidate age {a} s, reference age {b} s."),
        ))
    } else {
        fact.or_else(|| dependency_difference(left, right)).or(path)
    };
    let (decision, evidence) = if let Some((evidence, proof)) = difference {
        detail.push_str(&format!(
            " The observed successor results disagree. {proof}"
        ));
        (Decision::Block, Some(evidence))
    } else if ready
        && left.gaps.is_empty()
        && right.gaps.is_empty()
        && facts
        && ages
        && dependencies
        && explanations
    {
        detail.push_str(" Equivalent for this scope.");
        (Decision::Clear, None)
    } else {
        detail.push_str(
            " Equivalence unknown. Missing evidence cannot be replaced by the reference.",
        );
        (Decision::Hold, None)
    };
    for (name, profile) in [("Candidate", left), ("Reference", right)] {
        let ids = profile
            .unresolved
            .iter()
            .filter(|&i| !profile.peer_holds.contains_key(i))
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        if !ids.is_empty() {
            detail.push_str(&format!(" {name} unresolved indices include {ids}."));
        }
        if !profile.peer_holds.is_empty() {
            let ids = profile
                .peer_holds
                .keys()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            detail.push_str(&format!(
                " {name} paths at indices {ids} stop at disputed successor bindings."
            ));
        }
    }
    (decision, detail, evidence)
}

fn report_comparison<'a>(
    report: &mut Assessment,
    old: &Census<'a>,
    source: &Census<'a>,
    other: &Census<'a>,
    candidate: &Inventory<'a>,
    reference: &Inventory<'a>,
) {
    let left = Projection::new(source, candidate);
    let right = Projection::new(other, reference);
    let (decision, detail, proof) = compare(&left, &right);
    report_bindings(report, old, source, other, decision);
    report_scope(report, "candidate", source, &left, candidate);
    report_scope(report, "reference", other, &right, reference);
    let mut witnesses = vec![
        "/input/refresh/at".to_owned(),
        "/input/refresh/replace".to_owned(),
    ];
    witnesses.extend(source.roots.iter().chain(&other.roots).cloned());
    for (owner, profile, cut) in [(source, &left, candidate), (other, &right, reference)] {
        if let Some(evidence) = proof {
            evidence.cite(owner, profile, cut, &mut witnesses);
        }
        if owner.inherited {
            witnesses.push("/input/original/at".to_owned());
        }
        for target in &profile.targets {
            if let Some(table) = cut.get(target) {
                witnesses.extend(table.roots.iter().cloned());
            }
        }
    }
    cite_conflicts(
        &mut witnesses,
        left.peer_holds.values().chain(right.peer_holds.values()),
    );
    report.finding(
        format!("compare-{}", source.scope.id),
        decision,
        format!("Successor comparison for {}", source.scope.id),
        detail,
        witnesses,
    );
}

fn report_plan(report: &mut Assessment, refresh: &Refresh, selected: &BTreeSet<&str>) {
    let extra = refresh
        .replacements
        .iter()
        .map(|t| t.scope.as_str())
        .filter(|id| !selected.contains(id))
        .collect::<BTreeSet<_>>();
    let names = selected.iter().copied().collect::<Vec<_>>().join(", ");
    let mut detail = format!(
        "Replace whole tables for {names}. Recheck all dependencies at second {}. Retain original observation times elsewhere.",
        refresh.at
    );
    let mut decision = Decision::Clear;
    for &id in selected {
        let count = refresh
            .replacements
            .iter()
            .filter(|table| table.scope == id)
            .count();
        if count != 1 {
            detail.push_str(&format!(
                " Expected one replacement for {id}, received {count}."
            ));
            decision = Decision::Hold;
        }
    }
    if !extra.is_empty() {
        detail.push_str(&format!(
            " Ignored unsolicited receipts for {}.",
            extra.into_iter().collect::<Vec<_>>().join(", ")
        ));
        decision = Decision::Hold;
    }
    report.finding(
        "plan",
        decision,
        "Frozen refresh plan",
        detail,
        vec![
            "/input/refresh/replace".into(),
            "/input/refresh/replacements".into(),
            "/input/refresh/at".into(),
        ],
    );
}

fn refresh_review<'a>(
    report: &mut Assessment,
    input: &'a Input,
    refresh: &'a Refresh,
    original: &Inventory<'a>,
) -> Result<()> {
    let selected = refresh
        .replace
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    report_plan(report, refresh, &selected);
    let previous = (input.original.tables.as_slice(), "/input/original/tables");
    let updates = Batch {
        tables: &refresh.replacements,
        root: "/input/refresh/replacements",
        at: refresh.at,
        original: false,
        prior: vec![previous],
    };
    let mut candidate = Inventory::new();
    for (position, scope) in input.scopes.iter().enumerate() {
        let id = scope.id.as_str();
        let prior = original
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("Missing original roster entry"))?;
        let mut current = if selected.contains(id) {
            let mut new = updates.read(scope, position);
            if let (Some(old), Some(replacement)) = (prior.table, new.table)
                && replacement.observed <= old.observed
            {
                new.gaps
                    .insert("replacement did not advance observation time".into());
                new.witnesses.extend(prior.roots.iter().cloned());
            }
            new
        } else {
            let mut inherited = prior.clone();
            inherited.inherited = true;
            inherited.observe_at(refresh.at, "successor");
            inherited.witnesses.push("/input/refresh/at".into());
            inherited
        };
        current.witnesses.push("/input/refresh/replace".into());
        current.check_continuity(prior);
        candidate.insert(id, current);
    }
    // The reference cannot participate in constructing the candidate.
    let full = Batch {
        tables: refresh.reference.as_deref().unwrap_or_default(),
        root: if refresh.reference.is_some() {
            "/input/refresh/reference"
        } else {
            "/input/refresh"
        },
        at: refresh.at,
        original: false,
        prior: vec![previous, (updates.tables, updates.root)],
    };
    let mut reference = read_roster(&input.scopes, &full);
    for (id, other) in &mut reference {
        let prior = original
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("Missing original roster entry"))?;
        other.check_continuity(prior);
        let current = candidate
            .get_mut(id)
            .ok_or_else(|| anyhow::anyhow!("Missing candidate roster entry"))?;
        current.check_peer(other)?;
    }
    report.metric("Successor second", refresh.at);
    report.metric("Selected scopes", selected.len());
    report.metric("Inherited scopes", original.len() - selected.len());
    report.metric("Closed candidate tables", coverage(&candidate));
    report.metric("Closed reference tables", coverage(&reference));
    for (id, prior) in original {
        let current = candidate
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("Missing candidate roster entry"))?;
        let other = reference
            .get(id)
            .ok_or_else(|| anyhow::anyhow!("Missing reference roster entry"))?;
        report_comparison(report, prior, current, other, &candidate, &reference);
    }
    Ok(())
}

fn read_roster<'a>(scopes: &'a [Scope], batch: &Batch<'a>) -> Inventory<'a> {
    scopes
        .iter()
        .enumerate()
        .map(|(i, scope)| (scope.id.as_str(), batch.read(scope, i)))
        .collect()
}

fn coverage(inventory: &Inventory<'_>) -> String {
    format!(
        "{} of {}",
        inventory.values().filter(|source| source.closed()).count(),
        inventory.len()
    )
}

pub fn evaluate(input: &Input) -> Result<Assessment> {
    validate(input)?;
    let batch = Batch {
        tables: &input.original.tables,
        root: "/input/original/tables",
        at: input.original.at,
        original: true,
        prior: Vec::new(),
    };
    let original = read_roster(&input.scopes, &batch);
    let mut report = Assessment::new(
        Decision::Clear,
        if input.refresh.is_some() {
            "Does selective refresh match the full interface inventory?"
        } else {
            "Does the scoped interface inventory close?"
        },
        "",
        "",
    );
    report.metric("Original second", input.original.at);
    report.metric("Closed original tables", coverage(&original));
    for source in original.values() {
        let profile = Projection::new(source, &original);
        report_scope(&mut report, "original", source, &profile, &original);
    }
    if let Some(refresh) = &input.refresh {
        refresh_review(&mut report, input, refresh, &original)?;
    }
    report.decision = report
        .findings
        .iter()
        .map(|f| f.decision)
        .max()
        .unwrap_or(Decision::Hold);
    let (summary, next) = match report.decision {
        Decision::Block => (
            "A binding contradiction or a measured successor difference blocks equivalence. Any open scopes remain unknown.",
            "Compare the named receipts and their observation times. Reconcile the conflicting scope in a new offline cut.",
        ),
        Decision::Hold if input.refresh.is_some() => (
            "Refresh equivalence is unknown. The original findings remain at their own cut. An open receipt cannot authorize a withdrawal.",
            "Supply the missing or corrected scoped evidence and a separate full reference for the same successor time.",
        ),
        Decision::Hold => (
            "Inventory coverage is unknown for at least one required observation. Only closed tables establish totals.",
            "Supply a complete single-snapshot walk and the referenced index generations for the open scopes.",
        ),
        Decision::Clear if input.refresh.is_some() => (
            "Selective and full successor results agree on facts, ages, dependencies, gaps and explanations for every declared scope.",
            "Keep the original and both successor records. This synthetic check establishes neither live state nor independent authorship.",
        ),
        Decision::Clear => (
            "Every declared table closes at the original cut. All recorded dependencies resolve.",
            "Keep the source receipts with their epochs. These synthetic totals cover only the declared scopes.",
        ),
    };
    report.summary = summary.into();
    report.next = next.into();
    Ok(report)
}
