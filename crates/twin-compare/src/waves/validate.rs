use super::*;

fn ids<'a>(values: impl IntoIterator<Item = &'a str>) -> Result<()> {
    for value in values {
        ensure!(valid_id(value), "invalid identifier in wave history");
    }
    Ok(())
}

fn unique<'a>(values: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for value in values {
        ensure!(
            valid_id(value) && seen.insert(value),
            "invalid or duplicate wave identifier"
        );
    }
    Ok(())
}

impl Scope {
    fn check(&self) -> Result<()> {
        ensure!(self.epoch > 0, "missing scope epoch");
        ids([
            self.change.as_str(),
            &self.controller,
            &self.workflow,
            &self.target,
            &self.owner,
        ])
    }
}

/// Select the evidence available at this cut before inspecting identity, scope,
/// payload, denominators or duplicate status. Future rows cannot affect an old replay.
fn available(at: u64, received: Option<u64>, cut: u64) -> Result<bool> {
    let known = received.unwrap_or(at);
    if known > cut || at > cut {
        return Ok(false);
    }
    ensure!(known >= at, "evidence delivered before its event ended");
    Ok(true)
}

fn admitted<T: Clone>(
    rows: &[T],
    cut: u64,
    limit: usize,
    clocks: impl Fn(&T) -> (u64, Option<u64>),
) -> Result<Vec<T>> {
    let mut visible = Vec::new();
    for row in rows {
        let (at, received) = clocks(row);
        if available(at, received, cut)? {
            ensure!(visible.len() < limit, "wave replay size limit");
            visible.push(row.clone());
        }
    }
    Ok(visible)
}

impl Forecast {
    pub(crate) fn canonicalize(&mut self) {
        self.steps.sort_by(|a, b| a.id.cmp(&b.id));
        for step in &mut self.steps {
            step.dependencies.sort();
            step.peers.sort_by(|a, b| a.id.cmp(&b.id));
            step.subjects.sort_by(|a, b| a.id.cmp(&b.id));
        }
    }
    /// Validate the same denominators and observer roles before a proposal
    /// can be eligible and when a supplied observation is replayed.
    pub(crate) fn validate_for_review(&self) -> Result<()> {
        let f = self;
        ensure!(
            f.sealed_at > 0 && (1..=64).contains(&f.steps.len()),
            "invalid forecast cut or length"
        );
        ids([f.revision.as_str(), &f.preflight])?;
        unique(f.steps.iter().map(|s| s.id.as_str()))?;
        unique(f.steps.iter().map(|s| s.scope.target.as_str()))?;
        let steps: BTreeSet<&str> = f.steps.iter().map(|s| s.id.as_str()).collect();
        for s in &f.steps {
            s.scope.check()?;
            ensure!(
                s.deadline > f.sealed_at && s.max_age > 0 && s.stabilization > 0,
                "invalid wave timing policy"
            );
            unique([
                s.actor.as_str(),
                &s.scope.owner,
                &s.scope.controller,
                &s.controller_observer,
                &s.installation_observer,
                &s.service_observer,
            ])?;
            ensure!(
                s.dependencies.len() < f.steps.len()
                    && (1..=64).contains(&s.peers.len())
                    && (1..=128).contains(&s.subjects.len()),
                "invalid wave denominator"
            );
            unique(s.dependencies.iter().map(String::as_str))?;
            ensure!(
                s.dependencies.iter().all(|d| steps.contains(d.as_str())),
                "unknown predecessor"
            );
            unique(s.peers.iter().map(|p| p.id.as_str()))?;
            unique(s.subjects.iter().map(|p| p.id.as_str()))?;
            for p in &s.peers {
                ids([p.before.as_str(), &p.candidate, &p.recovery])?;
            }
            ensure!(
                s.subjects.iter().any(|p| p.original) && s.subjects.iter().any(|p| p.candidate),
                "missing original or new cohort"
            );
            for p in &s.subjects {
                ids([p.identity.as_str(), &p.terminal])?;
                if let Some(t) = &p.transaction {
                    ids([
                        t.operation.as_str(),
                        &t.before.path_reference,
                        &t.candidate.path_reference,
                        &t.recovery.path_reference,
                    ])?;
                }
                ensure!(
                    (p.original || p.candidate) && p.latency_ms > 0,
                    "unsupported subject policy"
                );
            }
        }
        Ok(())
    }
}

impl Input {
    pub(super) fn at_cut(&self) -> Result<Self> {
        let cut = self.as_of;
        let mut checkpoints = admitted(&self.checkpoints, cut, 256, |c| {
            (c.sample.end(), c.received_at)
        })?;
        for cp in &mut checkpoints {
            if let Some(owner) = &cp.acceptance
                && !available(owner.at, owner.received_at, cut)?
            {
                cp.acceptance = None;
            }
        }
        Ok(Self {
            forecast: self.forecast.clone(),
            sealed: self.sealed.clone(),
            as_of: cut,
            checkpoints,
            receipts: admitted(&self.receipts, cut, 1024, |r| (r.at, r.received_at))?,
            check_receipts: admitted(&self.check_receipts, cut, 1024, |r| (r.at, r.received_at))?,
            histories: admitted(&self.histories, cut, 256, |h| (h.at, h.received_at))?,
            barriers: admitted(&self.barriers, cut, 256, |b| (b.at, b.received_at))?,
        })
    }

    pub(super) fn normalize(&mut self) {
        self.forecast.canonicalize();
        self.receipts.sort();
        self.check_receipts.sort();
        self.checkpoints
            .sort_by(|a, b| (a.sample.end(), &a.id).cmp(&(b.sample.end(), &b.id)));
        for c in &mut self.checkpoints {
            c.sample.canonicalize();
        }
        self.histories
            .sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
        for h in &mut self.histories {
            h.operations.sort_by(|a, b| a.id.cmp(&b.id));
        }
        self.barriers
            .sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
        for b in &mut self.barriers {
            b.peers.sort();
        }
    }

    pub(super) fn validate(&self) -> Result<Vec<String>> {
        let f = &self.forecast;
        ensure!(
            f.sealed_at > 0 && self.as_of > f.sealed_at,
            "invalid reveal time"
        );
        ids([f.revision.as_str(), &f.preflight, &self.sealed])?;
        ensure!(
            (1..=64).contains(&f.steps.len())
                && self.receipts.len() <= 1024
                && self.check_receipts.len() <= 1024
                && self.checkpoints.len() <= 256
                && self.histories.len() <= 256
                && self.barriers.len() <= 256,
            "wave replay size limit"
        );
        f.validate_for_review()?;
        let steps: BTreeSet<&str> = f.steps.iter().map(|s| s.id.as_str()).collect();
        let event = |step: &str, scope: &Scope, at: u64| -> Result<()> {
            ensure!(
                steps.contains(step) && at > f.sealed_at && at <= self.as_of,
                "event outside sealed replay"
            );
            ensure!(
                !f.steps.iter().any(|s| s.id != step && s.scope == *scope),
                "event step and scope name different known targets"
            );
            scope.check()
        };
        let mut labels: BTreeSet<&str> = BTreeSet::new();
        for r in &self.receipts {
            event(&r.step, &r.scope, r.at)?;
            ids([r.id.as_str(), &r.actor, &r.operation, &r.evidence])?;
            if let Some(p) = &r.parent {
                ids([p.as_str()])?;
            }
            ensure!(
                r.at >= r.issued_at && r.issued_at > f.sealed_at && r.attempt > 0,
                "invalid receipt timing or attempt"
            );
            labels.insert(&r.id);
        }
        for r in &self.check_receipts {
            event(&r.step, &r.scope, r.at)?;
            ids([r.id.as_str(), &r.checkpoint, &r.observer, &r.result])?;
            if let Some(op) = &r.operation {
                ids([op.as_str()])?;
            }
            // Reused receipt IDs are disputed evidence and remain in the report.
            // A reference whose sample has yet to arrive is unresolved at this cut.
            ensure!(
                !self
                    .checkpoints
                    .iter()
                    .any(|c| c.id == r.checkpoint && c.step != r.step),
                "check and checkpoint name different steps"
            );
        }
        for c in &self.checkpoints {
            event(&c.step, &c.scope, c.sample.end())?;
            let a = &c.sample;
            ids([c.id.as_str(), &a.service_observer, &a.installation_observer])?;
            ensure!(
                labels.insert(&c.id)
                    && a.start() > f.sealed_at
                    && a.from <= a.through
                    && a.workload()[0] <= a.workload()[1]
                    && a.installations.len() <= 64
                    && a.checks.len() <= 128,
                "invalid checkpoint"
            );
            if let Some(op) = &c.operation {
                ids([op.as_str()])?;
            }
            unique(a.installations.iter().map(|p| p.peer.as_str()))?;
            unique(a.checks.iter().map(|p| p.subject.as_str()))?;
            for p in &a.installations {
                ids([p.revision.as_str()])?;
            }
            for p in &a.checks {
                ids([p.identity.as_str(), &p.terminal])?;
                ids(p
                    .transaction
                    .iter()
                    .chain(&p.path_reference)
                    .map(String::as_str))?;
            }
            if let Some(owner) = &c.acceptance {
                ids([owner.owner.as_str(), &owner.result])?;
                ensure!(
                    owner.at > f.sealed_at && owner.at <= self.as_of,
                    "owner event outside replay"
                );
            }
        }
        let mut operations = BTreeSet::new();
        for h in &self.histories {
            event(&h.step, &h.scope, h.at)?;
            ids([h.id.as_str(), &h.observer])?;
            ensure!(
                labels.insert(&h.id) && h.operations.len() <= 1024,
                "invalid controller history"
            );
            unique(h.operations.iter().map(|o| o.id.as_str()))?;
            operations.extend(h.operations.iter().map(|o| (&h.step, &o.id)));
            ensure!(
                operations.len() <= 4096,
                "controller operation union exceeds replay bound"
            );
        }
        for b in &self.barriers {
            event(&b.step, &b.scope, b.at)?;
            ids([b.id.as_str(), &b.observer, &b.enforced_by])?;
            ensure!(
                labels.insert(&b.id) && b.peers.len() <= 64,
                "invalid barrier"
            );
            unique(b.peers.iter().map(String::as_str))?;
        }
        let mut order = Vec::new();
        let mut settled = BTreeSet::new();
        while order.len() < f.steps.len() {
            let next = f.steps.iter().find(|s| {
                !settled.contains(s.id.as_str())
                    && s.dependencies
                        .iter()
                        .all(|dep| settled.contains(dep.as_str()))
            });
            let Some(next) = next else {
                anyhow::bail!("cycle in wave prerequisites");
            };
            order.push(next.id.clone());
            settled.insert(next.id.as_str());
        }
        Ok(order)
    }
}
