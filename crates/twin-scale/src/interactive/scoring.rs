//! Grade terminal observations against the schedule, never against supplied counts.
use super::ledger::{Class, Outcome, Phase, REQUESTS, Record, Request, schedule};
use anyhow::{Result, ensure};

/// Declaration order gives the required order statistic, including ties.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Latency {
    Micros(u64),
    Infinity,
}

impl std::fmt::Display for Latency {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Micros(us) => write!(f, "{us} µs"),
            Self::Infinity => f.write_str("infinity"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Issue {
    Refused,
    Rejected,
    Canceled,
    Timeout,
    Incomplete,
    Late,
    MissingId,
    DuplicateId,
    WrongClient,
    WrongRoot,
    MisboundCursor,
    StaleProof,
    Incorrect,
    BeforeArrival,
}

impl Issue {
    fn hard(self) -> bool {
        !matches!(
            self,
            Self::Refused
                | Self::Rejected
                | Self::Canceled
                | Self::Timeout
                | Self::Incomplete
                | Self::Late
        )
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Refused => "refused",
            Self::Rejected => "rejected",
            Self::Canceled => "canceled",
            Self::Timeout => "timed out",
            Self::Incomplete => "incomplete",
            Self::Late => "late",
            Self::MissingId => "missing terminal record",
            Self::DuplicateId => "duplicate terminal record",
            Self::WrongClient => "wrong client",
            Self::WrongRoot => "wrong root",
            Self::MisboundCursor => "misbound cursor",
            Self::StaleProof => "wrong proof",
            Self::Incorrect => "incorrect result or witness",
            Self::BeforeArrival => "display before scheduled arrival",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cell {
    pub phase: Phase,
    pub class: Class,
    pub scheduled: usize,
    pub p95: Latency,
    pub p99: Latency,
    pub misses: usize,
    pub probes: usize,
    pub failed_probes: usize,
    pub hard_errors: usize,
    pub first_miss: Option<(u32, Issue)>,
    pub first_hard: Option<(u32, Issue)>,
    pub first_failed_probe: Option<(u32, Issue)>,
}

impl Cell {
    /// floor(n × 0.001), including the final history budget of zero.
    pub fn budget(&self) -> usize {
        self.scheduled / 1_000
    }

    pub fn passes(&self) -> bool {
        let (p95, p99, _) = self.class.limits_us();
        self.scheduled == self.phase.count(self.class)
            && self.p95 < Latency::Micros(p95)
            && self.p99 < Latency::Micros(p99)
            && self.misses <= self.budget()
            && self.hard_errors == 0
            && self.failed_probes == 0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Score {
    pub records: usize,
    pub missing_ids: usize,
    /// Surplus occurrences of a scheduled ID.
    pub duplicates: usize,
    pub unknown_ids: usize,
    /// Phase-major, then inventory, exact flow and history.
    pub cells: [Cell; 9],
}

impl Score {
    pub fn passes(&self) -> bool {
        self.records == REQUESTS
            && self.missing_ids == 0
            && self.duplicates == 0
            && self.unknown_ids == 0
            && self.cells.iter().all(Cell::passes)
    }
}

#[derive(Clone, Copy, Default)]
enum Slot {
    #[default]
    Empty,
    Unique(Record),
    Duplicate,
}

// Check bindings and content before looking at time. A late wrong result
// remains a hard failure even in a cell with spare misses.
fn check(q: Request, slot: Slot) -> Result<u64, Issue> {
    let r = match slot {
        Slot::Empty => return Err(Issue::MissingId),
        Slot::Duplicate => return Err(Issue::DuplicateId),
        Slot::Unique(record) => record,
    };
    if r.client != q.client {
        return Err(Issue::WrongClient);
    }
    if r.requested_root != q.root {
        return Err(Issue::WrongRoot);
    }
    let (at_us, answer) = match r.outcome {
        Outcome::Refused {} => return Err(Issue::Refused),
        Outcome::Rejected {} => return Err(Issue::Rejected),
        Outcome::Canceled {} => return Err(Issue::Canceled),
        Outcome::Timeout {} => return Err(Issue::Timeout),
        Outcome::Incomplete {} => return Err(Issue::Incomplete),
        Outcome::Display { at_us, answer } => (at_us, answer),
    };
    if answer.root != q.root {
        return Err(Issue::WrongRoot);
    }
    if answer.cursor_id != q.id {
        return Err(Issue::MisboundCursor);
    }
    if answer.proof_root != q.root || answer.proof_id != q.id {
        return Err(Issue::StaleProof);
    }
    if answer != q.reference() {
        return Err(Issue::Incorrect);
    }
    let elapsed = at_us
        .checked_sub(q.arrival_us)
        .ok_or(Issue::BeforeArrival)?;
    if elapsed > q.class.limits_us().2 {
        return Err(Issue::Late);
    }
    Ok(elapsed)
}

#[derive(Default)]
struct Accumulator {
    times: Vec<Latency>,
    misses: usize,
    probes: usize,
    failed_probes: usize,
    hard_errors: usize,
    first_miss: Option<(u32, Issue)>,
    first_hard: Option<(u32, Issue)>,
    first_failed_probe: Option<(u32, Issue)>,
}

impl Accumulator {
    fn add(&mut self, q: Request, slot: Slot) {
        self.probes += usize::from(q.probe.is_some());
        match check(q, slot) {
            Ok(us) => self.times.push(Latency::Micros(us)),
            Err(issue) => {
                self.times.push(Latency::Infinity);
                self.misses += 1;
                self.first_miss.get_or_insert((q.id, issue));
                if issue.hard() {
                    self.hard_errors += 1;
                    self.first_hard.get_or_insert((q.id, issue));
                }
                if q.probe.is_some() {
                    self.failed_probes += 1;
                    self.first_failed_probe.get_or_insert((q.id, issue));
                }
            }
        }
    }

    fn finish(&mut self, phase: Phase, class: Class) -> Cell {
        self.times.sort_unstable();
        // Nonempty frozen cells, at most 43,200 observations in one cell.
        let scheduled = self.times.len();
        let rank = |percent: usize| self.times[(scheduled * percent).div_ceil(100) - 1];
        Cell {
            phase,
            class,
            scheduled,
            p95: rank(95),
            p99: rank(99),
            misses: self.misses,
            probes: self.probes,
            failed_probes: self.failed_probes,
            hard_errors: self.hard_errors,
            first_miss: self.first_miss,
            first_hard: self.first_hard,
            first_failed_probe: self.first_failed_probe,
        }
    }
}

/// Accept terminal records in any order, allowing at most two complete ledgers
/// worth of input. Duplicate IDs never win by arriving first or last. Missing
/// IDs remain in their original denominator. Unknown IDs never receive credit.
pub fn score(records: impl IntoIterator<Item = Record>) -> Result<Score> {
    let mut slots = vec![Slot::Empty; REQUESTS];
    let mut received = 0;
    let mut duplicates = 0;
    let mut unknown_ids = 0;
    for record in records {
        ensure!(received < 2 * REQUESTS, "Too many interactive records.");
        received += 1;
        let Some(slot) = record
            .id
            .checked_sub(1)
            .and_then(|n| slots.get_mut(n as usize))
        else {
            unknown_ids += 1;
            continue;
        };
        if matches!(slot, Slot::Empty) {
            *slot = Slot::Unique(record);
        } else {
            duplicates += 1;
            *slot = Slot::Duplicate;
        }
    }

    let mut groups: [Accumulator; 9] = std::array::from_fn(|_| Accumulator::default());
    let mut missing_ids = 0;
    for (q, slot) in schedule().zip(slots) {
        missing_ids += usize::from(matches!(slot, Slot::Empty));
        groups[q.phase.index(q.class)].add(q, slot);
    }
    let cells = std::array::from_fn(|i| groups[i].finish(Phase::ALL[i / 3], Class::ALL[i % 3]));
    Ok(Score {
        records: received,
        missing_ids,
        duplicates,
        unknown_ids,
        cells,
    })
}
