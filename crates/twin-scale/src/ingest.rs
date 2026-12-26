//! Virtual, single-partition replay of Twin 3.3 §§31A–C, 32, 32U/V/Y/Z.
//! Every source item has a prescribed identity, scheduled time and byte/row weight.
//! The clock and durability observer are simulated. No payload or authority is opened.
use crate::{Grade, Study};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};

mod simulation;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Profile {
    Uniform,
    HeavyLate,
    Withheld,
    ActiveCrash,
}

impl Profile {
    fn interrupted(self) -> bool {
        matches!(self, Self::Withheld | Self::ActiveCrash)
    }

    fn early_items(self) -> usize {
        if self == Self::ActiveCrash { 16 } else { 0 }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Fault {
    None,
    LostAuthority,
    StaleCheckpoint,
    MissingSuffix,
    LaggingStandby,
    OpenTransfer,
    EarlyRelease,
    LostHeavy,
    DuplicateForLoss,
    ExactRetry,
    AbortBatchOnce,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    profile: Profile,
    fault: Fault,
    regular_slots: u8,
    burst_slots: u8,
    cycle_us: u64,
    read_bytes_per_s: u64,
    fence_and_reopen_us: u64,
    suffix_receipts_per_s: u64,
    drain_us: u64,
    rows_per_s: u64,
    validation_queue_us: u64,
    validation_work_us: u64,
}

impl Input {
    fn validate(&self) -> Result<()> {
        ensure!(
            (1..=8).contains(&self.regular_slots) && (1..=8).contains(&self.burst_slots),
            "Each compatible batch limit must be between 1 and 8."
        );
        ensure!(
            (1..=1_000_000).contains(&self.cycle_us)
                && (1_000_000..=1_000_000_000_000).contains(&self.read_bytes_per_s)
                && (1..=1_000_000_000).contains(&self.suffix_receipts_per_s)
                && (1..=1_000_000_000).contains(&self.rows_per_s),
            "Cycle or rate is outside the finite simulation envelope."
        );
        ensure!(
            [
                self.fence_and_reopen_us,
                self.drain_us,
                self.validation_queue_us,
                self.validation_work_us
            ]
            .into_iter()
            .all(|us| us <= 900_000_000),
            "Each fixed phase allowance must fit within 900 seconds."
        );
        ensure!(
            self.profile.interrupted()
                || !matches!(
                    self.fault,
                    Fault::LostAuthority
                        | Fault::StaleCheckpoint
                        | Fault::MissingSuffix
                        | Fault::LaggingStandby
                        | Fault::OpenTransfer
                        | Fault::EarlyRelease
                ),
            "This fault requires a withheld or active crash profile."
        );
        Ok(())
    }
}

pub fn examples() -> &'static [(&'static str, &'static str)] {
    &[
        ("withheld", "Hold all burst bytes until recovery"),
        ("uniform", "Schedule 10,000 devices uniformly"),
        (
            "heavy-late",
            "Put every heavy device in the last five minutes",
        ),
        (
            "active-crash",
            "Lose eight acknowledgments and stage eight more",
        ),
        ("six-cap", "Cap each compatible batch at six"),
        ("serial-hot", "Serialize the burst at 10 ms per item"),
        ("lost-authority", "Remove authority at the crash"),
        ("stale-checkpoint", "Restore day 29 instead of day 30"),
        ("suffix-hole", "Remove one covered suffix entry"),
        ("lagging-standby", "Stop the standby one receipt short"),
        ("open-transfer", "Leave a transfer unsettled at the cut"),
        ("early-release", "Leak one extra burst item before the cut"),
        ("lost-heavy", "Lose one heavy receipt"),
        (
            "duplicate-for-loss",
            "Replace one heavy ID with a duplicate",
        ),
        (
            "exact-retry",
            "Retry a covered item without a second effect",
        ),
        ("abort-once", "Abort and retry one full transaction"),
        (
            "slow-validation",
            "Spend 91 seconds including the validation queue",
        ),
        (
            "slow-reopen",
            "Miss the writer recovery limit by 1 microsecond",
        ),
    ]
}

pub fn example(slug: &str) -> Result<Input> {
    let mut input = Input {
        profile: Profile::Withheld,
        fault: Fault::None,
        regular_slots: 8,
        burst_slots: 8,
        cycle_us: 12_500,
        read_bytes_per_s: 2_000_000_000,
        // 37.5 seconds to check 375,000 positions, 800 µs more in the active trial.
        fence_and_reopen_us: 7_499_200,
        suffix_receipts_per_s: 10_000,
        drain_us: 1_000_000,
        rows_per_s: 400_000,
        validation_queue_us: 0,
        validation_work_us: 90_000_000,
    };
    match slug {
        "withheld" => {}
        "uniform" => input.profile = Profile::Uniform,
        "heavy-late" => input.profile = Profile::HeavyLate,
        "active-crash" => input.profile = Profile::ActiveCrash,
        "six-cap" => {
            input.regular_slots = 6;
            input.burst_slots = 6;
        }
        "serial-hot" => {
            input.profile = Profile::HeavyLate;
            input.burst_slots = 1;
            input.cycle_us = 10_000;
        }
        "lost-authority" => {
            input.profile = Profile::ActiveCrash;
            input.fault = Fault::LostAuthority;
        }
        "stale-checkpoint" => input.fault = Fault::StaleCheckpoint,
        "suffix-hole" => input.fault = Fault::MissingSuffix,
        "lagging-standby" => input.fault = Fault::LaggingStandby,
        "open-transfer" => input.fault = Fault::OpenTransfer,
        "early-release" => {
            input.profile = Profile::ActiveCrash;
            input.fault = Fault::EarlyRelease;
        }
        "lost-heavy" => input.fault = Fault::LostHeavy,
        "duplicate-for-loss" => input.fault = Fault::DuplicateForLoss,
        "exact-retry" => input.fault = Fault::ExactRetry,
        "abort-once" => input.fault = Fault::AbortBatchOnce,
        "slow-validation" => input.validation_queue_us = 1_000_000,
        "slow-reopen" => input.fence_and_reopen_us = 7_500_001,
        _ => bail!("Unknown intake example."),
    }
    Ok(input)
}

pub fn evaluate(input: &Input) -> Result<Study> {
    input.validate()?;
    simulation::run(input)
}
