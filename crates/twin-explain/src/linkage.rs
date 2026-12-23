//! Post-forecast evidence for one measured, synthetic attempt. The selecting
//! proxy and client export common original event locators to the participating
//! ledgers. A repeated locator is one witness, never corroboration. The
//! independent journal uses its own locator and acquisition boundary.
//!
//! Selection attribution and the receipt-to-journal check are independent.
//! Neither the forecast verdict nor agreement with it is evidence of delivery.
use crate::{
    Verdict::{self, Block, Clear, Hold},
    assessment, case, flow, history,
    history::selection as clock,
    service, valid_id,
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

mod example;
mod identity;
mod joins;
pub use example::{dual_issuer_example, example, forecast, payload_example};
pub use identity::{Equivalence, Grant, IdentityEvidence};
#[cfg(test)]
mod tests;

const SECOND: i64 = 1_000_000_000;
const DAY: i64 = 86_400 * SECOND;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub binding: Binding,
    pub history: history::Input,
    pub service: service::Input,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_evidence: Option<IdentityEvidence>,
}

/// This is the question, never a precomputed match. The qualified issuer
/// names the proxy observer. The member issuer names the identity observer.
/// The accepted frontend event identifies the trial. The bridge and reply
/// are original event IDs, not connection or stream IDs.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub forecast: String,
    pub subject: flow::Subject,
    pub utc_day_ns: clock::Ns,
    pub scope: clock::Scope,
    pub service_scope: service::Scope,
    pub member: clock::Identity,
    pub member_principal: String,
    pub key: service::AttemptKey,
    pub principal: String,
    pub account: String,
    pub target: String,
    pub trial: String,
    pub bridge: String,
    pub reply: String,
    pub receipt: String,
    pub transaction: String,
}

impl Binding {
    /// A scoped original trial locator carried both by the service's
    /// Accepted event and by the independently assessed packet stream.
    /// It binds a declared synthetic frame without authenticating the inputs.
    /// Query bounds, journal entries and outcome values are deliberately
    /// absent. Replaying those does not rename a measured execution.
    pub fn qualified_trial(&self) -> Result<String> {
        crate::fingerprint(&(
            "linked-trial/1",
            &self.forecast,
            self.subject,
            self.utc_day_ns,
            &self.scope,
            &self.service_scope,
            &self.key,
            (&self.member, &self.member_principal),
            (&self.principal, &self.account, &self.target),
            (&self.bridge, &self.reply),
        ))
    }
}

impl Input {
    pub fn bounds(&self) -> Result<()> {
        if let Some(proof) = &self.identity_evidence {
            proof.bounds()?;
        }
        let b = &self.binding;
        let c = b.scope.context.as_ref().context("missing issuer scope")?;
        let q = self
            .history
            .selection
            .as_ref()
            .context("missing precise selection")?;
        ensure!(
            self.history.records.is_empty()
                && q.scope.context.is_some()
                && q.attempt.is_some()
                && q.records.len() <= 96
                && q.records.iter().all(|o| match &o.fact {
                    clock::Fact::Eligible(list) | clock::Fact::Ownership { list, .. } =>
                        list.identities.len() <= 32,
                    _ => true,
                }),
            "linkage requires one bounded standalone selection"
        );
        ensure!(
            self.service
                .requests
                .iter()
                .map(|r| r.attempts.len())
                .sum::<usize>()
                <= 512
                && self.service.profile.journal_partitions.len() <= 128
                && self.service.events.len() <= 512
                && self.service.requests.len() <= 32
                && self.service.members.len() <= 128
                && self.service.observers.len() <= 128
                && serde_json::to_vec(self)?.len() <= case::BOUND,
            "linked evidence limit"
        );
        for evidence in [
            case::Evidence::History(Box::new(self.history.clone())),
            case::Evidence::Service(Box::new(self.service.clone())),
        ] {
            case::Document {
                schema: case::SCHEMA.into(),
                evidence,
            }
            .bounds()?;
        }
        let k = &b.key;
        ensure!(
            b.forecast.len() == 64
                && b.forecast.bytes().all(|x| x.is_ascii_hexdigit())
                && matches!(b.subject, flow::Subject::A | flow::Subject::B)
                && b.utc_day_ns.0.rem_euclid(DAY) == 0
                && b.utc_day_ns.0.checked_add(DAY).is_some()
                && [
                    &b.scope.network,
                    &b.scope.realm,
                    &b.scope.routing_instance,
                    &b.scope.stage,
                    &b.scope.adc,
                    &b.scope.partition,
                    &b.scope.pool,
                    &c.issuer,
                    &c.tenant,
                    &c.case,
                    &c.service,
                    &c.attempt_namespace,
                    &b.service_scope.tenant,
                    &b.service_scope.service,
                    &b.service_scope.environment,
                    &b.service_scope.cohort,
                    &b.member.issuer,
                    &b.member.entity,
                    &b.member.incarnation,
                    &b.member_principal,
                    &k.request,
                    &k.operation,
                    &k.idempotency_scope,
                    &k.attempt,
                    &k.client_incarnation,
                    &k.frontend_connection,
                    &k.stream,
                    &b.principal,
                    &b.account,
                    &b.target,
                    &b.trial,
                    &b.bridge,
                    &b.reply,
                    &b.receipt,
                    &b.transaction
                ]
                .into_iter()
                .all(|s| valid_id(s))
                && k.frontend_generation.as_ref().is_some_and(|s| valid_id(s))
                && BTreeSet::from([&b.trial, &b.bridge, &b.reply, &b.receipt]).len() == 4,
            "invalid attempt binding"
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Issue {
    ContextMismatch,
    OriginMismatch,
    CutoffMismatch,
    OperationMismatch,
    ServiceDispatchUnresolved,
    MissingBridge,
    BridgeMismatch,
    IdentityUnverified,
    FrontendUnverified,
    SelectionScopeMismatch,
    SelectionConflict,
    MissingSelection,
    SelectionClockMismatch,
    SelectionIdentityMismatch,
    OwnershipUnverified,
    EligibilityUnverified,
    EquivalenceMissing,
    EquivalenceRejected,
    EquivalenceConflict,
    TrialIncomplete,
    TrialConflict,
    MeasurementExcluded,
    MeasurementMismatch,
    CacheEvidence,
    DispatchConflict,
    ReplyUnverified,
    ReceiptMissing,
    ReceiptMismatch,
    ReceiptConflict,
    JournalNotIndependent,
    JournalOpen,
    WrongEffect,
    DeadlineMissed,
    MultipleEffects,
}

/// Only witnesses admitted at the common cutoff may support either link.
/// A requested locator in the binding is not itself a witness.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub binding: Binding,
    pub cutoff: u32,
    pub origin: Verdict,
    /// The first two findings are confined to the historical query.
    /// Selection additionally requires a qualified service-side link.
    pub historical_scope: clock::Scope,
    pub historical_attempt: Option<String>,
    pub historical_dispatch: Verdict,
    pub historical_dispatch_witnesses: Vec<String>,
    pub historical_dispatch_reason: Option<Issue>,
    pub local_resolution: Verdict,
    pub local_handler: Option<clock::Identity>,
    pub local_resolution_witnesses: Vec<String>,
    pub local_resolution_reason: Option<Issue>,
    pub selection: Verdict,
    pub selection_reason: Option<Issue>,
    pub equivalence_witnesses: Vec<String>,
    pub equivalence_rejected: Vec<String>,
    pub equivalence_conflicts: Vec<String>,
    pub cross_study_witnesses: Vec<String>,
    pub delivery: Verdict,
    pub delivery_to_effect: Verdict,
    /// A reported transaction need not be timely or authorized.
    pub server_effect: Verdict,
    pub matching_effect: Verdict,
    pub matching_by_deadline: Verdict,
    pub matching_witnesses: Vec<String>,
    pub matching_deadline_witnesses: Vec<String>,
    pub effect: Verdict,
    pub exactly_once: Verdict,
    /// The original joined finding is scoped to the operation.
    pub joined: Verdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_payload_id: Option<String>,
    #[serde(default = "service::payload::unasked")]
    pub payload_identity: service::Claim,
    /// Requires both the operation join and independent payload support.
    #[serde(default = "service::payload::hold")]
    pub payload_bound_effect: Verdict,
    pub dispatch: Verdict,
    pub response: Verdict,
    pub timeout: Verdict,
    pub journal: Verdict,
    pub fulfillment: Verdict,
    pub owner_acceptance: Verdict,
    pub selection_answer: String,
    pub selection_window: clock::Time,
    pub selection_precision_ns: u32,
    pub selection_cutoff_ns: clock::Ns,
    pub selection_time: Option<clock::Time>,
    pub selection_address: Option<std::net::Ipv4Addr>,
    pub historical_handler: Option<clock::Identity>,
    pub selection_witnesses: Vec<String>,
    pub selection_conflicts: Vec<history::Conflict>,
    pub measured_dispatch: Verdict,
    pub measurement_witnesses: Vec<String>,
    pub incompatible: Vec<String>,
    pub exclusions: Vec<assessment::Excluded>,
    pub service_witnesses: Vec<String>,
    pub service_exclusions: Vec<service::Exclusion>,
    pub journal_witnesses: Vec<String>,
    pub independent_journal_witnesses: Vec<String>,
    pub dependent_journal: Vec<String>,
    pub independent_uniqueness: Verdict,
    pub transactions: Vec<String>,
    pub issues: Vec<Issue>,
    pub limit: String,
}

struct Study<'a> {
    b: &'a Binding,
    model: &'a flow::Report,
    service: &'a service::Report,
    attempt: Option<&'a service::AttemptOutcome>,
    request: Option<&'a service::RequestOutcome>,
    finding: &'a clock::Finding,
    check: &'a assessment::Check,
}

impl Study<'_> {
    fn payload_identity(
        &self,
        origin: Verdict,
        independent: Option<&service::RequestOutcome>,
    ) -> service::Claim {
        let Some(request) = self.request.filter(|r| r.expected_payload_id.is_some()) else {
            return service::payload::unasked();
        };
        let b = self.b;
        // A matching operation elsewhere cannot substitute for this exact
        // trial, independent receipt, transaction and attempt.
        let bound = origin == Clear
            && self.attempt.is_some()
            && independent.is_some_and(|proof| {
                proof.payload_identity.verdict == request.payload_identity.verdict
                    && proof.payload_identity.witnesses.contains(&b.trial)
                    && proof.transactions.iter().any(|tx| {
                        tx.transaction == b.transaction
                            && tx.reports.contains(&b.receipt)
                            && tx.attempts.as_slice() == std::slice::from_ref(&b.key)
                    })
            });
        if bound {
            request.payload_identity.clone()
        } else {
            service::Claim {
                verdict: Hold,
                reason: "The payload evidence does not bind this trial to an independent receipt"
                    .into(),
                witnesses: vec![],
                next_action: "Reconcile the exact acceptance, journal receipt and attempt".into(),
            }
        }
    }
}

pub fn evaluate(
    frozen: &case::Output,
    observed: &assessment::Report,
    input: &Input,
) -> Result<Report> {
    input.bounds()?;
    let b = &input.binding;
    ensure!(
        frozen.schema == case::SCHEMA
            && frozen.complete
            && frozen.synthetic_only
            && !frozen.change_authorized
            && !frozen.installation_observed
            && frozen.result_digest.as_deref() == Some(observed.forecast.as_str())
            && observed.forecast == b.forecast
            && observed.forecast == crate::fingerprint(&frozen.analysis)?
            && observed.direct.is_empty(),
        "linkage requires the assessed, frozen flow forecast"
    );
    let case::Answer::Flow(model) = &frozen.analysis else {
        anyhow::bail!("linkage requires a flow forecast");
    };
    let check = observed
        .checks
        .iter()
        .find(|c| c.subject == b.subject)
        .context("subject outside the assessed forecast")?;
    ensure!(
        model.verdict(b.subject).is_some()
            && observed.cutoff < 86_400
            && observed.cutoff == input.history.cutoff
            && observed.cutoff == input.service.cutoff,
        "linkage requires one subject and one knowledge cut"
    );
    let history = history::evaluate(&input.history)?;
    let analysis = history
        .t
        .selection
        .context("standalone selection required")?;
    let finding = &analysis.current;

    let service = service::evaluate(&input.service)?;
    let mut issues = BTreeSet::new();
    let c = b.scope.context.as_ref().context("missing issuer scope")?;
    let scoped = service.scope == b.service_scope
        && c.tenant == service.scope.tenant
        && c.service == service.scope.service
        && service.scope.tenant == model.card.tenant
        && b.scope.realm == "W"
        && model.realm == flow::Realm::W
        && input.service.profile.listener == model.card.listener_id
        && input.service.profile.pool == b.scope.pool;
    if !scoped {
        issues.insert(Issue::ContextMismatch);
    }
    let request = service.requests.iter().find(|r| {
        scoped
            && r.id == b.key.request
            && r.operation == b.key.operation
            && r.idempotency_scope == b.key.idempotency_scope
            && r.principal == b.principal
            && r.account == b.account
            && r.target == b.target
    });
    let attempt = request.and_then(|r| r.attempts.iter().find(|a| a.key == b.key));
    if attempt.is_none() {
        issues.insert(Issue::OperationMismatch);
    }
    let study = Study {
        b,
        model,
        service: &service,
        attempt,
        request,
        finding,
        check,
    };
    let origin = if scoped
        && attempt.is_some()
        && b.qualified_trial()? == b.trial
        && service.observations.iter().any(|o| {
            o.event.id == b.trial
                && matches!(&o.event.fact,service::Fact::Accepted{key,..} if key==&b.key)
        }) {
        Clear
    } else {
        issues.insert(Issue::OriginMismatch);
        Hold
    };
    let bridge = if origin == Clear {
        study.bridge(&mut issues)
    } else {
        None
    };
    let local = identity::resolve(finding);
    let mut proof = identity::Proof::default();
    let selection_reason =
        if finding.cutoff_ns.0 != b.utc_day_ns.0 + i64::from(observed.cutoff) * SECOND {
            Some(Issue::CutoffMismatch)
        } else {
            study
                .selection(&analysis, bridge, input, &local, &mut proof, &issues)
                .err()
        };
    let selection = if let Some(reason) = selection_reason {
        issues.insert(reason);
        Hold
    } else {
        Clear
    };
    let measured = study.measurements(&mut issues);
    let (independent, dependent_journal) = study.independent_journal(&input.service)?;
    let delivery_to_effect =
        study.journal_link(bridge, &measured, independent.as_ref(), &mut issues);
    let effect = request.map_or(Hold, |r| r.effect.verdict);
    let exactly_once = request.map_or(Hold, |r| r.exactly_once.verdict);
    if let Some(r) = request {
        if r.journal.verdict != Clear {
            issues.insert(Issue::JournalOpen);
        }
        if r.effect.verdict == Block {
            issues.insert(
                if r.transactions.iter().any(|t| t.identity.verdict == Block) {
                    Issue::WrongEffect
                } else {
                    Issue::DeadlineMissed
                },
            );
        }
        if r.transactions.len() > 1 {
            issues.insert(Issue::MultipleEffects);
        }
    }
    // Removing dependent records can withhold positive support. It
    // cannot erase adverse evidence or prove that an effect was absent.
    let independent_uniqueness = if exactly_once == Clear
        && independent.as_ref().is_some_and(|r| {
            r.exactly_once.verdict == Clear && r.distinct_commits.contains(&b.transaction)
        }) {
        Clear
    } else {
        Hold
    };
    if exactly_once == Clear && independent_uniqueness != Clear && !dependent_journal.is_empty() {
        issues.insert(Issue::JournalNotIndependent);
    }
    let joined = Verdict::all([
        origin,
        selection,
        if origin == Clear {
            measured.delivery
        } else {
            Hold
        },
        delivery_to_effect,
        effect,
        exactly_once,
        independent_uniqueness,
    ]);
    let expected_payload_id = request.and_then(|r| r.expected_payload_id.clone());
    let payload_identity = study.payload_identity(origin, independent.as_ref());
    let payload_bound_effect =
        service::payload::bound(expected_payload_id.as_deref(), joined, &payload_identity);
    let mut selection_witnesses = finding.actual.witnesses.clone();
    // The historical result retains the entire roster. Only revisions
    // overlapping the actual dispatch support the attempt-level join.
    selection_witnesses.extend(local.witnesses.iter().cloned());
    selection_witnesses.sort();
    selection_witnesses.dedup();
    let mut service_witnesses = BTreeSet::new();
    if let Some(a) = attempt {
        for claim in [
            &a.dispatch,
            &a.response,
            &a.timeout,
            &a.backend_cache,
            &a.retry,
        ] {
            service_witnesses.extend(claim.witnesses.iter().cloned());
        }
    }
    let mut cross_study_witnesses = BTreeSet::new();
    if selection == Clear {
        cross_study_witnesses.extend(selection_witnesses.iter().map(|id| format!("history/{id}")));
        if let Some(a) = attempt {
            cross_study_witnesses.extend(
                a.dispatch
                    .witnesses
                    .iter()
                    .map(|id| format!("service/{id}")),
            );
        }
        cross_study_witnesses.extend(proof.grants.iter().map(|id| format!("grant/{id}")));
        cross_study_witnesses.extend(proof.witnesses.iter().map(|id| format!("equivalence/{id}")));
    }
    let limit=concat!(
        "One synthetic trial. Historical dispatch and local identity belong to the historical scope. ",
        "Selection requires the same qualified issuer identity or a scoped independent equivalence. ",
        "Joined also requires measured client receipt, an independent timely effect and closed uniqueness. ",
        "Payload-bound effect additionally requires the requested synthetic payload identity. ",
        "Shared identity does not prove the reply acknowledged the commit or caused it. ",
        "These records are unauthenticated. No installation, fulfillment, recovery or approval follows."
    ).into();
    Ok(Report {
        binding: b.clone(),
        cutoff: observed.cutoff,
        origin,
        historical_scope: analysis.scope.clone(),
        historical_attempt: analysis.attempt.clone(),
        historical_dispatch: local.dispatch,
        historical_dispatch_witnesses: finding.actual.bridges.clone(),
        historical_dispatch_reason: local.dispatch_reason,
        local_resolution: if local.handler.is_some() { Clear } else { Hold },
        local_handler: local.handler,
        local_resolution_witnesses: local.witnesses,
        local_resolution_reason: local.reason,
        selection,
        selection_reason,
        equivalence_witnesses: proof.witnesses.into_iter().collect(),
        equivalence_rejected: proof.rejected.into_iter().collect(),
        equivalence_conflicts: proof.conflicts.into_iter().collect(),
        cross_study_witnesses: cross_study_witnesses.into_iter().collect(),
        delivery: measured.delivery,
        delivery_to_effect,
        server_effect: request.map_or(Hold, |r| r.server_effect.verdict),
        matching_effect: request.map_or(Hold, |r| r.matching_effect.verdict),
        matching_by_deadline: request.map_or(Hold, |r| r.matching_by_deadline.verdict),
        matching_witnesses: request
            .map(|r| r.matching_effect.witnesses.clone())
            .unwrap_or_default(),
        matching_deadline_witnesses: request
            .map(|r| r.matching_by_deadline.witnesses.clone())
            .unwrap_or_default(),
        effect,
        exactly_once,
        joined,
        expected_payload_id,
        payload_identity,
        payload_bound_effect,
        dispatch: attempt.map_or(Hold, |a| a.dispatch.verdict),
        response: attempt.map_or(Hold, |a| a.response.verdict),
        timeout: attempt.map_or(Hold, |a| a.timeout.verdict),
        journal: request.map_or(Hold, |r| r.journal.verdict),
        fulfillment: request.map_or(Hold, |r| r.fulfillment.verdict),
        owner_acceptance: request.map_or(Hold, |r| r.owner_acceptance.verdict),
        selection_answer: finding.answer_id.clone(),
        selection_window: analysis.time,
        selection_precision_ns: analysis.precision_ns,
        selection_cutoff_ns: finding.cutoff_ns,
        selection_time: finding.actual.time,
        selection_address: finding.actual.address,
        historical_handler: finding.actual.handler.clone(),
        selection_witnesses,
        selection_conflicts: finding.conflicts.clone(),
        measured_dispatch: measured.dispatch,
        measurement_witnesses: measured.witnesses,
        incompatible: measured.incompatible,
        exclusions: measured.exclusions,
        service_witnesses: service_witnesses.into_iter().collect(),
        service_exclusions: service.excluded.clone(),
        journal_witnesses: request
            .map(|r| {
                r.exactly_once
                    .witnesses
                    .iter()
                    .chain(&r.effect.witnesses)
                    .cloned()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect()
            })
            .unwrap_or_default(),
        independent_journal_witnesses: independent
            .as_ref()
            .map(|r| {
                r.exactly_once
                    .witnesses
                    .iter()
                    .chain(&r.effect.witnesses)
                    .cloned()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect()
            })
            .unwrap_or_default(),
        dependent_journal,
        independent_uniqueness,
        transactions: request
            .map(|r| r.distinct_commits.clone())
            .unwrap_or_default(),
        issues: issues.into_iter().collect(),
        limit,
    })
}
