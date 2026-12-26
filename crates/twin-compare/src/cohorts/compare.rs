use super::*;

// The common predicate uses the original requirement. The independently
// resolved rule and its result remain visible in each cell.
fn against(observation: &Observation, policy: &Policy) -> Verdict {
    observation.checked(|trace| {
        let enforcement = match policy {
            Policy::Applied { required, .. } if trace.outcome.supported() => {
                if Some(*required) == trace.decisive {
                    Verdict::Clear
                } else {
                    Verdict::Block
                }
            }
            _ => Verdict::Hold,
        };
        Verdict::all([trace.behavior, enforcement])
    })
}

fn unresolved(o: &Observation) -> bool {
    o.selection_uncertain || o.source_disagreement || !o.trace.outcome.supported()
}

fn different_outcome(x: &Observation, y: &Observation) -> bool {
    x.traces().all(|before| {
        before.outcome.supported()
            && y.traces()
                .all(|after| after.outcome.supported() && before.outcome != after.outcome)
    })
}

fn first_change(a: &Trace, b: &Trace) -> Option<usize> {
    let material = |s: &StepProof| (s.control, s.name.clone(), s.action.clone());
    a.steps
        .iter()
        .zip(&b.steps)
        .position(|(x, y)| material(x) != material(y))
        .or_else(|| (a.steps.len() != b.steps.len()).then_some(a.steps.len().min(b.steps.len())))
        .or_else(|| {
            (a.outcome != b.outcome).then_some(a.steps.len().min(b.steps.len()).saturating_sub(1))
        })
}

fn update_bounds(b: &mut Bounds, key: &Subject, results: &[Verdict]) {
    if results.iter().all(|r| *r == Verdict::Clear) {
        b.lower.push(key.clone());
    }
    if results.iter().any(|r| *r != Verdict::Block) {
        b.upper.push(key.clone());
    }
}

fn update_delta(d: &mut Delta, key: &Subject, a: &[Verdict], b: &[Verdict]) {
    if a.iter().all(|v| *v == Verdict::Clear) && b.iter().all(|v| *v == Verdict::Block) {
        d.definite.push(key.clone());
    }
    if a.iter().any(|v| *v != Verdict::Block) && b.iter().any(|v| *v != Verdict::Clear) {
        d.investigate.push(key.clone());
    }
}

fn keys(a: &Cell, b: &Cell, q: &Question) -> BTreeSet<Subject> {
    a.population
        .upper
        .iter()
        .chain(&b.population.upper)
        .chain(&q.pinned)
        .cloned()
        .collect()
}

pub(super) fn axis(q: &Question, axis: Axis, a: &Cell, b: &Cell) -> Comparison {
    let (from, to) = match axis {
        Axis::CaptureOne => ("A1", "B1"),
        Axis::CaptureTwo => ("A2", "B2"),
        Axis::ReinterpretA => ("A1", "A2"),
        Axis::ReinterpretB => ("B1", "B2"),
    };
    let complete = a.coverage.complete() && b.coverage.complete();
    let mut result = Comparison {
        axis,
        from: from.into(),
        to: to.into(),
        complete,
        policy_changed: !a.same_policy(b),
        passing_before: Bounds {
            open: !complete,
            ..Bounds::default()
        },
        passing_after: Bounds {
            open: !complete,
            ..Bounds::default()
        },
        losses: Delta::default(),
        gains: Delta::default(),
        changes: vec![],
    };
    for key in keys(a, b, q) {
        let pinned = q.pinned.as_ref() == Some(&key);
        let mut prior = vec![];
        let mut later = vec![];
        let mut losses = vec![];
        let mut gains = vec![];
        for (wa, wb) in a.worlds.iter().zip(&b.worlds) {
            let assignment = wa.assignment;
            let before = wa.find(&key);
            let after = wb.find(&key);
            let original = before.is_some_and(|o| o.selected);
            let candidate = after.is_some_and(|o| o.selected);
            let uncertain = before.is_some_and(|o| o.selection_uncertain)
                || after.is_some_and(|o| o.selection_uncertain);
            let required = original || candidate || pinned;
            let interested = required || uncertain;
            let entered =
                candidate && !original && !uncertain && (before.is_some() || a.coverage.complete());
            let left =
                original && !candidate && !uncertain && (after.is_some() || b.coverage.complete());
            let unobservable = uncertain
                || (before.is_none() && !a.coverage.complete())
                || (after.is_none() && !b.coverage.complete());
            let lost_check = before.is_some_and(|o| o.trace.outcome.supported())
                && after.is_none_or(|o| o.traces().any(|t| !t.outcome.supported()));
            let source_disagreement = before.is_some_and(|o| o.source_disagreement)
                || after.is_some_and(|o| o.source_disagreement);
            let conflicting_rows = before
                .is_some_and(|o| o.trace.outcome == Outcome::ConflictingRows)
                || after.is_some_and(|o| o.trace.outcome == Outcome::ConflictingRows);
            let wrong_terminal = after.is_some_and(|o| o.trace.wrong_terminal);
            let newly_exposed = required
                && q.goal == Goal::Isolate
                && after.is_some_and(Observation::delivered)
                && (entered || before.is_some_and(|o| o.trace.outcome == Outcome::Denied));
            let mut changed_outcome = false;
            let mut changed_control = false;
            let mut first_changed_step = None;
            let mut first_changed_control = None;
            if let (Some(x), Some(y)) = (before, after) {
                let scoped = |o| {
                    if required {
                        against(o, &a.policy)
                    } else if uncertain {
                        Verdict::Hold
                    } else {
                        Verdict::Block
                    }
                };
                let av = scoped(x);
                let bv = scoped(y);
                // Bounds are over paired, scoped subjects only. A key outside
                // both populations in a world does not satisfy the predicate.
                prior.push(av);
                later.push(bv);
                if interested {
                    if av == Verdict::Clear && bv == Verdict::Block {
                        losses.push(assignment);
                    }
                    if av == Verdict::Block && bv == Verdict::Clear {
                        gains.push(assignment);
                    }
                    if unresolved(x) || unresolved(y) || av == Verdict::Hold || bv == Verdict::Hold
                    {
                        result.complete = false;
                    }
                    let supported = x.trace.outcome.supported() && y.trace.outcome.supported();
                    changed_outcome = required && different_outcome(x, y);
                    changed_control = required
                        && supported
                        && !source_disagreement
                        && (x.trace.decisive != y.trace.decisive
                            || x.trace.steps.last().map(|s| &s.name)
                                != y.trace.steps.last().map(|s| &s.name));
                    if !source_disagreement && !conflicting_rows {
                        first_changed_step = first_change(&x.trace, &y.trace);
                    }
                    first_changed_control = first_changed_step
                        .and_then(|n| y.trace.steps.get(n).or_else(|| x.trace.steps.get(n)))
                        .map(|s| s.control);
                }
            } else if interested {
                result.complete = false;
            }
            if interested
                && (entered
                    || left
                    || unobservable
                    || lost_check
                    || source_disagreement
                    || conflicting_rows
                    || wrong_terminal
                    || newly_exposed
                    || changed_outcome
                    || changed_control
                    || first_changed_step.is_some()
                    || before.is_none()
                    || after.is_none())
            {
                result.changes.push(Difference {
                    key: key.clone(),
                    assignment,
                    entered,
                    left,
                    unobservable,
                    lost_check,
                    source_disagreement,
                    conflicting_rows,
                    changed_outcome,
                    changed_control,
                    first_changed_step,
                    first_changed_control,
                    wrong_terminal,
                    newly_exposed,
                });
            }
        }
        if prior.is_empty() {
            continue;
        }
        update_bounds(&mut result.passing_before, &key, &prior);
        update_bounds(&mut result.passing_after, &key, &later);
        update_delta(&mut result.losses, &key, &prior, &later);
        update_delta(&mut result.gains, &key, &later, &prior);
        if !losses.is_empty() {
            result.losses.feasible.push(Witness {
                key: key.clone(),
                assignments: losses,
            });
        }
        if !gains.is_empty() {
            result.gains.feasible.push(Witness {
                key,
                assignments: gains,
            });
        }
    }
    result
}

fn subject_verdict(
    q: &Question,
    a: &Cell,
    b: &Cell,
    key: &Subject,
    wa: &World,
    wb: &World,
) -> Verdict {
    let pinned = q.pinned.as_ref() == Some(key);
    let x = wa.find(key);
    let y = wb.find(key);
    let originally_selected = x.is_some_and(|o| o.selected);
    if !pinned && !originally_selected && !y.is_some_and(|o| o.selected) {
        return if x.is_some_and(|o| o.selection_uncertain)
            || y.is_some_and(|o| o.selection_uncertain)
        {
            Verdict::Hold
        } else {
            Verdict::Clear
        };
    }
    let Some(y) = y else {
        return Verdict::Hold;
    };
    if b.policy == Policy::ExpiredQuestion {
        return Verdict::Hold;
    }
    let mut checks = vec![y.trace.technical];
    if y.selection_uncertain || x.is_some_and(|o| o.selection_uncertain) {
        checks.push(Verdict::Hold);
    }
    if originally_selected || pinned {
        checks.push(against(y, &a.policy));
        if x.is_none_or(unresolved) {
            checks.push(Verdict::Hold);
        }
        if !y.selected && x.is_some_and(|o| o.trace.technical == Verdict::Block) {
            checks.push(Verdict::Hold);
        }
    }
    Verdict::all(checks)
}

// A supported change in behavior or in the original mandatory predicate
// disproves equivalence. A missing predecessor cannot establish it.
fn paired_verdict(q: &Question, a: &Cell, key: &Subject, wa: &World, wb: &World) -> Verdict {
    let x = wa.find(key);
    let y = wb.find(key);
    if q.pinned.as_ref() != Some(key)
        && !x.is_some_and(|o| o.selected)
        && !y.is_some_and(|o| o.selected)
    {
        return if x.is_some_and(|o| o.selection_uncertain)
            || y.is_some_and(|o| o.selection_uncertain)
        {
            Verdict::Hold
        } else {
            Verdict::Clear
        };
    }
    let (Some(x), Some(y)) = (x, y) else {
        return Verdict::Hold;
    };
    if different_outcome(x, y) {
        return Verdict::Block;
    }
    match (against(x, &a.policy), against(y, &a.policy)) {
        (Verdict::Hold, _) | (_, Verdict::Hold) => Verdict::Hold,
        (l, r) if l != r => Verdict::Block,
        _ if unresolved(x) || unresolved(y) => Verdict::Hold,
        _ => Verdict::Clear,
    }
}

fn reason(key: &Subject, comparison: &Comparison, verdict: Verdict) -> String {
    let d = comparison
        .changes
        .iter()
        .filter(|d| &d.key == key)
        .collect::<Vec<_>>();
    let mut details = Vec::new();
    if d.iter().any(|d| d.entered) {
        details.push("new selector member");
    }
    if d.iter().any(|d| d.left) {
        details.push("left selector");
    }
    if d.iter().any(|d| d.unobservable) {
        details.push("unobservable");
    }
    if d.iter().any(|d| d.lost_check) {
        details.push("lost check");
    }
    if d.iter().any(|d| d.source_disagreement) {
        details.push("sources disagree on named controls");
    }
    if d.iter().any(|d| d.conflicting_rows) {
        details.push("sources disagree on terminal outcomes");
    }
    if d.iter().any(|d| d.changed_control) {
        details.push("decisive control changed");
    }
    if d.iter().any(|d| d.wrong_terminal) {
        details.push("wrong terminal");
    }
    if d.iter().any(|d| d.newly_exposed) {
        details.push("new exposure");
    }
    if d.iter().any(|d| d.changed_outcome) {
        details.push("outcome changed");
    }
    let base = match verdict {
        Verdict::Clear => "Required checks pass whenever applicable",
        Verdict::Hold => "Conditional or incomplete evidence",
        Verdict::Block => "A required check fails in every completion",
    };
    if details.is_empty() {
        base.into()
    } else {
        format!("{base} ({})", details.join(", "))
    }
}

fn population_verdict(cell: &Cell, world: &World, minimum: usize) -> Verdict {
    if !cell.coverage.complete() || cell.policy == Policy::ExpiredQuestion {
        return Verdict::Hold;
    }
    // Zero targets have no applicable check. Disputed membership may still
    // fill a positive shortfall, but a closed upper bound cannot grow.
    match world.selected() {
        0 => Verdict::Hold,
        n if n >= minimum && matches!(cell.policy, Policy::Applied { .. }) => Verdict::Clear,
        // The saved question supplies the minimum independently of which
        // inherited rule applies to a subject.
        _ if world.possible() < minimum => Verdict::Block,
        _ => Verdict::Hold,
    }
}

pub(super) fn assess(
    q: &Question,
    a: &Cell,
    b: &Cell,
    comparison: &Comparison,
    require_equivalence: bool,
) -> Result<(Verdict, Vec<Finding>)> {
    let mut findings = vec![];
    let population = keys(a, b, q);
    let mut joint = vec![];
    let mut population_status = vec![];
    let mut paired_status = vec![];
    let mut results = BTreeMap::<Subject, Vec<Verdict>>::new();
    for (wa, wb) in a.worlds.iter().zip(&b.worlds) {
        let scope_status = if b.policy == Policy::ExpiredQuestion {
            Verdict::Hold
        } else {
            Verdict::all([
                population_verdict(a, wa, q.minimum as usize),
                population_verdict(b, wb, q.minimum as usize),
            ])
        };
        population_status.push(scope_status);
        let mut obligations = vec![scope_status];
        // Too few subjects fails the minimum, not necessarily equivalence.
        let mut pairs = vec![if scope_status == Verdict::Clear {
            Verdict::Clear
        } else {
            Verdict::Hold
        }];
        for key in &population {
            let mut v = subject_verdict(q, a, b, key, wa, wb);
            if require_equivalence {
                let pair = paired_verdict(q, a, key, wa, wb);
                pairs.push(pair);
                v = Verdict::all([v, pair]);
            }
            results.entry(key.clone()).or_default().push(v);
            obligations.push(v);
        }
        paired_status.push(Verdict::all(pairs));
        joint.push(Verdict::all(obligations));
    }
    let decision = Verdict::across(joint);
    let witnesses = vec![a.root.id.clone(), b.root.id.clone()];
    let scope_verdict = Verdict::across(population_status);
    let counts = |cell: &Cell| match cell.count_upper {
        Some(max) if max == cell.count_lower => max.to_string(),
        Some(max) => format!("{} to {max}", cell.count_lower),
        None => format!("at least {} (open)", cell.count_lower),
    };
    findings.push(Finding::new(
        "cohort.population",
        &q.id,
        "Population",
        scope_verdict,
        if scope_verdict == Verdict::Block {
            format!(
                "In every paired assignment A2 or B2 has a closed population below the minimum of {}. The failing side can vary. A2 {:?}, count {}, rule {:?}. B2 {:?}, count {}, rule {:?}.",
                q.minimum, a.coverage, counts(a), a.policy, b.coverage, counts(b), b.policy
            )
        } else {
            format!(
                "A2 {:?} and B2 {:?}. Guaranteed counts {} and {}. Minimum {}. Rules {:?} and {:?}.",
                a.coverage, b.coverage, a.count_lower, b.count_lower, q.minimum, a.policy, b.policy
            )
        },
        witnesses.clone(),
        match scope_verdict {
            Verdict::Block => "Review the undersized populations against the saved minimum before accepting the comparison.",
            Verdict::Hold => "Verify both scopes, stable pages, minimum population and current inherited rule.",
            Verdict::Clear => "Retain both dated inventories.",
        },
    ));
    if require_equivalence {
        let paired = Verdict::across(paired_status);
        findings.push(Finding::new(
            "cohort.paired",
            &q.id,
            "Paired equivalence",
            paired,
            match paired {
                Verdict::Clear => "A2 and B2 agree on behavior and the original requirement in every assignment.",
                Verdict::Hold => "Paired evidence is incomplete or depends on the assignment.",
                Verdict::Block => "A required paired result differs in every assignment.",
            },
            witnesses.clone(),
            "Compare both observations for each original, new or pinned subject under the same conditions.",
        ));
    }
    for (key, status) in results {
        let verdict = Verdict::across(status);
        let mut evidence = witnesses.clone();
        for c in [a, b] {
            if let Some(o) = c.worlds[0].find(&key) {
                evidence.extend(o.witnesses.clone());
            }
        }
        findings.push(Finding::new(format!("cohort.{}",fingerprint(&(q,&key))?), key.label(),"Recheck",verdict,
            reason(&key,comparison,verdict),evidence,
            match verdict {
                Verdict::Block=>"Review the first differing step and terminal against the saved requirement.",
                Verdict::Hold=>"Obtain a complete current observation for this exact incarnation and shared condition.",
                Verdict::Clear=>"Retain the scoped check and its witnesses.",
            }));
    }
    findings.push(Finding::new("cohort.joint",&q.id,"Joint obligation",decision,
        format!("Rechecked {} distinct obligations across {} paired assignments under reader two.",population.len(),a.worlds.len()),
        witnesses,match decision {
            Verdict::Block=>"Inspect the failing assignments before accepting the candidate.",
            Verdict::Hold=>"Resolve missing scope, policy or conditional evidence and replay the same question.",
            Verdict::Clear=>"Retain the proof with the question revision.",
        }));
    Ok((decision, findings))
}
