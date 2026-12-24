use super::*;

#[test]
fn exact_chunks_short_reads_and_eof() -> Result<()> {
    for n in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK, 2 * CHUNK + 3] {
        let expected: Vec<u8> = (0..n).map(|i| (i % 251) as u8).collect();
        let (head, tail) = expected.split_at(n / 3);
        compare_bytes(head.chain(tail), &expected)?;
        assert!(compare_bytes(expected.as_slice().chain(&b"!"[..]), &expected).is_err());
        if n > 0 {
            assert!(compare_bytes(&expected[..n - 1], &expected).is_err());
        }
    }
    Ok(())
}

#[test]
fn rejects_same_length_mismatches_across_chunks() {
    let expected = vec![42; 2 * CHUNK + 1];
    for offset in [0, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK] {
        let mut changed = expected.clone();
        changed[offset] ^= 1;
        assert!(compare_bytes(changed.as_slice(), &expected).is_err());
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::ntfs;
    use std::{fs, io::Seek, sync::Barrier, thread};
    use winapi_util::file::information;

    const OBJECT: &str = "fixture.public";
    const PART: &str = ".intake-fixture.part";

    // Exercise private fixtures outside the application attempts directory.
    fn isolated(check: impl FnOnce(&Dir) -> Result<()>) -> Result<()> {
        let temp = Dir::open(&std::env::temp_dir())?;
        let folder = temp.path.join(format!(
            "r5-intake-{}-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&folder)?;
        let dir = Dir::open(&folder)?;
        check(&dir)?;
        // Each test removes only its exact fixtures. Never sweep unknown files.
        assert!(dir.names(0)?.is_empty());
        drop(dir);
        fs::remove_dir(folder)?;
        Ok(())
    }

    #[test]
    fn interrupted_or_failed_preparation_publishes_nothing() -> Result<()> {
        isolated(|dir| {
            let part = dir.path.join(PART);
            let target = dir.path.join(OBJECT);
            for bytes in [&b"ord"[..], &b"order!"[..]] {
                let failed = ntfs::publish_new(&part, &target, |mut draft| {
                    draft.write_all(bytes)?;
                    draft.sync_all()?;
                    assert!(!target.try_exists()?);
                    draft.rewind()?;
                    verify_public(draft, b"orders")
                });
                assert!(failed.is_err());
                assert!(dir.names(0)?.is_empty());
            }
            Ok(())
        })
    }

    #[test]
    fn abandoned_partial_is_never_reused_or_removed() -> Result<()> {
        isolated(|dir| {
            let part = dir.path.join(PART);
            let target = dir.path.join(OBJECT);
            File::create_new(&part)?.write_all(b"ord")?;
            assert!(ntfs::publish_new(&part, &target, |_| unreachable!()).is_err());
            assert!(!target.try_exists()?);
            let pinned = public_file(dir, OBJECT, b"orders")?;
            assert!(OpenOptions::new().write(true).open(&target).is_err());
            drop(pinned);
            assert_eq!(fs::read(&target)?, b"orders");
            assert_eq!(fs::read(&part)?, b"ord");
            fs::remove_file(target)?;
            fs::remove_file(part)?;
            Ok(())
        })
    }

    #[test]
    fn concurrent_publishers_converge_and_keep_the_winning_file() -> Result<()> {
        isolated(|dir| {
            let start = Barrier::new(2);
            let write = || {
                start.wait();
                // Force both publishers down the first-use path.
                publish(dir, OBJECT, b"orders")?;
                public_file(dir, OBJECT, b"orders")
            };
            let id = thread::scope(|scope| -> Result<u64> {
                let other = scope.spawn(write);
                let first = write()?;
                let second = other.join().expect("publisher panicked")?;
                let id = information(&first)?.file_index();
                assert_eq!(information(&second)?.file_index(), id);
                Ok(id)
            })?;
            // Deterministic late arrival, after the winner closed its handle.
            publish(dir, OBJECT, b"orders")?;
            let second = public_file(dir, OBJECT, b"orders")?;
            assert_eq!(information(&second)?.file_index(), id);
            drop(second);
            fs::remove_file(dir.path.join(OBJECT))?;
            Ok(())
        })
    }

    #[test]
    fn busy_first_writer_remains_the_only_published_object() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        isolated(|dir| {
            let path = dir.path.join(OBJECT);
            let mut existing = OpenOptions::new()
                .write(true)
                .read(true)
                .share_mode(0)
                .create_new(true)
                .open(&path)?;
            existing.write_all(b"orders")?;
            existing.sync_all()?;
            let id = information(&existing)?.file_index();
            // The second publisher observed absence before the winner got
            // here. It must never replace the winner, even while it is busy.
            publish(dir, OBJECT, b"orders")?;
            assert!(public_file(dir, OBJECT, b"orders").is_err());
            drop(existing);
            let winner = public_file(dir, OBJECT, b"orders")?;
            assert_eq!(information(&winner)?.file_index(), id);
            drop(winner);
            assert_eq!(fs::read(&path)?, b"orders");
            fs::remove_file(path)?;
            Ok(())
        })
    }

    #[test]
    fn damaged_existing_or_racing_winner_is_never_repaired() -> Result<()> {
        isolated(|dir| {
            let target = dir.path.join(OBJECT);
            for bad in [&b"ord"[..], &b"order!"[..], &b"orders!"[..]] {
                File::create_new(&target)?.write_all(bad)?;
                assert!(public_file(dir, OBJECT, b"orders").is_err());
                // The destination appeared after an absence check.
                publish(dir, OBJECT, b"orders")?;
                assert!(public_file(dir, OBJECT, b"orders").is_err());
                assert_eq!(fs::read(&target)?, bad);
                fs::remove_file(&target)?;
            }
            Ok(())
        })
    }

    #[test]
    fn public_sample_stays_pinned_until_the_attempt_is_dropped() -> Result<()> {
        use windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION;
        isolated(|dir| {
            let mut files = exercise::example(exercise::F25)?;
            files.retain(|&role, _| role == Role::O1);
            let path = dir.path.join("attempt.jsonl");
            let object = dir.path.join(format!("{}.public", exercise::F25_O1));
            let pending = Intake::begin_at(&path, &files)?;
            let writer = || OpenOptions::new().write(true).open(&object);
            assert_eq!(
                writer().unwrap_err().raw_os_error(),
                Some(ERROR_SHARING_VIOLATION as i32)
            );
            // Cancelling this draft must release its handles without writing
            // a terminal record or changing the sample.
            drop(pending);
            drop(writer()?);
            let header: Value = serde_json::from_slice(&fs::read(&path)?)?;
            assert_eq!(header["terminal"], false);
            assert_eq!(header["roles"][0]["sha256"], exercise::F25_O1);
            assert_eq!(fs::read(&object)?, files[&Role::O1]);
            fs::remove_file(path)?;
            fs::remove_file(object)?;
            Ok(())
        })
    }

    #[test]
    fn f25_public_object_first_creation_and_reuse() -> Result<()> {
        isolated(|dir| {
            let files = exercise::example(exercise::F25)?;
            let bytes = &files[&Role::O1];
            let object = format!("{}.public", exercise::F25_O1);
            let first = public_file(dir, &object, bytes)?;
            let again = public_file(dir, &object, bytes)?;
            assert_eq!(
                information(&first)?.file_index(),
                information(&again)?.file_index()
            );
            drop((first, again));
            fs::remove_file(dir.path.join(object))?;
            Ok(())
        })
    }
}

#[cfg(target_os = "linux")]
#[test]
fn publication_is_exclusive_complete_and_rechecked() -> Result<()> {
    use std::{fs, sync::Barrier, thread};
    let path = input::private_temp().join(format!("publish-{}", std::process::id()));
    fs::create_dir(&path)?;
    let dir = Dir::open(&path)?;
    let data = vec![17; CHUNK * 4];
    let barrier = Barrier::new(4);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                barrier.wait();
                publish(&dir, "test.public", &data).unwrap();
                public_file(&dir, "test.public", &data).unwrap();
            });
        }
    });
    assert_eq!(fs::read(path.join("test.public"))?, data);
    assert!(public_file(&dir, "test.public", &vec![18; data.len()]).is_err());
    fs::write(path.join("short.public"), b"short")?;
    assert!(public_file(&dir, "short.public", &data).is_err());
    assert_eq!(fs::read(path.join("short.public"))?, b"short");
    assert_eq!(dir.names(2)?, ["short.public", "test.public"]);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn interrupted_publication_preserves_unfinished_and_refused_entries() -> Result<()> {
    use std::{fs, os::unix::fs::symlink};
    let path = input::private_temp().join(format!("abandon-{}", std::process::id()));
    fs::create_dir(&path)?;
    let dir = Dir::open(&path)?;
    let abandoned = path.join(".intake-abandoned.part");
    fs::write(&abandoned, b"incomplete")?;
    let result = publish_new(&dir, "card.public", |file| {
        file.write_all(b"partial")?;
        file.sync_all()?;
        assert!(!path.join("card.public").try_exists()?);
        anyhow::bail!("interrupted")
    });
    assert_eq!(result.unwrap_err().to_string(), "interrupted");
    assert_eq!(dir.names(1)?, [".intake-abandoned.part"]);
    let blocked = path.join("card.public");
    symlink(&abandoned, &blocked)?;
    assert!(public_file(&dir, "card.public", b"expected").is_err());
    assert!(blocked.is_symlink());
    assert_eq!(fs::read(&abandoned)?, b"incomplete");
    assert_eq!(dir.names(2)?.len(), 2);
    Ok(())
}
