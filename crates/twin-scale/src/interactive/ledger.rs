//! Frozen fictional query ledger and terminal observations for §§32, 32X–Z.
//! All times are integer microseconds from the first scheduled arrival.
use serde::{Deserialize, Serialize};

pub const REQUESTS: usize = 96_000;
pub const SECOND: u64 = 1_000_000;
pub const DRAIN_US: u64 = 4_812 * SECOND;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Phase {
    FirstHour,
    Recovery,
    Continuation,
}

impl Phase {
    pub(super) const ALL: [Self; 3] = [Self::FirstHour, Self::Recovery, Self::Continuation];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::FirstHour => "0–60 min",
            Self::Recovery => "60–75 min",
            Self::Continuation => "75–80 min",
        }
    }

    fn start(self) -> usize {
        [0, 3_600, 4_500][self as usize]
    }

    pub(super) fn count(self, class: Class) -> usize {
        [3_600, 900, 300][self as usize] * class.rate()
    }

    pub(super) fn index(self, class: Class) -> usize {
        self as usize * 3 + class as usize
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Class {
    Inventory,
    ExactFlow,
    History,
}

impl Class {
    pub(super) const ALL: [Self; 3] = [Self::Inventory, Self::ExactFlow, Self::History];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Inventory => "Inventory",
            Self::ExactFlow => "Exact flow",
            Self::History => "History",
        }
    }

    fn rate(self) -> usize {
        [12, 5, 3][self as usize]
    }

    pub fn limits_us(self) -> (u64, u64, u64) {
        let (p95, p99, deadline) = match self {
            Self::Inventory => (1, 3, 5),
            Self::ExactFlow => (3, 8, 12),
            Self::History => (2, 6, 10),
        };
        (p95 * SECOND, p99 * SECOND, deadline * SECOND)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Root {
    Previous,
    Successor,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Service {
    Orders,
    Billing,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Witness {
    Inserted,
    DeletedClosed,
    Unchanged,
    DeepFlow,
    AnchoredHistory,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Probe {
    pub service: Service,
    pub heavy_subject: u16,
    pub witness: Witness,
}

// Every third second is available for ordinary traffic only, except the last.
// Five controls per subject. All are part of the fixed 6,000 successor requests.
fn probe(second: usize, slot: usize) -> Option<Probe> {
    let relative = second.checked_sub(4_500)?;
    if relative % 3 == 2 && relative != 299 {
        return None;
    }
    let witness = match slot {
        0 => Witness::Inserted,
        2 => Witness::DeletedClosed,
        4 => Witness::Unchanged,
        19 => Witness::DeepFlow,
        3 => Witness::AnchoredHistory,
        _ => return None,
    };
    let index = relative - relative / 3;
    let (service, heavy_subject) = if index == 200 {
        (Service::Billing, 1)
    } else {
        (Service::Orders, (index + 1) as u16)
    };
    Some(Probe {
        service,
        heavy_subject,
        witness,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    pub id: u32,
    pub client: u8,
    pub arrival_us: u64,
    pub phase: Phase,
    pub class: Class,
    /// One-based position within this phase and class.
    pub ordinal: usize,
    pub root: Root,
    pub probe: Option<Probe>,
}

impl Request {
    /// Tiny fictional answer key, fixed before model faults are applied.
    /// These fields represent the query contract, not actual network evidence.
    pub fn reference(self) -> Answer {
        let result = match self.class {
            Class::Inventory => Payload::Inventory {
                first_row: u64::from(self.id) * 100,
                rows: 100,
            },
            Class::ExactFlow => Payload::ExactFlow {
                flow: self.id,
                transitions: if self.probe.is_some() {
                    20
                } else {
                    (1 + self.ordinal.saturating_sub(1) % 20) as u8
                },
                allowed: self.ordinal.is_multiple_of(2),
            },
            Class::History => Payload::History {
                lookup: self.id,
                anchor: self.root,
                revision: (1 + self.ordinal.saturating_sub(1) % 30) as u8,
            },
        };
        Answer {
            root: self.root,
            cursor_id: self.id,
            proof_root: self.root,
            proof_id: self.id,
            probe: self.probe,
            result,
        }
    }
}

/// An open-loop schedule. Reordering or dropping records cannot move a request.
pub fn schedule() -> impl DoubleEndedIterator<Item = Request> + ExactSizeIterator {
    use Class::{ExactFlow as F, History as H, Inventory as I};
    // Class and zero-based position within the second, one arrival per 50 ms.
    const MIX: [(Class, usize); 20] = [
        (I, 0),
        (F, 0),
        (I, 1),
        (H, 0),
        (I, 2),
        (F, 1),
        (I, 3),
        (I, 4),
        (H, 1),
        (I, 5),
        (F, 2),
        (I, 6),
        (I, 7),
        (F, 3),
        (I, 8),
        (H, 2),
        (I, 9),
        (I, 10),
        (I, 11),
        (F, 4),
    ];
    (0..REQUESTS).map(|index| {
        let (second, slot) = (index / 20, index % 20);
        let phase = match second {
            0..3_600 => Phase::FirstHour,
            3_600..4_500 => Phase::Recovery,
            _ => Phase::Continuation,
        };
        let (class, offset) = MIX[slot];
        Request {
            id: (index + 1) as u32,
            client: (1 + (slot + second) % 20) as u8,
            arrival_us: index as u64 * 50_000,
            phase,
            class,
            ordinal: (second - phase.start()) * class.rate() + offset + 1,
            root: if phase == Phase::Continuation {
                Root::Successor
            } else {
                Root::Previous
            },
            probe: probe(second, slot),
        }
    })
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Payload {
    Inventory {
        first_row: u64,
        rows: u16,
    },
    ExactFlow {
        flow: u32,
        transitions: u8,
        allowed: bool,
    },
    History {
        lookup: u32,
        anchor: Root,
        revision: u8,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub root: Root,
    pub cursor_id: u32,
    pub proof_root: Root,
    pub proof_id: u32,
    pub probe: Option<Probe>,
    pub result: Payload,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Outcome {
    Display { at_us: u64, answer: Answer },
    Refused {},
    Rejected {},
    Canceled {},
    Timeout {},
    Incomplete {},
}

/// A single terminal record for a scheduled request. A timeout is an explicit
/// observation. An absent record is a separate, non-budgetable ledger failure.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub id: u32,
    pub client: u8,
    pub requested_root: Root,
    pub outcome: Outcome,
}
