//! A local synthetic QA witness for one installed reader reopening one saved
//! S3 review and receiving its report. The observation supplies no
//! code signature, machine identity, grant, trusted time or release authority.
//! The application can only verify. The opt-in smoke test uses an ephemeral key.

use crate::input::{self, Dir};
use anyhow::{Result, ensure};
use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
use serde::{Deserialize, Serialize};
use std::{fs::File, path::Path};
use twin_compare::valid_id;
use twin_core::digest;

const PROFILE: &str = "network-twin/s3/local-synthetic-qa/review-reopen-receive-json/1";
const MAX_RECEIPT: usize = 2048;

/// Identifiers are synthetic and local to the exercise. The case root is the
/// saved Output revision. The result hash covers the complete JSON replay,
/// including the selected focus and investigation, without the line ending.
/// The recipient hash covers the complete received projection. Identical
/// projections issued for different saves still have distinct receipts.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub candidate: String,
    pub candidate_sha256: String,
    pub installation: String,
    pub recipient: String,
    pub recipient_version: u64,
    pub recipient_at: u64,
    pub handover_receipt: String,
    pub recipient_result_sha256: String,
    pub case_root: String,
    pub result_sha256: String,
}

/// Supply both from the local test plan independently of the receipt.
pub struct Expected<'a> {
    pub witness: &'a VerifyingKey,
    pub observation: &'a Observation,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    observation: Observation,
    signature: String,
    // Unsigned display metadata. Never returned as verified information.
    report_name: String,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
pub struct VerifiedObservation {
    profile: &'static str,
    observation: Observation,
}

impl VerifiedObservation {
    pub fn observation(&self) -> &Observation {
        &self.observation
    }
}

fn message(observation: &Observation) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&(PROFILE, observation))?)
}

fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

// Keep the C: directory and read-only file handles across the smoke launch.
fn pin(path: &Path, expected: &str) -> Result<(Dir, File)> {
    let (dir, name) = input::safe_file_location(path)?;
    let file = dir.open_file(&name)?;
    let bytes = input::read_pinned(&file, 128 * 1024 * 1024)?;
    ensure!(
        !bytes.is_empty() && digest(&bytes) == expected,
        "installed candidate differs"
    );
    Ok((dir, file))
}

/// Verify a signed local observation against independent expectations and
/// the bytes of the selected candidate. This function never launches a file.
pub fn verify(
    candidate: &Path,
    signed: &[u8],
    expected: &Expected<'_>,
) -> Result<VerifiedObservation> {
    ensure!(
        (1..=MAX_RECEIPT).contains(&signed.len()),
        "invalid observation size"
    );
    let receipt: Receipt = serde_json::from_slice(signed)?;
    ensure!(
        serde_json::to_vec(&receipt)? == signed && receipt.signature.len() == 128,
        "invalid observation encoding"
    );
    let observation = receipt.observation;
    let signature = Signature::from_slice(&hex::decode(receipt.signature)?)?;
    expected
        .witness
        .verify(&message(&observation)?, &signature)
        .map_err(|_| anyhow::anyhow!("unverified local witness"))?;
    ensure!(
        &observation == expected.observation
            && valid_id(&observation.candidate)
            && valid_id(&observation.installation)
            && valid_id(&observation.recipient)
            && observation.recipient_version > 0
            && is_digest(&observation.handover_receipt)
            && is_digest(&observation.recipient_result_sha256)
            && is_digest(&observation.candidate_sha256)
            && is_digest(&observation.case_root)
            && is_digest(&observation.result_sha256),
        "observation outside the expected local scope"
    );
    let _handles = pin(candidate, &observation.candidate_sha256)?;
    Ok(VerifiedObservation {
        profile: PROFILE,
        observation,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::{
        ecdsa::{SigningKey, signature::Signer},
        elliptic_curve::rand_core::OsRng,
    };
    use std::{fs, io::Write, path::PathBuf};

    fn sign(key: &SigningKey, observation: &Observation) -> Result<Receipt> {
        let signature: Signature = key.try_sign(&message(observation)?)?;
        Ok(Receipt {
            observation: observation.clone(),
            signature: hex::encode(signature.to_bytes()),
            report_name: "First QA report".into(),
        })
    }

    // Unit vectors exercise the receipt contract using inert fixture bytes.
    // Only extracted_candidate_reopens_known_review executes an installed reader.
    fn vector() -> (PathBuf, Observation) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        (
            path,
            Observation {
                candidate: "C2".into(),
                candidate_sha256: digest(include_bytes!("../Cargo.toml")),
                installation: "local-installation-A".into(),
                recipient: "synthetic-QA-operator-A".into(),
                recipient_version: 1,
                recipient_at: 100,
                handover_receipt: digest(b"first unit issuance"),
                recipient_result_sha256: digest(b"unit operator projection"),
                case_root: digest(b"unit case"),
                result_sha256: digest(b"unit result"),
            },
        )
    }

    fn check_candidate_reference(
        path: &Path,
        key: &SigningKey,
        correct: &Observation,
    ) -> Result<()> {
        let expected = Expected {
            witness: key.verifying_key(),
            observation: correct,
        };
        let signed = serde_json::to_vec(&sign(key, correct)?)?;
        assert_eq!(verify(path, &signed, &expected)?.observation(), correct);
        let mut earlier = correct.clone();
        earlier.candidate = "C1".into();
        let signed_earlier = serde_json::to_vec(&sign(key, &earlier)?)?;
        // The same trusted witness and file bytes really verify for C1.
        let prior = Expected {
            witness: expected.witness,
            observation: &earlier,
        };
        assert_eq!(
            verify(path, &signed_earlier, &prior)?.observation(),
            &earlier
        );
        assert!(verify(path, &signed_earlier, &expected).is_err());
        #[cfg(feature = "installed-reader-smoke")]
        {
            // Retain only the synthetic signed statements and the public test
            // key. A separate verifier can check both without this process.
            let proof = serde_json::json!({
                "profile":PROFILE,
                "public_key":hex::encode(expected.witness.to_encoded_point(false).as_bytes()),
                "c2_message":hex::encode(message(correct)?),
                "c1_message":hex::encode(message(&earlier)?),
                "c2_receipt":hex::encode(&signed),
                "c1_receipt":hex::encode(&signed_earlier)
            });
            println!("Synthetic witness {proof}");
        }
        Ok(())
    }

    #[test]
    fn valid_c1_signature_does_not_cover_c2() -> Result<()> {
        let (path, observation) = vector();
        check_candidate_reference(&path, &SigningKey::random(&mut OsRng), &observation)
    }

    #[test]
    fn altered_claim_unrelated_signer_or_different_scope_fails() -> Result<()> {
        let (path, observation) = vector();
        let key = SigningKey::random(&mut OsRng);
        let expected = Expected {
            witness: key.verifying_key(),
            observation: &observation,
        };
        let check = |receipt: &Receipt| verify(&path, &serde_json::to_vec(receipt)?, &expected);
        let original = sign(&key, &observation)?;
        check(&original)?;
        assert!(check(&sign(&SigningKey::random(&mut OsRng), &observation)?).is_err());
        for changed in [
            Observation {
                installation: "local-installation-B".into(),
                ..observation.clone()
            },
            Observation {
                recipient: "synthetic-QA-operator-B".into(),
                ..observation.clone()
            },
            Observation {
                recipient_version: 2,
                ..observation.clone()
            },
            Observation {
                recipient_at: 101,
                ..observation.clone()
            },
            Observation {
                handover_receipt: digest(b"second unit issuance"),
                ..observation.clone()
            },
            Observation {
                recipient_result_sha256: digest(b"changed operator projection"),
                ..observation.clone()
            },
            Observation {
                case_root: digest(b"another case"),
                ..observation.clone()
            },
            Observation {
                result_sha256: digest(b"different replay"),
                ..observation.clone()
            },
            Observation {
                candidate_sha256: digest(b"other bytes"),
                ..observation.clone()
            },
        ] {
            // A valid signature cannot overrule an independent expectation.
            let mut changed_receipt = sign(&key, &changed)?;
            assert!(check(&changed_receipt).is_err());
            // Restoring the expected claim without its signature also fails.
            changed_receipt.observation = observation.clone();
            assert!(check(&changed_receipt).is_err());
        }
        let mut unknown = serde_json::to_value(&original)?;
        unknown["approval_to_execute"] = true.into();
        assert!(verify(&path, &serde_json::to_vec(&unknown)?, &expected).is_err());
        assert!(verify(&path, &[], &expected).is_err());
        assert!(verify(&path, &[b' '; MAX_RECEIPT + 1], &expected).is_err());
        Ok(())
    }

    #[test]
    fn presentation_and_filename_can_change_but_file_bytes_cannot() -> Result<()> {
        let (path, observation) = vector();
        let key = SigningKey::random(&mut OsRng);
        let expected = Expected {
            witness: key.verifying_key(),
            observation: &observation,
        };
        let mut receipt = sign(&key, &observation)?;
        let original = verify(&path, &serde_json::to_vec(&receipt)?, &expected)?;
        receipt.report_name = "Report for the afternoon".into();
        let renamed = serde_json::to_vec(&receipt)?;
        assert_eq!(verify(&path, &renamed, &expected)?, original);

        let temp = Dir::open(&std::env::temp_dir())?;
        let copy = temp.path.join(format!(
            "w63-{}-{}.fixture",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&copy)?;
        file.write_all(include_bytes!("../Cargo.toml"))?;
        drop(file);
        assert_eq!(verify(&copy, &renamed, &expected)?, original);
        fs::remove_file(&copy)?;
        assert!(verify(&copy, &renamed, &expected).is_err());
        let different = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("lib.rs");
        assert!(verify(&different, &renamed, &expected).is_err());
        Ok(())
    }

    #[cfg(feature = "installed-reader-smoke")]
    mod handover {
        use super::*;
        use std::process::Command;
        use twin_compare::handoff::{Delivery, Permit};

        #[derive(Deserialize)]
        struct Issued {
            receipt: String,
            audience: String,
            version: u64,
            limited: bool,
            verified: bool,
            can_execute: bool,
        }
        pub(super) struct Readback {
            pub(super) retained: String,
            pub(super) received_sha256: String,
        }

        fn cli(exe: &Path, operation: &str) -> Command {
            let mut cmd = Command::new(exe);
            cmd.current_dir(exe.parent().expect("pinned executable directory"))
                .args(["review", operation, "--at", "100", "--json"]);
            cmd
        }

        fn success(cmd: &mut Command) -> Result<Vec<u8>> {
            let out = cmd.output()?;
            ensure!(
                out.status.success() && out.stderr.is_empty(),
                "installed reader failed or emitted diagnostics"
            );
            Ok(out
                .stdout
                .strip_suffix(b"\r\n")
                .or_else(|| out.stdout.strip_suffix(b"\n"))
                .unwrap_or(&out.stdout)
                .to_vec())
        }

        fn refused(cmd: &mut Command) -> Result<()> {
            let out = cmd.output()?;
            ensure!(
                out.status.code() == Some(1)
                    && out.stdout.is_empty()
                    && String::from_utf8_lossy(&out.stderr)
                        .contains("recipient operation unavailable"),
                "expected a scoped refusal without recipient output"
            );
            Ok(())
        }

        pub(super) fn reopen(exe: &Path, review: &Path) -> Result<Vec<u8>> {
            success(cli(exe, "reopen").arg("--review").arg(review))
        }

        fn receive(exe: &Path, folder: &Path, receipt: &str, permit: &Permit) -> Command {
            let mut cmd = cli(exe, "receive");
            cmd.arg("--handover")
                .arg(folder)
                .args([
                    "--receipt",
                    receipt,
                    "--audience",
                    &permit.audience,
                    "--version",
                ])
                .arg(permit.version.to_string());
            cmd
        }

        fn issue(
            exe: &Path,
            review: &Path,
            folder: &Path,
            expected: &Delivery,
        ) -> Result<Readback> {
            let permit = &expected.report.permit;
            let issued: Issued = serde_json::from_slice(&success(
                cli(exe, "handover")
                    .arg("--review")
                    .arg(review)
                    .arg("--save")
                    .arg(folder),
            )?)?;
            ensure!(
                issued.verified
                    && !issued.can_execute
                    && !issued.limited
                    && issued.audience == permit.audience
                    && issued.version == permit.version
                    && is_digest(&issued.receipt),
                "unexpected handover scope or receipt"
            );
            // Retain the sender's reference before examining the delivered folder.
            let delivered = Dir::open(folder)?;
            let manifest = delivered.open_file("receipt.json")?;
            let _report = delivered.open_file("report.json")?;
            ensure!(
                digest(&input::read_pinned(&manifest, 4096)?) == issued.receipt,
                "handed-over receipt differs from the retained reference"
            );
            let received = success(&mut receive(exe, folder, &issued.receipt, permit))?;
            ensure!(
                received == serde_json::to_vec(expected)?,
                "received result differs from the independently constructed operator projection"
            );
            let associated: Issued = serde_json::from_slice(&success(
                cli(exe, "verify")
                    .arg("--review")
                    .arg(review)
                    .arg("--handover")
                    .arg(folder),
            )?)?;
            ensure!(
                associated.verified && associated.receipt == issued.receipt,
                "wrong source association"
            );
            Ok(Readback {
                retained: issued.receipt,
                received_sha256: digest(&received),
            })
        }

        fn remove_fixture(path: &Path, names: &[&str]) -> Result<()> {
            let dir = Dir::open(path)?;
            ensure!(
                dir.names(names.len())? == names,
                "unexpected fixture inventory"
            );
            for name in names {
                drop(dir.open_file(name)?);
                fs::remove_file(dir.path.join(name))?;
            }
            drop(dir);
            fs::remove_dir(path)?;
            Ok(())
        }

        pub(super) fn exercise(
            exe: &Path,
            review: &Path,
            known: &[u8],
            projection: &Delivery,
        ) -> Result<[Readback; 2]> {
            let temp = Dir::open(&std::env::temp_dir())?;
            let path = temp.path.join(format!(
                "w63-operator-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)?
                    .as_nanos()
            ));
            fs::create_dir(&path)?;
            let work = Dir::open(&path)?;
            let second_review = work.path.join("second-review");
            let first = work.path.join("first-report");
            let second = work.path.join("second-report");
            let another = success(
                cli(exe, "change")
                    .args(["--case", "full-plan", "--save"])
                    .arg(&second_review),
            )?;
            ensure!(
                another == known,
                "second review differs from the known result"
            );
            let a = issue(exe, review, &first, projection)?;
            let b = issue(exe, &second_review, &second, projection)?;
            ensure!(
                a.retained != b.retained && a.received_sha256 == b.received_sha256,
                "expected distinct issuances of the same operator projection"
            );
            let permit = &projection.report.permit;
            refused(&mut receive(exe, &first, &b.retained, permit))?;
            refused(&mut receive(exe, &second, &a.retained, permit))?;
            let mut altered = a.retained.clone();
            altered.replace_range(
                ..1,
                if a.retained.starts_with('0') {
                    "1"
                } else {
                    "0"
                },
            );
            refused(&mut receive(exe, &first, &altered, permit))?;
            refused(
                cli(exe, "verify")
                    .arg("--review")
                    .arg(review)
                    .arg("--handover")
                    .arg(&second),
            )?;
            // Confirm the original transfer still works after the negative controls.
            let repeated = success(&mut receive(exe, &first, &a.retained, permit))?;
            ensure!(
                digest(&repeated) == a.received_sha256,
                "original recipient readback changed after the refusal checks"
            );
            for report in [&first, &second] {
                remove_fixture(report, &["receipt.json", "report.json"])?;
            }
            remove_fixture(
                &second_review,
                &[
                    "investigation.json",
                    "question.json",
                    "result.json",
                    "review.json",
                ],
            )?;
            drop(work);
            fs::remove_dir(path)?;
            Ok([a, b])
        }
    }

    /// Explicitly selected only after extraction. Missing inputs are errors.
    #[cfg(feature = "installed-reader-smoke")]
    #[test]
    fn extracted_candidate_reopens_known_review() -> Result<()> {
        use std::{env, sync::atomic::AtomicBool};
        use twin_compare::{
            case::{self, Direction, Document, Focus, Output, Study},
            guide,
            handoff::{Audience, Delivery},
        };

        #[derive(Serialize)]
        struct Replay<'a> {
            #[serde(flatten)]
            output: &'a Output,
            focus: &'a Focus,
            investigation: &'a guide::Report,
        }
        let exe = PathBuf::from(env::var("TWIN_W63_EXE")?);
        let review = PathBuf::from(env::var("TWIN_W63_REVIEW")?);
        let sha256 = env::var("TWIN_W63_SHA256")?;
        ensure!(
            exe.is_absolute() && review.is_absolute() && is_digest(&sha256),
            "supply absolute paths and a lowercase SHA-256 pin"
        );
        let _installed = pin(&exe, &sha256)?;
        let saved = Dir::open(&review)?;
        let question = saved.open_file("question.json")?;
        let _manifest = saved.open_file("review.json")?;
        let _answer = saved.open_file("result.json")?;
        let _investigation = saved.open_file("investigation.json")?;
        let doc = Document::example(Study::Change, "full-plan")?;
        ensure!(
            input::read_pinned(&question, case::INPUT_LIMIT)? == serde_json::to_vec(&doc)?,
            "saved question differs from the synthetic full-plan fixture"
        );
        doc.access.authorize(100, false)?;
        let output = Output::evaluate(&doc, &AtomicBool::new(false))?;
        assert!(output.synthetic_only && !output.external_actions && !output.approval_to_execute);
        let focus = output.focus(&doc, None, Direction::Forward)?;
        let known = serde_json::to_vec(&Replay {
            output: &output,
            focus: &focus,
            investigation: &output.guide()?,
        })?;
        let projection = Delivery::construct(&doc, &output, &focus, Audience::Operator, 100)?;
        projection.check()?;
        let permit = &projection.report.permit;
        permit.check("local-operator", doc.access.access_version, 100)?;
        ensure!(
            permit.scope == Audience::Operator && permit.at == 100,
            "unexpected operator scope"
        );
        let key = SigningKey::random(&mut OsRng);
        let observed = handover::reopen(&exe, &review)?;
        ensure!(
            observed == known,
            "replay differs from the independently evaluated full-plan review"
        );
        let [primary, second] = handover::exercise(&exe, &review, &known, &projection)?;
        let plan = Observation {
            candidate: "C2".into(),
            candidate_sha256: sha256,
            installation: "local-installation-A".into(),
            recipient: permit.audience.clone(),
            recipient_version: permit.version,
            recipient_at: permit.at,
            handover_receipt: primary.retained,
            recipient_result_sha256: digest(&serde_json::to_vec(&projection)?),
            case_root: output.revision.clone(),
            result_sha256: digest(&known),
        };
        let expected = Expected {
            witness: key.verifying_key(),
            observation: &plan,
        };
        let observation = Observation {
            result_sha256: digest(&observed),
            recipient_result_sha256: primary.received_sha256,
            ..plan.clone()
        };
        let mut receipt = sign(&key, &observation)?;
        let verified = verify(&exe, &serde_json::to_vec(&receipt)?, &expected)?;
        assert_eq!(verified.observation(), &plan);
        receipt.report_name = "Renamed local QA report".into();
        assert_eq!(
            verify(&exe, &serde_json::to_vec(&receipt)?, &expected)?,
            verified
        );
        check_candidate_reference(&exe, &key, &observation)?;
        let second_observation = Observation {
            handover_receipt: second.retained,
            recipient_result_sha256: second.received_sha256,
            ..observation.clone()
        };
        let second_expected = Expected {
            witness: expected.witness,
            observation: &second_observation,
        };
        let second_signed = serde_json::to_vec(&sign(&key, &second_observation)?)?;
        verify(&exe, &second_signed, &second_expected)?;
        assert!(verify(&exe, &second_signed, &expected).is_err());
        assert!(verify(&exe, &serde_json::to_vec(&receipt)?, &second_expected).is_err());
        println!(
            "Local synthetic replay verified {}",
            serde_json::to_string(&verified)?
        );
        println!("Valid C1 receipt rejected for C2. No code signing, grants or release authority.");
        println!(
            "Second issuance {} gave the same operator result. Swapped and altered receipts were refused. No other host or recipient is covered.",
            second_observation.handover_receipt
        );
        Ok(())
    }
}
