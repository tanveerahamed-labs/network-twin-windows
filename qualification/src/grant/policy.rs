//! The outer checks are independent of every assertion inside the example.
//! Values here are fixed to one fictional Orders review, epoch and policy.

use super::MAX_OUTPUT;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Principal {
    Reader,
    SecondEngineer,
    ChangeOwner,
}

#[derive(Clone, Copy, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    View,
    Run,
    Approve,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    pub(super) principal: Principal,
    action: Action,
    tenant: u16,
    group: String,
    group_revision: u16,
    case_revision: u16,
    procedure_version: u16,
    selected_step: String,
    policy_version: u16,
    issuer_version: u16,
    generation: u64,
    epoch: u64,
    scope: String,
    pub(super) source: String,
    start_s: u64,
    end_s: u64,
    last_trusted_s: u64,
    max_offline_s: u64,
}

impl Grant {
    fn fixture(&self) -> Option<&'static str> {
        match (self.principal, self.action, self.selected_step.as_str()) {
            (Principal::Reader, Action::View, "b") => Some("view"),
            (Principal::SecondEngineer, Action::Run, "b") => Some("missing-b"),
            (Principal::SecondEngineer, Action::Run, "guest") => Some("guest-violation"),
            (Principal::ChangeOwner, Action::Approve, "b") => Some("approve"),
            _ => None,
        }
    }

    fn installed(&self) -> bool {
        self.tenant == 1
            && self.group == "west"
            && self.group_revision == 4
            && self.case_revision == 7
            && self.procedure_version == 1
            && self.policy_version == 3
            && self.issuer_version == 2
            && self.generation == 6
            && self.epoch == 9
            && self.scope == "orders-ingress/local-review/study"
            && self.fixture().is_some()
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Current {
    earliest_s: u64,
    latest_s: u64,
    epoch: u64,
    generation: u64,
    issuer_valid: bool,
    continuous: bool,
    revoked: bool,
    erased: bool,
    immediate_revocation: bool,
    view_allowed: bool,
    action_allowed: bool,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Claim {
    pub(super) grant: Grant,
    now: Current,
}

#[derive(Serialize)]
struct Projection<'a> {
    status: &'static str,
    action: Action,
    source: &'a str,
    digest: &'a str,
    study: &'a twin_scale::Study,
}

impl Claim {
    pub(super) fn admits(&self, elapsed: Duration) -> bool {
        let g = &self.grant;
        let n = &self.now;
        // The authority provides the trusted interval. Elapsed local time
        // since challenge issuance can only narrow it, never extend a grant.
        let Some(latest) = n.latest_s.checked_add(elapsed.as_secs()) else {
            return false;
        };
        elapsed < Duration::from_secs(30)
            && g.installed()
            && n.epoch == g.epoch
            && n.generation == g.generation
            && n.issuer_valid
            && n.continuous
            && !n.revoked
            && !n.erased
            && !n.immediate_revocation
            && n.view_allowed
            && n.action_allowed
            && n.earliest_s <= n.latest_s
            && n.earliest_s >= g.start_s
            && n.earliest_s >= g.last_trusted_s
            && latest < g.end_s
            && g.max_offline_s <= 60
            && latest
                .checked_sub(g.last_trusted_s)
                .is_some_and(|age| age < g.max_offline_s)
    }

    pub(super) fn follows(&self, previous: &Self) -> bool {
        self.grant == previous.grant
            && self.now.earliest_s >= previous.now.earliest_s
            && self.now.latest_s >= previous.now.latest_s
    }

    pub(super) fn evaluate(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        // First inspect the payload after both open and resume proofs. Bind
        // the inner historical access profile and saved case to the installed
        // fictional fixture. Only a run can supply new typed observations.
        let document: Value = twin_scale::strict(bytes).ok()?;
        let input = document.get("input")?;
        let fixture = twin_scale::procedure::example(self.grant.fixture()?).ok()?;
        let reference = serde_json::to_value(fixture).ok()?;
        if document.get("format")? != twin_scale::FORMAT
            || document.get("kind")? != "procedure"
            || input.get("access")? != reference.get("access")?
            || input.pointer("/handover/saved")? != reference.pointer("/handover/saved")?
            || (self.grant.action != Action::Run && input != &reference)
        {
            return None;
        }

        let review = twin_scale::review(bytes).ok()?;
        let source = review.source.as_deref()?;
        if source != self.grant.source || review.bytes? != bytes.len() || review.withheld() {
            return None;
        }
        let mut output = serde_json::to_vec(&Projection {
            status: "released",
            action: self.grant.action,
            source,
            digest: &review.digest,
            study: &review.study,
        })
        .ok()?;
        output.push(b'\n');
        (output.len() <= MAX_OUTPUT).then_some(output)
    }
}
