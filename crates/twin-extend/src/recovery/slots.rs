//! Attribute observations before counting them. Neither a retransmitted record
//! nor a shared effect can fill two scheduled positions.

use super::{
    Assessment, Attempt, BTreeMap, BTreeSet, Bucket, Decision, Input, Outcome, Schedule,
    bucket_pointer, end_ms,
};

// Sort positions by scheduled second and slot. The original index is only a
// pointer target, so permuting the input cannot change which pair proves reuse.
type Positions = BTreeSet<(u8, u8, usize)>;
type Uses = BTreeMap<u32, Positions>;

#[derive(Default)]
pub(super) struct Identities {
    attempts: Uses,
    effects: Uses,
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum Withheld {
    Report(u32),
    Unopened(u32),
    Control(u32),
}

// Use the same knowledge cut for both identity attribution and slot grading.
// A dated report can expose ID reuse before its slot opens. Only observe()
// can establish an event, after checking its interval and receipt time.
// The enclosing control can exclude an undated row but cannot date an effect.
fn withheld(bucket: &Bucket, row: &Attempt, cutoff: u32) -> Option<Withheld> {
    if let Some(time) = row.time {
        return (time.known_ms > cutoff).then_some(Withheld::Report(time.known_ms));
    }
    let opening = end_ms(bucket.second) - 1000;
    if opening > cutoff {
        return Some(Withheld::Unopened(opening));
    }
    bucket
        .known_ms
        .filter(|known| *known > cutoff)
        .map(Withheld::Control)
}

// Knowledge time determines visibility, not the identity of the event.
// The caller withholds future reports first. Use the earliest visible receipt
// so reordering is harmless and a later copy cannot hide impossible timing.
fn reconcile<'a>(reports: &[&'a Attempt]) -> Option<&'a Attempt> {
    let earliest = reports
        .iter()
        .copied()
        .min_by_key(|row| row.time.map(|t| t.known_ms))?;
    let bounds = |row: &Attempt| row.time.map(|t| (t.earliest_ms, t.latest_ms));
    reports
        .iter()
        .all(|row| {
            row.slot == earliest.slot
                && row.attempt_id == earliest.attempt_id
                && row.effect_id == earliest.effect_id
                && row.outcome == earliest.outcome
                && bounds(row) == bounds(earliest)
        })
        .then_some(earliest)
}

impl Identities {
    pub(super) fn index(schedule: &Schedule<'_>, cutoff: u32) -> Self {
        let mut ids = Self::default();
        for &(index, bucket) in schedule.values() {
            for row in &bucket.attempts {
                if withheld(bucket, row, cutoff).is_some() {
                    continue;
                }
                let position = (bucket.second, row.slot, index);
                ids.attempts
                    .entry(row.attempt_id)
                    .or_default()
                    .insert(position);
                if let Some(effect) = row.effect_id {
                    ids.effects.entry(effect).or_default().insert(position);
                }
            }
        }
        ids
    }

    fn collision(uses: Option<&Positions>, witnesses: &mut BTreeSet<String>) -> bool {
        let Some(positions) = uses.filter(|positions| positions.len() > 1) else {
            return false;
        };
        // Two distinct positions prove reuse even when every slot shares one
        // ID. Avoid formatting a quadratic number of identical pointers.
        witnesses.extend(
            positions
                .iter()
                .take(2)
                .map(|&(_, _, index)| bucket_pointer(index)),
        );
        true
    }
}

#[derive(Default)]
pub(super) struct Counts {
    reports: u32,
    withheld: u32,
    independent: u32,
    correct: u32,
    failed: u32,
    late: u32,
}

impl Counts {
    pub(super) fn metrics(&self, input: &Input, report: &mut Assessment) {
        let scheduled = u32::from(input.seconds) * u32::from(input.load);
        report.metric("Scheduled transactions", scheduled);
        report.metric("Supplied reports", self.reports);
        report.metric("Reports after cutoff", self.withheld);
        report.metric("Independent attempts", self.independent);
        report.metric("Correct by bucket end", self.correct);
        report.metric("Confirmed failed", self.failed);
        report.metric("Confirmed late", self.late);
        report.metric(
            "Unresolved slots",
            scheduled - self.correct - self.failed - self.late,
        );
    }
}

fn controls(input: &Input, bucket: &Bucket, notes: &mut Vec<String>) -> bool {
    let end = end_ms(bucket.second);
    let mut closed = false;
    match bucket.known_ms {
        Some(known) if known > input.as_of_ms => {
            notes.push(format!(
                "The bucket control became known at {known} ms, after the cutoff."
            ));
            return false;
        }
        Some(known) if known < end => {
            notes.push(format!(
                "The control at {known} ms predates the bucket end of {end} ms."
            ));
        }
        Some(known) => {
            closed = true;
            notes.push(format!(
                "Bucket ended at {end} ms, control known at {known} ms."
            ));
        }
        None => notes.push("The bucket control has no knowledge time.".into()),
    }
    match bucket.complete {
        Some(true) => {}
        Some(false) => notes.push("The feed is partial.".into()),
        None => notes.push("Feed completeness is unknown.".into()),
    }
    let matches = match bucket.offered {
        Some(count) if count == u16::from(input.load) => true,
        Some(count) => {
            notes.push(format!(
                "Offered load {count} differs from the scheduled {}.",
                input.load
            ));
            false
        }
        None => {
            notes.push("Offered load is missing.".into());
            false
        }
    };
    closed && bucket.complete == Some(true) && matches
}

fn observe(
    row: &Attempt,
    end: u32,
    ids: &Identities,
    counts: &mut Counts,
    notes: &mut Vec<String>,
    witnesses: &mut BTreeSet<String>,
) -> Decision {
    let slot = row.slot;
    let attempt = row.attempt_id;
    let shared_attempt = Identities::collision(ids.attempts.get(&attempt), witnesses);
    let shared_effect =
        Identities::collision(row.effect_id.and_then(|id| ids.effects.get(&id)), witnesses);
    if shared_attempt {
        notes.push(format!(
            "Slot {slot} shares attempt {attempt} with another slot."
        ));
    }
    if let Some(effect) = row.effect_id.filter(|_| shared_effect) {
        notes.push(format!(
            "Slot {slot} shares effect {effect} with another slot."
        ));
    }
    if shared_attempt || shared_effect {
        return Decision::Hold;
    }
    let Some(time) = row.time else {
        notes.push(format!(
            "Slot {slot} has no event time for attempt {attempt}."
        ));
        return Decision::Hold;
    };
    let when = format!("{} (known at {} ms)", time.interval(), time.known_ms);
    if time.earliest_ms < end - 1000 || time.latest_ms > time.known_ms {
        notes.push(format!(
            "Slot {slot} has an event outside its possible observation interval at {when}."
        ));
        return Decision::Hold;
    }
    counts.independent += 1;
    match row.outcome {
        Outcome::Failed => {
            counts.failed += 1;
            notes.push(format!("Slot {slot}, attempt {attempt}, failed at {when}."));
            Decision::Block
        }
        Outcome::Unknown => {
            notes.push(format!(
                "Slot {slot}, attempt {attempt}, has no terminal outcome at {when}."
            ));
            Decision::Hold
        }
        Outcome::Correct => {
            let Some(effect) = row.effect_id else {
                notes.push(format!(
                    "Slot {slot}, attempt {attempt}, lacks an independent effect ID at {when}."
                ));
                return Decision::Hold;
            };
            if time.earliest_ms > end {
                counts.late += 1;
                notes.push(format!(
                    "Slot {slot}, effect {effect}, arrived late at {when}, after {end} ms."
                ));
                Decision::Block
            } else if time.latest_ms > end {
                notes.push(format!(
                    "Slot {slot}, effect {effect}, at {when} straddles the {end} ms boundary."
                ));
                Decision::Hold
            } else {
                counts.correct += 1;
                Decision::Clear
            }
        }
    }
}

pub(super) fn grade(
    input: &Input,
    bucket: &Bucket,
    ids: &Identities,
    counts: &mut Counts,
    witnesses: &mut BTreeSet<String>,
) -> (Decision, String) {
    let mut notes = Vec::new();
    let closed = controls(input, bucket, &mut notes);
    let mut reports: BTreeMap<u8, Vec<&Attempt>> = BTreeMap::new();
    let mut future = Vec::new();
    for row in &bucket.attempts {
        counts.reports += 1;
        if let Some(reason) = withheld(bucket, row, input.as_of_ms) {
            counts.withheld += 1;
            future.push((row.slot, reason));
        } else {
            reports.entry(row.slot).or_default().push(row);
        }
    }
    future.sort_unstable();
    for (slot, reason) in future {
        notes.push(match reason {
            Withheld::Report(known) => format!("Slot {slot} has a report known at {known} ms, after the cutoff."),
            Withheld::Unopened(opening) => format!("Slot {slot} has an undated report withheld until at least {opening} ms, when the slot opens."),
            Withheld::Control(known) => format!("Slot {slot} has an undated report under a control known at {known} ms, after the cutoff."),
        });
    }
    let mut state = if closed {
        Decision::Clear
    } else {
        Decision::Hold
    };
    let mut missing = Vec::new();
    let initial_correct = counts.correct;
    for slot in 1..=input.load {
        let Some(rows) = reports.get(&slot) else {
            missing.push(slot.to_string());
            state = state.max(Decision::Hold);
            continue;
        };
        let Some(first) = reconcile(rows) else {
            notes.push(format!(
                "Slot {slot} has competing reports. No unique terminal observation is established."
            ));
            state = state.max(Decision::Hold);
            continue;
        };
        if rows.len() > 1 {
            if let Some(time) = first
                .time
                .filter(|_| rows.iter().any(|row| row.time != first.time))
            {
                notes.push(format!(
                    "Slot {slot} has {} matching reports counted once. Earliest receipt at {} ms.",
                    rows.len(),
                    time.known_ms
                ));
            } else {
                notes.push(format!(
                    "Slot {slot} has {} identical reports counted once.",
                    rows.len()
                ));
            }
        }
        let result = observe(
            first,
            end_ms(bucket.second),
            ids,
            counts,
            &mut notes,
            witnesses,
        );
        // A separate unresolved slot must never erase an independent miss.
        state = state.max(result);
    }
    if !missing.is_empty() {
        notes.push(format!(
            "No visible reports for slots {}.",
            missing.join(", ")
        ));
    }
    notes.push(format!(
        "{} of {} scheduled effects verified on time.",
        counts.correct - initial_correct,
        input.load
    ));
    (state, notes.join(" "))
}
