use super::*;
use assessment::{Kind, Predicate, Site};
use flow::Phase;
use history::State;
use service::Fact;
type Issues = BTreeSet<Issue>;

pub(super) struct Measured {
    pub(super) delivery: Verdict,
    pub(super) dispatch: Verdict,
    pub(super) witnesses: Vec<String>,
    pub(super) incompatible: Vec<String>,
    pub(super) exclusions: Vec<assessment::Excluded>,
    linked: bool,
}

fn hold(issues: &mut Issues, issue: Issue) -> Verdict {
    issues.insert(issue);
    Hold
}

impl Study<'_> {
    fn event(&self, id: &str) -> Option<&service::Observation> {
        self.service.observations.iter().find(|o| o.event.id == id)
    }

    fn member_matches(&self, identity: &service::Identity) -> bool {
        let b = self.b;
        b.member.entity == identity.member
            && b.member.incarnation == identity.incarnation
            && b.member_principal == identity.principal
    }

    fn upstream(&self) -> flow::Header {
        let card = &self.model.card;
        if self.b.subject == flow::Subject::A {
            card.a.upstream
        } else {
            card.b.upstream
        }
    }

    /// Only direct qualified event records in the replayed service ledger
    /// can join. The attempt and its service-side identity must stand alone.
    pub(super) fn bridge(&self, issues: &mut Issues) -> Option<&service::Observation> {
        let a = self.attempt?;
        let b = self.b;
        let m = self.model;
        let Some(accepted) = self.event(&b.trial) else {
            issues.insert(Issue::FrontendUnverified);
            return None;
        };
        if !matches!(&accepted.event.fact, Fact::Accepted{key,..} if key==&b.key)
            || !a.retry.witnesses.contains(&b.trial)
            || a.retry.verdict == Hold
            || b.key.client_incarnation != m.card.warehouse_id
            || b.key.frontend_connection != m.prerequisites.owner
            || b.key.frontend_generation.as_deref()
                != Some(m.prerequisites.session_generation.to_string().as_str())
            || accepted.event.latest > m.at
        {
            issues.insert(Issue::FrontendUnverified);
            return None;
        }
        if a.dispatch.verdict != Clear {
            issues.insert(Issue::ServiceDispatchUnresolved);
            if a.dispatch.verdict==Hold && self.service.observations.iter().any(|o|
                matches!(&o.event.fact, Fact::CacheOnly{key,..} if key==&b.key))
                && self.service.observations.iter().any(|o|
                matches!(&o.event.fact, Fact::Bridge{key,..}|Fact::BackendCache{key,..} if key==&b.key)) {
                issues.insert(Issue::DispatchConflict);
            }
        }
        let Some(o) = self.event(&b.bridge) else {
            issues.insert(Issue::MissingBridge);
            return None;
        };
        let Fact::Bridge {
            key,
            peer,
            stream: Some(stream),
            exchange,
            ..
        } = &o.event.fact
        else {
            issues.insert(Issue::BridgeMismatch);
            return None;
        };
        let actor = match b.subject {
            flow::Subject::A => &m.card.a.member,
            _ => &m.actual_b,
        };
        if key != &b.key
            || !a.dispatch.witnesses.contains(&b.bridge)
            || a.peer.as_ref() != Some(peer)
            || a.backend_stream.as_ref() != Some(stream)
            || a.exchange.as_ref() != Some(exchange)
            || o.event.at != m.at
            || o.event.latest != m.at
            || b.scope
                .context
                .as_ref()
                .is_none_or(|c| c.issuer != o.event.observer)
            || !self.member_matches(&peer.identity)
            || *actor != b.member.incarnation
            || peer.translated_tuple != self.upstream().describe()
        {
            issues.insert(Issue::BridgeMismatch);
            return None;
        }
        if !self.service.observations.iter().any(|v| {
            v.event.observer == b.member.issuer
                && a.dispatch.witnesses.contains(&v.event.id)
                && matches!(&v.event.fact, Fact::Identity{identity,from,through}
                    if self.member_matches(identity) && *from<=m.at && *through>=m.at)
        }) {
            issues.insert(Issue::IdentityUnverified);
            return None;
        }
        (a.dispatch.verdict == Clear).then_some(o)
    }

    pub(super) fn selection(
        &self,
        analysis: &clock::Analysis,
        bridge: Option<&service::Observation>,
        input: &Input,
        local: &identity::Local,
        proof: &mut identity::Proof,
        issues: &Issues,
    ) -> Result<(), Issue> {
        let b = self.b;
        let f = self.finding;
        let actual = &f.actual;
        if analysis.scope != b.scope || analysis.attempt.as_ref() != Some(&b.key.attempt) {
            return Err(Issue::SelectionScopeMismatch);
        }
        if actual.dispatch == State::Conflict
            || actual.identity_state == State::Conflict
            || !f.conflicts.is_empty()
        {
            return Err(Issue::SelectionConflict);
        }
        let source = f
            .observations
            .iter()
            .find(|o| o.id == b.bridge && actual.bridges.contains(&o.id))
            .ok_or(Issue::MissingSelection)?;
        let Some(bridge) = bridge else {
            if self.attempt.is_some_and(|a| a.dispatch.verdict == Block) {
                return Err(Issue::SelectionConflict);
            }
            return Err(issues
                .first()
                .copied()
                .unwrap_or(Issue::ServiceDispatchUnresolved));
        };
        let clock::Fact::Dispatch {
            operation,
            stream,
            generation,
            address,
            attempt,
            ..
        } = &source.fact
        else {
            return Err(Issue::MissingSelection);
        };
        let a = self.attempt.ok_or(Issue::OperationMismatch)?;
        if actual.dispatch != State::Observed
            || source.family != bridge.family
            || *operation != b.key.operation
            || *attempt != b.key.attempt
            || a.backend_stream.as_ref() != Some(stream)
            || a.peer.as_ref().and_then(|p| p.generation.as_ref()) != Some(generation)
            || address.octets() != self.upstream().dst
            || actual.address.as_ref() != Some(address)
        {
            return Err(Issue::BridgeMismatch);
        }
        // The entire surviving precision interval must fit the measured second.
        let start = b.utc_day_ns.0 + i64::from(self.model.at) * SECOND;
        let time = actual.time.ok_or(Issue::MissingSelection)?;
        let (first, last) = ticks(time);
        if first < start || last >= start + SECOND {
            return Err(Issue::SelectionClockMismatch);
        }
        let handler = local
            .handler
            .as_ref()
            .ok_or(local.reason.unwrap_or(Issue::SelectionIdentityMismatch))?;
        if handler == &b.member {
            return Ok(());
        }
        if handler.issuer == b.member.issuer {
            return Err(Issue::SelectionIdentityMismatch);
        }
        self.equivalence(input, handler, time, proof)
    }

    fn sample(&self, predicate: Predicate, phase: Phase) -> Option<&assessment::Sample> {
        self.check
            .claims
            .iter()
            .find(|c| c.predicate == predicate && c.phase == phase)?
            .samples
            .iter()
            .find(|s| s.trial == self.b.trial)
    }

    fn measured_event(
        &self,
        id: &str,
        site: Site,
        sample: Option<&assessment::Sample>,
    ) -> Option<&assessment::Observation> {
        let s = sample?;
        if s.conflict
            || s.observed != Clear
            || !s.support.iter().any(|v| v == id)
            || self.check.excluded.iter().any(|v| v == id)
            || self.check.exclusions.iter().any(|e| e.id == id)
        {
            return None;
        }
        let r = self
            .check
            .records
            .iter()
            .find(|r| r.id == id && r.trial == self.b.trial)?;
        let scope = r.scope.as_ref()?;
        let (kind, phase) = if site == Site::Dispatch {
            (Kind::Dispatched, Phase::Request)
        } else {
            (Kind::Delivered, Phase::Response)
        };
        (r.actual == Some(self.b.subject)
            && r.intended == self.b.subject
            && r.phase == Some(phase)
            && r.kind == kind
            && r.authoritative
            && r.linked
            && r.origin == "independent"
            && r.at == self.model.at
            && r.known_at <= self.service.cutoff
            && scope.site == site
            && scope.forecast == self.b.forecast
            && scope.tenant == self.model.card.tenant
            && scope.actor == self.b.member.incarnation
            && scope.member.as_ref() == Some(&scope.actor))
        .then_some(r)
    }

    pub(super) fn measurements(&self, issues: &mut Issues) -> Measured {
        let b = self.b;
        let dispatch = self.sample(Predicate::Dispatch, Phase::Request);
        let receipt = self.sample(Predicate::ClientReceipt, Phase::Response);
        let completion = self.sample(Predicate::Completion, Phase::Response);
        let sent = self.measured_event(&b.bridge, Site::Dispatch, dispatch);
        let received = self.measured_event(&b.reply, Site::Client, receipt);
        let mut incompatible = BTreeSet::new();
        for sample in [dispatch, receipt, completion]
            .into_iter()
            .flatten()
            .filter(|s| s.conflict)
        {
            incompatible.extend(
                sample
                    .incompatible
                    .iter()
                    .chain(&sample.support)
                    .chain(&sample.opposition)
                    .cloned(),
            );
        }
        let mut exclusions: Vec<_> = self
            .check
            .exclusions
            .iter()
            .filter(|e| {
                e.id == b.reply
                    || e.id == b.bridge
                    || self
                        .check
                        .records
                        .iter()
                        .any(|r| r.id == e.id && r.trial == b.trial)
            })
            .cloned()
            .collect();
        // Legacy card observations can establish a bare receipt in the
        // network study. This stronger claim requires a scoped original.
        // Keep the original assessment intact and explain the additional
        // rejection on the linkage record only.
        for r in &self.check.records {
            if r.trial == b.trial
                && (r.id == b.reply || r.id == b.bridge)
                && r.scope.is_none()
                && !exclusions.iter().any(|e| e.id == r.id)
            {
                exclusions.push(assessment::Excluded {
                    id: r.id.clone(),
                    reason: assessment::Exclusion::MissingScope,
                });
            }
        }
        exclusions.sort_by(|a, b| a.id.cmp(&b.id));
        if !exclusions.is_empty() {
            issues.insert(Issue::MeasurementExcluded);
        }
        if !incompatible.is_empty() {
            issues.insert(Issue::TrialConflict);
        }
        let delivery = match completion {
            Some(s)
                if !s.conflict
                    && s.observed == Block
                    && self.check.records.iter().any(|r| {
                        r.trial == b.trial
                            && r.actual == Some(b.subject)
                            && r.intended == b.subject
                            && s.opposition.contains(&r.id)
                            && r.scope.as_ref().is_some_and(|scope| {
                                scope.forecast == b.forecast
                                    && scope.tenant == self.model.card.tenant
                                    && scope.actor == b.member.incarnation
                                    && scope.member.as_ref() == Some(&scope.actor)
                            })
                    }) =>
            {
                Block
            }
            Some(s)
                if !s.conflict
                    && s.observed == Clear
                    && s.support.contains(&b.reply)
                    && received.is_some() =>
            {
                Clear
            }
            _ => Hold,
        };
        let mut witnesses = BTreeSet::new();
        for r in [sent, received].into_iter().flatten() {
            witnesses.insert(r.id.clone());
        }
        if let Some(s) = completion {
            witnesses.extend(s.opposition.iter().cloned());
        }
        let mut linked = false;
        if let (Some(sent), Some(received)) = (sent, received) {
            linked = incompatible.is_empty()
                && delivery == Clear
                && self.same_source(sent)
                && self.same_source(received);
            if !linked {
                issues.insert(Issue::MeasurementMismatch);
            }
        } else {
            issues.insert(Issue::TrialIncomplete);
        }
        Measured {
            delivery,
            dispatch: if sent.is_some() { Clear } else { Hold },
            linked,
            witnesses: witnesses.into_iter().collect(),
            incompatible: incompatible.into_iter().collect(),
            exclusions,
        }
    }

    fn same_source(&self, r: &assessment::Observation) -> bool {
        let Some(scope) = &r.scope else {
            return false;
        };
        let Some(o) = self.event(&r.id) else {
            return false;
        };
        if o.event.observer != scope.observer
            || o.family != r.family
            || o.event.at != r.at
            || o.event.latest != r.at
        {
            return false;
        }
        match &o.event.fact {
            Fact::Bridge { peer, .. } => {
                scope.session.as_ref() == Some(&peer.connection)
                    && scope.generation.map(|v| v.to_string()) == peer.generation
                    && scope.header == self.upstream()
            }
            Fact::Reply {
                key,
                source: service::ReplySource::Upstream,
                ..
            } => {
                key == &self.b.key
                    && scope.session.as_ref() == Some(&key.frontend_connection)
                    && scope.generation.map(|v| v.to_string()) == key.frontend_generation
            }
            _ => false,
        }
    }

    /// Reconcile again using only independent commit and coverage sources.
    /// The original analysis remains authoritative for conflicts and failures.
    pub(super) fn independent_journal(
        &self,
        source: &service::Input,
    ) -> Result<(Option<service::RequestOutcome>, Vec<String>)> {
        let (Some(a), Some(r)) = (self.attempt, self.request) else {
            return Ok((None, vec![]));
        };
        let sources = self
            .service
            .observations
            .iter()
            .filter(|o| {
                a.dispatch.witnesses.contains(&o.event.id)
                    || a.response.witnesses.contains(&o.event.id)
                    || [&self.b.trial, &self.b.bridge, &self.b.reply].contains(&&o.event.id)
            })
            .collect::<Vec<_>>();
        let excluded: BTreeSet<_> = self
            .service
            .observations
            .iter()
            .filter(|o| {
                o.request.as_ref() == Some(&r.id)
                    && matches!(o.event.fact, Fact::Commit { .. } | Fact::Seal { .. })
                    && sources.iter().any(|v| {
                        v.event.observer == o.event.observer
                            || v.family == o.family
                            || v.acquisition == o.acquisition
                            || v.failure_domain == o.failure_domain
                    })
            })
            .map(|o| o.event.id.clone())
            .collect();
        if excluded.is_empty() {
            return Ok((Some(r.clone()), vec![]));
        }
        let mut filtered = source.clone();
        filtered.events.retain(|e| !excluded.contains(&e.id));
        // The latest known commit can extend reconciliation even if that
        // report cannot independently narrow the transaction clock.
        if let Some(req) = filtered.requests.iter_mut().find(|req| req.id == r.id) {
            req.reconcile_until = Some(r.journal_coverage.required.through);
        }
        let outcome = service::evaluate(&filtered)?
            .requests
            .into_iter()
            .find(|v| v.id == r.id);
        Ok((outcome, excluded.into_iter().collect()))
    }

    pub(super) fn journal_link(
        &self,
        bridge: Option<&service::Observation>,
        measured: &Measured,
        independent: Option<&service::RequestOutcome>,
        issues: &mut Issues,
    ) -> Verdict {
        let b = self.b;
        let (Some(a), Some(r)) = (self.attempt, self.request) else {
            return Hold;
        };
        if self.service.observations.iter().any(|o| {
            matches!(&o.event.fact,
            Fact::CacheOnly{key,..}|Fact::BackendCache{key,..} if key==&b.key)
        }) {
            return hold(issues, Issue::CacheEvidence);
        }
        let Some(commit) = self.event(&b.receipt) else {
            return hold(issues, Issue::ReceiptMissing);
        };
        let Some(tx) = r
            .transactions
            .iter()
            .find(|t| t.transaction == b.transaction && t.reports.contains(&b.receipt))
        else {
            return hold(issues, Issue::ReceiptMismatch);
        };
        if !matches!(&commit.event.fact, Fact::Commit{key,producer:Some(p),..} if key==&b.key && self.member_matches(p))
            || !tx.attempts.contains(&b.key)
        {
            return hold(issues, Issue::ReceiptMismatch);
        }
        if tx.producer.as_ref().is_none_or(|p| !self.member_matches(p))
            || tx.producer_evidence.verdict != Clear
            || tx.identity.verdict == Hold
            || tx.attempts.len() != 1
            || tx.time.is_none_or(|t| t.from < self.model.at)
        {
            return hold(issues, Issue::ReceiptConflict);
        }
        let (Some(_), Some(reply)) = (bridge, self.event(&b.reply)) else {
            return hold(issues, Issue::ReplyUnverified);
        };
        if a.response.verdict != Clear
            || a.response_origin != Some(service::ResponseOrigin::Upstream)
            || !a.response.witnesses.contains(&b.reply)
            || !matches!(&reply.event.fact,Fact::Reply{key,source:service::ReplySource::Upstream,..} if key==&b.key)
        {
            return hold(issues, Issue::ReplyUnverified);
        }
        if !measured.linked {
            return Hold;
        }
        let Some(proof) = independent.and_then(|r| {
            r.transactions
                .iter()
                .find(|t| t.transaction == b.transaction && t.reports.contains(&b.receipt))
        }) else {
            return hold(issues, Issue::JournalNotIndependent);
        };
        let result = Verdict::all([tx.identity.verdict, tx.timeliness.verdict]);
        if result == Clear
            && (proof.identity.verdict != Clear
                || proof.timeliness.verdict != Clear
                || proof.time.is_none_or(|t| t.from < self.model.at)
                || proof.producer_evidence.verdict != Clear
                || proof.producer != tx.producer)
        {
            return hold(issues, Issue::JournalNotIndependent);
        }
        result
    }
}

pub(super) fn ticks(time: clock::Time) -> (i64, i64) {
    match time {
        clock::Time::Point(t) => (t.0, t.0),
        clock::Time::Interval(w) => (w.from_ns.0, w.until_ns.0 - 1),
    }
}
