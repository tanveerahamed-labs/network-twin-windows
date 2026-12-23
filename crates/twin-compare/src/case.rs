//! The public JSON contract is shared by desktop, command line and replay.
use crate::{
    Finding, Verdict, asof, change, cohorts, continuity, fingerprint, guide, inventory, ledger,
    physical, query, resources, transition, valid_id, waves,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicBool, Ordering},
};
use twin_explain::worlds;

pub const FORMAT: &str = "orders-compare/1";
pub const INPUT_LIMIT: usize = 1024 * 1024;
pub const RESULT_LIMIT: usize = 24 * 1024 * 1024;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Study {
    Change,
    Asof,
    Ledger,
    Cohorts,
    Query,
    Inventory,
    Physical,
    Resources,
    Transition,
    Strategy,
    Waves,
    Continuity,
    Guide,
}
impl Study {
    pub const ALL: [Self; 13] = [
        Self::Change,
        Self::Asof,
        Self::Ledger,
        Self::Cohorts,
        Self::Query,
        Self::Inventory,
        Self::Physical,
        Self::Resources,
        Self::Transition,
        Self::Strategy,
        Self::Waves,
        Self::Continuity,
        Self::Guide,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Asof => "asof",
            Self::Ledger => "ledger",
            Self::Change => "change",
            Self::Cohorts => "cohorts",
            Self::Query => "query",
            Self::Inventory => "inventory",
            Self::Physical => "physical",
            Self::Resources => "resources",
            Self::Transition => "transition",
            Self::Strategy => "strategy",
            Self::Waves => "waves",
            Self::Continuity => "continuity",
            Self::Guide => "guide",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Asof => "Incident history",
            Self::Ledger => "Recipient ledger",
            Self::Change => "Change review",
            Self::Cohorts => "Cohort comparison",
            Self::Query => "Saved questions",
            Self::Inventory => "Inventory and intent",
            Self::Physical => "Port moves",
            Self::Resources => "Shared resources",
            Self::Transition => "Transitions",
            Self::Strategy => "Decision strategy",
            Self::Waves => "Waves and recovery",
            Self::Continuity => "Service history",
            Self::Guide => "Guided investigation",
        }
    }
    pub fn cases(self) -> &'static [&'static str] {
        match self {
            Self::Asof => asof::CASES,
            Self::Ledger => ledger::CASES,
            Self::Change => change::CASES,
            Self::Cohorts => cohorts::CASES,
            Self::Query => query::CASES,
            Self::Inventory => inventory::CASES,
            Self::Physical => physical::CASES,
            Self::Resources => resources::CASES,
            Self::Transition => transition::CASES,
            Self::Strategy => &["hidden", "observed", "late", "one-attempt", "conditional"],
            Self::Waves => waves::CASES,
            Self::Continuity => continuity::CASES,
            Self::Guide => guide::CASES,
        }
    }
    pub fn parse(name: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|s| s.name() == name)
            .context("unknown S3 study")
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "study",
    content = "input",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Evidence {
    Asof(Box<asof::Input>),
    Ledger(Box<ledger::Input>),
    Change(Box<change::Input>),
    Cohorts(Box<cohorts::Input>),
    Query(Box<query::Input>),
    Inventory(Box<inventory::Input>),
    Physical(Box<physical::Input>),
    Resources(Box<resources::Input>),
    Transition(Box<transition::Input>),
    Strategy(Box<worlds::Input>),
    Waves(Box<waves::Input>),
    Continuity(Box<continuity::Input>),
    Guide(Box<guide::Input>),
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub schema: String,
    pub evidence: Evidence,
    pub access: Access,
}
/// Inert synthetic entitlement. No real identity or clock is authenticated.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Access {
    pub case_id: String,
    pub map: String,
    pub access_version: u64,
    pub audience: String,
    pub grant_from: u64,
    pub grant_until: u64,
    pub active: bool,
    pub allow_full: bool,
    pub allow_limited: bool,
    #[serde(default)]
    pub allow_export: bool,
    #[serde(default)]
    pub allow_reexport: bool,
    #[serde(default = "visible_fields")]
    pub fields: Vec<Field>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Occupancy,
    Interval,
    Count,
    Label,
    Role,
    Endpoint,
    Locator,
}
fn visible_fields() -> Vec<Field> {
    vec![Field::Occupancy, Field::Interval, Field::Count, Field::Role]
}
impl Access {
    pub fn authorize(&self, now: u64, limited: bool) -> Result<()> {
        ensure!(
            self.active
                && self.grant_from <= now
                && now < self.grant_until
                && if limited {
                    self.allow_limited
                } else {
                    self.allow_full
                },
            "review unavailable under this synthetic grant"
        );
        Ok(())
    }
}
impl Document {
    pub fn study(&self) -> Study {
        match &self.evidence {
            Evidence::Asof(_) => Study::Asof,
            Evidence::Ledger(_) => Study::Ledger,
            Evidence::Change(_) => Study::Change,
            Evidence::Cohorts(_) => Study::Cohorts,
            Evidence::Query(_) => Study::Query,
            Evidence::Inventory(_) => Study::Inventory,
            Evidence::Physical(_) => Study::Physical,
            Evidence::Resources(_) => Study::Resources,
            Evidence::Transition(_) => Study::Transition,
            Evidence::Strategy(_) => Study::Strategy,
            Evidence::Waves(_) => Study::Waves,
            Evidence::Continuity(_) => Study::Continuity,
            Evidence::Guide(_) => Study::Guide,
        }
    }
    pub fn example(study: Study, name: &str) -> Result<Self> {
        ensure!(
            study.cases().contains(&name),
            "unrecognized exercise in this study"
        );
        let evidence = match study {
            Study::Asof => Evidence::Asof(Box::new(asof::example(name)?)),
            Study::Ledger => Evidence::Ledger(Box::new(ledger::example(name)?)),
            Study::Change => Evidence::Change(Box::new(change::example(name)?)),
            Study::Cohorts => Evidence::Cohorts(Box::new(cohorts::example(name)?)),
            Study::Query => Evidence::Query(Box::new(query::example(name)?)),
            Study::Inventory => Evidence::Inventory(Box::new(inventory::example(name)?)),
            Study::Physical => Evidence::Physical(Box::new(physical::example(name)?)),
            Study::Resources => Evidence::Resources(Box::new(resources::example(name)?)),
            Study::Transition => Evidence::Transition(Box::new(transition::example(name)?)),
            Study::Strategy => Evidence::Strategy(Box::new(worlds::example(name)?)),
            Study::Waves => Evidence::Waves(Box::new(waves::example(name)?)),
            Study::Continuity => Evidence::Continuity(Box::new(continuity::example(name)?)),
            Study::Guide => Evidence::Guide(Box::new(guide::example(name)?)),
        };
        let doc = Self {
            schema: FORMAT.into(),
            evidence,
            access: Access {
                case_id: format!("orders-{}", study.name()),
                map: format!("map-{}", study.name()),
                access_version: 1,
                audience: "customer-demo".into(),
                grant_from: 1,
                grant_until: 1000,
                active: true,
                allow_full: true,
                allow_export: true,
                allow_reexport: false,
                fields: if study == Study::Physical && name == "limited" {
                    vec![
                        Field::Occupancy,
                        Field::Role,
                        Field::Endpoint,
                        Field::Locator,
                    ]
                } else {
                    visible_fields()
                },
                allow_limited: matches!(
                    study,
                    Study::Physical | Study::Change | Study::Guide | Study::Ledger
                ),
            },
        };
        doc.bounds()?;
        Ok(doc)
    }
    pub fn bounds(&self) -> Result<()> {
        ensure!(
            self.schema == FORMAT
                && self.access.access_version > 0
                && self.access.grant_from < self.access.grant_until
                && [
                    &self.access.case_id,
                    &self.access.audience,
                    &self.access.map
                ]
                .into_iter()
                .all(|x| valid_id(x)),
            "invalid synthetic review boundary"
        );
        ensure!(
            self.access.fields.iter().collect::<BTreeSet<_>>().len() == self.access.fields.len(),
            "duplicate permission"
        );
        if let Evidence::Guide(q) = &self.evidence {
            ensure!(
                matches!(q.as_ref(), guide::Input::Investigation(_)),
                "saved guidance must be evaluated from evidence"
            );
        }
        shape(&serde_json::to_value(self)?, 0)?;
        ensure!(
            serde_json::to_vec(self)?.len() <= INPUT_LIMIT,
            "review input exceeds one MiB"
        );
        Ok(())
    }
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        ensure!(
            (1..=INPUT_LIMIT).contains(&bytes.len()),
            "review size outside limits"
        );
        let d: Self = serde_json::from_slice(bytes)?;
        d.bounds()?;
        Ok(d)
    }
}
pub fn shape(v: &serde_json::Value, depth: usize) -> Result<()> {
    ensure!(depth <= 32, "synthetic nesting limit");
    match v {
        serde_json::Value::Object(m) => {
            ensure!(m.len() <= 256, "too many fields");
            for (name, v) in m {
                ensure!(
                    name.len() <= 128 && !name.chars().any(char::is_control),
                    "invalid key"
                );
                shape(v, depth + 1)?;
            }
        }
        serde_json::Value::Array(items) => {
            ensure!(items.len() <= 4096, "array size limit");
            for v in items {
                shape(v, depth + 1)?;
            }
        }
        serde_json::Value::String(s) => ensure!(
            s.len() <= 2048
                && !s
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')),
            "invalid synthetic text"
        ),
        _ => {}
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "study", content = "result", rename_all = "snake_case")]
pub enum Analysis {
    Asof(Box<asof::Report>),
    Ledger(Box<ledger::Report>),
    Change(Box<change::Report>),
    Cohorts(Box<cohorts::Report>),
    Query(Box<query::Report>),
    Inventory(Box<inventory::Report>),
    Physical(Box<physical::Report>),
    Resources(Box<resources::Report>),
    Transition(Box<transition::Report>),
    Strategy(Box<worlds::Report>),
    Waves(Box<waves::Report>),
    Continuity(Box<continuity::Report>),
    Guide(Box<guide::Report>),
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Output {
    pub schema: String,
    pub study: Study,
    pub decision: Verdict,
    pub synthetic_only: bool,
    pub external_actions: bool,
    pub approval_to_execute: bool,
    pub revision: String,
    pub findings: Vec<Finding>,
    pub analysis: Analysis,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Focus {
    pub map: String,
    pub revision: String,
    pub finding: String,
    pub element: Option<String>,
    pub direction: Direction,
    /// Physical view only. The original review format did not persist the grid tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<physical::Phase>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Forward,
    Reverse,
}
impl Output {
    /// The headline names the predicate actually decided, even for other
    /// valid analysis modes offered in the same workspace.
    pub fn claim_title(&self) -> &'static str {
        match &self.analysis {
            Analysis::Transition(t) => match t.requirement {
                transition::Requirement::Checkpoints => "Checkpoints only",
                transition::Requirement::Continuous => "Continuous protection",
            },
            Analysis::Strategy(s) => match s.mode {
                worlds::Mode::Strategy => "Decision strategy",
                worlds::Mode::Attempt => "Single attempt",
                worlds::Mode::Fixed => "Fixed action",
                worlds::Mode::Robustness => "Action robustness",
                worlds::Mode::Possibility => "Possible outcome",
            },
            _ => self.study.title(),
        }
    }
    pub fn row(&self, id: &str) -> Result<&Finding> {
        self.findings
            .iter()
            .find(|r| r.id == id)
            .context("selected finding unavailable")
    }
    pub fn focus(&self, doc: &Document, id: Option<&str>, direction: Direction) -> Result<Focus> {
        let r = match id {
            Some(k) => self.row(k)?,
            None => self.findings.first().context("no selection")?,
        };
        let map = match &self.analysis {
            Analysis::Guide(g) => match &g.focus {
                guide::Focus::Investigation(s) => s.map.clone(),
                _ => doc.access.map.clone(),
            },
            _ => doc.access.map.clone(),
        };
        let element = match &self.analysis {
            Analysis::Physical(p) => p
                .moves
                .iter()
                .flat_map(|m| [&m.after.new, &m.after.old])
                .find(|r| !r.missing.is_empty() || !r.unexpected.is_empty())
                .map(|r| r.socket.clone())
                .or_else(|| p.sockets.first().map(|v| v.port.socket.clone())),
            Analysis::Guide(g) => {
                if let guide::Focus::Investigation(s) = &g.focus {
                    Some(s.element.clone())
                } else {
                    None
                }
            }
            _ => None,
        };
        Ok(Focus {
            map,
            revision: self.revision.clone(),
            finding: r.id.clone(),
            element,
            direction,
            phase: self.default_phase(),
        })
    }
    /// A new physical view draws attention to a mismatch. An explicitly
    /// selected phase always takes precedence, including an empty one.
    pub fn default_phase(&self) -> Option<physical::Phase> {
        let Analysis::Physical(report) = &self.analysis else {
            return None;
        };
        Some(
            if report
                .moves
                .iter()
                .any(|m| !m.after.new.unexpected.is_empty() || !m.after.new.missing.is_empty())
            {
                physical::Phase::After
            } else {
                physical::Phase::Before
            },
        )
    }
    pub fn finding_phase(&self, focus: &Focus) -> Option<physical::Phase> {
        if !matches!(self.analysis, Analysis::Physical(_)) {
            return None;
        }
        match self.row(&focus.finding).ok()?.stage.as_str() {
            "before" => Some(physical::Phase::Before),
            "after" => Some(physical::Phase::After),
            "reversal" => Some(physical::Phase::Reversed),
            _ => None,
        }
    }
    pub fn check_focus(&self, doc: &Document, focus: &Focus) -> Result<()> {
        let mut expected = self.focus(doc, Some(&focus.finding), focus.direction)?;
        if let Analysis::Physical(p) = &self.analysis {
            let element = focus
                .element
                .as_deref()
                .context("select a physical socket")?;
            ensure!(
                p.sockets.iter().any(|s| s.port.socket == element),
                "socket outside this result"
            );
            expected.element = Some(element.to_owned());
            // None is only admitted on disk by the legacy reader.
            expected.phase = focus.phase;
        }
        ensure!(expected == *focus, "focus outside this result");
        Ok(())
    }
    pub fn guide(&self) -> Result<guide::Report> {
        if let Analysis::Guide(q) = &self.analysis {
            return Ok(*q.clone());
        }
        if let Analysis::Continuity(history) = &self.analysis {
            // Event validation guarantees each cut contains every service.
            // Earlier findings remain available in the evidence table, but
            // cannot ask the user to obtain an obsolete approval.
            let cut = history.rows.last().context("missing service history")?.at;
            let current: Vec<_> = history
                .rows
                .iter()
                .zip(&history.findings)
                .filter(|(row, _)| row.at == cut)
                .map(|(row, finding)| {
                    let mut f = finding.clone();
                    f.stage = format!(
                        "Service history · generation {} · tick {}",
                        row.generation, row.at
                    );
                    f
                })
                .collect();
            return guide::for_review(&current, &self.revision);
        }
        guide::for_review(&self.findings, &self.revision)
    }
    pub fn table(&self) -> Result<query::Input> {
        query::from_findings(&self.findings)
    }
    pub fn change(&self) -> Result<&change::Report> {
        if let Analysis::Change(v) = &self.analysis {
            Ok(v)
        } else {
            bail!("select a saved change review")
        }
    }
    pub fn can_report(&self) -> bool {
        !matches!(&self.analysis,Analysis::Query(q) if !q.exportable)
    }
    pub fn evaluate(doc: &Document, stop: &AtomicBool) -> Result<Self> {
        doc.bounds()?;
        ensure!(!stop.load(Ordering::Acquire), "cancelled");
        macro_rules! review {
            ($variant:ident,$call:expr) => {{
                let r = $call?;
                let findings = r.findings.clone();
                (r.decision, findings, Analysis::$variant(Box::new(r)))
            }};
        }
        let (decision, mut findings, analysis) = match &doc.evidence {
            Evidence::Asof(i) => review!(Asof, asof::evaluate(i)),
            Evidence::Ledger(i) => review!(Ledger, ledger::evaluate(i)),
            Evidence::Change(i) => review!(Change, change::evaluate(i)),
            Evidence::Cohorts(i) => review!(Cohorts, cohorts::evaluate(i)),
            Evidence::Inventory(i) => review!(Inventory, inventory::evaluate(i)),
            Evidence::Physical(i) => review!(Physical, physical::evaluate(i)),
            Evidence::Resources(i) => review!(Resources, resources::evaluate(i)),
            Evidence::Query(i) => review!(Query, query::evaluate(i)),
            Evidence::Transition(i) => review!(Transition, transition::evaluate(i)),
            Evidence::Waves(i) => review!(Waves, waves::evaluate(i)),
            Evidence::Continuity(i) => review!(Continuity, continuity::evaluate(i)),
            Evidence::Guide(i) => review!(Guide, guide::evaluate(i)),
            Evidence::Strategy(i) => {
                let r = worlds::evaluate(i)?;
                let v = r.decision.context("choose a technical decision mode")?;
                let rows = vec![Finding::new(
                    "policy",
                    "chooser",
                    match r.mode {
                        worlds::Mode::Strategy => "Decision strategy",
                        worlds::Mode::Fixed => "Fixed action only",
                        worlds::Mode::Attempt => "Single attempt only",
                        worlds::Mode::Robustness => "Action robustness",
                        worlds::Mode::Possibility => "Possible outcome",
                    },
                    v,
                    &r.reason,
                    vec![fingerprint(&r.policy)?],
                    r.reads.first().cloned().unwrap_or_default(),
                )];
                (v, rows, Analysis::Strategy(Box::new(r)))
            }
        };
        if let Analysis::Waves(w) = &analysis {
            for s in &w.steps {
                findings.push(Finding::new(
                    format!("wave-step-{}", s.id),
                    &s.target,
                    "Wave checkpoint",
                    s.decision,
                    format!(
                        "Reported {}. Installation {}. Measured {}. Accepted {}.",
                        s.reported.label(),
                        s.installed.label(),
                        s.measured.label(),
                        s.accepted.label()
                    ),
                    s.checkpoints.iter().map(|c| c.id.clone()).collect(),
                    if s.decision == Verdict::Clear {
                        ""
                    } else {
                        "Recheck the affected peer, workload and current attempt history."
                    },
                ));
            }
        }
        if findings.is_empty() {
            findings.push(Finding::new(
                "summary",
                doc.study().name(),
                "Scope",
                decision,
                "No additional findings were generated.",
                vec![],
                "Check scope and evidence coverage.",
            ));
        }
        let mut seen = BTreeSet::new();
        ensure!(
            findings.len() <= 4096
                && findings.iter().all(|x| !x.id.is_empty()
                    && x.id.len() <= 96
                    && x.id.bytes().all(|c| c.is_ascii_graphic())
                    && seen.insert(x.id.clone())),
            "ambiguous finding identity"
        );
        findings.sort_by(|a, b| {
            let rank = |x| match x {
                Verdict::Block => 0,
                Verdict::Hold => 1,
                Verdict::Clear => 2,
            };
            (rank(a.verdict), &a.id).cmp(&(rank(b.verdict), &b.id))
        });
        let revision = fingerprint(&(FORMAT, &doc.access, decision, &findings, &analysis))?;
        let result = Self {
            schema: FORMAT.into(),
            study: doc.study(),
            decision,
            synthetic_only: true,
            external_actions: false,
            approval_to_execute: false,
            revision,
            findings,
            analysis,
        };
        ensure!(
            serde_json::to_vec(&result)?.len() <= RESULT_LIMIT && !stop.load(Ordering::Acquire),
            "review cancelled or outside output budget"
        );
        Ok(result)
    }
}
