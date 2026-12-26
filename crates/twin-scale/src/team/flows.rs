use super::*;
use crate::retention::{Action as Act, Case, History, Version};
use crate::transfer::{Action as Transit, Direction};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub requests: Vec<Request>,
}
pub fn examples() -> &'static [(&'static str, &'static str)] {
    FLOWS
}
pub const FLOWS: &[(&str, &str)] = &[
    ("lost-ack", "Recover after a lost acknowledgment"),
    ("pending", "Keep an uncovered head private"),
    ("publish-first", "Commit before cancellation"),
    ("cancel-first", "Cancel before publication"),
    ("claim-first", "Suppress a departure after its claim"),
    ("in-doubt", "Do not repeat an uncertain delivery"),
    ("replacement", "Replace a worker before acceptance"),
    ("stale-worker", "Fence the old generation"),
    ("covered-retry", "Reconcile a replacement after rollback"),
    ("late-retry", "Resolve after lease expiry"),
    ("clock-edge", "Test the exclusive grant deadline"),
    ("no-authority", "Suspend when authority is missing"),
    ("late-observer", "Delay an observer across takeover"),
    ("revoked", "Withdraw authority before disclosure"),
    ("wrong-group", "Refuse a different group"),
    ("handoff", "Finish a child after cancellation"),
    ("retired", "Restore without reviving retired work"),
    ("wrong-parent", "Reject a mixed revision"),
    ("duplicate", "Resolve identical publication twice"),
];
fn work() -> Vec<Operation> {
    let mut ops = Vec::new();
    for parcel in [Parcel::Orders, Parcel::Billing] {
        ops.push(Stage {
            parcel,
            root: Root::New,
        });
        ops.push(Accept {
            parcel,
            root: Root::New,
        });
    }
    ops
}
pub fn example(slug: &str) -> Result<Input> {
    let cover = || Cover { through: 0 };
    let publish = || Publish { parent: Root::Old };
    let reading = || Read { root: Root::New };
    let mut a = work();
    a.extend([cover(), Approve { root: Root::New }, cover()]);
    let claim = || Claim { number: 42 };
    let start = || Begin { number: 42 };
    let ack = || Acknowledge { number: 42 };
    let mut previous_epoch = false;
    let mut stale_worker = false;
    match slug {
        "lost-ack" => a.extend([
            publish(),
            cover(),
            claim(),
            cover(),
            start(),
            cover(),
            Takeover,
            cover(),
            ack(),
            cover(),
            ack(),
            reading(),
        ]),
        "pending" => a.extend([publish(), reading()]),
        "publish-first" => a.extend([publish(), Cancel, cover(), reading()]),
        "cancel-first" => a.extend([Cancel, publish(), cover()]),
        "claim-first" => a.extend([publish(), cover(), claim(), Cancel, cover(), start()]),
        "in-doubt" => a.extend([
            publish(),
            cover(),
            claim(),
            cover(),
            start(),
            cover(),
            Cancel,
            cover(),
            Takeover,
            cover(),
            start(),
        ]),
        "replacement" | "stale-worker" => {
            stale_worker = slug == "stale-worker";
            a.splice(
                0..0,
                [
                    Stage {
                        parcel: Parcel::Orders,
                        root: Root::New,
                    },
                    Reassign,
                ],
            );
            a.extend([publish(), cover(), reading()]);
        }
        "late-retry" => a.extend([
            publish(),
            cover(),
            Accept {
                parcel: Parcel::Orders,
                root: Root::New,
            },
        ]),
        "clock-edge" | "no-authority" | "wrong-group" => a.extend([publish(), cover(), reading()]),
        "late-observer" => {
            a.extend([Takeover, cover()]);
            previous_epoch = true;
        }
        "revoked" => a.extend([
            publish(),
            cover(),
            Revoke {
                actor: Actor::Analyst,
            },
            reading(),
        ]),
        "covered-retry" => {
            a.splice(
                0..0,
                [
                    Stage {
                        parcel: Parcel::Orders,
                        root: Root::New,
                    },
                    Reassign,
                ],
            );
            a.extend([
                publish(),
                cover(),
                claim(),
                cover(),
                start(),
                cover(),
                Takeover,
                cover(),
                ack(),
                cover(),
                reading(),
            ]);
        }
        "wrong-parent" => a.push(Publish { parent: Root::New }),
        "duplicate" => a.extend([publish(), cover(), publish(), reading()]),
        "handoff" => {
            let movement = |request| Transfer { request };
            let id = String::from("east");
            let payload = String::from("group_a");
            let direction = Direction::AToB;
            a = vec![
                movement(Transit::Reserve {
                    id: id.clone(),
                    direction,
                    payload: payload.clone(),
                }),
                movement(Transit::Accept {
                    id: id.clone(),
                    direction,
                    payload: payload.clone(),
                }),
                Cancel,
                cover(),
                movement(Transit::Receipt {
                    id: id.clone(),
                    direction,
                    payload: payload.clone(),
                }),
                movement(Transit::Finish {
                    id,
                    direction,
                    payload,
                }),
                cover(),
            ];
        }
        "retired" => {
            let item = |request| Retention { request };
            a = vec![
                item(Act::Delete {
                    case: Case::Primary,
                }),
                cover(),
                item(Act::Retire {
                    version: Version::PrivateV1,
                }),
                cover(),
                item(Act::Reclaim {
                    version: Version::PrivateV1,
                }),
                cover(),
                item(Act::Restore {
                    history: History::Complete,
                }),
                cover(),
                Takeover,
                cover(),
                item(Act::Reconcile {
                    history: History::Complete,
                }),
                cover(),
                item(Act::Inspect {
                    case: Case::Independent,
                }),
                item(Act::Inspect {
                    case: Case::Primary,
                }),
            ];
        }
        _ => anyhow::bail!("unknown team scenario"),
    }
    let mut requests = Vec::new();
    let mut ack_seen = false;
    let (mut epoch, mut generation, mut grant, mut at) = (1, 1, 1, 0);
    // Independent script assembly. Read-only steps never advance position.
    // The trace supplies explicit identities so edits cannot rebind a later request.
    for (index, act) in a.into_iter().enumerate() {
        let mut q = Request::new(act);
        q.epoch = epoch;
        q.generation = generation;
        q.grant = grant;
        if let Cover { through } = &mut q.action {
            *through = at;
        }
        let mut advance = true;
        match q.action {
            Reassign => generation += 1,
            Takeover => epoch += 1,
            Revoke { .. } => grant += 1,
            Read { .. }
            | Receipt { .. }
            | Transfer {
                request: Transit::Receipt { .. },
            }
            | Retention {
                request: Act::Inspect { .. },
            } => advance = false,
            Publish { .. } if slug == "cancel-first" || slug == "duplicate" && index > 7 => {
                advance = false
            }
            Acknowledge { .. } => {
                advance = !ack_seen;
                ack_seen = true;
            }
            _ => {}
        }
        if advance {
            at += 1;
        }
        requests.push(q);
    }
    let last = requests.last_mut().unwrap();
    match slug {
        "clock-edge" => {
            last.earliest = 28;
            last.latest = 30;
        }
        "covered-retry" => {
            let mut stale = requests[3].clone();
            stale.generation = 1;
            requests.insert(7, stale);
            let mut suspended = requests[4].clone();
            suspended.action = Receipt {
                parcel: Parcel::Orders,
            };
            suspended.authority = false;
            requests.insert(8, suspended.clone());
            suspended.authority = true;
            requests.insert(9, suspended);
        }
        "no-authority" => last.authority = false,
        "wrong-group" => last.scope = Scope::East,
        "late-retry" => {
            last.earliest = 21;
            last.latest = 21;
        }
        _ if previous_epoch => last.epoch = 1,
        _ if stale_worker => {
            let mut old = requests[2].clone();
            old.generation = 1;
            requests.insert(2, old);
        }
        _ => {}
    }
    Ok(Input { requests })
}

pub fn evaluate(input: &Input) -> Result<Study> {
    ensure!(
        (1..=96).contains(&input.requests.len()),
        "supply 1..96 steps"
    );
    let mut state = State::default();
    let mut outcomes = Vec::new();
    for q in &input.requests {
        let c = state.apply(q)?;
        outcomes.push((state.position, state.covered, state.epoch, c));
    }
    let visible = if state.new_visible() {
        "Successor"
    } else {
        "Previous"
    };
    let mut study = Study::new(
        "team",
        "Which revision can a reader use?",
        format!(
            "{visible} revision visible. {} of {} positions covered. {}. {}. {}.",
            state.covered,
            state.position,
            if state.publication.is_some() {
                "One publication recorded"
            } else {
                "No publication recorded"
            },
            if state.starts() == 1 {
                "One simulated departure"
            } else {
                "No simulated departure"
            },
            state.delivery()
        ),
        if state.started.is_some() && state.ack.is_none() {
            "Reconcile the original delivery ID before any further work. No external message was sent."
        } else if state.position != state.covered {
            "Check the committed prefix with the current observer. Keep earlier visibility until it is covered."
        } else if state.retention.pending() {
            "Reconcile the isolated history, missing version or open pin before marking custody complete."
        } else if state.cancelled {
            "Inspect the recorded order. Cancellation stops new work and preserves earlier decisions."
        } else {
            "Live session saves the built-in tutorials. Use Save input to keep an edited exercise."
        },
    );
    study.metric("Visible revision", visible);
    study.metric("Covered positions", state.covered);
    study.metric("Committed positions", state.position);
    study.metric("Recovery epoch", state.epoch);
    study.metric("Worker generation", state.generation);
    study.metric("Covered work slots", state.receipt_count());
    study.metric(
        "Publication records",
        u32::from(state.publication.is_some()),
    );
    study.metric("Simulated departures", state.starts());
    study.metric("Delivery", state.delivery());
    study.metric(
        "New work",
        if state.cancelled {
            "Stopped"
        } else {
            "Subject to grants"
        },
    );
    study.metric("Transfer ledger", state.transfers.status());
    study.metric("Retention ledger", state.retention.status());
    let step = input.requests.len().div_ceil(10);
    let mut interrupted = false;
    for (i, (request, (position, covered, epoch, c))) in
        input.requests.iter().zip(&outcomes).enumerate()
    {
        let mut grade = c.grade;
        // Only a recorded mutation can later gain coverage. A refused attempt
        // remains on record even if subsequent work reaches the desired state.
        if c.changed {
            grade = if *position <= state.covered {
                Grade::Clear
            } else {
                Grade::Hold
            };
        }
        interrupted |= !c.changed && grade != Grade::Clear;
        let label = format!("{:02} · {}", i + 1, request.action.label());
        let status = if c.changed && *position > *covered && *position <= state.covered {
            " Covered later."
        } else {
            ""
        };
        study.finding(format!("step-{}",i+1),grade,label,
   format!("{} · {} · epoch {epoch} · position {position} · covered through {covered} at this step.\n{}{status}",request.actor.name(),c.code,c.detail),vec![format!("/requests/{i}")]);
        if (i + 1) % step == 0 || i + 1 == input.requests.len() {
            study.point(
                format!("Step {}", i + 1),
                *covered,
                *position,
                if position == covered {
                    Grade::Clear
                } else {
                    Grade::Hold
                },
            );
        }
    }
    let unresolved = state.started.is_some() && state.ack.is_none();
    let queued = !state.transfers.drained();
    let late = state.covered != state.position;
    let custody = state.retention.pending();
    let incomplete = state.publication.is_none() && !state.cancelled && state.assignment_opened;
    let waiting_claim = state.claim.is_some() && state.started.is_none() && !state.cancelled;
    let need = late || unresolved || queued || custody || incomplete || waiting_claim;
    let final_grade = if state.transfers.failed() {
        Grade::Block
    } else if need {
        Grade::Hold
    } else {
        Grade::Clear
    };
    study.finding("closure",final_grade,"Outstanding obligations",format!(
    "Custody pending {custody}. Unfinished publication {incomplete}. Unreleased claim {waiting_claim}. Uncovered positions {}. Open transfers {}. Failed child {}. Unconfirmed departure {}. Earlier refusals or unresolved attempts {}. This exercise records decisions, not physical delivery.",
    state.position-state.covered,queued,state.transfers.failed(),unresolved,interrupted),vec!["/requests".into()]);
    Ok(study)
}
