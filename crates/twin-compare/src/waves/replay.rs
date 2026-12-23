use super::{proof::Track, *};

/// Verify a standalone history. The caller supplies the independent frozen identity via
/// evaluate_bound when integrating a forecast from a separate preflight.
pub fn evaluate(input: &Input) -> Result<Report> {
    evaluate_bound(input, &input.forecast.preflight)
}

pub fn evaluate_bound(input: &Input, preflight: &str) -> Result<Report> {
    let mut input = input.at_cut()?;
    let order = input.validate()?;
    input.normalize();
    let binding =
        if input.forecast.preflight == preflight && input.sealed == fingerprint(&input.forecast)? {
            Clear
        } else {
            Block
        };
    let mut duplicates = BTreeSet::new();
    let mut repeat_deliveries = vec![];
    // Canonical order is event content first, delivery last. Keep the earliest copy.
    for row in std::mem::take(&mut input.receipts) {
        if input
            .receipts
            .last()
            .is_some_and(|previous| previous.same_event(&row))
        {
            duplicates.insert(row.id.clone());
            repeat_deliveries.push(Delivery {
                id: row.id.clone(),
                at: row.at,
                received_at: row.received_at.unwrap_or(row.at),
                content: row.content()?,
            });
        } else {
            input.receipts.push(row);
        }
    }
    let mut conflicts: BTreeSet<_> = input
        .receipts
        .windows(2)
        .filter_map(|w| (w[0].id == w[1].id).then_some(w[0].id.clone()))
        .collect();
    check_receipts::consolidate(
        &mut input,
        &mut duplicates,
        &mut repeat_deliveries,
        &mut conflicts,
    )?;
    let timeline = events(&input);
    let mut findings = vec![];
    if binding != Clear {
        findings.push(Finding::new(
            "waves-forecast",
            "forecast",
            "binding",
            binding,
            "The frozen technical identity or wave forecast changed.",
            vec![input.forecast.revision.clone(), input.sealed.clone()],
            "Obtain a fresh decision against the changed technical record.",
        ));
    }
    let mut results = BTreeMap::new();
    for id in order {
        let step = input
            .forecast
            .steps
            .iter()
            .find(|s| s.id == id)
            .expect("validated predecessor order");
        let mut track = Track {
            input: &input,
            step,
            rows: input.receipts.iter().filter(|r| r.step == id).collect(),
            conflicts: &conflicts,
            coherent: true,
        };
        let mut unresolved = step.unresolved(&input.receipts, &track.rows, &conflicts);
        unresolved.extend(disputed_support(&id, &timeline, |key| conflicts.contains(key)).cloned());
        unresolved.sort();
        unresolved.dedup();
        track.coherent = unresolved.is_empty();
        let result = track.review(&results, binding, unresolved, &mut findings)?;
        results.insert(id, result);
    }
    let steps: Vec<_> = results.into_values().collect();
    let decision = Verdict::all(steps.iter().map(|s| s.decision));
    Ok(Report {
        decision,
        findings,
        forecast: input.forecast,
        sealed: input.sealed,
        binding,
        as_of: input.as_of,
        steps,
        receipts: input.receipts,
        check_receipts: input.check_receipts,
        histories: input.histories,
        barriers: input.barriers,
        duplicates: duplicates.into_iter().collect(),
        repeat_deliveries,
        conflicts: conflicts.into_iter().collect(),
        timeline,
    })
}

fn events(input: &Input) -> Vec<Event> {
    let mut timeline = vec![];
    let mut add = |at: u64, received: Option<u64>, step: &str, id: &str, kind: EventKind| {
        timeline.push(Event {
            at,
            received_at: Some(received.unwrap_or(at)),
            step: step.to_owned(),
            id: id.to_owned(),
            kind,
        })
    };
    for r in &input.receipts {
        add(
            r.at,
            r.received_at,
            &r.step,
            &r.id,
            EventKind::Receipt(r.outcome),
        );
    }
    for r in &input.check_receipts {
        add(
            r.at,
            r.received_at,
            &r.step,
            &r.id,
            EventKind::CheckReceipt(r.phase, r.outcome),
        );
    }
    for h in &input.histories {
        add(h.at, h.received_at, &h.step, &h.id, EventKind::History);
    }
    for b in &input.barriers {
        add(b.at, b.received_at, &b.step, &b.id, EventKind::Barrier);
    }
    for cp in &input.checkpoints {
        add(
            cp.sample.end(),
            cp.received_at,
            &cp.step,
            &cp.id,
            EventKind::Checkpoint(cp.phase),
        );
        if let Some(o) = &cp.acceptance {
            add(
                o.at,
                o.received_at,
                &cp.step,
                &cp.id,
                EventKind::Owner(o.verdict),
            );
        }
    }
    timeline.sort_by(|a, b| (a.at, &a.step, &a.id, a.kind).cmp(&(b.at, &b.step, &b.id, b.kind)));
    timeline
}

// A check ID can collide with another kind of event, even in another step.
// Keep both on the timeline and withhold credit from both uses of the ID.
fn disputed_support<'a>(
    id: &'a str,
    timeline: &'a [Event],
    disputed: impl Fn(&str) -> bool + 'a,
) -> impl Iterator<Item = &'a String> {
    timeline
        .iter()
        .filter(move |e| {
            e.step == id
                && matches!(
                    e.kind,
                    EventKind::History | EventKind::Barrier | EventKind::Checkpoint(_)
                )
                && disputed(&e.id)
        })
        .map(|e| &e.id)
}

impl Report {
    // Evaluation collects the immutable conflict index from a sorted set.
    pub(crate) fn disputed(&self, key: &str) -> bool {
        self.conflicts
            .binary_search_by(|id| id.as_str().cmp(key))
            .is_ok()
    }

    /// A receipt can establish an event even when its separate settlement
    /// evidence cannot establish the current state.
    pub fn has_disputed_support(&self, id: &str) -> bool {
        disputed_support(id, &self.timeline, |key| self.disputed(key))
            .next()
            .is_some()
    }

    /// Undisputed negative evidence can survive a broken history elsewhere.
    /// A root names itself. Attribute descendants only through a coherent
    /// family with the requested root, actor, scope, action and attempt.
    pub fn installation_failures(&self, id: &str, operation: &str, attempt: u32) -> Vec<&Receipt> {
        let Some(step) = self.forecast.steps.iter().find(|s| s.id == id) else {
            return Vec::new();
        };
        if self.binding != Clear {
            return Vec::new();
        }
        let mut rows: Vec<_> = self
            .receipts
            .iter()
            .filter(|r| {
                r.step == id
                    && r.scope == step.scope
                    && r.actor == step.actor
                    && r.action == Action::Install
                    && r.attempt == attempt
                    && !self.disputed(&r.id)
            })
            .collect();
        if !rows
            .iter()
            .any(|r| r.parent.is_none() && r.operation == operation)
        {
            return Vec::new();
        }
        let linked = step
            .unresolved(&self.receipts, &rows, &BTreeSet::new())
            .is_empty();
        rows.retain(|r| {
            r.outcome == Outcome::Failed
                && if r.parent.is_some() {
                    linked
                } else {
                    r.operation == operation
                }
        });
        rows
    }

    /// Return this step's admitted receipts only when the forecast and the
    /// entire step's operation lineage agree. An empty step has no proof.
    pub fn coherent_receipts(&self, id: &str) -> Option<Vec<&Receipt>> {
        if self.binding != Clear {
            return None;
        }
        let step = self.forecast.steps.iter().find(|s| s.id == id)?;
        let rows: Vec<_> = self.receipts.iter().filter(|r| r.step == id).collect();
        let conflicts = self.conflicts.iter().cloned().collect();
        step.unresolved(&self.receipts, &rows, &conflicts)
            .is_empty()
            .then_some(rows)
    }
}

impl Step {
    fn unresolved(
        &self,
        receipts: &[Receipt],
        rows: &[&Receipt],
        conflicts: &BTreeSet<String>,
    ) -> Vec<String> {
        let mut bad = BTreeSet::new();
        let mut operations: BTreeMap<&str, &Receipt> = BTreeMap::new();
        let mut attempts = BTreeMap::new();
        for &r in rows {
            if conflicts.contains(&r.id)
                || r.scope != self.scope
                || r.actor != self.actor
                || receipts
                    .iter()
                    .any(|a| a.operation == r.operation && a.step != r.step)
            {
                bad.insert(r.id.clone());
            }
            if let Some(prev) = operations.insert(&r.operation, r)
                && (prev.action, prev.attempt, prev.issued_at, &prev.parent)
                    != (r.action, r.attempt, r.issued_at, &r.parent)
            {
                bad.extend([r.id.clone(), prev.id.clone()]);
            }
            if r.parent.is_none()
                && let Some(prev) = attempts.insert((r.action, r.attempt), r)
                && prev.operation != r.operation
            {
                bad.extend([r.id.clone(), prev.id.clone()]);
            }
        }
        for r in rows {
            if let Some(parent) = &r.parent
                && !operations.get(parent.as_str()).is_some_and(|p| {
                    p.action == r.action && p.attempt == r.attempt && p.issued_at < r.issued_at
                })
            {
                bad.insert(r.id.clone());
            }
        }
        let mut previous: Option<&Receipt> = None;
        for r in attempts.values() {
            if let Some(prev) = previous
                && prev.action == r.action
                && prev.issued_at >= r.issued_at
            {
                bad.extend([r.id.clone(), prev.id.clone()]);
            }
            previous = Some(r);
        }
        bad.into_iter().collect()
    }
}

impl Track<'_> {
    /// Observations are closed intervals. Compare each failed predicate's own
    /// evidence window against the common interval claimed for restoration.
    fn contradictions(
        &self,
        cp: &Checkpoint,
        observations: &[CheckpointProof],
    ) -> BTreeSet<String> {
        // A recovered service is claimed only over the two measurements'
        // common interval. A candidate or baseline makes independent claims
        // over its full installation and service samples.
        let (state_window, workload_window) = if cp.phase == Phase::Recovery {
            let Some(span) = cp.sample.overlap() else {
                return BTreeSet::new();
            };
            (span, span)
        } else {
            ([cp.sample.from, cp.sample.through], cp.sample.workload())
        };
        let touches = |window: Option<[u64; 2]>, [start, end]: [u64; 2]| {
            window.is_some_and(|[lo, hi]| lo <= end && start <= hi)
        };
        observations
            .iter()
            .filter(|other| {
                if other.id == cp.id
                    || other.scope != cp.scope
                    || other.scope != self.step.scope
                    || self.conflicts.contains(&other.id)
                    || self.conflicts.contains(&cp.id)
                {
                    return false;
                }
                // A candidate path label may fail its own expectation but
                // match the restored path. Compare the supplied identity to
                // the recovery target, preserving independent path failures.
                let incompatible_path =
                    other.service_observer == self.step.service_observer
                        && other
                            .checks
                            .iter()
                            .zip(&self.step.subjects)
                            .any(|(check, subject)| {
                                let Some(actual) = &check.evidence else {
                                    return false;
                                };
                                if actual.identity != subject.identity
                                    || actual.terminal != subject.terminal
                                {
                                    return false;
                                }
                                if let Some(plan) = &subject.transaction {
                                    if actual.transaction.as_ref() != Some(&plan.operation) {
                                        return false;
                                    }
                                    if actual.path_reference.as_ref().is_some_and(|p| {
                                        p != &plan.for_phase(cp.phase).path_reference
                                    }) {
                                        return true;
                                    }
                                }
                                actual.path == Block
                            });
                let service = ([other.identity, other.service, other.isolation].contains(&Block)
                    || incompatible_path)
                    && touches(other.service_window, workload_window);
                // An installation can match its own phase while contradicting
                // the recovery generation on the very same peer and tick.
                let incompatible_peer = other.installation_observer
                    == self.step.installation_observer
                    && other
                        .installations
                        .iter()
                        .zip(&self.step.peers)
                        .any(|(seen, peer)| {
                            let target = match cp.phase {
                                Phase::Before => &peer.before,
                                Phase::Candidate => &peer.candidate,
                                Phase::Recovery => &peer.recovery,
                            };
                            seen.actual.as_ref().is_some_and(|v| v != target)
                        });
                let state = (other.sessions == Block
                    || incompatible_peer
                    || (other.phase == cp.phase && other.installed == Block))
                    && touches(other.installation_window, state_window);
                let failed_check = !other.failed_workflow_checks.is_empty()
                    && (touches(other.service_window, workload_window)
                        || touches(other.installation_window, state_window));
                service || state || failed_check
            })
            .flat_map(|p| {
                std::iter::once(p.id.clone())
                    .chain(p.failed_workflow_checks.iter().map(|r| r.id.clone()))
            })
            .collect()
    }

    fn review(
        &self,
        previous: &BTreeMap<String, StepResult>,
        binding: Verdict,
        unresolved: Vec<String>,
        findings: &mut Vec<Finding>,
    ) -> Result<StepResult> {
        let step = self.step;
        let mut note =
            |stage: &str, verdict: Verdict, reason: &str, witnesses: Vec<String>, next: &str| {
                findings.push(Finding::new(
                    format!("waves-{stage}-{}", step.id),
                    &step.id,
                    stage,
                    verdict,
                    reason,
                    witnesses,
                    next,
                ));
            };
        if !self.coherent {
            note(
                "receipt",
                Hold,
                "Receipt content, operation lineage or scope conflicts.",
                unresolved,
                "Reconcile immutable operation and receipt identities with the scoped controller history.",
            );
        }
        // Use the latest possible first issue for freshness, and require even
        // the earliest possible issue to follow every prerequisite strictly.
        let issues = issue_windows(step, &self.input.receipts, &self.input.histories, |id| {
            self.conflicts.contains(id)
        });
        let first = issues.iter().map(|w| w.upper).min();
        let issued_after = |tick| {
            issues
                .iter()
                .all(|w| w.lower.is_some_and(|lo| tick < lo && lo <= w.upper))
        };
        let issue_known = issues.iter().map(|w| w.known).max().unwrap_or(0);
        let mut paused = BTreeSet::new();
        for dep in &step.dependencies {
            let parent = &previous[dep];
            if parent.decision != Clear || parent.decision_at.is_none_or(|t| !issued_after(t)) {
                paused.insert(dep.clone());
                paused.extend(parent.paused_by.iter().cloned());
            }
        }
        let paused_by: Vec<_> = paused.into_iter().collect();
        if !paused_by.is_empty() {
            note(
                "pause",
                Hold,
                "Acceptance of the required predecessor before every action in this wave is unproven.",
                paused_by.clone(),
                "Recheck the affected predecessor and obtain its independent acceptance before continuation.",
            );
        }
        let cps: Vec<_> = self
            .input
            .checkpoints
            .iter()
            .filter(|c| c.step == step.id)
            .collect();
        let (mut checkpoints, mut support): (Vec<_>, Vec<_>) = cps
            .iter()
            .map(|c| self.checkpoint(c, binding))
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .unzip();
        let checks = self.check_evidence(&mut checkpoints, binding, issued_after);
        let check_gate = required(checks.unresolved.is_empty());
        if check_gate != Clear {
            note(
                "check-receipt",
                Hold,
                "A workflow check is missing, disputed, late or unverified for its named measurement.",
                checks.unresolved.into_iter().collect(),
                "Check the workflow, observer, result key, operation and original delivery time for each named checkpoint.",
            );
        }
        for (cp, metadata) in cps.iter().zip(&mut support) {
            metadata.contradictions = self.contradictions(cp, &checkpoints);
        }
        for (p, metadata) in checkpoints.iter_mut().zip(&support) {
            if !metadata.contradictions.is_empty() {
                p.contradictory_evidence = metadata.contradictions.iter().cloned().collect();
                if p.sustained.is_some() {
                    p.sustained = Some(Block);
                }
                if p.accepted == Clear {
                    p.accepted = Hold;
                }
            }
        }
        let cut = first.unwrap_or(self.input.as_of);
        let baselines = cps
            .iter()
            .zip(&checkpoints)
            .filter(|(_, p)| p.phase == Phase::Before && p.at < cut);
        let latest_baseline = baselines.clone().map(|(_, p)| p.at).max();
        let before = baselines.filter(|(_, p)| Some(p.at) == latest_baseline);
        let before_status = Verdict::all(before.clone().map(|(cp, p)| {
            Verdict::all([
                required(
                    cut - cp.sample.earlier_end() <= step.max_age
                        && cp.received_at.unwrap_or(cp.sample.end()) < cut
                        && issued_after(cp.received_at.unwrap_or(cp.sample.end())),
                ),
                p.reported,
                p.measured,
                p.check_receipt.unwrap_or(Clear),
                required(p.contradictory_evidence.is_empty()),
            ])
        }));
        if before_status != Clear {
            note(
                "before",
                before_status,
                "A successful, fresh baseline delivered before every action is unproven.",
                before.map(|(_, p)| p.id.clone()).collect(),
                "Obtain a scoped independent baseline before the first action.",
            );
        }
        let uncertain: Vec<_> = issues
            .iter()
            .filter(|w| w.lower_witness != Some(w.upper_witness))
            .collect();
        if !uncertain.is_empty() {
            let mut evidence = Vec::new();
            for w in &uncertain {
                evidence.push(w.operation.to_owned());
                evidence.push(w.upper_witness.to_owned());
                evidence.extend(w.lower_witness.map(str::to_owned));
            }
            let ordered = uncertain
                .iter()
                .all(|w| w.lower.is_some_and(|lo| lo <= w.upper))
                && before_status == Clear
                && paused_by.is_empty()
                && issue_known <= step.deadline;
            note(
                "chronology",
                required(ordered),
                if ordered {
                    "Scoped histories bound the issue of work without a separate receipt."
                } else {
                    "The issue of every operation after its prerequisites could not be established by the deadline."
                },
                evidence,
                "Check issue receipts or a complete earlier history covering all known work before each new operation.",
            );
        }
        let mut failed: Vec<_> = self
            .rows
            .iter()
            .filter(|r| {
                self.valid(r) && !self.conflicts.contains(&r.id) && r.outcome == Outcome::Failed
            })
            .map(|r| r.id.clone())
            .collect();
        failed.extend(
            checkpoints
                .iter()
                .filter(|p| p.measured == Block || p.accepted == Block)
                .map(|p| p.id.clone()),
        );
        for id in checks.failed {
            if !failed.contains(&id) {
                failed.push(id);
            }
        }
        let failures = if failed.is_empty() { Clear } else { Block };
        if failures == Block {
            note(
                "failure",
                Block,
                "A mandatory action, observation or owner decision failed. Later restoration preserves this failure.",
                failed,
                "Review the failed evidence separately from the latest measured state.",
            );
        }
        let latest = self
            .rows
            .iter()
            .copied()
            .filter(|r| r.parent.is_none() && self.valid(r))
            .max_by_key(|r| (r.issued_at, r.at));
        let reported = latest.map_or(Hold, |r| self.reported(&r.operation, r.action, u64::MAX));
        if let Some(root) = latest.filter(|r| r.action == Action::Compensate)
            && !cps.iter().any(|cp| {
                cp.phase == Phase::Recovery
                    && cp.scope == step.scope
                    && cp.operation.as_ref() == Some(&root.operation)
                    && cp.sample.start() > root.at
            })
        {
            note(
                "rollback",
                Hold,
                "The latest compensation lacks a subsequent recovery checkpoint.",
                vec![root.id.clone()],
                "Verify installed revisions and obtain a fresh independent service and isolation check after rollback.",
            );
        }
        let mut installed = Hold;
        let mut measured = Hold;
        let mut accepted = Hold;
        let mut decision_at = None;
        let mut remaining = BTreeSet::new();
        let mut ready = Hold;
        if let Some(((cp, p), metadata)) = cps
            .iter()
            .zip(&checkpoints)
            .zip(&support)
            .rev()
            .find(|((_, p), _)| p.phase != Phase::Before)
        {
            installed = p.installed;
            measured = p.measured;
            accepted = p.accepted;
            decision_at = metadata.ready.map(|t| t.max(issue_known).max(checks.known));
            if !metadata.settlements.is_empty() {
                let mut witnesses: Vec<_> = metadata.settlements.iter().cloned().collect();
                witnesses.extend(p.effects.witness.iter().cloned());
                witnesses.push(p.id.clone());
                note(
                    "settlement",
                    Verdict::all([
                        p.effects.bounded,
                        required(decision_at.is_some_and(|t| t <= step.deadline)),
                    ]),
                    "The final operation list relies on earlier explicit settlements. Their delivery times constrain continuation.",
                    witnesses,
                    "Check the delivery time of each settlement against the deadline and the first dependent action.",
                );
            }
            remaining.extend(metadata.contradictions.iter().cloned());
            remaining.extend(p.effects.remaining.iter().cloned());
            remaining.extend(self.reopened_by(cp, p));
            let relevant = latest.is_some_and(|r| {
                p.operation.as_ref() == Some(&r.operation) && r.action == Action::Install
            });
            let timing = self.input.as_of - cp.sample.earlier_end() <= step.max_age
                && decision_at.is_some_and(|at| at <= step.deadline);
            ready = Verdict::all([
                required(p.phase == Phase::Candidate && relevant && timing && remaining.is_empty()),
                p.reported,
                p.measured,
                p.accepted,
                p.effects.bounded,
            ]);
            if ready != Clear {
                let (why, next) = diagnosis(p, timing, !remaining.is_empty());
                let mut references = p.contradictory_evidence.clone();
                references.push(p.id.clone());
                note("observation", ready, why, references, next);
            }
        } else {
            remaining.extend(self.rows.iter().map(|r| r.operation.clone()));
            note(
                "observation",
                Hold,
                "No post-action observation was admitted.",
                remaining.iter().cloned().collect(),
                "Read effective revisions on every peer and run independent service checks.",
            );
        }
        let recovery = if let Some(((cp, p), metadata)) = cps
            .iter()
            .zip(&checkpoints)
            .zip(&support)
            .rev()
            .find(|((_, p), _)| p.phase == Phase::Recovery)
        {
            let mut reopened_by = self.reopened_by(cp, p);
            reopened_by.extend(metadata.contradictions.iter().cloned());
            reopened_by.sort();
            reopened_by.dedup();
            let sustained = Verdict::all([
                p.sustained.unwrap_or(Hold),
                required(
                    reopened_by.is_empty()
                        && self.input.as_of - cp.sample.earlier_end() <= step.max_age,
                ),
                required(binding == Clear),
            ]);
            let mut evidence = vec![p.id.clone()];
            evidence.extend(reopened_by.iter().cloned());
            evidence.extend(p.effects.witness.iter().cloned());
            evidence.extend(metadata.settlements.iter().cloned());
            let reason = if !metadata.contradictions.is_empty() {
                "An independently measured failure intersects the claimed recovery interval."
            } else if !reopened_by.is_empty() {
                "Subsequent evidence reopened the earlier recovery checkpoint."
            } else if p.installed == Clear && p.service == Block {
                "Configuration was restored while the transaction still failed."
            } else if p.effects.bounded != Clear {
                "The earlier operation set can still affect the recovered scope."
            } else if sustained == Clear {
                "Restoration met the owner criteria for this observed interval only."
            } else {
                "Restoration lacks a fresh, stable and accepted independent measurement."
            };
            let next = if !metadata.contradictions.is_empty() {
                "Verify repair and measure a fresh stability interval strictly after the last failed observation."
            } else if sustained == Clear {
                "Keep the finite recovery observation separate from deployment clearance."
            } else {
                "Verify the queue or an enforced generation floor and repeat independent checks over the stability interval."
            };
            note("recovery", sustained, reason, evidence, next);
            Some(Recovery {
                checkpoint: p.id.clone(),
                configuration: p.installed,
                service: p.service,
                observed: p.measured,
                sustained,
                reopened_by,
                known_incident: step.known_incident,
                incident: step.known_incident.then_some(if sustained == Clear {
                    Incident::RecoveredForInterval
                } else {
                    Incident::Open
                }),
                joint_interval: cp.sample.overlap(),
                interval: cp
                    .sample
                    .overlap()
                    .unwrap_or([cp.sample.from, cp.sample.through]),
            })
        } else {
            None
        };
        let decision = Verdict::all([
            binding,
            step.predicted,
            required(self.coherent && paused_by.is_empty()),
            before_status,
            check_gate,
            failures,
            reported,
            ready,
        ]);
        if decision != Clear {
            decision_at = None;
        }
        if step.predicted != Clear {
            note(
                "forecast",
                step.predicted,
                "The sealed prediction did not clear this step.",
                vec![self.input.sealed.clone()],
                "Reconcile the protected population and prediction against the frozen record.",
            );
        }
        Ok(StepResult {
            id: step.id.clone(),
            target: step.scope.target.clone(),
            predicted: step.predicted,
            reported,
            installed,
            measured,
            accepted,
            decision,
            paused_by,
            checkpoints,
            remaining: remaining.into_iter().collect(),
            decision_at,
            recovery,
        })
    }
}

fn diagnosis(p: &CheckpointProof, timing: bool, pending: bool) -> (&'static str, &'static str) {
    if !p.contradictory_evidence.is_empty() {
        (
            "Other verified evidence conflicts during this measurement interval.",
            "Resolve the overlapping evidence and take a fresh independent measurement.",
        )
    } else if !p.installation_usable
        && p.last_effect_at
            .is_some_and(|t| p.installation_window.is_some_and(|w| w[0] <= t))
    {
        (
            "Installation evidence starts before or at the last effective action or fence.",
            "Read all peer revisions after the effective action or barrier.",
        )
    } else if !p.installation_usable {
        (
            "Installation evidence lacks the required scope or observer.",
            "Check the exact installation scope and independent observer.",
        )
    } else if p.installed != Clear {
        (
            "The required installed peer revisions did not match the forecast.",
            "Read the effective state independently on each missing or divergent peer.",
        )
    } else if !p.service_usable
        && p.last_effect_at
            .is_some_and(|t| p.service_window.is_some_and(|w| w[0] <= t))
    {
        (
            "Service evidence starts before or at the last effective action or fence.",
            "Repeat the transaction after the effective action or barrier and cover the stability interval.",
        )
    } else if !p.service_usable {
        (
            "Service evidence lacks the required scope or independent observer.",
            "Verify the workload observer and checkpoint scope before using the result.",
        )
    } else if p.identity == Hold {
        (
            "The required identity evidence is missing or incomplete.",
            "Supply each protected subject and its exact terminal.",
        )
    } else if p.identity != Clear {
        (
            "The performing workload or terminal did not match the protected population.",
            "Verify each original and new workload identity at the intended terminal.",
        )
    } else if p.checks.iter().any(|c| {
        c.comparison
            .as_ref()
            .is_some_and(|t| t.operation_matches != Clear)
    }) {
        (
            "The named transaction is missing or differs from the reviewed operation.",
            "Repeat the exact transaction for the protected workload at this checkpoint.",
        )
    } else if p.path != Clear {
        (
            "The observed path differs from or cannot verify the predicted path.",
            "Compare ingress, selected peer and forwarding generation at this checkpoint.",
        )
    } else if p.service != Clear {
        (
            "The path succeeded but a transaction or service threshold was not verified.",
            "Repeat an independent fresh-session transaction and inspect the application stage and downstream latency.",
        )
    } else if p.sessions != Clear || p.isolation != Clear {
        (
            "Protected isolation or session handling remains unresolved or failed.",
            "Verify denied flows, continuing sessions, drain and peer replication independently.",
        )
    } else if p.reported != Clear {
        (
            "The imported action did not establish successful completion.",
            "Reconcile the exact attempt and operation with the authoritative controller history.",
        )
    } else if pending {
        (
            "Prior work may still change the measured state.",
            "Verify all attempts and children or a scope-wide enforced barrier, then measure again.",
        )
    } else if p.accepted != Clear {
        (
            "The named owner has not accepted this exact successful observation.",
            "Obtain the named owner decision for the measured result fingerprint.",
        )
    } else if !timing {
        (
            "The decision or measurement is outside its permitted interval.",
            "Recheck the deadline and obtain fresh independent evidence.",
        )
    } else {
        (
            "Restoration does not establish successful installation of the candidate.",
            "Review candidate installation and recovery independently.",
        )
    }
}
