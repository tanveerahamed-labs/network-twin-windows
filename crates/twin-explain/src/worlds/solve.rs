use super::domain::{predicate, test};
use super::*;
use Grade::{Inapplicable, Satisfied, Unknown, Violated};
use std::collections::BTreeSet;

fn all(grades: impl IntoIterator<Item = Grade>) -> Grade {
    let mut result = Inapplicable;
    for grade in grades {
        match grade {
            Violated => return Violated,
            Unknown => result = Unknown,
            Satisfied if result == Inapplicable => result = Satisfied,
            _ => {}
        }
    }
    result
}

fn exists(grades: impl IntoIterator<Item = Grade>, closed: bool) -> Grade {
    let mut result = if closed { Violated } else { Unknown };
    for grade in grades {
        match grade {
            Satisfied => return Satisfied,
            Inapplicable | Unknown => result = Unknown,
            Violated => {}
        }
    }
    result
}

fn agree(grades: impl IntoIterator<Item = Grade>) -> Grade {
    let mut iter = grades.into_iter();
    let Some(first) = iter.next() else {
        return Unknown;
    };
    if iter.all(|g| g == first) {
        first
    } else {
        Unknown
    }
}

fn prepare_information(i: &Input, states: &[Values]) -> (Vec<SignalUse>, Vec<Values>) {
    let mut histories = vec![Values::new(); states.len()];
    let mut used = Vec::new();
    for signal in &i.signals {
        let timely = signal.available_at <= i.choose_at;
        let observed_symbols: Vec<_> = states
            .iter()
            .map(|state| {
                if !timely {
                    return None;
                }
                let mut possible = BTreeSet::new();
                let mut definite = false;
                for reading in &signal.mapping {
                    let result = test(&reading.when, state);
                    if result != Violated {
                        possible.insert(&reading.value);
                    }
                    definite |= result == Satisfied;
                }
                if definite && possible.len() == 1 {
                    possible.first().map(|s| (*s).clone())
                } else {
                    None
                }
            })
            .collect();
        let information = if !timely {
            Information::Late
        } else if observed_symbols.iter().all(Option::is_some) {
            Information::Visible
        } else {
            Information::Unresolved
        };
        // A policy constructed from total maps is safe without assuming a
        // symbol for a missing row. Keep partial readings too. They can prove
        // an indistinguishable pair even when another state's map is absent.
        if information == Information::Visible {
            for (history, symbol) in histories.iter_mut().zip(&observed_symbols) {
                if let Some(value) = symbol {
                    history.insert(signal.id.clone(), value.clone());
                }
            }
        }
        used.push(SignalUse {
            id: signal.id.clone(),
            evidence: signal.evidence.clone(),
            acquired_at: signal.acquired_at,
            available_at: signal.available_at,
            information,
            observed_symbols,
        });
    }
    (used, histories)
}

fn applicability(i: &Input, r: &Requirement, values: &Values) -> Grade {
    if !i.subjects.iter().any(|s| s.scope == r.scope) {
        return if i.bounds.population.is_some() {
            Inapplicable
        } else {
            Unknown
        };
    }
    match test(&r.when, values) {
        Violated => Inapplicable,
        grade => grade,
    }
}

// Empty bindings for an open-state remainder mean "any additional
// factor values". They are distinct from contradictory observations.
// A known mismatch rules out an entire row on that remainder.
fn remainder_predicate(p: &Predicate, values: &Values) -> Grade {
    let mut answer = Violated;
    for row in p {
        if row
            .iter()
            .any(|t| values.get(&t.field).is_some_and(|v| *v != t.equals))
        {
            continue;
        }
        if row.iter().all(|t| values.contains_key(&t.field)) {
            return Satisfied;
        }
        answer = Unknown;
    }
    answer
}

type Pattern<'a> = (Option<&'a str>, Option<&'a str>);
fn intersect<'a>(a: Pattern<'a>, b: Pattern<'a>) -> Option<Pattern<'a>> {
    if (a.0.is_some() && b.0.is_some() && a.0 != b.0)
        || (a.1.is_some() && b.1.is_some() && a.1 != b.1)
    {
        None
    } else {
        Some((a.0.or(b.0), a.1.or(b.1)))
    }
}

// Over-approximate *all* choices, including undiscovered ones, by equality
// patterns for the two exclusive bindings. None is a wildcard. Intersect
// rows across mandatory predicates before declaring a joint obstruction.
// At most (8+1)*(32+1) distinct patterns can survive any intersection.
fn choice_proof(
    i: &Input,
    values: &Values,
    applicable: &BTreeMap<String, Grade>,
    remainder: bool,
) -> ChoiceProof {
    let fixed = (i.installed.as_ref().map(|a| a.action.as_str()), None);
    let mut common = BTreeSet::from([fixed]);
    let mut cover = Vec::new();
    let mut predicates = BTreeMap::new();
    for r in &i.requirements {
        if applicable[&r.id] != Satisfied {
            predicates.insert(r.id.clone(), applicable[&r.id]);
            continue;
        }
        let disputed = !remainder
            && r.satisfies.iter().flatten().any(|t| {
                !matches!(t.field.as_str(), "$action" | "$outcome")
                    && !values.contains_key(&t.field)
            });
        if disputed {
            predicates.insert(r.id.clone(), Unknown);
            continue;
        }
        let mut allowed = BTreeSet::new();
        let mut unconditional = false;
        'alternatives: for row in &r.satisfies {
            let mut pattern = (None, None);
            let mut bound = true;
            for t in row {
                match t.field.as_str() {
                    "$action" => pattern.0 = Some(t.equals.as_str()),
                    "$outcome" => pattern.1 = Some(t.equals.as_str()),
                    _ => match values.get(&t.field) {
                        Some(value) if *value != t.equals => continue 'alternatives,
                        None => bound = false,
                        _ => {}
                    },
                }
            }
            if let Some(valid) = intersect(fixed, pattern) {
                unconditional |= valid == fixed && bound;
                allowed.insert(valid);
            }
        }
        let grade = if allowed.is_empty() {
            Violated
        } else if unconditional {
            Satisfied
        } else {
            Unknown
        };
        predicates.insert(r.id.clone(), grade);
        if r.mandatory && !common.is_empty() && !unconditional {
            let next: BTreeSet<_> = common
                .iter()
                .flat_map(|&a| allowed.iter().filter_map(move |&b| intersect(a, b)))
                .collect();
            if next != common {
                cover.push(r.id.clone());
            }
            common = next;
        }
    }
    if !common.is_empty() {
        cover.clear();
    }
    ChoiceProof {
        predicates,
        joint_obstruction: cover,
    }
}

fn trial(
    i: &Input,
    action: &Action,
    values: &Values,
    applicable: &BTreeMap<String, Grade>,
    remainder: bool,
) -> Trial {
    let eligible = test(&action.when, values);
    let mut executions = Vec::new();
    if eligible == Satisfied {
        let mut binding = values.clone();
        binding.insert("$action".into(), action.id.clone());
        for outcome in &action.outcomes {
            binding.insert("$outcome".into(), outcome.clone());
            let predicates: BTreeMap<_, _> = i
                .requirements
                .iter()
                .map(|r| {
                    let grade = match applicable[&r.id] {
                        Satisfied if remainder => remainder_predicate(&r.satisfies, &binding),
                        Satisfied => predicate(&r.satisfies, &binding),
                        other => other,
                    };
                    (r.id.clone(), grade)
                })
                .collect();
            let joint = all(i
                .requirements
                .iter()
                .filter(|r| r.mandatory)
                .map(|r| predicates[&r.id]));
            executions.push(Execution {
                outcome: outcome.clone(),
                predicates,
                joint,
            });
        }
    }
    let joint = if eligible != Satisfied {
        eligible
    } else if matches!(i.mode, Mode::Possibility | Mode::Attempt) {
        exists(executions.iter().map(|e| e.joint), true)
    } else {
        all(executions.iter().map(|e| e.joint))
    };
    Trial {
        action: action.id.clone(),
        eligible,
        executions,
        joint,
    }
}

fn scenario(i: &Input, state: &Values, name: Option<&String>, remainder: bool) -> Scenario {
    let mut values = state.clone();
    if let Some(id) = name {
        values.insert("$scenario".into(), id.clone());
    }
    let applicable: BTreeMap<_, _> = i
        .requirements
        .iter()
        .map(|r| (r.id.clone(), applicability(i, r, &values)))
        .collect();
    let required = |grade| {
        i.requirements
            .iter()
            .any(|r| r.mandatory && applicable[&r.id] == grade)
    };
    let trials: Vec<_> = i
        .actions
        .iter()
        .filter(|a| {
            i.installed
                .as_ref()
                .is_none_or(|fixed| fixed.action == a.id)
        })
        .map(|a| trial(i, a, &values, &applicable, remainder))
        .collect();
    let closed = i.installed.is_some() || i.bounds.actions.is_some();
    let availability = if !required(Satisfied) {
        if required(Unknown) {
            Availability::Unknown
        } else {
            Availability::NotRequired
        }
    } else if trials.iter().any(|t| t.eligible == Satisfied) {
        Availability::Available
    } else if closed && trials.iter().all(|t| t.eligible == Violated) {
        Availability::Unavailable
    } else {
        Availability::Unknown
    };
    let choice_proof = (!closed || trials.iter().any(|t| t.eligible == Unknown))
        .then(|| choice_proof(i, &values, &applicable, remainder));
    let joint = if choice_proof
        .as_ref()
        .is_some_and(|proof| !proof.joint_obstruction.is_empty())
    {
        Violated
    } else {
        match availability {
            Availability::Unknown => Unknown,
            Availability::NotRequired => Inapplicable,
            Availability::Unavailable => Violated,
            Availability::Available => exists(trials.iter().map(|t| t.joint), closed),
        }
    };
    let satisfying_actions = trials
        .iter()
        .filter(|t| t.joint == Satisfied)
        .map(|t| t.action.clone())
        .collect();
    Scenario {
        choice_proof,
        name: name.cloned(),
        applicable,
        availability,
        trials,
        satisfying_actions,
        joint,
    }
}

fn world(i: &Input, state: Values, history: Values, remainder: bool) -> World {
    let scenarios = if i.scenarios.is_empty() {
        vec![scenario(i, &state, None, remainder)]
    } else {
        i.scenarios
            .iter()
            .map(|s| scenario(i, &state, Some(s), remainder))
            .collect()
    };
    // A required scenario with no applicable mandatory predicate cannot
    // pass merely because some other listed scenario does have one.
    let joint = all(scenarios.iter().map(|s| match s.joint {
        Inapplicable => Unknown,
        g => g,
    }));
    World {
        state,
        history,
        scenarios,
        joint,
    }
}

// A partially mapped signal may still prove two worlds indistinguishable.
// Refute a whole policy only on worlds with fully determined timely symbols.
// Never use absence of evidence itself as an actor-visible symbol.
fn forced_obstruction(
    signals: &[SignalUse],
    members: &[usize],
    alternatives: &[Alternative],
) -> Option<Obstruction> {
    let mut classes = BTreeMap::<Values, Vec<usize>>::new();
    for &n in members {
        let history: Option<Values> = signals
            .iter()
            .filter(|s| s.information != Information::Late)
            .map(|s| {
                s.observed_symbols[n]
                    .as_ref()
                    .map(|v| (s.id.clone(), v.clone()))
            })
            .collect();
        if let Some(history) = history {
            classes.entry(history).or_default().push(n);
        }
    }
    for (history, worlds) in classes {
        let mut restricted = alternatives.to_vec();
        for a in &mut restricted {
            a.refuted_by.retain(|n| worlds.contains(n));
            a.unresolved_in.retain(|n| worlds.contains(n));
        }
        if restricted.iter().all(|a| !a.refuted_by.is_empty()) {
            return Some(Obstruction {
                history,
                worlds,
                alternatives: restricted,
            });
        }
    }
    None
}

// Each observation class must admit a single action. The intersection is
// over all states sharing the history and all uncontrollable continuations.
// This avoids enumerating an exponential list of whole policies.
fn guarantee(i: &Input, worlds: &[World], signals: &[SignalUse]) -> (Vec<PolicyClass>, Grade) {
    let mut classes = BTreeMap::<_, Vec<usize>>::new();
    for (n, w) in worlds.iter().enumerate() {
        classes.entry(w.history.clone()).or_default().push(n);
    }
    let mut policy = Vec::new();
    let mut results = Vec::new();
    for (history, members) in classes {
        let mut alternatives = Vec::new();
        let mut chosen = None;
        for (index, a) in i.actions.iter().enumerate() {
            let mut refuted_by = Vec::new();
            let mut unresolved_in = Vec::new();
            for &n in &members {
                let s = &worlds[n].scenarios[0];
                if !matches!(
                    s.availability,
                    Availability::Available | Availability::Unavailable
                ) {
                    unresolved_in.push(n);
                    continue;
                }
                match s.trials[index].joint {
                    Violated => refuted_by.push(n),
                    Unknown | Inapplicable => unresolved_in.push(n),
                    Satisfied => {}
                }
            }
            if refuted_by.is_empty() && unresolved_in.is_empty() && chosen.is_none() {
                chosen = Some(a.id.clone());
            }
            alternatives.push(Alternative {
                action: a.id.clone(),
                refuted_by,
                unresolved_in,
            });
        }
        let obstruction = if i.bounds.actions.is_some() && !alternatives.is_empty() {
            forced_obstruction(signals, &members, &alternatives)
        } else {
            None
        };
        let result =
            if members.iter().any(|&n| worlds[n].joint == Violated) || obstruction.is_some() {
                Violated
            } else if chosen.is_some() {
                Satisfied
            } else {
                Unknown
            };
        results.push(result);
        policy.push(PolicyClass {
            obstruction,
            history,
            worlds: members,
            alternatives,
            chosen,
        });
    }
    (policy, all(results))
}

fn finding(i: &Input, r: &Requirement, worlds: &[World], remainder: Option<&World>) -> Finding {
    let mut active = false;
    let mut inactive = false;
    let mut unresolved = false;
    let mut grades = Vec::new();
    for s in worlds.iter().chain(remainder).flat_map(|w| &w.scenarios) {
        match s.applicable[&r.id] {
            Satisfied => {
                active = true;
                let mut seen = false;
                if let Some(proof) = &s.choice_proof {
                    grades.push(proof.predicates[&r.id]);
                }
                for t in &s.trials {
                    for e in &t.executions {
                        grades.push(e.predicates[&r.id]);
                        seen = true;
                    }
                }
                if !seen {
                    grades.push(Unknown);
                }
            }
            Inapplicable => inactive = true,
            _ => unresolved = true,
        }
    }
    let applicability = if active && inactive {
        Applicability::Sometimes
    } else if unresolved {
        Applicability::Unresolved
    } else if active {
        Applicability::Always
    } else {
        Applicability::Never
    };
    // Individual grades are across feasible executions. The joint result
    // never attributes an unconditional failure to a merely conditional member.
    let grade_when_applicable = if unresolved {
        Unknown
    } else if active {
        agree(grades)
    } else {
        Inapplicable
    };
    Finding {
        requirement: r.id.clone(),
        scope: r.scope.clone(),
        mandatory: r.mandatory,
        subjects: i
            .subjects
            .iter()
            .filter(|s| s.scope == r.scope)
            .map(|s| s.id.clone())
            .collect(),
        applicability,
        grade_when_applicable,
    }
}

fn search(
    i: &Input,
    worlds: &[World],
    cardinality: Grade,
    state_independent_failure: bool,
) -> Search {
    let mut possible_worlds = Vec::new();
    let mut impossible_worlds = Vec::new();
    let mut unresolved_worlds = Vec::new();
    for (n, w) in worlds.iter().enumerate() {
        if cardinality == Violated || w.joint == Violated {
            impossible_worlds.push(n);
        } else if cardinality != Unknown && i.bounds.population.is_some() && w.joint == Satisfied {
            possible_worlds.push(n);
        } else {
            unresolved_worlds.push(n);
        }
    }
    let closed = i.bounds.states.is_some() && unresolved_worlds.is_empty() && !worlds.is_empty();
    let some_world = if !possible_worlds.is_empty() {
        Possibility::Possible
    } else if closed || cardinality == Violated || state_independent_failure {
        Possibility::Impossible
    } else {
        Possibility::Unknown
    };
    let each_world = if !impossible_worlds.is_empty() {
        Possibility::Impossible
    } else if closed {
        Possibility::Possible
    } else {
        Possibility::Unknown
    };
    Search {
        some_world,
        each_world,
        possible_worlds,
        impossible_worlds,
        unresolved_worlds,
    }
}

pub(super) fn evaluate(i: &Input) -> Result<Report> {
    let (raw_assignments, states, conflicts) = domain::states(i);
    let (signals, histories) = prepare_information(i, &states);
    let worlds: Vec<_> = states
        .into_iter()
        .zip(histories)
        .map(|(s, h)| world(i, s, h, false))
        .collect();
    let cardinality = match i.minimum_subjects {
        None => Inapplicable,
        Some(minimum) if i.subjects.len() >= usize::from(minimum) => Satisfied,
        Some(_) if i.bounds.population.is_some() => Violated,
        _ => Unknown,
    };
    let complete_states = i.bounds.states.is_some();
    let open_state_proof = (!complete_states).then(|| world(i, Values::new(), Values::new(), true));
    let findings = i
        .requirements
        .iter()
        .map(|r| finding(i, r, &worlds, open_state_proof.as_ref()))
        .collect();
    let (policy, joint) = if i.mode == Mode::Strategy {
        guarantee(i, &worlds, &signals)
    } else {
        (Vec::new(), agree(worlds.iter().map(|w| w.joint)))
    };
    // A state-independent failure also covers an open state remainder.
    let state_independent_failure = open_state_proof
        .as_ref()
        .is_some_and(|w| w.joint == Violated);
    let decision = (i.mode != Mode::Possibility).then(|| {
        if cardinality == Violated
            || (joint == Violated
                && (complete_states || state_independent_failure || i.mode == Mode::Strategy))
        {
            Verdict::Block
        } else if joint == Satisfied
            && complete_states
            && i.bounds.population.is_some()
            && cardinality != Unknown
        {
            Verdict::Clear
        } else {
            Verdict::Hold
        }
    });
    let possibility = (i.mode == Mode::Possibility)
        .then(|| search(i, &worlds, cardinality, state_independent_failure));
    let domain = if !conflicts.is_empty() {
        Domain::Conflict
    } else if !complete_states {
        Domain::Partial
    } else {
        Domain::Consistent
    };
    let uncertain_factors = i
        .factors
        .iter()
        .filter(|f| {
            !complete_states
                || worlds.iter().any(|w| !w.state.contains_key(&f.id))
                || worlds
                    .windows(2)
                    .any(|w| w[0].state.get(&f.id) != w[1].state.get(&f.id))
        })
        .map(|f| f.id.clone())
        .collect();
    let coverage = Coverage {
        bounds: i.bounds.clone(),
        subjects: i.subjects.clone(),
        subject_count: i.subjects.len(),
        minimum_subjects: i.minimum_subjects,
        cardinality,
        raw_assignments,
        consistent_assignments: if conflicts.is_empty() {
            worlds.len()
        } else {
            0
        },
        projected_assignments: worlds.len(),
        domain,
        uncertain_factors,
        constraints: i.constraints.clone(),
        actions: i.actions.iter().map(|a| a.id.clone()).collect(),
        scenarios: i.scenarios.clone(),
        remaining_scenarios: i
            .scenarios
            .iter()
            .filter(|name| {
                worlds
                    .iter()
                    .any(|w| !w.scenarios.iter().any(|s| s.name.as_ref() == Some(*name)))
            })
            .cloned()
            .collect(),
        conditional_scenarios: i
            .scenarios
            .iter()
            .filter(|name| {
                let witnessed = |grade| {
                    worlds.iter().any(|w| {
                        w.scenarios
                            .iter()
                            .any(|s| s.name.as_ref() == Some(*name) && s.joint == grade)
                    })
                };
                witnessed(Satisfied) && witnessed(Violated)
            })
            .cloned()
            .collect(),
        unresolved_scenarios: i
            .scenarios
            .iter()
            .filter(|name| {
                worlds.iter().any(|w| {
                    w.scenarios.iter().any(|s| {
                        s.name.as_ref() == Some(*name) && matches!(s.joint, Unknown | Inapplicable)
                    })
                })
            })
            .cloned()
            .collect(),
        executions: worlds
            .iter()
            .flat_map(|w| &w.scenarios)
            .flat_map(|s| &s.trials)
            .map(|t| t.executions.len())
            .sum(),
    };
    let mut report = Report {
        attempt: i.attempt.clone(),
        mode: i.mode,
        choose_at: i.choose_at,
        horizon: i.horizon,
        decision,
        possibility,
        reason: String::new(),
        reads: Vec::new(),
        installed: i.installed.clone(),
        coverage,
        conflicts,
        signals,
        findings,
        worlds,
        policy,
        open_state_proof,
    };
    explain(&mut report);
    Ok(report)
}

fn explain(r: &mut Report) {
    let coverage = &r.coverage;
    let mandatory = r.findings.iter().filter(|f| f.mandatory);
    let no_scope = mandatory
        .clone()
        .all(|f| f.applicability == Applicability::Never);
    let no_action = !r.worlds.is_empty()
        && r.worlds.iter().all(|w| {
            w.scenarios
                .iter()
                .any(|s| s.availability == Availability::Unavailable)
        });
    r.reason = if coverage.cardinality == Violated {
        format!(
            "The witnessed population of {} is below the required minimum of {}.",
            coverage.subject_count,
            coverage.minimum_subjects.unwrap_or_default()
        )
    } else if coverage.subject_count == 0 && coverage.bounds.population.is_some() {
        "The closed population is empty. No mandatory subject can support a pass.".into()
    } else if no_scope {
        "No mandatory requirement applies to the witnessed population.".into()
    } else if no_action {
        "At least one mandatory subject in each listed state has no eligible action in its closed choice set.".into()
    } else if let Some(search) = &r.possibility {
        format!(
            "One action and outcome must meet every applicable property. {} states admit a witness, {} rule one out and {} remain unresolved. This search grants no clearance.",
            search.possible_worlds.len(),
            search.impossible_worlds.len(),
            search.unresolved_worlds.len()
        )
    } else {
        match (r.mode, r.decision) {
            (Mode::Strategy, Some(Verdict::Clear)) =>
                "Each visible history has one feasible action that satisfies every obligation in all its states and outcomes.",
            (Mode::Strategy, Some(Verdict::Block)) =>
                "At least one visible history rules out every allowed action. A different choice in indistinguishable states is unavailable.",
            (Mode::Robustness, Some(Verdict::Block)) =>
                "In every state at least one required scenario fails with the same installed action.",
            (_, Some(Verdict::Block)) =>
                "Every state refutes the joint obligation. The failing property may vary by state or execution.",
            (_, Some(Verdict::Clear)) =>
                "Every compatible state satisfies the mandatory scope under the requested choice rule.",
            _ if !r.conflicts.is_empty() =>
                "Contradictory evidence leaves the affected scope without a consistent assignment. Independent findings are shown separately.",
            _ if r.worlds.iter().any(|w| w.joint == Satisfied) && r.worlds.iter().any(|w| w.joint == Violated) =>
                "Both satisfying and violating states fit the evidence. The installed state is unresolved.",
            _ => "The available evidence does not settle the mandatory scope and choice rule.",
        }.into()
    };
    if coverage.domain == Domain::Conflict {
        r.reason.push_str(" There is no complete consistent assignment. Any independent proof shown here applies only to the unaffected projection.");
    }
    let mut reads = BTreeSet::new();
    if coverage.bounds.population.is_none() {
        reads.insert(
            "Obtain the population owner's complete subject roster for this attempt.".into(),
        );
    }
    if coverage.bounds.states.is_none() {
        reads.insert(
            "Obtain the state owner's complete factor bounds and joint constraints.".into(),
        );
    }
    if coverage.bounds.actions.is_none() && r.installed.is_none() {
        reads.insert(
            "Obtain the selector's complete set of eligible actions for this attempt.".into(),
        );
    }
    for c in &r.conflicts {
        let sources = c
            .observations
            .iter()
            .map(|o| format!("{} at {}", o.evidence.source, o.evidence.locator))
            .collect::<Vec<_>>();
        reads.insert(format!(
            "Reconcile {} with the state owner for {}.",
            sources.join(" and "),
            c.factors.join(", ")
        ));
    }
    if no_scope && coverage.bounds.population.is_some() {
        reads.insert("Ask the requirement owner to confirm the intended nonempty scope and applicability rules.".into());
    }
    if r.mode == Mode::Strategy && r.decision != Some(Verdict::Clear) {
        for s in &r.signals {
            match s.information {
                Information::Late => {
                    reads.insert(format!(
                        "Check whether {} can reach the actor by time {}. It arrives at {}.",
                        s.id, r.choose_at, s.available_at
                    ));
                }
                Information::Unresolved => {
                    reads.insert(format!(
                        "Obtain a complete, single-valued observation map for {} before selection.",
                        s.id
                    ));
                }
                _ => {}
            }
        }
        if let Some(class) = r
            .policy
            .iter()
            .find(|c| c.chosen.is_none() && c.worlds.len() > 1)
        {
            let keys: Vec<_> = coverage
                .uncertain_factors
                .iter()
                .filter(|key| {
                    class
                        .worlds
                        .windows(2)
                        .any(|n| r.worlds[n[0]].state.get(*key) != r.worlds[n[1]].state.get(*key))
                })
                .cloned()
                .collect();
            if !keys.is_empty() {
                reads.insert(format!("Ask the selector owner whether a signal distinguishing {} is available before the choice.",keys.join(", ")));
            }
        }
    }
    if r.decision == Some(Verdict::Hold) || r.possibility.is_some() {
        let difference = r
            .worlds
            .iter()
            .flat_map(|a| {
                r.worlds
                    .iter()
                    .filter(move |b| a.joint != b.joint)
                    .map(move |b| {
                        a.state
                            .iter()
                            .filter(|(k, v)| b.state.get(*k) != Some(*v))
                            .map(|(k, _)| k.clone())
                            .collect::<Vec<_>>()
                    })
            })
            .min_by_key(Vec::len);
        if let Some(keys) = difference.filter(|d| !d.is_empty()) {
            reads.insert(format!("Read {} for the same attempt to distinguish compatible states with different outcomes.",keys.join(", ")));
        }
    }
    if reads.is_empty() && r.decision == Some(Verdict::Hold) {
        reads.insert("Confirm the mandatory predicate and its applicability in every listed state with the requirement owner.".into());
    }
    r.reads = reads.into_iter().collect();
}
