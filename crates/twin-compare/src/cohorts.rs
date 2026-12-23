//! Finite training model for a saved, read-only service question.
//! All evidence is imported. Each condition names a shared Boolean fact.
//! The same assignment is used for every capture and reader.
use crate::{Finding, Verdict, fingerprint, valid_id};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod examples;
pub use examples::{CASES, example, example_for};
mod compare;
#[cfg(test)]
mod tests;

const MAX_SUBJECTS: usize = 24;
const MAX_VARIABLES: usize = 4;

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub tenant: String,
    pub network: String,
    pub realm: String,
    pub site: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subject {
    pub scope: Scope,
    pub id: String,
    pub incarnation: String,
}

impl Subject {
    fn label(&self) -> String {
        let s = &self.scope;
        format!(
            "{}/{}/{}/{}/{}@{}",
            s.tenant, s.network, s.realm, s.site, self.id, self.incarnation
        )
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Root {
    pub id: String,
    pub utc_seconds: u64,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub enum Role {
    Member,
    Guest,
    Staff,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub enum Goal {
    Isolate,
    Reach,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Reader {
    One,
    Two,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Control {
    Ingress,
    Zone,
    Route,
    Listener,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub id: String,
    pub revision: u32,
    pub owner: String,
    pub expires_utc: u64,
    pub roots: [Root; 2],
    pub site: String,
    pub scope: Option<Scope>,
    pub role: Role,
    pub minimum: u16,
    pub service: String,
    pub service_incarnation: String,
    pub goal: Goal,
    /// An extra obligation. It never replaces the full selector.
    pub pinned: Option<Subject>,
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Condition {
    Always,
    When { variable: String, equals: bool },
}

/// Ordered synthetic observations, not a forwarding engine.
/// Reader one treats the legacy receipt as continuation. Reader two
/// recognizes its terminal. Neither reader rewrites the raw capture.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Action {
    Continue,
    Deny,
    Deliver(Subject),
    LegacyReceipt(Subject),
    Unsupported,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub when: Condition,
    pub control: Control,
    pub name: String,
    pub line: u32,
    pub action: Action,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub key: Subject,
    pub role: Role,
    pub member_if: Condition,
    pub witness: String,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub root: Root,
    pub cut: String,
    pub index: u16,
    pub last: bool,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub scope: Scope,
    pub pages: Vec<Page>,
}

/// A network rule is inherited only within its own tenant, network and
/// realm. A site override must explicitly win on priority.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub revision: u32,
    pub tenant: String,
    pub network: String,
    pub realm: String,
    pub site: Option<String>,
    pub priority: u16,
    pub from_utc: u64,
    pub until_utc: u64,
    pub required: Control,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capture {
    pub root: Root,
    pub readers: Vec<Reader>,
    pub inventory: Option<Inventory>,
    pub rules: Vec<Rule>,
}

/// Imported exception metadata. Applicability never changes a technical result.
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deviation {
    pub id: String,
    pub reviewer: String,
    pub purpose: String,
    pub subject: Subject,
    pub check_id: String,
    pub check_revision: u32,
    pub rule_id: String,
    pub rule_revision: u32,
    pub from_utc: u64,
    pub until_utc: u64,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub question: Question,
    pub phrase: Option<String>,
    pub permitted: Vec<Scope>,
    pub a: Capture,
    pub b: Capture,
    /// Earlier observations of this same question, in time order.
    pub history: Vec<Capture>,
    pub deviations: Vec<Deviation>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub enum Coverage {
    Admitted,
    Empty,
    Partial,
    Invisible,
    MovingPages,
    StalePage,
    ReaderMissing,
}

impl Coverage {
    fn complete(self) -> bool {
        matches!(self, Self::Admitted | Self::Empty)
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub enum Policy {
    Applied {
        required: Control,
        sources: Vec<(String, u32)>,
    },
    Conflict,
    NoActiveRule,
    ExpiredQuestion,
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Outcome {
    Denied,
    Delivered(Subject),
    RestrictedDelivery,
    ConflictingRows,
    Unsupported,
    LostCheck,
}

impl Outcome {
    fn supported(&self) -> bool {
        matches!(
            self,
            Self::Delivered(_) | Self::RestrictedDelivery | Self::Denied
        )
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct StepProof {
    pub control: Control,
    pub name: String,
    pub line: u32,
    pub when: Condition,
    /// None indicates continuation. A foreign delivery carries no identifier.
    pub action: Option<Outcome>,
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Trace {
    pub outcome: Outcome,
    pub decisive: Option<Control>,
    pub steps: Vec<StepProof>,
    pub wrong_terminal: bool,
    pub behavior: Verdict,
    pub enforcement: Verdict,
    pub technical: Verdict,
}

/// One scoped, reader-specific account, with foreign terminals already redacted.
#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct RowProof {
    pub witness: String,
    pub selected: bool,
    pub trace: Trace,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub key: Subject,
    pub selected: bool,
    pub selection_uncertain: bool,
    pub witnesses: Vec<String>,
    pub trace: Trace,
    /// All distinct accounts when a single trace cannot record every source.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<RowProof>,
    /// The observations disagree on the ordered, named controls.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub source_disagreement: bool,
    pub active_deviations: Vec<String>,
    pub expired_deviations: Vec<String>,
}

impl Observation {
    fn traces(&self) -> impl Iterator<Item = &Trace> {
        self.alternatives
            .is_empty()
            .then_some(&self.trace)
            .into_iter()
            .chain(self.alternatives.iter().map(|r| &r.trace))
    }

    fn delivered(&self) -> bool {
        self.traces().all(|t| {
            matches!(
                t.outcome,
                Outcome::Delivered(_) | Outcome::RestrictedDelivery
            )
        })
    }

    /// Test each actual account before combining them. Otherwise a denial
    /// from one row could be paired with the control from a different row.
    fn checked(&self, test: impl Fn(&Trace) -> Verdict) -> Verdict {
        let result = Verdict::across(self.traces().map(test));
        if self.source_disagreement {
            Verdict::all([result, Verdict::Hold])
        } else {
            result
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct World {
    /// Index into Report::assignments. A listed variable is true.
    pub assignment: usize,
    pub observations: Vec<Observation>,
}

impl World {
    fn find(&self, key: &Subject) -> Option<&Observation> {
        self.observations.iter().find(|o| &o.key == key)
    }
}

#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub lower: Vec<Subject>,
    pub upper: Vec<Subject>,
    /// Additional unenumerated identities may exist beyond the known keys.
    pub open: bool,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct PageWitness {
    pub root: Root,
    pub cut: String,
    pub index: u16,
    pub last: bool,
    pub rows: usize,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub root: Root,
    pub reader: Reader,
    pub coverage: Coverage,
    pub pages: Vec<PageWitness>,
    /// A correlated population can have a guaranteed size larger than
    /// the set of keys which appear in every world.
    pub count_lower: usize,
    pub count_upper: Option<usize>,
    pub policy: Policy,
    pub policy_evidence: Vec<Rule>,
    pub population: Bounds,
    pub worlds: Vec<World>,
}

impl Cell {
    fn winners(&self) -> impl Iterator<Item = &Rule> {
        self.policy_evidence.iter().filter(|rule| {
            matches!(&self.policy, Policy::Applied { sources, .. }
                if sources.iter().any(|(id, revision)| *id == rule.id && *revision == rule.revision))
        })
    }

    // Source labels alone cannot distinguish a reused revision from an
    // unchanged winner. Ignore inactive and shadowed rules.
    fn same_policy(&self, other: &Self) -> bool {
        self.policy == other.policy && self.winners().eq(other.winners())
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Witness {
    pub key: Subject,
    pub assignments: Vec<usize>,
}

#[derive(Debug, Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    pub definite: Vec<Subject>,
    pub investigate: Vec<Subject>,
    pub feasible: Vec<Witness>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Difference {
    pub key: Subject,
    pub assignment: usize,
    pub entered: bool,
    pub left: bool,
    pub unobservable: bool,
    pub lost_check: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub source_disagreement: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub conflicting_rows: bool,
    pub changed_outcome: bool,
    pub changed_control: bool,
    pub first_changed_step: Option<usize>,
    pub first_changed_control: Option<Control>,
    pub wrong_terminal: bool,
    pub newly_exposed: bool,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
pub enum Axis {
    CaptureOne,
    CaptureTwo,
    ReinterpretA,
    ReinterpretB,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Comparison {
    pub axis: Axis,
    pub from: String,
    pub to: String,
    pub complete: bool,
    pub policy_changed: bool,
    pub passing_before: Bounds,
    pub passing_after: Bounds,
    pub losses: Delta,
    pub gains: Delta,
    pub changes: Vec<Difference>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Episode {
    pub subject: Subject,
    pub policy: Policy,
    pub number: usize,
    pub violations: Vec<Root>,
    pub gaps: Vec<Root>,
    pub verified_repair: Option<Root>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    pub choices: Vec<Scope>,
    pub normalized: Option<Question>,
    pub question_digest: Option<String>,
    pub assignments: Vec<Vec<String>>,
    /// A1, A2, B1 and B2, in that order.
    pub cells: Vec<Cell>,
    pub comparisons: Vec<Comparison>,
    pub episodes: Vec<Episode>,
}

fn ids(values: &[&str]) -> Result<()> {
    ensure!(
        values.iter().all(|s| valid_id(s)),
        "invalid or oversized identifier"
    );
    Ok(())
}

fn scope_ids(s: &Scope) -> Result<()> {
    ids(&[&s.tenant, &s.network, &s.realm, &s.site])
}

fn subject_ids(k: &Subject) -> Result<()> {
    scope_ids(&k.scope)?;
    ids(&[&k.id, &k.incarnation])
}

fn condition(c: &Condition, vars: &mut BTreeSet<String>) -> Result<()> {
    if let Condition::When { variable, .. } = c {
        ids(&[variable])?;
        vars.insert(variable.clone());
        ensure!(vars.len() <= MAX_VARIABLES, "too many shared variables");
    }
    Ok(())
}

fn validate_capture(c: &Capture) -> Result<()> {
    ids(&[&c.root.id])?;
    ensure!(
        c.readers.len() <= 2 && c.readers.iter().collect::<BTreeSet<_>>().len() == c.readers.len(),
        "duplicate reader"
    );
    ensure!(c.rules.len() <= 12, "too many rules");
    let mut rules = BTreeSet::new();
    for r in &c.rules {
        ids(&[&r.id, &r.tenant, &r.network, &r.realm])?;
        if let Some(s) = &r.site {
            ids(&[s])?;
        }
        ensure!(
            r.revision > 0 && r.from_utc < r.until_utc && rules.insert(&r.id),
            "invalid or duplicate rule"
        );
    }
    let Some(inv) = &c.inventory else {
        return Ok(());
    };
    scope_ids(&inv.scope)?;
    ensure!(inv.pages.len() <= 8, "too many pages");
    let mut rows = 0;
    for p in &inv.pages {
        ids(&[&p.cut, &p.root.id])?;
        rows += p.rows.len();
        ensure!(rows <= MAX_SUBJECTS, "too many inventory rows");
        for row in &p.rows {
            subject_ids(&row.key)?;

            ids(&[&row.witness])?;
            if let Condition::When { variable, .. } = &row.member_if {
                ids(&[variable])?;
            }
            ensure!(row.steps.len() <= 8, "too many trace steps");
            for step in &row.steps {
                ids(&[&step.name])?;
                if let Condition::When { variable, .. } = &step.when {
                    ids(&[variable])?;
                }
                if let Action::Deliver(k) | Action::LegacyReceipt(k) = &step.action {
                    subject_ids(k)?;
                }
            }
        }
    }
    Ok(())
}

fn validate(input: &Input) -> Result<(Vec<Scope>, Vec<String>)> {
    let q = &input.question;
    ids(&[&q.id, &q.owner, &q.site, &q.service, &q.service_incarnation])?;
    ensure!(
        q.revision > 0 && (1..=MAX_SUBJECTS).contains(&(q.minimum as usize)),
        "invalid revision or minimum"
    );
    ensure!(
        q.roots == [input.a.root.clone(), input.b.root.clone()],
        "stale root substitution"
    );
    ensure!(
        input.permitted.len() <= 12 && input.history.len() <= 4 && input.deviations.len() <= 24,
        "request exceeds training limits"
    );
    let mut choices = BTreeSet::new();
    for s in &input.permitted {
        scope_ids(s)?;
        if s.site == q.site {
            choices.insert(s.clone());
        }
    }
    if let Some(s) = &q.scope {
        ensure!(choices.contains(s), "unpermitted scope");
    }
    if let Some(k) = &q.pinned {
        subject_ids(k)?;
        ensure!(
            q.scope.as_ref() == Some(&k.scope),
            "pin must match explicit scope"
        );
    }
    if let Some(phrase) = &input.phrase {
        let noun = match q.role {
            Role::Member => "members",
            Role::Guest => "guests",
            Role::Staff => "staff",
        };
        ensure!(
            phrase == &format!("Which {} {} changed at {}?", q.service, noun, q.site),
            "unsupported phrase or inconsistent typed bindings"
        );
    }
    let mut exceptions = BTreeSet::new();
    for d in &input.deviations {
        ids(&[&d.id, &d.reviewer, &d.purpose, &d.check_id, &d.rule_id])?;
        subject_ids(&d.subject)?;
        ensure!(
            d.check_revision > 0
                && d.rule_revision > 0
                && d.from_utc < d.until_utc
                && exceptions.insert(&d.id),
            "invalid or duplicate deviation"
        );
    }
    let mut vars = BTreeSet::new();
    let mut roots = BTreeSet::new();
    let mut last = None;
    for c in input.history.iter().chain([&input.a, &input.b]) {
        ensure!(
            roots.insert(&c.root.id) && last.is_none_or(|t| t < c.root.utc_seconds),
            "roots must be distinct and chronological"
        );
        last = Some(c.root.utc_seconds);
        validate_capture(c)?;
        if let Some(scope) = q.scope.as_ref() {
            // Scope admission precedes assignment discovery. An invisible
            // controller or a rejected page cannot enlarge the proof domain.
            let reader = if (c.root == input.a.root || c.root == input.b.root)
                && !c.readers.contains(&Reader::Two)
            {
                Reader::One
            } else {
                Reader::Two
            };
            for group in visible_rows(c, scope, reader).1 {
                for r in group {
                    condition(&r.member_if, &mut vars)?;
                    for step in &r.steps {
                        condition(&step.when, &mut vars)?;
                    }
                }
            }
        }
    }
    Ok((choices.into_iter().collect(), vars.into_iter().collect()))
}

fn policy(c: &Capture, q: &Question, scope: &Scope) -> Policy {
    policy_at(c, q, scope, c.root.utc_seconds)
}

/// The capture is historical. Its use as a current prerequisite ends at the
/// first policy change or question expiry, even if the old rule later returns.
pub(crate) fn current_until(input: &Input) -> Option<u64> {
    let c = &input.b;
    let q = &input.question;
    let scope = q.scope.as_ref()?;
    let basis = policy(c, q, scope);
    if !matches!(basis, Policy::Applied { .. }) {
        return None;
    }
    let cut = c.root.utc_seconds;
    let end = c
        .rules
        .iter()
        .flat_map(|r| [r.from_utc, r.until_utc])
        .filter(|&t| t > cut && t < q.expires_utc)
        .filter(|&t| policy_at(c, q, scope, t) != basis)
        .min()
        .unwrap_or(q.expires_utc);
    Some(end)
}

fn policy_at(c: &Capture, q: &Question, scope: &Scope, t: u64) -> Policy {
    if t >= q.expires_utc {
        return Policy::ExpiredQuestion;
    }
    let applicable = c.rules.iter().filter(|r| {
        r.tenant == scope.tenant
            && r.network == scope.network
            && r.realm == scope.realm
            && r.site.as_ref().is_none_or(|site| site == &scope.site)
            && r.from_utc <= t
            && t < r.until_utc
    });
    let Some(winner) = applicable.clone().max_by_key(|r| r.priority) else {
        return Policy::NoActiveRule;
    };
    let mut sources = vec![];
    for r in applicable.filter(|r| r.priority == winner.priority) {
        if winner.required != r.required {
            return Policy::Conflict;
        }
        sources.push((r.id.clone(), r.revision));
    }
    sources.sort();
    Policy::Applied {
        required: winner.required,
        sources,
    }
}

fn visible_rows<'a>(
    c: &'a Capture,
    scope: &Scope,
    reader: Reader,
) -> (Coverage, Vec<Vec<&'a Row>>) {
    if !c.readers.contains(&reader) {
        return (Coverage::ReaderMissing, vec![]);
    };
    let Some(inv) = c.inventory.as_ref().filter(|i| &i.scope == scope) else {
        return (Coverage::Invisible, vec![]);
    };
    let mut pages = inv.pages.iter().collect::<Vec<_>>();
    pages.sort_by_key(|p| p.index);
    let Some(first) = pages.first() else {
        return (Coverage::Partial, vec![]);
    };
    if pages.iter().any(|p| p.root != c.root) {
        return (Coverage::StalePage, vec![]);
    };
    let mut rows = BTreeMap::<&Subject, Vec<&Row>>::new();
    let mut mixed_scope = false;
    for (i, p) in pages.iter().enumerate() {
        if p.cut != first.cut || p.index as usize != i || (p.last && i + 1 != pages.len()) {
            return (Coverage::MovingPages, vec![]);
        }
        for row in &p.rows {
            if &row.key.scope != scope {
                mixed_scope = true;
                continue;
            }
            let variants = rows.entry(&row.key).or_default();
            if !variants.contains(&row) {
                variants.push(row);
            }
        }
    }
    let coverage = if mixed_scope || !pages.last().is_some_and(|p| p.last) {
        Coverage::Partial
    } else if rows.is_empty() {
        Coverage::Empty
    } else {
        Coverage::Admitted
    };
    (coverage, rows.into_values().collect())
}

fn applies(c: &Condition, assignment: &[String]) -> bool {
    match c {
        Condition::Always => true,
        Condition::When { variable, equals } => assignment.contains(variable) == *equals,
    }
}

fn trace(row: &Row, q: &Question, policy: &Policy, reader: Reader, assignment: &[String]) -> Trace {
    let mut steps = Vec::new();
    let mut outcome = Outcome::LostCheck;
    let mut decisive = None;
    for s in row.steps.iter().filter(|s| applies(&s.when, assignment)) {
        let action = match &s.action {
            Action::Continue => None,
            Action::LegacyReceipt(_) if reader == Reader::One => None,
            Action::LegacyReceipt(k) | Action::Deliver(k) if k.scope != row.key.scope => {
                Some(Outcome::RestrictedDelivery)
            }
            Action::LegacyReceipt(k) | Action::Deliver(k) => Some(Outcome::Delivered(k.clone())),
            Action::Deny => Some(Outcome::Denied),
            Action::Unsupported => Some(Outcome::Unsupported),
        };
        steps.push(StepProof {
            control: s.control,
            name: s.name.clone(),
            line: s.line,
            when: s.when.clone(),
            action: action.clone(),
        });
        let Some(stop) = action else {
            continue;
        };
        outcome = stop;
        decisive = Some(s.control);
        break;
    }
    let wrong_terminal = outcome == Outcome::RestrictedDelivery
        || matches!(&outcome,Outcome::Delivered(k) if
        k.scope!=row.key.scope || k.id!=q.service || k.incarnation!=q.service_incarnation);
    let behavior = match (&outcome, q.goal) {
        (Outcome::Denied, Goal::Isolate) => Verdict::Clear,
        (Outcome::Delivered(_), Goal::Reach) if !wrong_terminal => Verdict::Clear,
        (Outcome::Denied | Outcome::Delivered(_) | Outcome::RestrictedDelivery, _) => {
            Verdict::Block
        }
        _ => Verdict::Hold,
    };
    let enforcement = match policy {
        Policy::Applied { required, .. } if outcome.supported() => {
            if decisive == Some(*required) {
                Verdict::Clear
            } else {
                Verdict::Block
            }
        }
        _ => Verdict::Hold,
    };
    Trace {
        outcome,
        decisive,
        steps,
        wrong_terminal,
        behavior,
        enforcement,
        technical: Verdict::all([behavior, enforcement]),
    }
}

// Membership, terminal behavior and source identity are distinct facts.
// Reconcile only within one subject, capture, reader and assignment.
fn reconcile(
    group: &[&Row],
    q: &Question,
    cell: &Cell,
    assignment: &[String],
    deviations: &[Deviation],
) -> Observation {
    let key = &group[0].key;
    let mut alternatives = group
        .iter()
        .map(|row| RowProof {
            witness: row.witness.clone(),
            selected: row.role == q.role && applies(&row.member_if, assignment),
            trace: trace(row, q, &cell.policy, cell.reader, assignment),
        })
        .collect::<Vec<_>>();
    alternatives.sort();
    alternatives.dedup();
    let mut witnesses = alternatives
        .iter()
        .map(|r| r.witness.clone())
        .collect::<Vec<_>>();
    witnesses.dedup();
    let selected = alternatives.iter().all(|r| r.selected);
    let selection_uncertain = !selected && alternatives.iter().any(|r| r.selected);
    let first = &alternatives[0].trace;
    let source_disagreement = alternatives.iter().any(|r| {
        first.steps.iter().map(|s| (s.control, &s.name)).ne(r
            .trace
            .steps
            .iter()
            .map(|s| (s.control, &s.name)))
    });
    let mut summary = first.clone();
    if alternatives
        .iter()
        .any(|r| r.trace.outcome != first.outcome)
    {
        summary.outcome = Outcome::ConflictingRows;
    }
    if alternatives
        .iter()
        .any(|r| r.trace.decisive != first.decisive)
    {
        summary.decisive = None;
    }
    if source_disagreement || summary.outcome == Outcome::ConflictingRows {
        // Do not present one disputed path as the explanation for all rows.
        summary.steps.clear();
    }
    summary.wrong_terminal = alternatives.iter().all(|r| r.trace.wrong_terminal);
    summary.behavior = Verdict::across(alternatives.iter().map(|r| r.trace.behavior));
    if alternatives.len() == 1 {
        alternatives.clear();
    }

    let mut active_deviations = vec![];
    let mut expired_deviations = vec![];
    if let Policy::Applied { sources, .. } = &cell.policy {
        let t = cell.root.utc_seconds;
        for d in deviations {
            if &d.subject != key
                || d.check_id != q.id
                || d.check_revision != q.revision
                || d.from_utc > t
                || !sources.contains(&(d.rule_id.clone(), d.rule_revision))
            {
                continue;
            }
            if t >= d.until_utc {
                expired_deviations.push(d.id.clone())
            } else {
                active_deviations.push(d.id.clone())
            }
        }
    }
    active_deviations.sort();
    expired_deviations.sort();
    let mut out = Observation {
        key: key.clone(),
        selected,
        selection_uncertain,
        witnesses,
        trace: summary,
        alternatives,
        source_disagreement,
        active_deviations,
        expired_deviations,
    };
    out.trace.enforcement = out.checked(|t| t.enforcement);
    out.trace.technical = out.checked(|t| t.technical);
    out
}

fn cell(
    input: &Input,
    cap: &Capture,
    reader: Reader,
    scope: &Scope,
    assignments: &[Vec<String>],
    baseline: Option<&Cell>,
) -> Cell {
    let (coverage, rows) = visible_rows(cap, scope, reader);
    let mut pages = vec![];
    if let Some(inv) = cap.inventory.as_ref().filter(|i| &i.scope == scope) {
        pages = inv
            .pages
            .iter()
            .map(|p| PageWitness {
                root: p.root.clone(),
                cut: p.cut.clone(),
                index: p.index,
                last: p.last,
                rows: p
                    .rows
                    .iter()
                    .filter(|r| &r.key.scope == scope)
                    .map(|r| &r.key)
                    .collect::<BTreeSet<_>>()
                    .len(),
            })
            .collect();
        pages.sort_by(|p, q| {
            (
                p.index,
                &p.cut,
                &p.root.id,
                p.root.utc_seconds,
                p.last,
                p.rows,
            )
                .cmp(&(
                    q.index,
                    &q.cut,
                    &q.root.id,
                    q.root.utc_seconds,
                    q.last,
                    q.rows,
                ))
        });
    }
    let mut policy_evidence = cap
        .rules
        .iter()
        .filter(|r| {
            r.tenant == scope.tenant
                && r.network == scope.network
                && r.realm == scope.realm
                && r.site.as_ref().is_none_or(|s| s == &scope.site)
        })
        .cloned()
        .collect::<Vec<_>>();
    policy_evidence.sort_by(|x, y| x.id.cmp(&y.id));
    let mut result = Cell {
        root: cap.root.clone(),
        reader,
        coverage,
        pages,
        count_lower: 0,
        count_upper: None,
        policy_evidence,
        policy: policy(cap, &input.question, scope),
        population: Bounds {
            open: !coverage.complete(),
            ..Bounds::default()
        },
        worlds: vec![],
    };
    // The imported exception names only an ID and revision. Transfer it
    // from A to B only if the full set of winning rule bodies is identical.
    let deviations = if baseline.is_some_and(|a| !a.same_policy(&result)) {
        &[][..]
    } else {
        input.deviations.as_slice()
    };
    for (assignment, values) in assignments.iter().enumerate() {
        let observations = rows
            .iter()
            .map(|r| reconcile(r, &input.question, &result, values, deviations))
            .collect();
        result.worlds.push(World {
            assignment,
            observations,
        });
    }
    let counts = result
        .worlds
        .iter()
        .map(|w| w.observations.iter().filter(|o| o.selected).count());
    result.count_lower = counts.clone().min().unwrap_or(0);
    if coverage.complete() {
        result.count_upper = result
            .worlds
            .iter()
            .map(|w| {
                w.observations
                    .iter()
                    .filter(|o| o.selected || o.selection_uncertain)
                    .count()
            })
            .max();
    }
    for group in rows {
        let row = group[0];
        let selected = result
            .worlds
            .iter()
            .filter(|w| w.find(&row.key).is_some_and(|o| o.selected))
            .count();
        if selected > 0
            || result
                .worlds
                .iter()
                .any(|w| w.find(&row.key).is_some_and(|o| o.selection_uncertain))
        {
            result.population.upper.push(row.key.clone());
        }
        if selected == assignments.len() {
            result.population.lower.push(row.key.clone());
        }
    }
    result
}

fn episodes(
    input: &Input,
    scope: &Scope,
    assignments: &[Vec<String>],
    a: &Cell,
    b: &Cell,
) -> Vec<Episode> {
    let history = input
        .history
        .iter()
        .filter(|cap| cap.inventory.as_ref().is_none_or(|inv| &inv.scope == scope))
        .map(|cap| cell(input, cap, Reader::Two, scope, assignments, None))
        .collect::<Vec<_>>();
    let mut result: Vec<(&Cell, Episode)> = vec![];
    for c in history.iter().chain([a, b]) {
        for (start, e) in result
            .iter_mut()
            .filter(|(_, e)| e.verified_repair.is_none())
        {
            if !start.same_policy(c) || !c.population.lower.contains(&e.subject) {
                e.gaps.push(c.root.clone());
                continue;
            }
            let status = Verdict::across(c.worlds.iter().map(|w| {
                w.find(&e.subject)
                    .map_or(Verdict::Hold, |o| o.trace.technical)
            }));
            match status {
                Verdict::Clear
                    if c.coverage.complete()
                        && c.count_lower >= input.question.minimum as usize =>
                {
                    e.verified_repair = Some(c.root.clone());
                }
                Verdict::Block => e.violations.push(c.root.clone()),
                _ => e.gaps.push(c.root.clone()),
            }
        }
        if !matches!(c.policy, Policy::Applied { .. }) {
            continue;
        }
        for key in &c.population.lower {
            let previous = result
                .iter()
                .filter(|(start, e)| e.subject == *key && start.same_policy(c));
            if previous.clone().any(|(_, e)| e.verified_repair.is_none()) {
                continue;
            }
            if c.worlds.iter().all(|w| {
                w.find(key)
                    .is_some_and(|o| o.trace.technical == Verdict::Block)
            }) {
                let number = previous.count() + 1;
                result.push((
                    c,
                    Episode {
                        subject: key.clone(),
                        policy: c.policy.clone(),
                        number,
                        violations: vec![c.root.clone()],
                        gaps: vec![],
                        verified_repair: None,
                    },
                ));
            }
        }
    }
    result.into_iter().map(|(_, episode)| episode).collect()
}

pub fn evaluate(input: &Input) -> Result<Report> {
    review(input, false)
}

/// Review the candidate and require paired results under the original
/// requirement for every selected or pinned subject, including new members.
pub fn evaluate_equivalence(input: &Input) -> Result<Report> {
    review(input, true)
}

fn review(input: &Input, require_equivalence: bool) -> Result<Report> {
    let (choices, vars) = validate(input)?;
    let q = &input.question;
    let Some(scope) = &q.scope else {
        let findings = vec![Finding::new(
            "cohort.choose",
            &q.id,
            "Scope",
            Verdict::Hold,
            format!(
                "{} permitted choices. The service and roots are pinned, but no scope was selected.",
                choices.len()
            ),
            vec![q.id.clone()],
            "Select one listed scope explicitly and save the bound question.",
        )];
        return Ok(Report {
            decision: Verdict::Hold,
            findings,
            choices,
            normalized: None,
            question_digest: None,
            assignments: vec![],
            cells: vec![],
            comparisons: vec![],
            episodes: vec![],
        });
    };
    let assignments = (0..(1usize << vars.len()))
        .map(|mask| {
            vars.iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, v)| v.clone())
                .collect()
        })
        .collect::<Vec<_>>();
    let a1 = cell(input, &input.a, Reader::One, scope, &assignments, None);
    let a2 = cell(input, &input.a, Reader::Two, scope, &assignments, None);
    let b1 = cell(input, &input.b, Reader::One, scope, &assignments, Some(&a1));
    let b2 = cell(input, &input.b, Reader::Two, scope, &assignments, Some(&a2));
    let comparisons = vec![
        compare::axis(q, Axis::CaptureOne, &a1, &b1),
        compare::axis(q, Axis::CaptureTwo, &a2, &b2),
        compare::axis(q, Axis::ReinterpretA, &a1, &a2),
        compare::axis(q, Axis::ReinterpretB, &b1, &b2),
    ];
    let (decision, findings) = compare::assess(q, &a2, &b2, &comparisons[1], require_equivalence)?;
    let episodes = episodes(input, scope, &assignments, &a2, &b2);
    Ok(Report {
        decision,
        findings,
        choices,
        normalized: Some(q.clone()),
        question_digest: Some(fingerprint(q)?),
        assignments,
        cells: vec![a1, a2, b1, b2],
        comparisons,
        episodes,
    })
}
