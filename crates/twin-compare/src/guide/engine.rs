use super::*;

/// A live signal can constrain a continuation even while its gate prevents
/// presenting it as a finding.
struct Assessment {
    branch: Branch,
    fixed: Option<String>,
    expires: u64,
}

type Results = BTreeMap<String, Assessment>;

fn incompatible(term: &Condition, results: &Results) -> bool {
    matches!(
        (results[&term.step].branch, term.when),
        (Branch::NotApplicable, _)
            | (Branch::Pass, Answer::Violation)
            | (Branch::Violation, Answer::Pass)
    )
}

fn settled(branch: Branch) -> bool {
    matches!(branch, Branch::Pass | Branch::Violation)
}

type Steps<'a> = BTreeMap<&'a str, &'a Step>;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Feasibility {
    Possible,
    Impossible,
    Unknown,
}

/// Close a candidate under the prerequisites for every implied answer.
/// Explore each required step once. If supporting signals require genuinely
/// different conditions, avoid an exponential search and omit the numeric rank.
fn feasibility<'a>(
    step: &'a Step,
    outcome: &'a Outcome,
    steps: &Steps<'a>,
    results: &Results,
) -> Feasibility {
    let mut pending: Vec<_> = step.requires.iter().chain(&outcome.requires).collect();
    let mut implied = BTreeMap::new();
    let mut state = Feasibility::Possible;
    while let Some(term) = pending.pop() {
        if incompatible(term, results) {
            return Feasibility::Impossible;
        }
        if let Some(prior) = implied.insert(&term.step, term.when) {
            if prior != term.when {
                return Feasibility::Impossible;
            }
            continue;
        }
        let assessment = &results[&term.step];
        if settled(assessment.branch) {
            continue;
        }
        let dependency = steps[term.step.as_str()];
        pending.extend(&dependency.requires);
        let Some(plan) = &dependency.plan else {
            state = Feasibility::Unknown;
            continue;
        };
        if let Some(signal) = &assessment.fixed {
            // Even a non-exhaustive plan can identify this particular signal.
            // The exact outcome's conditions still have to hold together.
            match plan.outcomes.iter().find(|o| &o.signal == signal) {
                Some(o) if o.answer != term.when => return Feasibility::Impossible,
                Some(o) => pending.extend(&o.requires),
                None => state = Feasibility::Unknown,
            }
            continue;
        }
        if !plan.exhaustive
            || matches!(
                assessment.branch,
                Branch::ResolutionConflict | Branch::Unsupported
            )
        {
            state = Feasibility::Unknown;
            continue;
        }
        let mut support = plan.outcomes.iter().filter(|o| {
            o.answer == term.when && !o.requires.iter().any(|c| incompatible(c, results))
        });
        let Some(first) = support.next() else {
            return Feasibility::Impossible;
        };
        if first.requires.is_empty() || support.clone().any(|o| o.requires.is_empty()) {
            continue;
        }
        if support.next().is_some() {
            state = Feasibility::Unknown;
        } else {
            pending.extend(&first.requires);
        }
    }
    state
}

fn branch(step: &Step, results: &Results) -> Branch {
    if step.requires.iter().any(|c| incompatible(c, results)) {
        Branch::NotApplicable
    } else if step
        .requires
        .iter()
        .any(|c| !settled(results[&c.step].branch))
    {
        Branch::Waiting
    } else if step.plan.is_none() {
        Branch::Unsupported
    } else {
        Branch::Missing
    }
}

fn exclude(e: &Observation, case: &Investigation, step: &Step, plan: &Plan) -> Option<Exclusion> {
    if e.focus != case.selected || e.version != case.procedure.version || e.subject != step.subject
    {
        Some(Exclusion::WrongContext)
    } else if e.observed_at > case.selected.as_of {
        Some(Exclusion::OutsideCut)
    } else if case.now >= e.expires || case.selected.as_of - e.observed_at >= plan.max_age {
        Some(Exclusion::Expired)
    } else {
        None
    }
}

struct Observations {
    signal: Result<String, Branch>,
    evidence: Vec<String>,
    excluded: Vec<Excluded>,
    expires: u64,
}

/// Reconcile only with installation evidence covering every live disputed
/// summary. Arrival order, majority and wall-clock recency cannot break ties.
fn observe(case: &Investigation, step: &Step, plan: &Plan) -> Observations {
    let mut live = Vec::new();
    let mut excluded = Vec::new();
    let mut primary = BTreeSet::new();
    let mut signals = BTreeSet::new();
    let mut resolutions = Vec::new();
    for item in case.evidence.iter().filter(|item| item.step == step.id) {
        if let Some(reason) = exclude(item, case, step, plan) {
            excluded.push(Excluded {
                id: item.id.clone(),
                reason,
            });
        } else if let Some(install) = &item.installation {
            resolutions.push((item, install));
        } else {
            primary.insert(&item.id);
            signals.insert(&item.signal);
            live.push(item);
        }
    }
    let mut reconciled = BTreeSet::new();
    let mut revisions = BTreeSet::new();
    let mut incomplete = Vec::new();
    for (e, install) in resolutions {
        if signals.len() > 1 && install.resolves.iter().collect::<BTreeSet<_>>() == primary {
            live.push(e);
            reconciled.insert(&e.signal);
            revisions.insert(&install.installed_revision);
        } else {
            incomplete.push(e);
        }
    }
    let mut disputed_installation = reconciled.len() > 1 || revisions.len() > 1;
    if !reconciled.is_empty() {
        signals = reconciled;
    }
    // Losing part of an installation's basis does not turn an active,
    // contrary installation into permission to clear the surviving summary.
    for e in incomplete {
        if signals.len() == 1 && !signals.contains(&e.signal) {
            disputed_installation = true;
            live.push(e);
        } else {
            excluded.push(Excluded {
                id: e.id.clone(),
                reason: Exclusion::IncompleteResolution,
            });
        }
    }
    live.sort_by(|a, b| a.id.cmp(&b.id));
    excluded.sort_by(|a, b| a.id.cmp(&b.id));
    let signal = if disputed_installation {
        Err(Branch::ResolutionConflict)
    } else if signals.len() > 1 {
        Err(Branch::Conflict)
    } else if let Some(signal) = signals.first() {
        Ok((*signal).clone())
    } else if excluded
        .iter()
        .any(|item| item.reason == Exclusion::Expired)
    {
        Err(Branch::Expired)
    } else {
        Err(Branch::Missing)
    };
    Observations {
        signal,
        evidence: live.iter().map(|e| e.id.clone()).collect(),
        excluded,
        expires: live.iter().map(|e| e.expires).min().unwrap_or(u64::MAX),
    }
}

fn interpret(signal: &str, plan: &Plan, row: &StepResult, results: &Results) -> Branch {
    let Some(outcome) = row.alternatives.iter().find(|o| o.signal == signal) else {
        return if plan.outcomes.iter().any(|o| o.signal == signal) {
            Branch::PrerequisiteConflict
        } else {
            Branch::Unsupported
        };
    };
    if outcome
        .requires
        .iter()
        .any(|term| !settled(results[&term.step].branch))
    {
        return Branch::Waiting;
    }
    match outcome.answer {
        Answer::Pass => Branch::Pass,
        Answer::Violation => Branch::Violation,
    }
}

fn authorized<'a>(
    case: &'a Investigation,
    row: &StepResult,
    plan: &Plan,
) -> Result<&'a Permit, Stop> {
    if case.now >= plan.deadline {
        return Err(Stop::TimeLimit);
    }
    let purpose = if row.branch == Branch::Conflict {
        Purpose::ReconcileInstallation
    } else {
        Purpose::Observe
    };
    if !plan.actions.iter().any(|action| action.purpose == purpose) {
        return Err(Stop::Unsupported);
    }
    let mut permitted = false;
    let permit = case
        .permits
        .iter()
        .filter(|p| {
            let valid = p.focus == case.selected
                && p.version == case.procedure.version
                && p.step == row.step
                && p.subject == row.subject
                && p.action.purpose == purpose
                && !p.revoked
                && p.starts <= case.now
                && case.now < p.expires
                && plan.actions.contains(&p.action);
            permitted |= valid;
            valid && p.action.cost <= case.budget
        })
        .min_by_key(|p| (p.action.method, p.action.cost, &p.action.id, &p.id));
    permit.ok_or(if permitted {
        Stop::InsufficientBudget
    } else {
        Stop::PermissionRequired
    })
}

fn request(
    case: &Investigation,
    row: &StepResult,
    plan: &Plan,
    grant: &Permit,
    exact: bool,
    evidence_until: u64,
) -> Request {
    let action = &grant.action;
    let affected_mandatory = plan.mandatory_subjects.as_ref().map(Vec::len);
    let possible = |answer| row.alternatives.iter().any(|o| o.answer == answer);
    let split = possible(Answer::Pass) && possible(Answer::Violation);
    Request {
        step: row.step.clone(),
        focus: Focus::Investigation(case.selected.clone()),
        subject: row.subject.clone(),
        requires: row.requires.clone(),
        operation: action.operation.clone(),
        owner: Some(action.owner.clone()),
        local_check: None,
        authorization: Some(Authorization {
            permit: grant.id.clone(),
            action: action.id.clone(),
            purpose: action.purpose,
            method: action.method,
            cost: action.cost,
            max_age: plan.max_age,
            request_before: plan.deadline.min(grant.expires).min(evidence_until),
        }),
        alternatives: row.alternatives.clone(),
        separates: (exact && plan.exhaustive).then_some(row.alternatives.len()),
        mandatory_split: affected_mandatory
            .filter(|_| exact && (split || plan.exhaustive))
            .map(|n| n > 0 && split),
        affected_mandatory,
    }
}

fn step_result<'a>(
    case: &Investigation,
    step: &'a Step,
    results: &Results,
    steps: &Steps<'a>,
) -> (StepResult, Option<Request>, Assessment) {
    let mut exact = true;
    let mut alternatives = Vec::new();
    for outcome in step.plan.iter().flat_map(|plan| &plan.outcomes) {
        match feasibility(step, outcome, steps, results) {
            Feasibility::Impossible => continue,
            Feasibility::Unknown => exact = false,
            Feasibility::Possible => {}
        }
        alternatives.push(outcome.clone());
    }
    let mut row = StepResult {
        step: step.id.clone(),
        question: step.question.clone(),
        subject: step.subject.clone(),
        requires: step.requires.clone(),
        branch: branch(step, results),
        signal: None,
        stop: Stop::Unsupported,
        evidence: Vec::new(),
        excluded: Vec::new(),
        alternatives,
    };
    row.requires.sort_by(|a, b| a.step.cmp(&b.step));
    row.alternatives.sort_by(|a, b| a.signal.cmp(&b.signal));
    for o in &mut row.alternatives {
        o.requires.sort_by(|a, b| a.step.cmp(&b.step));
    }
    let mut fixed = None;
    let mut expires = u64::MAX;
    if let Some(plan) = &step.plan
        && matches!(row.branch, Branch::Missing | Branch::Waiting)
    {
        let observation = observe(case, step, plan);
        expires = observation.expires;
        fixed = observation.signal.as_ref().ok().cloned();
        if row.branch == Branch::Missing {
            row.evidence = observation.evidence;
            row.excluded = observation.excluded;
            row.branch = match observation.signal {
                Ok(signal) => {
                    let branch = interpret(&signal, plan, &row, results);
                    row.signal = Some(signal);
                    branch
                }
                Err(branch) => branch,
            };
            if row.alternatives.is_empty()
                && matches!(
                    row.branch,
                    Branch::Missing | Branch::Expired | Branch::Conflict
                )
            {
                row.branch = Branch::Unsupported;
            }
        }
    }
    // A settled answer depends on its actual signal. For an open question
    // include gates that can change the advertised alternatives, even if the
    // gate currently rules one out. Each parent already includes its own basis.
    for condition in step.requires.iter().chain(
        step.plan
            .iter()
            .flat_map(|p| &p.outcomes)
            .filter(|o| fixed.as_ref().is_none_or(|s| *s == o.signal))
            .flat_map(|o| &o.requires),
    ) {
        expires = expires.min(results[&condition.step].expires);
    }
    let mut suggestion = None;
    row.stop = match row.branch {
        Branch::Pass | Branch::Violation => Stop::Complete,
        Branch::Waiting => Stop::AwaitPrerequisite,
        Branch::PrerequisiteConflict | Branch::ResolutionConflict => Stop::ReviewConflict,
        Branch::Unresolved => Stop::InspectLocalFinding,
        Branch::NotApplicable => Stop::BranchClosed,
        Branch::Unsupported => Stop::Unsupported,
        Branch::Missing | Branch::Expired | Branch::Conflict => {
            let plan = step.plan.as_ref().expect("observation branches have plans");
            match authorized(case, &row, plan) {
                Ok(permit) => {
                    suggestion = Some(request(case, &row, plan, permit, exact, expires));
                    Stop::RequestEvidence
                }
                Err(stop) => stop,
            }
        }
    };
    if matches!(row.stop, Stop::Complete | Stop::BranchClosed) {
        row.alternatives.clear();
    }
    let assessment = Assessment {
        branch: row.branch,
        fixed,
        expires,
    };
    (row, suggestion, assessment)
}

fn finding(row: &StepResult, suggestion: Option<&Request>) -> Option<Finding> {
    let (verdict, reason) = match row.branch {
        Branch::NotApplicable | Branch::Unresolved => return None,
        Branch::Pass => (Verdict::Clear, "The scoped evidence satisfies the check."),
        Branch::Violation => (
            Verdict::Block,
            "The scoped evidence establishes a violation.",
        ),
        Branch::Missing => (
            Verdict::Hold,
            "The required observation is missing at this cut.",
        ),
        Branch::Expired => (
            Verdict::Hold,
            "The observation is outside its freshness window.",
        ),
        Branch::Conflict => (
            Verdict::Hold,
            "The evidence conflicts. Installation state and observer identity are required.",
        ),
        Branch::PrerequisiteConflict => (
            Verdict::Hold,
            "The observed signal contradicts a required condition.",
        ),
        Branch::ResolutionConflict => (
            Verdict::Hold,
            "Current installation evidence conflicts with the remaining evidence.",
        ),
        Branch::Unsupported => (Verdict::Hold, "This continuation is unsupported."),
        Branch::Waiting => (Verdict::Hold, "A prerequisite is unresolved."),
    };
    let next = match row.stop {
        Stop::Complete => "Retain the scoped conclusion.",
        Stop::ReviewConflict => {
            "Check the conflicting evidence and its prerequisites before continuing."
        }
        Stop::TimeLimit => "The observation window ended. Review the deadline.",
        Stop::PermissionRequired => "No current permission covers the required observation.",
        Stop::InsufficientBudget => "The remaining budget cannot cover this observation.",
        Stop::Unsupported => "Keep this continuation open.",
        Stop::AwaitPrerequisite => "Resolve the prerequisite before evaluating this check.",
        Stop::RequestEvidence => &suggestion.expect("request has a permit").operation,
        Stop::BranchClosed | Stop::InspectLocalFinding => return None,
    };
    Some(Finding::new(
        format!("guide-{}", row.step),
        &row.subject,
        &row.step,
        verdict,
        format!("{} {reason}", row.question),
        row.evidence.clone(),
        next,
    ))
}

/// Unknown counts remove the corresponding comparison for the whole choice.
/// Pairwise fallbacks can produce a non-transitive comparator under mixed data.
fn rank(requests: &mut [Request]) {
    let counts = requests.iter().all(|r| r.separates.is_some());
    let splits = requests.iter().all(|r| r.mandatory_split.is_some());
    let subjects = requests.iter().all(|r| r.affected_mandatory.is_some());
    requests.sort_by_key(|r| {
        (
            std::cmp::Reverse(counts.then_some(r.separates)),
            std::cmp::Reverse(splits.then_some(r.mandatory_split)),
            std::cmp::Reverse(subjects.then_some(r.affected_mandatory)),
            r.authorization.as_ref().map(|a| a.cost),
            r.step.clone(),
        )
    });
}

fn finish(report: &mut Report) {
    report.findings.sort_by_key(|f| match f.verdict {
        Verdict::Block => 0,
        Verdict::Hold => 1,
        Verdict::Clear => 2,
    });
    report.decision = Verdict::all(report.findings.iter().map(|f| f.verdict));
    rank(&mut report.ranked);
    report.next = report.ranked.first().cloned();
}

pub(super) fn investigation(case: &Investigation) -> Result<Report> {
    let order = validate::order(case)?;
    let steps: Steps<'_> = order.iter().map(|&s| (s.id.as_str(), s)).collect();
    let mut results = Results::new();
    let mut report = Report {
        decision: Verdict::Hold,
        findings: Vec::new(),
        focus: Focus::Investigation(case.selected.clone()),
        version: case.procedure.version.clone(),
        symptom: case.procedure.symptom.clone(),
        required_steps: vec![],
        steps: Vec::new(),
        ranked: Vec::new(),
        next: None,
        receipt: None,
    };
    report
        .required_steps
        .clone_from(&case.procedure.required_steps);
    report.required_steps.sort();
    for step in order {
        let (row, suggestion, assessment) = step_result(case, step, &results, &steps);
        results.insert(step.id.clone(), assessment);
        report.findings.extend(finding(&row, suggestion.as_ref()));
        report.ranked.extend(suggestion);
        report.steps.push(row);
    }
    finish(&mut report);
    if let Some(ticket) = &case.ticket {
        report.receipt = Some(Receipt {
            ticket: ticket.clone(),
            reviewed_at: case.now,
            decision: report.decision,
            next_step: report.next.as_ref().map(|r| r.step.clone()),
            report_revision: fingerprint(&("guide-receipt-2", case.canonical(), &report))?,
        });
    }
    Ok(report)
}

pub(super) fn local(rows: &[Finding], result_revision: Option<&str>) -> Result<Report> {
    validate::findings(rows)?;
    let mut rows = rows.to_vec();
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    let focus = Focus::LocalReview {
        revision: match result_revision {
            Some(id) => id.to_owned(),
            None => fingerprint(&rows)?,
        },
    };
    let mut report = Report {
        decision: Verdict::Hold,
        findings: rows,
        focus: focus.clone(),
        version: "local-review-1".into(),
        symptom: "Review supplied findings".into(),
        required_steps: vec![],
        steps: Vec::new(),
        ranked: Vec::new(),
        next: None,
        receipt: None,
    };
    for f in &report.findings {
        let (branch, stop) = match f.verdict {
            Verdict::Block => (Branch::Violation, Stop::Complete),
            Verdict::Clear => (Branch::Pass, Stop::Complete),
            Verdict::Hold => {
                let operation = if f.witnesses.is_empty() {
                    "Identify the missing evidence in this finding and its stated next check."
                } else {
                    "Compare this finding's cited evidence with its stated next check."
                };
                report.ranked.push(Request {
                    step: f.id.clone(),
                    subject: f.subject.clone(),
                    focus: focus.clone(),
                    requires: Vec::new(),
                    operation: operation.into(),
                    owner: None,
                    authorization: None,
                    local_check: Some(LocalCheck {
                        stage: f.stage.clone(),
                        references: f.witnesses.clone(),
                        stated_need: f.next.clone(),
                    }),
                    alternatives: Vec::new(),
                    separates: None,
                    mandatory_split: None,
                    affected_mandatory: None,
                });
                (Branch::Unresolved, Stop::InspectLocalFinding)
            }
        };
        report.steps.push(StepResult {
            step: f.id.clone(),
            subject: f.subject.clone(),
            question: f.stage.clone(),
            requires: Vec::new(),
            branch,
            signal: None,
            stop,
            evidence: f.witnesses.clone(),
            excluded: Vec::new(),
            alternatives: Vec::new(),
        });
    }
    finish(&mut report);
    Ok(report)
}
