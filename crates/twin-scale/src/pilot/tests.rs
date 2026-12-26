use super::*;

fn fixture(active: bool, batch: u32) -> Result<(Connection, Spec)> {
    let spec = Spec::new("fast", batch, active)?;
    let mut db = Connection::open_in_memory()?;
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY;")?;
    seed(&mut db, spec)?;
    Ok((db, spec))
}

fn changes(db: &Connection) -> Result<u64> {
    Ok(db.query_row("SELECT total_changes()", [], |r| r.get(0))?)
}

#[test]
fn schedule_boundaries_and_frozen_digest_vectors() -> Result<()> {
    assert!(Spec::new("large", 8, true).is_err());
    assert!(Spec::new("full", 7, false).is_err());
    assert!(read_only("retry_everything").is_err());
    let full = Spec::new("full", 8, true)?;
    assert_eq!((full.early(), full.cut()), (375_000, 375_008));
    assert!(receipt::item(full, 500_000).is_err());
    for (id, expected) in [
        (
            0,
            "16c2f348ebbb29ef0699bd430846c08c1794edfc6d523aa52ad3cd3879dc9cbd",
        ),
        (
            490_000,
            "6dbe3bd27b611a4ed459b25a7c3ed7d39ff9b3e5251e322624fba61044c02aea",
        ),
        (
            499_999,
            "d6ed6409d13bf14c3f143b7cb50d3e37000fe951a0e078006b48579543e8027c",
        ),
    ] {
        assert_eq!(hex::encode(receipt::item(full, id)?.hash), expected);
    }
    assert_eq!(
        hex::encode(full.checkpoint()),
        "943eb7e2ea9382b5d350c9deb2a51e9632d69eb2f589179c417b93098105eab8"
    );
    assert_eq!(
        hex::encode(Spec::new("fast", 6, false)?.checkpoint()),
        "d8055d69ee9d8bd28e0a41f88ffa9b1e27831d5a4d5f63f692db701a89212747"
    );
    Ok(())
}

#[test]
fn active_cut_preserves_lost_acknowledgements_until_one_fenced_resolution() -> Result<()> {
    let (mut db, spec) = fixture(true, 6)?;
    let before = step(&mut db, spec, "inspect")?;
    assert_eq!(
        (before.accepted, before.covered, before.staged),
        (3_758, 3_758, 8)
    );
    assert_eq!((before.unresolved, before.resolved), (8, 0));
    assert_eq!(
        (before.claimed_rows, before.claimed_bytes),
        (75_160, 168_895_946)
    );
    assert_eq!(
        (before.logical_batches, before.acceptance_commits),
        (627, 2)
    );
    assert_eq!(before.history_receipts_claimed, 150_000);
    let baseline = changes(&db)?;
    for (action, expected) in [
        ("no_authority", "suspended_no_authority"),
        ("wrong_checkpoint", "rejected_checkpoint"),
    ] {
        let blocked = step(&mut db, spec, action)?;
        assert_eq!(blocked.outcome, expected);
        assert_eq!(blocked.verified_ids, 0);
        assert!(!blocked.visible && blocked.root.is_none());
        assert_eq!(blocked.acceptance_digest, before.acceptance_digest);
    }
    {
        let tx = db.transaction_with_behavior(IMMEDIATE)?;
        let stale = Continuity {
            authority_epoch: Some(2),
            checkpoint: spec.checkpoint(),
        };
        assert_eq!(
            takeover(&tx, spec, stale)?.outcome,
            "suspended_no_authority"
        );
    }
    for action in ["resolve", "finish", "publish", "verify"] {
        assert!(step(&mut db, spec, action).is_err());
    }
    assert_eq!(changes(&db)?, baseline);
    assert_eq!(step(&mut db, spec, "inspect")?, before);
    let resumed = step(&mut db, spec, "takeover")?;
    assert_eq!(
        (
            resumed.epoch,
            resumed.staged,
            resumed.resolved,
            resumed.unresolved
        ),
        (2, 8, 8, 0)
    );
    assert_eq!(resumed.verified_ids, 3_758);
    assert_eq!(resumed.acceptance_digest, before.acceptance_digest);
    let once = changes(&db)?;
    assert!(step(&mut db, spec, "takeover").is_err());
    let first = step(&mut db, spec, "resolve")?;
    assert_eq!(first.outcome, "already_resolved");
    assert_eq!(first.verified_ids, 3_758);
    assert_eq!(step(&mut db, spec, "resolve")?, first);
    {
        let tx = db.transaction_with_behavior(IMMEDIATE)?;
        assert!(receipt::append(&tx, spec, spec.parts(false)[0], &spec.checkpoint()).is_err());
    }
    assert_eq!(changes(&db)?, once);
    let done = step(&mut db, spec, "finish")?;
    assert_eq!((done.logical_batches, done.acceptance_commits), (834, 3));
    assert_eq!(
        (done.staged, done.resolved, done.verified_ids),
        (0, 8, 5_000)
    );
    assert_eq!(
        (done.claimed_rows, done.claimed_bytes),
        (2_098_000, 524_415_200)
    );
    assert_eq!(done.heavy_items, 100);
    assert!(!done.visible && done.root.is_none());
    assert!(step(&mut db, spec, "verify").is_err());
    let published = step(&mut db, spec, "publish")?;
    assert!(published.visible && published.root.is_some());
    assert_eq!(published.acceptance_digest, done.acceptance_digest);
    assert!(step(&mut db, spec, "publish").is_err());
    assert!(step(&mut db, spec, "finish").is_err());
    let resolved = step(&mut db, spec, "resolve")?;
    assert_eq!(resolved.verified_ids, 5_000);
    assert_eq!(resolved.root, published.root);
    for denied in ["no_authority", "wrong_checkpoint"] {
        assert!(step(&mut db, spec, denied).is_err());
    }
    assert_eq!(step(&mut db, spec, "verify")?.root, published.root);
    Ok(())
}

#[test]
fn ordinary_cut_has_no_in_flight_receipts_and_drains_partial_batches() -> Result<()> {
    let (mut db, spec) = fixture(false, 8)?;
    let cut = step(&mut db, spec, "inspect")?;
    assert_eq!((cut.accepted, cut.staged, cut.unresolved), (3_750, 0, 0));
    assert_eq!((cut.claimed_bytes, cut.logical_batches), (168_536_400, 469));
    assert!(step(&mut db, Spec::new("fast", 6, false)?, "inspect").is_err());
    assert!(step(&mut db, Spec::new("fast", 8, true)?, "inspect").is_err());
    assert!(step(&mut db, Spec::new("full", 8, false)?, "inspect").is_err());
    let resumed = step(&mut db, spec, "takeover")?;
    assert_eq!((resumed.resolved, resumed.staged), (0, 0));
    let covered = step(&mut db, spec, "finish")?;
    assert_eq!(
        (covered.logical_batches, covered.acceptance_commits),
        (626, 2)
    );
    assert_eq!(covered.heavy_items, 100);
    step(&mut db, spec, "publish")?;
    let verified = step(&mut db, spec, "verify")?;
    assert_eq!(verified.verified_ids, 5_000);
    Ok(())
}

#[test]
fn failed_member_rolls_back_stages_markers_counters_and_receipts() -> Result<()> {
    let (mut db, spec) = fixture(true, 8)?;
    step(&mut db, spec, "takeover")?;
    let before = step(&mut db, spec, "inspect")?;
    db.execute_batch(
        "CREATE TRIGGER fail_member BEFORE INSERT ON receipt WHEN NEW.id=3767
         BEGIN SELECT RAISE(ABORT,'injected member fault'); END;",
    )?;
    assert!(step(&mut db, spec, "finish").is_err());
    assert_eq!(step(&mut db, spec, "inspect")?, before);
    db.execute_batch("DROP TRIGGER fail_member;")?;
    assert_eq!(step(&mut db, spec, "finish")?.accepted, 5_000);
    Ok(())
}

#[test]
fn checkpoint_coverage_stage_and_replay_corruption_prevent_takeover() -> Result<()> {
    for mutation in [
        "DROP TRIGGER history_no_update; UPDATE history SET digest=zeroblob(32) WHERE day=29;",
        "UPDATE control SET checkpoint=zeroblob(32);",
        "DROP TRIGGER cover_no_update; UPDATE cover SET digest=zeroblob(32) WHERE position=3750;",
        "DROP TRIGGER batch_no_update; UPDATE batch SET n=7 WHERE batch_id=1;",
        "UPDATE stage SET hash=zeroblob(32) WHERE id=3758;",
        "UPDATE lost_ack SET id=3749 WHERE id=3750;",
        "INSERT INTO probe VALUES(1);",
    ] {
        let (mut db, spec) = fixture(true, 8)?;
        db.execute_batch(mutation)?;
        let baseline = changes(&db)?;
        assert!(step(&mut db, spec, "takeover").is_err());
        assert_eq!(changes(&db)?, baseline);
    }
    Ok(())
}

#[test]
fn visible_root_cannot_hide_a_single_changed_heavy_item() -> Result<()> {
    let (mut db, spec) = fixture(true, 8)?;
    for action in ["takeover", "finish", "publish", "verify"] {
        step(&mut db, spec, action)?;
    }
    assert!(
        db.execute("UPDATE receipt SET hash=zeroblob(32) WHERE id=4999", [])
            .is_err()
    );
    assert!(db.execute("DELETE FROM receipt WHERE id=4999", []).is_err());
    db.execute_batch(
        "DROP TRIGGER receipt_no_update; UPDATE receipt SET raw_bytes=raw_bytes+1 WHERE id=4999;",
    )?;
    for action in ["inspect", "resolve", "verify"] {
        assert!(step(&mut db, spec, action).is_err());
    }
    Ok(())
}

#[test]
fn altered_withheld_body_with_original_hashes_blocks_every_report_before_a_write() -> Result<()> {
    let (mut db, spec) = fixture(true, 8)?;
    db.execute_batch("DROP TRIGGER receipt_no_update;")?;
    for next in ["takeover", "finish", "publish", "verify"] {
        let before = step(&mut db, spec, "inspect")?;
        assert_eq!(
            db.execute("UPDATE receipt SET raw_bytes=raw_bytes+1 WHERE id=3750", [])?,
            1
        );
        let stale: bool = db.query_row(
            "SELECT r.hash=l.hash AND r.hash=?1 FROM receipt r JOIN lost_ack l USING(id) WHERE id=3750",
            [receipt::item(spec, 3750)?.hash.as_slice()],
            |row| row.get(0),
        )?;
        assert!(stale);
        let baseline = changes(&db)?;
        for action in [
            "inspect",
            "resolve",
            "takeover",
            "finish",
            "publish",
            "verify",
            "no_authority",
            "wrong_checkpoint",
        ] {
            let err = step(&mut db, spec, action).expect_err("altered receipt was trusted");
            assert!(
                err.to_string().contains("item 3750"),
                "{action} failed elsewhere: {err}"
            );
        }
        assert_eq!(changes(&db)?, baseline);
        db.execute("UPDATE receipt SET raw_bytes=raw_bytes-1 WHERE id=3750", [])?;
        assert_eq!(step(&mut db, spec, "inspect")?, before);
        step(&mut db, spec, next)?;
    }
    Ok(())
}

#[test]
fn resolution_rechecks_earlier_coverage_and_batch_metadata_after_publication() -> Result<()> {
    let (mut db, spec) = fixture(true, 6)?;
    for action in ["takeover", "finish", "publish"] {
        step(&mut db, spec, action)?;
    }
    db.execute_batch(
        "DROP TRIGGER batch_no_update; UPDATE batch SET commit_id=2 WHERE batch_id=1;",
    )?;
    assert!(step(&mut db, spec, "resolve").is_err());
    db.execute_batch("UPDATE batch SET commit_id=1 WHERE batch_id=1;")?;
    assert_eq!(step(&mut db, spec, "resolve")?.verified_ids, 5_000);
    db.execute_batch(
        "DROP TRIGGER cover_no_update; UPDATE cover SET digest=zeroblob(32) WHERE position=3750;",
    )?;
    assert!(step(&mut db, spec, "resolve").is_err());
    Ok(())
}

#[test]
fn corrupt_post_update_or_reverted_phase_rolls_back_the_transition() -> Result<()> {
    let (mut db, spec) = fixture(true, 8)?;
    db.execute_batch("DROP TRIGGER receipt_no_update;")?;
    for action in ["takeover", "finish", "publish"] {
        let before = step(&mut db, spec, "inspect")?;
        db.execute_batch(
            "CREATE TRIGGER corrupt_phase AFTER UPDATE OF phase ON control
             BEGIN UPDATE receipt SET raw_bytes=raw_bytes+1 WHERE id=3750; END;",
        )?;
        assert!(step(&mut db, spec, action).is_err());
        assert_eq!(step(&mut db, spec, "inspect")?, before);
        db.execute_batch("DROP TRIGGER corrupt_phase;")?;
        if action == "publish" {
            // This trigger leaves a valid covered image. It still cannot
            // count as a successful publication.
            db.execute_batch(
                "CREATE TRIGGER revert_phase AFTER UPDATE OF phase ON control
                 WHEN NEW.phase='published'
                 BEGIN UPDATE control SET phase='covered',root=NULL; END;",
            )?;
            assert!(step(&mut db, spec, action).is_err());
            assert_eq!(step(&mut db, spec, "inspect")?, before);
            db.execute_batch("DROP TRIGGER revert_phase;")?;
        }
        step(&mut db, spec, action)?;
    }
    assert!(step(&mut db, spec, "verify")?.visible);
    Ok(())
}

#[test]
fn unfinished_preparation_is_preserved_without_earning_the_active_cut() -> Result<()> {
    let spec = Spec::new("fast", 8, true)?;
    let mut db = Connection::open_in_memory()?;
    db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY;")?;
    let mut first = 0;
    assert!(
        seed_parts(&mut db, spec, |at| {
            first = at;
            anyhow::bail!("stop after first range")
        })
        .is_err()
    );
    assert_eq!(first, 3750);
    let before = changes(&db)?;
    for action in [
        "inspect", "takeover", "resolve", "finish", "publish", "verify",
    ] {
        let error = step(&mut db, spec, action).unwrap_err().to_string();
        assert!(
            error.contains("before the cut was complete"),
            "{action} {error}"
        );
    }
    assert_eq!(changes(&db)?, before);
    let state: (String, u32, u32) = db.query_row(
        "SELECT phase,accepted,(SELECT count(*) FROM receipt) FROM control",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    assert_eq!(state, ("preparing".into(), 3750, 3750));
    Ok(())
}
