use super::{Action, Case, Grade, History, Ledger, LocalContext, Outcome, Result, Version, ensure};
use crate::Study;
use anyhow::bail;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub epoch: u16,
    pub covered: u16,
    pub operation: Action,
    pub expect: Outcome,
}

pub fn examples() -> &'static [(&'static str, &'static str)] {
    &[
        ("shared-held", "Delete one case, keep the held copy"),
        ("pin-race", "Race export against deletion"),
        ("lost-history", "Restore without erasure history"),
        (
            "dependency-loss",
            "Follow a missing object through its readers",
        ),
        ("version-boundary", "Retire just one revision"),
        ("uncovered-work", "Lose an unconfirmed export receipt"),
    ]
}

// Example builder only. The evaluator has no knowledge of the example slug.
#[derive(Default)]
struct Trace {
    steps: Vec<Step>,
    epoch: u16,
}

impl Trace {
    fn step(&mut self, operation: Action, expect: Outcome) {
        self.at(self.steps.len() as u16, operation, expect);
    }

    fn at(&mut self, covered: u16, operation: Action, expect: Outcome) {
        self.steps.push(Step {
            epoch: self.epoch,
            covered,
            operation,
            expect,
        });
    }

    fn takeover(&mut self) {
        self.epoch += 1;
    }
}

pub fn example(slug: &str) -> Result<Input> {
    use Action::{
        Delete, Export, Inspect, Lose, LoseManifest, Pin, Reclaim, Reconcile, Restore, Retire,
        Retrieve, Unpin,
    };
    use Case::{Derived, Held, Independent, Primary, Source};
    use History::{Complete, Missing};
    use Outcome as O;
    use Version::{PrivateV1, SharedV1, SourceV1, SourceV2};

    let mut t = Trace {
        epoch: 1,
        steps: Vec::new(),
    };
    let restore = Restore { history: Complete };
    let reconcile = Reconcile { history: Complete };
    let independent = Inspect { case: Independent };
    let delete = Delete { case: Primary };
    let retire = Retire { version: PrivateV1 };
    let reclaim = Reclaim { version: PrivateV1 };
    let shared = Retire { version: SharedV1 };
    match slug {
        "shared-held" => {
            t.step(Inspect { case: Primary }, O::Available);
            t.step(delete, O::Deleted);
            t.step(shared, O::Held);
            t.step(reclaim, O::NeedRetirement);
            t.step(retire, O::RetirementRecorded);
            t.at(4, reclaim, O::NeedCoverage);
            t.at(5, reclaim, O::Reclaimed);
            t.step(restore, O::Isolated);
            t.step(independent, O::NeedReplay);
            t.step(reconcile, O::NeedEpoch);
            t.takeover();
            t.step(reconcile, O::Reconciled);
            t.at(10, independent, O::NeedCoverage);
            t.step(Inspect { case: Primary }, O::Suppressed);
            t.step(Inspect { case: Held }, O::Held);
            t.step(
                Retrieve {
                    case: Primary,
                    version: PrivateV1,
                },
                O::Retired,
            );
            t.step(shared, O::Held);
            t.step(independent, O::Available);
        }
        "pin-race" => {
            let pin = Pin {
                case: Primary,
                pin: 1,
            };
            let send = Export {
                case: Primary,
                pin: 1,
            };
            let delivered = Export {
                case: Independent,
                pin: 2,
            };
            let interrupted = Export {
                case: Source,
                pin: 3,
            };
            t.step(pin, O::Pinned);
            t.at(0, send, O::NeedCoverage);
            t.step(pin, O::AlreadyRecorded);
            t.step(
                Pin {
                    case: Independent,
                    pin: 1,
                },
                O::Conflict,
            );
            t.step(delete, O::Deleted);
            t.step(retire, O::ActivePin);
            t.step(send, O::Suppressed);
            t.step(
                Unpin {
                    case: Primary,
                    pin: 1,
                },
                O::Released,
            );
            t.step(retire, O::RetirementRecorded);
            t.step(reclaim, O::Reclaimed);
            t.step(pin, O::Suppressed);
            t.step(
                Pin {
                    case: Independent,
                    pin: 2,
                },
                O::Pinned,
            );
            t.step(delivered, O::Exported);
            t.step(
                Pin {
                    case: Source,
                    pin: 3,
                },
                O::Pinned,
            );
            t.step(restore, O::Isolated);
            t.takeover();
            t.step(reconcile, O::Reconciled);
            t.step(delivered, O::PriorExport);
            t.step(interrupted, O::Restart);
            t.step(
                Pin {
                    case: Source,
                    pin: 4,
                },
                O::Pinned,
            );
            t.step(
                Export {
                    case: Source,
                    pin: 4,
                },
                O::Exported,
            );
        }
        "lost-history" => {
            t.step(delete, O::Deleted);
            t.step(Restore { history: Missing }, O::Isolated);
            t.takeover();
            t.step(reconcile, O::MissingHistory);
            t.step(Inspect { case: Primary }, O::NeedReplay);
            t.step(independent, O::NeedReplay);
        }
        "dependency-loss" => {
            t.step(Lose { version: SourceV1 }, O::LossRecorded);
            t.step(restore, O::Isolated);
            t.takeover();
            t.step(reconcile, O::Reconciled);
            t.step(Inspect { case: Source }, O::Quarantined);
            t.step(Inspect { case: Derived }, O::Quarantined);
            t.step(
                Retrieve {
                    case: Independent,
                    version: SourceV2,
                },
                O::Available,
            );
            t.step(LoseManifest { case: Independent }, O::ManifestLost);
            t.step(independent, O::InventoryGap);
            t.step(Inspect { case: Primary }, O::Available);
        }
        "version-boundary" => {
            t.step(Delete { case: Source }, O::Deleted);
            t.step(Retire { version: SourceV1 }, O::LiveReference);
            t.step(Delete { case: Derived }, O::Deleted);
            t.step(Retire { version: SourceV1 }, O::RetirementRecorded);
            t.step(Reclaim { version: SourceV2 }, O::LiveReference);
            t.step(restore, O::Isolated);
            t.takeover();
            t.step(reconcile, O::Reconciled);
            t.step(Reclaim { version: SourceV1 }, O::Reclaimed);
            t.step(
                Retrieve {
                    case: Source,
                    version: SourceV1,
                },
                O::Retired,
            );
            t.step(
                Retrieve {
                    case: Independent,
                    version: SourceV1,
                },
                O::NotReferenced,
            );
            t.step(
                Retrieve {
                    case: Independent,
                    version: SourceV2,
                },
                O::Available,
            );
        }
        "uncovered-work" => {
            t.step(
                Pin {
                    case: Primary,
                    pin: 7,
                },
                O::Pinned,
            );
            t.step(
                Export {
                    case: Primary,
                    pin: 7,
                },
                O::Exported,
            );
            t.at(1, restore, O::Isolated);
            t.takeover();
            t.step(reconcile, O::Uncertain);
            t.step(
                Export {
                    case: Primary,
                    pin: 7,
                },
                O::NeedReplay,
            );
            t.step(independent, O::NeedReplay);
        }
        _ => bail!("Unknown retention example"),
    }
    Ok(Input { steps: t.steps })
}

pub fn evaluate(input: &Input) -> Result<Study> {
    ensure!(
        (1..=64).contains(&input.steps.len()),
        "Use 1 through 64 retention steps"
    );
    let mut ledger = Ledger::default();
    let mut previous = (0, 0);
    let mut observed = Vec::with_capacity(input.steps.len());
    let mut matched = 0_u64;
    let mut refusals = 0_u64;
    for (index, step) in input.steps.iter().enumerate() {
        ensure!(
            step.epoch > 0 && step.epoch >= previous.0,
            "Epoch must be positive and nondecreasing"
        );
        ensure!(step.covered >= previous.1, "Coverage cannot go backwards");
        previous = (step.epoch, step.covered);
        let context = LocalContext {
            epoch: u64::from(step.epoch),
            generation: 1,
            position: index as u64 + 1,
            covered: u64::from(step.covered),
            cancelled: false,
        };
        let actual = ledger.apply(&step.operation, &context)?;
        matched += u64::from(actual == step.expect.change());
        refusals += u64::from(actual.grade != Grade::Clear);
        observed.push(actual);
    }
    ledger.check()?;
    let total = observed.len() as u64;
    // Agreement with the requested outcomes is the sole study score.
    // Derive custody and coverage from replayed changes independently.
    let pending = ledger.pending();
    let uncovered = ledger
        .receipts
        .iter()
        .filter(|record| record.context.position > u64::from(previous.1))
        .count();
    let closure = match (pending, uncovered > 0) {
        (true, true) => "Custody remains open and changes await coverage.",
        (true, false) => "Custody remains open despite coverage of every recorded change.",
        (false, true) => "Recorded changes still await coverage.",
        (false, false) => "No open custody obligations or uncovered changes remain in this model.",
    };
    let next = if matched != total {
        "Inspect the first mismatch against the event order, the covered prefix and the exact root. Repeat from the original tutorial inventory."
    } else if pending {
        "Check open readers, isolated recovery, missing objects and incomplete manifests. Keep affected operations suspended while their evidence is missing."
    } else if uncovered > 0 {
        "Add a later observation with the covered prefix through the last change to test settlement."
    } else {
        "Try moving the covered position one event earlier or changing the requested version. A matching refusal still forbids the operation."
    };
    let mut report = Study::new(
        "retention",
        "Can an old backup resurrect deleted evidence?",
        format!(
            "{matched} of {total} modeled decisions matched the supplied expectations. The score measures agreement only and grants no access. {closure} {}",
            ledger.status()
        ),
        next,
    );
    report.metric("Decisions", total);
    report.metric("Matched expectations", matched);
    report.metric("Refused operations", refusals);
    report.metric("Accepted state changes", ledger.receipts.len());
    report.metric("Final covered prefix", previous.1);
    report.metric("Final epoch", previous.0);
    report.metric(
        "Custody obligations (unscored)",
        if pending { "Pending" } else { "None open" },
    );
    report.metric("Uncovered changes (unscored)", uncovered);
    let overall = if matched == total {
        Grade::Clear
    } else {
        Grade::Block
    };
    report.point("Matched outcomes", matched, total, overall);
    for (index, (step, actual)) in input.steps.iter().zip(observed).enumerate() {
        let expected = step.expect.change();
        let grade = if expected == actual {
            Grade::Clear
        } else {
            Grade::Block
        };
        report.finding(
            format!("retention.step.{}", index + 1),
            grade,
            format!("Step {} · {}", index + 1, actual.code),
            format!(
                "Expected {}. Observed {} with {:?} at epoch {}, covered through {}. {}",
                expected.code, actual.code, actual.grade, step.epoch, step.covered, actual.detail
            ),
            vec![format!("/steps/{index}")],
        );
    }
    Ok(report)
}
