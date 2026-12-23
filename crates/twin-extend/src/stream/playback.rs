use super::{Alarm, BTreeMap, BTreeSet, Cut, Decision, Input, Kind, Mode, Row, Signal, State};

type Receipt<'a, T> = (usize, &'a T);
type Records<'a, T> = Vec<Receipt<'a, T>>;
type Notes = BTreeMap<Issue, Note>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Issue {
    Excluded,
    Duplicate,
    Conflict,
    Clock,
    Late,
    Empty,
    Coverage,
    Baseline,
    Liveness,
    Restart,
    Sequence,
    CounterReset,
}

impl Issue {
    pub(super) fn decision(self) -> Decision {
        match self {
            Self::Excluded | Self::Duplicate | Self::Late => Decision::Clear,
            _ => Decision::Hold,
        }
    }
    pub(super) fn description(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Excluded => (
                "stream.excluded",
                "Other signal identities kept separate",
                "The full signal key differs. These records cannot supply coverage or join this investigation.",
            ),
            Self::Duplicate => (
                "stream.duplicate",
                "Repeated receipts retained",
                "Matching deliveries count once. Original receipts remain in the playback.",
            ),
            Self::Conflict => (
                "stream.conflict",
                "Conflicting evidence isolated",
                "These receipts disagree about an ID, sequence slot or simultaneous value. A counter dispute alone cannot overrule an agreed state.",
            ),
            Self::Clock => (
                "stream.clock",
                "Clock evidence limits interpretation",
                "A time bound is missing or ambiguous. An unsettled receipt cannot establish or dispute an observation. Affected timing cannot certify order, coverage or a common alarm window.",
            ),
            Self::Late => (
                "stream.late",
                "Late or out-of-order delivery",
                "Playback uses source time within the knowledge cut. Later receipt cannot replace a newer reading.",
            ),
            Self::Empty => (
                "stream.empty",
                "Missing measurement",
                "The signal has no usable reading or a measurement carries neither state nor counter. No zero is inferred.",
            ),
            Self::Coverage => (
                "stream.coverage",
                "Continuity requirements are incomplete",
                "Fixed sampling needs a period. On-change continuity needs independent heartbeats and sequence coverage.",
            ),
            Self::Baseline => (
                "stream.baseline",
                "Starting state is unproven",
                "An on-change history requires an initial snapshot. An updates-only sync supplies no starting state.",
            ),
            Self::Liveness => (
                "stream.liveness",
                "Independent liveness is unproven",
                "The on-change stream has no timely independent heartbeat after the start of this epoch. Silence before a deadline cannot prove continuity.",
            ),
            Self::Restart => (
                "stream.restart",
                "A restart interrupts history",
                "A restart starts a new sequence and counter epoch. A new observation cannot reconstruct the earlier transition.",
            ),
            Self::Sequence => (
                "stream.sequence_gap",
                "Sequence continuity is unproven",
                "A required number is missing, skipped or out of order within the same epoch.",
            ),
            Self::CounterReset => (
                "stream.counter_reset",
                "Counter decreased",
                "A reset or wrap remains possible. No delta or rate is inferred across this boundary.",
            ),
        }
    }
}

#[derive(Default)]
pub(super) struct Note {
    pub labels: BTreeSet<String>,
    pub rows: BTreeSet<usize>,
    pub alarms: BTreeSet<usize>,
}

impl Note {
    fn record<T: Evidence>(&mut self, (index, item): Receipt<'_, T>) {
        let label = if T::IS_ALARM {
            self.alarms.insert(index);
            format!("alarm {}", super::alarm_label(item.id()))
        } else {
            self.rows.insert(index);
            format!("record {}", super::reading_label(item.id()))
        };
        self.labels.insert(label);
    }
}

trait Evidence: Ord {
    const IS_ALARM: bool;
    fn id(&self) -> &str;
    fn signal(&self) -> &Signal;
    fn interval(&self) -> (u32, u32);
    fn known(&self) -> u32;
    fn uncertainty(&self) -> Option<u32>;
    fn settled(&self, input: &Input, cut: Cut) -> bool {
        input.receipt_settled(cut, self.known(), self.uncertainty())
    }
    fn same_payload(&self, other: &Self) -> bool;
    fn same_state_observation(&self, _other: &Self) -> bool {
        false
    }
}

impl Row {
    // The nominal timestamp is an instant only for an exact source clock.
    pub(super) fn observation_time(&self) -> String {
        match self.uncertainty {
            Some(0) => format!("at {}", self.event),
            Some(_) => format!("in [{}, {}] s", lower_bound(self), upper_bound(self)),
            None => "at an unknown time".to_owned(),
        }
    }

    fn same_measurement(&self, other: &Self) -> bool {
        self.signal == other.signal
            && self.event == other.event
            && self.kind == other.kind
            && self.uncertainty == other.uncertainty
            && self.seq == other.seq
            && self.state == other.state
    }
}

impl Evidence for Row {
    const IS_ALARM: bool = false;
    fn id(&self) -> &str {
        &self.id
    }
    fn signal(&self) -> &Signal {
        &self.signal
    }
    fn interval(&self) -> (u32, u32) {
        (self.event, self.event)
    }
    fn known(&self) -> u32 {
        self.known
    }
    fn uncertainty(&self) -> Option<u32> {
        self.uncertainty
    }
    fn same_payload(&self, other: &Self) -> bool {
        self.same_measurement(other) && self.counter == other.counter
    }
    fn same_state_observation(&self, other: &Self) -> bool {
        self.state.is_some() && self.same_measurement(other)
    }
}

impl Evidence for Alarm {
    const IS_ALARM: bool = true;
    fn id(&self) -> &str {
        &self.id
    }
    fn signal(&self) -> &Signal {
        &self.signal
    }
    fn interval(&self) -> (u32, u32) {
        (self.start, self.end)
    }
    fn known(&self) -> u32 {
        self.known
    }
    fn uncertainty(&self) -> Option<u32> {
        self.uncertainty
    }
    fn same_payload(&self, other: &Self) -> bool {
        self.interval() == other.interval() && self.uncertainty == other.uncertainty
    }
}

// A third, different payload does not cancel an observed repeat. The repeated
// receipts are separate witnesses, even when the entire group is quarantined.
fn note_repeats<T: Evidence>(group: &[Receipt<'_, T>], notes: &mut Notes) {
    for (n, &(i, first)) in group.iter().enumerate() {
        for &(j, other) in group.iter().skip(n + 1) {
            if first.same_payload(other) {
                let note = notes.entry(Issue::Duplicate).or_default();
                note.record((i, first));
                note.record((j, other));
            }
        }
    }
}

// First restrict visibility. Future deliveries must never affect an earlier ID
// collision, even if they refer to a much older source time.
fn screen<'a, T: Evidence>(
    input: &Input,
    cut: Cut,
    records: &'a [T],
    notes: &mut Notes,
) -> (Records<'a, T>, Records<'a, T>, Records<'a, T>) {
    let mut visible = Vec::new();
    let mut by_id = BTreeMap::<&str, Records<'a, T>>::new();
    for (index, item) in records.iter().enumerate() {
        if item.known() > cut.known {
            continue;
        }
        let (_, end) = item.interval();
        if end < input.start || end > cut.event {
            // Exclusion needs a bound proving that the source timestamp is
            // outside. A missing bound cannot prove disjointness.
            if item.signal() == &input.signal
                && item.uncertainty().is_none_or(|error| {
                    end.saturating_sub(error) <= cut.event
                        && u64::from(end) + u64::from(error) >= u64::from(input.start)
                })
            {
                visible.push((index, item));
                notes.entry(Issue::Clock).or_default().record((index, item));
                // A settled interval that reaches the boundary cannot prove
                // a positive claim. It can still contradict its own ID.
                if item.settled(input, cut) {
                    by_id.entry(item.id()).or_default().push((index, item));
                }
            }
            continue;
        }
        if item.signal() != &input.signal {
            notes
                .entry(Issue::Excluded)
                .or_default()
                .record((index, item));
            continue;
        }
        visible.push((index, item));
        // A nominal arrival belongs in the ledger. Until its upper bound is
        // known to fit this cut it cannot supply or dispute an observation.
        if !item.settled(input, cut) {
            notes.entry(Issue::Clock).or_default().record((index, item));
            continue;
        }
        by_id.entry(item.id()).or_default().push((index, item));
    }
    visible.sort_by_key(|&(_, item)| (item.interval(), item.id(), item.known(), item));
    let mut accepted = Vec::new();
    let mut incompatible = Vec::new();
    for group in by_id.values() {
        let Some(&(_, first)) = group.first() else {
            continue;
        };
        let conflict = group.iter().any(|(_, item)| !first.same_payload(item));
        if group.len() > 1 {
            let issue = if conflict {
                Issue::Conflict
            } else {
                Issue::Duplicate
            };
            let note = notes.entry(issue).or_default();
            for &receipt in group {
                note.record(receipt);
            }
        }
        if conflict {
            note_repeats(group, notes);
            if !group
                .iter()
                .all(|(_, item)| first.same_state_observation(item))
            {
                incompatible.extend(group.iter().copied());
                continue;
            }
        }
        let mut eligible = Vec::new();
        for &(index, item) in group {
            let (start, end) = item.interval();
            let qualified = item.uncertainty().is_some_and(|error| {
                let err = u64::from(error);
                // Source bounds remain independent of the receipt error.
                // Also preserve the source-before-nominal-receipt constraint.
                // A shared alert window must survive both ends moving inward.
                u64::from(start) >= u64::from(input.start) + err
                    && u64::from(end) + err <= u64::from(cut.event.min(item.known()))
                    && (!T::IS_ALARM || u64::from(start) + 2 * err <= u64::from(end))
            });
            if qualified {
                eligible.push((index, item));
            } else {
                notes.entry(Issue::Clock).or_default().record((index, item));
            }
        }
        // Do not collapse disputed counters before comparing all simultaneous
        // field values. Receipt order must never select an arbitrary counter.
        if conflict {
            accepted.extend(eligible);
        } else if let Some(record) = eligible.into_iter().min_by_key(|(i, v)| (v.known(), *i)) {
            accepted.push(record);
        }
    }
    accepted.sort_by_key(|&(_, item)| (item.interval(), item.id()));
    (visible, accepted, incompatible)
}

fn row_order<'a>((_, row): &Receipt<'a, Row>) -> (u32, bool, Option<u64>, Kind, u32, &'a str) {
    (
        row.event,
        row.kind != Kind::Restart,
        row.seq,
        row.kind,
        row.known,
        row.id.as_str(),
    )
}

// Prove separation for each pair. Nominally sorting a restart between two
// readings cannot establish that they were in different sequence epochs.
// Compare the cut-visible claims, including those that cannot positively
// establish a reading because their source time is unresolved.
fn resolve_slots(
    rows: &mut Records<'_, Row>,
    claims: &Records<'_, Row>,
    disputed_ids: &Records<'_, Row>,
    notes: &mut Notes,
) {
    let restarts = rows
        .iter()
        .copied()
        .filter(|(_, row)| row.kind == Kind::Restart)
        .collect::<Vec<_>>();
    let admitted = rows.iter().map(|(i, _)| *i).collect::<BTreeSet<_>>();
    let disputed = disputed_ids
        .iter()
        .map(|(i, _)| *i)
        .collect::<BTreeSet<_>>();
    let mut rejected = BTreeSet::new();
    for (n, &(i, left)) in claims.iter().enumerate() {
        for &(j, right) in claims.iter().skip(n + 1) {
            if !share_slot(left, right) || (!admitted.contains(&i) && !admitted.contains(&j)) {
                continue;
            }
            // Claims are sorted by nominal event time. Both complete intervals
            // must be strictly on opposite sides of the same admitted restart.
            if restarts
                .iter()
                .any(|(_, marker)| strictly_before(left, marker) && strictly_before(marker, right))
            {
                continue;
            }
            let blocked = disputed.contains(&i) || disputed.contains(&j);
            let issue = if !blocked && left.same_payload(right) {
                Issue::Duplicate
            } else {
                Issue::Conflict
            };
            let note = notes.entry(issue).or_default();
            note.record((i, left));
            note.record((j, right));
            if issue == Issue::Duplicate || (!blocked && left.same_state_observation(right)) {
                continue;
            }
            rejected.extend([i, j]);
            for &(index, marker) in &restarts {
                if !strictly_before(marker, left) && !strictly_before(right, marker) {
                    let timing = notes.entry(Issue::Clock).or_default();
                    timing.record((i, left));
                    timing.record((index, marker));
                    timing.record((j, right));
                }
            }
        }
    }
    rows.retain(|(i, _)| !rejected.contains(i));
}

fn share_slot(a: &Row, b: &Row) -> bool {
    a.kind.in_sequence() && b.kind.in_sequence() && a.seq.is_some() && a.seq == b.seq
}

fn resolve_simultaneous(
    rows: &mut Records<'_, Row>,
    claims: &Records<'_, Row>,
    notes: &mut Notes,
) -> BTreeSet<usize> {
    let mut rejected = BTreeSet::new();
    let mut disputed_counters = BTreeSet::new();
    // State and counter are separate assertions. A settled copy can have
    // insufficient source timing for a new measurement but still disclose
    // a disagreement about the same measurement's counter.
    for &(i, row) in rows.iter() {
        for &(j, claim) in claims {
            if row.counter != claim.counter
                && (row.id == claim.id || share_slot(row, claim))
                && row.same_state_observation(claim)
            {
                let note = notes.entry(Issue::Conflict).or_default();
                note.record((i, row));
                note.record((j, claim));
                disputed_counters.insert(i);
            }
        }
    }
    for (n, &(a, earlier)) in rows.iter().enumerate() {
        for &(b, later) in rows
            .iter()
            .skip(n + 1)
            .take_while(|(_, r)| r.event == earlier.event)
        {
            let same_receipt = earlier.id == later.id || share_slot(earlier, later);
            // Independent observations can share a nominal second without
            // being simultaneous. Keep both for freshness and order checks.
            let both_exact = earlier.uncertainty == Some(0) && later.uncertainty == Some(0);
            if !same_receipt && !both_exact {
                continue;
            }
            let state_disagrees = earlier.state.zip(later.state).is_some_and(|(x, y)| x != y);
            let counter_disagrees = earlier.counter != later.counter
                && (same_receipt || (earlier.counter.is_some() && later.counter.is_some()));
            if state_disagrees || counter_disagrees {
                let note = notes.entry(Issue::Conflict).or_default();
                note.record((a, earlier));
                note.record((b, later));
                if state_disagrees {
                    rejected.extend([a, b]);
                }
                if counter_disagrees {
                    disputed_counters.extend([a, b]);
                }
            }
        }
    }
    // Keep a corroborated state even if these witnesses cannot establish a
    // counter. A counter-only row with a disputed value has no measurement left.
    rows.retain(|(i, row)| {
        !rejected.contains(i) && (!disputed_counters.contains(i) || row.state.is_some())
    });
    disputed_counters
}

// Resolve fields before counting a logical observation. Rows are already in
// event order, with the earliest known delivery first within each slot.
fn collapse_receipts(rows: &mut Records<'_, Row>) {
    let mut ids = BTreeSet::new();
    let mut slots = BTreeSet::new();
    rows.retain(|&(_, row)| {
        if !ids.insert(row.id.as_str()) {
            return false;
        }
        if let Some(seq) = row.seq.filter(|_| row.kind.in_sequence()) {
            return slots.insert((row.event, seq));
        }
        true
    });
}

fn delivered_on_time(input: &Input, row: &Row) -> bool {
    let deadline = u64::from(lower_bound(row)) + u64::from(input.grace);
    input
        .receipt_window(row.known, row.uncertainty)
        .is_some_and(|(_, last)| last <= deadline)
}

fn definitely_late(input: &Input, row: &Row) -> bool {
    let deadline = upper_bound(row) + u64::from(input.grace);
    input
        .receipt_window(row.known, row.uncertainty)
        .is_some_and(|(first, _)| u64::from(first) > deadline)
}

fn received_before(input: &Input, earlier: &Row, later: &Row) -> bool {
    input
        .receipt_window(earlier.known, earlier.uncertainty)
        .zip(input.receipt_window(later.known, later.uncertainty))
        .is_some_and(|((_, last), (first, _))| last < u64::from(first))
}

#[derive(Default)]
pub(super) struct TickCoverage {
    scheduled: bool,
    pub due: u32,
    pub missing: u32,
    pub pending: u32,
    pub first_missing: Option<u32>,
}

impl TickCoverage {
    pub fn count(&self) -> String {
        if !self.scheduled {
            "No period".to_owned()
        } else {
            format!("{} of {} due", self.missing, self.due)
        }
    }

    fn summary(&self, subject: &str) -> String {
        if !self.scheduled {
            return format!("No {subject} schedule");
        }
        if self.pending > 0 {
            return format!(
                "For {subject} ticks, {} are missing and {} await delivery",
                self.missing, self.pending
            );
        }
        match self.missing {
            0 if self.due == 0 => format!("No {subject} ticks due"),
            0 => format!("No missed {subject} ticks"),
            1 => format!("One missed {subject} tick"),
            n => format!("{n} missed {subject} ticks"),
        }
    }

    fn complete(&self) -> bool {
        self.missing == 0 && self.pending == 0
    }

    fn check(
        input: &Input,
        cut: Cut,
        rows: &Records<'_, Row>,
        kind: Kind,
        period: Option<u32>,
    ) -> Self {
        let Some(period) = period else {
            return Self::default();
        };
        let elapsed = (cut.event - input.start) / period;
        let due = elapsed.min(
            cut.known
                .saturating_sub(input.grace)
                .saturating_sub(input.start)
                / period,
        );
        let ticks = rows
            .iter()
            .filter(|(_, r)| r.kind == kind && r.uncertainty == Some(0))
            // A later sample can establish a historical value. Late delivery
            // cannot establish that a liveness deadline was met.
            .filter(|(_, r)| kind != Kind::Heartbeat || delivered_on_time(input, r))
            .map(|(_, r)| r.event - input.start)
            .filter(|&offset| offset > 0 && offset % period == 0)
            .map(|offset| offset / period)
            .collect::<BTreeSet<_>>();
        // Work follows the input bound, even for billions of missed ticks.
        let mut prefix = 0u32;
        let mut covered = 0u32;
        for &tick in ticks.range(..=due) {
            covered += 1;
            if tick == prefix + 1 {
                prefix = tick;
            }
        }
        let missing = due - covered;
        let pending = elapsed - due - (ticks.len() as u32 - covered);
        Self {
            scheduled: true,
            due,
            missing,
            pending,
            first_missing: (missing > 0).then(|| input.start + (prefix + 1) * period),
        }
    }
}

pub(super) struct Group {
    pub start: u32,
    pub end: u32,
    pub members: BTreeSet<usize>,
}

// Every maximal set of intervals with a common point contains the greatest
// lower endpoint of its members. A chain of two overlaps is not itself a group.
fn correlate(alarms: &Records<'_, Alarm>) -> Vec<Group> {
    let core = alarms
        .iter()
        .filter_map(|&(index, alarm)| {
            let err = alarm.uncertainty?;
            Some((
                index,
                alarm.start.checked_add(err)?,
                alarm.end.checked_sub(err)?,
            ))
        })
        .collect::<Vec<_>>();
    let mut groups = Vec::<Group>::new();
    let starts = core
        .iter()
        .map(|&(_, start, _)| start)
        .collect::<BTreeSet<_>>();
    for start in starts {
        let mut members = BTreeSet::new();
        let mut end = u32::MAX;
        for &(id, left, right) in &core {
            if left <= start && start <= right {
                members.insert(id);
                end = end.min(right);
            }
        }
        if members.len() < 2 || groups.iter().any(|g| g.members.is_superset(&members)) {
            continue;
        }
        groups.retain(|g| !g.members.is_subset(&members));
        groups.push(Group {
            start,
            end,
            members,
        });
    }
    groups
}

fn check_profile(
    input: &Input,
    cut: Cut,
    rows: &Records<'_, Row>,
    restart: Option<Receipt<'_, Row>>,
    notes: &mut Notes,
) {
    match input.mode {
        Mode::Fixed if input.sample_period.is_none() => {
            notes.entry(Issue::Coverage).or_default();
        }
        Mode::OnChange => {
            if !input.sequenced || input.heartbeat_period.is_none() {
                notes.entry(Issue::Coverage).or_default();
            }
            let mut blocked = Note::default();
            let alive = rows.iter().any(|&(i, row)| {
                if row.kind != Kind::Heartbeat
                    || !delivered_on_time(input, row)
                    || lower_bound(row) <= input.start
                {
                    return false;
                }
                if let Some((j, marker)) = restart
                    && !strictly_before(marker, row)
                {
                    blocked.record((i, row));
                    blocked.record((j, marker));
                    return false;
                }
                true
            });
            if cut.event > input.start && !alive {
                notes.insert(Issue::Liveness, blocked);
            }
            if !rows.iter().any(|(_, row)| {
                row.kind == Kind::Snapshot && row.event == input.start && row.state.is_some()
            }) {
                let note = notes.entry(Issue::Baseline).or_default();
                for &receipt in rows.iter().filter(|(_, row)| row.kind == Kind::Sync) {
                    note.record(receipt);
                }
            }
        }
        _ => {}
    }
    if !rows.iter().any(|(_, r)| r.kind.measured()) {
        notes.entry(Issue::Empty).or_default();
    }
}

fn check_delivery(
    input: &Input,
    rows: &Records<'_, Row>,
    possible_restarts: &Records<'_, Row>,
    disputed_counters: &BTreeSet<usize>,
    notes: &mut Notes,
) {
    let mut previous_seq: Option<(usize, &Row, u64)> = None;
    for (position, &(index, row)) in rows.iter().enumerate() {
        let record = (index, row);
        if row.kind == Kind::Restart {
            previous_seq = None;
            notes.entry(Issue::Restart).or_default().record(record);
        }
        // The largest nominal receipt may have a much wider bound than an
        // earlier one. Check each inversion in this bounded list of records.
        for &(i, prior) in &rows[..position] {
            if prior.known > row.known && prior.event < row.event {
                let issue = if strictly_before(prior, row) && received_before(input, row, prior) {
                    Issue::Late
                } else {
                    Issue::Clock
                };
                let note = notes.entry(issue).or_default();
                note.record((i, prior));
                note.record(record);
            }
        }
        if matches!(row.kind, Kind::Sample | Kind::Heartbeat) && !delivered_on_time(input, row) {
            // A receipt can fall within the range of possible deadlines. It
            // proves neither guaranteed timeliness nor a guaranteed late arrival.
            let issue = if definitely_late(input, row) {
                Issue::Late
            } else {
                Issue::Clock
            };
            notes.entry(issue).or_default().record(record);
        }
        if row.kind.in_sequence() {
            if let Some(seq) = row.seq {
                if let Some((i, prior, number)) = previous_seq
                    && number.checked_add(1) != Some(seq)
                {
                    let note = notes.entry(Issue::Sequence).or_default();
                    note.record((i, prior));
                    note.record(record);
                }
                previous_seq = Some((index, row, seq));
            } else if input.sequenced {
                notes.entry(Issue::Sequence).or_default().record(record);
            }
        }
        if let Some(count) = row.counter
            && !disputed_counters.contains(&index)
        {
            // Nominal sorting is only for presentation. An intervening
            // uncertain record cannot erase a provably ordered decrease.
            // This is at most 48 readings, with 48 potential restart markers.
            for &(i, prior) in &rows[..position] {
                let Some(older) = prior.counter else {
                    continue;
                };
                if disputed_counters.contains(&i) || older == count {
                    continue;
                }
                if rows.iter().any(|(_, marker)| {
                    marker.kind == Kind::Restart
                        && strictly_before(prior, marker)
                        && strictly_before(marker, row)
                }) {
                    continue;
                }
                // Only an admitted marker can prove the split above. Even a
                // possible split prevents asserting a same-epoch decrease.
                let mut uncertain_epoch = false;
                for &(j, marker) in possible_restarts {
                    if !strictly_before(marker, prior) && !strictly_before(row, marker) {
                        notes.entry(Issue::Clock).or_default().record((j, marker));
                        uncertain_epoch = true;
                    }
                }
                let issue = if uncertain_epoch || !strictly_before(prior, row) {
                    Issue::Clock
                } else if older > count {
                    Issue::CounterReset
                } else {
                    continue;
                };
                let n = notes.entry(issue).or_default();
                n.record((i, prior));
                n.record(record);
            }
        }
    }
}

fn lower_bound(row: &Row) -> u32 {
    row.event
        .saturating_sub(row.uncertainty.unwrap_or(u32::MAX))
}

fn upper_bound(row: &Row) -> u64 {
    u64::from(row.event) + u64::from(row.uncertainty.unwrap_or(u32::MAX))
}

fn strictly_before(prior: &Row, later: &Row) -> bool {
    upper_bound(prior) < u64::from(lower_bound(later))
}

// Only an independent measurement can restore an observed state after restart.
// No heartbeat, sync, missing value or receipt-order tie can do that.
fn current<'a>(
    input: &Input,
    cut: Cut,
    rows: &Records<'a, Row>,
    restart: Option<Receipt<'_, Row>>,
    admitted: &BTreeSet<usize>,
    notes: &mut Notes,
) -> (Option<Receipt<'a, Row>>, String, Decision) {
    // The latest of several observations cannot precede the greatest of
    // their lower time bounds. A looser, later nominal value must not age a
    // confirmed state. Any opposite state that might be later still holds.
    let Some(&(index, latest)) = rows
        .iter()
        .filter(|(_, row)| row.state.is_some())
        .max_by_key(|(_, row)| (lower_bound(row), row.event))
    else {
        return (None, "Unknown state".to_owned(), Decision::Hold);
    };
    let last = Some((index, latest));
    let state = latest.state.map_or("unknown", State::label);
    let reading = if latest.uncertainty == Some(0) {
        format!(
            "{state} at {} from {}",
            latest.event,
            super::reading_label(&latest.id)
        )
    } else {
        format!(
            "{state} between {} and {} from {}",
            lower_bound(latest),
            upper_bound(latest),
            super::reading_label(&latest.id)
        )
    };
    let mut uncertain = [Issue::Clock, Issue::Conflict]
        .into_iter()
        .filter_map(|key| notes.get(&key))
        .flat_map(|note| &note.rows)
        .filter(|&i| !admitted.contains(i))
        .filter_map(|&i| input.rows.get(i))
        // Both a clock-limited duplicate and a counter-only disagreement
        // may leave the history open without creating an opposite state.
        // Consult every admitted copy, including collapsed duplicates.
        .filter(|r| {
            !admitted.iter().any(|&i| {
                let known = &input.rows[i];
                (known.id == r.id || share_slot(known, r))
                    && (known.same_payload(r) || known.same_state_observation(r))
            })
        })
        .any(|r| {
            // An agreeing claim cannot age the admitted state. It also
            // cannot improve its freshness or provide a missing baseline.
            let opposite = r.state.is_some() && r.state != latest.state;
            (opposite || r.kind == Kind::Restart) && !strictly_before(r, latest)
        });
    for &(i, other) in rows {
        if other.state.is_some() && other.state != latest.state && !strictly_before(other, latest) {
            let note = notes.entry(Issue::Clock).or_default();
            note.record((i, other));
            note.record((index, latest));
            uncertain = true;
        }
    }
    if uncertain {
        return (
            last,
            format!("Unresolved latest state. Recorded {reading}"),
            Decision::Hold,
        );
    }
    let independent = rows.iter().any(|(_, row)| {
        (row.kind == Kind::Snapshot || (input.mode == Mode::Fixed && row.kind == Kind::Sample))
            && row.state.is_some()
            // The strongest lower bound can come from an earlier nominal
            // update. A matching post-restart snapshot still supplies a base.
            && (row.state == latest.state || strictly_before(row, latest))
            && restart.is_none_or(|(_, marker)| strictly_before(marker, row))
    });
    if let Some((i, _)) = restart
        && !independent
    {
        let reason = if admitted.contains(&i) {
            "Rebaseline needed after restart"
        } else {
            "Rebaseline needed after a possible restart"
        };
        return (
            last,
            format!("{reason}. Recorded {reading}"),
            Decision::Hold,
        );
    }
    if input.mode == Mode::OnChange && !independent {
        return (
            last,
            format!("Unconfirmed starting state. Recorded {reading}"),
            Decision::Hold,
        );
    }
    if cut.event - lower_bound(latest) > input.max_age {
        return (
            last,
            format!("Stale or age uncertain. Last recorded {reading}"),
            Decision::Hold,
        );
    }
    let decision = if latest.state == Some(State::Down) {
        Decision::Block
    } else {
        Decision::Clear
    };
    let latest_end = rows
        .iter()
        .filter(|(_, r)| r.state == latest.state)
        .map(|(_, r)| upper_bound(r))
        .max()
        .unwrap_or_else(|| upper_bound(latest));
    let suffix = if latest_end > upper_bound(latest) {
        format!(". A matching reading may be as late as {latest_end} s")
    } else {
        String::new()
    };
    (last, format!("Fresh {reading}{suffix}"), decision)
}

pub(super) struct Replay<'a> {
    pub receipts: Records<'a, Row>,
    pub alarm_receipts: Records<'a, Alarm>,
    pub rows: Records<'a, Row>,
    pub alarms: Records<'a, Alarm>,
    pub notes: Notes,
    pub groups: Vec<Group>,
    pub measured_zeros: usize,
    pub samples: TickCoverage,
    pub pulses: TickCoverage,
    pub failures: Records<'a, Row>,
    pub failure_witnesses: Records<'a, Row>,
    pub last: Option<Receipt<'a, Row>>,
    pub current: String,
    pub current_decision: Decision,
    pub partial: bool,
}

impl<'a> Replay<'a> {
    pub fn at(input: &'a Input, cut: Cut) -> Self {
        let mut notes = Notes::new();
        let (receipts, mut rows, disputed_ids) = screen(input, cut, &input.rows, &mut notes);
        let (alarm_receipts, alarms, _) = screen(input, cut, &input.alarms, &mut notes);
        rows.sort_by_key(row_order);
        // A settled receipt with ambiguous source timing can challenge its
        // own slot. A merely nominal arrival has no such authority yet.
        let claims = receipts
            .iter()
            .copied()
            .filter(|(_, row)| row.settled(input, cut))
            .collect();
        resolve_slots(&mut rows, &claims, &disputed_ids, &mut notes);
        let disputed_counters = resolve_simultaneous(&mut rows, &claims, &mut notes);
        rows.retain(|&(index, row)| {
            if row.kind.measured() && row.state.is_none() && row.counter.is_none() {
                notes.entry(Issue::Empty).or_default().record((index, row));
                return false;
            }
            true
        });
        let admitted = rows.iter().map(|(i, _)| *i).collect::<BTreeSet<_>>();
        // A cut-visible marker can limit continuity without establishing an
        // epoch. Future deliveries and provably disjoint sources were screened
        // out. Only admitted rows may separate sequence slots or reset them.
        let possible_restarts = receipts
            .iter()
            .copied()
            .filter(|(_, r)| r.kind == Kind::Restart)
            .collect::<Vec<_>>();
        // Both the independent baseline and heartbeat must follow the latest
        // possible restart. Prefer a confirmed witness at an equal endpoint.
        let restart = possible_restarts
            .iter()
            .copied()
            .max_by_key(|(i, r)| (upper_bound(r), admitted.contains(i)));
        let failure_witnesses = rows
            .iter()
            .copied()
            .filter(|(_, r)| r.state == Some(State::Down))
            .collect();
        collapse_receipts(&mut rows);
        check_profile(input, cut, &rows, restart, &mut notes);
        check_delivery(
            input,
            &rows,
            &possible_restarts,
            &disputed_counters,
            &mut notes,
        );
        let measured_zeros = rows
            .iter()
            .filter(|(i, row)| row.counter == Some(0) && !disputed_counters.contains(i))
            .count();
        let (last, current, current_decision) =
            current(input, cut, &rows, restart, &admitted, &mut notes);
        let samples = TickCoverage::check(input, cut, &rows, Kind::Sample, input.sample_period);
        let pulses =
            TickCoverage::check(input, cut, &rows, Kind::Heartbeat, input.heartbeat_period);
        let failures = rows
            .iter()
            .copied()
            .filter(|(_, r)| r.state == Some(State::Down))
            .collect();
        let groups = correlate(&alarms);
        let partial = notes.keys().any(|issue| issue.decision() == Decision::Hold)
            || !samples.complete()
            || !pulses.complete();
        Self {
            receipts,
            alarm_receipts,
            rows,
            alarms,
            notes,
            groups,
            measured_zeros,
            samples,
            pulses,
            failures,
            failure_witnesses,
            last,
            current,
            current_decision,
            partial,
        }
    }

    pub fn history(&self) -> &'static str {
        if self.partial {
            "partial"
        } else {
            "covered for declared obligations"
        }
    }

    pub fn decision(&self) -> Decision {
        if !self.failures.is_empty() {
            Decision::Block
        } else if self.partial || self.current_decision != Decision::Clear {
            Decision::Hold
        } else {
            Decision::Clear
        }
    }

    pub fn summary(&self, cut: Cut) -> String {
        let failures = match self.failures.as_slice() {
            [] => "No observed down readings".to_owned(),
            [(_, row)] => format!(
                "Observed down {} from {}",
                row.observation_time(),
                super::reading_label(&row.id)
            ),
            many => format!("{} down readings", many.len()),
        };
        let groups = if self.groups.len() == 1 {
            "One alarm group".to_owned()
        } else {
            format!("{} alarm groups", self.groups.len())
        };
        format!(
            "{:?} at event {} with evidence known through {}. {failures}. {}. History is {}. {}. {}. {groups}. Cause unknown.",
            self.decision(),
            cut.event,
            cut.known,
            self.current,
            self.history(),
            self.samples.summary("sample"),
            self.pulses.summary("heartbeat")
        )
    }
}
