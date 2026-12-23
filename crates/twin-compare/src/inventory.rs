#![forbid(unsafe_code)]
//! A point-in-time, private inventory review. All corrections are projections.
//! Timestamps are synthetic ticks. Validity windows are half-open. A later
//! knowledge cut can add evidence about the same effective instant.
use crate::{Finding, Verdict, fingerprint, valid_id};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod examples;
mod lifecycle;
mod reconcile;
#[cfg(test)]
mod tests;
pub use examples::{CASES, example};
pub use lifecycle::{Advisory, Article, Catalog, LifecycleProof, Notice, NoticeState, Support};
pub use reconcile::{FieldProof, OperationProof, Outcome, RowState, review_digest};

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Window {
    pub from: u64,
    pub until: u64,
}
impl Window {
    fn contains(self, tick: u64) -> bool {
        self.from <= tick && tick < self.until
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetKind {
    Chassis,
    Part,
    LogicalContext,
    VirtualAppliance,
    ControllerManaged,
    CloudResource,
    ObservedPeer,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub tenant: String,
    pub environment: String,
    pub kind: AssetKind,
    pub incarnation: String,
}

#[derive(Debug, Clone, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Field {
    Owner,
    Serial,
    Interface,
    Product,
    Custom(String),
}
impl Field {
    fn key(&self) -> String {
        match self {
            Self::Owner => "owner".into(),
            Self::Serial => "serial".into(),
            Self::Interface => "interface".into(),
            Self::Product => "product".into(),
            Self::Custom(id) => format!("custom-{id}"),
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    Intended,
    Detected,
    Installed,
    Operational,
    Inferred,
    ManuallyVerified,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Product {
    pub manufacturer: String,
    pub product: String,
    pub model: String,
    pub part: String,
    /// Opaque, exact manufacturer release including train and suffix.
    pub version: String,
}
impl Product {
    fn valid(&self) -> bool {
        [
            &self.manufacturer,
            &self.product,
            &self.model,
            &self.part,
            &self.version,
        ]
        .into_iter()
        .all(|s| {
            !s.trim().is_empty()
                && s.trim() == s
                && s.len() <= 96
                && !s.chars().any(char::is_control)
        })
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    Unitless,
    Watts,
    Millimetres,
    Count,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Private,
    Limited,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Validation {
    Integer { min: i64, max: i64 },
    Choice { allowed: Vec<String> },
    Boolean,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub revision: u32,
    pub domain: AssetKind,
    pub unit: Unit,
    pub visibility: Visibility,
    pub validation: Validation,
}
impl Definition {
    fn valid(&self, kind: AssetKind) -> bool {
        self.revision > 0
            && self.domain == kind
            && match &self.validation {
                Validation::Integer { min, max } => min <= max,
                Validation::Choice { allowed } => {
                    self.unit == Unit::Unitless
                        && (1..=64).contains(&allowed.len())
                        && allowed.iter().all(|v| valid_id(v))
                        && allowed.iter().collect::<BTreeSet<_>>().len() == allowed.len()
                }
                Validation::Boolean => self.unit == Unit::Unitless,
            }
    }

    fn accepts(&self, unit: Unit, revision: u32, data: &Datum) -> bool {
        self.revision == revision
            && self.unit == unit
            && match (&self.validation, data) {
                (Validation::Integer { min, max }, Datum::Integer(n)) => (min..=max).contains(&n),
                (Validation::Choice { allowed }, Datum::Choice(v)) => allowed.contains(v),
                (Validation::Boolean, Datum::Boolean(_)) => true,
                _ => false,
            }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Datum {
    Integer(i64),
    Choice(String),
    Boolean(bool),
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Value {
    Owner(String),
    Serial(String),
    Interface(String),
    Product(Product),
    Custom {
        revision: u32,
        unit: Unit,
        data: Datum,
    },
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub issuer: String,
    pub layer: Layer,
    /// Independently supplied journal head at this knowledge cut.
    pub head: u32,
    pub valid: Window,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub scope: Scope,
    pub reviewer: String,
    pub revision: u32,
    pub valid: Window,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub field: Field,
    pub definition: Option<Definition>,
    pub sources: Vec<Source>,
    pub reviewer: Grant,
    pub dependents: Vec<String>,
}

impl Policy {
    fn valid_schema(&self, kind: AssetKind) -> bool {
        match (&self.field, &self.definition) {
            (Field::Custom(_), Some(def)) => def.valid(kind),
            (Field::Custom(_), None) | (_, Some(_)) => false,
            _ => true,
        }
    }

    fn accepts(&self, value: &Value) -> bool {
        match (&self.field, value) {
            (Field::Owner, Value::Owner(s))
            | (Field::Serial, Value::Serial(s))
            | (Field::Interface, Value::Interface(s)) => valid_id(s),
            (Field::Product, Value::Product(product)) => product.valid(),
            (
                Field::Custom(_),
                Value::Custom {
                    revision,
                    unit,
                    data,
                },
            ) => self
                .definition
                .as_ref()
                .is_some_and(|d| d.accepts(*unit, *revision, data)),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub id: String,
    pub scope: Scope,
    pub field: Field,
    pub layer: Layer,
    pub issuer: String,
    pub revision: u32,
    pub previous: Option<String>,
    pub issued: u64,
    pub received: u64,
    pub effective: Window,
    pub value: Value,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expected {
    pub id: String,
    pub revision: u32,
    pub value: Value,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub id: String,
    pub scope: Scope,
    pub field: Field,
    pub expected: Expected,
    pub proposed: Value,
    pub verified_by: String,
    pub submitted_by: String,
    pub submitted: u64,
    pub expires: u64,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Approve,
    Reject,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub id: String,
    pub proposal: String,
    pub reviewer: String,
    pub grant_revision: u32,
    pub digest: String,
    pub action: Action,
    pub decided: u64,
    pub received: u64,
    pub expires: u64,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub asset: Scope,
    /// Effective instant being assessed.
    pub at: u64,
    /// Latest evidence receipt available to this review.
    pub known_by: u64,
    pub policies: Vec<Policy>,
    pub rows: Vec<Row>,
    pub proposals: Vec<Proposal>,
    pub reviews: Vec<Review>,
    pub catalog: Catalog,
    pub notices: Vec<Notice>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    pub asset: Scope,
    pub at: u64,
    pub known_by: u64,
    pub fields: Vec<FieldProof>,
    pub operations: Vec<OperationProof>,
    pub lifecycle: LifecycleProof,
}

/// Check append-only identity and issuer chronology. Never iterate to an
/// untrusted revision number. A missing, forked or reordered head stays open.
fn contiguous<'a>(
    head: u32,
    records: impl Iterator<Item = (&'a str, u32, Option<&'a str>, u64)>,
) -> bool {
    let mut count = 0;
    let mut previous = None;
    let mut prior_tick = 0;
    for (id, revision, parent, issued) in records {
        count += 1;
        if revision != count || parent != previous || issued < prior_tick {
            return false;
        }
        previous = Some(id);
        prior_tick = issued;
    }
    count != 0 && count == head
}

/// Bound total free-form bytes too, before cloning or fingerprinting individual
/// fields. The supplied data is synthetic and already decoded by the caller.
struct EncodedLimit(usize);

impl std::io::Write for EncodedLimit {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self
            .0
            .checked_sub(bytes.len())
            .ok_or_else(|| std::io::Error::other("encoded inventory input exceeds 1 MiB"))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn check_input(input: &Input) -> Result<()> {
    ensure!(
        input.at <= input.known_by,
        "effective time exceeds the evidence cut"
    );
    ensure!(
        input.policies.len() <= 64
            && input.rows.len() <= 512
            && input.proposals.len() <= 64
            && input.reviews.len() <= 128
            && input.notices.len() <= 256
            && input.catalog.articles.len() <= 64,
        "inventory review limit exceeded"
    );
    ensure!(
        valid_id(&input.asset.tenant)
            && valid_id(&input.asset.environment)
            && valid_id(&input.asset.incarnation),
        "invalid asset scope"
    );
    serde_json::to_writer(EncodedLimit(1024 * 1024), input)?;
    let mut records = BTreeSet::new();
    for id in input
        .rows
        .iter()
        .map(|r| &r.id)
        .chain(input.proposals.iter().map(|p| &p.id))
        .chain(input.reviews.iter().map(|r| &r.id))
        .chain(input.notices.iter().map(|n| &n.id))
    {
        ensure!(
            valid_id(id) && records.insert(id),
            "invalid or duplicate inventory record id"
        );
    }
    let mut declared = BTreeSet::new();
    for policy in &input.policies {
        ensure!(declared.insert(&policy.field), "duplicate field policy");
        ensure!(
            policy.sources.len() <= 16
                && policy.dependents.len() <= 64
                && policy.dependents.iter().all(|v| valid_id(v)),
            "invalid field policy bounds"
        );
        let mut sources = BTreeSet::new();
        for source in &policy.sources {
            ensure!(
                valid_id(&source.issuer) && sources.insert((&source.issuer, source.layer)),
                "invalid or repeated source"
            );
        }
    }
    for field in declared
        .into_iter()
        .chain(input.rows.iter().map(|r| &r.field))
        .chain(input.proposals.iter().map(|p| &p.field))
    {
        if let Field::Custom(name) = field {
            ensure!(valid_id(name), "invalid custom field key");
        }
    }
    for review in &input.reviews {
        ensure!(
            input.proposals.iter().any(|p| p.id == review.proposal),
            "orphan field review"
        );
    }
    Ok(())
}

pub fn evaluate(input: &Input) -> Result<Report> {
    check_input(input)?;
    let mut findings = Vec::new();
    let (fields, operations) = reconcile::run(input, &mut findings)?;
    let lifecycle = lifecycle::assess(input, &fields, &mut findings);
    findings.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(Report {
        decision: Verdict::all(findings.iter().map(|f| f.verdict)),
        findings,
        asset: input.asset.clone(),
        at: input.at,
        known_by: input.known_by,
        fields,
        operations,
        lifecycle,
    })
}
