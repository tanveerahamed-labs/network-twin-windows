//! Versioned, in-memory Orders contracts. No file, transport or storage access.
#![forbid(unsafe_code)]

pub mod columns;
pub mod exercise;
pub mod framing;
pub mod query;
pub mod reason;
pub mod wire;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fmt};

pub const VERSION: &str = "orders1/reader1/map1/eval1/budget1";
pub const DATE: &str = "2026-12-20";
pub const CONFIG: u32 = 36_000;
pub const EVENT: u32 = 32_400;
pub const KNOWN: u32 = 36_600;
pub const CUTOFF: u32 = 36_900;
pub const MAX_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_ROWS: usize = 100_000;
pub const MAX_LINE: usize = 4096;
pub const MAX_CELL: usize = 512;
pub const REPLY_LIMIT: usize = 128 * 1024 * 1024;
pub const TEXT_PROTOCOL: &str = "ntwin-unbound-text/1";
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextReceipt {
    pub sha256: String,
    pub bytes: usize,
    pub lines: Vec<Span>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextReply {
    pub protocol: String,
    pub result: Result<TextReceipt, String>,
}
pub const PROTOCOL: &str = "ntwin-s1-reader/2";
pub type Sources = BTreeMap<Role, Vec<u8>>;
pub type Inputs = BTreeMap<Role, Sheet>;

pub fn digest(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}
pub fn utc(sec: u32) -> u64 {
    (1797724800 + sec as u64) * 1_000_000_000
}
pub fn clock(sec: u32) -> String {
    format!("{:02}:{:02}:{:02}", sec / 3600, sec / 60 % 60, sec % 60)
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    D1,
    F1,
    I1,
    L1,
    O1,
    W1,
}
impl Role {
    pub const ALL: [Self; 6] = [Self::D1, Self::F1, Self::I1, Self::L1, Self::O1, Self::W1];
    pub const LIMITED: [Self; 2] = [Self::I1, Self::L1];
    pub fn id(self) -> &'static str {
        match self {
            Self::D1 => "d1",
            Self::F1 => "f1",
            Self::I1 => "i1",
            Self::L1 => "l1",
            Self::O1 => "o1",
            Self::W1 => "w1",
        }
    }
    pub fn human(self) -> &'static str {
        match self {
            Self::D1 => "Service owner",
            Self::F1 => "Firewall context",
            Self::I1 => "Virtual listener",
            Self::L1 => "Pool members",
            Self::O1 => "Conversations",
            Self::W1 => "Workloads",
        }
    }
    pub fn filename(self) -> String {
        format!("{}.csv", self.id())
    }
    pub fn header(self) -> &'static str {
        match self {
            Self::D1 => "service,owner,adc,partition,listener,start,end",
            Self::F1 => "appliance,context,kind,at",
            Self::I1 => "adc,partition,listener,dns,protocol,port,vip,realm,start,end",
            Self::L1 => "adc,partition,listener,pool,member,instance,at",
            Self::O1 => {
                "observer,event,adc,partition,listener,direction,realm,src,sport,dst,dport,protocol,at"
            }
            Self::W1 => "adc,partition,pool,member,instance,workload,start,end",
        }
    }
    pub fn cut(self) -> &'static str {
        match self {
            Self::D1 => "CD",
            Self::F1 => "CF",
            Self::I1 => "CI",
            Self::L1 => "C1",
            Self::O1 => "CO",
            Self::W1 => "CW",
        }
    }
    pub fn kind(self) -> &'static str {
        match self {
            Self::D1 => "owner",
            Self::F1 => "firewall",
            Self::I1 => "inventory",
            Self::L1 => "members",
            Self::O1 => "frontend",
            Self::W1 => "mapping",
        }
    }
    pub fn scope(self) -> &'static [&'static str] {
        match self {
            Self::D1 => &["Orders", "ADC1", "P", "L"],
            Self::F1 => &["FW1", "W"],
            Self::I1 => &["ADC1", "P", "L"],
            Self::L1 => &["ADC1", "P", "L", "Shop"],
            Self::O1 => &["Obs1", "W"],
            Self::W1 => &["ADC1", "P", "Shop"],
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.filename() == name)
    }
}
impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    Full,
    Limited,
}
impl Audience {
    pub fn roles(self) -> &'static [Role] {
        match self {
            Self::Full => &Role::ALL,
            Self::Limited => &Role::LIMITED,
        }
    }
    pub fn name(self) -> &'static str {
        if self == Self::Limited {
            "limited"
        } else {
            "full"
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Member {
    pub native: String,
    pub instance: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub enum Fact {
    Owner {
        owner: String,
    },
    Firewall,
    Listener {
        dns: String,
        protocol: String,
        port: u16,
        vip: [u8; 4],
        realm: String,
    },
    Member(Member),
    Binding {
        member: Member,
        workload: String,
    },
    Frontend {
        event: String,
        bound: bool,
        realm: String,
        src: [u8; 4],
        sport: u16,
        dst: [u8; 4],
        dport: u16,
        protocol: String,
    },
}
impl Fact {
    pub fn role(&self) -> Role {
        match self {
            Self::Owner { .. } => Role::D1,
            Self::Firewall => Role::F1,
            Self::Listener { .. } => Role::I1,
            Self::Member(_) => Role::L1,
            Self::Binding { .. } => Role::W1,
            Self::Frontend { .. } => Role::O1,
        }
    }
    pub fn subject(&self) -> (&str, &str, &str, &'static [&'static str]) {
        match self {
            Self::Owner { .. } => ("service", "Orders", "O1", &[]),
            Self::Firewall => ("context", "W", "W1", &["FW1"]),
            Self::Listener { .. } => ("listener", "L", "L1", &["ADC1", "P"]),
            Self::Member(m) | Self::Binding { member: m, .. } => {
                ("member", &m.native, &m.instance, &["ADC1", "P", "Shop"])
            }
            Self::Frontend { event, .. } => ("event", event, event, &["Obs1"]),
        }
    }
}
#[derive(Clone, Copy, Debug, Hash, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub enum Valid {
    Point(u32),
    Span(u32, u32),
}
impl Valid {
    pub fn at(self, t: u32) -> bool {
        match self {
            Self::Point(a) => a == t,
            Self::Span(a, b) => a <= t && t < b,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub ordinal: u32,
    pub time: Valid,
    pub fact: Fact,
}
impl Row {
    pub fn id(&self) -> String {
        format!("{}-{}", self.fact.role(), self.ordinal)
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
pub struct Diagnostic {
    pub ordinal: u32,
    pub key: u8,
    pub reason: String,
}
impl Diagnostic {
    pub fn new(ordinal: u32, key: u8, reason: &str) -> Self {
        Self {
            ordinal,
            key,
            reason: reason.into(),
        }
    }
}
#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub received: u32,
    pub rejected: u32,
    pub late: u32,
    pub withheld: u32,
    pub duplicates: u32,
    pub admitted: u32,
    pub distinct: u32,
}
impl Counts {
    pub fn list(&self) -> [u32; 7] {
        [
            self.received,
            self.rejected,
            self.late,
            self.withheld,
            self.duplicates,
            self.admitted,
            self.distinct,
        ]
    }
    pub fn balanced(&self) -> bool {
        self.received as u64 == self.list()[1..6].iter().map(|&x| x as u64).sum::<u64>()
            && self.distinct <= self.admitted
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Locator {
    pub line: Span,
    pub cells: Vec<Span>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub role: Role,
    pub sha256: String,
    pub bytes: usize,
    pub unbound: Option<String>,
    pub lines: Vec<Locator>,
    pub rows: Vec<Row>,
    pub diagnostics: Vec<Diagnostic>,
    pub counts: Counts,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkerReply {
    pub protocol: String,
    pub result: Result<Inputs, String>,
}

/// Frame order is a protocol invariant. The child has no file paths or available host imports.
pub fn frame(files: &Sources) -> anyhow::Result<Vec<u8>> {
    let n = files
        .values()
        .try_fold(0usize, |n, f| n.checked_add(f.len()))
        .filter(|&n| n <= MAX_BYTES)
        .ok_or_else(|| anyhow::anyhow!("combined input over 32 MiB"))?;
    let mut bytes = Vec::with_capacity(n + PROTOCOL.len() + 24);
    bytes.extend_from_slice(PROTOCOL.as_bytes());
    for r in Role::ALL {
        match files.get(&r) {
            Some(x) => {
                anyhow::ensure!(x.len() <= MAX_BYTES, "input too large");
                bytes.extend((x.len() as u32).to_be_bytes());
                bytes.extend(x);
            }
            None => bytes.extend(u32::MAX.to_be_bytes()),
        }
    }
    anyhow::ensure!(
        bytes.len() <= MAX_BYTES + PROTOCOL.len() + 24,
        "combined input over 32 MiB"
    );
    Ok(bytes)
}
