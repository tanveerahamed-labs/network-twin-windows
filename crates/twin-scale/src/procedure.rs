//! R08. Rehearse one versioned Orders handover without executing a request.
//! The grant and observations are invented inputs, never actual authority.
mod access;
mod steps;
#[cfg(test)]
mod tests;

use self::access::{Access, Operation, Pin};
use self::steps::{Branch, Effect, Evidence, Progress, Record, STEPS, Source, Step};
use crate::{Grade, Study};
use anyhow::{Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

const KIND: &str = "procedure";
const WITHHELD: &str = "access-withheld";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    access: Access,
    // The outer transport bounds the JSON document. Defer all private
    // schema checks so even a malformed body cannot discriminate refusals.
    #[serde(default)]
    handover: Value,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    pin: Pin,
    evidence: Evidence,
    progress: Progress,
}

impl Saved {
    // This is a deterministic equality check over a fixed schema. Both the
    // digest and the example are local inputs. It is not a trust credential.
    fn digest(self) -> Result<String> {
        let bytes = serde_json::to_vec(&("orders-ingress-v1", self))?;
        Ok(hex::encode(Sha256::digest(bytes)))
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Handover {
    saved: Saved,
    resumed: Evidence,
}

pub fn examples() -> &'static [(&'static str, &'static str)] {
    &[
        ("missing-b", "Resume with B's policy missing"),
        ("restored-b", "Recheck B with an installed policy"),
        ("contradiction", "Resolve competing policy summaries"),
        ("guest-violation", "Keep a guest violation visible"),
        ("timer-only", "Keep progress after an unrelated timer"),
        ("view", "View a saved investigation"),
        ("approve", "Check approval on the reviewed revision"),
        ("export", "Check a scoped export audience"),
        ("revoked", "Withdraw access before disclosure"),
        ("changed-step", "Reject a different selection on resume"),
        ("expired", "Reach the offline age limit"),
    ]
}

pub fn example(slug: &str) -> Result<Input> {
    let mut operation = Operation::Run;
    let allow = Record {
        revision: 1,
        effect: Effect::Permit,
        source: Source::EffectiveAtCut,
        budget_units: 3,
        elapsed_s: 4,
        stored_source: false,
    };
    let mut evidence = Evidence {
        a: allow,
        b: Record {
            effect: Effect::Missing,
            source: Source::UnboundSummary,
            ..allow
        },
        guest: Record {
            effect: Effect::DenyByG,
            ..allow
        },
        unrelated_timer_s: 10,
    };
    match slug {
        "view" => operation = Operation::View,
        "approve" => {
            operation = Operation::Approve;
            evidence.b = allow;
        }
        "export" => {
            operation = Operation::Export;
            evidence.b = allow;
        }
        "missing-b" | "restored-b" | "contradiction" | "guest-violation" | "timer-only"
        | "revoked" | "changed-step" | "expired" => {}
        _ => bail!("Unknown procedure example."),
    }
    let pin = Pin::installed(if slug == "guest-violation" {
        Step::Guest
    } else {
        Step::B
    });
    let saved = Saved {
        pin,
        evidence,
        progress: evidence.replay(None),
    };
    let mut access = Access::fixture(operation, pin, saved.digest()?);
    let mut resumed = evidence;
    match slug {
        "restored-b" => {
            resumed.b = Record {
                revision: 2,
                ..allow
            }
        }
        "contradiction" => {
            resumed.b.revision = 2;
            resumed.b.effect = Effect::Conflicting;
        }
        "guest-violation" => {
            resumed.guest = Record {
                revision: 2,
                ..allow
            }
        }
        "timer-only" => resumed.unrelated_timer_s = 1000,
        "revoked" => access.disclosure.revoked = true,
        "changed-step" => access.resume.pin.selected_step = Step::Guest,
        "expired" => {
            access.disclosure.earliest_s = 160;
            access.disclosure.latest_s = 160;
        }
        _ => {}
    }
    Ok(Input {
        access,
        handover: serde_json::to_value(Handover { saved, resumed })?,
    })
}

/// Outer callers must also suppress source identity, lengths, input data,
/// witness previews and all other input-derived decorations on this result.
pub fn withheld(study: &Study) -> bool {
    study.kind == KIND && study.findings.iter().any(|item| item.id == WITHHELD)
}

fn denial() -> Study {
    let mut result = Study::new(
        KIND,
        "Access withheld",
        "This simulation cannot disclose a result.",
        "Obtain fresh scoped authorization before trying again.",
    );
    result.finding(
        WITHHELD,
        Grade::Block,
        "Authorization required",
        "No protected content is available for this request.",
        vec!["/access".into()],
    );
    result
}

pub fn evaluate(input: &Input) -> Result<Study> {
    let access = &input.access;
    if !access.admitted() {
        return Ok(denial());
    }
    // Verify the exact saved case before examining any proposed update.
    // An unreadable or substituted seal does not identify its contents.
    let Some(saved) = input
        .handover
        .get("saved")
        .and_then(|v| Saved::deserialize(v).ok())
    else {
        return Ok(denial());
    };
    if saved.pin != access.grant.pin
        || saved.digest()? != access.grant.saved_sha256
        || serde_json::to_value(saved)? != input.handover["saved"]
    {
        return Ok(denial());
    }
    if access.operation != Operation::Run
        && input.handover.get("resumed") != input.handover.pointer("/saved/evidence")
    {
        return Ok(denial());
    }
    let handover = Handover::deserialize(&input.handover)
        .map_err(|_| anyhow!("Invalid procedure handover shape."))?;
    // Reject positional substitutes for named records. Findings use
    // named JSON pointers, so wire shape matters as well as typed values.
    ensure!(
        serde_json::to_value(handover)? == input.handover,
        "Invalid procedure handover shape."
    );
    saved.evidence.check(saved.evidence)?;
    ensure!(
        saved.evidence.replay(None) == saved.progress,
        "Saved progress does not match the pinned evidence."
    );
    let resumed = handover.resumed;
    resumed.check(saved.evidence)?;
    let progress = if access.operation == Operation::Run {
        resumed.replay(Some((saved.evidence, saved.progress)))
    } else {
        saved.progress
    };
    let current = Saved {
        pin: saved.pin,
        evidence: resumed,
        progress,
    };
    report(access, saved, current)
}

fn report(access: &Access, saved: Saved, current: Saved) -> Result<Study> {
    let progress = current.progress;
    let summary = match progress.grade() {
        Grade::Block => {
            "An ingress requirement fails. Preserve that failure even while other checks remain open."
        }
        Grade::Hold => {
            "At least one ingress check is unresolved. Conclusive checks retain their own evidence."
        }
        Grade::Clear => {
            "The warehouse and named guest requirements pass at this modeled cut. End-to-end delivery remains unverified."
        }
    };
    let mut r = Study::new(KIND, "Orders ingress handover", summary, progress.next());
    r.metric("Operation", access.operation.label());
    r.metric("Pinned selection", current.pin.selected_step.name());
    r.metric("Procedure", "Orders ingress v1");
    r.metric("Case", "Example / West / revision 7 / 10:00");
    r.metric("Prior stop", saved.progress.stop_label());
    r.metric("Current stop", progress.stop_label());
    r.metric("Saved SHA-256", &access.grant.saved_sha256);
    r.metric("Current SHA-256", current.digest()?);
    let note = match access.operation {
        Operation::View => "The reader may inspect only the pinned saved result.",
        Operation::Run => "The engineer resuming the procedure passed a fresh scope check.",
        Operation::Approve => {
            "Approval permission applies only to the exact reviewed revision. No approval was recorded."
        }
        Operation::Export => {
            "Export permission is scoped to the review team. No data was exported."
        }
    };
    // A confirmed violation leads the technical findings, even if the
    // selected observation is on a different unresolved step.
    let mut order = STEPS;
    order.sort_by_key(|&step| std::cmp::Reverse(progress.branch(step).grade()));
    let mut reopened = 0_u64;
    for step in order {
        let prior = saved.evidence.record(step);
        let now = current.evidence.record(step);
        let before = saved.progress.branch(step);
        let result = progress.branch(step);
        let disposition = if prior == now {
            "Retained"
        } else {
            reopened += 1;
            "Rechecked"
        };
        let name = step.name();
        let key = step.key();
        let observation = match result {
            Branch::TimedOut | Branch::InsufficientBudget => "No rule determination was admitted.",
            _ => now.observation(),
        };
        r.metric(
            format!("{name} outcome"),
            format!("{disposition} / {}", result.label()),
        );
        r.finding(
            format!("step-{key}"),
            result.grade(),
            format!("{name} / {}", result.label()),
            format!(
                "{} {disposition}. Earlier revision {} gave {}. Revision {} now gives {}. {} {}",
                step.question(),
                prior.revision,
                before.label(),
                now.revision,
                result.label(),
                observation,
                explanation(result)
            ),
            vec![
                format!("/handover/saved/evidence/{key}"),
                format!("/handover/saved/progress/{key}"),
                format!("/handover/resumed/{key}"),
            ],
        );
    }
    r.finding(
        "scope",
        Grade::Clear,
        "Scoped permission rehearsal",
        format!(
            "Simulated permission passed at open, resume and disclosure. {note} No real permission follows from this result."
        ),
        vec!["/access/operation".into(), "/access/grant".into(), "/access/open".into(),
             "/access/resume".into(), "/access/disclosure".into(), "/handover/saved/pin".into()],
    );
    r.finding(
        "progress",
        Grade::Clear,
        "Saved progress reproduced",
        "The saved selection, source revisions, independent outcomes and stop reason were checked before reuse. Only changed step inputs reopen an obligation.",
        vec!["/handover/saved/evidence".into(), "/handover/saved/progress".into(),
             "/access/grant/saved_sha256".into()],
    );
    r.metric("Reopened steps", reopened);
    r.point(
        "Conclusive at open",
        saved.progress.conclusive(),
        3,
        saved.progress.grade(),
    );
    r.point(
        "Conclusive on resume",
        progress.conclusive(),
        3,
        progress.grade(),
    );
    Ok(r)
}

fn explanation(branch: Branch) -> &'static str {
    match branch {
        Branch::Pass => "The scoped effective rule supports the required control.",
        Branch::Violation => {
            "The effective rule contradicts the requirement. Keep this finding visible."
        }
        Branch::Missing => {
            "Both pass and violation remain feasible. A summary or another realm cannot fill this gap."
        }
        Branch::Conflict => {
            "Both outcomes remain live until installation state and observer identity resolve the summaries."
        }
        Branch::InsufficientBudget => {
            "There is no unit available for this check. The outcome is unknown."
        }
        Branch::TimedOut => "The local 30 second limit was reached. The outcome is unknown.",
        Branch::Unsupported => "No supported interpretation exists. The outcome is unknown.",
    }
}
