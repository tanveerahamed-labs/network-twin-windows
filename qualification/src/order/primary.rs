//! The writer never treats local history alone as independent permission.
use super::*;

/// These are exclusive execution deadlines. Accounting and historic status
/// remain subject to the current grant without inheriting a worker lease.
fn expiry(
    profile: &str,
    kind: &str,
    tick: u64,
    grant_until: u64,
    lease_until: u64,
) -> Option<&'static str> {
    if tick >= grant_until {
        return Some("GRANT_EXPIRED");
    }
    let fixed = match (profile, kind) {
        ("file", "assign" | "consume") => 151,
        ("transfer", "queue" | "reserve" | "accept") => 160,
        _ => u64::MAX,
    };
    let executed = matches!(
        kind,
        "head"
            | "claim"
            | "emit"
            | "assign"
            | "consume"
            | "slot"
            | "work"
            | "outbound"
            | "reserve"
            | "accept"
            | "queue"
            | "pin"
            | "renew"
    );
    (executed && tick >= fixed.min(lease_until)).then_some("LEASE_EXPIRED")
}

/// This function only classifies a refusal from prospective in-memory replay.
/// The staged guards and immutable ticket have already been re-checked. Never
/// wrap a disk operation or a possibly completed append with this classifier.
fn replay_expiry(
    cmd: &V,
    history: &[V],
    stage_tick: u64,
    tick: u64,
    failure: &anyhow::Error,
) -> Result<Option<&'static str>> {
    if tick <= stage_tick {
        return Ok(None);
    }
    match (s(cmd, "kind")?, failure.to_string().as_str()) {
        ("renew", "PIN_EXPIRED_OR_STALE") => Ok(Some("LEASE_EXPIRED")),
        ("emit", "CLAIM_EXPIRED") => {
            let claim = history
                .iter()
                .rev()
                .find(|r| r["cmd"]["kind"] == "claim" && r["cmd"]["id"] == cmd["id"])
                .context("NO_CLAIM")?;
            let original: Auth =
                serde_json::from_value(claim["auth"].clone()).context("BAD_AUTH")?;
            Ok(expiry(
                "team",
                "emit",
                tick,
                original.grant_until,
                original.lease_until,
            ))
        }
        _ => Ok(None),
    }
}

fn before_append_refusal(proof: &V, ticket: &V, tick: u64, code: &str) -> Result<V> {
    let kind = match code {
        "GRANT_EXPIRED" | "LEASE_EXPIRED" => "expiry-rejection",
        "REPAIR_PENDING" | "REPAIR_REQUIRED" => "repair-rejection",
        "QUEUE_POLICY" => "queue-upgrade-rejection",
        _ => bail!("UNKNOWN_REFUSAL"),
    };
    let mut receipt = json!({"type":kind,"scope":proof["scope"],"ticket_stamp":ticket["stamp"],
         "proof_stamp":proof["stamp"],"epoch":proof["epoch"],"reason":code,"tick":tick,
         "tip":proof["tip"],"tip_hash":proof["tip_hash"]});
    if code == "QUEUE_POLICY" {
        receipt["legacy_ticket"] = ticket.clone();
    }
    let rejection = seal(receipt, "stamp")?;
    Ok(json!({"ok":false,"code":code,"rejection":rejection}))
}

pub(super) struct Primary {
    log: Log,
    state: State,
    records: Vec<V>,
}
impl Primary {
    pub fn load(log: Log, records: Vec<V>) -> Result<Self> {
        let mut state = State::new(&log.scope);
        for (i, r) in records.iter().enumerate() {
            ensure!(
                r["covered_hash"]
                    == prefix_hash(&log.scope, &records[..i], n(r, "covered_before")?)?,
                "INVALID_COVERAGE"
            );
            state.replay(r)?;
        }
        Ok(Self {
            log,
            state,
            records,
        })
    }
    fn ancestry(&self, proof: &V) -> Result<()> {
        for (num_key, hash_key) in [
            ("tip", "tip_hash"),
            ("covered", "covered_hash"),
            ("frozen", "frozen_hash"),
        ] {
            let pos = n(proof, num_key)?;
            if pos <= self.log.end {
                ensure!(
                    proof[hash_key] == prefix_hash(&self.log.scope, &self.records, pos)?,
                    "ANCESTRY_MISMATCH"
                );
            }
        }
        Ok(())
    }
    fn current(&self, proof: &V, commit: bool) -> Result<()> {
        check_proof(&self.log.scope, proof, true)?;
        ensure!(proof["pending"].is_string() == commit, "UNRESOLVED_INTENT");
        ensure!(
            proof["tip"] == self.log.end && proof["tip_hash"] == self.log.last,
            "RESTORE_REQUIRED"
        );
        self.ancestry(proof)
    }
    fn missing(&self, proof: &V) -> Result<BTreeSet<String>> {
        let mut missing = self.state.missing(n(proof, "covered")?)?;
        for key in proof["missing"].as_array().context("MISSING_INVENTORY")? {
            missing.insert(key.as_str().context("MISSING_NAME")?.to_owned());
        }
        Ok(missing)
    }
    fn pending_count(&self, covered: u64) -> usize {
        self.records
            .iter()
            .rev()
            .take_while(|r| r["end"].as_u64().is_some_and(|x| x > covered))
            .count()
    }
    fn restore(&mut self, q: &V) -> Result<V> {
        let proof = &q["proof"];
        check_proof(&self.log.scope, proof, false)?;
        ensure!(self.log.scope.profile != "local", "LOCAL_BACKUP_QUARANTINE");
        self.ancestry(proof)?;
        ensure!(
            self.log.end <= n(proof, "tip")? || proof["pending"].is_string(),
            "UNWITNESSED_TAIL"
        );
        let copies = q
            .get("replica")
            .map(|replica| repair::validate_replica(&self.log.scope, proof, replica))
            .transpose()?
            .unwrap_or_default();
        repair::primary_gap(&self.log.scope, proof)?;
        let mut staged = None;
        if let Some(record) = q.get("record") {
            checked_record(record, &self.log.scope)?;
            let end = n(record, "end")?;
            ensure!(
                end <= n(proof, "covered")?
                    && record["begin"] == self.log.end
                    && record["prev"] == self.log.last,
                "RESTORE_ORDER"
            );
            if proof["covered"] == end {
                ensure!(
                    record["marker"] == proof["covered_hash"],
                    "COVERAGE_BINDING"
                );
            }
            ensure!(
                record["covered_hash"]
                    == prefix_hash(&self.log.scope, &self.records, n(record, "covered_before")?)?,
                "INVALID_COVERAGE"
            );
            let mut next = self.state.clone();
            next.replay(record)?;
            staged = Some((record, next));
        }
        // A historical descriptor proves the obligation only. The peer must
        // supply actual bytes. Never import V5 through the ordinary manifest.
        for (name, data) in copies {
            disk::install(&name, &data)?;
        }
        if let Some((record, next)) = staged {
            self.log.append(record)?;
            self.state = next;
            self.records.push(record.clone());
        }
        self.ancestry(proof)?;
        Ok(reply(
            "RESTORING",
            json!({"tip":self.log.end,"tip_hash":self.log.last}),
        ))
    }
    fn ready(&self, proof: &V) -> Result<V> {
        check_proof(&self.log.scope, proof, false)?;
        ensure!(self.log.scope.profile != "local", "LOCAL_BACKUP_QUARANTINE");
        self.ancestry(proof)?;
        let gap = repair::primary_gap(&self.log.scope, proof)?;
        ensure!(
            proof["pending"].is_null()
                && proof["tip"] == self.log.end
                && proof["covered"] == self.log.end,
            "UNRESOLVED_PREFIX"
        );
        let missing = self.missing(proof)?;
        ensure!(missing.iter().all(|k| k == "D@1"), "INVENTORY_INCOMPLETE");
        repair::active(&self.log.scope, &self.records, proof, gap.as_deref())?;
        let ready = seal(
            json!({"type":"ready","scope":self.log.scope,"tip":self.log.end,"tip_hash":self.log.last,
            "proof_stamp":proof["stamp"],"max_epoch":proof["max_epoch"],"missing":missing,
            "inventory_hash":digest(&self.state.custody.inventory(&self.state.versions,self.log.end)?)?}),
            "stamp",
        )?;
        Ok(reply("READY", json!({"ready":ready})))
    }
    fn repair(&self, q: &V) -> Result<V> {
        let proof = &q["proof"];
        check_proof(&self.log.scope, proof, false)?;
        ensure!(self.log.scope.profile == "team", "REPAIR_PROFILE");
        self.ancestry(proof)?;
        ensure!(self.log.end >= n(proof, "covered")?, "REPAIR_PREFIX");
        let gap = repair::primary_gap(&self.log.scope, proof)?;
        if q["op"] == "repair_probe" {
            let report = repair::report(&self.log.scope, &self.records, proof, gap.as_deref())?;
            return Ok(reply("REPAIR_REPORT", json!({"report":report})));
        }
        let verified = repair::apply_copy(
            &self.log.scope,
            &self.records,
            proof,
            &q["source"],
            gap.as_deref(),
        )?;
        Ok(reply("REPAIR_VERIFIED", json!({"verified":verified})))
    }
    fn stage(&self, q: &V, a: &Auth, covered: u64) -> Result<V> {
        let cmd = &q["cmd"];
        ensure!(bytes(cmd)?.len() <= 4096, "COMMAND_LIMIT");
        if let Some(response) = self.state.existing(cmd, a, covered, &self.records)? {
            return Ok(response);
        }
        if cmd["kind"] == "head" && self.log.scope.profile == "transfer" {
            ensure!(
                self.state.drained(self.pending_count(covered)),
                "UNSETTLED_WORK"
            );
        }
        let mut check_state = self.state.clone();
        check_state.apply(cmd, a, self.log.end + 1, EMPTY, covered)?;
        if self.log.scope.profile == "transfer" {
            let steps = check_state.transfers.settlement_steps();
            let publication =
                usize::from(steps > 0 && steps >= self.state.transfers.settlement_steps());
            self.log.require_frames(1 + steps + publication)?;
        }
        let objects = disk::objects(cmd)?;
        if matches!(s(cmd, "kind")?, "assign" | "consume") {
            let input = disk::file_input()?;
            ensure!(objects[0]["sha256"] == sha(&input), "INPUT_IDENTITY");
        }
        disk::place(&objects, Some((cmd, &self.state.versions)))?;
        let mut intent = json!({"type":"intent","scope":self.log.scope,"auth":a,"epoch":a.epoch,
            "begin":self.log.end,"prev":self.log.last,"cmd":cmd,"objects":objects,
            "covered_before":covered,"covered_hash":q["proof"]["covered_hash"]});
        if self.log.scope.profile == "transfer" {
            intent["queue_policy"] = json!(QUEUE_POLICY);
        }
        let intent = seal(intent, "stamp")?;
        Ok(reply("STAGED", json!({"intent":intent})))
    }
    fn commit(&mut self, q: &V, a: &Auth, covered: u64) -> Result<V> {
        let ticket = &q["ticket"];
        check(ticket, "stamp")?;
        let t = &ticket["intent"];
        check(t, "stamp")?;
        ensure!(
            ticket["type"] == "ticket"
                && t["type"] == "intent"
                && ticket["stamp"] == q["proof"]["pending"],
            "TICKET_MISMATCH"
        );
        ensure!(
            Scope::parse(&t["scope"])? == self.log.scope
                && t["begin"] == self.log.end
                && t["prev"] == self.log.last
                && t["covered_before"] == covered
                && t["covered_hash"] == q["proof"]["covered_hash"],
            "STALE_INTENT"
        );
        let mut staged: Auth = serde_json::from_value(t["auth"].clone()).context("BAD_AUTH")?;
        let stage_tick = staged.tick;
        ensure!(a.tick >= stage_tick, "CLOCK_REGRESSION");
        staged.tick = a.tick;
        ensure!(t["epoch"] == a.epoch && staged == *a, "GUARD_CHANGED");
        let cmd = &t["cmd"];
        if cmd["kind"] == "head" && self.log.scope.profile == "transfer" {
            ensure!(
                self.state.drained(self.pending_count(covered)),
                "UNSETTLED_WORK"
            );
        }
        // The locked primary and the pending ticket still agree on the
        // exact unadvanced tip. Never issue this receipt after an append.
        if queue_rules(&self.log.scope, t)? == QueueRules::Historic {
            return before_append_refusal(&q["proof"], ticket, a.tick, "QUEUE_POLICY");
        }
        let mut event = json!({"type":"transaction","scope":self.log.scope,"epoch":a.epoch,
            "auth":a,"stage_tick":stage_tick,"cmd":cmd,"objects":t["objects"],"covered_before":covered,
            "covered_hash":t["covered_hash"],"ticket_stamp":ticket["stamp"],"ticket_position":n(ticket,"position")?});
        if let Some(policy) = t.get("queue_policy") {
            event["queue_policy"] = policy.clone();
        }
        let r = self.log.event(event)?;
        let mut next = self.state.clone();
        if let Err(failure) = next.replay(&r) {
            if let Some(code) = replay_expiry(cmd, &self.records, stage_tick, a.tick, &failure)? {
                return before_append_refusal(&q["proof"], ticket, a.tick, code);
            }
            return Err(failure);
        }
        // Even an error from sync or readback may follow a durable decision.
        // Such a result leaves the reservation unresolved for recovery.
        disk::place(&r["objects"], None)?;
        self.log.append(&r)?;
        self.state = next;
        self.records.push(r.clone());
        Ok(reply("COMMITTED", json!({"record":r,"covered":false})))
    }
    fn covered_state(&self, covered: u64) -> Result<State> {
        let mut state = State::new(&self.log.scope);
        for r in &self.records {
            if n(r, "end")? > covered {
                break;
            }
            state.replay(r)?;
        }
        Ok(state)
    }
    pub fn step(&mut self, q: &V) -> Result<V> {
        self.log.unchanged()?;
        let op = s(q, "op")?;
        let proof = &q["proof"];
        match op {
            "restore" => return self.restore(q),
            "repair_probe" | "repair_apply" => return self.repair(q),
            "ready" => return self.ready(proof),
            "export" => {
                let record = record_at(&self.records, n(q, "begin")?)?;
                let mut result = reply("RECOVERY_RECORD", json!({"record":record}));
                if q.get("proof").is_some() {
                    self.ancestry(proof)?;
                    result["copies"] = repair::transaction_copies(&self.state, proof, record)?;
                }
                return Ok(result);
            }
            "init" => {
                return Ok(reply(
                    "INITIALIZED",
                    json!({"tip":self.log.end,"tip_hash":self.log.last}),
                ));
            }
            _ => (),
        }
        self.current(proof, op == "commit")?;
        check_epoch(q, proof)?;
        let gap = repair::primary_gap(&self.log.scope, proof)?;
        if op == "commit" {
            let ticket = &q["ticket"];
            check(ticket, "stamp")?;
            ensure!(ticket["stamp"] == proof["pending"], "TICKET_MISMATCH");
            let staged = &ticket["intent"];
            check(staged, "stamp")?;
            let a: Auth = serde_json::from_value(staged["auth"].clone()).context("BAD_AUTH")?;
            ensure!(
                ticket["type"] == "ticket"
                    && staged["type"] == "intent"
                    && staged["scope"] == proof["scope"]
                    && staged["epoch"] == proof["epoch"]
                    && staged["epoch"] == a.epoch
                    && staged["begin"] == self.log.end
                    && staged["prev"] == self.log.last
                    && staged["covered_before"] == proof["covered"]
                    && staged["covered_hash"] == proof["covered_hash"],
                "STALE_INTENT"
            );
            let tick = num(q, "tick", a.tick)?;
            ensure!(tick >= a.tick, "CLOCK_REGRESSION");
            let expired = expiry(
                &self.log.scope.profile,
                s(&staged["cmd"], "kind")?,
                tick,
                a.grant_until.min(num(q, "grant_until", a.grant_until)?),
                a.lease_until.min(num(q, "lease_until", a.lease_until)?),
            );
            let gap_refusal = repair::refusal(proof, gap.as_deref());
            if let Some(code) = gap_refusal.or(expired) {
                return before_append_refusal(proof, ticket, tick, code);
            }
        }
        // Inventory remains an authenticated diagnostic while quarantined.
        if op != "inventory" {
            repair::active(&self.log.scope, &self.records, proof, gap.as_deref())?;
        }
        let auth = Auth::from(q, &self.log.scope)?;
        self.state.auth(&auth)?;
        let covered = n(proof, "covered")?;
        let missing = self.missing(proof)?;
        if op == "inventory" {
            return Ok(reply(
                "INVENTORY",
                json!({"inventory":self.state.custody.inventory(&self.state.versions,covered)?}),
            ));
        }
        ensure!(missing.iter().all(|k| k == "D@1"), "INVENTORY_INCOMPLETE");
        let pending = self.pending_count(covered);
        match op {
            "stage" => self.stage(q, &auth, covered),
            "commit" => self.commit(q, &auth, covered),
            "status" => Ok(reply(
                "STATUS",
                json!({"state":self.state.status(proof,pending,&missing)?}),
            )),
            "file" => {
                self.state.file_check(q, &auth)?;
                Ok(reply(
                    "FILE_STATUS",
                    json!({"file":self.state.file_status(covered),"generation":n(q,"generation")?}),
                ))
            }
            "transfer" | "ledger" => self.state.transfers.query(q, covered),
            "read" => {
                if matches!(id(q, "id")?, "H0" | "H1" | "Hx" | "H2") {
                    self.state.read_head(q, covered, &self.records)
                } else {
                    self.state
                        .custody
                        .read(q, &missing, covered, &self.log.scope.profile)
                }
            }
            "export_pin" => self.state.custody.export(
                &auth,
                id(q, "id")?,
                &self.covered_state(covered)?.custody,
            ),
            "notify" => self.state.notify(id(q, "id")?, covered, &self.records),
            "release" => self.state.release(id(q, "id")?, &auth, covered),
            "drain" => Ok(reply(
                "DRAIN",
                json!({"drained":self.state.drained(pending),"accounting":self.state.transfers.accounting(pending)}),
            )),
            _ => bail!("PRIMARY_OPERATION"),
        }
    }
}

#[cfg(test)]
mod expiry_tests {
    use super::*;
    #[test]
    fn fixed_execution_deadlines_match_commit_guards() {
        for (profile, kinds, last) in [
            ("file", &["assign", "consume"][..], 150),
            ("transfer", &["queue", "reserve", "accept"][..], 159),
        ] {
            for &kind in kinds {
                assert_eq!(expiry(profile, kind, last, 220, 220), None);
                assert_eq!(
                    expiry(profile, kind, last + 1, 220, 220),
                    Some("LEASE_EXPIRED")
                );
                assert_eq!(
                    expiry(profile, kind, last + 2, 220, 220),
                    Some("LEASE_EXPIRED")
                );
                assert_eq!(
                    expiry(profile, kind, last, 220, last),
                    Some("LEASE_EXPIRED")
                );
                assert_eq!(
                    expiry(profile, kind, last, last, 220),
                    Some("GRANT_EXPIRED")
                );
            }
        }
    }
    #[test]
    fn renewal_and_emission_recheck_the_earlier_record_before_append() -> Result<()> {
        let retention = Scope::new("pin-expiry", "retention")?;
        let mut state = State::new(&retention);
        let mut a = Auth::from(&json!({"epoch":7,"tick":170}), &retention)?;
        state.apply(&json!({"kind":"pin","id":"V20"}), &a, 1100, EMPTY, BASE)?;
        let renewal = json!({"kind":"renew","id":"V20"});
        a.tick = 179;
        state.clone().apply(&renewal, &a, 1200, EMPTY, 1100)?;
        a.tick = 180;
        let err = state
            .apply(&renewal, &a, 1200, EMPTY, 1100)
            .expect_err("expired pin");
        assert_eq!(
            replay_expiry(&renewal, &[], 179, 180, &err)?,
            Some("LEASE_EXPIRED")
        );
        assert_eq!(
            replay_expiry(
                &renewal,
                &[],
                179,
                180,
                &anyhow::anyhow!("DURABILITY_READBACK")
            )?,
            None
        );
        let team = Scope::new("claim-expiry", "team")?;
        for (grant, lease, code) in [(200, 220, "GRANT_EXPIRED"), (220, 200, "LEASE_EXPIRED")] {
            let mut state = State::new(&team);
            let original = Auth::from(
                &json!({"epoch":7,"tick":170,"grant_until":grant,"lease_until":lease}),
                &team,
            )?;
            let claim = json!({"kind":"claim","id":"d0"});
            state.apply(&claim, &original, 1100, EMPTY, BASE)?;
            let emit = json!({"kind":"emit","id":"d0"});
            let mut sender = Auth::from(&json!({"epoch":7,"tick":199}), &team)?;
            state.clone().apply(&emit, &sender, 1200, EMPTY, 1100)?;
            sender.tick = 200;
            let failure = state
                .apply(&emit, &sender, 1200, EMPTY, 1100)
                .expect_err("expired claim");
            let history = [json!({"cmd":claim,"auth":original})];
            assert_eq!(
                replay_expiry(&emit, &history, 199, 200, &failure)?,
                Some(code)
            );
            assert_eq!(replay_expiry(&emit, &history, 199, 199, &failure)?, None);
        }
        Ok(())
    }
    #[test]
    fn settlement_and_history_are_not_new_execution() {
        for kind in ["finish", "cancel_job", "abort", "capacity", "transfer"] {
            assert_eq!(expiry("transfer", kind, 161, 220, 160), None);
            assert_eq!(
                expiry("transfer", kind, 161, 161, 160),
                Some("GRANT_EXPIRED")
            );
        }
        assert_eq!(expiry("file", "confirm", 152, 220, 151), None);
        assert_eq!(expiry("file", "head", 152, 220, 220), None);
        assert_eq!(expiry("team", "claim", 199, 220, 200), None);
        assert_eq!(
            expiry("team", "claim", 200, 220, 200),
            Some("LEASE_EXPIRED")
        );
    }
}
