use super::*;
use crate::shelf;
use crate::successor::Root;
use crate::team::{Actor, Parcel, Scope};
use std::sync::{
    Arc, Barrier as Gate,
    atomic::{AtomicU32, Ordering},
};
static N: AtomicU32 = AtomicU32::new(0);
fn id() -> String {
    format!(
        "session-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}
fn advance(s: &Snapshot) -> Result<Snapshot> {
    step(&s.name, &s.revision)
}
fn walk(flow: &str, steps: usize) -> Result<Snapshot> {
    let mut s = create(&id(), flow)?;
    for _ in 0..steps {
        s = advance(&s)?;
    }
    Ok(s)
}
fn test_dir(n: &str) -> Result<std::path::PathBuf> {
    Ok(Shelf::get(n, Area::Session, false)?.dir)
}
fn drop_tail(n: &str, after: usize) -> Result<()> {
    let dir = test_dir(n)?;
    assert!(dir.starts_with(std::env::temp_dir()));
    let db = rusqlite::Connection::open(dir.join(CATALOG))?;
    let changed = db.execute("DELETE FROM events WHERE seq>?1", [after])?;
    assert!(changed > 0);
    Ok(())
}

#[test]
fn exact_before_and_after_coverage_controls_real_page_access() -> Result<()> {
    let staged = walk("lost-ack", 8)?;
    assert_eq!(staged.publications, 1);
    let req = successor::request("new", "orders", "heavy", "membership", None)?;
    let old = successor::request("old", "orders", "heavy", "membership", None)?;
    let mut access = Request::new(Operation::Read { root: Root::New });
    assert!(page(&staged.name, &access, &req).is_err());
    let ready = advance(&staged)?;
    let new_page = page(&ready.name, &access, &req)?;
    assert_eq!(new_page.root_id, team::fixture()?.new.coverage.root_id);
    assert!(page(&ready.name, &access, &old).is_err());
    access.action = Operation::Read { root: Root::Old };
    assert_ne!(page(&ready.name, &access, &old)?.root_id, new_page.root_id);
    access.scope = Scope::Foreign;
    assert!(page(&ready.name, &access, &old).is_err());
    access.scope = Scope::West;
    access.actor = Actor::Guest;
    assert!(page(&ready.name, &access, &old).is_err());
    assert_eq!(open(&ready.name)?, ready);
    Ok(())
}
#[test]
fn one_winner_from_a_shared_observation() -> Result<()> {
    let initial = walk("publish-first", 7)?;
    let gate = Arc::new(Gate::new(3));
    let callers = (0..2)
        .map(|_| {
            let barrier = gate.clone();
            let start = initial.clone();
            std::thread::spawn(move || {
                barrier.wait();
                advance(&start)
            })
        })
        .collect::<Vec<_>>();
    gate.wait();
    assert_eq!(
        callers
            .into_iter()
            .map(|h| h.join().unwrap())
            .filter(Result::is_ok)
            .count(),
        1
    );
    let current = open(&initial.name)?;
    assert_eq!(current.publications, 1);
    assert!(advance(&initial).is_err());
    assert_eq!(open(&initial.name)?, current);
    Ok(())
}
#[test]
fn stale_copy_after_consumption_restores_once_and_fences_old_writer() -> Result<()> {
    let initial = walk("lost-ack", 12)?;
    assert_eq!(initial.starts, 1);
    drop_tail(&initial.name, 2)?;
    assert!(open(&initial.name).is_err());
    let fresh = recover(&initial.name)?;
    assert_eq!(fresh.epoch, 2);
    assert_eq!(fresh.cursor, 12);
    assert_eq!(fresh.publications, 1);
    assert_eq!(fresh.starts, 1);
    assert_ne!(fresh.revision, initial.revision);
    assert!(advance(&initial).is_err());
    assert!(recover(&fresh.name).is_err());
    let mut s = fresh;
    while s.cursor < s.total {
        s = advance(&s)?;
    }
    assert_eq!(s.starts, 1);
    assert_eq!(s.publications, 1);
    assert_eq!(s.delivery, "Receipt confirmed");
    Ok(())
}
#[test]
fn lost_reply_preserves_prior_work_and_lookup_after_a_lease() -> Result<()> {
    let mut s = create(&id(), "manual")?;
    let parcel = Parcel::Orders;
    let command = Request::new(Operation::Accept {
        parcel,
        root: Root::New,
    });
    let request = Request::new(Operation::Stage {
        parcel,
        root: Root::New,
    });
    let first = submit(&s.name, &s.revision, request.clone())?;
    assert!(first.changed);
    assert!(submit(&s.name, &s.revision, request).is_err());
    s = open(&s.name)?;
    assert!(submit(&s.name, &s.revision, command.clone())?.changed);
    s = open(&s.name)?;
    assert_eq!(
        submit(&s.name, &s.revision, command.clone())?.code,
        "receipt-pending"
    );
    assert_eq!(open(&s.name)?, s);
    assert!(
        submit(
            &s.name,
            &s.revision,
            Request::new(Operation::Cover {
                through: s.position
            })
        )?
        .changed
    );
    s = open(&s.name)?;
    let mut after = command;
    after.earliest = 23;
    after.latest = 23;
    assert_eq!(
        submit(&s.name, &s.revision, after.clone())?.code,
        "prior-receipt"
    );
    after.grant = 2;
    assert_eq!(submit(&s.name, &s.revision, after)?.code, "withheld");
    assert_eq!(open(&s.name)?, s);
    Ok(())
}
#[test]
fn each_interruption_point_requires_its_own_decision() -> Result<()> {
    for cut in [Barrier::Reserved, Barrier::Committed, Barrier::Witnessed] {
        let first = walk("lost-ack", 7)?;
        let stop = step_with(&first.name, &first.revision, |reached| {
            if cut == reached {
                anyhow::bail!("exercise interrupted")
            }
            Ok(())
        });
        assert!(stop.is_err());
        match cut {
            Barrier::Initializing => {
                unreachable!("ordinary append never creates a replacement catalog")
            }
            Barrier::Reserved => {
                assert!(open(&first.name).is_err());
                assert!(recover(&first.name).is_err());
            }
            Barrier::Committed => {
                assert!(open(&first.name).is_err());
                let restored = recover(&first.name)?;
                assert_eq!(restored.publications, 1);
                assert_eq!(restored.epoch, 2);
                assert!(!restored.visible.starts_with("Successor"));
                assert!(advance(&restored)?.visible.starts_with("Successor"));
            }
            Barrier::Witnessed => {
                let settled = open(&first.name)?;
                assert_eq!(settled.publications, 1);
                assert_eq!(settled.epoch, 1);
                assert!(advance(&first).is_err());
            }
        }
    }
    Ok(())
}
#[test]
fn broken_observer_or_catalog_never_supplies_a_repair() -> Result<()> {
    for name in [OBSERVER, CATALOG] {
        let first = walk("lost-ack", 3)?;
        let dir = test_dir(&first.name)?;
        assert!(dir.starts_with(std::env::temp_dir()));
        let db = rusqlite::Connection::open(dir.join(name))?;
        db.execute("UPDATE events SET body=x'42' WHERE seq=1", [])?;
        drop(db);
        assert!(open(&first.name).is_err());
        assert!(recover(&first.name).is_err());
    }
    Ok(())
}
#[test]
fn only_new_short_named_rooms_are_admitted() -> Result<()> {
    for v in [
        "", "-trial", "B", "x.", ".", "a/b", r"a\b", "abc:", "a b", "host+1",
    ] {
        assert!(!shelf::valid_name(v));
    }
    let n = id();
    assert!(create(&n, "nonsense").is_err());
    let s = create(&n, "lost-ack")?;
    assert!(create(&n, "retired").is_err());
    assert_eq!(open(&n)?, s);
    Ok(())
}

#[test]
fn each_interrupted_restore_resumes_without_a_second_publication() -> Result<()> {
    for pause in [Barrier::Reserved, Barrier::Committed, Barrier::Witnessed] {
        let prior = walk("lost-ack", 8)?;
        drop_tail(&prior.name, 2)?;
        let interrupted = recover_with(&prior.name, |at| {
            if at == pause {
                anyhow::bail!("interrupted restore")
            };
            Ok(())
        });
        assert!(interrupted.is_err());
        assert!(open(&prior.name).is_err());
        let recovered = recover(&prior.name)?;
        assert_eq!(recovered.epoch, 2);
        assert_eq!(recovered.publications, 1);
        assert_eq!(recovered.covered, 7);
        assert_eq!(recovered.position, 8);
        assert!(recovered.visible.starts_with("Previous"));
        assert!(advance(&recovered)?.visible.starts_with("Successor"));
    }
    Ok(())
}
#[test]
fn restoration_before_and_after_approval_requires_explicit_new_decisions() -> Result<()> {
    for cut in [1, 5, 6, 7] {
        let prior = walk("lost-ack", cut)?;
        drop_tail(&prior.name, 0)?;
        let mut after = recover(&prior.name)?;
        assert_eq!(after.publications, 0);
        if cut == 1 || cut == 6 {
            assert!(after.next.contains("Cover"));
        }
        if cut == 7 {
            assert!(after.next.contains("Approve"));
        }
        while after.cursor < after.total {
            after = advance(&after)?;
        }
        assert_eq!(after.publications, 1, "cut {cut} {after:?}");
        assert_eq!(after.starts, 1);
        assert_eq!(after.delivery, "Receipt confirmed");
        assert!(!after.steps.iter().any(|r| r.code == "coverage-order"));
    }
    Ok(())
}
#[test]
fn restored_manual_room_cannot_consume_work_before_covering_prior_order() -> Result<()> {
    let s = create(&id(), "manual")?;
    let stage = Request::new(Operation::Stage {
        parcel: Parcel::Orders,
        root: Root::New,
    });
    assert!(submit(&s.name, &s.revision, stage)?.changed);
    drop_tail(&s.name, 0)?;
    let restored = recover(&s.name)?;
    let mut q = Request::new(Operation::Accept {
        parcel: Parcel::Orders,
        root: Root::New,
    });
    q.epoch = 2;
    assert_eq!(
        submit(&s.name, &restored.revision, q.clone())?.code,
        "reconcile-first"
    );
    let mut cover = Request::new(Operation::Cover { through: 1 });
    cover.epoch = 2;
    assert!(submit(&s.name, &restored.revision, cover)?.changed);
    assert!(submit(&s.name, &open(&s.name)?.revision, q)?.changed);
    Ok(())
}
#[test]
fn page_preserves_trusted_time_across_reopen_and_catalog_restore() -> Result<()> {
    let mut s = create(&id(), "manual")?;
    let stage = Request::new(Operation::Stage {
        parcel: Parcel::Orders,
        root: Root::New,
    });
    assert!(submit(&s.name, &s.revision, stage.clone())?.changed);
    s = open(&s.name)?;
    let mut a = Request::new(Operation::Read { root: Root::Old });
    a.earliest = 29;
    a.latest = 29;
    let query = successor::request("old", "orders", "unchanged", "membership", None)?;
    page(&s.name, &a, &query)?;
    assert!(submit(&s.name, &s.revision, stage.clone()).is_err());
    drop_tail(&s.name, 0)?;
    s = recover(&s.name)?;
    a.epoch = 2;
    a.earliest = 11;
    a.latest = 11;
    assert!(page(&s.name, &a, &query).is_err());
    Ok(())
}
#[test]
fn receipt_and_recovery_remain_possible_at_the_work_limit() -> Result<()> {
    let s = create(&id(), "manual")?;
    let mut room = Room::load(&s.name, true)?;
    let mut items = vec![];
    for i in 0..512 {
        let op = match i {
            0 => Operation::Stage {
                parcel: Parcel::Orders,
                root: Root::New,
            },
            1 => Operation::Accept {
                parcel: Parcel::Orders,
                root: Root::New,
            },
            2 => Operation::Cover { through: 2 },
            3 => Operation::Stage {
                parcel: Parcel::Billing,
                root: Root::New,
            },
            4 => Operation::Accept {
                parcel: Parcel::Billing,
                root: Root::New,
            },
            // Close the unfinished publication before filling the remaining
            // positions. Prior covered receipts must still be readable.
            6 => Operation::Cancel,
            k if k % 2 == 1 => Operation::Cover { through: k },
            _ => Operation::Takeover,
        };
        let mut q = Request::new(op);
        q.epoch = room.history.state.epoch;
        let (item, c) = room.history.transact(Event::Attempt { command: q })?;
        assert!(c.changed);
        items.push(item);
    }
    room.primary.write(0, &s.revision, &items)?;
    room.witness.write(0, &s.revision, &items)?;
    drop(room);
    let current = open(&s.name)?;
    assert_eq!(current.position, 512);
    let mut q = Request::new(Operation::Receipt {
        parcel: Parcel::Orders,
    });
    q.epoch = current.epoch;
    assert_eq!(
        submit(&s.name, &current.revision, q.clone())?.code,
        "prior-receipt"
    );
    drop_tail(&s.name, 500)?;
    let recovered = recover(&s.name)?;
    assert_eq!(recovered.epoch, current.epoch + 1);
    q.epoch = recovered.epoch;
    assert_eq!(
        submit(&s.name, &recovered.revision, q)?.code,
        "prior-receipt"
    );
    Ok(())
}

#[test]
fn desktop_pages_are_bound_to_a_current_tutorial_and_never_advance_time_or_visibility() -> Result<()>
{
    let old = successor::request("old", "orders", "changed", "evidence", None)?;
    let new = successor::request("new", "orders", "changed", "history", None)?;
    let staged = walk("lost-ack", 8)?;
    let inspect = |s: &Snapshot, q| inspect_at(&s.name, &s.revision, q);
    assert!(inspect(&staged, &new).is_err());
    let prior = inspect(&staged, &old)?;
    let now = advance(&staged)?;
    assert!(inspect(&staged, &old).is_err());
    assert!(inspect(&staged, &new).is_err());
    let expected = inspect(&now, &new)?;
    assert_ne!(prior.root_id, expected.root_id);
    assert_eq!(expected, successor::open(&team::fixture()?)?.query(&new)?);
    let check_clock = || Room::load(&now.name, false)?.witness.clock();
    let before = check_clock()?;
    assert_eq!(inspect(&now, &old)?, prior);
    assert_eq!(check_clock()?, before);
    let mut other = Request::new(Operation::Read { root: Root::Old });
    other.earliest = 28;
    other.latest = 29;
    // A read from outside the tutorial cannot make step 10 impossible.
    assert!(page(&now.name, &other, &old).is_err());
    assert_eq!(inspect(&now, &new)?, expected);
    assert_eq!(check_clock()?, before);
    assert_eq!(open(&now.name)?, now);
    assert_eq!(advance(&now)?.cursor, 10);
    assert!(inspect(&walk("revoked", 10)?, &old).is_err());
    assert!(inspect(&create(&id(), "manual")?, &old).is_err());
    assert!(inspect(&walk("replacement", 11)?, &new).is_ok());
    drop_tail(&now.name, 7)?;
    assert!(inspect(&now, &old).is_err());
    let restored = recover(&now.name)?;
    assert!(inspect(&now, &old).is_err());
    assert_eq!(inspect(&restored, &new)?, expected);
    Ok(())
}

#[test]
fn twenty_pinned_tutorial_readers_share_one_revision_and_fence_the_writer() -> Result<()> {
    let snap = walk("lost-ack", 9)?;
    let stop = Gate::new(21);
    let check = std::thread::scope(|scope| {
        let mut tasks = Vec::new();
        for n in 0..20 {
            let barrier = &stop;
            let name = &snap.name;
            let rev = &snap.revision;
            tasks.push(scope.spawn(move || -> Result<String> {
                let mut pinned = Room::load(name, false);
                barrier.wait();
                barrier.wait();
                let room = pinned.as_mut().map_err(|e| anyhow::anyhow!("{e}"))?;
                ensure!(&room.history.head == rev, "foreign revision");
                let root = if n % 2 == 0 { "old" } else { "new" };
                let query = successor::request(
                    root,
                    if n % 4 < 2 { "orders" } else { "billing" },
                    "heavy",
                    "evidence",
                    None,
                )?;
                let access = Request::new(Operation::Read { root: query.root });
                Ok(checked_page(room, &access, &query)?.root_id)
            }));
        }
        stop.wait();
        let blocked = advance(&snap).is_err();
        stop.wait();
        let results = tasks
            .into_iter()
            .map(|t| t.join().unwrap())
            .collect::<Result<Vec<_>>>()?;
        ensure!(blocked, "writer must be fenced while reads are pinned");
        Ok::<_, anyhow::Error>(results)
    })?;
    let reference = team::fixture()?;
    for (n, root) in check.iter().enumerate() {
        assert_eq!(
            root,
            if n % 2 == 0 {
                &reference.old.coverage.root_id
            } else {
                &reference.new.coverage.root_id
            }
        );
    }
    assert_eq!(open(&snap.name)?, snap);
    assert_eq!(advance(&snap)?.cursor, 10);
    Ok(())
}

#[test]
fn previously_accepted_new_pages_depend_on_the_stored_partition_bytes() -> Result<()> {
    let earlier = create(&id(), "lost-ack")?;
    let initial = Room::load(&earlier.name, false)?;
    assert!(initial.history.views.new.partitions.is_empty());
    assert_eq!(initial.history.views.old.partitions.len(), 2);
    drop(initial);
    let s = walk("lost-ack", 9)?;
    let mut room = Room::load(&s.name, false)?;
    assert_eq!(room.history.views.new.partitions.len(), 2);
    let q = successor::request("new", "orders", "changed", "history", None)?;
    let a = Request::new(Operation::Read { root: q.root });
    assert!(checked_page(&mut room, &a, &q).is_ok());
    room.history.views.new.partitions.pop();
    assert!(checked_page(&mut room, &a, &q).is_err());
    let old = successor::request("old", "orders", "changed", "history", None)?;
    assert!(
        checked_page(
            &mut room,
            &Request::new(Operation::Read { root: old.root }),
            &old
        )
        .is_ok()
    );
    Ok(())
}

#[test]
fn observed_floor_survives_either_copy_being_reset_and_no_unverified_rollback_opens() -> Result<()>
{
    for file in [OBSERVER, CATALOG] {
        let s = create(&id(), "manual")?;
        let mut read = Request::new(Operation::Read { root: Root::Old });
        read.earliest = 28;
        read.latest = 29;
        let wanted = successor::request("old", "orders", "heavy", "evidence", None)?;
        page(&s.name, &read, &wanted)?;
        let dir = test_dir(&s.name)?;
        assert!(dir.starts_with(std::env::temp_dir()));
        for item in [OBSERVER, CATALOG] {
            let c = rusqlite::Connection::open(dir.join(item))?;
            assert_eq!(
                c.query_row("SELECT tick FROM origin WHERE id=1", [], |r| r
                    .get::<_, u32>(0))?,
                29
            );
            if file == item {
                assert_eq!(c.execute("UPDATE origin SET tick=10 WHERE id=1", [])?, 1);
            }
        }
        assert!(open(&s.name).is_err());
        assert!(page(&s.name, &read, &wanted).is_err());
        let repaired = recover(&s.name)?;
        assert_eq!(repaired.epoch, 2);
        assert_eq!(repaired.position, 0);
        assert_eq!(open(&s.name)?, repaired);
        let mut earlier = Request::new(Operation::Read { root: Root::Old });
        earlier.epoch = 2;
        assert!(page(&s.name, &earlier, &wanted).is_err());
        earlier.earliest = 29;
        earlier.latest = 29;
        page(&s.name, &earlier, &wanted)?;
        assert_eq!(Room::load(&s.name, false)?.primary.clock()?, 29);
    }
    Ok(())
}
#[test]
fn missing_catalog_interrupt_during_initialization_does_not_occupy_its_name() -> Result<()> {
    let s = walk("lost-ack", 9)?;
    let dir = test_dir(&s.name)?;
    assert!(dir.starts_with(std::env::temp_dir()));
    let keep = dir.parent().unwrap().join(format!("{}.saved", s.name));
    assert!(!keep.try_exists()?);
    fs::rename(dir.join(CATALOG), &keep)?;
    let mut stopped = false;
    let failed = recover_with(&s.name, |phase| {
        if phase == Barrier::Initializing {
            stopped = true;
            anyhow::bail!("simulated stop before header commit");
        }
        Ok(())
    });
    assert!(stopped && failed.is_err() && !dir.join(CATALOG).try_exists()?);
    assert!(open(&s.name).is_err());
    let repaired = recover(&s.name)?;
    assert_eq!(repaired.publications, 1);
    assert_eq!(repaired.epoch, 2);
    assert_eq!(open(&s.name)?, repaired);
    assert_eq!(advance(&repaired)?.cursor, 10);
    Ok(())
}

#[test]
fn a_recovery_limit_never_consumes_the_last_mandatory_observer_slot() -> Result<()> {
    let (identity, plan) = Identity::build("test", "manual", "a".repeat(64))?;
    let mut h = Replay::new(identity, plan)?;
    for _ in 0..128 {
        h.transact(Event::Restore {
            from: h.state.epoch,
        })?;
    }
    assert!(
        h.transact(Event::Restore {
            from: h.state.epoch
        })
        .is_err()
    );
    assert_eq!(h.steps.len(), 128);
    for i in 0..256 {
        let mut change = Request::new(Operation::Takeover);
        change.epoch = h.state.epoch;
        h.transact(Event::Attempt { command: change })?;
        let mut q = Request::new(Operation::Cover { through: 2 * i + 1 });
        q.epoch = h.state.epoch;
        h.transact(Event::Attempt { command: q })?;
    }
    assert_eq!(
        (h.steps.len(), h.state.position, h.state.covered),
        (640, 512, 512)
    );
    Ok(())
}

#[test]
fn invalid_pilot_parameters_do_not_claim_the_exercise_id() -> Result<()> {
    for action in ["prepare", "arm"] {
        let name = id();
        assert!(drill(&name, "fast", 7, true, action, |_| Ok(())).is_err());
        assert!(drill(&name, "other", 8, true, action, |_| Ok(())).is_err());
        assert_eq!(
            drill(&name, "fast", 8, true, action, |_| Ok(()))?.accepted,
            3758
        );
    }
    Ok(())
}

#[test]
fn interrupted_second_restore_never_reuses_the_first_fence() -> Result<()> {
    let s = create(&id(), "manual")?;
    let dir = test_dir(&s.name)?;
    assert!(dir.starts_with(std::env::temp_dir()));
    let old = successor::request("old", "orders", "unchanged", "membership", None)?;
    let mut read = Request::new(Operation::Read { root: Root::Old });
    page(&s.name, &read, &old)?;
    let rollback = || -> Result<()> {
        let db = rusqlite::Connection::open(dir.join(CATALOG))?;
        assert_eq!(db.execute("UPDATE origin SET tick=10 WHERE id=1", [])?, 1);
        Ok(())
    };
    rollback()?;
    let first = recover(&s.name)?;
    assert_eq!(first.epoch, 2);
    read.epoch = 2;
    read.earliest = 21;
    read.latest = 21;
    page(&s.name, &read, &old)?;
    rollback()?;
    {
        // Fail between the two logical writes inside reserve_recovery.
        // Neither the marker nor the reservation may survive alone.
        let db = rusqlite::Connection::open(dir.join(OBSERVER))?;
        db.execute_batch("CREATE TRIGGER fail_fence BEFORE INSERT ON events BEGIN SELECT RAISE(ABORT,'stop'); END;")?;
        assert!(recover(&s.name).is_err());
        let marker: (i64, i64) = db.query_row(
            "SELECT recovering,(SELECT count(*) FROM events) FROM origin",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(marker, (0, 1));
        db.execute_batch("DROP TRIGGER fail_fence;")?;
    }
    let mut reached = false;
    assert!(
        recover_with(&s.name, |barrier| {
            if barrier == Barrier::Reserved {
                reached = true;
                anyhow::bail!("stop after reservation")
            }
            Ok(())
        })
        .is_err()
    );
    assert!(reached && open(&s.name).is_err());
    let repaired = recover(&s.name)?;
    assert_eq!(repaired.epoch, 3);
    assert_ne!(repaired.revision, first.revision);
    assert_eq!(Room::load(&s.name, false)?.primary.clock()?, 21);
    assert!(submit(&s.name, &first.revision, read.clone()).is_err());
    assert_eq!(submit(&s.name, &repaired.revision, read)?.code, "fenced");
    assert_eq!(open(&s.name)?, repaired);
    Ok(())
}

// Seed a real, covered manual prefix without replaying the entire journal for every pair.
fn r4_covered_room(position: u64) -> Result<Snapshot> {
    let s = create(&id(), "manual")?;
    let mut room = Room::load(&s.name, true)?;
    let mut items = Vec::new();
    for through in 0..position {
        let action = if through.is_multiple_of(2) {
            Operation::Takeover
        } else {
            Operation::Cover { through }
        };
        let mut command = Request::new(action);
        command.epoch = room.history.state.epoch;
        let (item, change) = room.history.transact(Event::Attempt { command })?;
        assert!(change.changed);
        items.push(item);
    }
    room.primary.write(0, &s.revision, &items)?;
    room.witness.write(0, &s.revision, &items)?;
    drop(room);
    let current = open(&s.name)?;
    assert_eq!((current.position, current.covered), (position, position));
    assert_eq!(current.publications, 0);
    Ok(current)
}

fn r4_submit(s: &Snapshot, action: Operation) -> Result<Change> {
    let mut q = Request::new(action);
    q.epoch = s.epoch;
    q.generation = s.generation;
    submit(&s.name, &s.revision, q)
}

#[test]
fn r4_room_admission() -> Result<()> {
    let s = r4_covered_room(508)?;
    let stage = Operation::Stage {
        parcel: Parcel::Orders,
        root: Root::New,
    };
    let stale = Request::new(stage.clone());
    assert_eq!(submit(&s.name, &s.revision, stale)?.code, "fenced");
    assert_eq!(open(&s.name)?, s);
    let decision = r4_submit(&s, stage)?;
    assert_eq!(decision.grade, Grade::Hold);
    if decision.changed {
        assert_eq!(decision.code, "staged");
        panic!("R4_FV21_ROOM");
    }
    assert_eq!(decision.code, "settlement-space");
    let billing = Operation::Stage {
        parcel: Parcel::Billing,
        root: Root::New,
    };
    let other = r4_submit(&s, billing)?;
    assert!(!other.changed);
    assert_eq!(other.code, "settlement-space");
    assert_eq!(open(&s.name)?, s);
    Ok(())
}

#[test]
fn r4_room_control() -> Result<()> {
    // Ten positions suffice for covered publication with a marker per parcel.
    // A separately admitted delivery needs another six, including its receipt.
    for (start, first, second) in [
        (502, Parcel::Orders, Parcel::Billing),
        (496, Parcel::Billing, Parcel::Orders),
    ] {
        let mut s = r4_covered_room(start)?;
        let root = Root::New;
        let mut work = Vec::new();
        for (parcel, through) in [(first, start + 2), (second, start + 5)] {
            work.push(Operation::Stage { parcel, root });
            work.push(Operation::Accept { parcel, root });
            work.push(Operation::Cover { through });
        }
        work.push(Operation::Approve { root });
        work.push(Operation::Cover { through: start + 7 });
        work.push(Operation::Publish { parent: Root::Old });
        work.push(Operation::Cover { through: start + 9 });
        for op in work {
            assert!(r4_submit(&s, op)?.changed);
            s = open(&s.name)?;
        }
        assert_eq!((s.position, s.covered), (start + 10, start + 10));
        assert_eq!((s.publications, s.starts), (1, 0));
        assert!(s.visible.starts_with("Successor"));
        assert_eq!(r4_submit(&s, Operation::Read { root })?.code, "visible");
        if start == 496 {
            for op in [
                Operation::Claim { number: 42 },
                Operation::Cover { through: 507 },
                Operation::Begin { number: 42 },
                Operation::Cover { through: 509 },
                Operation::Acknowledge { number: 42 },
                Operation::Cover { through: 511 },
            ] {
                assert!(r4_submit(&s, op)?.changed);
                s = open(&s.name)?;
            }
            assert_eq!(s.starts, 1);
            assert_eq!(s.delivery, "Receipt confirmed");
        }
        assert_eq!((s.position, s.covered), (512, 512));
        let receipt = r4_submit(&s, Operation::Receipt { parcel: first })?;
        assert_eq!(receipt.code, "prior-receipt");
        assert!(!receipt.changed);
        assert_eq!(open(&s.name)?, s);
    }
    Ok(())
}
