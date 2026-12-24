//! Local developer pairing, never a signer, installer or network client.
#![forbid(unsafe_code)]
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};

fn sum(p: &Path) -> Result<String> {
    Ok(hex::encode(Sha256::digest(fs::read(p)?)))
}
#[cfg(unix)]
fn pair_mode(name: &str) -> u32 {
    match name {
        "twin" | "twin-worker" | "NetworkTwin" => 0o700,
        _ => 0o600,
    }
}

#[cfg(unix)]
fn verify_tree(root: &Path, contents: &[(String, PathBuf)]) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let mut allowed = std::collections::BTreeSet::new();
    for (name, _) in contents {
        let path = root.join(name);
        for parent in path.ancestors().take_while(|p| *p != root) {
            allowed.insert(parent.to_owned());
        }
    }
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in dir.read_dir()? {
            let path = entry?.path();
            ensure!(allowed.remove(&path), "unexpected staged entry");
            let stat = path.symlink_metadata()?;
            if stat.is_dir() {
                pending.push(path);
            } else {
                ensure!(stat.is_file() && stat.nlink() == 1, "invalid staged file");
            }
        }
    }
    ensure!(allowed.is_empty(), "incomplete staged pair");
    Ok(())
}

fn stage(dir: &Path, engine: &Path, wasm: &Path, extension: &Path) -> Result<PathBuf> {
    let ext = env::consts::EXE_SUFFIX;
    let bin = dir.join("debug");
    let mut contents = vec![
        (format!("twin{ext}"), bin.join(format!("twin{ext}"))),
        (
            format!("NetworkTwin{ext}"),
            bin.join(format!("NetworkTwin{ext}")),
        ),
        (format!("twin-worker{ext}"), engine.to_owned()),
        ("orders-reader.wasm".to_owned(), wasm.to_owned()),
        ("extend-reader.wasm".to_owned(), extension.to_owned()),
    ];
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("no workspace")?;
    let mut previous = "";
    for line in include_str!("../../examples/INDEX.sha256").lines() {
        let (digest, relative) = line.split_once("  ").context("invalid example index")?;
        ensure!(
            relative.starts_with("examples/")
                && relative > previous
                && relative.split('/').all(|part| !part.is_empty()
                    && part != "."
                    && part != ".."
                    && part
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))),
            "invalid example location"
        );
        previous = relative;
        let path = root.join(relative);
        ensure!(
            path.is_file()
                && !path.is_symlink()
                && path.canonicalize()?.starts_with(root.canonicalize()?)
                && sum(&path)? == digest,
            "unrecognized sample file"
        );
        contents.push((relative.to_owned(), path));
    }
    let mut hash = Sha256::new();
    for (name, f) in &contents {
        hash.update(name);
        hash.update(sum(f)?);
    }
    let parent = dir.join("pairs");
    if !parent.try_exists()? {
        fs::create_dir(&parent)?
    }
    ensure!(!parent.is_symlink(), "unexpected link");
    let final_dir = parent.join(hex::encode(hash.finalize()));
    let fresh = !final_dir.try_exists()?;
    let pair = if fresh {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let folder = parent.join(format!(".pair-{}-{stamp}.part", std::process::id()));
        fs::create_dir(&folder)?;
        folder
    } else {
        final_dir.clone()
    };
    ensure!(
        !pair.is_symlink() && pair.is_dir(),
        "unexpected pair destination"
    );
    for (name, f) in &contents {
        let mut to = pair.clone();
        let mut parts = name.split('/').peekable();
        while let Some(part) = parts.next() {
            to.push(part);
            if parts.peek().is_some() {
                if fresh && !to.try_exists()? {
                    fs::create_dir(&to)?;
                }
                ensure!(
                    to.is_dir()
                        && !to.is_symlink()
                        && to.canonicalize()?.starts_with(pair.canonicalize()?),
                    "staging directory changed"
                );
            }
        }
        ensure!(!to.is_symlink(), "unexpected staged link");
        if fresh {
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&to)?;
            out.write_all(&fs::read(f)?)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                out.set_permissions(fs::Permissions::from_mode(pair_mode(name)))?;
            }
            out.sync_all()?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let stat = to.symlink_metadata()?;
            ensure!(
                stat.is_file() && stat.mode() & 0o7777 == pair_mode(name),
                "invalid staged permissions"
            );
        }
        ensure!(sum(&to)? == sum(f)?, "existing local pair differs");
    }
    #[cfg(unix)]
    verify_tree(&pair, &contents)?;
    if fresh {
        ensure!(
            !final_dir.try_exists()?,
            "another complete pair appeared, recheck it"
        );
        fs::rename(&pair, &final_dir)?;
    }
    Ok(final_dir)
}
fn cargo(args: &[&str], pins: Option<(&str, &str, &str)>) -> Result<()> {
    let mut c = Command::new(env::var_os("CARGO").context("launch through cargo")?);
    if cfg!(all(windows, target_env = "gnu")) {
        c.env("LIBRARY_PATH", r"C:\Windows\System32");
    }
    c.args(args)
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_BUILD_JOBS", "1")
        .env("RUST_TEST_THREADS", "1");
    if let Some((worker, module, extension)) = pins {
        c.env("TWIN_WORKER_PIN", worker)
            .env("TWIN_MODULE_PIN", module)
            .env("TWIN_EXTEND_PIN", extension);
    }
    ensure!(c.status()?.success(), "failed {args:?}");
    Ok(())
}
fn main() -> Result<()> {
    let intent = env::args().nth(1).unwrap_or_else(|| "build".into());
    ensure!(
        matches!(
            intent.as_str(),
            "build" | "test" | "lint" | "capture" | "fault-db" | "fault-reply"
        ),
        "choose build, test or lint"
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("no root")?;
    // A shared target may retain an xtask compiled under a different
    // checkout. Never redirect nested Cargo to that other checkout.
    let requested = env::current_dir()?.canonicalize()?;
    ensure!(
        requested == root.canonicalize()?,
        "start xtask at this checkout's root using its own CARGO_TARGET_DIR"
    );
    let dir = env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("target"));
    let out = dir.join("debug");
    #[cfg(windows)]
    ensure!(
        dir.canonicalize()?.starts_with(r"\\?\C:\"),
        "build assets must stay on the system volume"
    );
    cargo(
        &[
            "build",
            "--locked",
            "--offline",
            "--profile",
            "reader",
            "--target",
            "wasm32-unknown-unknown",
            "-p",
            "twin-reader",
            "-p",
            "twin-extend",
        ],
        None,
    )?;
    let mut worker_args = vec!["build", "--locked", "--offline", "-p", "twin-worker"];
    if intent == "fault-reply" {
        worker_args.extend(["--features", "fault-reply"])
    }
    cargo(&worker_args, None)?;
    let wasm = dir.join("wasm32-unknown-unknown/reader/twin_reader.wasm");
    let engine = out.join(format!("twin-worker{}", env::consts::EXE_SUFFIX));
    let a = sum(&engine)?;
    let b = sum(&wasm)?;
    let module = dir.join("wasm32-unknown-unknown/reader/twin_extend.wasm");
    ensure!(
        wasm.metadata()?.len() <= 8 * 1024 * 1024 && module.metadata()?.len() <= 8 * 1024 * 1024,
        "module size limit"
    );
    let e = sum(&module)?;
    let pinned = Some((a.as_str(), b.as_str(), e.as_str()));

    if intent == "lint" {
        cargo(
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--all-features",
                "--offline",
                "--locked",
                "--",
                "-D",
                "warnings",
            ],
            pinned,
        )?;
        cargo(
            &[
                "clippy",
                "-p",
                "twin-reader",
                "-p",
                "twin-extend",
                "--target",
                "wasm32-unknown-unknown",
                "--offline",
                "--locked",
                "--",
                "-D",
                "warnings",
            ],
            pinned,
        )?;
    } else {
        // Keep GUI-only feature unification out of the staged Linux CLI.
        #[cfg(target_os = "linux")]
        {
            let mut desktop = vec!["build", "--offline", "--locked", "-p", "twin-desktop"];
            if intent == "capture" {
                desktop.extend(["--features", "twin-desktop/capture"]);
            }
            cargo(&desktop, pinned)?;
            let mut cli = vec!["build", "--offline", "--locked", "-p", "twin-cli"];
            if intent == "fault-db" {
                cli.extend(["--features", "twin-cli/fault-db"]);
            }
            cargo(&cli, pinned)?;
        }
        #[cfg(not(target_os = "linux"))]
        {
            let mut args = vec![
                "build",
                "--offline",
                "--locked",
                "-p",
                "twin-cli",
                "-p",
                "twin-desktop",
            ];
            if intent == "fault-db" {
                args.extend(["--features", "twin-cli/fault-db"]);
            }
            if intent == "capture" {
                args.extend(["--features", "twin-desktop/capture"])
            }
            cargo(&args, pinned)?;
        }
        let pair = stage(&dir, &engine, &wasm, &module)?;
        println!("PAIR={}", pair.display());
        if intent == "test" {
            let mut tests = Command::new(env::var_os("CARGO").context("launch through cargo")?);
            if cfg!(all(windows, target_env = "gnu")) {
                tests.env("LIBRARY_PATH", r"C:\Windows\System32");
            }
            tests
                .env("TWIN_PAIR", &pair)
                .env("TWIN_WORKER_PIN", &a)
                .env("TWIN_MODULE_PIN", &b)
                .env("TWIN_EXTEND_PIN", &e)
                .env("RUST_TEST_THREADS", "1")
                .env("CARGO_BUILD_JOBS", "1")
                .args([
                    "test",
                    "--offline",
                    "--locked",
                    "--workspace",
                    "--features",
                    "twin-cli/paired-tests",
                ]);
            ensure!(tests.status()?.success(), "test gate failed");
        }
    }
    println!("Worker {a}\nModule {b}\nExtension {e}");
    Ok(())
}
