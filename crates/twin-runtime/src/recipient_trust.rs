//! A local recognition decision for the synthetic, limited T1 handover.
//! Replay still enforces the original authority, continuity and disclosure
//! rules. These digest-only reports grant no access and persist no policy.
use crate::replay;
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use twin_core::{Audience, wire::Form};

/// Independent recipient pin for the public T1 package key. SHA-256 covers
/// the SEC1 bytes, not a key label or the hexadecimal text in the roots file.
pub const T1_PACKAGE_SIGNER_SHA256: &str =
    "225f01d8864f14f5bd69bb3421a79361b1bbdee1f000df5e44c59644f1872f39";
const UNAVAILABLE: &str = "limited training handover unavailable";
const LIMITS: &str = "Synthetic recipient decision only. The signer's real-world authority and the truth of the signed observations remain unknown.";

/// An in-memory allowlist for zero or one public package signer. It cannot
/// change the keys used to verify the package, source or grant.
#[derive(Default)]
pub struct RecipientPolicy(Option<String>);

impl RecipientPolicy {
    pub const fn none() -> Self {
        Self(None)
    }

    pub fn recognize_sha256(fingerprint: &str) -> Result<Self> {
        ensure!(
            fingerprint.len() == 64
                && fingerprint
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "expected a lowercase SHA-256 fingerprint"
        );
        Ok(Self(Some(fingerprint.to_owned())))
    }
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Report {
    pub training_only: bool,
    pub audience: &'static str,
    pub purpose: &'static str,
    pub signature_valid: bool,
    pub signer_sha256: String,
    pub signature_sha256: String,
    pub manifest_sha256: String,
    pub source_sha256: String,
    /// Completed ordered replay over authorized role slots, rows and answers.
    pub evidence_sha256: String,
    pub question_sha256: String,
    pub computed_result_sha256: String,
    pub signer_recognized: bool,
    pub trusted_handover: bool,
    pub limits: &'static str,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct Comparison {
    pub recognized: Report,
    pub unrecognized: Report,
}

/// Replay an authorized limited handover under one independently supplied
/// recognition policy. Like ordinary replay this updates the training clock
/// and local attempt journal. A failed verification yields no report.
pub fn assess(
    req: replay::Request<'_>,
    policy: &RecipientPolicy,
    stop: &AtomicBool,
) -> Result<Report> {
    let [report] = evaluate(req, [policy], stop)?;
    Ok(report)
}

/// Hold the verified snapshot fixed across both policies. The recipient
/// pin is independent of whatever signer the verifier actually encounters.
pub fn compare(req: replay::Request<'_>, stop: &AtomicBool) -> Result<Comparison> {
    let expected = RecipientPolicy::recognize_sha256(T1_PACKAGE_SIGNER_SHA256)?;
    let [recognized, unrecognized] = evaluate(req, [&expected, &RecipientPolicy::none()], stop)?;
    ensure!(recognized.signer_recognized, UNAVAILABLE);
    Ok(Comparison {
        recognized,
        unrecognized,
    })
}

fn evaluate<const N: usize>(
    req: replay::Request<'_>,
    policies: [&RecipientPolicy; N],
    stop: &AtomicBool,
) -> Result<[Report; N]> {
    // Exclude full and original requests before opening any evidence.
    ensure!(
        req.scope == Audience::Limited && req.form == Form::Derived,
        UNAVAILABLE
    );
    // The replay updates a local clock, so never use a saved study as its profile.
    crate::compare::guard_output(&req.profile.join("training-clock.sqlite3"))?;
    let review = replay::verify(req, stop)?;
    let (checked, package) = review.checked_package()?;
    ensure!(
        checked.result_matched == Some(true) && !stop.load(Ordering::Acquire),
        UNAVAILABLE
    );
    let evidence = checked
        .work
        .completed_digest
        .as_deref()
        .context(UNAVAILABLE)?;
    let result = checked.computed_result_sha256.context(UNAVAILABLE)?;
    Ok(policies.map(|policy| {
        let recognized = policy.0.as_deref() == Some(package.signer_sha256.as_str());
        Report {
            training_only: checked.training_only,
            audience: req.scope.name(),
            purpose: checked.purpose,
            // Only a successfully verified and rechecked replay reaches here.
            signature_valid: true,
            signer_sha256: package.signer_sha256.clone(),
            signature_sha256: package.signature_sha256.clone(),
            manifest_sha256: checked.manifest_sha256.to_owned(),
            source_sha256: checked.source_sha256.to_owned(),
            evidence_sha256: evidence.to_owned(),
            question_sha256: checked.question_sha256.to_owned(),
            computed_result_sha256: result.to_owned(),
            signer_recognized: recognized,
            trusted_handover: recognized,
            limits: LIMITS,
        }
    }))
}

#[cfg(test)]
mod tests;
