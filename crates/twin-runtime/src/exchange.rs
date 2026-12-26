//! Public vectors and independently approved synthetic packets. No ability to enroll a recipient,
//! consume production credentials or turn arbitrary files into trusted evidence.
use super::{
    Draft,
    input::{self, Dir},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};
use twin_core::{
    wire::{self, Form, Inventory},
    *,
};
static NUMBER: AtomicU64 = AtomicU64::new(0);

// Clean up only the individual files created during a failed export.
// Never recursively remove a directory or an existing destination.
struct Staging {
    root: std::path::PathBuf,
    files: Vec<std::path::PathBuf>,
    dirs: Vec<std::path::PathBuf>,
    published: bool,
}
impl Drop for Staging {
    fn drop(&mut self) {
        if self.published {
            return;
        }
        for path in self.files.iter().rev() {
            if path.starts_with(&self.root)
                && let Ok((parent, name)) = input::safe_file_location(path)
                && parent.open_file(&name).is_ok()
            {
                let _ = fs::remove_file(path);
            }
        }
        for path in self.dirs.iter().rev() {
            if path.starts_with(&self.root) && Dir::open(path).is_ok() {
                let _ = fs::remove_dir(path);
            }
        }
        if Dir::open(&self.root).is_ok() {
            let _ = fs::remove_dir(&self.root);
        }
    }
}

fn plan(d: &Draft, form: Form) -> Result<Inventory> {
    let content = wire::package(&d.view, &d.files, form)?;
    ensure!(
        content.len() < 15 && content.values().map(|v| v.len()).sum::<usize>() <= 128 * 1024 * 1024,
        "output exceeds bounds"
    );
    Ok(content)
}
/// Publish a completely new folder. No editing of input, existing output or grants.
pub fn export(draft: &Draft, form: Form, to: &Path) -> Result<String> {
    let entries = plan(draft, form)?;
    publish(entries, to, |_| Ok(()))
}

/// Export only a synthetic exercise whose freshly built manifest matches
/// an independently signed authorization. Neither keys nor a signing
/// capability are bundled with this application.
pub fn handoff(
    draft: &Draft,
    request: crate::replay::Request<'_>,
    to: &Path,
    cancel: &AtomicBool,
) -> Result<String> {
    let result = (|| {
        ensure!(request.scope == draft.view.scope, "recipient mismatch");
        let clock = request.profile.join("training-clock.sqlite3");
        for source in [request.bundle, request.authority] {
            input::disjoint(source, to)?;
            input::disjoint(source, &clock)?;
        }
        let approved = Dir::open(request.bundle)?;
        let pinned = approved.open_file("manifest.cbor")?;
        let signed = approved.open_file("manifest.sig")?;
        let bytes = input::read_pinned(&pinned, 16_384)?;
        let signature = input::read_pinned(&signed, 256)?;
        let m = crate::envelope::parse(&bytes)?;
        let session = crate::training::Lease::establish(
            &bytes,
            &signature,
            &m,
            request.scope,
            request.form,
            request.authority,
            &clock,
        )?;
        ensure!(!cancel.load(Ordering::Acquire), "cancelled before encoding");
        let mut entries = plan(draft, request.form)?;
        ensure!(
            entries.get("manifest.cbor") == Some(&bytes),
            "output does not match the signed reference"
        );
        entries.insert("manifest.sig".into(), signature);
        ensure!(
            entries.len() <= 15 && entries.values().map(Vec::len).sum::<usize>() <= REPLY_LIMIT,
            "output exceeds transfer budget"
        );
        session.check()?;
        publish(entries, to, |staged| {
            let result = crate::replay::verify(
                crate::replay::Request {
                    bundle: staged,
                    ..request
                },
                cancel,
            )?;
            let receipt = result.disclose()?;
            ensure!(
                receipt.view.answers == draft.view.answers
                    && receipt.view.units == draft.view.units
                    && receipt.view.omissions == draft.view.omissions,
                "receiver differs from sender"
            );
            ensure!(
                !cancel.load(Ordering::Acquire),
                "cancelled before publication"
            );
            session.check()
        })
    })();
    if request.scope == Audience::Limited {
        return result.map_err(|_| anyhow::anyhow!("restricted operation unavailable"));
    }
    result
}

fn publish(
    entries: Inventory,
    to: &Path,
    validate: impl FnOnce(&Path) -> Result<()>,
) -> Result<String> {
    let hash = digest(&entries["manifest.cbor"]);
    let (parent, name) = input::output_location(to)?;
    let target = parent.path.join(name);
    ensure!(!target.try_exists()?, "choose a new output folder");
    let tmp = parent.path.join(format!(
        ".orders-{}-{}.partial",
        std::process::id(),
        NUMBER.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&tmp)?;
    let mut guard = Staging {
        root: tmp.clone(),
        files: vec![],
        dirs: vec![],
        published: false,
    };
    let stage = Dir::open(&tmp)?;
    for (path, data) in &entries {
        let file = stage.path.join(path);
        let container = file.parent().context("missing staging parent")?;
        if container != stage.path && !guard.dirs.iter().any(|p| p == container) {
            fs::create_dir(container)?;
            guard.dirs.push(container.to_path_buf());
        }
        let _guard = Dir::open(container)?;
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file)?;
        guard.files.push(file);
        f.write_all(data)?;
        f.sync_all()?;
    }
    compare(&stage, &entries)?;
    drop(entries);
    validate(&stage.path)?;
    drop(stage);
    ensure!(!target.try_exists()?, "output appeared during staging");
    fs::rename(tmp, &target)?;
    guard.published = true;
    Ok(hash)
}

fn compare(dir: &Dir, expected: &Inventory) -> Result<()> {
    let allowed = expected
        .keys()
        .map(|p| p.split('/').next().unwrap_or(""))
        .collect::<BTreeSet<_>>();
    let got = dir.names(5)?;
    ensure!(
        got.iter().map(String::as_str).eq(allowed.iter().copied()),
        "exercise inventory differs"
    );
    let mut held = vec![];
    for p in allowed {
        if matches!(p, "manifest.cbor" | "manifest.sig") {
            let f = dir.open_file(p)?;
            let b = input::read_pinned(&f, 65536)?;
            ensure!(expected[p] == b, "manifest mismatch");
            held.push(f);
            continue;
        }
        let sub = Dir::open(&dir.path.join(p))?;
        let names = sub.names(6)?;
        let prefix = format!("{p}/");
        let wanted = expected.keys().filter_map(|k| k.strip_prefix(&prefix));
        ensure!(
            names.iter().map(String::as_str).eq(wanted),
            "exercise payload set differs"
        );
        for name in names {
            let file = sub.open_file(&name)?;
            let gold = &expected[&format!("{prefix}{name}")];
            ensure!(
                input::read_pinned(&file, gold.len())? == *gold,
                "payload differs from independent computation"
            );
            held.push(file);
        }
    }
    Ok(())
}

/// The reference ID is selected externally. Never derive authority or a result
/// from bytes in a bundle. We accept only byte-identical public exercise vectors.
pub fn compare_example(dir: &Path, n: u16, form: Form, cancel: &AtomicBool) -> Result<Draft> {
    let outcome = (|| -> Result<Draft> {
        let d = Draft::example(n, cancel)?;
        let verified = plan(&d, form)?;
        let folder = Dir::open(dir)?;
        compare(&folder, &verified)?;
        if form == Form::Original {
            let objects = Dir::open(&folder.path.join("objects"))?;
            let mut raw = Sources::new();
            for (&role, original) in d.files.iter() {
                let f = objects.open_file(&digest(original))?;
                let data = input::read_pinned(&f, original.len())?;
                ensure!(data == *original, "original bytes changed");
                raw.insert(role, data);
            }
            let replay = Draft::read(
                raw,
                reason::Mode::Card(n),
                Audience::Full,
                CUTOFF,
                u64::MAX,
                cancel,
            )?;
            ensure!(replay.view == d.view, "original classifications disagree");
            return Ok(replay);
        }
        Ok(d)
    })();
    if n == 10 && outcome.is_err() {
        anyhow::bail!("restricted operation unavailable")
    }
    outcome
}

/// A negative guard for future protected operations. No enrollment exists in
/// this edition, so a successful exercise can never authorize such a transfer.
pub fn protected_exchange() -> Result<()> {
    anyhow::bail!("protected exchange unavailable: no independent recipient authority installed")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_scale_refuses_transfer_before_staging() -> Result<()> {
        crate::scale_io::tests::refuses_saved_scale(|dir| {
            let entries = Inventory::from([("manifest.cbor".to_owned(), vec![1])]);
            publish(entries, &dir.join("transfer"), |_| {
                panic!("staged transfer")
            })
        })
    }

    #[test]
    fn partial_staging_removes_only_the_new_files() {
        let folder = crate::input::private_temp().join(format!(
            "staging-check-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        #[cfg(windows)]
        assert!(
            folder
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with(r"c:\")
        );
        fs::create_dir(&folder).unwrap();
        let created = folder.join("objects");
        fs::create_dir(&created).unwrap();
        let payload = created.join("payload");
        let unrelated = folder.join("untouched");
        fs::write(&payload, b"partial").unwrap();
        fs::write(&unrelated, b"existing").unwrap();
        drop(Staging {
            root: folder,
            files: vec![payload.clone()],
            dirs: vec![created.clone()],
            published: false,
        });
        assert!(!payload.exists());
        assert!(!created.exists());
        assert_eq!(fs::read(unrelated).unwrap(), b"existing");
    }
}
