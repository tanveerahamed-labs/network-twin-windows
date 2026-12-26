//! One fictional, local Orders handover. Only the launcher provisions public
//! identities. A saved study or a prior dialogue cannot supply authority.
#![forbid(unsafe_code)]

mod policy;
#[cfg(test)]
mod tests;

use anyhow::Result;
use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
use policy::{Claim, Principal};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{BufRead, Read, Write};
use std::time::Instant;

const MAX_KEYS: usize = 4096;
const MAX_FRAME: u64 = 81_920;
const MAX_CLAIM: usize = 4096;
const MAX_PROCEDURE: usize = 32_768;
const MAX_OUTPUT: usize = 65_536;
const WITHHELD: &[u8] = b"{\"status\":\"withheld\"}\n";
const PHASES: [&str; 3] = ["open", "resume", "disclosure"];

// Decode directly into named structs first. Serde rejects duplicate fields
// there. The round trip also rules out positional substitutes at every depth.
fn object<T: DeserializeOwned + Serialize>(raw: &[u8]) -> Option<T> {
    let typed: T = serde_json::from_slice(raw).ok()?;
    let original: Value = serde_json::from_slice(raw).ok()?;
    (original.is_object() && serde_json::to_value(&typed).ok()? == original).then_some(typed)
}

fn unhex(text: &str, bytes: usize) -> Option<Vec<u8>> {
    if bytes == 0
        || text.len() != bytes.checked_mul(2)?
        || text.bytes().any(|b| b.is_ascii_uppercase())
    {
        return None;
    }
    hex::decode(text).ok()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Enrollment {
    #[serde(rename = "NTWIN_Q_AUTHORITY")]
    authority: String,
    #[serde(rename = "NTWIN_Q_READER")]
    reader: String,
    #[serde(rename = "NTWIN_Q_ENGINEER")]
    engineer: String,
    #[serde(rename = "NTWIN_Q_OWNER")]
    owner: String,
}

struct Keys {
    authority: VerifyingKey,
    reader: VerifyingKey,
    engineer: VerifyingKey,
    owner: VerifyingKey,
}

impl Keys {
    fn load() -> Option<Self> {
        // The trusted launcher makes this directory immutable to the cell.
        // Refuse redirected paths. A requester never supplies a filename.
        const PATH: &str = "inputs/grants.json";
        for (path, directory) in [("inputs", true), (PATH, false)] {
            let meta = fs::symlink_metadata(path).ok()?;
            if (directory && !meta.is_dir()) || (!directory && !meta.is_file()) {
                return None;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return None;
                }
            }
        }
        let mut raw = Vec::new();
        File::open(PATH)
            .ok()?
            .take(MAX_KEYS as u64 + 1)
            .read_to_end(&mut raw)
            .ok()?;
        Self::parse(&raw)
    }

    fn parse(raw: &[u8]) -> Option<Self> {
        if raw.len() > MAX_KEYS {
            return None;
        }
        let enrollment: Enrollment = object(raw)?;
        let names = [
            &enrollment.authority,
            &enrollment.reader,
            &enrollment.engineer,
            &enrollment.owner,
        ];
        if names
            .iter()
            .enumerate()
            .any(|(i, k)| names[..i].contains(k))
        {
            return None;
        }
        let key = |text: &str| {
            let bytes = unhex(text, 65)?;
            if bytes[0] != 4 {
                return None;
            }
            VerifyingKey::from_sec1_bytes(&bytes).ok()
        };
        Some(Self {
            authority: key(&enrollment.authority)?,
            reader: key(&enrollment.reader)?,
            engineer: key(&enrollment.engineer)?,
            owner: key(&enrollment.owner)?,
        })
    }

    fn recipient(&self, who: Principal) -> &VerifyingKey {
        match who {
            Principal::Reader => &self.reader,
            Principal::SecondEngineer => &self.engineer,
            Principal::ChangeOwner => &self.owner,
        }
    }
}

#[derive(Serialize)]
struct Challenge {
    phase: &'static str,
    authority_nonce: String,
    recipient_nonce: String,
}

impl Challenge {
    fn new(phase: &'static str, random: [u8; 64]) -> Self {
        Self {
            phase,
            authority_nonce: hex::encode(&random[..32]),
            recipient_nonce: hex::encode(&random[32..]),
        }
    }

    fn check(&self, key: &VerifyingKey, signer: &str, claim: &str, signature: &str) -> Option<()> {
        let message = format!(
            "ntwin-q-grant/1\n{signer}\n{}\n{}\n{}\n{claim}",
            self.phase, self.authority_nonce, self.recipient_nonce
        );
        let signature = Signature::from_slice(&unhex(signature, 64)?).ok()?;
        key.verify(message.as_bytes(), &signature).ok()
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    claim: String,
    authority: String,
    recipient: String,
    procedure: String,
}

impl Reply {
    fn authenticate(&self, keys: &Keys, challenge: &Challenge) -> Option<Claim> {
        if self.claim.len() > MAX_CLAIM {
            return None;
        }
        challenge.check(&keys.authority, "authority", &self.claim, &self.authority)?;
        let claim: Claim = object(self.claim.as_bytes())?;
        challenge.check(
            keys.recipient(claim.grant.principal),
            "recipient",
            &self.claim,
            &self.recipient,
        )?;
        Some(claim)
    }
}

// All study-derived bytes stay here until a fresh disclosure check passes.
// Dropping this state loses the entire attempt, including any staged result.
enum Attempt {
    Start,
    Opened(Claim, Vec<u8>),
    Staged(Claim, Vec<u8>),
    Released(Vec<u8>),
}

impl Attempt {
    fn advance(self, reply: Reply, current: Claim, began: Instant) -> Option<Self> {
        let elapsed = Instant::now().checked_duration_since(began)?;
        if !current.admits(elapsed) {
            return None;
        }
        match self {
            Self::Start => {
                if reply.procedure.len() > 2 * MAX_PROCEDURE {
                    return None;
                }
                let bytes = unhex(&reply.procedure, reply.procedure.len() / 2)?;
                if hex::encode(Sha256::digest(&bytes)) != current.grant.source {
                    return None;
                }
                Some(Self::Opened(current, bytes))
            }
            Self::Opened(prior, bytes) if reply.procedure.is_empty() && current.follows(&prior) => {
                let staged = current.evaluate(&bytes)?;
                Some(Self::Staged(current, staged))
            }
            Self::Staged(prior, staged)
                if reply.procedure.is_empty() && current.follows(&prior) =>
            {
                Some(Self::Released(staged))
            }
            _ => None,
        }
    }
}

fn frame(input: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut raw = Vec::new();
    input.take(MAX_FRAME).read_until(b'\n', &mut raw).ok()?;
    raw.ends_with(b"\n").then_some(raw)
}

fn exchange(
    input: &mut impl BufRead,
    output: &mut impl Write,
    keys: Option<&Keys>,
    mut random: impl FnMut() -> Option<[u8; 64]>,
) -> Result<()> {
    let mut state = Some(Attempt::Start);
    // Keep the transcript shape independent of grant or evidence validity.
    // Only an incomplete transport frame or failed entropy can end it early.
    for phase in PHASES {
        let Some(random) = random() else { break };
        let challenge = Challenge::new(phase, random);
        let began = Instant::now();
        serde_json::to_writer(&mut *output, &challenge)?;
        output.write_all(b"\n")?;
        output.flush()?;
        let Some(raw) = frame(input) else { break };
        state = state.and_then(|attempt| {
            let reply: Reply = object(&raw)?;
            let current = reply.authenticate(keys?, &challenge)?;
            attempt.advance(reply, current, began)
        });
    }
    if let Some(Attempt::Released(bytes)) = state {
        output.write_all(&bytes)?;
    } else {
        output.write_all(WITHHELD)?;
    }
    output.flush()?;
    Ok(())
}

/// The caller has already consumed the CLI's grant selector line.
/// Read exactly one attempt. No request can enroll a key or supply a path.
pub fn serve<R: BufRead, W: Write>(input: &mut R, output: &mut W) -> Result<()> {
    let keys = Keys::load();
    exchange(input, output, keys.as_ref(), || {
        let mut bytes = [0; 64];
        OsRng.try_fill_bytes(&mut bytes).ok()?;
        Some(bytes)
    })
}
