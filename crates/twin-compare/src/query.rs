//! Deterministic, read-only questions over one bounded synthetic snapshot.
//! Grants and source assertions are fixture inputs, not a security boundary.
//! A cursor is a replay consistency check, never an authorization credential.
use crate::{Finding, Verdict, fingerprint};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;

mod engine;
mod examples;
mod predicate;
#[cfg(test)]
mod tests;
mod validate;

pub use engine::{evaluate, preview};
pub use examples::{CASES, example, from_findings, interface_count_example};

const MAX_ROWS: usize = 4096;
const MAX_FIELDS: usize = 12;
const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub grant: Grant,
    pub snapshot: Snapshot,
    pub question: Question,
    /// Explicit synthetic clock. Delivery rechecks the grant on every page.
    pub now: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub root: String,
    pub scope: String,
    pub dataset: Dataset,
    pub effective: Interval,
    pub cutoff: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Dataset {
    InventoryV1,
    FindingsV1,
}

/// Half-open interval in synthetic ticks.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialOrd, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interval {
    pub start: u64,
    pub end: u64,
}

impl Interval {
    fn overlaps(self, other: Self) -> bool {
        self.start < other.end && other.start < self.end
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub pin: Pin,
    pub audience: String,
    pub access_version: u64,
    pub expires_at: u64,
    pub released: bool,
    pub disclose_hidden_count: bool,
    pub allow_export: bool,
}

/// Rows and entities are already access-filtered. Hidden identifiers never
/// enter the query. Completeness claims use a separate expected population.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub pin: Pin,
    pub coverage: Coverage,
    pub entities: Vec<Entity>,
    pub rows: Vec<Record>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    /// Expected record IDs within this released view only.
    pub expected_ids: Vec<String>,
    pub first_revision: String,
    pub last_revision: String,
    pub controller_scope_complete: bool,
    pub hidden_subjects: usize,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Incarnation {
    pub realm: String,
    pub object: String,
    pub generation: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    pub key: Incarnation,
    pub sites: Vec<String>,
    pub upstream: Link,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Link {
    End,
    Unknown,
    Conflict,
    Peer(Incarnation),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub id: String,
    pub subject: Incarnation,
    pub effective: Interval,
    pub known_at: u64,
    pub data: Data,
}

/// Zero, one or multiple distinct observations mean missing, agreed or
/// conflicting evidence respectively. Collections normalize as sets.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Data {
    Inventory {
        speed_mbps: Vec<u64>,
        prefixes: Vec<Prefix>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        roles: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        bays: Vec<u64>,
        /// Readings within this one observation. Missing or [] means no reading.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        operational_states: Vec<OperationalState>,
        /// Observed interface totals for this record. No reading differs from zero.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        interface_count: Vec<u64>,
    },
    Finding {
        stage: String,
        verdict: Verdict,
    },
}

/// A literal status reported by the synthetic source. Unknown is an explicit
/// indeterminate report. Unsupported records the source's inability to read
/// this field. Neither is a concrete target for an operational comparison.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum OperationalState {
    Up,
    Down,
    Testing,
    Dormant,
    NotPresent,
    LowerLayerDown,
    Unknown,
    Unsupported,
}

impl OperationalState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Up => "Up",
            Self::Down => "Down",
            Self::Testing => "Testing",
            Self::Dormant => "Dormant",
            Self::NotPresent => "Not present",
            Self::LowerLayerDown => "Lower layer down",
            Self::Unknown => "Unknown (reported)",
            Self::Unsupported => "Unsupported",
        }
    }

    fn concrete(self) -> bool {
        !matches!(self, Self::Unknown | Self::Unsupported)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prefix {
    pub network: Ipv4Addr,
    pub length: u8,
}

impl Prefix {
    fn mask(self) -> u32 {
        u32::MAX
            .checked_shl(32 - u32::from(self.length))
            .unwrap_or(0)
    }

    fn contains(self, other: Self) -> bool {
        self.length <= other.length
            && u32::from(other.network) & self.mask() == u32::from(self.network)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Question {
    pub pin: Pin,
    pub audience: String,
    pub access_version: u64,
    pub expires_at: u64,
    pub columns: Vec<Field>,
    pub join: Option<Join>,
    pub filter: Filter,
    pub group_by: Vec<Field>,
    pub unit: Unit,
    pub order: Order,
    pub explanation: Explanation,
    pub page_size: usize,
    pub row_limit: usize,
    /// Maximum serialized bytes of projected rows across all pages.
    pub output_budget: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Join {
    ScopedUpstreamV1,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Unit {
    Record,
    /// A subject matches when any of its observations matches. All its
    /// observations must share the same reported grouping key. The proof
    /// keeps each truth.
    Incarnation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Explanation {
    Summary,
    Witness,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub field: Field,
    pub descending: bool,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Field {
    #[serde(rename = "row.id.v1")]
    Id,
    #[serde(rename = "subject.incarnation.v1")]
    Subject,
    #[serde(rename = "subject.realm.v1")]
    Realm,
    #[serde(rename = "row.effective.v1")]
    Effective,
    #[serde(rename = "row.known_at.v1")]
    KnownAt,
    #[serde(rename = "inventory.site.v1")]
    Site,
    #[serde(rename = "inventory.upstream.site.v1")]
    PeerSite,
    #[serde(rename = "inventory.speed_mbps.v1")]
    Speed,
    #[serde(rename = "inventory.prefix.v1")]
    Prefix,
    #[serde(rename = "inventory.role.v1")]
    Role,
    #[serde(rename = "inventory.bay.v1")]
    Bay,
    #[serde(rename = "inventory.operational_state.v1")]
    OperationalState,
    #[serde(rename = "finding.stage.v1")]
    Stage,
    #[serde(rename = "finding.verdict.v1")]
    Verdict,
    #[serde(rename = "inventory.interface_count.v1")]
    InterfaceCount,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Value {
    Text(String),
    Number(u64),
    Subject(Incarnation),
    Interval(Interval),
    Prefix(Prefix),
    Verdict(Verdict),
    OperationalState(OperationalState),
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Filter {
    All,
    Eq { field: Field, value: Value },
    Less { field: Field, value: Value },
    AtLeast { field: Field, value: Value },
    In { field: Field, values: Vec<Value> },
    Within { field: Field, network: Prefix },
    Overlaps { field: Field, interval: Interval },
    Related { target: Incarnation },
    PathContains { target: Incarnation },
    And(Vec<Filter>),
    Or(Vec<Filter>),
    Not(Box<Filter>),
}

impl Filter {
    /// Inclusive, numeric interface-count comparison for inventory records.
    pub fn interface_count_at_least(lower: u64) -> Self {
        Self::AtLeast {
            field: Field::InterfaceCount,
            value: Value::Number(lower),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Truth {
    True,
    False,
    Unknown,
    Conflict,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Cell {
    Known(Value),
    Unknown,
    Conflict(Vec<Value>),
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Totals {
    pub confirmed: usize,
    pub excluded: usize,
    pub unknown: usize,
    pub conflict: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub key: Vec<Cell>,
    pub totals: Totals,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Gap {
    MovingPageBoundary,
    MissingControllerScope,
    MissingRecords,
    UnexpectedRecords,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Population {
    Admitted,
    Empty,
    Partial,
    Invisible,
    Restricted,
}

/// Explain unresolved evidence without copying competing observations
/// into an unprojected field's witness.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum UnresolvedReason {
    Unknown,
    Conflict,
    ReportedUnknown,
    Unsupported,
}

/// An unresolved term that survives logical masking. `leaf` is the zero-based
/// index in a left-to-right traversal of the normalized filter, counting every
/// leaf (including All). Link and path tests have no scalar field.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PredicateCause {
    pub leaf: usize,
    pub field: Option<Field>,
    pub reason: UnresolvedReason,
}

/// Per-record, normalized evidence. Only present in a witness when the
/// operational-state column is projected. Never merged across observations.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateEvidence {
    pub effective: Interval,
    pub known_at: u64,
    pub readings: Vec<OperationalState>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Classification {
    pub id: String,
    pub subject: Incarnation,
    pub truth: Truth,
    pub unit_truth: Truth,
    /// Sorted union of unresolved predicate and presentation fields.
    pub unresolved_fields: Vec<Field>,
    pub unresolved_reasons: BTreeMap<Field, UnresolvedReason>,
    /// Only contributions to this record's unknown or conflicting predicate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub predicate_causes: Vec<PredicateCause>,
    /// Incomplete group keys and, for matches, projected fields and sort key.
    /// A field may be both a predicate cause and a presentation issue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub presentation_fields: Vec<Field>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operational_evidence: Option<StateEvidence>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Proof {
    pub normalized: Question,
    pub question_id: String,
    pub result_revision: String,
    pub population: Population,
    pub gaps: Vec<Gap>,
    pub missing_ids: Vec<String>,
    pub unexpected_ids: Vec<String>,
    pub hidden_subjects: Option<usize>,
    pub classifications: Vec<Classification>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    /// Matched observation IDs, in stable order, before display limits.
    pub result_ids: Vec<String>,
    pub totals: Totals,
    pub groups: Vec<Group>,
    pub proof: Proof,
    pub exportable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResultRow {
    pub id: String,
    pub subject: Incarnation,
    pub cells: Vec<Cell>,
    pub witness: Option<Classification>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cursor {
    boundary: String,
    offset: usize,
    issued_at: u64,
    expires_at: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub result_revision: String,
    /// Whole-query completeness, even when no matching rows can be shown.
    pub decision: Verdict,
    pub population: Population,
    /// Gap kinds in the released view. No census IDs or hidden counts.
    pub gaps: Vec<Gap>,
    pub rows: Vec<ResultRow>,
    pub next: Option<Cursor>,
    pub totals: Totals,
    pub exportable: bool,
    pub truncated: bool,
}
