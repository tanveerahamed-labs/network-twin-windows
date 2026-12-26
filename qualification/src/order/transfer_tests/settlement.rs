use super::*;

fn branch(run: &Run) -> Run {
    Run {
        state: run.state.clone(),
        auth: run.auth.clone(),
        tip: run.tip,
    }
}

#[test]
fn admission_includes_pending_commit_and_settlement_frames() -> Result<()> {
    let mut r = Run::start(0)?;
    r.step(capacity(0))?;
    r.step(queue("first", "AB"))?;
    r.step(queue("second", "BA"))?;
    // One capacity change can restore both destinations. Each waiter
    // then needs reserve, accept and finish, at three observer writes each.
    assert_eq!(r.state.transfers.settlement_steps(), 7);
    r.step(capacity(1))?;
    assert_eq!(r.state.transfers.settlement_steps(), 6);
    for key in ["first", "second"] {
        let before = r.state.transfers.settlement_steps();
        r.step(reserve(key, if key == "first" { "AB" } else { "BA" }))?;
        assert_eq!(r.state.transfers.settlement_steps(), before - 1);
        r.finish(key)?;
        assert_eq!(r.state.transfers.settlement_steps(), before - 3);
    }
    // At this point three remaining slots can cover one final command
    // but cannot admit another transfer with an unreserved suffix.
    let cmd = reserve("last", "BA");
    let need = observer::transfer_frames(&r.state, &cmd, &r.auth, r.tip, 0)?;
    assert_eq!(need, 16);
    assert!(observer::transfer_frames(&r.state, &cmd, &r.auth, r.tip, 1)? > need);
    assert!(r.state.drained(0));
    r.step(cmd)?;
    // Account for the first triple, an expiry refusal and one recovery
    // cycle, then confirm both settlement steps and a publication fit.
    let left = need - 3 - 2 - 2;
    let accept = change("accept", "last");
    assert_eq!(
        observer::transfer_frames(&r.state, &accept, &r.auth, r.tip, 0)?,
        left - 3
    );
    r.step(accept)?;
    let finish = change("finish", "last");
    assert_eq!(
        observer::transfer_frames(&r.state, &finish, &r.auth, r.tip, 0)?,
        left - 6
    );
    r.step(finish)?;
    assert_eq!(
        observer::transfer_frames(&r.state, &change("head", "H1"), &r.auth, r.tip, 0)?,
        3
    );
    Ok(())
}

#[test]
fn every_table_occupancy_preserves_admitted_work() -> Result<()> {
    let mut schedules = 0;
    // One incremental prefix of retired winners for each capacity. Fork it
    // before admitting the live owners. A failed queue is not an admission.
    for slots in [1, 2] {
        let mut prefix = Run::start(0)?;
        prefix.step(capacity(slots))?;
        for total in slots..=128 {
            for lane in ["AB", "BA"] {
                let mut full = branch(&prefix);
                for index in 0..slots {
                    full.step(reserve(&format!("live-{index}"), lane))?;
                }
                let waiting = queue("waiting", lane);
                if total == 128 {
                    full.reject(waiting, "RESERVATION_LIMIT");
                    assert_eq!(full.state.transfers.accounting(0)["queued"], json!({}));
                } else {
                    full.step(waiting)?;
                    assert_eq!(full.state.transfers.accounting(0)["queued"]["waiting"], 1);
                }
                for contender in [false, true] {
                    let mut run = branch(&full);
                    let head = change("head", "H1");
                    run.reject(head.clone(), "UNSETTLED_WORK");
                    for index in 0..slots {
                        run.step(change("abort", &format!("live-{index}")))?;
                    }
                    if contender {
                        run.reject(
                            reserve("later", lane),
                            if total >= 127 {
                                "RESERVATION_LIMIT"
                            } else {
                                "QUEUE_ORDER"
                            },
                        );
                    }
                    if total < 128 {
                        run.reject(head.clone(), "UNSETTLED_WORK");
                        run.step(reserve("waiting", lane))?;
                        run.finish("waiting")?;
                    }
                    if contender && total < 127 {
                        run.step(reserve("later", lane))?;
                        run.step(change("abort", "later"))?;
                    }
                    let ledger = run.state.transfers.accounting(0);
                    assert_eq!(ledger["queued"], json!({}));
                    for field in ["children", "sources", "arrivals"] {
                        assert_eq!(ledger[field], json!([]));
                    }
                    let n =
                        total + usize::from(total < 128) + usize::from(contender && total < 127);
                    assert_eq!(ledger["transfers"], n);
                    assert!(run.state.drained(0));
                    assert!(!run.state.drained(1));
                    run.step(head)?;
                    schedules += 1;
                }
            }
            if total < 128 {
                let id = format!("past-{total}");
                prefix.step(reserve(&id, "BA"))?;
                prefix.step(change("abort", &id))?;
            }
        }
    }
    assert_eq!(schedules, 1020);
    Ok(())
}

#[test]
fn release_of_an_unreserved_wait_is_explicit_and_idempotent() -> Result<()> {
    let mut r = Run::start(0)?;
    r.step(capacity(0))?;
    r.step(queue("closed", "AB"))?;
    r.step(queue("next", "AB"))?;
    let retire = change("abort", "closed");
    r.step(retire.clone())?;
    let read = json!({"op":"transfer","id":"closed"});
    let at = r.state.transfers.query(&read, r.tip)?;
    assert_eq!(at["transfer"]["outcome"], "withdrawn");
    assert_eq!(at["transfer"]["direction"], "AB");
    assert_eq!(at["transfer"]["executions"], 0);
    assert_eq!(at["transfer"]["covered"], true);
    assert_eq!(
        r.state.transfers.query(&read, r.tip - 1)?["transfer"]["covered"],
        false
    );
    assert_eq!(
        r.state.existing(&retire, &r.auth, r.tip, &[])?.unwrap()["transfer"],
        at["transfer"]
    );
    r.step(capacity(1))?;
    r.reject(reserve("closed", "AB"), "WAIT_TERMINAL");
    r.step(reserve("next", "AB"))?;
    r.finish("next")?;
    assert!(r.state.drained(0));
    Ok(())
}

#[test]
fn covered_credit_can_still_be_lent_only_once() -> Result<()> {
    let mut r = Run::start(0)?;
    r.step(reserve("up", "AB"))?;
    r.step(change("accept", "up"))?;
    let loan = |id: &str| {
        let mut next = reserve(id, "BA");
        next["parent"] = json!("up");
        next["job"] = json!("j-up");
        next["source"] = json!("k-up");
        next
    };
    let first = loan("down");
    assert_eq!(
        r.state
            .apply(&first, &r.auth, r.tip + 1, EMPTY, r.tip - 1)
            .unwrap_err()
            .to_string(),
        "LOAN_BINDING"
    );
    r.step(first)?;
    r.reject(loan("another"), "IDENTITY_COLLISION");
    r.finish("down")?;
    assert!(r.state.drained(0));
    Ok(())
}

#[test]
fn already_accepted_legacy_wait_can_be_settled_without_erasing_history() -> Result<()> {
    let mut r = Run::start(0)?;
    let mut previous = r.state.scope.genesis()?;
    for index in 0..128 {
        let key = format!("settled-{index}");
        upgrade::append(&mut r, &mut previous, reserve(&key, "AB"), false)?;
        upgrade::append(&mut r, &mut previous, change("abort", &key), false)?;
    }
    upgrade::append(&mut r, &mut previous, capacity(0), false)?;
    upgrade::append(&mut r, &mut previous, queue("old-wait", "BA"), false)?;
    let queued = r.tip;
    let open = r
        .state
        .transfers
        .query(&json!({"op":"transfer","id":"old-wait"}), r.tip)?;
    assert_eq!(open["transfer"]["outcome"], "waiting");
    assert_eq!(open["transfer"]["queued_end"], queued);
    r.step(capacity(1))?;
    r.reject(change("head", "H1"), "UNSETTLED_WORK");
    r.reject(reserve("old-wait", "BA"), "RESERVATION_LIMIT");
    r.step(change("abort", "old-wait"))?;
    let row = r
        .state
        .transfers
        .query(&json!({"op":"transfer","id":"old-wait"}), r.tip)?;
    assert_eq!(row["transfer"]["outcome"], "withdrawn");
    assert_eq!(row["transfer"]["direction"], "BA");
    assert!(n(&row["transfer"], "terminal_end")? > queued);
    assert_eq!(r.state.transfers.accounting(0)["transfers"], 128);
    assert!(r.state.drained(0));
    r.step(change("head", "H1"))
}

#[test]
fn waiting_limits_and_retired_ids_remain_bounded() -> Result<()> {
    let mut r = Run::start(0)?;
    r.step(capacity(0))?;
    for i in 0..8 {
        r.step(queue(&format!("lane-{i}"), "AB"))?;
    }
    r.reject(queue("overflow", "BA"), "SCHEDULER_LIMIT");
    let first = queue("lane-0", "AB");
    r.step(first.clone())?;
    r.step(first.clone())?;
    r.reject(first, "SCHEDULER_INCOMPLETE");
    for i in 0..128 {
        let id = format!("lane-{i}");
        if i >= 8 {
            r.step(queue(&id, "AB"))?;
        }
        r.step(change("abort", &id))?;
    }
    let a = r.state.transfers.accounting(0);
    assert_eq!(a["remaining_ids"], 0);
    assert_eq!(a["withdrawn"].as_array().unwrap().len(), 128);
    assert_eq!(a["transfers"], 0);
    r.reject(queue("next", "AB"), "RESERVATION_LIMIT");
    assert!(r.state.drained(0));
    Ok(())
}

fn legacy_prefix(rows: usize, capacity_commands: usize) -> Result<(Run, String)> {
    let mut run = Run::start(0)?;
    let mut history = run.state.scope.genesis()?;
    for i in 0..rows {
        let id = format!("freight-{i}");
        upgrade::append(&mut run, &mut history, reserve(&id, "BA"), false)?;
        upgrade::append(&mut run, &mut history, change("abort", &id), false)?;
    }
    for _ in 0..capacity_commands {
        upgrade::append(&mut run, &mut history, capacity(0), false)?;
    }
    Ok((run, history))
}

#[test]
fn terminal_only_legacy_waits_fit_the_remaining_observer_journal() -> Result<()> {
    for (rows, padding, canceled, mut free) in [(0, 2725, true, 8usize), (128, 2469, false, 11)] {
        let (mut run, mut history) = legacy_prefix(rows, padding)?;
        for direction in ["AB", "BA"] {
            upgrade::append(&mut run, &mut history, queue(direction, direction), false)?;
        }
        if canceled {
            upgrade::append(&mut run, &mut history, json!({"kind":"cancel"}), false)?;
        }
        let commands = 2 * rows + padding + 2 + usize::from(canceled);
        assert_eq!(3 * commands + free, 8192);
        assert_eq!(run.state.transfers.settlement_steps(), 2);
        for (key, required) in [("AB", 6), ("BA", 3)] {
            assert!(!run.state.drained(0));
            run.reject(
                change("head", "H1"),
                if canceled {
                    "CANCELED"
                } else {
                    "UNSETTLED_WORK"
                },
            );
            let cmd = change("abort", key);
            let need = observer::transfer_frames(&run.state, &cmd, &run.auth, run.tip, 0)?;
            assert_eq!(need, required);
            assert!(need <= free);
            upgrade::append(&mut run, &mut history, cmd, true)?;
            free -= 3;
            let receipt = run
                .state
                .transfers
                .query(&json!({"op":"transfer","id":key}), run.tip)?;
            assert_eq!(receipt["transfer"]["outcome"], "withdrawn");
            assert_eq!(receipt["transfer"]["executions"], 0);
            assert!(
                n(&receipt["transfer"], "queued_end")? < n(&receipt["transfer"], "terminal_end")?
            );
        }
        assert!(run.state.drained(0));
        assert_eq!(run.state.transfers.accounting(0)["transfers"], rows);
        if canceled {
            run.reject(change("head", "H1"), "CANCELED");
        } else {
            let head = change("head", "H1");
            assert_eq!(
                observer::transfer_frames(&run.state, &head, &run.auth, run.tip, 0)?,
                3
            );
            upgrade::append(&mut run, &mut history, head, true)?;
            free -= 3;
        }
        assert_eq!(free, 2);
    }
    Ok(())
}

#[test]
fn two_legacy_lanes_cannot_spend_the_same_last_identity() -> Result<()> {
    let (mut run, mut history) = legacy_prefix(127, 1)?;
    for key in ["AB", "BA"] {
        upgrade::append(&mut run, &mut history, queue(key, key), false)?;
    }
    assert_eq!(run.state.transfers.settlement_steps(), 5);
    let mut first_withdraws = branch(&run);
    first_withdraws.step(change("abort", "AB"))?;
    assert_eq!(first_withdraws.state.transfers.settlement_steps(), 1);
    first_withdraws.step(capacity(2))?;
    first_withdraws.reject(reserve("BA", "BA"), "RESERVATION_LIMIT");
    first_withdraws.step(change("abort", "BA"))?;
    assert!(first_withdraws.state.drained(0));
    run.step(capacity(1))?;
    assert_eq!(run.state.transfers.settlement_steps(), 4);
    run.step(reserve("BA", "BA"))?;
    run.finish("BA")?;
    run.reject(reserve("AB", "AB"), "RESERVATION_LIMIT");
    run.step(change("abort", "AB"))?;
    assert!(run.state.drained(0));
    Ok(())
}

#[test]
fn a_permanent_alias_blocks_only_its_fifo_prefix() -> Result<()> {
    let (base, history) = legacy_prefix(127, 1)?;
    for (first, second, cost) in [("j-freight-0", "next", 2), ("next", "j-freight-0", 5)] {
        let mut run = branch(&base);
        let mut prev = history.clone();
        for id in [first, second] {
            upgrade::append(&mut run, &mut prev, queue(id, "AB"), false)?;
        }
        assert_eq!(run.state.transfers.settlement_steps(), cost);
        run.step(capacity(1))?;
        run.reject(reserve(second, "AB"), "QUEUE_ORDER");
        if first == "next" {
            run.step(reserve(first, "AB"))?;
            run.finish(first)?;
        } else {
            run.reject(reserve(first, "AB"), "IDENTITY_COLLISION");
            run.step(change("abort", first))?;
        }
        run.reject(reserve(second, "AB"), "RESERVATION_LIMIT");
        run.step(change("abort", second))?;
        assert!(run.state.drained(0));
    }
    let (mut run, mut prev) = legacy_prefix(126, 1)?;
    for (id, dir) in [
        ("j-freight-0", "AB"),
        ("east", "AB"),
        ("k-freight-1", "BA"),
        ("west", "BA"),
    ] {
        upgrade::append(&mut run, &mut prev, queue(id, dir), false)?;
    }
    assert_eq!(run.state.transfers.settlement_steps(), 7);
    Ok(())
}

#[test]
fn canceled_owners_need_only_abort_credit() -> Result<()> {
    let mut run = Run::start(0)?;
    run.step(reserve("east", "AB"))?;
    run.step(reserve("west", "BA"))?;
    assert_eq!(run.state.transfers.settlement_steps(), 4);
    run.step(change("cancel_job", "east"))?;
    assert_eq!(run.state.transfers.settlement_steps(), 3);
    run.step(json!({"kind":"cancel"}))?;
    assert_eq!(run.state.transfers.settlement_steps(), 2);
    for key in ["east", "west"] {
        run.step(change("abort", key))?;
    }
    assert!(run.state.drained(0));
    Ok(())
}

#[test]
fn explicit_retirement_does_not_require_room_for_new_work() -> Result<()> {
    let (mut run, mut history) = legacy_prefix(0, 2726)?;
    for key in ["early", "later"] {
        upgrade::append(&mut run, &mut history, queue(key, "AB"), false)?;
    }
    let free = 8192 - 3 * 2728;
    assert_eq!(run.state.transfers.settlement_steps(), 7);
    let cancel = json!({"kind":"cancel"});
    assert_eq!(
        observer::transfer_frames(&run.state, &cancel, &run.auth, run.tip, 0)?,
        3
    );
    let mut stopped = branch(&run);
    stopped.step(cancel)?;
    assert!(stopped.state.drained(0));
    assert_eq!(
        stopped.state.transfers.accounting(0)["withdrawn"],
        json!(["early", "later"])
    );
    stopped.reject(change("head", "H1"), "CANCELED");
    // Restoring capacity for a full service path cannot fit. Two explicit
    // withdrawals still fit. Neither request silently retires the other.
    assert!(observer::transfer_frames(&run.state, &capacity(1), &run.auth, run.tip, 0)? > free);
    for (key, need) in [("early", 6), ("later", 3)] {
        let abort = change("abort", key);
        assert_eq!(
            observer::transfer_frames(&run.state, &abort, &run.auth, run.tip, 0)?,
            need
        );
        upgrade::append(&mut run, &mut history, abort, true)?;
        assert_eq!(run.state.drained(0), key == "later");
    }
    assert_eq!(
        run.state.transfers.accounting(0)["withdrawn"],
        json!(["early", "later"])
    );
    Ok(())
}
