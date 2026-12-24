//! Verification of independently produced synthetic T1 packets.
//! An unsigned example is never treated as a signed packet or vice versa.
use crate::{
    decode,
    envelope::{self, Manifest},
    input::{self, Dir},
    journal::{Journal, Plan},
    ordered, role_decode, runs,
    training::Lease,
};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use twin_core::{
    reason::{self, Admitted, Inspection, Mode},
    wire::{self, Form},
    *,
};

#[derive(Clone, Copy)]
pub struct Request<'a> {
    pub bundle: &'a Path,
    pub authority: &'a Path,
    pub profile: &'a Path,
    pub scope: Audience,
    pub form: Form,
    pub workers: usize,
}
#[derive(Serialize)]
pub struct Checked<'a> {
    pub training_only: bool,
    pub audience: &'static str,
    pub purpose: &'static str,
    pub manifest_sha256: &'a str,
    pub source_sha256: &'a str,
    pub grant_end_unix_exclusive: u64,
    pub original_classification: &'static str,
    pub result_matched: Option<bool>,
    pub question_sha256: &'a str,
    pub computed_result_sha256: Option<&'a str>,
    pub work: &'a ordered::Progress,
    pub view: &'a Inspection,
}
pub struct Review {
    session: Lease,
    form: Form,
    source: String,
    question: String,
    computed: Option<String>,
    work: ordered::Progress,
    view: Inspection,
}
impl Review {
    pub(crate) fn checked_package(&self) -> Result<(Checked<'_>, &crate::training::PackageProof)> {
        Ok((self.disclose()?, &self.session.package))
    }

    pub fn disclose(&self) -> Result<Checked<'_>> {
        self.session
            .check()
            .map_err(|_| anyhow::anyhow!("training transfer unavailable"))?;
        let original = self.form == Form::Original;
        Ok(Checked {
            training_only: true,
            audience: if self.view.scope == Audience::Full {
                "Reader1"
            } else {
                "Reader2"
            },
            purpose: match self.form {
                Form::Derived => "derived",
                Form::Original => "original",
                Form::Intake => "intake",
            },
            manifest_sha256: &self.view.identity,
            source_sha256: &self.source,
            grant_end_unix_exclusive: self.session.end(),
            original_classification: if original {
                "reparsed_supplied_objects"
            } else {
                "original_classification_unverified"
            },
            result_matched: if self.form == Form::Intake {
                None
            } else {
                Some(true)
            },
            question_sha256: &self.question,
            computed_result_sha256: self.computed.as_deref(),
            work: &self.work,
            view: &self.view,
        })
    }
}
fn stage_payloads(
    dir: &Dir,
    m: &Manifest,
    overhead: usize,
    stop: &AtomicBool,
) -> Result<wire::Inventory> {
    let mut groups = BTreeMap::<&str, Vec<&str>>::new();
    let mut total = overhead;
    for (path, e) in &m.entries {
        let (sub, leaf) = path.split_once('/').context("payload path")?;
        groups.entry(sub).or_default().push(leaf);
        total = total.checked_add(e.len).context("transfer length")?;
    }
    ensure!(
        total <= REPLY_LIMIT && m.entries.len() <= 13,
        "transfer budget"
    );
    let mut roots: Vec<_> = groups.keys().copied().collect();
    roots.extend(["manifest.cbor", "manifest.sig"]);
    roots.sort_unstable();
    ensure!(dir.names(5)? == roots, "transfer inventory");
    let mut held = vec![];
    let mut dirs = vec![];
    let mut output = wire::Inventory::new();
    for (&sub, names) in &groups {
        let child = Dir::open(&dir.path.join(sub))?;
        ensure!(
            child
                .names(6)?
                .iter()
                .map(String::as_str)
                .eq(names.iter().copied()),
            "unexpected payload"
        );
        for name in names {
            ensure!(!stop.load(Ordering::Relaxed), "cancelled");
            let key = format!("{sub}/{name}");
            let entry = &m.entries[&key];
            let f = child.open_file(name)?;
            ensure!(f.metadata()?.len() == entry.len as u64, "payload length");
            let bytes = input::read_pinned(&f, entry.len)?;
            ensure!(digest(&bytes) == entry.digest, "payload checksum");
            output.insert(key, bytes);
            held.push(f);
        }
        dirs.push((child, names));
    }
    for (child, wanted) in &dirs {
        ensure!(
            child
                .names(6)?
                .iter()
                .map(String::as_str)
                .eq(wanted.iter().copied()),
            "payload set changed"
        );
    }
    ensure!(dir.names(5)? == roots, "transfer changed");
    Ok(output)
}

fn reconcile(original: &mut Inputs, derived: &Inputs) -> Result<()> {
    reason::reclassify_conflicts(original);
    ensure!(
        original.keys().eq(derived.keys()),
        "original role set differs"
    );
    for (r, raw) in original {
        let claim = &derived[r];
        ensure!(
            raw.unbound.is_none()
                && raw.rows == claim.rows
                && raw.counts == claim.counts
                && raw.diagnostics == claim.diagnostics,
            "original classifier differs from supplied role"
        );
    }
    Ok(())
}

pub fn verify(req: Request<'_>, stop: &AtomicBool) -> Result<Review> {
    verify_with(req, stop, Limits::default())
}
#[derive(Clone, Copy)]
pub struct Limits<'a> {
    pub budget: u64,
    pub journal: Option<&'a Path>,
    pub resume: Option<&'a Path>,
}
impl Default for Limits<'_> {
    fn default() -> Self {
        Self {
            budget: 100012,
            journal: None,
            resume: None,
        }
    }
}
pub fn verify_with(req: Request<'_>, stop: &AtomicBool, limits: Limits<'_>) -> Result<Review> {
    let outcome = open(req, stop, limits);
    if req.scope == Audience::Limited {
        return outcome.map_err(|_| anyhow::anyhow!("restricted operation unavailable"));
    }
    outcome
}
fn open(req: Request<'_>, stop: &AtomicBool, limits: Limits<'_>) -> Result<Review> {
    ensure!(!stop.load(Ordering::Relaxed), "cancelled");
    let folder = Dir::open(req.bundle)?;
    let state = Dir::open(req.profile)?;
    let clock = state.path.join("training-clock.sqlite3");
    input::disjoint(req.bundle, &clock)?;
    input::disjoint(req.authority, &clock)?;
    let manifest = folder.open_file("manifest.cbor")?;
    let signature = folder.open_file("manifest.sig")?;
    let bytes = input::read_pinned(&manifest, 16384)?;
    let sig = input::read_pinned(&signature, 256)?;
    let m = envelope::parse(&bytes)?;
    let session = Lease::establish(&bytes, &sig, &m, req.scope, req.form, req.authority, &clock)?;
    let mut content = stage_payloads(&folder, &m, bytes.len() + sig.len(), stop)?;
    let mut remaining = MAX_ROWS;
    let mut origin = BTreeMap::new();
    let mut sheets = Inputs::new();
    let mut raw = Sources::new();
    for &r in req.scope.roles() {
        if m.omissions.contains_key(&r) {
            continue;
        }
        let k = format!("roles/{r}.cbor");
        let payload = content.get(&k).context("missing role")?;
        let (sheet, mut src) = role_decode::parse(r, payload, &mut remaining)?;
        ensure!(
            m.entries[&k].revision == src.revision,
            "source revision differs"
        );
        src.matched = true;
        origin.insert(r, src);
        sheets.insert(r, sheet);
        if m.form == Form::Original {
            let (name, _) = m
                .entries
                .iter()
                .find(|(name, entry)| name.starts_with("objects/") && entry.role == Some(r))
                .context("missing object")?;
            raw.insert(r, content.remove(name).context("missing object")?);
        }
    }
    let original = m.form == Form::Original;
    if original {
        let mut parsed = decode(&raw, stop)?;
        reconcile(&mut parsed, &sheets)?;
        sheets = parsed;
    }
    drop(raw);
    let identity = digest(&bytes);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let default_journal = state
        .path
        .join(format!("review-{now}-{}.jsonl", std::process::id()));
    let destination = limits.journal.unwrap_or(&default_journal);
    input::disjoint(req.bundle, destination)?;
    input::disjoint(req.authority, destination)?;
    let mut journal = Journal::begin(
        destination,
        limits.resume,
        Plan {
            identity: &identity,
            case: m.case,
            scope: req.scope,
            derived: !original,
            workers: req.workers,
            budget: limits.budget,
            inputs: &sheets,
        },
    )?;
    let mut evaluation = runs::evaluate(
        sheets,
        req.scope,
        (!original, req.workers, limits.budget),
        stop,
        &mut journal,
        |sources, limit| {
            reason::recompute(
                Admitted {
                    scope: req.scope,
                    mode: Mode::Card(m.case),
                    cutoff: CUTOFF,
                    identity,
                    public_case: Some(m.case),
                    sources,
                    origin,
                    omissions: m.omissions,
                },
                limit,
                stop,
            )
        },
    )?;
    let view = evaluation
        .answer
        .take()
        .context("partial replay preserved without an answer")?;
    ensure!(view.title() == m.root, "wrong root");
    for &r in view.origin.keys() {
        let encoded = wire::role_bytes(r, &view);
        ensure!(
            content.get(&format!("roles/{r}.cbor")) == Some(&encoded),
            "role reconstruction differs"
        );
    }
    let question = digest(&wire::question(&view)?);
    let computed = if view.projection_issue.is_none() {
        Some(wire::result(&view)?)
    } else {
        None
    };
    if m.form != Form::Intake {
        ensure!(m.question.as_deref() == Some(&question), "question differs");
        let actual = computed.as_ref().context("ambiguous output")?;
        ensure!(
            content.get("projection/result.cbor") == Some(actual)
                && m.result.as_deref() == Some(digest(actual).as_str()),
            "computed result disagrees with signed projection"
        );
    }
    session.check()?;
    evaluation.commit(&mut journal, stop)?;
    let work = evaluation.step;
    ensure!(
        work.status == ordered::Status::Complete,
        "incomplete verification"
    );
    let source = session.source_digest().to_owned();
    Ok(Review {
        session,
        form: m.form,
        source,
        question,
        computed: computed.as_deref().map(digest),
        work,
        view,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn temp(tag: &str) -> std::path::PathBuf {
        let tmp = crate::input::private_temp().join(format!(
            "training-v-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        #[cfg(windows)]
        assert!(
            tmp.to_string_lossy()
                .to_ascii_lowercase()
                .starts_with(r"c:\")
        );
        fs::create_dir(&tmp).unwrap();
        tmp
    }
    fn documents(src: &Path, dest: &Path) {
        for name in ["source.json", "source.sig", "grant.json", "grant.sig"] {
            fs::copy(src.join("authority").join(name), dest.join(name)).unwrap();
        }
    }
    #[test]
    fn observed_withdrawal_and_conflicting_zero_are_sticky() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        for (normal, notice, scope) in [
            ("x10-limited", "x10-revoked", Audience::Limited),
            ("x10-limited", "x10-withdrawn", Audience::Limited),
            ("x05-closed", "x05-competing", Audience::Full),
        ] {
            let profile = temp(notice);
            let authority = profile.join("authority");
            fs::create_dir(&authority).unwrap();
            let approved = root.join("examples/t1").join(normal);
            let bundle = approved.join("bundle");
            let req = Request {
                profile: &profile,
                authority: &authority,
                bundle: &bundle,
                form: Form::Derived,
                scope,
                workers: 1,
            };
            documents(&approved, &authority);
            let cancel = AtomicBool::new(false);
            let session = verify(req, &cancel).unwrap();
            assert!(session.disclose().is_ok());
            documents(&root.join("qa/denials").join(notice), &authority);
            assert!(session.disclose().is_err());
            documents(&approved, &authority);
            assert!(session.disclose().is_err());
            assert!(verify(req, &cancel).is_err());
        }
    }
}
