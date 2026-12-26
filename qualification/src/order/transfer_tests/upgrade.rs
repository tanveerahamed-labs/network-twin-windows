//! Construct the earlier wire shape from public synthetic commands only.
use super::*;

// Feed an ordered prefix through the real replay reducer. Each earlier event
// has full coverage before the next. The role test below also uses actual files.
pub(super) fn append(r: &mut Run, previous: &mut String, cmd: V, current: bool) -> Result<()> {
    let objects = disk::objects(&cmd)?;
    let mut body = json!({"type":"transaction","scope":r.state.scope,"epoch":7,"auth":r.auth,
        "stage_tick":r.auth.tick,"cmd":cmd,"objects":objects,"covered_before":r.tip,
        "covered_hash":previous,"ticket_stamp":EMPTY,"ticket_position":BASE});
    if current {
        body["queue_policy"] = json!(QUEUE_POLICY);
    }
    let record = Log::frame(r.tip, previous, body)?;
    r.state.replay(&record)?;
    r.tip = n(&record, "end")?;
    *previous = s(&record, "marker")?.to_owned();
    Ok(())
}

#[test]
fn a_historical_overtake_can_reopen_but_cannot_repeat() -> Result<()> {
    let mut r = Run::start(0)?;
    let mut previous = r.state.scope.genesis()?;
    for cmd in [
        capacity(0),
        queue("queued", "AB"),
        capacity(1),
        reserve("other", "AB"),
        change("abort", "other"),
    ] {
        append(&mut r, &mut previous, cmd, false)?;
    }
    assert!(!r.state.drained(0));
    r.reject(reserve("new", "AB"), "QUEUE_ORDER");
    append(&mut r, &mut previous, reserve("queued", "AB"), true)?;
    let accept = change("accept", "queued");
    assert_eq!(
        append(&mut r, &mut previous, accept.clone(), false)
            .unwrap_err()
            .to_string(),
        "QUEUE_POLICY"
    );
    append(&mut r, &mut previous, accept, true)?;
    append(&mut r, &mut previous, change("finish", "queued"), true)?;
    assert!(r.state.drained(0));
    Ok(())
}

#[test]
fn an_old_cancel_never_backdates_withdrawal_or_rewrites_an_execution() -> Result<()> {
    let mut r = Run::start(0)?;
    let mut previous = r.state.scope.genesis()?;
    for cmd in [
        reserve("done", "AB"),
        change("accept", "done"),
        reserve("future", "BA"),
        change("accept", "future"),
        capacity(0),
        queue("waiting", "BA"),
        json!({"kind":"cancel"}),
        change("finish", "done"),
    ] {
        append(&mut r, &mut previous, cmd, false)?;
    }
    let before = r.tip;
    let query = |r: &Run, id: &str| {
        r.state
            .transfers
            .query(&json!({"op":"transfer","id":id}), r.tip)
    };
    assert_eq!(query(&r, "waiting")?["transfer"]["outcome"], "waiting");
    assert_eq!(query(&r, "done")?["transfer"]["executions"], 1);
    append(&mut r, &mut previous, change("finish", "future"), true)?;
    assert_eq!(query(&r, "future")?["transfer"]["executions"], 0);
    assert!(!r.state.drained(0));
    append(&mut r, &mut previous, change("abort", "waiting"), true)?;
    let closed = query(&r, "waiting")?;
    assert_eq!(closed["transfer"]["outcome"], "withdrawn");
    let end = n(&closed["transfer"], "terminal_end")?;
    assert!(end > before && end > n(&closed["transfer"], "queued_end")?);
    assert_eq!(query(&r, "done")?["transfer"]["executions"], 1);
    assert!(r.state.drained(0));
    r.reject(change("head", "H1"), "CANCELED");
    Ok(())
}

// The observer checkpoint is the sole pre-upgrade write in this fixture.
// Nothing is released on an unknown outcome or on a changed primary tip.
fn old_ticket(folder: &Path, proof: &V) -> Result<V> {
    env::set_current_dir(folder.join(W))?;
    let (mut log, _, _) = Log::open(W, None, false)?;
    let auth = Auth::from(&json!({"epoch":7}), &log.scope)?;
    let intent = seal(
        json!({"type":"intent","scope":log.scope,"auth":auth,"epoch":7,
        "begin":proof["tip"],"prev":proof["tip_hash"],"cmd":capacity(0),"objects":[],
        "covered_before":proof["covered"],"covered_hash":proof["covered_hash"]}),
        "stamp",
    )?;
    let ticket = observer::make_ticket(&intent, log.end)?;
    let reservation = log.event(json!({"type":"checkpoint-event","action":"reserve",
        "authority_epoch":7,"payload":{"ticket_stamp":ticket["stamp"]}}))?;
    log.append(&reservation)?;
    Ok(ticket)
}

pub(super) fn reopen_old_ticket(parent: &Path) -> Result<()> {
    let path = parent.join("upgrade");
    let folder = path.as_path();
    fs::create_dir(folder)?;
    for role in [P, W] {
        fs::create_dir(folder.join(role))?;
        fs::create_dir(folder.join(role).join("data"))?;
    }
    let mut init = json!({"op":"init","world":"lift","profile":"transfer"});
    let mut proof = request(folder, W, init.clone())?["proof"].clone();
    init["proof"] = proof.clone();
    request(folder, P, init)?;
    let ticket = old_ticket(folder, &proof)?;
    let checkpoint = || request(folder, W, json!({"op":"status"}));
    proof = checkpoint()?["proof"].clone();
    assert_eq!(proof["pending"], ticket["stamp"]);
    let reject = request(
        folder,
        P,
        json!({"op":"commit","epoch":7,"proof":proof,"ticket":ticket}),
    )?;
    assert_eq!(reject["ok"], false);
    assert_eq!(reject["code"], "QUEUE_POLICY");
    assert_eq!(proof, checkpoint()?["proof"]);
    let mut altered = reject["rejection"].clone();
    altered["reason"] = json!("JOURNAL_CHANGED");
    assert_eq!(
        request(folder, W, json!({"op":"reject","rejection":altered}))
            .unwrap_err()
            .to_string(),
        "SEAL_MISMATCH"
    );
    altered.as_object_mut().unwrap().remove("stamp");
    let wrong_reason = seal(altered, "stamp")?;
    assert_eq!(
        request(folder, W, json!({"op":"reject","rejection":wrong_reason}))
            .unwrap_err()
            .to_string(),
        "REJECTION_BINDING"
    );
    assert_eq!(proof, checkpoint()?["proof"]);
    let release = json!({"op":"reject","rejection":reject["rejection"]});
    let update = request(folder, W, release.clone())?;
    assert_eq!(update["code"], "REJECTED_BEFORE_COMMIT");
    proof = checkpoint()?["proof"].clone();
    assert_eq!(proof, update["proof"]);
    assert!(proof["pending"].is_null());
    assert_eq!(proof["tip"], BASE);
    assert!(request(folder, W, release.clone()).is_err());

    // A different old ticket already reached the catalog before shutdown.
    // Recover the record itself instead of issuing a refusal for a committed operation.
    let committed = old_ticket(folder, &proof)?;
    proof = checkpoint()?["proof"].clone();
    env::set_current_dir(folder.join(P))?;
    let record = {
        let (mut log, _, _) = Log::open(P, None, false)?;
        let intent = &committed["intent"];
        let event=log.event(json!({"type":"transaction","scope":log.scope,"epoch":7,
            "auth":intent["auth"],"stage_tick":intent["auth"]["tick"],"cmd":intent["cmd"],"objects":[],
            "covered_before":proof["covered"],"covered_hash":proof["covered_hash"],
            "ticket_stamp":committed["stamp"],"ticket_position":committed["position"]}))?;
        log.append(&event)?;
        event
    };
    let second = json!({"op":"commit","epoch":7,"proof":proof,"ticket":committed});
    assert_eq!(
        request(folder, P, second).unwrap_err().to_string(),
        "RESTORE_REQUIRED"
    );
    assert!(request(folder, W, release).is_err());
    assert_eq!(proof, checkpoint()?["proof"]);
    let observed = request(folder, W, json!({"op":"observe","record":record}))?;
    proof = observed["proof"].clone();
    cover(folder, &mut proof, record)?;
    let q = transaction(folder, &mut proof, queue("after", "AB"))?;
    assert_eq!(q["queue_policy"], QUEUE_POLICY);
    cover(folder, &mut proof, q)?;
    let release = transaction(folder, &mut proof, change("abort", "after"))?;
    assert_eq!(
        request(
            folder,
            P,
            json!({"op":"stage","epoch":7,"proof":proof,"cmd":change("head","H1")})
        )
        .unwrap_err()
        .to_string(),
        "UNSETTLED_WORK"
    );
    cover(folder, &mut proof, release)?;
    let row = request(folder, W, json!({"op":"transfer","id":"after"}))?;
    assert_eq!(row["transfer"]["outcome"], "withdrawn");
    assert_eq!(row["transfer"]["covered"], true);
    Ok(())
}
