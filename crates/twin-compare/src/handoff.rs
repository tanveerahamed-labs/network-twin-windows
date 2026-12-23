//! Recipient projections are new report-only records. No private root,
//! hidden-row count or unredacted status is inherited by a limited view.
use crate::{
    Finding, Verdict,
    case::{Access, Analysis, Document, Evidence, Field, Focus, Output},
    fingerprint, physical,
    workbook::{Table, Workbook},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use twin_explain::{flow, schedule};
pub const REPORT_FORMAT: &str = "orders-handoff/1";
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    Operator,
    Limited,
}
impl Audience {
    pub fn limited(self) -> bool {
        self == Self::Limited
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permit {
    pub audience: String,
    pub version: u64,
    pub from: u64,
    pub until: u64,
    pub at: u64,
    pub scope: Audience,
    pub may_reexport: bool,
    /// Query reports have a shorter validity than the containing case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query_expires: Option<u64>,
}
impl Permit {
    pub fn select(a: &Access, scope: Audience, at: u64) -> Result<Self> {
        a.authorize(at, scope.limited())?;
        ensure!(a.allow_export, "no export authority");
        Ok(Self {
            audience: if scope.limited() {
                a.audience.clone()
            } else {
                "local-operator".into()
            },
            version: a.access_version,
            may_reexport: a.allow_reexport,
            query_expires: None,
            from: a.grant_from,
            until: a.grant_until,
            at,
            scope,
        })
    }
    pub fn for_document(doc: &Document, scope: Audience, at: u64) -> Result<Self> {
        let mut permit = Self::select(&doc.access, scope, at)?;
        if let Evidence::Query(q) = &doc.evidence {
            let expires = q.grant.expires_at.min(q.question.expires_at);
            ensure!(
                q.grant.allow_export && q.grant.released && at < expires,
                "query release expired"
            );
            permit.until = permit.until.min(expires);
            permit.query_expires = Some(expires);
        }
        Ok(permit)
    }
    pub fn check(&self, audience: &str, version: u64, now: u64) -> Result<()> {
        ensure!(
            self.version > 0
                && self.version == version
                && self.audience == audience
                && self.from <= self.at
                && self.at <= now
                && self.query_expires.is_none_or(|expiry| self.until <= expiry)
                && now < self.until,
            "recipient, version or interval is not permitted"
        );
        Ok(())
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<TransitionContext>,
    pub permit: Permit,
    pub report_only: bool,
    pub can_execute: bool,
    pub scope_label: String,
    pub decision: Option<Verdict>,
    pub focus: Option<Focus>,
    pub ticket: Option<String>,
    pub rows: Vec<Finding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ledger: Option<crate::ledger::Projection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub membership_total: Option<crate::ledger::MembershipTotal>,
    pub next: Option<String>,
    pub sockets: usize,
    pub observations: usize,
    pub sheet_root: Option<String>,
    pub revision: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionContext {
    pub requirement: crate::transition::Requirement,
    pub checkpoints: Verdict,
    pub continuous: Verdict,
    pub actual_delivery: Verdict,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub delivery_ref: String,
    pub format: String,
    pub report: String,
    pub permit: Permit,
    pub workbook: Option<String>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Delivery {
    pub report: Report,
    pub workbook: Option<Workbook>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Reconciliation {
    pub matches: bool,
    pub permitted_cells: usize,
    pub expected_sockets: usize,
    pub supplied_sockets: usize,
    pub expected_observations: usize,
    pub supplied_observations: usize,
    pub missing_sockets: Vec<String>,
    pub unexpected_sockets: usize,
    pub duplicate_keys: usize,
    pub changed_cells: usize,
    pub examples: Vec<String>,
    pub proposal_only: bool,
    pub transferred_authority: bool,
}
fn make_table(columns: &[&str], rows: Vec<Vec<String>>, limited: bool, allowed: usize) -> Table {
    let width = if limited { allowed } else { columns.len() };
    let columns = columns.iter().take(width).map(|k| k.to_string()).collect();
    let rows = rows
        .into_iter()
        .map(|r| r.into_iter().take(width).collect())
        .collect();
    Table { columns, rows }
}
pub fn sheet(
    input: &physical::Input,
    report: &physical::Report,
    limited: bool,
    fields: &[Field],
) -> Result<Workbook> {
    let view = physical::project(input, report, limited)?;
    let mut workbook = Workbook {
        sockets: make_table(physical::SOCKET_COLUMNS, view.sockets, limited, 10),
        observations: make_table(physical::OBSERVATION_COLUMNS, view.observations, limited, 7),
    };
    if limited {
        project_columns(&mut workbook, input, fields)?;
    }
    validate_keys(&workbook)?;
    Ok(workbook)
}
fn restrict(t: &mut Table, allowed: &[usize]) {
    t.columns = allowed.iter().map(|i| t.columns[*i].clone()).collect();
    for r in &mut t.rows {
        *r = allowed.iter().map(|i| r[*i].clone()).collect();
    }
}
fn project_columns(w: &mut Workbook, input: &physical::Input, fields: &[Field]) -> Result<()> {
    let enabled = |f| fields.contains(&f);
    let mut cols = vec![0];
    for i in [1, 4, 7] {
        if enabled(Field::Occupancy) {
            cols.push(i);
        }
        if enabled(Field::Interval) {
            cols.push(i + 1);
        }
        if enabled(Field::Count) {
            cols.push(i + 2);
        }
    }
    restrict(&mut w.sockets, &cols);
    if enabled(Field::Label) {
        w.sockets.columns.push("label".into());
        for row in &mut w.sockets.rows {
            let allowed = input
                .permits
                .sockets
                .iter()
                .find(|g| format!("S{:04}", g.public_ref) == row[0])
                .context("unbound public socket")?;
            let socket = input
                .sockets
                .iter()
                .find(|s| s.id == allowed.id)
                .context("unbound label")?;
            row.push(
                socket
                    .label
                    .as_ref()
                    .map(|v| v.value.clone())
                    .unwrap_or_default(),
            );
        }
    }
    if enabled(Field::Locator) {
        w.sockets.columns.push("evidence_ref".into());
        for row in &mut w.sockets.rows {
            row.push(format!("socket/{}", row[0]));
        }
    }
    let mut cols = vec![0, 1];
    if enabled(Field::Interval) {
        cols.extend([2, 3, 4, 5]);
    }
    if enabled(Field::Role) {
        cols.push(6);
    }
    restrict(&mut w.observations, &cols);
    if enabled(Field::Endpoint) {
        w.observations.columns.push("endpoint_ref".into());
        let mut aliases = std::collections::BTreeMap::new();
        for row in &mut w.observations.rows {
            let grant = input
                .permits
                .observations
                .iter()
                .find(|g| format!("O{:04}", g.public_ref) == row[1])
                .context("unbound public observation")?;
            let record = input
                .observations
                .iter()
                .find(|o| o.id == grant.id)
                .context("unbound endpoint")?;
            let next = aliases.len() + 1;
            let alias = aliases.entry(record.endpoint.as_str()).or_insert(next);
            row.push(format!("E{alias:04}"));
        }
    }
    if enabled(Field::Locator) {
        w.observations.columns.push("evidence_ref".into());
        for row in &mut w.observations.rows {
            row.push(format!("observation/{}", row[1]));
        }
    }
    Ok(())
}
fn validate_keys(book: &Workbook) -> Result<()> {
    let mut keys = BTreeSet::new();
    for row in &book.sockets.rows {
        ensure!(
            row.len() == book.sockets.columns.len()
                && !row[0].is_empty()
                && keys.insert(row[0].as_str()),
            "ambiguous socket reference"
        );
    }
    let mut observations = BTreeSet::new();
    for row in &book.observations.rows {
        ensure!(
            row.len() == book.observations.columns.len()
                && row.len() > 1
                && keys.contains(row[0].as_str())
                && !row[1].is_empty()
                && observations.insert((&row[0], &row[1])),
            "unmatched observation"
        );
    }
    Ok(())
}
/// Aligning by key catches replacements. Ordinal cell reconciliation
/// independently catches sorting, a changed field or a moved observation.
pub fn reconcile(expected: &Workbook, actual: &Workbook) -> Reconciliation {
    let mut changed = 0;
    let mut examples = Vec::new();
    let mut cells = 0;
    let mut duplicate_keys = 0;
    for (name, left, right, width) in [
        ("Sockets", &expected.sockets, &actual.sockets, 1),
        (
            "Observations",
            &expected.observations,
            &actual.observations,
            2,
        ),
    ] {
        let mut keys = BTreeSet::new();
        for row in &right.rows {
            let key = row.iter().take(width).collect::<Vec<_>>();
            if key.len() != width || !keys.insert(key) {
                duplicate_keys += 1;
            }
        }
        cells += (left.rows.len() + 1) * left.columns.len();
        for i in 0..=left.rows.len().max(right.rows.len()) {
            let a = if i == 0 {
                Some(&left.columns)
            } else {
                left.rows.get(i - 1)
            };
            let b = if i == 0 {
                Some(&right.columns)
            } else {
                right.rows.get(i - 1)
            };
            for j in 0..a.map_or(0, Vec::len).max(b.map_or(0, Vec::len)) {
                if a.and_then(|v| v.get(j)) != b.and_then(|v| v.get(j)) {
                    changed += 1;
                    if examples.len() < 24 {
                        examples.push(format!(
                            "{name} row {} / {}",
                            i + 1,
                            left.columns
                                .get(j)
                                .map_or("unexpected column", String::as_str)
                        ));
                    }
                }
            }
        }
    }
    let refs = |t: &Table| {
        t.rows
            .iter()
            .filter_map(|r| r.first().cloned())
            .collect::<BTreeSet<_>>()
    };
    let a = refs(&expected.sockets);
    let b = refs(&actual.sockets);
    Reconciliation {
        matches: expected == actual && duplicate_keys == 0,
        permitted_cells: cells,
        expected_sockets: expected.sockets.rows.len(),
        supplied_sockets: actual.sockets.rows.len(),
        expected_observations: expected.observations.rows.len(),
        supplied_observations: actual.observations.rows.len(),
        missing_sockets: a.difference(&b).cloned().collect(),
        unexpected_sockets: b.difference(&a).count(),
        duplicate_keys,
        changed_cells: changed,
        examples,
        proposal_only: true,
        transferred_authority: false,
    }
}
fn public_guest(c: &crate::change::Input) -> Result<Finding> {
    let mut input = c.plan.proposed.clone();
    input
        .policies
        .retain(|p| p.realm == flow::Realm::W && p.hook == flow::Hook::Ingress);
    input
        .card
        .variants
        .retain(|v| v.hook == flow::Hook::Ingress);
    input.card.unknown_prefix = input
        .card
        .unknown_prefix
        .filter(|p| p.hook == flow::Hook::Ingress);
    input.card.support_choices.clear();
    input.card.unknown_shared_path = None;
    input.card.requirements.clear();
    let r = flow::evaluate(
        &input,
        Some(flow::Subject::Guest),
        schedule::Options::default(),
        &AtomicBool::new(false),
    )?;
    Ok(Finding::new(
        "check-1",
        "Guest",
        "Named ingress denial",
        r.decision,
        "This is the proposed guest policy at ingress. Installation and service remain unobserved.",
        vec!["ingress".into()],
        "Request the permitted ingress evidence.",
    ))
}
impl Delivery {
    pub fn construct(
        doc: &Document,
        out: &Output,
        focus: &Focus,
        scope: Audience,
        at: u64,
    ) -> Result<Self> {
        let permit = Permit::for_document(doc, scope, at)?;
        out.check_focus(doc, focus)?;
        ensure!(
            out.can_report(),
            "a partial or unauthorized query cannot form a full export"
        );
        let mut book = None;
        if let (Evidence::Physical(q), Analysis::Physical(r)) = (&doc.evidence, &out.analysis) {
            book = Some(sheet(q, r, scope.limited(), &doc.access.fields)?);
        }
        let (ledger, membership_total) = match (&doc.evidence, &out.analysis) {
            (Evidence::Ledger(input), Analysis::Ledger(r)) if scope.limited() => {
                ensure!(
                    input.audience == permit.audience && crate::ledger::evaluate(input)? == **r,
                    "ledger or recipient differs from the reviewed evidence"
                );
                if input.membership_total.is_some() {
                    (
                        None,
                        Some(r.membership_total.context("no closed permitted total")?),
                    )
                } else {
                    (Some(crate::ledger::project(r, &permit.audience)?), None)
                }
            }
            (_, Analysis::Ledger(r)) => (r.projection.clone(), None),
            _ => (None, None),
        };
        let (label, decision, selection, ticket, rows, next) = match scope {
            Audience::Operator => {
                let guidance = out.guide()?;
                let ticket = guidance
                    .receipt
                    .as_ref()
                    .map(|s| s.ticket.reference.clone());
                let next = guidance.next.map(|q| q.operation);
                (
                    out.claim_title().to_string(),
                    Some(out.decision),
                    Some(focus.clone()),
                    ticket,
                    out.findings.clone(),
                    next,
                )
            }
            Audience::Limited => match (&doc.evidence, &out.analysis) {
                (Evidence::Physical(_), Analysis::Physical(_)) => {
                    let b = book.as_ref().context("missing physical projection")?;
                    ensure!(
                        !b.sockets.rows.is_empty(),
                        "no authorized physical projection"
                    );
                    (
                        "Permitted socket observations".into(),
                        None,
                        None,
                        None,
                        vec![],
                        Some("Check the listed socket references only.".into()),
                    )
                }
                (Evidence::Change(c), Analysis::Change(_)) => (
                    "Guest ingress only".into(),
                    None,
                    None,
                    None,
                    vec![public_guest(c)?],
                    Some("Review the proposed guest ingress policy. Verify it with an independent observation.".into()),
                ),
                (Evidence::Ledger(_), Analysis::Ledger(_)) => match membership_total {
                    Some(total) => (
                        format!("Derived total · {}", total.value),
                        None, None, None, vec![], None,
                    ),
                    None => (
                        "Permitted inventory and membership".into(),
                        None,
                        None,
                        None,
                        vec![],
                        Some("Reconcile only the listed local references and field states.".into()),
                    ),
                },
                (Evidence::Guide(_), Analysis::Guide(g)) => {
                    let t = g
                        .receipt
                        .as_ref()
                        .context("a permitted ticket is required")?;
                    (
                        "Local ticket acknowledgment".into(),
                        None,
                        None,
                        Some(t.ticket.reference.clone()),
                        vec![],
                        Some("Refer to the authorized investigation owner.".into()),
                    )
                }
                _ => bail!("no independently supported limited view"),
            },
        };
        let mut report = Report {
            format: REPORT_FORMAT.into(),
            transition: match (scope, &out.analysis) {
                (Audience::Operator, Analysis::Transition(t)) => Some(TransitionContext {
                    requirement: t.requirement,
                    checkpoints: t.checkpoints,
                    continuous: t.continuous,
                    actual_delivery: t.actual_delivery,
                }),
                _ => None,
            },
            permit,
            report_only: true,
            can_execute: false,
            scope_label: label,
            decision,
            focus: selection,
            ticket,
            rows,
            ledger,
            membership_total,
            next,
            sockets: book.as_ref().map_or(0, |b| b.sockets.rows.len()),
            observations: book.as_ref().map_or(0, |b| b.observations.rows.len()),
            sheet_root: book.as_ref().map(fingerprint).transpose()?,
            revision: String::new(),
        };
        report.revision = fingerprint(&report)?;
        Ok(Self {
            report,
            workbook: book,
        })
    }
    pub fn check(&self) -> Result<()> {
        let r = &self.report;
        ensure!(
            r.format == REPORT_FORMAT && r.report_only && !r.can_execute,
            "unexpected receipt kind"
        );
        if r.scope_label == crate::case::Study::Query.title() {
            ensure!(
                r.permit
                    .query_expires
                    .is_some_and(|end| r.permit.until <= end),
                "this earlier question report lacks a bound release time. Reissue it from the saved review"
            );
        }
        if let Some(t) = &r.transition {
            let (title, decided) = match t.requirement {
                crate::transition::Requirement::Checkpoints => ("Checkpoints only", t.checkpoints),
                crate::transition::Requirement::Continuous => {
                    ("Continuous protection", t.continuous)
                }
            };
            ensure!(
                r.permit.scope == Audience::Operator
                    && r.scope_label == title
                    && r.decision == Some(decided),
                "transition scope differs"
            );
        }
        if let Some(total) = r.membership_total {
            ensure!(
                r.permit.scope.limited()
                    && r.scope_label == format!("Derived total · {}", total.value)
                    && r.rows.is_empty()
                    && r.ledger.is_none()
                    && r.ticket.is_none()
                    && r.next.is_none()
                    && self.workbook.is_none(),
                "derived total contains data outside its scope"
            );
        }
        if let Some(s) = &r.ledger {
            s.check()?;
            ensure!(
                !r.permit.scope.limited() || s.audience == r.permit.audience,
                "ledger recipient differs"
            );
        }
        let mut regenerated = r.clone();
        regenerated.revision.clear();
        ensure!(fingerprint(&regenerated)? == r.revision, "report differs");
        if r.permit.scope.limited() {
            ensure!(
                r.focus.is_none() && r.decision.is_none(),
                "wider scope not permitted"
            );
        }
        if let Some(b) = &self.workbook {
            validate_keys(b)?;
            ensure!(
                b.sockets.rows.len() == r.sockets
                    && b.observations.rows.len() == r.observations
                    && Some(fingerprint(b)?) == r.sheet_root,
                "workbook does not reconcile"
            );
        } else {
            ensure!(
                r.sockets == 0 && r.observations == 0 && r.sheet_root.is_none(),
                "missing workbook"
            );
        }
        Ok(())
    }
}
