//! Independent checkpoint process. A reservation records only a hash. An observation
//! records only a transaction boundary. Only an exact ordered append stores a replayable
//! decision. Reconciliation is explicitly recorded at a new authority epoch.
use super::*;
use std::collections::VecDeque;

// Reserve, observe and cover are three distinct writes. At the covered
// tip use the real next state. A missing decision body may add a waiter
// and require a capacity reset, so charge its worst case until covered.
pub(super) fn transfer_frames(
    state: &State,
    cmd: &V,
    auth: &Auth,
    tip: u64,
    uncovered: usize,
) -> Result<usize> {
    let before = state.transfers.settlement_steps();
    let steps = if uncovered == 0 {
        let mut next = state.clone();
        next.apply(cmd, auth, tip + 1, EMPTY, tip)?;
        next.transfers.after_command(cmd)
    } else {
        before + 4 * (uncovered + 1)
    };
    // Do not spend the last publication, refusal or recovery slots on
    // competing work. A shrinking suffix may use the reserved space.
    let margin = if steps > 0 && steps >= before {
        3 // one publication
        + 2 // reserve and reject after expiry
        + 2 // close and reopen
    } else {
        0
    };
    Ok(uncovered + 3 * (1 + steps) + margin)
}

pub(super) fn make_ticket(intent: &V, position: u64) -> Result<V> {
    seal(
        json!({"type":"ticket","intent":intent,"position":position}),
        "stamp",
    )
}
fn validates_ticket(r: &V, pending: &str) -> Result<()> {
    let mut auth = r["auth"].clone();
    ensure!(n(&auth, "tick")? >= n(r, "stage_tick")?, "CLOCK_REGRESSION");
    auth["tick"] = r["stage_tick"].clone();
    let mut intent = json!({"type":"intent","scope":r["scope"],"auth":auth,"epoch":r["epoch"],
        "begin":r["begin"],"prev":r["prev"],"cmd":r["cmd"],"objects":r["objects"],
        "covered_before":r["covered_before"],"covered_hash":r["covered_hash"]});
    if let Some(policy) = r.get("queue_policy") {
        intent["queue_policy"] = policy.clone();
    }
    let intent = seal(intent, "stamp")?;
    let ticket = make_ticket(&intent, n(r, "ticket_position")?)?;
    ensure!(
        ticket["stamp"] == pending && r["ticket_stamp"] == pending,
        "TICKET_MISMATCH"
    );
    Ok(())
}
fn boundary(r: &V) -> V {
    json!({"begin":r["begin"],"end":r["end"],"marker":r["marker"],"prev":r["prev"],
        "epoch":r["epoch"],"ticket_stamp":r["ticket_stamp"]})
}

fn valid_rejection(data: &V) -> bool {
    if data["type"] == "queue-upgrade-rejection" {
        let ticket = &data["legacy_ticket"];
        let intent = &ticket["intent"];
        return data["reason"] == "QUEUE_POLICY"
            && data["scope"]["profile"] == "transfer"
            && ticket["type"] == "ticket"
            && intent["type"] == "intent"
            && check(ticket, "stamp").is_ok()
            && check(intent, "stamp").is_ok()
            && ticket["stamp"] == data["ticket_stamp"]
            && intent.get("queue_policy").is_none()
            && intent["scope"] == data["scope"]
            && intent["epoch"] == data["epoch"]
            && intent["begin"] == data["tip"]
            && intent["prev"] == data["tip_hash"];
    }
    matches!(
        (data["type"].as_str(), data["reason"].as_str()),
        (
            Some("expiry-rejection"),
            Some("GRANT_EXPIRED" | "LEASE_EXPIRED")
        ) | (
            Some("repair-rejection"),
            Some("REPAIR_PENDING" | "REPAIR_REQUIRED")
        )
    )
}

#[derive(Clone)]
struct Checkpoint {
    state: State,
    epoch: u64,
    max_epoch: u64,
    proposal: Option<u64>,
    open: bool,
    frozen: u64,
    frozen_hash: String,
    tip: u64,
    tip_hash: String,
    covered: u64,
    covered_hash: String,
    pending: Option<String>,
    observed: VecDeque<V>,
    repair: Option<V>,
}
impl Checkpoint {
    fn genesis(scope: &Scope) -> Result<Self> {
        let hash = scope.genesis()?;
        Ok(Self {
            state: State::new(scope),
            epoch: 7,
            max_epoch: 7,
            proposal: None,
            open: true,
            frozen: BASE,
            frozen_hash: hash.clone(),
            tip: BASE,
            tip_hash: hash.clone(),
            covered: BASE,
            covered_hash: hash,
            pending: None,
            observed: VecDeque::new(),
            repair: None,
        })
    }
    fn next_epoch(&self, epoch: u64) -> Result<()> {
        ensure!(
            !self.open
                && epoch > self.epoch
                && self.proposal.map_or(epoch > self.max_epoch, |p| p == epoch),
            "EPOCH_NOT_NEWER"
        );
        Ok(())
    }
    fn observed_boundary(&mut self, row: V) -> Result<()> {
        ensure!(
            row["begin"] == self.tip && row["prev"] == self.tip_hash && row["epoch"] == self.epoch,
            "ORDER_GAP"
        );
        ensure!(
            self.pending.as_deref() == Some(s(&row, "ticket_stamp")?),
            "NO_MATCHING_INTENT"
        );
        let end = n(&row, "end")?;
        ensure!(
            end > self.tip && end - self.tip <= MAX_RECORD as u64,
            "END_MISMATCH"
        );
        self.pending = None;
        self.tip = end;
        self.tip_hash = s(&row, "marker")?.into();
        self.observed.push_back(row);
        Ok(())
    }
    fn revalidate(&mut self, event: &V) {
        if let Some(prior) = self.repair.take() {
            self.repair = Some(
                json!({"pending":true,"phase":"revalidate","gap":event["marker"],
                "primary_gap":prior["primary_gap"]}),
            );
        }
    }
    fn repair_event(&mut self, event: &V, records: &[V]) -> Result<()> {
        let action = s(event, "action")?;
        ensure!(
            (!self.open || action == "repair_gap") && self.state.scope.profile == "team",
            "REPAIR_PROFILE"
        );
        let epoch = n(event, "authority_epoch")?;
        let data = &event["payload"];
        ensure!(
            data["covered"] == self.covered
                && data["covered_hash"] == self.covered_hash
                && Scope::parse(&data["scope"])? == self.state.scope,
            "REPAIR_CONTEXT"
        );
        if action == "repair_gap" {
            // Legacy gap events were always closed and used closed_epoch.
            let observed = data.get("observed_epoch").unwrap_or(&data["closed_epoch"]);
            ensure!(
                epoch == self.epoch
                    && *observed == epoch
                    && flag(data, "open", false)? == self.open
                    && data["id"] == "V5",
                "REPAIR_CONTEXT"
            );
            self.repair = Some(json!({"pending":true,"phase":"missing","gap":event["marker"]}));
            return Ok(());
        }
        ensure!(data["closed_epoch"] == self.epoch, "REPAIR_CONTEXT");
        check(data, "stamp")?;
        repair::validate_origin(&self.state.scope, records, self.covered, data)?;
        ensure!(
            data["journal_begin"] == event["begin"]
                && data["journal_prev"] == event["prev"]
                && data["frozen"] == self.frozen
                && data["frozen_hash"] == self.frozen_hash
                && data["max_epoch"] == self.max_epoch
                && data["proposal"] == json!(self.proposal),
            "REPAIR_GENERATION"
        );
        if action == "repair_begin" {
            ensure!(
                epoch == self.epoch && data["type"] == "v5-report",
                "REPAIR_REPORT"
            );
            self.repair = Some(json!({"pending":true,"phase":"copy","gap":event["marker"],
                "primary_gap":data["primary_gap"],"report_stamp":data["stamp"]}));
            return Ok(());
        }
        self.next_epoch(epoch)?;
        let active = self.repair.as_ref().context("REPAIR_NOT_STARTED")?;
        ensure!(
            active["phase"] == "copy"
                && active["pending"] == true
                && data["gap"] == active["gap"]
                && data["primary_gap"] == active["primary_gap"]
                && data["authority_epoch"] == epoch,
            "REPAIR_GENERATION"
        );
        repair::validate_attestation(data)?;
        self.max_epoch = epoch;
        self.proposal = Some(epoch);
        self.repair = Some(
            json!({"pending":false,"phase":"attested","gap":active["gap"],
            "primary_gap":active["primary_gap"],"attestation":data,
            "attestation_end":event["end"],"attestation_marker":event["marker"]}),
        );
        Ok(())
    }
    fn apply(&mut self, event: &V, records: &[V]) -> Result<()> {
        let data = &event["payload"];
        let epoch = n(event, "authority_epoch")?;
        let action = s(event, "action")?;
        match action {
            "repair_gap" | "repair_begin" | "repair_attest" => self.repair_event(event, records)?,
            "reserve" => {
                ensure!(
                    self.open && epoch == self.epoch && self.pending.is_none(),
                    "INTENT_OUTSTANDING"
                );
                self.pending = Some(s(data, "ticket_stamp")?.into());
            }
            "reject" => {
                ensure!(
                    self.open
                        && epoch == self.epoch
                        && data["epoch"] == epoch
                        && self.pending.as_deref() == Some(s(data, "ticket_stamp")?)
                        && data["tip"] == self.tip
                        && data["tip_hash"] == self.tip_hash
                        && valid_rejection(data),
                    "REJECTION_BINDING"
                );
                self.pending = None;
            }
            "observe" => {
                ensure!(self.open && epoch == self.epoch, "OBSERVER_FENCED");
                self.observed_boundary(data.clone())?;
            }
            "cover" | "reconcile" => {
                let r = data;
                checked_record(r, &self.state.scope)?;
                if action == "cover" {
                    ensure!(
                        self.open && epoch == self.epoch && self.pending.is_none(),
                        "OBSERVER_FENCED"
                    );
                } else {
                    self.next_epoch(epoch)?;
                    self.max_epoch = epoch;
                    self.proposal = Some(epoch);
                    if self.observed.is_empty() {
                        validates_ticket(
                            r,
                            self.pending.as_deref().context("NO_MATCHING_INTENT")?,
                        )?;
                        self.observed_boundary(boundary(r))?;
                    }
                }
                ensure!(
                    r["begin"] == self.covered
                        && r["prev"] == self.covered_hash
                        && r["epoch"] == self.epoch,
                    "MISSING_PREDECESSOR"
                );
                ensure!(
                    self.observed.front() == Some(&boundary(r)),
                    "UNOBSERVED_COMMIT"
                );
                ensure!(
                    r["covered_hash"]
                        == prefix_hash(&self.state.scope, records, n(r, "covered_before")?)?,
                    "COVERAGE_BINDING"
                );
                self.state.replay(r)?;
                self.covered = n(r, "end")?;
                self.covered_hash = s(r, "marker")?.into();
                self.observed.pop_front();
                if action == "reconcile" {
                    self.revalidate(event);
                }
            }
            "close" => {
                ensure!(self.open && epoch == self.epoch, "OBSERVER_FENCED");
                self.open = false;
                self.frozen = self.covered;
                self.frozen_hash = self.covered_hash.clone();
            }
            "witness" => {
                ensure!(
                    !self.open && (epoch > self.max_epoch || self.proposal == Some(epoch)),
                    "WITNESS_FLOOR"
                );
                self.max_epoch = epoch;
                self.proposal = None;
                self.revalidate(event);
            }
            "open" => {
                self.next_epoch(epoch)?;
                ensure!(
                    self.repair.as_ref().is_none_or(|r| r["pending"] != true),
                    "REPAIR_PENDING"
                );
                ensure!(
                    self.state.scope.profile != "local",
                    "LOCAL_BACKUP_QUARANTINE"
                );
                ensure!(
                    self.covered == self.tip && self.observed.is_empty() && self.pending.is_none(),
                    "UNRESOLVED_PREFIX"
                );
                ensure!(
                    data["tip"] == self.tip
                        && data["tip_hash"] == self.tip_hash
                        && data["max_epoch"] == self.max_epoch,
                    "RESTORE_POSITION"
                );
                self.epoch = epoch;
                self.max_epoch = epoch;
                self.open = true;
                self.proposal = None;
            }
            _ => bail!("BAD_OBSERVER_EVENT"),
        }
        Ok(())
    }
}

pub(super) struct Observer {
    log: Log,
    point: Checkpoint,
    records: Vec<V>,
}
impl Observer {
    pub fn load(log: Log, events: Vec<V>) -> Result<Self> {
        let mut out = Self {
            point: Checkpoint::genesis(&log.scope)?,
            log,
            records: Vec::new(),
        };
        for event in events {
            ensure!(event["type"] == "checkpoint-event", "CHECKPOINT_TYPE");
            out.point.apply(&event, &out.records)?;
            if matches!(s(&event, "action")?, "cover" | "reconcile") {
                out.records.push(event["payload"].clone());
            }
        }
        Ok(out)
    }
    fn proof(&self) -> Result<V> {
        self.log.unchanged()?;
        let c = &self.point;
        let missing = c.state.missing(c.covered)?;
        let mut proof = json!({"type":"checkpoint","scope":self.log.scope,"epoch":c.epoch,"max_epoch":c.max_epoch,
            "proposal":c.proposal,"open":c.open,"tip":c.tip,"tip_hash":c.tip_hash,
            "covered":c.covered,"covered_hash":c.covered_hash,"frozen":c.frozen,"frozen_hash":c.frozen_hash,
            "pending":c.pending,"missing":missing,"observed_uncovered":c.observed.len(),
            "journal_end":self.log.end,"journal_hash":self.log.last});
        if !c.open {
            let manifest = repair::manifest(&c.state, c.covered, &missing)?;
            proof["replica_manifest"] = json!(digest(&json!(manifest))?);
        }
        if let Some(repair) = &c.repair {
            proof["repair"] = repair.clone();
        }
        seal(proof, "stamp")
    }
    fn event(&self, action: &str, epoch: u64, payload: V) -> Result<V> {
        self.log.event(json!({"type":"checkpoint-event","action":action,"authority_epoch":epoch,"payload":payload}))
    }
    fn write(&mut self, event: V) -> Result<()> {
        let mut next = self.point.clone();
        next.apply(&event, &self.records)?;
        self.log.append(&event)?;
        if matches!(s(&event, "action")?, "cover" | "reconcile") {
            self.records.push(event["payload"].clone());
        }
        self.point = next;
        Ok(())
    }
    fn response(&self, code: &str) -> Result<V> {
        Ok(reply(code, json!({"proof":self.proof()?})))
    }
    fn observe_loss(&mut self) -> Result<()> {
        let c = &self.point;
        if self.log.scope.profile == "team"
            && c.repair.as_ref().is_none_or(|r| r["phase"] != "missing")
            && !disk::verify("V5")?
        {
            let mut data = json!({"scope":self.log.scope,"observed_epoch":c.epoch,"open":c.open,
                "covered":c.covered,"covered_hash":c.covered_hash,"id":"V5"});
            if !c.open {
                data["closed_epoch"] = json!(c.epoch);
            }
            let event = self.event("repair_gap", c.epoch, data)?;
            self.write(event)?;
        }
        Ok(())
    }
    fn repair_request(&mut self, q: &V) -> Result<V> {
        let proof = self.proof()?;
        ensure!(q["proof"] == proof, "STALE_REPAIR_PROOF");
        check_proof(&self.log.scope, &proof, false)?;
        if q["op"] == "restore_source" {
            let replica = repair::replica(&self.point.state, &proof)?;
            return Ok(reply("RESTORE_SOURCE", json!({"replica":replica})));
        }
        ensure!(self.log.scope.profile == "team", "REPAIR_PROFILE");
        if q["op"] == "repair_begin" {
            let report = &q["report"];
            let peer = repair::verify_report(&self.log.scope, &self.records, &proof, report)?;
            if !disk::verify("V5")? {
                // An observed missing version was journaled before any write.
                disk::install("V5", peer.as_deref().context("V5_SOURCE_UNAVAILABLE")?)?;
            }
            let data = disk::actual("V5")?.context("MISSING_OBJECT")?;
            let event = self.event("repair_begin", self.point.epoch, report.clone())?;
            self.write(event)?;
            let updated = self.proof()?;
            let source = repair::source(&self.log.scope, &self.records, &updated, &data)?;
            return Ok(reply(
                "REPAIR_STARTED",
                json!({"proof":updated,"source":source}),
            ));
        }
        let epoch = n(q, "epoch")?;
        self.point.next_epoch(epoch)?;
        let attestation = repair::attestation(
            &self.log.scope,
            &self.records,
            &proof,
            &q["verified"],
            epoch,
        )?;
        let event = self.event("repair_attest", epoch, attestation.clone())?;
        self.write(event)?;
        Ok(reply(
            "REPAIR_ATTESTED",
            json!({"attestation":attestation,"proof":self.proof()?}),
        ))
    }
    pub fn step(&mut self, q: &V) -> Result<V> {
        self.log.unchanged()?;
        self.observe_loss()?;
        for (name, expected) in [("history", "L1"), ("branch", "north"), ("cluster", "K1")] {
            ensure!(opt(q, name, expected)? == expected, "AUTHORITY_SCOPE");
        }
        let action = s(q, "op")?;
        let c = &self.point;
        if c.open
            && c.repair.as_ref().is_some_and(|r| r["pending"] == true)
            && matches!(action, "reserve" | "observe" | "validate" | "cover")
        {
            bail!("REPAIR_PENDING");
        }
        match action {
            "init" | "status" => self.response("CHECKPOINT"),
            "restore_source" | "repair_begin" | "repair_attest" => self.repair_request(q),
            "fetch" => {
                let record = record_at(&self.records, n(q, "begin")?)?;
                Ok(reply("COVERED_RECORD", json!({"record":record})))
            }
            "ledger" | "transfer" => c.state.transfers.query(q, c.covered),
            "inventory" => Ok(reply(
                "INVENTORY",
                json!({"inventory":c.state.custody.inventory(&c.state.versions,c.covered)?}),
            )),
            "reserve" => {
                let intent = &q["intent"];
                check(intent, "stamp")?;
                ensure!(
                    queue_rules(&self.log.scope, intent)? == QueueRules::Current,
                    "QUEUE_POLICY"
                );
                ensure!(
                    intent["type"] == "intent" && Scope::parse(&intent["scope"])? == self.log.scope,
                    "INTENT_SCOPE"
                );
                ensure!(
                    c.open
                        && intent["epoch"] == c.epoch
                        && intent["begin"] == c.tip
                        && intent["prev"] == c.tip_hash
                        && intent["covered_before"] == c.covered
                        && intent["covered_hash"] == c.covered_hash,
                    "STALE_INTENT"
                );
                ensure!(
                    intent["auth"]["epoch"] == c.epoch && bytes(intent)?.len() <= MAX_RECORD / 2,
                    "INTENT_LIMIT"
                );
                if self.log.scope.profile == "transfer" {
                    let auth =
                        serde_json::from_value(intent["auth"].clone()).context("BAD_AUTH")?;
                    self.log.require_frames(transfer_frames(
                        &c.state,
                        &intent["cmd"],
                        &auth,
                        c.tip,
                        c.observed.len(),
                    )?)?;
                }
                let ticket = make_ticket(intent, self.log.end)?;
                let event = self.event(action, c.epoch, json!({"ticket_stamp":ticket["stamp"]}))?;
                self.write(event)?;
                Ok(reply(
                    "RESERVED",
                    json!({"ticket":ticket,"proof":self.proof()?}),
                ))
            }
            "reject" => {
                let evidence = &q["rejection"];
                check(evidence, "stamp")?;
                ensure!(
                    valid_rejection(evidence)
                        && Scope::parse(&evidence["scope"])? == self.log.scope
                        && evidence["proof_stamp"] == self.proof()?["stamp"],
                    "REJECTION_BINDING"
                );
                let event = self.event(action, c.epoch, evidence.clone())?;
                self.write(event)?;
                self.response("REJECTED_BEFORE_COMMIT")
            }
            "observe" => {
                let r = &q["record"];
                checked_record(r, &self.log.scope)?;
                validates_ticket(r, c.pending.as_deref().context("NO_MATCHING_INTENT")?)?;
                ensure!(
                    c.open
                        && r["epoch"] == c.epoch
                        && r["covered_before"] == c.covered
                        && r["covered_hash"] == c.covered_hash
                        && r["objects"] == disk::objects(&r["cmd"])?,
                    "OBSERVATION_BINDING"
                );
                let event = self.event(action, c.epoch, boundary(r))?;
                ensure!(
                    c.state.missing(c.covered)?.iter().all(|id| id == "D@1"),
                    "CHECKPOINT_INVENTORY"
                );
                disk::place(&r["objects"], Some((&r["cmd"], &c.state.versions)))?;
                self.write(event)?;
                self.response("OBSERVED")
            }
            "validate" | "cover" | "reconcile" => {
                let r = &q["record"];
                let epoch = n(q, "epoch")?;
                let event = self.event(
                    if action == "validate" {
                        "cover"
                    } else {
                        action
                    },
                    epoch,
                    r.clone(),
                )?;
                let mut next = c.clone();
                next.apply(&event, &self.records)?;
                if let Some(copies) = q.get("copies") {
                    ensure!(action == "reconcile", "COPY_OPERATION");
                    repair::reconcile_copies(&next.state, &self.proof()?, r, copies)?;
                }
                disk::place(&r["objects"], None)?;
                let missing = next.state.missing(next.covered)?;
                ensure!(missing.iter().all(|k| k == "D@1"), "CHECKPOINT_INVENTORY");
                if action == "validate" {
                    return Ok(reply(
                        "VALIDATED",
                        json!({"end":r["end"],"marker":r["marker"],"epoch":epoch}),
                    ));
                }
                self.write(event)?;
                let mut response = self.response(if action == "cover" {
                    "COVERED"
                } else {
                    "RECONCILED"
                })?;
                response["marker"] = r["marker"].clone();
                response["end"] = r["end"].clone();
                response["authority_epoch"] = json!(epoch);
                Ok(response)
            }
            "open" => {
                let ready = &q["ready"];
                check(ready, "stamp")?;
                let proof = self.proof()?;
                ensure!(
                    ready["type"] == "ready"
                        && ready["proof_stamp"] == proof["stamp"]
                        && ready["scope"] == proof["scope"],
                    "READY_BINDING"
                );
                ensure!(
                    proof["missing"]
                        .as_array()
                        .is_some_and(|a| a.iter().all(|v| v == "D@1")),
                    "CHECKPOINT_INVENTORY"
                );
                repair::active(&self.log.scope, &self.records, &proof, None)?;
                let event = self.event(action, n(q, "epoch")?, ready.clone())?;
                self.write(event)?;
                self.response("OPEN")
            }
            "close" | "witness" => {
                let event = self.event(action, n(q, "epoch")?, V::Null)?;
                self.write(event)?;
                self.observe_loss()?;
                self.response(if action == "close" {
                    "CLOSED"
                } else {
                    "WITNESSED"
                })
            }
            _ => bail!("OBSERVER_OPERATION"),
        }
    }
}

#[cfg(test)]
mod repair_tests {
    use super::*;

    #[test]
    fn open_gap_is_replayable_and_blocks_reopening_after_physical_replacement() -> Result<()> {
        let scope = Scope::new("observer-loss", "team")?;
        let mut c = Checkpoint::genesis(&scope)?;
        let gap = json!({"action":"repair_gap","authority_epoch":7,"marker":EMPTY,
            "payload":{"scope":scope,"id":"V5","observed_epoch":7,"open":true,
                "covered":BASE,"covered_hash":scope.genesis()?}});
        c.apply(&gap, &[])?;
        assert!(c.open);
        let pending = c.repair.as_ref().context("TEST")?;
        assert_eq!(pending["pending"], true);
        assert_eq!(pending["gap"], EMPTY);
        let close = json!({"action":"close","authority_epoch":7});
        c.apply(&close, &[])?;
        let mut reopened = Checkpoint::genesis(&scope)?;
        reopened.apply(&gap, &[])?;
        reopened.apply(&close, &[])?;
        assert_eq!(reopened.repair, c.repair);
        let open = json!({"action":"open","authority_epoch":8,"payload":{"tip":BASE,"tip_hash":scope.genesis()?,"max_epoch":7}});
        assert!(reopened.apply(&open, &[]).is_err());
        assert!(!reopened.open);
        let mut legacy = Checkpoint::genesis(&scope)?;
        legacy.apply(&close, &[])?;
        legacy.apply(
            &json!({"action":"repair_gap","authority_epoch":7,"marker":EMPTY,
            "payload":{"scope":scope,"id":"V5","closed_epoch":7,
                "covered":BASE,"covered_hash":scope.genesis()?}}),
            &[],
        )?;
        assert_eq!(legacy.repair, c.repair);
        Ok(())
    }
    #[test]
    fn only_explicit_noncommit_refusals_can_clear_a_ticket() {
        for (kind, reason) in [
            ("expiry-rejection", "GRANT_EXPIRED"),
            ("expiry-rejection", "LEASE_EXPIRED"),
            ("repair-rejection", "REPAIR_PENDING"),
            ("repair-rejection", "REPAIR_REQUIRED"),
        ] {
            assert!(valid_rejection(&json!({"type":kind,"reason":reason})));
        }
        for reason in [
            "DURABILITY_READBACK",
            "JOURNAL_CHANGED",
            "MISSING_OBJECT",
            "REPAIR_PENDING",
        ] {
            assert!(!valid_rejection(
                &json!({"type":"expiry-rejection","reason":reason})
            ));
        }
    }
    #[test]
    fn higher_witness_invalidates_reconciled_candidate_without_losing_history() -> Result<()> {
        let scope = Scope::new("floor", "team")?;
        let mut c = Checkpoint::genesis(&scope)?;
        let r = repair::test_record(&scope, json!({"kind":"cancel"}))?;
        c.apply(
            &json!({"action":"reserve","authority_epoch":7,"payload":{"ticket_stamp":EMPTY}}),
            &[],
        )?;
        c.apply(
            &json!({"action":"observe","authority_epoch":7,"payload":boundary(&r)}),
            &[],
        )?;
        c.apply(&json!({"action":"close","authority_epoch":7}), &[])?;
        c.apply(
            &json!({"action":"reconcile","authority_epoch":8,"payload":r}),
            &[],
        )?;
        assert_eq!(c.proposal, Some(8));
        assert_eq!(c.frozen, BASE);
        assert_eq!(c.covered, n(&r, "end")?);
        c.apply(
            &json!({"action":"witness","authority_epoch":9,"marker":EMPTY}),
            &[],
        )?;
        assert_eq!(c.proposal, None);
        assert_eq!(c.max_epoch, 9);
        assert!(c.next_epoch(8).is_err());
        assert!(c.next_epoch(9).is_err());
        c.next_epoch(10)?;
        assert_eq!(c.covered_hash, s(&r, "marker")?);
        assert_eq!(c.frozen, BASE);
        Ok(())
    }

    #[test]
    fn late_witness_invalidates_preopen_repair_and_prevents_open() -> Result<()> {
        let scope = Scope::new("repair-floor", "team")?;
        let mut c = Checkpoint::genesis(&scope)?;
        c.apply(&json!({"action":"close","authority_epoch":7}), &[])?;
        c.max_epoch = 8;
        c.proposal = Some(8);
        c.repair = Some(json!({"pending":false,"phase":"attested","primary_gap":EMPTY}));
        c.apply(
            &json!({"action":"witness","authority_epoch":9,"marker":EMPTY}),
            &[],
        )?;
        assert!(c.repair.as_ref().is_some_and(|r| r["pending"] == true));
        let event = json!({"action":"open","authority_epoch":10,"payload":{"tip":BASE,
            "tip_hash":scope.genesis()?,"max_epoch":9}});
        assert!(c.apply(&event, &[]).is_err());
        assert!(!c.open);
        Ok(())
    }
}
