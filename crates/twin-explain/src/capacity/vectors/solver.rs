use super::*;
use std::collections::BTreeMap;

pub(super) fn demands(i: &Input) -> Vec<Membership> {
    let mut by_key = BTreeMap::new();
    let mut groups: Vec<Membership> = vec![];
    for (n, r) in i.requests.iter().enumerate() {
        let key = (&r.tenant, &r.id);
        let idx = *by_key.entry(key).or_insert_with(|| {
            groups.push(Membership {
                sources: vec![],
                consistent: true,
            });
            groups.len() - 1
        });
        let group = &mut groups[idx];
        if let Some(&first) = group.sources.first() {
            let prior = &i.requests[first];
            // The dispatch binds physical supply. The separate grant question
            // may name a different resource without changing joint demand.
            group.consistent &= r.amount == prior.amount
                && same_times(r, prior)
                && r.release_verified == prior.release_verified;
        }
        group.sources.push(n);
    }
    groups
}

struct Timing {
    scheduled: Vec<Interval>,
    intervals: Vec<Interval>,
    retained: Vec<usize>,
    overlaps: Vec<[usize; 2]>,
}

fn timings(i: &Input, demands: &[Membership]) -> Result<Vec<Timing>> {
    let mut alternatives = vec![i.requests.iter().map(|r| r.interval).collect::<Vec<_>>()];
    for group in demands.iter().filter(|d| d.consistent) {
        let r = &i.requests[group.sources[0]];
        for choice in &mut alternatives {
            for &j in &group.sources {
                choice[j] = r.interval;
            }
        }
        if let Some(alt) = r.alternate_interval.filter(|t| *t != r.interval) {
            ensure!(alternatives.len() <= MAX_WORLDS / 2, "timing world limit");
            for n in 0..alternatives.len() {
                let mut choice = alternatives[n].clone();
                for &j in &group.sources {
                    choice[j] = alt;
                }
                alternatives.push(choice);
            }
        }
    }
    let mut result = vec![];
    for mut intervals in alternatives {
        let scheduled = intervals.clone();
        // At a fixed dispatch, occupancy is monotone in a release delay. Only
        // demand starts can raise the peak. The two endpoints bound every
        // intermediate release schedule for both quantifiers. Eligibility is
        // tested on the requested interval, not on an inferred release instant.
        let latest_start = intervals
            .iter()
            .map(|t| t.start)
            .max()
            .context("empty demand")?;
        let mut retained = vec![];
        loop {
            let mut overlaps = vec![];
            for (j, group) in demands.iter().enumerate().filter(|(_, g)| g.consistent) {
                let a = group.sources[0];
                for other in demands[..j].iter().filter(|g| g.consistent) {
                    let b = other.sources[0];
                    if intervals[a].start < intervals[b].end
                        && intervals[b].start < intervals[a].end
                    {
                        overlaps.push([b, a]);
                    }
                }
            }
            ensure!(result.len() < MAX_WORLDS, "timing world limit");
            result.push(Timing {
                scheduled: scheduled.clone(),
                intervals: intervals.clone(),
                retained: retained.clone(),
                overlaps,
            });
            if !retained.is_empty() {
                break;
            }
            for (n, t) in intervals.iter_mut().enumerate() {
                if !i.requests[n].release_verified && t.end <= latest_start {
                    // All valid half-open starts are below u32::MAX.
                    t.end = latest_start + 1;
                    retained.push(n);
                }
            }
            if retained.is_empty() {
                break;
            }
        }
    }
    Ok(result)
}

/// A stable witness for the earliest maximum. At equal times, releases take
/// effect before new reservations. The inputs are first-report positions.
pub(super) fn peak(reservations: &[(usize, Interval, u32)]) -> (u64, Option<u32>, Vec<usize>) {
    let mut highest = 0;
    let mut at = None;
    for (_, t, _) in reservations {
        let total: u64 = reservations
            .iter()
            .filter(|(_, r, _)| r.start <= t.start && t.start < r.end)
            .map(|(_, _, amount)| u64::from(*amount))
            .sum();
        if total > highest || (total == highest && at.is_none_or(|time| t.start < time)) {
            highest = total;
            at = Some(t.start);
        }
    }
    let contributors = reservations
        .iter()
        .filter(|(_, t, _)| at.is_some_and(|a| t.start <= a && a < t.end))
        .map(|(n, _, _)| *n)
        .collect();
    (highest, at, contributors)
}

struct Domain<'a> {
    input: &'a Input,
    groups: &'a [Membership],
    timing: &'a Timing,
    servers: &'a [Supply],
    aliases: BTreeMap<&'a str, Vec<usize>>,
    authoritative: bool,
}

impl Domain<'_> {
    fn check(&self, positions: &[Position]) -> Selection {
        let i = self.input;
        let physical = |n: usize| match positions[n] {
            Position::Server(alias) => Some(self.servers[alias].physical_id.as_str()),
            Position::Reject => None,
        };
        let rejected: Vec<_> = positions
            .iter()
            .enumerate()
            .filter_map(|(n, choice)| (*choice == Position::Reject).then_some(n))
            .collect();
        // Repeated reports of one subject cannot simultaneously establish
        // opposite admission outcomes. A different rejected subject still wins.
        let delivery = if rejected.is_empty() {
            Clear
        } else if self
            .groups
            .iter()
            .any(|g| g.sources.iter().all(|&n| positions[n] == Position::Reject))
        {
            Block
        } else {
            Hold
        };
        let mut reasons = BTreeSet::new();
        if delivery == Block {
            reasons.insert("delivery_rejected");
        }
        let mut unresolved = BTreeSet::new();
        let mut disputed_supplies = BTreeSet::new();
        let mut outside = BTreeSet::new();
        let mut loads = vec![];
        let mut resolved = vec![];
        for group in self.groups {
            let first = group.sources[0];
            if !group.consistent
                || !group
                    .sources
                    .iter()
                    .all(|&n| physical(n) == physical(first))
            {
                unresolved.extend(group.sources.iter().copied());
                disputed_supplies.extend(group.sources.iter().filter_map(|&n| physical(n)));
                reasons.insert(if group.consistent {
                    "conflicting_duplicate_selection"
                } else {
                    "conflicting_demand_evidence"
                });
            } else if let Some(id) = physical(first) {
                resolved.push((group, id));
            }
        }
        let mut checks = vec![];
        for (&id, aliases) in &self.aliases {
            let s = &self.servers[aliases[0]];
            let consistent = aliases.iter().all(|&n| &self.servers[n] == s);
            let usable =
                (self.authoritative && consistent).then(|| u64::from(s.capacity - s.reserve));
            let mut reservations = vec![];
            for &(group, assigned) in &resolved {
                if assigned != id {
                    continue;
                }
                let first = group.sources[0];
                let r = &i.requests[first];
                let effective = self.timing.intervals[first];
                reservations.push((first, effective, r.amount));
                if usable.is_none() {
                    unresolved.extend(group.sources.iter().copied());
                    reasons.insert(if self.authoritative {
                        "conflicting_supply_evidence"
                    } else {
                        "stale_generation"
                    });
                    continue;
                }
                if !s.eligible.covers(self.timing.scheduled[first]) {
                    outside.extend(group.sources.iter().copied());
                    reasons.insert("outside_supply_window");
                }
            }
            let (peak, peak_at, contributors) = peak(&reservations);
            let decision = match usable {
                Some(limit) if peak > limit => {
                    reasons.insert("capacity_exceeded");
                    Block
                }
                _ if disputed_supplies.contains(id) => Hold,
                _ if reservations.is_empty() => Clear,
                None => Hold,
                _ if !i.aggregate_complete => Hold,
                _ => Clear,
            };
            checks.push(decision);
            loads.push(Load {
                physical_id: id.into(),
                aliases: aliases.clone(),
                usable,
                peak,
                peak_at,
                contributors,
                within_capacity: decision.into(),
            });
        }
        if !outside.is_empty() {
            checks.push(Block);
        }
        if !unresolved.is_empty() {
            checks.push(Hold);
        }
        if !i.aggregate_complete {
            reasons.insert("aggregate_incomplete");
            checks.push(Hold);
        }
        let capacity = Verdict::all(checks);
        Selection {
            positions: positions.to_vec(),
            rejected,
            outside_window: outside.into_iter().collect(),
            unresolved: unresolved.into_iter().collect(),
            loads,
            delivery: delivery.into(),
            capacity: capacity.into(),
            feasibility: Verdict::all([delivery, capacity]).into(),
            reasons: reasons.into_iter().map(str::to_owned).collect(),
        }
    }
}

impl From<Feasibility> for Verdict {
    fn from(f: Feasibility) -> Verdict {
        match f {
            Feasibility::Possible => Clear,
            Feasibility::Impossible => Block,
            Feasibility::Unresolved => Hold,
        }
    }
}

pub(super) fn enumerate(
    i: &Input,
    scope: &Scope,
    demands: &[Membership],
    evidence: &[SupplyEvidence],
) -> Result<Vec<VectorWorld>> {
    let timings = timings(i, demands)?;
    let supplies: Vec<_> = evidence
        .iter()
        .enumerate()
        .filter(|(n, s)| *n == 0 || matches!(s.status, SupplyUse::Admitted | SupplyUse::Historical))
        .collect();
    let cases = supplies.len() * timings.len();
    ensure!(
        cases * scope.implementations.len() <= MAX_WORLDS,
        "capacity world limit"
    );
    let choices: usize = scope
        .implementations
        .iter()
        .map(|s| s.permitted.len())
        .sum();
    ensure!(cases * choices <= MAX_CHECKS, "selection check limit");
    let mut result = vec![];
    for (evidence, supply) in supplies {
        let servers = &supply.snapshot.servers;
        let mut aliases = BTreeMap::<&str, Vec<usize>>::new();
        for (j, s) in servers.iter().enumerate() {
            aliases.entry(&s.physical_id).or_default().push(j);
        }
        for timing in &timings {
            let domain = Domain {
                input: i,
                groups: demands,
                timing,
                servers,
                aliases: aliases.clone(),
                authoritative: matches!(supply.status, SupplyUse::Admitted | SupplyUse::Historical),
            };
            for imp in &scope.implementations {
                // Preserve published order, including overloaded and rejected vectors.
                let selections: Vec<_> =
                    imp.permitted.iter().map(|row| domain.check(row)).collect();
                let values = || {
                    selections
                        .iter()
                        .map(|s| Verdict::from(s.feasibility))
                        .chain((!imp.complete).then_some(Hold))
                };
                let universal =
                    (scope.objective == Objective::Compliance).then(|| Verdict::all(values()));
                let existence = if selections.is_empty() && imp.complete {
                    Block
                } else {
                    quantify(values(), false)
                };
                result.push(VectorWorld {
                    implementation: imp.id.clone(),
                    evidence,
                    scheduled: timing.scheduled.clone(),
                    intervals: timing.intervals.clone(),
                    retained: timing.retained.clone(),
                    overlaps: timing.overlaps.clone(),
                    selections,
                    complete: imp.complete,
                    universal,
                    feasibility: existence.into(),
                });
            }
        }
    }
    Ok(result)
}

pub(super) fn possibility(imp: &Implementation, worlds: &[VectorWorld]) -> Possibility {
    // The actor chooses a whole vector before seeing the admissible completion.
    // Search the intersection of witnesses, never a union of independent slots.
    let mut frontier = BTreeSet::new();
    let mut witness = None;
    let mut unknown = false;
    for (n, vector) in imp.permitted.iter().enumerate() {
        let status = Verdict::all(worlds.iter().map(|w| w.selections[n].feasibility.into()));
        if status == Clear {
            witness = Some(vector.clone());
            break;
        }
        if status == Hold {
            unknown = true;
            for w in worlds
                .iter()
                .filter(|w| w.selections[n].feasibility == Feasibility::Unresolved)
            {
                frontier.extend(w.selections[n].reasons.iter().cloned());
            }
        }
    }
    let status = if witness.is_some() {
        frontier.clear();
        Feasibility::Possible
    } else if unknown || !imp.complete || worlds.is_empty() {
        if !imp.complete {
            frontier.insert("selector_incomplete".into());
        }
        Feasibility::Unresolved
    } else {
        Feasibility::Impossible
    };
    Possibility {
        status,
        witness,
        frontier: frontier.into_iter().collect(),
    }
}
