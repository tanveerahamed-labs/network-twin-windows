//! Durable ordered attempts. Check the input identity before opening
//! a journal. A restart always evaluates independently from unit zero.
use crate::{
    decode, input,
    journal::{Journal, Plan},
    ordered::{self, Progress, Status},
};
use anyhow::{Result, ensure};
use serde::Serialize;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use twin_core::{
    reason::{self, Inspection, Mode},
    wire, *,
};

#[derive(Serialize)]
pub struct Outcome {
    pub identity: String,
    pub step: Progress,
    pub restarted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<Inspection>,
}
pub struct Run<'a> {
    pub input: &'a Path,
    pub journal: &'a Path,
    pub resume: Option<&'a Path>,
    pub case: u16,
    pub workers: usize,
    pub budget: u64,
}
pub(crate) struct Evaluation {
    pub(crate) step: Progress,
    pub(crate) answer: Option<Inspection>,
}
impl Evaluation {
    pub(crate) fn commit(&mut self, journal: &mut Journal, cancel: &AtomicBool) -> Result<()> {
        if self.step.status == Status::Complete {
            // A cancellation observed by this coordinator before the final
            // commit owns the terminal record. Completion is submitted once.
            if cancel.load(Ordering::Acquire) {
                self.step.completed_digest = None;
                self.step.status = Status::Cancelled;
                self.answer = None;
            }
            journal.record(&self.step)?;
        }
        Ok(())
    }
}
pub(crate) fn evaluate(
    inputs: Inputs,
    scope: Audience,
    config: (bool, usize, u64),
    cancel: &AtomicBool,
    journal: &mut Journal,
    evaluator: impl FnOnce(Inputs, u64) -> Result<Inspection>,
) -> Result<Evaluation> {
    let (derived, workers, budget) = config;
    let mut checkpoint = |p: &Progress| -> Result<()> {
        if p.status != Status::Complete {
            journal.record(p)?;
        }
        Ok(())
    };
    let verified = if derived {
        ordered::verify_derived(&inputs, scope, workers, budget, cancel, &mut checkpoint)?
    } else {
        ordered::verify(&inputs, scope, workers, budget, cancel, &mut checkpoint)?
    };
    let mut answer = None;
    let step = if !verified.ready() {
        verified.progress().clone()
    } else {
        match evaluator(inputs, budget) {
            Err(e) if e.is::<reason::Interrupted>() => {
                let stop = e.downcast::<reason::Interrupted>()?;
                ensure!(
                    !stop.cancelled || cancel.load(Ordering::Acquire),
                    "unconfirmed evaluator cancellation"
                );
                if stop.cancelled && stop.prefix < verified.progress().prefix {
                    // The evaluator is replaying the already verified inputs. Its
                    // cursor identifies where it noticed cancellation, not a new
                    // commit boundary. Only the ordered verifier may set that boundary.
                    verified
                        .cancelled(|p| journal.cancel_during_replay(p, stop.prefix, &stop.next))?
                } else {
                    verified.interrupted(
                        stop.prefix,
                        &stop.next,
                        stop.cancelled,
                        &mut checkpoint,
                    )?
                }
            }
            Err(_) if cancel.load(Ordering::Acquire) => verified.cancelled(&mut checkpoint)?,
            Err(e) => return Err(e),
            Ok(v) => {
                let p = verified.finish(&v, cancel, &mut checkpoint)?;
                if p.status == Status::Complete {
                    answer = Some(v);
                }
                p
            }
        }
    };
    Ok(Evaluation { step, answer })
}
pub fn run(request: Run<'_>, cancel: &AtomicBool) -> Result<Outcome> {
    let Run {
        input: path,
        journal: dest,
        resume,
        case,
        workers,
        budget,
    } = request;
    ensure!(
        matches!(workers, 1 | 4 | 16),
        "worker profile must be 1, 4 or 16"
    );
    let scope = if case == 10 {
        Audience::Limited
    } else {
        Audience::Full
    };
    let mode = Mode::Card(case);
    let files = input::stage_scope(path, scope)?;
    ensure!(
        exercise::example(case)? == files,
        "select the exact declared exercise input"
    );
    let identity = reason::input_identity(&files, mode, scope, CUTOFF);
    input::disjoint(path, dest)?;
    let decoded = decode(&files, cancel)?;
    let mut journal = Journal::begin(
        dest,
        resume,
        Plan {
            identity: &identity,
            case,
            scope,
            derived: false,
            workers,
            budget,
            inputs: &decoded,
        },
    )?;
    let mut done = evaluate(
        decoded,
        scope,
        (false, workers, budget),
        cancel,
        &mut journal,
        |sheets, limit| reason::evaluate(&files, sheets, mode, scope, CUTOFF, limit, cancel),
    )?;
    let result = match done.answer.as_ref() {
        Some(v) if v.projection_issue.is_none() => Some(digest(&wire::result(v)?)),
        _ => None,
    };
    done.commit(&mut journal, cancel)?;
    let result_sha256 = if done.step.status == Status::Complete {
        result
    } else {
        None
    };
    Ok(Outcome {
        identity,
        step: done.step,
        restarted: resume.is_some(),
        result_sha256,
        answer: done.answer,
    })
}

#[cfg(test)]
mod replay_tests;
