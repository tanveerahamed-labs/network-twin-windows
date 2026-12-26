//! R08 synthetic permission snapshots. Nothing here authenticates a real person.
use super::steps::Step;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    View,
    Run,
    Approve,
    Export,
}

impl Operation {
    pub fn label(self) -> &'static str {
        match self {
            Self::View => "View saved progress",
            Self::Run => "Run the scoped checks",
            Self::Approve => "Review approval permission",
            Self::Export => "Review export permission",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Principal {
    FirstEngineer,
    SecondEngineer,
    Reader,
    ChangeOwner,
    Custodian,
    OutsideGroup,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rights {
    pub view: bool,
    pub run: bool,
    pub approve: bool,
    pub export: bool,
}

impl Principal {
    // Per-checkpoint rights can narrow this independent role ceiling.
    fn ceiling(self) -> Rights {
        Rights {
            view: self != Self::OutsideGroup,
            run: matches!(self, Self::FirstEngineer | Self::SecondEngineer),
            approve: self == Self::ChangeOwner,
            export: self == Self::Custodian,
        }
    }
}

impl Rights {
    fn permits(self, action: Operation) -> bool {
        match action {
            Operation::View => self.view,
            Operation::Run => self.run,
            Operation::Approve => self.approve,
            Operation::Export => self.export,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    West,
    East,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Audience {
    Local,
    ReviewTeam,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub tenant: u16,
    pub case_revision: u16,
    pub procedure_version: u16,
    pub group: Group,
    pub group_revision: u16,
    pub policy_version: u16,
    pub issuer_version: u16,
    pub generation: u16,
    pub selected_step: Step,
}

impl Pin {
    pub fn installed(selected_step: Step) -> Self {
        Self {
            tenant: 1,
            case_revision: 7,
            procedure_version: 1,
            group: Group::West,
            group_revision: 4,
            policy_version: 3,
            issuer_version: 2,
            generation: 6,
            selected_step,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Context {
    AuthenticatedLocalReview,
    Unauthenticated,
    ForeignProcess,
    OtherEnvironment,
    DifferentPurpose,
    PartialFields,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub actor: Principal,
    pub context: Context,
    pub pin: Pin,
    pub rights: Rights,
    pub audience: Audience,
    pub revoked: bool,
    pub issuer_valid: bool,
    pub time_continuous: bool,
    pub online_verified: bool,
    pub earliest_s: u64,
    pub latest_s: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub pin: Pin,
    pub saved_sha256: String,
    pub start_s: u64,
    pub end_s: u64,
    pub last_trusted_s: u64,
    pub max_offline_s: u32,
    pub immediate_revocation: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Access {
    pub operation: Operation,
    pub grant: Grant,
    pub open: Check,
    pub resume: Check,
    pub disclosure: Check,
}

fn audience(operation: Operation) -> Audience {
    match operation {
        Operation::Export => Audience::ReviewTeam,
        _ => Audience::Local,
    }
}

impl Check {
    fn admits(self, grant: &Grant, operation: Operation) -> bool {
        let ceiling = self.actor.ceiling();
        let time_ok = self.time_continuous
            && self.earliest_s <= self.latest_s
            && self.earliest_s >= grant.start_s
            && self.earliest_s >= grant.last_trusted_s
            && self.latest_s < grant.end_s;
        // §28B ends access when the maximum age is reached. A local
        // resume never refreshes the independent time anchor.
        let age_ok = self.online_verified
            || (!grant.immediate_revocation
                && self
                    .latest_s
                    .checked_sub(grant.last_trusted_s)
                    .is_some_and(|age| age < u64::from(grant.max_offline_s)));
        time_ok
            && age_ok
            && !self.revoked
            && self.issuer_valid
            && self.context == Context::AuthenticatedLocalReview
            && self.pin == grant.pin
            && self.audience == audience(operation)
            && ceiling.permits(operation)
            && self.rights.permits(operation)
            // Every product of this particular study is also a disclosure.
            && ceiling.view
            && self.rights.view
    }
}

impl Access {
    pub fn admitted(&self) -> bool {
        let grant = &self.grant;
        let ordered = |left: Check, right: Check| {
            left.earliest_s <= right.earliest_s && left.latest_s <= right.latest_s
        };
        grant.pin == Pin::installed(grant.pin.selected_step)
            && self.open.admits(grant, self.operation)
            && self.resume.admits(grant, self.operation)
            && self.disclosure.admits(grant, self.operation)
            && ordered(self.open, self.resume)
            && ordered(self.resume, self.disclosure)
            && self.resume.actor == self.disclosure.actor
    }

    pub fn fixture(operation: Operation, pin: Pin, saved_sha256: String) -> Self {
        let (first, second) = match operation {
            Operation::View => (Principal::Reader, Principal::Reader),
            Operation::Run => (Principal::FirstEngineer, Principal::SecondEngineer),
            Operation::Approve => (Principal::ChangeOwner, Principal::ChangeOwner),
            Operation::Export => (Principal::Custodian, Principal::Custodian),
        };
        let checkpoint = |actor: Principal, at: u64| Check {
            actor,
            context: Context::AuthenticatedLocalReview,
            pin,
            rights: actor.ceiling(),
            audience: audience(operation),
            revoked: false,
            issuer_valid: true,
            time_continuous: true,
            online_verified: false,
            earliest_s: at,
            latest_s: at,
        };
        Self {
            operation,
            grant: Grant {
                pin,
                saved_sha256,
                start_s: 100,
                end_s: 200,
                last_trusted_s: 100,
                max_offline_s: 60,
                immediate_revocation: false,
            },
            open: checkpoint(first, 100),
            resume: checkpoint(second, 130),
            disclosure: checkpoint(second, 140),
        }
    }
}
