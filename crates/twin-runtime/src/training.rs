//! T1 is a synthetic, local exercise. The pinned issuer keys are public.
//! Signing, key provisioning and protected-data access are outside this program.
use crate::{
    envelope::Manifest,
    input::{self, Dir},
};
use anyhow::{Context, Result, ensure};
use coset::{CborSerializable, CoseSign1, HeaderBuilder, TaggedCborSerializable, iana};
use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use twin_core::{Audience, Role, digest, wire::Form};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pins {
    package: String,
    grant: String,
    source: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    profile: String,
    issuer: String,
    tenant: String,
    network: String,
    root: String,
    recipient: String,
    scope: String,
    version: u32,
    not_before: u64,
    expires: u64,
    roles: Vec<Attestation>,
    omissions: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Attestation {
    role: String,
    revision: String,
    sha256: String,
    raw_sha256: Option<String>,
    whole: bool,
    current: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    profile: String,
    issuer: String,
    recipient: String,
    scope: String,
    version: u32,
    manifest: String,
    purpose: String,
    source: String,
    not_before: u64,
    expires: u64,
    synchronized_at: u64,
    offline_seconds: u64,
    revoked: bool,
    whole: bool,
    roles: Vec<String>,
}

const ENROLLED: u64 = 1796083200;
const UNTIL: u64 = 1827619200;

fn verify_signature(public: &str, kid: &str, message: &[u8], signature: &[u8]) -> Result<String> {
    ensure!(signature.len() <= 256, "signature limit");
    let sign1 = CoseSign1::from_tagged_slice(signature)
        .map_err(|_| anyhow::anyhow!("invalid detached signature"))?;
    let header = HeaderBuilder::new()
        .algorithm(iana::Algorithm::ESP256)
        .key_id(kid.as_bytes().to_vec())
        .build();
    let protected = header
        .clone()
        .to_vec()
        .map_err(|_| anyhow::anyhow!("header serialization"))?;
    ensure!(
        sign1.payload.is_none()
            && sign1.unprotected.is_empty()
            && sign1.protected.header == header
            && sign1.protected.original_data.as_deref() == Some(&protected)
            && sign1.signature.len() == 64,
        "wrong signing profile"
    );
    let canonical = sign1
        .clone()
        .to_tagged_vec()
        .map_err(|_| anyhow::anyhow!("invalid signature framing"))?;
    ensure!(canonical == signature, "noncanonical signature");
    let public = hex::decode(public)?;
    let pk = VerifyingKey::from_sec1_bytes(&public)
        .map_err(|_| anyhow::anyhow!("missing test issuer"))?;
    sign1
        .verify_detached_signature(message, b"", |sig, tbs| {
            let sig = Signature::from_slice(sig)?;
            pk.verify(tbs, &sig)
        })
        .map_err(|_| anyhow::anyhow!("signature check failed"))?;
    Ok(digest(&public))
}

struct Documents {
    record: Vec<u8>,
    grant: Vec<u8>,
    record_sig: Vec<u8>,
    grant_sig: Vec<u8>,
}
impl Documents {
    fn read(dir: &Dir) -> Result<Self> {
        const LIST: [&str; 4] = ["grant.json", "grant.sig", "source.json", "source.sig"];
        ensure!(dir.names(4)? == LIST, "authority inventory");
        let files = LIST
            .iter()
            .map(|f| dir.open_file(f))
            .collect::<Result<Vec<_>>>()?;
        let docs = Self {
            grant: input::read_pinned(&files[0], 8192)?,
            grant_sig: input::read_pinned(&files[1], 256)?,
            record: input::read_pinned(&files[2], 16384)?,
            record_sig: input::read_pinned(&files[3], 256)?,
        };
        ensure!(dir.names(4)? == LIST, "authority changed during staging");
        Ok(docs)
    }
    fn stamp(&self) -> [String; 4] {
        [
            digest(&self.record),
            digest(&self.grant),
            digest(&self.record_sig),
            digest(&self.grant_sig),
        ]
    }
}
#[derive(Clone, Copy)]
struct Window {
    start: u64,
    end: u64,
    sync: u64,
    age: u64,
}
impl Window {
    fn permits(self, lo: u64, hi: u64) -> bool {
        lo <= hi
            && lo >= self.start
            && hi < self.end
            && lo >= self.sync
            && hi - self.sync <= self.age
            && self.age > 0
    }
}
fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}
// Exact canonical role digests of the independently issued baseline.
// New content must carry a new revision and cut, even with a valid signature.
const BASELINE: [&str; 6] = [
    "1e4668abe55befdea7d5cd0d42323fd54a31f65423fa35286300c54113906a85",
    "948ac40c2a470817a8e74415f6b5aa565c3fb39765fb408193e07db89471d5a2",
    "8a6a3a1e3d5d1dd8e329a84c617accd496367f0179ccfa18ef36ff6e9e5287d8",
    "8c7ca3543ec864d5decdfb3a420c374ee321b405712a8c4d6a461e8a90a091e9",
    "d90027057014b5e3bba417aa46895236e17bbafd8ff3416ccb41c8ef1df68a26",
    "4923919d239594198cb3e822a68ff491588442edb4947633c60f1313c6703883",
];
fn pins(case: u16) -> Result<(Pins, &'static str)> {
    let (data, prefix) = if case == twin_core::exercise::F25 {
        (include_str!("f25-roots.json"), "f25-")
    } else {
        (include_str!("t1-roots.json"), "")
    };
    Ok((serde_json::from_str(data)?, prefix))
}
fn bindings(m: &Manifest, g: &Grant, s: &Record, manifest: &str, source: &str) -> Result<Window> {
    let scope = m.scope;
    let recipient = match scope {
        Audience::Full => "Reader1",
        Audience::Limited => "Reader2",
    };
    let purpose = match m.form {
        Form::Original => "original",
        Form::Derived => "derived",
        Form::Intake => "intake",
    };
    ensure!(
        g.manifest == manifest && g.purpose == purpose && g.source == source,
        "grant does not bind this transfer"
    );
    for (profile, issuer, reader, aud, version) in [
        (&g.profile, &g.issuer, &g.recipient, &g.scope, g.version),
        (&s.profile, &s.issuer, &s.recipient, &s.scope, s.version),
    ] {
        ensure!(
            profile == "orders1/T1"
                && issuer == "Training"
                && reader == recipient
                && aud == scope.name()
                && version == 1,
            "wrong authority or audience"
        );
    }
    ensure!(
        s.tenant == "Example" && s.network == "N" && s.root == m.root,
        "source context mismatch"
    );
    ensure!(
        g.synchronized_at >= ENROLLED && g.offline_seconds <= UNTIL - ENROLLED,
        "unbounded grant"
    );
    Ok(Window {
        start: g.not_before.max(s.not_before).max(ENROLLED),
        end: g.expires.min(s.expires).min(UNTIL),
        sync: g.synchronized_at,
        age: g.offline_seconds,
    })
}
fn verify_roles(m: &Manifest, g: &Grant, s: &Record) -> Result<()> {
    let roles = m
        .scope
        .roles()
        .iter()
        .copied()
        .filter(|r| !m.omissions.contains_key(r))
        .collect::<Vec<Role>>();
    ensure!(
        g.whole
            && !roles.is_empty()
            && g.roles
                .iter()
                .map(String::as_str)
                .eq(roles.iter().map(|r| r.id())),
        "role rights differ"
    );
    ensure!(
        s.omissions.len() == m.omissions.len()
            && m.omissions
                .iter()
                .all(|(role, why)| s.omissions.get(role.id()) == Some(why)),
        "uncovered omission"
    );
    ensure!(s.roles.len() == roles.len(), "ambiguous role authority");
    for (&r, a) in roles.iter().zip(&s.roles) {
        let expected = m
            .entries
            .get(&format!("roles/{r}.cbor"))
            .context("absent declared role")?;
        ensure!(
            a.current
                && a.whole
                && a.role == r.id()
                && a.revision == expected.revision
                && a.sha256 == expected.digest
                && expected.role == Some(r),
            "unmatched role receipt"
        );
        if a.revision == "r1" {
            ensure!(
                a.sha256 == BASELINE[r as usize],
                "baseline identity reused with different content"
            );
        }
        if m.scope == Audience::Limited {
            ensure!(a.raw_sha256.is_none(), "unexpected raw pointer");
        } else {
            // One external source record covers the two representations. It
            // travels outside the transfer. Only Original can inspect raw data.
            let hash = a
                .raw_sha256
                .as_ref()
                .context("incomplete full-source record")?;
            ensure!(
                hash.len() == 64
                    && hash
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
                "invalid original identity"
            );
            if a.revision == "r1" {
                ensure!(
                    hash == twin_core::exercise::CARD[r as usize].0,
                    "baseline source changed"
                );
            }
            if m.form == Form::Original {
                let raw = m
                    .entries
                    .get(&format!("objects/{hash}"))
                    .context("uncovered raw input")?;
                ensure!(
                    raw.role == Some(r) && raw.revision == a.revision && raw.digest == *hash,
                    "wrong raw evidence"
                );
            }
        }
    }
    Ok(())
}
fn inspect_authority(
    m: &Manifest,
    docs: &Documents,
    state: &Path,
    manifest: &str,
    wall: u64,
) -> Result<Window> {
    let (pins, prefix) = pins(m.case)?;
    verify_signature(
        &pins.source,
        &format!("{prefix}source"),
        &docs.record,
        &docs.record_sig,
    )?;
    verify_signature(
        &pins.grant,
        &format!("{prefix}grant"),
        &docs.grant,
        &docs.grant_sig,
    )?;
    let record: Record = serde_json::from_slice(&docs.record)?;
    let grant: Grant = serde_json::from_slice(&docs.grant)?;
    let window = bindings(m, &grant, &record, manifest, &digest(&docs.record))?;
    let applicable = window.permits(wall.saturating_sub(1), wall.saturating_add(1));
    let mut disputes = Vec::new();
    let mut slots = Vec::new();
    for r in m.scope.roles() {
        if let Some(e) = m.entries.get(&format!("roles/{r}.cbor")) {
            let key = source_key(m.scope, *r, &e.revision);
            let matches = record
                .roles
                .iter()
                .filter(|a| a.role == r.id() && a.revision == e.revision);
            let mut seen = 0;
            let mut current = true;
            let mut relevant = false;
            for matched in matches {
                seen += 1;
                current &= matched.current;
                relevant |= matched.sha256 == e.digest;
            }
            if applicable && relevant && (!current || seen > 1) {
                disputes.push(key.clone());
            }
            slots.push(key);
        }
    }
    // Package revocations bind a single manifest. A disputed logical
    // source stays held across intake, Original and Derived representations.
    let rights = verify_roles(m, &grant, &record);
    let mut commitments = Vec::new();
    if applicable && !grant.revoked && rights.is_ok() {
        for (slot, claim) in slots.iter().zip(&record.roles) {
            commitments.push((
                slot.clone(),
                digest(
                    format!(
                        "{}:{}",
                        claim.sha256,
                        claim.raw_sha256.as_deref().unwrap_or("")
                    )
                    .as_bytes(),
                ),
            ));
        }
    }
    remember(
        state,
        manifest,
        applicable && grant.revoked,
        wall,
        &slots,
        &disputes,
        &commitments,
    )?;
    ensure!(
        applicable && !grant.revoked,
        "authority window or supersession"
    );
    rights?;
    Ok(window)
}

/// A high-water mark in the private local training profile. Loss, copying
/// or rollback of the entire host is beyond the assurance of this profile.
fn source_key(scope: Audience, role: Role, revision: &str) -> String {
    digest(format!("T1/source/Example/N/{}/{role}/{revision}", scope.name()).as_bytes())
}
fn source_slots(m: &Manifest) -> Vec<String> {
    m.scope
        .roles()
        .iter()
        .filter_map(|r| {
            m.entries
                .get(&format!("roles/{r}.cbor"))
                .map(|e| source_key(m.scope, *r, &e.revision))
        })
        .collect()
}
#[cfg(test)]
fn fence(path: &Path, manifest: &str, withdrawn: bool, wall: u64) -> Result<()> {
    fence_sources(path, manifest, withdrawn, wall, &[], &[])
}
fn fence_sources(
    path: &Path,
    manifest: &str,
    withdrawn: bool,
    wall: u64,
    slots: &[String],
    disputes: &[String],
) -> Result<()> {
    remember(path, manifest, withdrawn, wall, slots, disputes, &[])
}
fn remember(
    path: &Path,
    manifest: &str,
    withdrawn: bool,
    wall: u64,
    slots: &[String],
    disputes: &[String],
    commitments: &[(String, String)],
) -> Result<()> {
    use rusqlite::{Connection, OpenFlags, TransactionBehavior, params};
    const APP: i64 = 0x54433154;
    let (dir, leaf) = input::output_location(path)?;
    ensure!(leaf == "training-clock.sqlite3", "reserved clock path");
    let location = dir.path.join(&leaf);
    let exists = location.try_exists()?;
    for suffix in ["", "-journal", "-shm", "-wal"] {
        let p = dir.path.join(format!("{leaf}{suffix}"));
        if !exists {
            ensure!(!p.try_exists()?, "unexpected clock state");
        }
        input::check_sidecar(&p)?;
    }
    if exists {
        use std::io::Read;
        let mut header = [0u8; 72];
        dir.open_file(&leaf)?.read_exact(&mut header)?;
        ensure!(
            &header[..16] == b"SQLite format 3\0" && header[68..72] == (APP as u32).to_be_bytes(),
            "unrecognized clock state"
        );
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | if exists {
            OpenFlags::empty()
        } else {
            OpenFlags::SQLITE_OPEN_CREATE
        };
    let mut db = Connection::open_with_flags(&location, flags)?;
    db.busy_timeout(std::time::Duration::from_millis(600))?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF;PRAGMA synchronous=FULL;PRAGMA temp_store=MEMORY;",
    )?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if !exists {
        ensure!(
            tx.pragma_query_value(None, "application_id", |r| r.get::<_, i64>(0))? == 0,
            "clock collision"
        );
        tx.execute_batch("CREATE TABLE observed(id INTEGER PRIMARY KEY CHECK(id=1),utc INTEGER NOT NULL); INSERT INTO observed VALUES(1,0);CREATE TABLE withdrawn(manifest TEXT PRIMARY KEY) WITHOUT ROWID;")?;
        tx.pragma_update(None, "application_id", APP)?;
        tx.pragma_update(None, "user_version", 1)?;
    }
    ensure!(
        tx.pragma_query_value(None, "application_id", |r| r.get::<_, i64>(0))? == APP
            && tx.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))? == 1,
        "untrusted state"
    );
    let last: u64 = tx.query_row("SELECT utc FROM observed WHERE id=1", [], |r| r.get(0))?;
    if wall >= last && !commitments.is_empty() {
        tx.execute_batch("CREATE TABLE IF NOT EXISTS source_observation(slot TEXT PRIMARY KEY,content TEXT NOT NULL) WITHOUT ROWID")?;
        for (slot, content) in commitments {
            tx.execute(
                "INSERT OR IGNORE INTO source_observation VALUES(?1,?2)",
                params![slot, content],
            )?;
            tx.execute("INSERT OR IGNORE INTO withdrawn SELECT slot FROM source_observation WHERE slot=?1 AND content<>?2",params![slot,content])?;
        }
    }
    if withdrawn {
        tx.execute(
            "INSERT OR IGNORE INTO withdrawn VALUES(?1)",
            params![manifest],
        )?;
    }
    for source in disputes {
        tx.execute("INSERT OR IGNORE INTO withdrawn VALUES(?1)", [source])?;
    }
    let mut denied: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM withdrawn WHERE manifest=?1)",
        [manifest],
        |r| r.get(0),
    )?;
    for source in slots {
        denied |= tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM withdrawn WHERE manifest=?1)",
            [source],
            |r| r.get::<_, bool>(0),
        )?;
    }
    if wall > last {
        tx.execute("UPDATE observed SET utc=?1 WHERE id=1", [wall])?;
    }
    tx.commit()?;
    ensure!(!denied && wall >= last, "clock continuity or withdrawal");
    Ok(())
}

/// Fingerprints of the pinned public key and the exact detached signature
/// that passed package verification. No key material leaves the verifier.
pub(crate) struct PackageProof {
    pub signer_sha256: String,
    pub signature_sha256: String,
}

pub(crate) struct Lease {
    pub(crate) package: PackageProof,
    window: Window,
    paths: (PathBuf, PathBuf),
    manifest: String,
    documents: [String; 4],
    started: Instant,
    initial: u64,
    metadata: Manifest,
}
impl Lease {
    pub(crate) fn establish(
        manifest: &[u8],
        signature: &[u8],
        m: &Manifest,
        scope: Audience,
        form: Form,
        authority: &Path,
        state: &Path,
    ) -> Result<Self> {
        ensure!(
            m.scope == scope && m.form == form,
            "wrong audience or purpose"
        );
        let (pins, prefix) = pins(m.case)?;
        let signer_sha256 = verify_signature(
            &pins.package,
            &format!("{prefix}package"),
            manifest,
            signature,
        )?;
        let dir = Dir::open(authority)?;
        let docs = Documents::read(&dir)?;
        let manifest = digest(manifest);
        let initial = now()?;
        let started = Instant::now();
        let window = inspect_authority(m, &docs, state, &manifest, initial)?;
        let session = Self {
            package: PackageProof {
                signer_sha256,
                signature_sha256: digest(signature),
            },
            window,
            paths: (dir.path.clone(), state.into()),
            manifest,
            documents: docs.stamp(),
            started,
            initial,
            metadata: m.clone(),
        };
        session.check()?;
        Ok(session)
    }
    pub(crate) fn check(&self) -> Result<()> {
        ensure!(self.paths.1.try_exists()?, "missing continuity record");
        let docs = Documents::read(&Dir::open(&self.paths.0)?)?;
        let before = now()?;
        if docs.stamp() != self.documents {
            inspect_authority(&self.metadata, &docs, &self.paths.1, &self.manifest, before)?;
            anyhow::bail!("authority changed. Reopen with the new record")
        }
        self.check_at(before, now)
    }
    fn check_at(&self, before: u64, resample: impl FnOnce() -> Result<u64>) -> Result<()> {
        // Remember the observation even if its time is beyond a validity end.
        let slots = source_slots(&self.metadata);
        fence_sources(&self.paths.1, &self.manifest, false, before, &slots, &[])?;
        let mut wall = resample()?;
        if wall != before {
            fence_sources(&self.paths.1, &self.manifest, false, wall, &slots, &[])?;
            let checked = now()?;
            ensure!(
                checked == wall,
                "observation clock changed during admission"
            );
            wall = checked;
        }
        let predicted = self
            .initial
            .saturating_add(self.started.elapsed().as_secs());
        ensure!(
            wall.abs_diff(predicted) <= 1
                && self
                    .window
                    .permits(wall.saturating_sub(1), wall.saturating_add(1)),
            "clock uncertainty or expiry"
        );
        Ok(())
    }
    pub(crate) fn source_digest(&self) -> &str {
        &self.documents[0]
    }
    pub(crate) fn end(&self) -> u64 {
        self.window.end.min(
            self.window
                .sync
                .saturating_add(self.window.age)
                .saturating_add(1),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interval_and_offline_age_require_the_entire_uncertainty_window() {
        let w = Window {
            start: 100,
            end: 200,
            sync: 95,
            age: 300,
        };
        assert!(w.permits(100, 100));
        assert!(w.permits(150, 199));
        for (a, b) in [(99, 100), (199, 200), (200, 200), (151, 150), (0, 1)] {
            assert!(!w.permits(a, b))
        }
        let short = Window { age: 20, ..w };
        assert!(short.permits(110, 115));
        assert!(!short.permits(110, 116));
    }
    #[test]
    fn saved_scale_refuses_training_clock_before_sqlite_open() -> Result<()> {
        crate::scale_io::tests::refuses_saved_scale(|dir| {
            fence(&dir.join("training-clock.sqlite3"), "fixture", false, 100)
        })
    }

    #[test]
    fn observing_expiry_also_advances_the_clock() {
        let dir = crate::input::private_temp().join(format!(
            "t1-clock-expiry-{}-{}",
            std::process::id(),
            now().unwrap()
        ));
        #[cfg(windows)]
        assert!(
            dir.to_string_lossy()
                .to_ascii_lowercase()
                .starts_with(r"c:\")
        );
        std::fs::create_dir(&dir).unwrap();
        let state = dir.join("training-clock.sqlite3");
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap()
            .join("examples/t1/x10-limited");
        let bytes = std::fs::read(base.join("bundle/manifest.cbor")).unwrap();
        let sig = std::fs::read(base.join("bundle/manifest.sig")).unwrap();
        let m = crate::envelope::parse(&bytes).unwrap();
        let session = Lease::establish(
            &bytes,
            &sig,
            &m,
            Audience::Limited,
            Form::Derived,
            &base.join("authority"),
            &state,
        )
        .unwrap();
        let too_late = session.end() + 1;
        assert!(session.check_at(too_late, || Ok(too_late)).is_err());
        assert!(session.check().is_err());
        assert!(
            Lease::establish(
                &bytes,
                &sig,
                &m,
                Audience::Limited,
                Form::Derived,
                &base.join("authority"),
                &state
            )
            .is_err()
        );
    }
    #[test]
    fn rollback_and_notice_survive_reopening_the_profile() {
        let p = crate::input::private_temp().join(format!(
            "t1-clock-{}-{}",
            std::process::id(),
            now().unwrap()
        ));
        #[cfg(windows)]
        assert!(p.to_string_lossy().to_ascii_lowercase().starts_with(r"c:\"));
        std::fs::create_dir(&p).unwrap();
        let file = p.join("training-clock.sqlite3");
        fence(&file, "a", false, 100).unwrap();
        assert!(fence(&file, "a", false, 99).is_err());
        assert!(fence(&file, "a", true, 101).is_err());
        assert!(fence(&file, "a", false, 102).is_err());
        fence(&file, "b", false, 102).unwrap();
    }

    #[test]
    fn r4_offline_end() {
        let window = Window {
            start: 100,
            end: 200,
            sync: 95,
            age: 20,
        };
        assert!(window.permits(110, 114));
        assert!(!window.permits(110, 116));
        assert!(!window.permits(110, 115), "R4_R75_END");
        assert!(!window.permits(115, 115));
        assert!(!window.permits(113, 115));
    }

    #[test]
    fn r4_offline_control() {
        let window = Window {
            start: 100,
            end: 200,
            sync: 95,
            age: 300,
        };
        assert!(window.permits(100, 199));
        assert!(!window.permits(199, 200));
        assert!(!window.permits(99, 101));
        assert!(!window.permits(110, 109));
        let short = Window { age: 20, ..window };
        assert!(short.permits(112, 114));
        assert!(!short.permits(114, 116));
        let unsynced = Window { sync: 111, ..short };
        assert!(!unsynced.permits(110, 112));
        let disabled = Window { age: 0, ..short };
        assert!(!disabled.permits(100, 100));
    }
}

#[cfg(test)]
mod source_holds {
    use super::*;
    #[test]
    fn competing_single_records_hold_in_both_arrival_orders() {
        for (i, (first, next)) in [("closed", "subset"), ("subset", "closed")]
            .into_iter()
            .enumerate()
        {
            let path = crate::input::private_temp().join(format!(
                "compare-{i}-{}-{}",
                std::process::id(),
                now().unwrap()
            ));
            #[cfg(windows)]
            assert!(path.to_string_lossy().to_lowercase().starts_with(r"c:\"));
            std::fs::create_dir(&path).unwrap();
            let db = path.join("training-clock.sqlite3");
            let slot = source_key(Audience::Full, Role::L1, "rx991");
            let check = |id: &str, d: &str| {
                remember(
                    &db,
                    id,
                    false,
                    100,
                    std::slice::from_ref(&slot),
                    &[],
                    &[(slot.clone(), digest(d.as_bytes()))],
                )
            };
            check("p1", first).unwrap();
            check("p1-original", first).unwrap();
            assert!(check("p2", next).is_err());
            assert!(check("p1", first).is_err());
        }
    }
    #[test]
    fn dispute_survives_a_change_in_representation_but_grants_are_scoped() {
        let dir = crate::input::private_temp().join(format!(
            "t1-holds-{}-{}",
            std::process::id(),
            now().unwrap()
        ));
        #[cfg(windows)]
        assert!(
            dir.to_string_lossy()
                .to_ascii_lowercase()
                .starts_with(r"c:\")
        );
        std::fs::create_dir(&dir).unwrap();
        let f = dir.join("training-clock.sqlite3");
        let keys = [source_key(Audience::Full, Role::L1, "rx5")];
        assert!(fence_sources(&f, "derived", true, 100, &keys, &[]).is_err());
        fence_sources(&f, "original", false, 101, &keys, &[]).unwrap();
        assert!(fence_sources(&f, "original", false, 102, &keys, &keys).is_err());
        assert!(fence_sources(&f, "intake", false, 103, &keys, &[]).is_err());
        fence_sources(
            &f,
            "new",
            false,
            104,
            &[source_key(Audience::Full, Role::L1, "rx6")],
            &[],
        )
        .unwrap();
    }
}
