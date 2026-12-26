//! Public synthetic transfers through the production reducer and durable role protocol.
use super::*;
use std::env;
use std::fs;
use std::path::Path;
use std::process::Command;

mod settlement;
mod upgrade;

fn reserve(key: &str, lane: &str) -> V {
    json!({"kind":"reserve", "id":key,"direction":lane,
        "job":format!("j-{key}"),"source":format!("s-{key}"),"arrival":format!("a-{key}"),
        "child":format!("c-{key}"),"credit":format!("k-{key}")})
}

fn queue(key: &str, lane: &str) -> V {
    json!({"kind":"queue","id":key,"direction":lane})
}

fn capacity(slots: usize) -> V {
    json!({"kind":"capacity","a":slots,"b":slots})
}

fn change(kind: &str, key: &str) -> V {
    json!({"kind":kind,"id":key})
}

struct Run {
    state: State,
    auth: Auth,
    tip: u64,
}

impl Run {
    fn start(prior: usize) -> Result<Self> {
        let scope = Scope::new("freight", "transfer")?;
        let mut r = Self {
            state: State::new(&scope),
            auth: Auth::from(&json!({"epoch":7}), &scope)?,
            tip: BASE,
        };
        for index in 0..prior {
            let id = format!("old-{index}");
            r.step(reserve(&id, "AB"))?;
            r.step(change("abort", &id))?;
        }
        Ok(r)
    }

    fn step(&mut self, cmd: V) -> Result<()> {
        self.state
            .apply(&cmd, &self.auth, self.tip + 1, EMPTY, self.tip)?;
        self.tip += 1;
        Ok(())
    }

    fn reject(&mut self, cmd: V, code: &str) {
        let before = self.state.transfers.accounting(0);
        assert_eq!(
            self.step(cmd.clone()).unwrap_err().to_string(),
            code,
            "{cmd}"
        );
        assert_eq!(self.state.transfers.accounting(0), before);
    }

    fn finish(&mut self, key: &str) -> Result<()> {
        self.step(change("accept", key))?;
        let done = change("finish", key);
        self.step(done.clone())?;
        let retry = self
            .state
            .existing(&done, &self.auth, self.tip, &[])?
            .unwrap();
        assert_eq!(retry["code"], "EXISTING");
        assert_eq!(retry["transfer"]["executions"], 1);
        assert_eq!(retry["transfer"]["covered"], true);
        let race = self
            .state
            .existing(&change("abort", key), &self.auth, self.tip, &[])?
            .unwrap();
        assert_eq!(race["transfer"], retry["transfer"]);
        Ok(())
    }
}

#[test]
fn full_table_refuses_an_unserviceable_wait_before_acknowledgment() -> Result<()> {
    let mut r = Run::start(128)?;
    r.step(capacity(0))?;
    for lane in ["AB", "BA"] {
        r.reject(queue("overflow", lane), "RESERVATION_LIMIT");
    }
    let previous = r
        .state
        .existing(&reserve("old-0", "AB"), &r.auth, r.tip, &[])?
        .unwrap();
    assert_eq!(previous["transfer"]["outcome"], "aborted");
    assert_eq!(previous["transfer"]["executions"], 0);
    assert!(r.state.drained(0));
    r.step(change("head", "H1"))
}

#[test]
fn an_acknowledged_wait_owns_the_last_row_across_lanes() -> Result<()> {
    for (lane, other) in [("AB", "BA"), ("BA", "AB")] {
        let mut r = Run::start(127)?;
        r.step(capacity(0))?;
        r.step(queue("early", lane))?;
        r.step(queue("early", lane))?;
        r.reject(queue("late", other), "RESERVATION_LIMIT");
        r.step(capacity(2))?;
        r.reject(reserve("late", other), "RESERVATION_LIMIT");
        r.reject(change("head", "H1"), "UNSETTLED_WORK");
        r.step(reserve("early", lane))?;
        r.finish("early")?;
        assert_eq!(r.state.transfers.accounting(0)["transfers"], 128);
        assert!(r.state.drained(0));
        r.step(change("head", "H1"))?;
    }
    Ok(())
}

#[test]
fn opposed_lanes_make_progress_in_admission_order() -> Result<()> {
    for slots in [1, 2] {
        let mut r = Run::start(0)?;
        r.step(capacity(slots))?;
        for lane in ["BA", "AB"] {
            for i in 0..slots {
                r.step(reserve(&format!("{lane}-{i}"), lane))?;
            }
            for key in ["z", "a", "z"] {
                r.step(queue(&format!("{lane}-{key}"), lane))?
            }
        }
        for lane in ["AB", "BA"] {
            let older = format!("{lane}-z");
            let younger = format!("{lane}-a");
            r.step(change("abort", &format!("{lane}-0")))?;
            r.reject(reserve(&younger, lane), "QUEUE_ORDER");
            r.reject(reserve("new", lane), "QUEUE_ORDER");
            r.step(reserve(&older, lane))?;
            r.finish(&older)?;
            r.step(reserve(&younger, lane))?;
            r.finish(&younger)?;
            if slots == 2 {
                r.step(change("abort", &format!("{lane}-1")))?
            }
        }
        assert!(r.state.drained(0));
        assert_eq!(
            r.state.transfers.accounting(0)["ordinary"],
            json!({"A":0,"B":0})
        );
    }
    Ok(())
}

#[test]
fn admission_never_steals_a_transfer_identity() -> Result<()> {
    let mut r = Run::start(0)?;
    r.step(json!({"kind":"capacity","a":1,"b":0}))?;
    r.step(queue("east", "AB"))?;
    let mut colliding = reserve("west", "BA");
    colliding["credit"] = json!("east");
    r.reject(colliding, "IDENTITY_COLLISION");
    r.step(reserve("west", "BA"))?;
    r.reject(queue("c-west", "BA"), "IDENTITY_COLLISION");
    r.finish("west")?;
    r.step(capacity(1))?;
    r.step(reserve("east", "AB"))?;
    r.finish("east")?;
    assert!(r.state.drained(0));
    Ok(())
}

#[test]
fn cancellation_settles_waiters_without_executing_children() -> Result<()> {
    let mut r = Run::start(0)?;
    r.step(capacity(1))?;
    r.step(reserve("child", "BA"))?;
    r.step(change("accept", "child"))?;
    r.step(reserve("owner", "AB"))?;
    r.step(queue("wait", "AB"))?;
    r.step(json!({"kind":"cancel"}))?;
    r.reject(reserve("wait", "AB"), "CANCELED");
    r.reject(change("accept", "owner"), "CANCELED");
    assert!(!r.state.drained(0));
    r.step(change("abort", "owner"))?;
    r.step(change("finish", "child"))?;
    let done = r
        .state
        .transfers
        .query(&json!({"op":"transfer","id":"child"}), r.tip)?;
    assert_eq!(done["transfer"]["executions"], 0);
    assert_eq!(done["transfer"]["child_state"], "canceled");
    assert_eq!(r.state.transfers.accounting(0)["queued"], json!({}));
    assert!(r.state.drained(0));
    r.reject(change("head", "H1"), "CANCELED");
    Ok(())
}

// Keep current-directory changes inside one dedicated test process. Reopen and
// validate both journals on each call, including the cuts around lost replies.
fn request(folder: &Path, role: &str, q: V) -> Result<V> {
    env::set_current_dir(folder.join(role))?;
    let mut machine = Role::start(role, &q)?;
    machine.step(&q)
}

fn transaction(folder: &Path, proof: &mut V, cmd: V) -> Result<V> {
    let stage = request(
        folder,
        P,
        json!({"op":"stage","proof":proof,"epoch":7,"cmd":cmd}),
    )?;
    assert_eq!(stage["code"], "STAGED");
    let ticket = request(folder, W, json!({"op":"reserve","intent":stage["intent"]}))?;
    assert_eq!(ticket["code"], "RESERVED");
    let commit = request(
        folder,
        P,
        json!({"op":"commit","ticket":ticket["ticket"],"proof":ticket["proof"],"epoch":7}),
    )?;
    assert_eq!(commit["code"], "COMMITTED");
    let export = request(folder, P, json!({"op":"export","begin":proof["tip"]}))?;
    assert_eq!(export["record"], commit["record"]);
    let seen = request(folder, W, json!({"op":"observe","record":export["record"]}))?;
    *proof = seen["proof"].clone();
    Ok(export["record"].clone())
}
fn cover(folder: &Path, proof: &mut V, record: V) -> Result<()> {
    let response = request(folder, W, json!({"op":"cover","record":record,"epoch":7}))?;
    assert_eq!(response["code"], "COVERED");
    *proof = response["proof"].clone();
    assert_eq!(*proof, request(folder, W, json!({"op":"status"}))?["proof"]);
    Ok(())
}

fn interrupted(folder: &Path) -> Result<()> {
    for role in [P, W] {
        fs::create_dir(folder.join(role))?;
        fs::create_dir(folder.join(role).join("data"))?;
    }
    let mut init = json!({"op":"init","world":"harbor","profile":"transfer"});
    let mut proof = request(folder, W, init.clone())?["proof"].clone();
    init["proof"] = proof.clone();
    request(folder, P, init)?;
    let head = change("head", "H1");
    let admit = |proof: &V, cmd: V| {
        request(
            folder,
            P,
            json!({"op":"stage","cmd":cmd,"epoch":7,"proof":proof}),
        )
    };
    for cmd in [capacity(0), queue("prior", "BA"), capacity(1)] {
        let event = transaction(folder, &mut proof, cmd)?;
        cover(folder, &mut proof, event)?;
    }
    assert_eq!(
        admit(&proof, head.clone()).unwrap_err().to_string(),
        "UNSETTLED_WORK"
    );
    assert_eq!(
        admit(&proof, reserve("later", "BA"))
            .unwrap_err()
            .to_string(),
        "QUEUE_ORDER"
    );
    for cmd in [
        reserve("prior", "BA"),
        change("accept", "prior"),
        change("finish", "prior"),
    ] {
        let event = transaction(folder, &mut proof, cmd.clone())?;
        assert_eq!(
            admit(&proof, head.clone()).unwrap_err().to_string(),
            "UNSETTLED_WORK"
        );
        if cmd["kind"] == "accept" {
            assert_eq!(
                admit(&proof, change("finish", "prior"))
                    .unwrap_err()
                    .to_string(),
                "CHILD_INELIGIBLE"
            );
        }
        cover(folder, &mut proof, event)?;
        assert_eq!(admit(&proof, cmd)?["code"], "EXISTING");
    }
    let visible = |p: &V| {
        request(
            folder,
            P,
            json!({"op":"read","id":"H1","epoch":7,"proof":p}),
        )
    };
    let publication = transaction(folder, &mut proof, head)?;
    assert_eq!(visible(&proof)?["root"], "H0");
    cover(folder, &mut proof, publication)?;
    assert_eq!(visible(&proof)?["root"], "H1");
    let row = request(folder, W, json!({"op":"transfer","id":"prior"}))?;
    assert_eq!(row["transfer"]["executions"], 1);
    assert_eq!(row["transfer"]["child_state"], "complete");
    for cmd in [capacity(0), queue("north", "AB"), queue("south", "BA")] {
        let entry = transaction(folder, &mut proof, cmd)?;
        cover(folder, &mut proof, entry)?;
    }
    let canceled = transaction(folder, &mut proof, json!({"kind":"cancel"}))?;
    let before = request(
        folder,
        P,
        json!({"op":"transfer","epoch":7,"proof":proof,"id":"south"}),
    )?;
    assert_eq!(before["transfer"]["covered"], false);
    assert_eq!(before["transfer"]["outcome"], "withdrawn");
    cover(folder, &mut proof, canceled.clone())?;
    for (id, direction) in [("north", "AB"), ("south", "BA")] {
        let primary = request(
            folder,
            P,
            json!({"op":"transfer","epoch":7,"proof":proof,"id":id}),
        )?;
        let observer = request(folder, W, json!({"op":"transfer","id":id}))?;
        assert_eq!(primary, observer);
        let receipt = &primary["transfer"];
        assert_eq!(receipt["id"], id);
        assert_eq!(receipt["direction"], direction);
        assert_eq!(receipt["covered"], true);
        assert_eq!(receipt["terminal_marker"], canceled["marker"]);
        assert_eq!(receipt["outcome"], "withdrawn");
        assert_eq!(receipt["executions"], 0);
        assert_eq!(admit(&proof, change("abort", id))?["transfer"], *receipt);
    }
    let finish = request(folder, P, json!({"op":"drain","epoch":7,"proof":proof}))?;
    assert_eq!(finish["drained"], true);
    let earlier = request(folder, W, json!({"op":"transfer","id":"prior"}))?;
    assert_eq!(row, earlier);
    assert_eq!(
        admit(&proof, change("head", "H2")).unwrap_err().to_string(),
        "CANCELED"
    );
    Ok(())
}

#[test]
fn reopened_journals_preserve_queue_order_and_coverage() -> Result<()> {
    const CHILD: &str = "TWIN_TRANSFER_TEST_CHILD";
    if let Some(path) = env::var_os(CHILD) {
        let folder = Path::new(&path);
        ensure!(env::current_dir()? == folder, "test root");
        interrupted(folder)?;
        upgrade::reopen_old_ticket(folder)?;
        fs::write(folder.join("completed"), b"covered")?;
        return Ok(());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let folder = env::temp_dir().join(format!("nt-transfer-{}-{stamp}", std::process::id()));
    fs::create_dir(&folder)?;
    let child = Command::new(env::current_exe()?)
        .args([
            "--exact",
            "order::transfer_tests::reopened_journals_preserve_queue_order_and_coverage",
            "--test-threads=1",
        ])
        .current_dir(&folder)
        .env(CHILD, &folder)
        .output()?;
    ensure!(
        child.status.success(),
        "journal subprocess: {} {}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    ensure!(
        fs::read(folder.join("completed"))? == b"covered",
        "interrupted journal check"
    );
    Ok(())
}
