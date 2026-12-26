//! Three isolated, launcher-owned synthetic roles. Only the controller is a trusted channel.
//! The hash chain detects modified bytes. It is not a signature or proof of independent custody.
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};

mod disk;
mod domain;
mod handoff;
mod observer;
mod primary;
mod reader_test;
mod repair;
mod retention;
mod sink;
#[cfg(test)]
mod transfer_tests;

use disk::Log;
use domain::{Auth, State};

const FRAME: usize = 65_536;
const BASE: u64 = 1000;
const MAX_RECORD: usize = 12_288;
const EMPTY: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const W: &str = "observer";
const P: &str = "primary";
const S: &str = "sink";

// Admission is part of the ticket and of the durable decision. A reader
// may encounter an unversioned prefix written before queued IDs owned rows.
const QUEUE_POLICY: &str = "reserved-fifo";

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueueRules {
    Historic,
    Current,
}

fn queue_rules(scope: &Scope, record: &V) -> Result<QueueRules> {
    match (scope.profile.as_str(), record.get("queue_policy")) {
        ("transfer", None) => Ok(QueueRules::Historic),
        ("transfer", Some(v)) if v == QUEUE_POLICY => Ok(QueueRules::Current),
        (_, None) => Ok(QueueRules::Current),
        _ => bail!("QUEUE_POLICY"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    world: String,
    profile: String,
    cluster: String,
    history: String,
    branch: String,
    tenant: String,
    network: String,
    run: String,
}
impl Scope {
    fn new(world: &str, profile: &str) -> Result<Self> {
        ensure!(valid_id(world), "WORLD");
        ensure!(
            matches!(
                profile,
                "team" | "transfer" | "retention" | "local" | "file"
            ),
            "PROFILE"
        );
        Ok(Self {
            world: world.into(),
            profile: profile.into(),
            cluster: "K1".into(),
            history: "L1".into(),
            branch: "north".into(),
            tenant: "T1".into(),
            network: "N1".into(),
            run: "J1".into(),
        })
    }
    fn from_init(q: &V) -> Result<Self> {
        Self::new(s(q, "world")?, s(q, "profile")?)
    }
    fn parse(v: &V) -> Result<Self> {
        let scope: Scope = serde_json::from_value(v.clone()).context("SCOPE")?;
        ensure!(scope == Self::new(&scope.world, &scope.profile)?, "SCOPE");
        Ok(scope)
    }
    fn genesis(&self) -> Result<String> {
        digest(&json!({"version":1,"scope":self,"base":BASE,"head":"H0","effect":"E0","epoch":7}))
    }
}

fn valid_id(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.@".contains(&c))
}
fn s<'a>(q: &'a V, key: &str) -> Result<&'a str> {
    q.get(key).and_then(V::as_str).context("STRING_REQUIRED")
}
fn id<'a>(q: &'a V, key: &str) -> Result<&'a str> {
    let value = s(q, key)?;
    ensure!(valid_id(value), "IDENTITY");
    Ok(value)
}
fn n(q: &V, key: &str) -> Result<u64> {
    q.get(key).and_then(V::as_u64).context("INTEGER_REQUIRED")
}
fn opt<'a>(q: &'a V, key: &str, default: &'a str) -> Result<&'a str> {
    if q.get(key).is_some() {
        s(q, key)
    } else {
        Ok(default)
    }
}
fn num(q: &V, key: &str, default: u64) -> Result<u64> {
    if q.get(key).is_some() {
        n(q, key)
    } else {
        Ok(default)
    }
}
fn flag(q: &V, key: &str, default: bool) -> Result<bool> {
    match q.get(key) {
        Some(v) => v.as_bool().context("BOOLEAN_REQUIRED"),
        None => Ok(default),
    }
}
fn fields(v: &V, allowed: &[&str]) -> Result<()> {
    ensure!(
        v.as_object()
            .context("OBJECT_REQUIRED")?
            .keys()
            .all(|key| allowed.contains(&key.as_str())),
        "UNKNOWN_FIELD"
    );
    Ok(())
}
fn canonical(v: &V) -> V {
    match v {
        V::Object(obj) => {
            let mut keys: Vec<_> = obj.keys().collect();
            keys.sort_unstable();
            V::Object(
                keys.into_iter()
                    .map(|k| (k.clone(), canonical(&obj[k])))
                    .collect(),
            )
        }
        V::Array(a) => V::Array(a.iter().map(canonical).collect()),
        other => other.clone(),
    }
}
fn bytes(v: &V) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&canonical(v))?)
}
fn sha(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}
fn digest(v: &V) -> Result<String> {
    Ok(sha(&bytes(v)?))
}
fn seal(mut value: V, key: &str) -> Result<V> {
    ensure!(value.get(key).is_none() && value.is_object(), "BAD_SEAL");
    let hash = digest(&value)?;
    value[key] = json!(hash);
    Ok(value)
}
fn check(value: &V, key: &str) -> Result<()> {
    let mut base = value.clone();
    let stored = base
        .as_object_mut()
        .context("NO_SEAL")?
        .remove(key)
        .context("NO_SEAL")?;
    ensure!(stored == digest(&base)?, "SEAL_MISMATCH");
    Ok(())
}
fn reply(code: &str, mut body: V) -> V {
    body["ok"] = json!(true);
    body["code"] = json!(code);
    body
}
fn error_reply(err: &anyhow::Error) -> V {
    let msg = err.to_string();
    let code = if !msg.is_empty()
        && msg.len() <= 64
        && msg
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b == b'_' || b.is_ascii_digit())
    {
        &msg
    } else {
        "INTEGRITY_OR_IO"
    };
    json!({"ok":false,"code":code})
}

fn check_proof(scope: &Scope, proof: &V, open: bool) -> Result<()> {
    ensure!(proof.is_object(), "AUTHORITY_UNAVAILABLE");
    check(proof, "stamp")?;
    ensure!(
        Scope::parse(&proof["scope"])? == *scope && proof["type"] == "checkpoint",
        "AUTHORITY_SCOPE"
    );
    ensure!(proof["open"] == open, "EPOCH_CLOSED_OR_UNFROZEN");
    ensure!(
        n(proof, "epoch")? >= 7 && n(proof, "max_epoch")? >= n(proof, "epoch")?,
        "STALE_EPOCH"
    );
    ensure!(
        n(proof, "covered")? >= BASE && n(proof, "tip")? >= n(proof, "covered")?,
        "COVERAGE_GAP"
    );
    ensure!(proof["missing"].is_array(), "MISSING_INVENTORY");
    Ok(())
}
fn ensure_time(q: &V) -> Result<()> {
    ensure!(flag(q, "clock_ok", true)?, "UNTRUSTED_TIME");
    Ok(())
}
fn check_epoch(q: &V, proof: &V) -> Result<()> {
    ensure_time(q)?;
    ensure!(n(q, "epoch")? == n(proof, "epoch")?, "STALE_EPOCH");
    Ok(())
}
fn checked_record(record: &V, scope: &Scope) -> Result<()> {
    check(record, "marker")?;
    ensure!(
        record["type"] == "transaction" && Scope::parse(&record["scope"])? == *scope,
        "COMMIT_SCOPE"
    );
    let len = bytes(record)?.len() + 1;
    ensure!(
        len <= MAX_RECORD && n(record, "begin")?.checked_add(len as u64) == Some(n(record, "end")?),
        "END_MISMATCH"
    );
    ensure!(
        n(record, "covered_before")? <= n(record, "begin")? && n(record, "epoch")? >= 7,
        "BAD_BOUNDARY"
    );
    Ok(())
}
fn prefix_hash(scope: &Scope, records: &[V], end: u64) -> Result<String> {
    if end == BASE {
        return scope.genesis();
    }
    let record = records
        .iter()
        .rev()
        .find(|record| record["end"] == end)
        .context("MISSING_PREDECESSOR")?;
    Ok(s(record, "marker")?.into())
}
fn record_at(records: &[V], begin: u64) -> Result<&V> {
    records
        .iter()
        .find(|record| record["begin"] == begin)
        .context("NO_RECORD_AT_POSITION")
}

enum Role {
    Reader(Box<reader_test::Reader>),
    Primary(Box<primary::Primary>),
    Observer(Box<observer::Observer>),
    Sink(Box<sink::Sink>),
}
impl Role {
    fn start(role: &str, request: &V) -> Result<Self> {
        let op = s(request, "op")?;
        if role == P && op == "reader_open" {
            return Ok(Self::Reader(Box::new(reader_test::Reader::new())));
        }
        let create = if op == "init" {
            let scope = Scope::from_init(request)?;
            if role != W {
                let proof = &request["proof"];
                check_proof(&scope, proof, true)?;
                ensure!(
                    proof["tip"] == BASE
                        && proof["covered"] == BASE
                        && proof["epoch"] == 7
                        && proof["pending"].is_null()
                        && proof["tip_hash"] == scope.genesis()?,
                    "GENESIS_ONLY"
                );
            }
            Some(scope)
        } else if role == P && op == "restore" {
            let proof = &request["proof"];
            let scope = Scope::parse(&proof["scope"])?;
            check_proof(&scope, proof, false)?;
            ensure!(scope.profile != "local", "LOCAL_BACKUP_QUARANTINE");
            // A closed, verified prefix permits metadata-only reconstruction.
            // Missing objects still block readiness and every protected operation.
            if let Some(replica) = request.get("replica") {
                repair::validate_replica(&scope, proof, replica)?;
            }
            Some(scope)
        } else {
            None
        };
        let (log, entries, fresh) = Log::open(role, create, op == "restore")?;
        if op == "init" {
            ensure!(fresh, "ALREADY_INITIALIZED");
        }
        match role {
            P => Ok(Self::Primary(Box::new(primary::Primary::load(
                log, entries,
            )?))),
            W => Ok(Self::Observer(Box::new(observer::Observer::load(
                log, entries,
            )?))),
            S => Ok(Self::Sink(Box::new(sink::Sink::load(log, entries)?))),
            _ => bail!("ROLE"),
        }
    }
    fn step(&mut self, q: &V) -> Result<V> {
        ensure_time(q)?;
        match self {
            Self::Primary(p) => p.step(q),
            Self::Observer(w) => w.step(q),
            Self::Sink(sink) => sink.step(q),
            Self::Reader(r) => r.step(q),
        }
    }
}

/// One launcher-authenticated role per process. All errors are bounded reason codes.
/// Never accept an unterminated command at EOF, including after a pipe interruption.
pub fn serve<R: BufRead, T: Write>(i: &mut R, o: &mut T) -> Result<()> {
    use std::io::Read;
    let launch = disk::role()?;
    let mut session = None;
    let mut frame = Vec::with_capacity(2048);
    loop {
        frame.clear();
        if (&mut *i)
            .take(FRAME as u64 + 1)
            .read_until(b'\n', &mut frame)?
            == 0
        {
            break;
        }
        let bad = frame.len() > FRAME || frame.last() != Some(&b'\n');
        let response = (|| -> Result<V> {
            ensure!(!bad, "INVALID_FRAME");
            let q: V = twin_scale::strict(&frame).context("INVALID_JSON")?;
            ensure!(q.is_object(), "REQUEST_OBJECT");
            ensure_time(&q)?;
            if session.is_none() {
                session = Some(Role::start(&launch, &q)?);
            } else {
                ensure!(q["op"] != "init", "ALREADY_INITIALIZED");
            }
            session.as_mut().context("SESSION")?.step(&q)
        })()
        .unwrap_or_else(|e| error_reply(&e));
        let mut output = serde_json::to_vec(&response)?;
        if output.len() >= FRAME {
            output = br#"{"ok":false,"code":"RESULT_LIMIT"}"#.to_vec();
        }
        output.push(b'\n');
        o.write_all(&output)?;
        o.flush()?;
        if bad {
            break;
        }
    }
    Ok(())
}
