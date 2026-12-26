//! Reconstruct obligations from ordered dispatches, never from the scenario name,
//! simulation counters, a supplied deadline or a candidate's claim of success.

use super::*;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rolling {
    pub minimum: u32,
    pub at_us: u64,
    pub disjoint: [u32; 16],
    pub total: u32,
}

/// Input is one timestamp per **distinct, valid** completion. Equal timestamps
/// are separate events. The caller keeps the job ledger, including the drain.
pub fn rolling_floor(times: &[u64]) -> Result<Rolling> {
    ensure!(
        times.len() <= MAX_ROWS,
        "bulk completion series exceeds the row budget"
    );
    let mut sorted = Vec::with_capacity(times.len());
    let mut boundaries = vec![WINDOW, END];
    for &t in times {
        ensure!(t <= DRAIN, "bulk completion outside the trace horizon");
        if t == 0 || t > END {
            continue;
        }
        sorted.push(t);
        if t >= WINDOW {
            boundaries.push(t);
        }
        if t <= END - WINDOW {
            boundaries.push(t + WINDOW);
        }
    }
    sorted.sort_unstable();
    boundaries.sort_unstable();
    boundaries.dedup();
    // Counts are constant between event boundaries. An expiry at exactly t
    // removes that event, while a simultaneous completion is already included.
    let count = |t| {
        let right = sorted.partition_point(|&finish| finish <= t);
        let left = sorted.partition_point(|&finish| finish <= t - WINDOW);
        (right - left) as u32
    };
    let mut minimum = count(WINDOW);
    let mut at_us = WINDOW;
    for t in boundaries {
        let n = count(t);
        if n < minimum {
            minimum = n;
            at_us = t;
        }
    }
    Ok(Rolling {
        minimum,
        at_us,
        disjoint: std::array::from_fn(|i| count((i as u64 + 1) * WINDOW)),
        total: sorted.len() as u32,
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Audit {
    pub floor: Rolling,
    pub jobs: usize,
    pub early: u32,
    pub largest_gap_us: u64,
    pub overlaps: u32,
    pub wrong_binding: u32,
    pub failed_proof: u32,
    pub stale: u32,
    pub frontier: u32,
    pub late: u32,
    pub timeouts: u32,
    pub refused: u32,
    pub canceled: u32,
    pub pending: u32,
    pub carried: u32,
    pub carried_ok: u32,
    pub trailing: u32,
    pub drained: u32,
    pub wait_us: Option<u64>,
    pub tiers: [u32; 4],
    pub required: BTreeMap<u32, Proof>,
    pub first_failure: Option<String>,
}

impl Audit {
    pub fn originals(&self) -> u32 {
        self.tiers.iter().sum()
    }

    pub fn failed(&self) -> usize {
        self.jobs - self.floor.total as usize - self.drained as usize
    }
}

fn exact(span: Span, first: u64, size: u64) -> bool {
    span.first == first && span.past.checked_sub(span.first) == Some(size)
}

// Independent algebraic oracle over the fixture. It checks the whole encoded
// domain and its result, including address space, multiplicity and evidence.
// It never reads times, trial settings or the candidate's generation routine.
fn matches_fixture(class: Class, root: Root, tier: u8, proof: Proof) -> bool {
    let first = class.key(root) * WIDTH;
    let last = first + WIDTH - 1;
    proof.root == root
        && proof.frontier.is_none()
        && proof.answer == (first + last) * (WIDTH / 2)
        && exact(proof.branches, first, WIDTH)
        && exact(proof.returns, (1 << 40) + first, WIDTH)
        && exact(
            proof.witnesses,
            (1 << 42) + 4 * first,
            WIDTH * (u64::from(tier) + 1),
        )
}

fn due(class: Class, start: u64) -> u64 {
    let assigned = match class {
        Class::Original(n) => u64::from(n.div_ceil(REQUIRED)) * WINDOW,
        Class::Required(_) => END,
        Class::Replacement(_) => DRAIN,
    };
    assigned.min(start + WINDOW)
}

// The first 67 dispatches on or after minute 75 leave the original sequence
// unchanged. Remove that block before decoding the absolute dispatch rank.
fn expected(rank: u32, after_cut: u32) -> Class {
    if (1..=REQUIRED).contains(&after_cut) {
        return Class::Required(after_cut);
    }
    let serial = rank - after_cut.min(REQUIRED);
    if serial <= ORIGINALS {
        Class::Original(serial)
    } else {
        Class::Replacement(serial - ORIGINALS)
    }
}

// A gap over the limit already fails the driver. Keep a paused slot out of
// ordinary release ordering until it resumes, so it cannot invalidate timely
// answers on other slots. The forward pass still charges the entire gap.
fn pauses_after(rows: &[Dispatch]) -> Vec<bool> {
    let mut next = [END; SLOTS];
    let mut pauses = vec![false; rows.len()];
    for (i, row) in rows.iter().enumerate().rev() {
        if let Some(start) = next.get_mut(usize::from(row.slot)) {
            pauses[i] = start.saturating_sub(row.outcome.released()) > REFILL;
            *start = row.start_us;
        }
    }
    pauses
}

/// Grade an independently supplied trace of this synthetic fixture. The slice
/// declares dispatch order, including ties. Invalid clocks and slot numbers are
/// rejected. A misplaced dispatch fails its binding and earns no answer credit.
/// A common refill delay preserves release order. A trace supplies no configured
/// delay. The grader checks priority and observed gap limits independently.
pub fn grade_trace(rows: &[Dispatch]) -> Result<Audit> {
    ensure!(rows.len() <= MAX_ROWS, "bulk trace exceeds the row budget");
    let mut a = Audit {
        floor: rolling_floor(&[])?,
        jobs: rows.len(),
        early: 0,
        largest_gap_us: 0,
        overlaps: 0,
        wrong_binding: 0,
        failed_proof: 0,
        stale: 0,
        frontier: 0,
        late: 0,
        timeouts: 0,
        refused: 0,
        canceled: 0,
        pending: 0,
        carried: 0,
        carried_ok: 0,
        trailing: 0,
        drained: 0,
        wait_us: None,
        tiers: [0; 4],
        required: BTreeMap::new(),
        first_failure: None,
    };
    let mut slots = [0; SLOTS];
    let pauses = pauses_after(rows);
    let mut paused = [false; SLOTS];
    let mut seen = BTreeSet::new();
    let mut accepted = Vec::new();
    let (mut after_cut, mut originals, mut last) = (0, 0, 0);
    for (i, row) in rows.iter().enumerate() {
        let start = row.start_us;
        let end = row.outcome.released();
        let index = usize::from(row.slot);
        ensure!(
            index < SLOTS && start >= last && start < END,
            "invalid bulk slot or dispatch order"
        );
        ensure!(
            (start..=DRAIN).contains(&end),
            "bulk release outside the allowed clock"
        );
        // There is no refill allowance at startup. Among ordinary refills
        // compare terminal clocks (including validation), then slot numbers.
        // Check tied dispatch clocks separately even for paused slots.
        let slot_binding = if i < SLOTS {
            start == 0 && index == i
        } else {
            let earliest = paused[index]
                || slots
                    .iter()
                    .enumerate()
                    .all(|(other, &at)| paused[other] || (slots[index], index) <= (at, other));
            start > 0 && (start != last || row.slot > rows[i - 1].slot) && earliest
        };
        last = start;
        let overlap = slots[index] > start;
        a.overlaps += u32::from(overlap);
        a.largest_gap_us = a.largest_gap_us.max(start.saturating_sub(slots[index]));
        slots[index] = slots[index].max(end);
        paused[index] = pauses[i];
        let root = if start >= SWITCH {
            after_cut += 1;
            Root::Successor
        } else {
            Root::Old
        };
        let class = expected(i as u32 + 1, after_cut);
        let tier = ((class.number() + 3) % 4) as u8;
        let binding = seen.insert(row.class)
            && row.class == class
            && row.tier == tier
            && row.root == root
            && slot_binding;
        a.wrong_binding += u32::from(!binding);
        if binding && matches!(class, Class::Original(_)) {
            originals += 1;
            a.wait_us = Some(start);
        }
        let deadline = due(class, start);
        let carried = start < SWITCH
            && (end > SWITCH || (end == SWITCH && matches!(row.outcome, Outcome::Canceled { .. })));
        let trailing = end > END;
        a.carried += u32::from(carried);
        a.trailing += u32::from(trailing);
        let mut valid = false;
        match row.outcome {
            Outcome::Answer {
                computed_us,
                checked_us,
                proof,
            } => {
                ensure!(
                    (start..=checked_us).contains(&computed_us) && checked_us > start,
                    "invalid bulk computation or validation clock"
                );
                let complete = matches_fixture(class, root, tier, proof);
                a.failed_proof += u32::from(!complete);
                a.stale += u32::from(proof.root != root);
                a.frontier += u32::from(proof.frontier.is_some());
                a.late += u32::from(checked_us > deadline);
                valid = binding && !overlap && complete && checked_us <= deadline;
                if valid {
                    if trailing {
                        a.drained += 1;
                    } else {
                        accepted.push(checked_us);
                        a.early += u32::from(checked_us < SWITCH);
                    }
                    a.carried_ok += u32::from(carried);
                    match class {
                        Class::Original(_) => a.tiers[usize::from(tier)] += 1,
                        Class::Required(n) => {
                            a.required.insert(n, proof);
                        }
                        Class::Replacement(_) => {}
                    }
                }
            }
            Outcome::Refused { .. } => a.refused += 1,
            Outcome::TimedOut { .. } => a.timeouts += 1,
            Outcome::Canceled { .. } => a.canceled += 1,
            Outcome::Pending => a.pending += 1,
        }
        if !valid && a.first_failure.is_none() {
            let reason = if slot_binding {
                ""
            } else {
                "invalid slot order or initial clock, "
            };
            a.first_failure = Some(format!(
                "{reason}slot {}, expected {class:?}, dispatched {:?} at {start} us, due {deadline} us, terminal or cutoff {end} us",
                row.slot, row.class
            ));
        }
    }
    // Missing final dispatches and slots never supplied must be visible.
    for released in slots {
        a.largest_gap_us = a.largest_gap_us.max(END.saturating_sub(released));
    }
    if originals != ORIGINALS {
        a.wait_us = None;
    }
    a.floor = rolling_floor(&accepted)?;
    Ok(a)
}
