//! The manifest is independently supplied, then pinned into the S3 intent.
//! Each reachable external root is also a real plan dependency, so removing
//! a transitive edge or changing its issuer cannot keep an old approval.
use super::*;

pub(super) struct Graph<'a> {
    services: BTreeMap<&'a str, &'a Service>,
    roots: BTreeMap<&'a str, &'a Root>,
    closure: BTreeMap<&'a str, BTreeSet<&'a str>>,
}

fn names(xs: &[String]) -> bool {
    !xs.is_empty()
        && xs.len() <= 64
        && xs.iter().all(|v| valid_id(v))
        && xs.iter().collect::<BTreeSet<_>>().len() == xs.len()
}

impl<'a> Graph<'a> {
    pub(super) fn validate(input: &'a Input) -> Result<Self> {
        ensure!(
            (1..=8).contains(&input.services.len()) && (1..=64).contains(&input.roots.len()),
            "service or root limit"
        );
        let mut graph = Self {
            services: BTreeMap::new(),
            roots: BTreeMap::new(),
            closure: BTreeMap::new(),
        };
        for root in &input.roots {
            ensure!(
                valid_id(&root.id)
                    && valid_id(&root.issuer)
                    && (root.requires.is_empty() || names(&root.requires))
                    && graph.roots.insert(&root.id, root).is_none(),
                "invalid or repeated dependency root"
            );
        }
        // Bottom-up expansion. Missing references and cycles never collapse to empty sets.
        let mut closed: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        while closed.len() < graph.roots.len() {
            let size = closed.len();
            for root in &input.roots {
                if !closed.contains_key(root.id.as_str())
                    && root
                        .requires
                        .iter()
                        .all(|r| closed.contains_key(r.as_str()))
                {
                    let mut closure = BTreeSet::from([root.id.as_str()]);
                    for id in &root.requires {
                        closure.extend(&closed[id.as_str()]);
                    }
                    closed.insert(&root.id, closure);
                }
            }
            ensure!(closed.len() > size, "unknown or cyclic dependency");
        }
        let mut covered = BTreeSet::new();
        let mut local = BTreeSet::new();
        for svc in &input.services {
            ensure!(
                [
                    &svc.id,
                    &svc.scope.tenant,
                    &svc.scope.network,
                    &svc.scope.realm,
                    &svc.scope.site,
                    &svc.environment,
                    &svc.owner,
                    &svc.controller,
                    &svc.workflow,
                    &svc.purpose,
                    &svc.incarnation,
                    &svc.policy
                ]
                .into_iter()
                .all(|v| valid_id(v))
                    && names(&svc.required)
                    && names(&svc.reviewers)
                    && svc.quorum > 0
                    && svc.quorum <= svc.reviewers.len()
                    && graph.services.insert(&svc.id, svc).is_none(),
                "invalid or repeated service identity"
            );
            let mut set = BTreeSet::new();
            for id in &svc.required {
                set.extend(
                    closed
                        .get(id.as_str())
                        .context("unknown required root")?
                        .iter()
                        .copied(),
                );
            }
            for &id in &set {
                let k = graph.roots[id].kind;
                // No cross-service capacity allocator in this bounded profile.
                // Shared operational prerequisites use explicit External roots.
                if k != Kind::External {
                    ensure!(
                        local.insert(id),
                        "shared dependencies must be declared as external prerequisites"
                    );
                }
                ensure!(
                    k == Kind::External || svc.required.iter().any(|d| d == id),
                    "declare selector, control and resource roots directly"
                );
            }
            let count = |k| set.iter().filter(|id| graph.roots[**id].kind == k).count();
            ensure!(
                count(Kind::Membership) == 1
                    && count(Kind::Resource) > 0
                    && count(Kind::Control) > 0,
                "each service needs a selector, control and resource boundary"
            );
            covered.extend(set.iter().copied());
            graph.closure.insert(&svc.id, set);
        }
        ensure!(covered.len() == graph.roots.len(), "orphan dependency");
        Ok(graph)
    }

    pub(super) fn service(&self, id: &str) -> Result<&Service> {
        self.services
            .get(id)
            .copied()
            .context("service outside declared roster")
    }

    pub(super) fn reach(&self, service: &Service) -> Vec<&Root> {
        self.closure[service.id.as_str()]
            .iter()
            .map(|id| self.roots[id])
            .collect()
    }

    pub(super) fn intent(&self, service: &Service) -> Result<String> {
        fingerprint(&("s3-reviewed-scope/1", service, self.reach(service)))
    }

    fn binding(&self, svc: &Service, p: &change::Plan) -> Result<()> {
        let c = &p.context;
        ensure!(
            p.cohort_epoch_utc == 0
                && c.tenant == svc.scope.tenant
                && c.environment == svc.environment
                && c.branch == svc.id
                && c.controller == svc.controller
                && c.owner == svc.owner
                && c.purpose == svc.purpose
                && c.policy == svc.policy
                && c.reviewers == svc.reviewers
                && c.quorum == svc.quorum
                && p.observation_plan
                    .steps
                    .iter()
                    .all(|s| s.scope.workflow == svc.workflow)
                && c.intent == self.intent(svc)?,
            "review scope or governing policy differs from the declared service"
        );
        let roots = self.reach(svc);
        ensure!(
            roots.len() == p.dependencies.len()
                && roots.iter().all(|root| p
                    .dependencies
                    .iter()
                    .any(|d| d.id == root.id && d.issuer == root.issuer)),
            "proposal omits or substitutes a required dependency"
        );
        let by_kind = |kind| {
            roots
                .iter()
                .filter(|r| r.kind == kind)
                .map(|r| &r.id)
                .collect::<BTreeSet<_>>()
        };
        ensure!(
            p.targets.iter().all(|t| !t.inherited.is_empty())
                && p.targets
                    .iter()
                    .flat_map(|t| &t.inherited)
                    .collect::<BTreeSet<_>>()
                    == by_kind(Kind::Control)
                && p.reservations
                    .iter()
                    .map(|r| &r.resource)
                    .collect::<BTreeSet<_>>()
                    == by_kind(Kind::Resource),
            "inherited controls or reservation pools are not fully covered"
        );
        Ok(())
    }

    pub(super) fn project(
        &self,
        svc: &Service,
        input: &change::Input,
        review: &mut change::Report,
        previous: Option<&Active>,
        event: &Event,
        frame: &str,
    ) -> Result<Row> {
        self.binding(svc, &input.plan)?;
        let (members, membership, exact) = population(svc, &input.plan, event.at)?;
        let capture_at = selector(&input.plan)?.b.root.utc_seconds;
        let mut changed = BTreeSet::new();
        let mut closure = vec![];
        for root in self.reach(svc) {
            let d = input
                .plan
                .dependencies
                .iter()
                .find(|d| d.id == root.id)
                .context("missing dependency")?;
            let mut detail = evidence::at_cut(input, d, root);
            detail.modeled = modeled(&input.plan, root, &membership)?;
            let stale_capture = root.kind == Kind::Membership && {
                !exact
                    || input
                        .current
                        .reads
                        .iter()
                        .any(|r| detail.evidence.contains(&r.evidence) && r.at < capture_at)
            };
            if detail.modeled.as_ref().is_some_and(|m| m != &d.revision) || stale_capture {
                detail.verdict = Verdict::all([detail.verdict, Hold]);
            }
            if let Some(old) = previous {
                let then = old
                    .row
                    .closure
                    .iter()
                    .find(|x| x.id == root.id)
                    .context("dependency disappeared")?;
                if then.expected != detail.expected
                    || then.observed != detail.observed
                    || then.verdict != detail.verdict
                    || then.modeled != detail.modeled
                    || !evidence::uninterrupted(input, d, old.row.at)
                {
                    changed.insert(root.id.clone());
                }
            } else if detail.verdict != Clear {
                changed.insert(root.id.clone());
            }
            closure.push(detail);
        }
        let mut affected = changed.clone();
        loop {
            let size = affected.len();
            for d in &closure {
                if d.requires.iter().any(|id| affected.contains(id)) {
                    affected.insert(d.id.clone());
                }
            }
            if affected.len() == size {
                break;
            }
        }
        let dependencies = Verdict::all(
            std::iter::once(review.dependencies).chain(closure.iter().map(|d| d.verdict)),
        );
        let selector = closure
            .iter()
            .find(|d| d.kind == Kind::Membership)
            .context("missing membership dependency")?;
        let stale = evidence::votes(
            input,
            review,
            dependencies,
            previous,
            (&selector.id, capture_at),
        )?;
        let eligibility = Verdict::all([review.decision, dependencies]);
        let retained = previous.filter(|p| p.row.record == review.record);
        let completion = retained.and_then(|p| p.row.completion.clone());
        let reusable = retained.is_some_and(|old| old.row.reusable)
            && completion
                .as_ref()
                .is_some_and(|c| event.at <= c.supported_through)
            && changed.is_empty()
            && eligibility == Clear;
        Ok(Row {
            event: event.id.clone(),
            at: event.at,
            frame: frame.to_owned(),
            service: svc.id.clone(),
            scope: svc.scope.clone(),
            incarnation: svc.incarnation.clone(),
            generation: review.context.generation,
            members,
            membership,
            record: review.record.clone(),
            technical: review.technical,
            dependencies,
            current: review.current,
            approval: review.approval,
            approvals: review.approvals.clone(),
            stale,
            rejected: review.rejected.clone(),
            required: svc.required.clone(),
            closure,
            changed: changed.into_iter().collect(),
            affected: affected.into_iter().collect(),
            eligibility,
            history: previous.map(|p| p.row.history.clone()).unwrap_or_default(),
            observation: retained.and_then(|p| p.row.observation),
            observation_result: retained.and_then(|p| p.row.observation_result.clone()),
            completion,
            reusable,
            decision: eligibility,
            reason: String::new(),
        })
    }
}

/// Require literal evidence for the protected controls and capacity claims,
/// not only a label supplied by the plan author. External versions remain
/// assertions from the declared issuer.
pub(super) fn modeled(p: &change::Plan, root: &Root, membership: &str) -> Result<Option<String>> {
    Ok(Some(match root.kind {
        Kind::Membership => membership.to_owned(),
        Kind::Control => {
            let mut targets: Vec<_> = p
                .targets
                .iter()
                .filter(|t| t.inherited.contains(&root.id))
                .collect();
            targets.sort_by_key(|t| t.subject);
            let mut mappings: Vec<_> = p.correspondence.iter().collect();
            mappings.sort_by_key(|m| m.subject);
            fingerprint(&(
                "s3-control/1",
                &root.id,
                &p.baseline,
                &p.proposed,
                targets,
                mappings,
            ))?
        }
        Kind::Resource => {
            let mut reservations: Vec<_> = p
                .reservations
                .iter()
                .filter(|r| r.resource == root.id)
                .collect();
            reservations.sort_by(|a, b| a.id.cmp(&b.id));
            fingerprint(&("s3-claims/1", &root.id, reservations))?
        }
        Kind::External => return Ok(None),
    }))
}

fn selector(p: &change::Plan) -> Result<&cohorts::Input> {
    p.checks
        .iter()
        .find_map(|check| match check {
            change::Check::Cohorts(i) => Some(i.as_ref()),
            _ => None,
        })
        .context("a service needs a resolved cohort check")
}

pub(super) fn check_captures(
    service: &str,
    p: &change::Plan,
    previous: Option<&Active>,
    captures: &mut BTreeMap<(String, String), String>,
) -> Result<()> {
    let current = selector(p)?;
    if let Some(old) = previous {
        let prior = selector(&old.input.plan)?;
        ensure!(
            prior.b == current.b || current.b.root.utc_seconds > old.row.at,
            "a different current capture must postdate the preceding cut"
        );
    }
    for item in current.history.iter().chain([&current.a, &current.b]) {
        let key = (service.to_owned(), item.root.id.clone());
        let digest = fingerprint(item)?;
        ensure!(
            captures
                .insert(key, digest.clone())
                .is_none_or(|prior| prior == digest),
            "selector capture was rewritten under its original identity"
        );
    }
    Ok(())
}

/// Both readers must resolve exactly the same current scoped population.
/// The plan also pins the raw selector, witnesses and protected subjects in
/// change::Report.record. This additional key lets a later generation show
/// that the members returned without restoring the old technical record.
pub(super) fn population(
    svc: &Service,
    p: &change::Plan,
    at: u64,
) -> Result<(Vec<String>, String, bool)> {
    let input = selector(p)?;
    let q = &input.question;
    ensure!(
        q.id == svc.id
            && q.service == svc.id
            && q.service_incarnation == svc.incarnation
            && q.scope.as_ref() == Some(&svc.scope)
            && q.owner == svc.owner
            && q.roots
                .iter()
                .all(|r| r.utc_seconds <= p.observation_plan.sealed_at),
        "selector belongs to a different service or was captured after the proposal"
    );
    let result = cohorts::evaluate(input)?;
    let b = result.cells.get(3).context("missing current cohort")?;
    let exact = at < q.expires_utc
        && !b.population.lower.is_empty()
        && result.cells.len() == 4
        && result.cells.iter().all(|c| {
            c.coverage == cohorts::Coverage::Admitted
                && !c.population.open
                && c.population.lower == c.population.upper
        })
        && result.cells[2].population == b.population
        && result.cells[0].population == result.cells[1].population;
    let members = b
        .population
        .lower
        .iter()
        .map(|m| format!("{}@{}", m.id, m.incarnation))
        .collect();
    Ok((
        members,
        fingerprint(&("s3-resolved-members/1", &b.population))?,
        exact,
    ))
}
