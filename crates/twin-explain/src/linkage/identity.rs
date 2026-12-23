//! A local identity can be proven without any service-side observer.
//! Crossing authorities requires a separate grant and a qualified original
//! from an independent registry. No transitive aliases are inferred.
use super::*;
use history::State;
use joins::ticks;
use std::net::Ipv4Addr;

pub(super) struct Local {
    pub(super) dispatch: Verdict,
    pub(super) dispatch_reason: Option<Issue>,
    pub(super) handler: Option<clock::Identity>,
    pub(super) reason: Option<Issue>,
    pub(super) witnesses: Vec<String>,
}

/// Only the historical evaluator's as-of finding enters this claim. Positive
/// identity evidence alone cannot stand in for a closed address lease.
pub(super) fn resolve(f: &clock::Finding) -> Local {
    let a = &f.actual;
    let dispatch_reason = match a.dispatch {
        State::Observed if a.time.is_some() && a.address.is_some() && !a.bridges.is_empty() => None,
        State::Conflict => Some(Issue::SelectionConflict),
        _ => Some(Issue::MissingSelection),
    };
    let mut witnesses = BTreeSet::new();
    let resolved = (|| {
        if let Some(reason) = dispatch_reason {
            return Err(reason);
        }
        let (first, last) = ticks(a.time.ok_or(Issue::MissingSelection)?);
        let leases = a.ownership.as_ref().ok_or(Issue::OwnershipUnverified)?;
        let eligible: Vec<_> = f
            .eligible
            .windows
            .iter()
            .filter(|w| {
                let (lo, hi) = ticks(w.time);
                first <= hi && lo <= last
            })
            .collect();
        for w in leases.windows.iter().chain(eligible.iter().copied()) {
            witnesses.extend(w.witnesses.iter().cloned());
        }
        if a.identity_state == State::Conflict || !f.conflicts.is_empty() {
            return Err(Issue::SelectionConflict);
        }
        if leases.windows.is_empty()
            || !leases.complete
            || leases
                .windows
                .iter()
                .any(|w| !w.complete || w.identities.len() != 1)
        {
            return Err(Issue::OwnershipUnverified);
        }
        let local = a.handler.as_ref().ok_or(Issue::SelectionIdentityMismatch)?;
        if a.identity_state != State::Observed
            || !a.candidates_complete
            || leases
                .windows
                .iter()
                .any(|w| w.identities.first() != Some(local))
        {
            return Err(Issue::SelectionIdentityMismatch);
        }
        if eligible.is_empty()
            || eligible
                .iter()
                .any(|w| !w.complete || !w.identities.contains(local))
        {
            return Err(Issue::EligibilityUnverified);
        }
        Ok(local.clone())
    })();
    Local {
        dispatch: if dispatch_reason.is_none() {
            Clear
        } else {
            Hold
        },
        dispatch_reason,
        reason: resolved.as_ref().err().copied(),
        handler: resolved.ok(),
        witnesses: witnesses.into_iter().collect(),
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdentityEvidence {
    pub grants: Vec<Grant>,
    pub records: Vec<Equivalence>,
}

/// Authorization for this direct registry to attest only this pair of
/// namespaces in this scope. The service registry must independently
/// qualify the observer for the identity role.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub id: String,
    pub observer: String,
    pub historical_issuer: String,
    pub service_issuer: String,
    pub scope: clock::Scope,
    pub service_scope: service::Scope,
    pub utc_day_ns: clock::Ns,
    pub known_ns: clock::Ns,
    pub valid: clock::Interval,
}

/// The same direct original must also exist as a qualified service
/// Identity observation with the matching event ID and observer. Each
/// assertion names the complete pair, never a free-standing alias flag.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Equivalence {
    pub id: String,
    pub grant: String,
    pub observer: String,
    pub origin: service::Origin,
    pub historical: clock::Identity,
    pub service: clock::Identity,
    pub service_principal: String,
    pub trial: String,
    pub bridge: String,
    pub key: service::AttemptKey,
    pub address: Ipv4Addr,
    pub scope: clock::Scope,
    pub service_scope: service::Scope,
    pub utc_day_ns: clock::Ns,
    pub observed_ns: clock::Ns,
    pub known_ns: clock::Ns,
    pub valid: clock::Interval,
}

impl Equivalence {
    /// A consistency check against a separately admitted source record.
    /// The synthetic observer registry remains a declared trust assumption.
    pub fn qualified_id(&self) -> Result<String> {
        let mut frame = self.clone();
        frame.id.clear();
        crate::fingerprint(&("issuer-equivalence/1", frame))
    }
}

impl IdentityEvidence {
    pub(super) fn bounds(&self) -> Result<()> {
        ensure!(
            self.grants.len() <= 16 && self.records.len() <= 16,
            "identity evidence limit"
        );
        fn valid(value: &serde_json::Value) -> bool {
            match value {
                serde_json::Value::String(s) => valid_id(s),
                serde_json::Value::Object(m) => m.values().all(valid),
                serde_json::Value::Array(a) => a.iter().all(valid),
                _ => true,
            }
        }
        ensure!(
            valid(&serde_json::to_value(self)?),
            "invalid scoped equivalence fields"
        );
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Proof {
    pub(super) witnesses: BTreeSet<String>,
    pub(super) grants: BTreeSet<String>,
    pub(super) rejected: BTreeSet<String>,
    pub(super) conflicts: BTreeSet<String>,
}

impl Study<'_> {
    pub(super) fn equivalence(
        &self,
        input: &Input,
        local: &clock::Identity,
        time: clock::Time,
        proof: &mut Proof,
    ) -> Result<(), Issue> {
        let evidence = input
            .identity_evidence
            .as_ref()
            .ok_or(Issue::EquivalenceMissing)?;
        let cutoff = self.finding.cutoff_ns;
        let mut seen = std::collections::BTreeMap::new();
        for r in evidence.records.iter().filter(|r| r.known_ns <= cutoff) {
            let mut grants = evidence
                .grants
                .iter()
                .filter(|g| g.id == r.grant && g.known_ns <= cutoff);
            let grant = grants.next().filter(|g| grants.all(|other| other == *g));
            if !grant.is_some_and(|g| self.authorized(r, g, local, time, input)) {
                proof.rejected.insert(r.id.clone());
                continue;
            }
            // A competing ID cannot affect the decision until this
            // record is independently admitted to the disputed scope.
            if let Some(old) = seen.insert(&r.id, r)
                && old != r
            {
                proof.conflicts.insert(r.id.clone());
            }
            if r.historical != *local
                || r.service != self.b.member
                || r.service_principal != self.b.member_principal
            {
                proof.conflicts.insert(r.id.clone());
                continue;
            }
            proof.witnesses.insert(r.id.clone());
            proof.grants.insert(r.grant.clone());
        }
        if !proof.conflicts.is_empty() {
            proof.conflicts.append(&mut proof.witnesses);
            return Err(Issue::EquivalenceConflict);
        }
        if proof.witnesses.is_empty() {
            return Err(if proof.rejected.is_empty() {
                Issue::EquivalenceMissing
            } else {
                Issue::EquivalenceRejected
            });
        }
        Ok(())
    }

    fn authorized(
        &self,
        r: &Equivalence,
        g: &Grant,
        local: &clock::Identity,
        time: clock::Time,
        input: &Input,
    ) -> bool {
        let b = self.b;
        let (first, last) = ticks(time);
        let day = b.utc_day_ns.0;
        if r.origin != service::Origin::Direct
            || r.scope != b.scope
            || r.service_scope != b.service_scope
            || r.utc_day_ns != b.utc_day_ns
            || r.key != b.key
            || r.trial != b.trial
            || r.bridge != b.bridge
            || Some(r.address) != self.finding.actual.address
            || g.scope != b.scope
            || g.service_scope != b.service_scope
            || g.utc_day_ns != b.utc_day_ns
            || g.observer != r.observer
            || g.historical_issuer != local.issuer
            || g.service_issuer != b.member.issuer
            || r.historical.issuer != g.historical_issuer
            || r.service.issuer != g.service_issuer
            || r.observer == local.issuer
            || r.observer == b.member.issuer
            || g.valid.from_ns.0 < day
            || g.valid.until_ns.0 > day + DAY
            || g.known_ns.0 < day
            || g.valid.from_ns > r.valid.from_ns
            || r.valid.until_ns > g.valid.until_ns
            || r.valid.from_ns.0 > first
            || r.valid.until_ns.0 <= last
            || r.observed_ns.0 < last
            || r.observed_ns >= g.valid.until_ns
            || r.observed_ns > r.known_ns
            || g.known_ns > r.observed_ns
            || r.qualified_id().as_ref().ok() != Some(&r.id)
        {
            return false;
        }
        let Some(o) = self
            .service
            .observations
            .iter()
            .find(|o| o.event.id == r.id)
        else {
            return false;
        };
        let observed = ((r.observed_ns.0 - day) / SECOND) as u32;
        let known = ((r.known_ns.0 - day) / SECOND) as u32;
        let at = self.model.at;
        let event = &o.event;
        if event.observer != r.observer
            || event.at != observed
            || event.latest != observed
            || event.known_at != known
            || !matches!(&event.fact, service::Fact::Identity{identity,from,through}
                if identity.member==r.service.entity && identity.incarnation==r.service.incarnation
                && identity.principal==r.service_principal && *from<=at && *through>=at)
            || !input.service.observers.iter().any(|x| {
                x.id == r.observer
                    && x.known_at <= observed
                    && x.from <= at
                    && x.through >= observed
                    && x.origin == service::Origin::Direct
                    && x.roles.contains(&service::Role::Identity)
            })
        {
            return false;
        }
        // Separate acquisition and failure boundaries from the original
        // selector, service identity authority, request, and journal.
        let distinct = |v: &service::Observation| {
            v.event.observer != r.observer
                && v.family != o.family
                && v.acquisition != o.acquisition
                && v.failure_domain != o.failure_domain
        };
        self.service
            .observations
            .iter()
            .filter(|v| {
                v.request.as_ref() == Some(&b.key.request)
                    || v.event.observer == b.member.issuer
                    || (matches!(v.event.fact, service::Fact::Exchange { .. })
                        && self
                            .attempt
                            .is_some_and(|a| a.response.witnesses.contains(&v.event.id)))
            })
            .all(distinct)
            && self
                .finding
                .observations
                .iter()
                .all(|v| v.family != o.family && v.id != r.id)
            && self
                .check
                .records
                .iter()
                .filter(|v| v.trial == b.trial && !self.check.excluded.contains(&v.id))
                .all(|v| {
                    v.family != o.family
                        && v.scope.as_ref().is_none_or(|s| s.observer != r.observer)
                })
    }
}
