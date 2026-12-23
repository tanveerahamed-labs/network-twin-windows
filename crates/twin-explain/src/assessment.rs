//! Independent observations are opened only against a completed, replayed
//! prediction. A named action, an interface arrival and a receipt are
//! different claims, even when one record supports more than one of them.
use crate::{
    Verdict,
    case::{Answer, Output},
    direct::Direction,
    flow::{self, Header, Phase, Subject},
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod claims;
mod routes;
mod terminal;
#[cfg(test)]
mod tests;

macro_rules! tags { ($($name:ident { $($tag:ident),+ }),+ $(,)?) => { $(
    #[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
    #[serde(rename_all="snake_case")]
    pub enum $name { $($tag),+ }
)+ } }

tags! {
    Kind { Delivered, Discard, Allow, Missing, NamedDeny, Dispatched, Deny },
    Leg { Frontend, Upstream, Database, Control },
    PortDirection { Ingress, Egress },
    Site { Ingress, Listener, Dispatch, Database, ReturnFilter, Interface, Member, Backend, Client },
    Coverage { Event, Complete, Partial, Unknown },
    Predicate { Permit, NamedDeny, ListenerReceipt, Dispatch, RequestReceipt, InterfaceReceipt,
        MemberReceipt, BackendReceipt, ClientReceipt, Discard, NonDelivery, Completion },
    Exclusion { Unlinked, NotIndependent, WrongRealm, WrongRevision, WrongInstant,
        WrongSubject, AmbiguousTrial, WrongTenant, WrongActor, WrongTarget, WrongLocation,
        WrongDirection, WrongHeader, WrongPhase, WrongLeg, WrongSession, WrongGeneration,
        MissingScope, UnsupportedEvent, Missing, IncompleteCapture, LossyCapture }
}

/// A port's observation direction is separate from transport direction.
/// actor identifies the exercised branch incarnation or control sender.
/// target identifies the object to which the observation applies.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub forecast: String,
    pub observer: String,
    pub tenant: String,
    pub actor: String,
    pub member: Option<String>,
    pub session: Option<String>,
    pub generation: Option<u32>,
    pub target: String,
    pub site: Site,
    pub leg: Leg,
    pub direction: Direction,
    pub port_direction: PortDirection,
    pub header: Header,
    pub rule: Option<String>,
    pub coverage: Coverage,
    pub lossy: Option<bool>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub id: String,
    pub family: String,
    pub origin: String,
    pub realm: String,
    pub trial: String,
    pub intended: Subject,
    pub actual: Option<Subject>,
    pub at: u32,
    pub known_at: u32,
    pub location: String,
    pub kind: Kind,
    pub linked: bool,
    pub authoritative: bool,
    pub phase: Option<Phase>,
    pub model_revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<Scope>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectObservation {
    pub forecast: String,
    pub observer: String,
    pub id: String,
    pub family: String,
    pub origin: String,
    pub realm: String,
    pub trial: String,
    pub session: String,
    pub generation: u32,
    pub direction: Direction,
    pub phase: Phase,
    pub at: u32,
    pub known_at: u32,
    pub model_revision: String,
    pub intended: String,
    pub intended_object: String,
    pub actual: Option<String>,
    pub actual_object: Option<String>,
    pub location: String,
    pub header: Header,
    pub kind: Kind,
    pub coverage: Coverage,
    pub lossy: Option<bool>,
    pub linked: bool,
    pub authoritative: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub forecast: String,
    pub cutoff: u32,
    #[serde(default)]
    pub records: Vec<Observation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub direct: Vec<DirectObservation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linkage: Option<Box<crate::linkage::Input>>,
}

/// All references are sorted and unique. Repeated reports by one family
/// retain their event identities without becoming independent families.
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct Sample {
    pub trial: String,
    pub observed: Verdict,
    pub agreement: Verdict,
    pub support: Vec<String>,
    pub opposition: Vec<String>,
    pub families: Vec<String>,
    pub conflict: bool,
    pub incompatible: Vec<String>,
    pub rules: Vec<String>,
    pub rule_agreement: Option<Verdict>,
}
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct Claim {
    pub predicate: Predicate,
    pub phase: Phase,
    pub predicted: Verdict,
    pub observed: Verdict,
    pub agreement: Verdict,
    pub samples: Vec<Sample>,
    pub witnesses: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct EnforcementCheck {
    pub requirement: flow::Enforcement,
    pub predicted: Verdict,
    pub observed: Verdict,
    pub agreement: Verdict,
    pub samples: Vec<Sample>,
    pub witnesses: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct Excluded {
    pub id: String,
    pub reason: Exclusion,
}
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct Check {
    pub subject: Subject,
    pub predicted: Verdict,
    pub observed: Verdict,
    pub agreement: Verdict,
    pub witnesses: Vec<String>,
    pub excluded: Vec<String>,
    pub exclusions: Vec<Excluded>,
    pub claims: Vec<Claim>,
    pub enforcement: Vec<EnforcementCheck>,
    pub records: Vec<Observation>,
}
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct DirectCheck {
    pub direction: Direction,
    pub phase: Phase,
    pub at: u32,
    pub header: Header,
    pub predicted_traversal: Verdict,
    pub predicted_identity: Verdict,
    pub required: String,
    pub required_object: String,
    pub predicted: Verdict,
    pub observed: Verdict,
    pub agreement: Verdict,
    pub traversal: Verdict,
    pub identity: Verdict,
    pub terminal_agreement: Verdict,
    pub samples: Vec<Sample>,
    pub witnesses: Vec<String>,
    pub excluded: Vec<String>,
    pub exclusions: Vec<Excluded>,
    pub records: Vec<DirectObservation>,
}
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct Report {
    pub forecast: String,
    pub cutoff: u32,
    pub checks: Vec<Check>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub direct: Vec<DirectCheck>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linkage: Option<Box<crate::linkage::Report>>,
    pub agreement: Verdict,
    pub limit: String,
}

impl Evidence {
    pub fn bounds(&self) -> Result<()> {
        if let Some(q) = &self.linkage {
            ensure!(
                self.direct.is_empty(),
                "operation linkage requires a flow forecast"
            );
            q.bounds()?;
        }
        ensure!(
            self.cutoff < 86400 && self.records.len() + self.direct.len() <= 512,
            "observation limit"
        );
        ensure!(
            self.records.is_empty() || self.direct.is_empty(),
            "mixed observation studies"
        );
        ensure!(
            self.forecast.len() == 64 && self.forecast.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid prediction binding"
        );
        let mut ids = BTreeSet::new();
        let valid = |s: &String| crate::valid_id(s);
        for r in &self.records {
            ensure!(
                [&r.id, &r.family, &r.origin, &r.realm, &r.trial, &r.location]
                    .into_iter()
                    .all(valid)
                    && r.model_revision.as_ref().is_none_or(valid)
                    && ids.insert(&r.id)
                    && r.at <= r.known_at
                    && r.known_at < 86400,
                "ambiguous observation"
            );
            if let Some(s) = &r.scope {
                ensure!(
                    s.forecast == self.forecast
                        && [&s.observer, &s.tenant, &s.actor, &s.target]
                            .into_iter()
                            .all(valid)
                        && s.member.as_ref().is_none_or(valid)
                        && s.session.as_ref().is_none_or(valid)
                        && s.generation.is_none_or(|g| g > 0)
                        && s.header.documentation()
                        && s.rule.as_ref().is_none_or(valid),
                    "invalid observation scope"
                );
            }
        }
        for r in &self.direct {
            ensure!(
                r.forecast == self.forecast
                    && [
                        &r.id,
                        &r.observer,
                        &r.family,
                        &r.origin,
                        &r.realm,
                        &r.trial,
                        &r.location,
                        &r.session,
                        &r.intended,
                        &r.intended_object,
                        &r.model_revision
                    ]
                    .into_iter()
                    .all(valid)
                    && r.actual.as_ref().is_none_or(valid)
                    && r.actual_object.as_ref().is_none_or(valid)
                    && r.header.documentation()
                    && r.generation > 0
                    && ids.insert(&r.id)
                    && r.at <= r.known_at
                    && r.known_at < 86400,
                "ambiguous terminal observation"
            );
        }
        Ok(())
    }
}

fn commitment(frozen: &Output) -> Result<&str> {
    let digest = frozen
        .result_digest
        .as_deref()
        .context("incomplete forecast")?;
    ensure!(
        frozen.schema == crate::case::SCHEMA
            && frozen.complete
            && frozen.synthetic_only
            && !frozen.change_authorized
            && !frozen.installation_observed
            && digest == crate::fingerprint(&frozen.analysis)?,
        "inconsistent forecast"
    );
    Ok(digest)
}

pub fn examine(frozen: &Output, actual: &Evidence) -> Result<Report> {
    ensure!(
        commitment(frozen)? == actual.forecast,
        "observation refers to another forecast"
    );
    actual.bounds()?;
    let (checks, direct) = match &frozen.analysis {
        Answer::Flow(model) if actual.direct.is_empty() => (claims::check(model, actual), vec![]),
        Answer::Direct(model) if actual.records.is_empty() => {
            (vec![], terminal::check(model, actual))
        }
        _ => bail!("observations require the corresponding network forecast"),
    };
    // All reported phases must cover the same trials. Neither an opening
    // handshake nor a later response supplies the other phase's receipt.
    let paired = direct.windows(2).all(|pair| {
        pair[0]
            .samples
            .iter()
            .map(|s| &s.trial)
            .eq(pair[1].samples.iter().map(|s| &s.trial))
    });
    let agreement = Verdict::all(
        checks
            .iter()
            .map(|c| c.agreement)
            .chain(direct.iter().map(|c| c.agreement))
            .chain((!paired).then_some(Verdict::Hold)),
    );
    let mut report = Report {
        linkage: None,
        forecast: actual.forecast.clone(),
        cutoff: actual.cutoff,
        checks,
        direct,
        agreement,
        limit: concat!(
            "Agreement covers only the linked synthetic trials. ",
            "Stage actions and terminal receipts require distinct evidence. ",
            "Installation, business effect and approval require separate evidence."
        )
        .into(),
    };
    if let Some(q) = &actual.linkage {
        report.linkage = Some(Box::new(crate::linkage::evaluate(frozen, &report, q)?));
    }
    Ok(report)
}

/// Built-in synthetic evidence, available only for its already frozen
/// matching forecast. Never used to evaluate or choose a forecast.
pub fn linked_example(frozen: &Output) -> Result<Evidence> {
    measured_exercise(frozen, crate::linkage::example)
}
pub fn dual_issuer_example(frozen: &Output) -> Result<Evidence> {
    measured_exercise(frozen, crate::linkage::dual_issuer_example)
}
pub fn payload_example(frozen: &Output) -> Result<Evidence> {
    measured_exercise(frozen, crate::linkage::payload_example)
}
type Exercise = fn() -> Result<(crate::flow::Input, Evidence, crate::linkage::Input)>;
fn measured_exercise(frozen: &Output, example: Exercise) -> Result<Evidence> {
    let expected = commitment(frozen)?;
    let (_, mut observed, inputs) = example()?;
    ensure!(
        expected == observed.forecast,
        "select the full narrow flow for the linked observation exercise"
    );
    observed.linkage = Some(Box::new(inputs));
    observed.bounds()?;
    Ok(observed)
}
pub fn blank(frozen: &Output) -> Result<Evidence> {
    template(frozen, false)
}

/// Emit every supported location, including for the default legacy topology.
pub fn scoped_blank(frozen: &Output) -> Result<Evidence> {
    template(frozen, true)
}

fn template(frozen: &Output, detailed: bool) -> Result<Evidence> {
    let forecast = commitment(frozen)?.to_owned();
    let (cutoff, mut records, mut direct) = match &frozen.analysis {
        Answer::Flow(model) => (
            model.cutoff.max(model.at),
            routes::blank(model, detailed),
            vec![],
        ),
        Answer::Direct(model) => (
            model.sequence.iter().map(|d| d.at).fold(
                model.cutoff.max(model.forward.at).max(model.reverse.at),
                u32::max,
            ),
            vec![],
            terminal::blank(model),
        ),
        _ => bail!("select a flow or direct review"),
    };
    for scope in records.iter_mut().filter_map(|r| r.scope.as_mut()) {
        scope.forecast.clone_from(&forecast);
    }
    for record in &mut direct {
        record.forecast.clone_from(&forecast);
    }
    let evidence = Evidence {
        linkage: None,
        forecast,
        cutoff,
        records,
        direct,
    };
    evidence.bounds()?;
    Ok(evidence)
}

fn compare(predicted: Verdict, observed: Verdict) -> Verdict {
    if predicted == Verdict::Hold || observed == Verdict::Hold {
        Verdict::Hold
    } else if predicted == observed {
        Verdict::Clear
    } else {
        Verdict::Block
    }
}

fn truth(value: bool) -> Verdict {
    if value {
        Verdict::Clear
    } else {
        Verdict::Block
    }
}

fn coverage(kind: Kind, extent: Coverage, lossy: Option<bool>) -> Option<Exclusion> {
    match (kind, extent, lossy) {
        (Kind::Missing, _, Some(true)) => Some(Exclusion::LossyCapture),
        (Kind::Missing, _, _) => Some(Exclusion::Missing),
        (_, Coverage::Unknown | Coverage::Partial, _) => Some(Exclusion::IncompleteCapture),
        (_, Coverage::Complete, Some(true)) => Some(Exclusion::LossyCapture),
        _ => None,
    }
}

#[derive(Default)]
struct Votes {
    support: BTreeSet<String>,
    opposition: BTreeSet<String>,
    families: BTreeSet<String>,
    rules: BTreeSet<String>,
    incompatible: BTreeSet<String>,
}
impl Votes {
    fn push(&mut self, id: &str, family: &str, yes: bool) {
        self.families.insert(family.into());
        if yes {
            self.support.insert(id.into());
        } else {
            self.opposition.insert(id.into());
        }
    }
    fn finish(self, trial: &str, predicted: Verdict, rule_agreement: Option<Verdict>) -> Sample {
        let conflict = !self.incompatible.is_empty()
            || (!self.support.is_empty() && !self.opposition.is_empty())
            || self.rules.len() > 1;
        let observed = if conflict || (self.support.is_empty() && self.opposition.is_empty()) {
            Verdict::Hold
        } else {
            truth(!self.support.is_empty())
        };
        let agreement = if conflict {
            Verdict::Hold
        } else {
            Verdict::all(std::iter::once(compare(predicted, observed)).chain(rule_agreement))
        };
        Sample {
            trial: trial.into(),
            observed,
            agreement,
            conflict,
            incompatible: self.incompatible.into_iter().collect(),
            rule_agreement,
            support: self.support.into_iter().collect(),
            opposition: self.opposition.into_iter().collect(),
            families: self.families.into_iter().collect(),
            rules: self.rules.into_iter().collect(),
        }
    }
}

fn references(samples: &[Sample]) -> Vec<String> {
    samples
        .iter()
        .flat_map(|s| s.support.iter().chain(&s.opposition))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
