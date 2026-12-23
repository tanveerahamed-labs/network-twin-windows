use super::*;
use crate::valid_id;
use anyhow::ensure;
use std::collections::BTreeSet;

const MAX_TICK: i16 = 12;
const MAX_GATES: usize = 6;
const MAX_FAMILIES: usize = 8;
const MAX_UPDATES: usize = 8;
const MAX_BOUNDARY: usize = 8;
const MAX_DELAY: i16 = 24;
const NODE_LIMIT: usize = 32_768;
const HISTORY_LIMIT: usize = 262_144;

fn ids<'a>(values: impl Iterator<Item = &'a str>) -> bool {
    let mut seen = BTreeSet::new();
    values.into_iter().all(|id| valid_id(id) && seen.insert(id))
}

fn validate_update(input: &Input, u: &Update) -> Result<()> {
    ensure!(valid_id(&u.id), "Invalid effective update ID");
    ensure!(
        1 <= u.earliest && u.earliest <= u.latest && u.latest <= input.horizon,
        "Update window must lie inside the declared interval"
    );
    ensure!(
        (1..=input.initial.len()).contains(&u.writes.len())
            && ids(u.writes.iter().map(|w| w.gate.as_str()))
            && u.writes
                .iter()
                .all(|w| input.initial.iter().any(|r| r.gate == w.gate)),
        "Each effective write needs a distinct gate in the declared chain"
    );
    ensure!(
        u.after.len() <= MAX_UPDATES && ids(u.after.iter().map(String::as_str)),
        "Predecessors must have distinct valid IDs"
    );
    Ok(())
}

fn validate(input: &Input) -> Result<()> {
    ensure!(
        valid_id(&input.subject) && valid_id(&input.revision),
        "A symbolic subject and revision are required"
    );
    ensure!(
        (1..=MAX_TICK).contains(&input.horizon),
        "Horizon must be 1 to {MAX_TICK} ticks"
    );
    ensure!(
        (1..=MAX_GATES).contains(&input.initial.len())
            && input.terminal.len() == input.initial.len()
            && ids(input.initial.iter().map(|r| r.gate.as_str()))
            && input
                .initial
                .iter()
                .zip(&input.terminal)
                .all(|(a, b)| a.gate == b.gate),
        "Both checkpoints need the same ordered chain of 1 to {MAX_GATES} distinct gates"
    );
    ensure!(
        input.families.len() <= MAX_FAMILIES && ids(input.families.iter().map(|f| f.id.as_str())),
        "Expected at most {MAX_FAMILIES} distinct families"
    );
    for f in &input.families {
        ensure!(
            f.updates.len() <= MAX_UPDATES
                && f.atomic.len() <= MAX_UPDATES
                && ids(f.updates.iter().map(|u| u.id.as_str()))
                && ids(f.atomic.iter().map(|a| a.update.id.as_str())),
            "Expected at most {MAX_UPDATES} distinct updates and atomic records per family"
        );
        for u in &f.updates {
            validate_update(input, u)?;
            ensure!(
                u.after
                    .iter()
                    .all(|id| f.updates.iter().any(|v| &v.id == id)),
                "Unknown predecessor in family {}",
                f.id
            );
        }
        for a in &f.atomic {
            ensure!(
                valid_id(&a.subject) && valid_id(&a.family) && valid_id(&a.revision),
                "An atomic record needs valid scope identifiers"
            );
            validate_update(input, &a.update)?;
        }
    }
    if let Some(delays) = &input.traffic.delays {
        ensure!(
            delays.len() + 1 == input.initial.len()
                && delays
                    .iter()
                    .all(|d| 1 <= d.min && d.min <= d.max && d.max <= MAX_DELAY),
            "Supply one bounded positive integer delay per adjacent pair"
        );
    }
    if let Some(boundary) = &input.traffic.boundary {
        ensure!(
            boundary.len() <= MAX_BOUNDARY,
            "Too many boundary alternatives"
        );
        for (index, prefix) in boundary.iter().enumerate() {
            ensure!(
                !prefix.is_empty()
                    && !boundary[..index].contains(prefix)
                    && prefix.len() < input.initial.len()
                    && prefix
                        .iter()
                        .zip(&input.initial)
                        .all(|(p, r)| p.gate == r.gate && (-MAX_DELAY..0).contains(&p.tick))
                    && prefix.windows(2).all(|p| p[0].tick < p[1].tick),
                "A boundary packet needs a strict gate prefix before tick zero"
            );
            if let Some(delays) = &input.traffic.delays {
                ensure!(
                    prefix
                        .windows(2)
                        .zip(delays)
                        .all(|(p, d)| (d.min..=d.max).contains(&(p[1].tick - p[0].tick)))
                        && prefix[prefix.len() - 1].tick + delays[prefix.len() - 1].max >= 0,
                    "Boundary prefix conflicts with the delay evidence"
                );
            }
        }
    }
    Ok(())
}

fn atomic_matches(input: &Input, f: &Family) -> bool {
    f.atomic.iter().all(|a| {
        a.subject == input.subject
            && a.revision == input.revision
            && a.family == f.id
            && f.updates.contains(&a.update)
    }) && f
        .updates
        .iter()
        .all(|u| u.writes.len() == 1 || f.atomic.iter().any(|a| a.update == *u))
}

// Each bit represents one symbolic gate in traversal order.
fn mask(rules: &[Rule]) -> u8 {
    rules
        .iter()
        .enumerate()
        .fold(0, |m, (i, r)| m | (u8::from(r.permit) << i))
}

fn all_open(input: &Input) -> u8 {
    (1 << input.initial.len()) - 1
}

fn checkpoint(input: &Input, rules: &[Rule]) -> Verdict {
    if mask(rules) == all_open(input) {
        Verdict::Block
    } else {
        Verdict::Clear
    }
}

#[derive(Clone, Copy)]
struct Change {
    predecessors: u8,
    set: u8,
    clear: u8,
}

fn changes(input: &Input, f: &Family) -> Vec<Change> {
    f.updates
        .iter()
        .map(|u| {
            let mut change = Change {
                predecessors: 0,
                set: 0,
                clear: 0,
            };
            for (i, v) in f.updates.iter().enumerate() {
                if u.after.contains(&v.id) {
                    change.predecessors |= 1 << i;
                }
            }
            for (i, r) in input.initial.iter().enumerate() {
                if let Some(w) = u.writes.iter().find(|w| w.gate == r.gate) {
                    if w.permit {
                        change.set |= 1 << i;
                    } else {
                        change.clear |= 1 << i;
                    }
                }
            }
            change
        })
        .collect()
}

#[derive(Clone)]
struct Schedule {
    family: usize,
    // Compact per-tick snapshots keep all complete branches within the search cap.
    permits: [u8; MAX_TICK as usize + 1],
    events: [Option<u8>; MAX_TICK as usize + 1],
}

impl Schedule {
    fn timeline(&self, input: &Input) -> Vec<Step> {
        let f = &input.families[self.family];
        (0..=input.horizon as usize)
            .map(|t| {
                let u = self.events[t].map(|i| &f.updates[i as usize]);
                Step {
                    family: f.id.clone(),
                    tick: t as i16,
                    event: u.map_or_else(
                        || {
                            if t == 0 {
                                "initial".into()
                            } else {
                                "unchanged".into()
                            }
                        },
                        |u| u.id.clone(),
                    ),
                    effect: u.map(|u| u.kind),
                    permits: input
                        .initial
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| self.permits[t] & (1 << i) != 0)
                        .map(|(_, r)| r.gate.clone())
                        .collect(),
                    isolated: self.permits[t] != all_open(input),
                }
            })
            .collect()
    }
}

#[derive(Default)]
struct Search {
    coverage: Coverage,
    runs: Vec<Schedule>,
    witness: Option<Witness>,
    selected: usize,
}

impl Search {
    fn gap(&mut self, message: impl Into<String>) {
        let message = message.into();
        if !self.coverage.gaps.contains(&message) {
            self.coverage.gaps.push(message);
        }
    }

    // Only a complete extension matching the closing checkpoint can witness
    // a violation. A permissive prefix can still lead to an impossible order.
    fn admit(&mut self, input: &Input, run: &Schedule) {
        let family = &input.families[run.family].id;
        let end = input.horizon as usize;
        if run.permits[end] != mask(&input.terminal) {
            self.gap(format!("{family} conflicts with the closing checkpoint"));
            return;
        }
        self.coverage.schedules += 1;

        let first_open = run.permits[..=end]
            .iter()
            .position(|m| *m == all_open(input));
        self.coverage.cuts += first_open.unwrap_or(end) + 1;
        if let Some(tick) = first_open {
            self.selected = self.runs.len();
            self.witness = Some(Witness {
                kind: Violation::StaticCut,
                family: Some(family.clone()),
                tick: tick as i16,
                passages: vec![],
            });
        }

        self.runs.push(run.clone());
    }

    fn schedules(&mut self, input: &Input) {
        if !input.exhaustive {
            self.gap("The family list is incomplete");
        }
        if input.families.is_empty() {
            self.gap("No intermediate evidence was supplied");
        }
        // A stack per family lets a short, conclusive history survive an
        // unrelated combinatorial family without raising the global bound.
        let mut families: Vec<_> = input.families.iter().enumerate().collect();
        families.sort_by_key(|(_, f)| &f.id);
        let mut searches = Vec::new();
        for (i, f) in families {
            if f.basis == Basis::Guessed {
                self.gap(format!("{} is a guessed order or timing model", f.id));
                continue;
            }
            if f.updates.is_empty() {
                self.gap(format!("{} supplies no effective updates", f.id));
                continue;
            }
            if !atomic_matches(input, f) {
                self.gap(format!("{} lacks matching atomic scope or revision", f.id));
                continue;
            }
            let run = Schedule {
                family: i,
                permits: [mask(&input.initial); MAX_TICK as usize + 1],
                events: [None; MAX_TICK as usize + 1],
            };
            let mut order: Vec<_> = (0..f.updates.len()).collect();
            order.sort_by_key(|u| &f.updates[*u].id);
            searches.push((i, changes(input, f), order, vec![(run, 1_i16, 0_u8)], false));
        }
        while searches.iter().any(|(_, _, _, stack, _)| !stack.is_empty()) {
            for (index, edits, order, stack, admitted) in &mut searches {
                let Some((mut run, tick, done)) = stack.pop() else {
                    continue;
                };
                if self.coverage.search_nodes >= NODE_LIMIT {
                    self.gap("Schedule search budget exhausted");
                    return;
                }
                self.coverage.search_nodes += 1;
                let f = &input.families[*index];
                let remaining = f.updates.len() - done.count_ones() as usize;
                let slots = (input.horizon + 1 - tick) as usize;
                if slots == 0 && remaining == 0 {
                    let before = self.runs.len();
                    self.admit(input, &run);
                    if !*admitted && self.runs.len() > before {
                        self.coverage.families += 1;
                        *admitted = true;
                    }
                    if self.witness.is_some() {
                        return;
                    }
                } else if slots > 0 && remaining <= slots {
                    let t = tick as usize;
                    let previous = run.permits[t - 1];
                    if remaining < slots {
                        run.permits[t] = previous;
                        run.events[t] = None;
                        stack.push((run.clone(), tick + 1, done));
                    }
                    for &i in order.iter().rev() {
                        let u = &f.updates[i];
                        let change = edits[i];
                        if done & (1 << i) != 0
                            || change.predecessors & !done != 0
                            || !(u.earliest..=u.latest).contains(&tick)
                        {
                            continue;
                        }
                        run.permits[t] = (previous & !change.clear) | change.set;
                        run.events[t] = Some(i as u8);
                        stack.push((run.clone(), tick + 1, done | (1 << i)));
                    }
                }
                if stack.is_empty() && !*admitted {
                    self.gap(format!("{} has no feasible complete schedule", f.id));
                }
            }
        }
        self.coverage.schedules_exhausted = !self.runs.is_empty() && self.coverage.gaps.is_empty();
    }
}

// Enumerate only complete timing opportunities in the protected interval.
// Positive delays, at most six gates and thirteen ticks bound this expansion.
// Negative ticks can only come from a supplied boundary prefix.
fn arrivals(delays: &[Delay], end: i16, path: &mut Vec<i16>, out: &mut Vec<Vec<i16>>) {
    if path.len() == delays.len() + 1 {
        out.push(path.clone());
        return;
    }
    let (lo, hi) = match path.last() {
        None => (0, end),
        Some(previous) => {
            let d = &delays[path.len() - 1];
            (0.max(previous + d.min), end.min(previous + d.max))
        }
    };
    for tick in lo..=hi {
        path.push(tick);
        arrivals(delays, end, path, out);
        path.pop();
    }
}

impl Search {
    fn histories(&mut self, input: &Input) -> Verdict {
        if input.traffic.boundary.is_none() {
            self.gap("Boundary occupancy is unknown");
        }
        let Some(delays) = &input.traffic.delays else {
            self.gap("Inter-gate timing is unknown");
            return Verdict::Hold;
        };
        if self.runs.is_empty() {
            return Verdict::Hold;
        }
        let mut paths = vec![];
        arrivals(delays, input.horizon, &mut vec![], &mut paths);
        if let Some(boundary) = &input.traffic.boundary {
            for prefix in boundary {
                let mut path = prefix.iter().map(|p| p.tick).collect();
                arrivals(delays, input.horizon, &mut path, &mut paths);
            }
        }
        if paths.is_empty() {
            self.gap("No complete passage opportunity lies in the interval");
            return Verdict::Hold;
        }
        // Test one complete schedule per family before the next round.
        // This also protects the timing budget when schedule counts differ.
        let mut rounds = [0usize; MAX_FAMILIES];
        let mut traversal = Vec::with_capacity(self.runs.len());
        for (index, run) in self.runs.iter().enumerate() {
            let rank = &mut rounds[run.family];
            traversal.push((*rank, &input.families[run.family].id, index));
            *rank += 1;
        }
        traversal.sort_unstable();
        for (_, _, index) in traversal {
            let run = &self.runs[index];
            for path in &paths {
                if self.coverage.histories >= HISTORY_LIMIT {
                    self.gap("Timed history search budget exhausted");
                    return Verdict::Hold;
                }
                self.coverage.histories += 1;
                if path
                    .iter()
                    .enumerate()
                    .all(|(i, t)| *t < 0 || run.permits[*t as usize] & (1 << i) != 0)
                {
                    self.selected = index;
                    self.witness = Some(Witness {
                        kind: if path[0] < 0 {
                            Violation::BoundaryInFlight
                        } else {
                            Violation::InFlight
                        },
                        family: Some(input.families[run.family].id.clone()),
                        tick: path[path.len() - 1],
                        passages: input
                            .initial
                            .iter()
                            .zip(path)
                            .map(|(r, t)| Passage {
                                gate: r.gate.clone(),
                                tick: *t,
                            })
                            .collect(),
                    });
                    return Verdict::Block;
                }
            }
        }
        self.coverage.histories_exhausted =
            self.coverage.schedules_exhausted && self.coverage.gaps.is_empty();
        if self.coverage.histories_exhausted {
            Verdict::Clear
        } else {
            Verdict::Hold
        }
    }

    fn review(&mut self, input: &Input, initial: Verdict, terminal: Verdict) -> (Verdict, Verdict) {
        if initial == Verdict::Block || terminal == Verdict::Block {
            self.witness = Some(Witness {
                kind: Violation::Checkpoint,
                family: None,
                tick: if initial == Verdict::Block {
                    0
                } else {
                    input.horizon
                },
                passages: vec![],
            });
            return (Verdict::Block, Verdict::Hold);
        }
        self.schedules(input);
        if self.witness.is_some() {
            return (Verdict::Block, Verdict::Hold);
        }
        let cuts = if self.coverage.schedules_exhausted {
            Verdict::Clear
        } else {
            Verdict::Hold
        };
        (cuts, self.histories(input))
    }
}

fn endpoint(input: &Input, stage: &str, rules: &[Rule], verdict: Verdict) -> Finding {
    let mut witnesses = vec![format!("Revision {}", input.revision)];
    witnesses.extend(
        rules
            .iter()
            .map(|r| format!("{} {}", r.gate, if r.permit { "permits" } else { "denies" })),
    );
    let (reason, next) = if verdict == Verdict::Clear {
        (
            "At least one gate denies the subject at this checkpoint.",
            "Keep this checkpoint separate from the interval review.",
        )
    } else {
        (
            "Every gate permits the subject at this checkpoint.",
            "Review the failed checkpoint independently of subsequent restoration.",
        )
    };
    Finding::new(
        format!("transition-{stage}-{}", input.subject),
        &input.subject,
        stage,
        verdict,
        reason,
        witnesses,
        next,
    )
}

fn interval(input: &Input, review: &Search, verdict: Verdict) -> Finding {
    let coverage = &review.coverage;
    let mut witnesses = coverage.gaps.clone();
    witnesses.push(format!(
        "Revision {} covers ticks 0 through {}",
        input.revision, input.horizon
    ));
    witnesses.push(format!(
        "{} schedules, {} cuts, {} timed attempts checked",
        coverage.schedules, coverage.cuts, coverage.histories
    ));
    let (reason, next) = match &review.witness {
        Some(w) => {
            if let Some(family) = &w.family {
                witnesses.push(format!("Admitted family {family}"));
            }
            witnesses.push(format!("Violation at tick {}", w.tick));
            witnesses.extend(
                w.passages
                    .iter()
                    .map(|p| format!("{} permits at tick {}", p.gate, p.tick)),
            );
            let reason = match w.kind {
                Violation::Checkpoint => "A verified checkpoint breaks mandatory isolation.",
                Violation::StaticCut => {
                    "An admissible intermediate cut permits the protected subject."
                }
                Violation::InFlight => "An admissible packet crosses the gates at different ticks.",
                Violation::BoundaryInFlight => {
                    "An admitted boundary packet can finish crossing after the change."
                }
            };
            (
                reason,
                "Inspect the witness timeline. Actual delivery requires an independent observation.",
            )
        }
        None if verdict == Verdict::Clear => (
            "Every admitted cut and timed passage maintains isolation within the interval.",
            "Recheck the interval if the family, timing or boundary evidence changes.",
        ),
        None => (
            "The available histories cannot establish the continuous guarantee.",
            "Resolve the listed coverage gaps and repeat the interval review.",
        ),
    };
    Finding::new(
        format!("transition-continuous-{}", input.subject),
        &input.subject,
        "continuous",
        verdict,
        reason,
        witnesses,
        next,
    )
}

/// Review only the supplied finite model. A Block refutes a universal
/// guarantee. It never certifies that a particular event took place.
pub fn evaluate(input: &Input) -> Result<Report> {
    validate(input)?;
    let initial = checkpoint(input, &input.initial);
    let terminal = checkpoint(input, &input.terminal);
    let checkpoints = Verdict::all([initial, terminal]);
    let mut review = Search::default();
    let (static_cuts, in_flight) = review.review(input, initial, terminal);
    let continuous = Verdict::all([static_cuts, in_flight]);
    let mut findings = vec![
        endpoint(input, "initial", &input.initial, initial),
        endpoint(input, "terminal", &input.terminal, terminal),
    ];
    let decision = match input.requirement {
        Requirement::Checkpoints => checkpoints,
        Requirement::Continuous => {
            findings.push(interval(input, &review, continuous));
            continuous
        }
    };
    Ok(Report {
        subject: input.subject.clone(),
        revision: input.revision.clone(),
        requirement: input.requirement,
        decision,
        findings,
        initial,
        terminal,
        checkpoints,
        static_cuts,
        in_flight,
        continuous,
        actual_delivery: Verdict::Hold,
        timeline: review
            .runs
            .get(review.selected)
            .map(|run| run.timeline(input))
            .unwrap_or_default(),
        coverage: review.coverage,
        witness: review.witness,
    })
}
