use super::*;

pub(super) struct Track<'a> {
    pub input: &'a Input,
    pub step: &'a Step,
    pub rows: Vec<&'a Receipt>,
    pub conflicts: &'a BTreeSet<String>,
    pub coherent: bool,
}

/// Private proof bookkeeping. Public results retain all raw histories and
/// name cumulative settlement and overlap witnesses in the scoped findings.
pub(super) struct Support {
    pub ready: Option<u64>,
    pub settlements: BTreeSet<String>,
    pub contradictions: BTreeSet<String>,
}

fn matched(ok: bool) -> Verdict {
    if ok { Clear } else { Block }
}

// Timing gates a positive claim about the resulting state. A scoped failure
// remains an observation of its original interval, even across a later effect.
fn after_effect(value: Verdict, usable: bool) -> Verdict {
    Verdict::all([value, required(usable)])
}

impl Track<'_> {
    pub fn valid(&self, r: &Receipt) -> bool {
        r.scope == self.step.scope && r.actor == self.step.actor
    }

    /// A positive report is a claim about this exact root operation only.
    pub fn reported(&self, operation: &str, action: Action, before: u64) -> Verdict {
        let rows = self.rows.iter().copied().filter(|r| {
            self.valid(r)
                && !self.conflicts.contains(&r.id)
                && r.at < before
                && r.operation == operation
                && r.action == action
                && r.parent.is_none()
        });
        let mut completed = None;
        let mut timeout = None;
        for r in rows {
            match r.outcome {
                Outcome::Failed => return Block,
                Outcome::Completed => completed = completed.max(Some(r.at)),
                Outcome::TimedOut => timeout = timeout.max(Some(r.at)),
                _ => {}
            }
        }
        required(completed.is_some() && completed > timeout)
    }

    pub fn trusted_history(&self, h: &History) -> bool {
        h.step == self.step.id
            && !self.conflicts.contains(&h.id)
            && h.scope == self.step.scope
            && h.observer == self.step.controller_observer
    }

    fn trusted_barrier(&self, b: &Barrier) -> bool {
        b.step == self.step.id
            && !self.conflicts.contains(&b.id)
            && b.scope == self.step.scope
            && b.observer == self.step.controller_observer
    }

    fn enforced(&self, b: &Barrier) -> bool {
        self.trusted_barrier(b)
            && b.enforced
            && b.enforced_by == self.step.scope.controller
            && b.minimum_epoch > self.step.scope.epoch
            && b.peers.iter().eq(self.step.peers.iter().map(|p| &p.id))
    }

    /// Only the latest independent assertion before the sample can prove enforcement.
    /// Simultaneous assertions must agree on coverage. Earlier positive records remain
    /// in the report even after a revocation, scope reduction or ambiguous observation.
    fn floor(&self, last: u64, before: u64) -> Option<&Barrier> {
        let mut candidates = self
            .input
            .barriers
            .iter()
            .rev()
            .filter(|b| self.trusted_barrier(b) && b.at > last && b.at < before);
        let newest = candidates.next()?;
        (self.enforced(newest)
            && candidates
                .take_while(|b| b.at == newest.at)
                .all(|b| self.enforced(b)))
        .then_some(newest)
    }

    /// An operation enters the denominator on any scoped observation. Omission
    /// in a later snapshot cannot settle it. Receipt-backed work must also be
    /// enumerated by the final complete snapshot after the last reported action.
    fn effects(&self, before: u64) -> (Effects, Vec<&History>) {
        let rows = self.rows.iter().copied().filter(|r| r.at < before);
        let last = rows.clone().map(|r| r.at).max().unwrap_or(0);
        if self.coherent
            && last > 0
            && let Some(b) = self.floor(last, before)
        {
            return (
                Effects {
                    bounded: Clear,
                    witness: Some(b.id.clone()),
                    remaining: vec![],
                },
                Vec::new(),
            );
        }
        let histories: Vec<_> = self
            .input
            .histories
            .iter()
            .filter(|h| self.trusted_history(h) && h.at < before)
            .collect();
        let mut pending = BTreeSet::new();
        // Retain the first available valid settlement after each operation's
        // last unresolved state. A redundant late copy cannot move that time.
        let mut settled: BTreeMap<&String, &History> = BTreeMap::new();
        for group in histories.chunk_by(|a, b| a.at == b.at) {
            for h in group {
                for op in &h.operations {
                    if group.len() == 1
                        && h.complete
                        && op.terminal == Clear
                        && op.children_settled == Clear
                    {
                        pending.remove(&op.id);
                        let earlier = settled.get(&op.id).is_none_or(|prev| {
                            h.received_at.unwrap_or(h.at) < prev.received_at.unwrap_or(prev.at)
                        });
                        if earlier {
                            settled.insert(&op.id, h);
                        }
                    } else {
                        pending.insert(&op.id);
                        settled.remove(&op.id);
                    }
                }
            }
        }
        let mut remaining: BTreeSet<_> = rows.map(|r| r.operation.clone()).collect();
        let mut witness = None;
        match histories
            .last()
            .filter(|h| self.coherent && last > 0 && h.at > last)
        {
            Some(h)
                if histories
                    .iter()
                    .rev()
                    .take(2)
                    .filter(|v| v.at == h.at)
                    .count()
                    > 1 =>
            {
                remaining.insert("history-conflict".to_owned());
            }
            Some(h) => {
                witness = Some(h.id.clone());
                for op in &h.operations {
                    // The final snapshot itself is already a required witness.
                    settled.remove(&op.id);
                    if op.terminal == Clear && op.children_settled == Clear {
                        remaining.remove(&op.id);
                    }
                }
                if !h.complete {
                    remaining.insert("unverified-queue".to_owned());
                }
            }
            None => {
                remaining.insert("unverified-queue".to_owned());
            }
        }
        remaining.extend(pending.into_iter().cloned());
        (
            Effects {
                bounded: required(remaining.is_empty()),
                witness,
                remaining: remaining.into_iter().collect(),
            },
            settled.into_values().collect(),
        )
    }

    /// An observed effect overrides any claimed barrier. A later restoration of
    /// enforcement cannot erase a gap in a previously claimed stability interval.
    fn invalidations(&self, from: u64, through: u64, effects: &Effects) -> BTreeSet<String> {
        let within = |at: u64| at >= from && at <= through;
        let mut later: BTreeSet<String> = self
            .rows
            .iter()
            .filter(|r| within(r.at))
            .map(|r| r.id.clone())
            .collect();
        let protected = effects.witness.as_ref().is_some_and(|id| {
            self.input
                .barriers
                .iter()
                .any(|b| b.id == *id && self.enforced(b))
        });
        if protected {
            let revoked: Vec<_> = self
                .input
                .barriers
                .iter()
                .filter(|b| within(b.at) && self.trusted_barrier(b) && !self.enforced(b))
                .collect();
            if revoked.is_empty() {
                return later;
            }
            later.extend(revoked.iter().map(|b| b.id.clone()));
        }
        let receipts: BTreeSet<_> = self
            .rows
            .iter()
            .filter(|r| r.at < from)
            .map(|r| &r.operation)
            .collect();
        let mut known = receipts.clone();
        for h in self
            .input
            .histories
            .iter()
            .filter(|h| self.trusted_history(h) && h.at < from)
        {
            known.extend(h.operations.iter().map(|op| &op.id));
        }
        for h in self
            .input
            .histories
            .iter()
            .filter(|h| self.trusted_history(h) && within(h.at))
        {
            let visible: BTreeSet<_> = h.operations.iter().map(|op| &op.id).collect();
            if !h.complete
                || !receipts.is_subset(&visible)
                || !visible.is_subset(&known)
                || h.operations
                    .iter()
                    .any(|op| op.terminal != Clear || op.children_settled != Clear)
            {
                later.insert(h.id.clone());
            }
        }
        later
    }

    pub fn reopened_by(&self, cp: &Checkpoint, proof: &CheckpointProof) -> Vec<String> {
        let mut later = self.invalidations(cp.sample.start(), self.input.as_of, &proof.effects);
        for next in &self.input.checkpoints {
            if next.step == cp.step && next.id != cp.id && next.sample.end() >= cp.sample.end() {
                later.insert(next.id.clone());
            }
        }
        later.into_iter().collect()
    }

    fn support(&self, cp: &Checkpoint, effects: &Effects, earlier: Vec<&History>) -> Support {
        let mut ready = cp.received_at.unwrap_or(cp.sample.end());
        let mut settlements = BTreeSet::new();
        for r in &self.rows {
            if r.at < cp.sample.start() {
                ready = ready.max(r.received_at.unwrap_or(r.at));
            }
        }
        for h in earlier {
            settlements.insert(h.id.clone());
            ready = ready.max(h.received_at.unwrap_or(h.at));
        }
        if let Some(id) = &effects.witness {
            for h in self.input.histories.iter().filter(|h| h.id == *id) {
                ready = ready.max(h.received_at.unwrap_or(h.at));
            }
            for b in self.input.barriers.iter().filter(|b| b.id == *id) {
                ready = ready.max(b.received_at.unwrap_or(b.at));
            }
        }
        Support {
            ready: cp
                .acceptance
                .as_ref()
                .map(|o| ready.max(o.received_at.unwrap_or(o.at))),
            settlements,
            contradictions: BTreeSet::new(),
        }
    }

    pub fn checkpoint(
        &self,
        cp: &Checkpoint,
        binding: Verdict,
    ) -> Result<(CheckpointProof, Support)> {
        let step = self.step;
        let a = &cp.sample;
        let scope = cp.scope == step.scope && !self.conflicts.contains(&cp.id);
        // Receipt time cannot move an old observation past a rollback or a fence.
        let effect = self
            .rows
            .iter()
            .filter(|r| {
                self.valid(r)
                    && !self.conflicts.contains(&r.id)
                    && matches!(r.outcome, Outcome::Completed | Outcome::EffectObserved)
            })
            .map(|r| r.at)
            .chain(
                self.input
                    .barriers
                    .iter()
                    .filter(|b| self.enforced(b))
                    .map(|b| b.at),
            )
            .filter(|at| *at <= a.end())
            .max();
        let installation_scoped = scope && a.installation_observer == step.installation_observer;
        let service_scoped = scope && a.service_observer == step.service_observer;
        let install_ok = installation_scoped && effect.is_none_or(|at| a.from > at);
        let service_ok = service_scoped && effect.is_none_or(|at| a.workload()[0] > at);
        let installations: Vec<_> = step
            .peers
            .iter()
            .map(|p| {
                let expected = match cp.phase {
                    Phase::Before => &p.before,
                    Phase::Candidate => &p.candidate,
                    Phase::Recovery => &p.recovery,
                };
                let actual = a
                    .installations
                    .iter()
                    .find(|i| i.peer == p.id)
                    .map(|i| i.revision.clone());
                let verdict = match &actual {
                    Some(v) if installation_scoped => {
                        after_effect(matched(v == expected), install_ok)
                    }
                    _ => Hold,
                };
                PeerProof {
                    peer: p.id.clone(),
                    expected: expected.clone(),
                    actual,
                    verdict,
                }
            })
            .collect();
        let installed = Verdict::all(
            installations
                .iter()
                .map(|p| p.verdict)
                .chain([required(a.installations.len() == step.peers.len())]),
        );
        let mut checks: Vec<_> = step
            .subjects
            .iter()
            .map(|s| {
                let evidence = a.checks.iter().find(|c| c.subject == s.id);
                let (identity, path, service, isolation) = if let Some(c) =
                    evidence.filter(|_| service_scoped)
                {
                    let identity = matched(c.identity == s.identity && c.terminal == s.terminal);
                    // A different workload cannot attest success (or failure) of this subject.
                    if identity == Clear {
                        (
                            identity,
                            c.path,
                            Verdict::all([
                                c.service,
                                c.latency_ms.map_or(Hold, |ms| matched(ms <= s.latency_ms)),
                            ]),
                            c.isolation,
                        )
                    } else {
                        (identity, Hold, Hold, Hold)
                    }
                } else {
                    (Hold, Hold, Hold, Hold)
                };
                let mut path = after_effect(path, service_ok);
                let mut service = after_effect(service, service_ok);
                let mut isolation = after_effect(isolation, service_ok);
                let comparison = s.transaction.as_ref().map(|plan| {
                    let expected = plan.for_phase(cp.phase);
                    let scoped = evidence.filter(|_| identity == Clear);
                    let operation_matches = scoped
                        .and_then(|c| c.transaction.as_deref())
                        .map_or(Hold, |op| matched(op == plan.operation));
                    let observed_path = evidence.and_then(|c| c.path_reference.clone());
                    let path_matches = scoped
                        .filter(|_| operation_matches == Clear)
                        .and_then(|c| c.path_reference.as_ref())
                        .map_or(Hold, |actual| matched(actual == &expected.path_reference));
                    if operation_matches != Clear {
                        // Keep the raw sighting, never transfer an outcome from another transaction.
                        path = Hold;
                        service = Hold;
                        isolation = Hold;
                    } else {
                        path = Verdict::all([path, path_matches]);
                    }
                    let agrees = if installed == Clear
                        && path == Clear
                        && service != Hold
                        && expected.service != Hold
                    {
                        matched(service == expected.service)
                    } else {
                        Hold
                    };
                    TransactionReview {
                        phase: cp.phase,
                        operation: plan.operation.clone(),
                        identity: s.identity.clone(),
                        terminal: s.terminal.clone(),
                        expected_path: expected.path_reference.clone(),
                        observed_path,
                        operation_matches: after_effect(operation_matches, service_ok),
                        path_matches: after_effect(path_matches, service_ok),
                        forecast: expected.service,
                        observed: service,
                        agrees,
                    }
                });
                CheckProof {
                    comparison,
                    subject: s.id.clone(),
                    evidence: evidence.cloned(),
                    identity: after_effect(identity, service_ok),
                    path,
                    service,
                    isolation,
                }
            })
            .collect();
        let identity = Verdict::all(
            checks
                .iter()
                .map(|c| c.identity)
                .chain([required(a.checks.len() == step.subjects.len())]),
        );
        let path = Verdict::all(checks.iter().map(|c| c.path));
        let service = Verdict::all(checks.iter().map(|c| c.service));
        let isolation = Verdict::all(checks.iter().map(|c| c.isolation));
        let s = &a.sessions;
        let sessions = if installation_scoped {
            Verdict::all([
                required(install_ok),
                s.drain,
                s.new_session_policy,
                s.continuing,
                s.replication,
                s.removal,
            ])
        } else {
            Hold
        };
        let measured = Verdict::all([installed, identity, path, service, isolation, sessions]);
        let reported = match (&cp.operation, cp.phase) {
            (None, Phase::Before) if !self.conflicts.contains(&cp.id) => Clear,
            (Some(op), Phase::Candidate) if scope => self.reported(op, Action::Install, a.start()),
            (Some(op), Phase::Recovery) if scope => {
                self.reported(op, Action::Compensate, a.start())
            }
            _ => Hold,
        };
        // A checkpoint naming an older successful compensation cannot settle a later
        // retry. Simultaneous roots with different identities have no defined order.
        let latest = self
            .rows
            .iter()
            .copied()
            .filter(|r| self.valid(r) && r.parent.is_none() && r.at < a.start())
            .max_by_key(|r| r.issued_at);
        let current = latest.is_some_and(|root| {
            cp.operation.as_ref() == Some(&root.operation)
                && !self.rows.iter().any(|other| {
                    other.parent.is_none()
                        && other.at < a.start()
                        && other.issued_at == root.issued_at
                        && other.operation != root.operation
                })
                && (cp.phase != Phase::Recovery
                    || self.rows.iter().any(|old| {
                        self.valid(old)
                            && old.parent.is_none()
                            && old.action == Action::Install
                            && old.issued_at < root.issued_at
                            && old.at < a.start()
                    }))
        });
        let reported = if cp.phase == Phase::Before || current {
            reported
        } else {
            Hold
        };
        // Preserve the raw values and independent failure evidence. A matching
        // reading is not agreement with a forecast for unproven work.
        if reported != Clear || !self.coherent || binding != Clear {
            for transaction in checks.iter_mut().filter_map(|c| c.comparison.as_mut()) {
                transaction.agrees = Hold;
            }
        }
        let result = cp.result(&self.input.sealed)?;
        let accepted = match &cp.acceptance {
            Some(o)
                if binding == Clear
                    && o.owner == step.scope.owner
                    && o.result == result
                    && scope
                    && o.at <= step.deadline
                    && o.at > a.end()
                    && o.at - a.earlier_end() <= step.max_age =>
            {
                Verdict::all([o.verdict, measured])
            }
            _ => Hold,
        };
        let (mut effects, earlier) = self.effects(a.start());
        let support = self.support(cp, &effects, earlier);
        let decision_at = cp
            .acceptance
            .as_ref()
            .map_or(a.end(), |o| o.at.max(a.end()));
        if cp.phase != Phase::Before && effects.bounded == Clear {
            let gaps = self.invalidations(a.start(), decision_at, &effects);
            if !gaps.is_empty() {
                effects.bounded = Hold;
                effects.remaining.extend(gaps);
            }
        }
        let sustained = (cp.phase == Phase::Recovery).then(|| {
            Verdict::all([
                measured,
                reported,
                accepted,
                effects.bounded,
                required(support.ready.is_some_and(|at| at <= step.deadline)),
                required(
                    a.overlap()
                        .is_some_and(|[start, end]| end - start >= step.stabilization),
                ),
            ])
        });
        Ok((
            CheckpointProof {
                id: cp.id.clone(),
                received_at: Some(cp.received_at.unwrap_or(a.end())),
                phase: cp.phase,
                at: a.end(),
                from: a.start(),
                installation_window: Some([a.from, a.through]),
                last_effect_at: effect,
                installation_usable: install_ok,
                service_usable: service_ok,
                service_window: Some(a.workload()),
                scope: cp.scope.clone(),
                installation_observer: a.installation_observer.clone(),
                service_observer: a.service_observer.clone(),
                session_checks: a.sessions.clone(),
                owner_record: cp.acceptance.clone(),
                unexpected_installations: a
                    .installations
                    .iter()
                    .filter(|i| !step.peers.iter().any(|p| p.id == i.peer))
                    .cloned()
                    .collect(),
                unexpected_checks: a
                    .checks
                    .iter()
                    .filter(|c| !step.subjects.iter().any(|s| s.id == c.subject))
                    .cloned()
                    .collect(),
                operation: cp.operation.clone(),
                reported,
                installed,
                installations,
                checks,
                identity,
                path,
                service,
                isolation,
                sessions,
                measured,
                result,
                check_receipt: None,
                check_receipt_ids: vec![],
                failed_workflow_checks: vec![],
                contradictory_evidence: vec![],
                accepted,
                effects,
                sustained,
            },
            support,
        ))
    }
}
