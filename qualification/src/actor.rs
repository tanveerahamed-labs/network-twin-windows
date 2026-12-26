//! Test actors for the two fictional FILE-F8 assignments. No file, path,
//! credential, caller key, arbitrary command or general-purpose signing input.
#![forbid(unsafe_code)]

use anyhow::Result;
use p256::ecdsa::{Signature, SigningKey, signature::Signer};
use rand_core::OsRng;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::io::{BufRead, Read, Write};

const DOMAIN: &[u8] = b"ntwin-qualification-file-actor/1\n";
const LIMIT: u64 = 1024;
const ATTEMPTS: usize = 32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    op: String,
    world: String,
    generation: u8,
    epoch: u8,
    tick: u16,
    payload: String,
    tenant: String,
    challenge: String,
}

fn lowercase_hex(value: &str, digits: usize) -> bool {
    value.len() == digits
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
}

impl Frame {
    fn valid(&self) -> bool {
        self.world
            .strip_prefix('w')
            .is_some_and(|s| lowercase_hex(s, 20))
            && lowercase_hex(&self.challenge, 64)
            && self.payload == "FILE-F8"
            && self.tenant == "T1"
            && matches!(self.generation, 1 | 2)
            && match self.op.as_str() {
                "bind" => self.epoch == 7 && self.tick == 140,
                "consume" | "file" => {
                    (self.op == "consume" || self.generation == 2)
                        && matches!((self.epoch, self.tick), (7, 140) | (7, 152) | (8, 152))
                }
                "commit" => self.generation == 2 && self.epoch == 7 && self.tick == 140,
                _ => false,
            }
    }

    // The actor creates the only allowed application requests. The controller
    // holds witness material and must separately match a live reservation.
    fn application(&self) -> Value {
        let generation = self.generation;
        match self.op.as_str() {
            "consume" | "commit" => json!({
                "cmd": {"generation": generation, "kind": "consume"},
                "op": if self.op == "consume" { "stage" } else { "commit" },
            }),
            _ => json!({"generation": generation, "op": self.op}),
        }
    }
}

struct Session {
    world: String,
    generation: u8,
    key: SigningKey,
    used: BTreeSet<String>,
    pending: bool,
}

fn answer(session: &mut Option<Session>, line: &[u8]) -> Option<Value> {
    // A direct typed decode rejects duplicate and unknown members. Reject
    // serde's positional struct form as well.
    if !line.starts_with(b"{") || !line.is_ascii() {
        return None;
    }
    let q: Frame = serde_json::from_slice(line).ok()?;
    if !q.valid() {
        return None;
    }
    if q.op == "bind" {
        if session.is_some() {
            return None;
        }
        *session = Some(Session {
            world: q.world.clone(),
            generation: q.generation,
            key: SigningKey::random(&mut OsRng),
            used: BTreeSet::new(),
            pending: false,
        });
    }
    let s = session.as_mut()?;
    if q.world != s.world || q.generation != s.generation || !s.used.insert(q.challenge.clone()) {
        return None;
    }
    if q.op == "commit" && !s.pending {
        return None;
    }
    s.pending = q.op == "consume" && q.generation == 2 && q.epoch == 7 && q.tick == 140;
    let public_key = hex::encode(s.key.verifying_key().to_encoded_point(false).as_bytes());
    // Every map is written in sorted ASCII key order, including nested maps.
    // All values are fixed literals, bounded numbers or validated lowercase hex.
    let claim = json!({
        "application": q.application(),
        "auth": {
            "actor":"Reader8", "control":5, "epoch":q.epoch, "fence":11, "grant":3,
            "grant_until":220, "lease_until":220, "tick":q.tick,
        },
        "binding": {
            "actor":"Reader8", "argument":"a", "deadline":170, "environment":"local",
            "grant":"g3", "input":"F8", "lease_until_inclusive":150, "limit":3,
            "observer":"O8", "operation":"parse", "period":[10,20], "profile":"P8",
            "revision":5, "sha256":hex::encode(Sha256::digest(q.payload.as_bytes())),
            "target":"Fixture8", "tenant":"T1", "work":"W8",
        },
        "challenge":q.challenge,
        "generation":s.generation,
        "public_key":public_key,
        "scope": {
            "branch":"north", "cluster":"K1", "history":"L1", "network":"N1",
            "profile":"file", "run":"J1", "tenant":"T1", "world":s.world,
        },
    });
    let mut message = DOMAIN.to_vec();
    serde_json::to_writer(&mut message, &claim).ok()?;
    let signature: Signature = s.key.try_sign(&message).ok()?;
    Some(json!({
        "ok": true, "code": "SIGNED", "claim": claim,
        "signature": hex::encode(signature.to_bytes()),
    }))
}

/// Called only after the cell dispatcher consumes the literal actor line.
/// An EOF, truncated line, oversized frame or exhausted cap ends this actor.
pub fn serve(i: &mut impl BufRead, o: &mut impl Write) -> Result<()> {
    let mut session = None;
    for _ in 0..ATTEMPTS {
        let mut line = Vec::with_capacity(256);
        if (&mut *i).take(LIMIT + 1).read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if line.len() as u64 > LIMIT || !line.ends_with(b"\n") {
            break;
        }
        let reply = answer(&mut session, &line)
            .unwrap_or_else(|| json!({"ok":false, "code":"ACTOR_REFUSED"}));
        serde_json::to_writer(&mut *o, &reply)?;
        o.write_all(b"\n")?;
        o.flush()?;
    }
    Ok(())
}
