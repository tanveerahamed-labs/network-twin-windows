//! Local byte transport for synthetic Scale inputs and reports.
//! The caller validates the study and enforces its disclosure decision.
use crate::extend;
use anyhow::{Result, ensure};
use std::{path::Path, sync::atomic::AtomicBool};

const INPUT_LIMIT: usize = 1024 * 1024;
const OUTPUT_LIMIT: usize = 2 * 1024 * 1024;

/// Read up to 1 MiB from a local .json file. Preserve the exact source bytes.
pub fn read_input(path: &Path) -> Result<Vec<u8>> {
    extend::load(path, &[".json"], INPUT_LIMIT)
}

fn check_size(bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() <= OUTPUT_LIMIT,
        "Scale file exceeds the 2 MiB limit"
    );
    Ok(())
}

/// Save a permitted input or report under a fresh .json name, then read it back.
pub fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    check_size(bytes)?;
    extend::fresh_file(path, bytes, &AtomicBool::new(false))
}

/// Check an existing report against the bytes from the current review.
/// Neither parsing nor reformatting the file is part of this comparison.
pub fn verify(path: &Path, expected: &[u8]) -> Result<()> {
    check_size(expected)?;
    ensure!(
        extend::load(path, &[".json"], OUTPUT_LIMIT)? == expected,
        "report bytes differ from the current review"
    );
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::input::Dir;
    use std::{
        fs::{self, File},
        io::Write,
        sync::atomic::{AtomicUsize, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    // The same local directory checks apply to our temporary test root.
    // Clean up only named fixtures. An unexpected extra file fails the test.
    fn isolated(check: impl FnOnce(&Dir) -> Result<()>) -> Result<()> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let parent = Dir::open(&crate::input::private_temp())?;
        let folder = parent.path.join(format!(
            "s5-files-{}-{}-{}",
            std::process::id(),
            SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&folder)?;
        let dir = Dir::open(&folder)?;
        check(&dir)?;
        assert!(dir.names(0)?.is_empty());
        drop(dir);
        fs::remove_dir(folder)?;
        Ok(())
    }

    /// Exercise the actual writer, including its draft path, in both kinds
    /// of store. The refusal must be specific and leave every byte intact.
    pub(crate) fn refuses_saved_scale<T>(write: impl Fn(&Path) -> Result<T>) -> Result<()> {
        isolated(|root| {
            let fixtures = [
                ("room-demo", "identity.json"),
                ("trial-demo", "pilot.sqlite3"),
            ];
            for (slot, member) in fixtures {
                let path = root.path.join(slot);
                fs::create_dir(&path)?;
                let dir = Dir::open(&path)?;
                let lock = path.join("room.lock");
                let record = path.join(member);
                File::create_new(&lock)?;
                File::create_new(&record)?.write_all(b"{}")?;
                let before = dir.names(2)?;
                let Err(error) = write(&path) else {
                    panic!("an earlier mode wrote into {slot}");
                };
                assert_eq!(
                    error.to_string(),
                    "choose a destination outside a stored S5 exercise"
                );
                assert_eq!(dir.names(2)?, before);
                assert!(fs::read(&lock)?.is_empty());
                assert_eq!(fs::read(&record)?, b"{}");
                fs::remove_file(record)?;
                fs::remove_file(lock)?;
                drop(dir);
                fs::remove_dir(path)?;
            }
            Ok(())
        })
    }

    #[test]
    fn saved_scale_rejects_files_and_catalogs_across_modes() -> Result<()> {
        use crate::{compare, explain, store::Catalog};
        use twin_core::Audience;
        refuses_saved_scale(|dir| explain::write_json(&dir.join("input.json"), &1))?;
        refuses_saved_scale(|dir| compare::emit_json(&dir.join("question.json"), &1))?;
        refuses_saved_scale(|dir| write_new(&dir.join("report.json"), b"[]"))?;
        refuses_saved_scale(|dir| Catalog::open(&dir.join("other.db"), Audience::Full, true))
    }

    #[test]
    fn saved_scale_checks_members_without_blocking_reads_or_similar_names() -> Result<()> {
        use crate::explain::write_json;
        isolated(|root| {
            let lock = root.path.join("room.lock");
            let output = root.path.join("input.json");
            File::create_new(&lock)?;
            // An unrelated lock is insufficient by itself.
            write_json(&output, &7)?;
            fs::remove_file(&output)?;
            for name in [
                "identity.json",
                "observer.sqlite3",
                "catalog.sqlite3",
                "pilot.sqlite3",
            ] {
                let member = root.path.join(name);
                File::create_new(&member)?.write_all(b"{}")?;
                assert!(write_json(&output, &7).is_err());
                if name == "identity.json" {
                    assert_eq!(read_input(&member)?, b"{}");
                    verify(&member, b"{}")?;
                }
                fs::remove_file(member)?;
            }
            fs::remove_file(lock)?;
            for name in ["Room-draft", "trial-draft"] {
                let slot = root.path.join(name);
                fs::create_dir(&slot)?;
                let path = slot.join("input.json");
                // A directory name alone is insufficient. A lock-only
                // partial store with that same name remains reserved.
                write_json(&path, &7)?;
                fs::remove_file(&path)?;
                let lock = slot.join("room.lock");
                File::create_new(&lock)?;
                assert!(write_json(&path, &7).is_err());
                fs::remove_file(lock)?;
                fs::remove_dir(slot)?;
            }
            Ok(())
        })
    }

    #[test]
    fn round_trip_preserves_spacing_and_final_newline() -> Result<()> {
        isolated(|dir| {
            let path = dir.path.join("result.json");
            let raw = b"{ \"value\": 7 }\n";
            write_new(&path, raw)?;
            assert_eq!(fs::read(&path)?, raw);
            assert_eq!(read_input(&path)?, raw);
            verify(&path, raw)?;
            for changed in [b"{ \"value\": 8 }\n", b"{ \"value\": 7 } "] {
                assert!(verify(&path, changed).is_err());
            }
            assert!(verify(&path, br#"{"value":7}"#).is_err());
            fs::remove_file(path)?;
            Ok(())
        })
    }

    #[test]
    fn existing_name_is_never_replaced_even_with_identical_bytes() -> Result<()> {
        isolated(|dir| {
            let path = dir.path.join("original.json");
            File::create_new(&path)?.write_all(b"[1]")?;
            assert!(write_new(&path, b"[2]").is_err());
            assert!(write_new(&path, b"[1]").is_err());
            assert_eq!(fs::read(&path)?, b"[1]");
            fs::remove_file(path)?;
            Ok(())
        })
    }

    #[test]
    fn missing_files_and_wrong_extensions_are_refused() -> Result<()> {
        isolated(|dir| {
            let missing = dir.path.join("missing.json");
            assert!(read_input(&missing).is_err());
            assert!(verify(&missing, b"{}").is_err());
            assert!(!missing.try_exists()?);
            for name in ["study.txt", "study.json.bak", "study.JSON", "study"] {
                let path = dir.path.join(name);
                assert!(write_new(&path, b"{}").is_err());
                File::create_new(&path)?.write_all(b"{}")?;
                assert!(read_input(&path).is_err());
                assert!(verify(&path, b"{}").is_err());
                fs::remove_file(path)?;
            }
            Ok(())
        })
    }

    #[test]
    fn input_and_output_have_separate_inclusive_limits() -> Result<()> {
        isolated(|dir| {
            let path = dir.path.join("boundary.json");
            let mut raw = vec![b' '; OUTPUT_LIMIT + 1];
            raw[..2].copy_from_slice(b"{}");
            for size in [
                INPUT_LIMIT - 1,
                INPUT_LIMIT,
                INPUT_LIMIT + 1,
                OUTPUT_LIMIT - 1,
                OUTPUT_LIMIT,
            ] {
                let bytes = &raw[..size];
                write_new(&path, bytes)?;
                verify(&path, bytes)?;
                if size <= INPUT_LIMIT {
                    assert_eq!(read_input(&path)?, bytes);
                } else {
                    assert!(read_input(&path).is_err());
                }
                fs::remove_file(&path)?;
            }
            assert!(write_new(&path, &raw).is_err());
            assert!(!path.try_exists()?);
            File::create_new(&path)?.write_all(&raw)?;
            assert!(verify(&path, &raw).is_err());
            let error = verify(&path, &raw[..OUTPUT_LIMIT]).unwrap_err();
            assert!(error.to_string().contains("byte limit"));
            fs::remove_file(path)?;
            Ok(())
        })
    }

    #[test]
    fn unpublished_draft_is_never_an_input_report_or_destination() -> Result<()> {
        isolated(|dir| {
            let draft = dir.path.join(".compare-12-34.part");
            fs::create_dir(&draft)?;
            let path = draft.join("source.json");
            File::create_new(&path)?.write_all(b"{}")?;
            assert!(read_input(&path).is_err());
            assert!(verify(&path, b"{}").is_err());
            assert!(write_new(&draft.join("new.json"), b"{}").is_err());
            assert_eq!(fs::read(&path)?, b"{}");
            fs::remove_file(path)?;
            fs::remove_dir(draft)?;
            Ok(())
        })
    }

    #[test]
    fn saved_case_and_recipient_inventories_stay_intact() -> Result<()> {
        isolated(|dir| {
            let cases: &[&[&str]] = &[
                &["input.json", "record.json", "report.json"],
                &[
                    "investigation.json",
                    "question.json",
                    "result.json",
                    "review.json",
                ],
                &["receipt.json", "report.json"],
            ];
            for &names in cases {
                for name in names {
                    File::create_new(dir.path.join(name))?.write_all(b"{}")?;
                }
                let before = dir.names(names.len())?;
                assert!(write_new(&dir.path.join("new.json"), b"[]").is_err());
                assert_eq!(dir.names(names.len())?, before);
                for name in names {
                    let path = dir.path.join(name);
                    assert_eq!(fs::read(&path)?, b"{}");
                    fs::remove_file(path)?;
                }
            }
            Ok(())
        })
    }

    #[test]
    fn database_sidecar_names_stay_reserved() -> Result<()> {
        isolated(|dir| {
            let path = dir.path.join("study.db");
            let mut header = [0_u8; 72];
            header[..16].copy_from_slice(b"SQLite format 3\0");
            header[68..].copy_from_slice(b"NTW1");
            File::create_new(&path)?.write_all(&header)?;
            for suffix in ["wal", "shm", "journal"] {
                let reserved = dir.path.join(format!("study.db-{suffix}"));
                let error = write_new(&reserved, b"{}").unwrap_err();
                assert!(error.to_string().contains("reserved SQLite sidecars"));
                assert!(!reserved.try_exists()?);
            }
            assert_eq!(fs::read(&path)?, header);
            fs::remove_file(path)?;
            Ok(())
        })
    }
}
