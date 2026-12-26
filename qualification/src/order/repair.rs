//! Closed recovery protocol for the isolated order service.
//!
//! W.restore_source(proof) returns a sealed replica of the current non-retired
//! verified copies other than V5. Supply replica on P.restore(proof, replica?).
//! Metadata replay can finish before copies arrive. Readiness cannot.
//! Closed P.export(begin=proof.covered, proof) yields the surviving record
//! with copies for W.reconcile(record, copies, epoch). Recovery never recreates
//! a missing version from its name. Ordinary P.export without proof returns
//! journal metadata only. The recovery controller must keep all copies private.
//!
//! With the closed prefix replayed, P.repair_probe(proof) returns report.
//! W.repair_begin(proof, report) yields a new proof and exact source.
//! P.repair_apply(proof, source) verifies local readback and returns verified.
//! W.repair_attest(proof, verified, epoch) appends a new checkpoint event
//! and returns attestation plus fresh proof. Request P.ready again, then W.open.
//! A higher witnessed epoch invalidates prior proposals and requires a fresh
//! attestation. No transaction, end position or old coverage is rewritten.
//!
//! The controller must forward only fresh same-role responses. SHA-256 binds
//! these synthetic bytes and scope but does not authenticate the controller.
//! Proof stamps during closed recovery now also commit to the ordinary replica
//! manifest. Intact refreshes are stable. The primary loss log is append-only
//! and must remain with the primary image across process interruption.
//!
//! An open writable role that observes a missing V5 records the loss before
//! reporting it. Replacing bytes offline never erases that event. Only a new
//! closed repair can settle it. Reader sessions inspect existing audit data
//! without opening a writer. If a reader alone discovers loss, the controller
//! must route that observation to the writable owner while it is observable.
//! A prior repair binds the historical covered prefix, not a later pin.
//!
//! First synthetic H1/H2/Hx and generation-one F8 publications can generate
//! fixture bytes locally in the writer and observer. A required prior version,
//! later assignment, ordinary replay or recovery copy cannot use that route.
//! A later uncovered retirement cannot suppress a required recovery copy.
use super::*;

pub(super) const AUDIT: &str = "primary-v5-audit";

pub(super) fn manifest(state: &State, covered: u64, missing: &BTreeSet<String>) -> Result<Vec<V>> {
    state
        .versions
        .iter()
        .filter(|name| {
            name.as_str() != "V5"
                && !missing.contains(*name)
                && !state.custody.retired(name, covered)
        })
        .map(|name| disk::descriptor(name))
        .collect()
}
fn copy_bytes(object: &V, value: &V) -> Result<Vec<u8>> {
    let name = id(object, "id")?;
    ensure!(*object == disk::descriptor(name)?, "REPLICA_DESCRIPTOR");
    let text = value.as_str().context("REPLICA_BYTES")?;
    ensure!(text.len() <= 128, "REPLICA_LENGTH");
    let data = hex::decode(text).context("REPLICA_BYTES")?;
    ensure!(
        hex::encode(&data) == text
            && data.len() as u64 == n(object, "length")?
            && object["sha256"] == sha(&data),
        "REPLICA_CONTENT"
    );
    Ok(data)
}
pub(super) fn replica(state: &State, proof: &V) -> Result<V> {
    check_proof(&state.scope, proof, false)?;
    ensure!(state.scope.profile != "local", "LOCAL_BACKUP_QUARANTINE");
    let covered = n(proof, "covered")?;
    let descriptors = manifest(state, covered, &state.missing(covered)?)?;
    ensure!(
        proof["replica_manifest"] == digest(&json!(descriptors))?,
        "REPLICA_CHANGED"
    );
    let mut copies = Vec::new();
    for object in descriptors {
        let bytes = disk::actual(s(&object, "id")?)?.context("MISSING_OBJECT")?;
        copies.push(json!({"object":object,"bytes_hex":hex::encode(bytes)}));
    }
    seal(
        json!({"type":"closed-replica","scope":state.scope,"proof_stamp":proof["stamp"],
        "covered":covered,"covered_hash":proof["covered_hash"],"copies":copies}),
        "stamp",
    )
}
pub(super) fn validate_replica(
    scope: &Scope,
    proof: &V,
    replica: &V,
) -> Result<Vec<(String, Vec<u8>)>> {
    check_proof(scope, proof, false)?;
    ensure!(scope.profile != "local", "LOCAL_BACKUP_QUARANTINE");
    check(replica, "stamp")?;
    fields(
        replica,
        &[
            "type",
            "scope",
            "proof_stamp",
            "covered",
            "covered_hash",
            "copies",
            "stamp",
        ],
    )?;
    ensure!(
        replica["type"] == "closed-replica"
            && Scope::parse(&replica["scope"])? == *scope
            && replica["proof_stamp"] == proof["stamp"]
            && replica["covered"] == proof["covered"]
            && replica["covered_hash"] == proof["covered_hash"],
        "REPLICA_BINDING"
    );
    let copies = replica["copies"].as_array().context("REPLICA_LIST")?;
    ensure!(copies.len() <= 32, "REPLICA_LIMIT");
    let mut descriptors = Vec::new();
    let mut output = Vec::new();
    for item in copies {
        fields(item, &["object", "bytes_hex"])?;
        let object = &item["object"];
        let name = id(object, "id")?;
        ensure!(name != "V5", "V5_REQUIRES_ATTESTATION");
        let data = copy_bytes(object, &item["bytes_hex"])?;
        descriptors.push(object);
        output.push((name.to_string(), data));
    }
    ensure!(
        proof["replica_manifest"] == digest(&json!(descriptors))?,
        "REPLICA_MANIFEST"
    );
    Ok(output)
}

fn validate_audit(events: &[V], scope: &Scope) -> Result<()> {
    for event in events {
        ensure!(
            event["type"] == "v5-loss"
                && Scope::parse(&event["scope"])? == *scope
                && event["id"] == "V5",
            "LOSS_LOG"
        );
    }
    Ok(())
}
pub(super) fn read_only_gap(scope: &Scope) -> Result<Option<String>> {
    if scope.profile != "team" {
        return Ok(None);
    }
    let Some((marker, events)) = Log::read_audit(scope)? else {
        return Ok(None);
    };
    validate_audit(&events, scope)?;
    Ok(Some(marker))
}
fn needs_loss(missing: bool, previous: Option<&str>, proof: &V) -> bool {
    missing && previous.is_none_or(|last| proof["repair"]["attestation"]["primary_gap"] == last)
}
fn loss_event(scope: &Scope, proof: &V) -> V {
    let mut event = json!({"type":"v5-loss","scope":scope,"id":"V5","open":proof["open"],
        "observed_epoch":proof["epoch"],"proof_stamp":proof["stamp"]});
    if proof["open"] == false {
        event["closed_epoch"] = proof["epoch"].clone();
    }
    event
}
/// Record a primary-side gap even if a later offline copy restores the file.
/// This evidence lives outside catalog.log, whose positions must stay exact.
pub(super) fn primary_gap(scope: &Scope, proof: &V) -> Result<Option<String>> {
    if scope.profile != "team" {
        return Ok(None);
    }
    let missing = !disk::verify("V5")?;
    if !missing {
        return read_only_gap(scope);
    }
    let (mut log, events, _) = Log::open(AUDIT, Some(scope.clone()), true)?;
    validate_audit(&events, scope)?;
    let previous = (!events.is_empty()).then_some(log.last.as_str());
    if needs_loss(missing, previous, proof) {
        let event = log.event(loss_event(scope, proof))?;
        log.append(&event)?;
    } else {
        ensure!(!events.is_empty(), "LOSS_LOG");
    }
    Ok(Some(log.last))
}
pub(super) fn refusal(proof: &V, gap: Option<&str>) -> Option<&'static str> {
    if proof["repair"]["pending"] == true {
        return Some("REPAIR_PENDING");
    }
    if gap.is_some_and(|last| proof["repair"]["attestation"]["primary_gap"] != last) {
        return Some("REPAIR_REQUIRED");
    }
    None
}
pub(super) fn permitted(proof: &V, gap: Option<&str>) -> Result<()> {
    if let Some(code) = refusal(proof, gap) {
        bail!(code);
    }
    if let Some(marker) = gap {
        let attestation = &proof["repair"]["attestation"];
        check(attestation, "stamp").context("REPAIR_REQUIRED")?;
        ensure!(
            attestation["primary_gap"] == marker
                && attestation["scope"] == proof["scope"]
                && attestation["object"] == disk::descriptor("V5")?,
            "REPAIR_REQUIRED"
        );
    }
    Ok(())
}
/// The attestation belongs to its own covered history. A later legitimate
/// decision need not duplicate it and cannot redefine its original version.
pub(super) fn active(scope: &Scope, records: &[V], proof: &V, gap: Option<&str>) -> Result<()> {
    permitted(proof, gap)?;
    let repair = &proof["repair"];
    if repair.is_null() {
        return Ok(());
    }
    let att = &repair["attestation"];
    validate_attestation(att)?;
    let covered = n(att, "covered")?;
    let authority = n(att, "authority_epoch")?;
    ensure!(
        scope.profile == "team"
            && repair["phase"] == "attested"
            && repair["pending"] == false
            && repair["gap"] == att["gap"]
            && repair["primary_gap"] == att["primary_gap"]
            && authority > n(att, "closed_epoch")?
            && authority <= n(proof, "max_epoch")?
            && n(att, "closed_epoch")? <= n(proof, "epoch")?
            && (proof["open"] != true || authority <= n(proof, "epoch")?)
            && n(att, "frozen")? <= covered
            && covered <= n(proof, "covered")?
            && n(repair, "attestation_end")? <= n(proof, "journal_end")?
            && att["covered_hash"] == prefix_hash(scope, records, covered)?
            && att["frozen_hash"] == prefix_hash(scope, records, n(att, "frozen")?)?,
        "REPAIR_ANCESTRY"
    );
    validate_origin(scope, records, covered, att)
}
fn original(scope: &Scope, records: &[V], covered: u64) -> Result<(u64, String, u64)> {
    let pin = records.iter().rev().find(|r| {
        r["cmd"]["kind"] == "pin"
            && r["cmd"]["id"] == "V5"
            && r["end"].as_u64().is_some_and(|end| end <= covered)
    });
    if let Some(pin) = pin {
        checked_record(pin, scope)?;
        ensure!(
            pin["objects"] == json!([disk::descriptor("V5")?]),
            "PIN_BINDING"
        );
        Ok((n(pin, "end")?, s(pin, "marker")?.into(), n(pin, "epoch")?))
    } else {
        // Genesis explicitly contains V5 in this synthetic profile. Its digest
        // identifies an obligation, never an available source of object bytes.
        Ok((BASE, scope.genesis()?, 7))
    }
}
pub(super) fn validate_origin(scope: &Scope, records: &[V], covered: u64, data: &V) -> Result<()> {
    let (end, marker, epoch) = original(scope, records, covered)?;
    ensure!(
        Scope::parse(&data["scope"])? == *scope
            && data["id"] == "V5"
            && data["object"] == disk::descriptor("V5")?
            && data["original_end"] == end
            && data["original_marker"] == marker
            && data["original_epoch"] == epoch,
        "REPAIR_ORIGIN"
    );
    Ok(())
}
fn evidence(
    scope: &Scope,
    records: &[V],
    proof: &V,
    kind: &str,
    primary_gap: Option<&str>,
    data: Option<&[u8]>,
) -> Result<V> {
    check_proof(scope, proof, false)?;
    ensure!(scope.profile == "team", "REPAIR_PROFILE");
    let covered = n(proof, "covered")?;
    ensure!(
        prefix_hash(scope, records, covered)? == proof["covered_hash"],
        "REPAIR_PREFIX"
    );
    let (position, marker, epoch) = original(scope, records, covered)?;
    let object = disk::descriptor("V5")?;
    let encoded = data.map(hex::encode);
    if let Some(text) = &encoded {
        copy_bytes(&object, &json!(text))?;
    }
    Ok(
        json!({"type":kind,"id":"V5","scope":scope,"proof_stamp":proof["stamp"],
        "original_end":position,"original_marker":marker,"original_epoch":epoch,
        "closed_epoch":proof["epoch"],"max_epoch":proof["max_epoch"],"proposal":proof["proposal"],
        "covered":covered,"covered_hash":proof["covered_hash"],"frozen":proof["frozen"],"frozen_hash":proof["frozen_hash"],
        "journal_begin":proof["journal_end"],"journal_prev":proof["journal_hash"],
        "gap":proof["repair"]["gap"],"primary_gap":primary_gap,"object":object,"bytes_hex":encoded}),
    )
}
pub(super) fn report(scope: &Scope, records: &[V], proof: &V, gap: Option<&str>) -> Result<V> {
    let data = disk::actual("V5")?;
    seal(
        evidence(scope, records, proof, "v5-report", gap, data.as_deref())?,
        "stamp",
    )
}
fn optional_gap(data: &V) -> Result<Option<&str>> {
    if data["primary_gap"].is_null() {
        return Ok(None);
    }
    let stamp = s(data, "primary_gap")?;
    ensure!(
        stamp.len() == 64 && stamp.bytes().all(|c| c.is_ascii_hexdigit()),
        "LOSS_BINDING"
    );
    Ok(Some(stamp))
}
pub(super) fn verify_report(
    scope: &Scope,
    records: &[V],
    proof: &V,
    report: &V,
) -> Result<Option<Vec<u8>>> {
    check(report, "stamp")?;
    let gap = optional_gap(report)?;
    let data = if report["bytes_hex"].is_null() {
        ensure!(gap.is_some(), "LOSS_BINDING");
        None
    } else {
        Some(copy_bytes(&report["object"], &report["bytes_hex"])?)
    };
    let expected = seal(
        evidence(scope, records, proof, "v5-report", gap, data.as_deref())?,
        "stamp",
    )?;
    ensure!(expected == *report, "REPORT_BINDING");
    let unacknowledged = gap.is_some_and(|g| proof["repair"]["attestation"]["primary_gap"] != g);
    ensure!(
        proof["repair"]["pending"] == true || unacknowledged,
        "NO_REPAIR_REQUIRED"
    );
    Ok(data)
}
pub(super) fn source(scope: &Scope, records: &[V], proof: &V, data: &[u8]) -> Result<V> {
    let binding = &proof["repair"];
    ensure!(
        binding["pending"] == true && binding["phase"] == "copy",
        "REPAIR_NOT_STARTED"
    );
    let gap = optional_gap(binding)?;
    seal(
        evidence(scope, records, proof, "v5-source", gap, Some(data))?,
        "stamp",
    )
}
fn verification(scope: &Scope, records: &[V], proof: &V, data: &[u8]) -> Result<V> {
    let source = source(scope, records, proof, data)?;
    let mut note = evidence(
        scope,
        records,
        proof,
        "v5-verified",
        optional_gap(&source)?,
        Some(data),
    )?;
    note["source_stamp"] = source["stamp"].clone();
    seal(note, "stamp")
}
pub(super) fn apply_copy(
    scope: &Scope,
    records: &[V],
    proof: &V,
    received: &V,
    gap: Option<&str>,
) -> Result<V> {
    check(received, "stamp")?;
    let data = copy_bytes(&received["object"], &received["bytes_hex"])?;
    ensure!(
        optional_gap(received)? == gap && source(scope, records, proof, &data)? == *received,
        "SOURCE_BINDING"
    );
    disk::install("V5", &data)?;
    let readback = disk::actual("V5")?.context("MISSING_OBJECT")?;
    verification(scope, records, proof, &readback)
}
pub(super) fn attestation(
    scope: &Scope,
    records: &[V],
    proof: &V,
    verified: &V,
    epoch: u64,
) -> Result<V> {
    let readback = disk::actual("V5")?.context("MISSING_OBJECT")?;
    attested_readback(scope, records, proof, verified, epoch, &readback)
}
fn attested_readback(
    scope: &Scope,
    records: &[V],
    proof: &V,
    verified: &V,
    epoch: u64,
    readback: &[u8],
) -> Result<V> {
    ensure!(
        verification(scope, records, proof, readback)? == *verified,
        "REPAIR_VERIFICATION"
    );
    let mut data = evidence(
        scope,
        records,
        proof,
        "v5-attestation",
        optional_gap(verified)?,
        Some(readback),
    )?;
    data["authority_epoch"] = json!(epoch);
    data["source_stamp"] = verified["source_stamp"].clone();
    data["verified_stamp"] = verified["stamp"].clone();
    seal(data, "stamp")
}
pub(super) fn validate_attestation(data: &V) -> Result<()> {
    check(data, "stamp")?;
    ensure!(data["type"] == "v5-attestation", "ATTESTATION_TYPE");
    copy_bytes(&data["object"], &data["bytes_hex"])?;
    let mut verified = data.clone();
    for key in ["stamp", "authority_epoch", "verified_stamp"] {
        verified
            .as_object_mut()
            .context("ATTESTATION_TYPE")?
            .remove(key);
    }
    verified["type"] = json!("v5-verified");
    ensure!(
        digest(&verified)? == data["verified_stamp"],
        "REPAIR_VERIFICATION"
    );
    verified
        .as_object_mut()
        .context("ATTESTATION_TYPE")?
        .remove("source_stamp");
    verified["type"] = json!("v5-source");
    ensure!(digest(&verified)? == data["source_stamp"], "SOURCE_BINDING");
    Ok(())
}

/// During closed takeover P.export(begin=covered,proof) may transfer bytes for
/// that one surviving record only. Without proof the old metadata API remains.
/// W.reconcile accepts copies only against the current closed predecessor.
fn transfer_item(scope: &Scope, proof: &V, record: &V, object: &V, data: &[u8]) -> Result<V> {
    seal(
        json!({"object":object,"bytes_hex":hex::encode(data),"scope":scope,
        "proof_stamp":proof["stamp"],"begin":record["begin"],"end":record["end"],
        "marker":record["marker"]}),
        "stamp",
    )
}
fn transfer_context(scope: &Scope, proof: &V, record: &V) -> Result<()> {
    check_proof(scope, proof, false)?;
    checked_record(record, scope)?;
    ensure!(
        scope.profile != "local"
            && record["epoch"] == proof["epoch"]
            && record["begin"] == proof["covered"]
            && record["prev"] == proof["covered_hash"]
            && record["objects"] == disk::objects(&record["cmd"])?,
        "COPY_PREFIX"
    );
    ensure!(
        n(record, "end")? <= n(proof, "tip")?
            || (proof["pending"].is_string()
                && proof["pending"] == record["ticket_stamp"]
                && proof["tip"] == record["begin"]),
        "COPY_INTENT"
    );
    Ok(())
}
fn copy_required(state: &State, proof: &V, name: &str) -> Result<bool> {
    // A later catalog decision may retire this version. Until independent
    // coverage reaches it the predecessor still owes the bytes.
    Ok(name != "V5" && !state.custody.retired(name, n(proof, "covered")?))
}
pub(super) fn transaction_copies(state: &State, proof: &V, record: &V) -> Result<V> {
    transfer_context(&state.scope, proof, record)?;
    let mut copies = Vec::new();
    for object in record["objects"].as_array().context("OBJECT_LIST")? {
        let name = id(object, "id")?;
        if !copy_required(state, proof, name)? {
            continue;
        }
        ensure!(state.versions.contains(name), "COPY_VERSION");
        let data = disk::actual(name)?.context("MISSING_OBJECT")?;
        copies.push(transfer_item(&state.scope, proof, record, object, &data)?);
    }
    Ok(V::Array(copies))
}
pub(super) fn reconcile_copies(state: &State, proof: &V, record: &V, copies: &V) -> Result<()> {
    transfer_context(&state.scope, proof, record)?;
    let entries = copies.as_array().context("COPY_LIST")?;
    let objects = record["objects"].as_array().context("OBJECT_LIST")?;
    ensure!(entries.len() <= objects.len(), "COPY_COUNT");
    let mut imports = BTreeMap::new();
    for item in entries {
        let object = &item["object"];
        let name = id(object, "id")?;
        ensure!(
            name != "V5"
                && objects.contains(object)
                && state.versions.contains(name)
                && !state.custody.retired(name, n(record, "end")?),
            "COPY_VERSION"
        );
        let bytes = copy_bytes(object, &item["bytes_hex"])?;
        ensure!(
            *item == transfer_item(&state.scope, proof, record, object, &bytes)?,
            "COPY_BINDING"
        );
        ensure!(imports.insert(name, bytes).is_none(), "DUPLICATE_COPY");
    }
    for (name, data) in imports {
        disk::install(name, &data)?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn test_record(scope: &Scope, cmd: V) -> Result<V> {
    let genesis = scope.genesis()?;
    let auth = Auth::from(&json!({"epoch":7}), scope)?;
    let objects = disk::objects(&cmd)?;
    let mut frame = json!({"type":"transaction","scope":scope,"cmd":cmd,"auth":auth,"epoch":7,
        "objects":objects,"begin":BASE,"end":BASE,"marker":EMPTY,"prev":genesis,
        "covered_before":BASE,"covered_hash":genesis,"ticket_stamp":EMPTY});
    for _ in 0..4 {
        let end = BASE + bytes(&frame)?.len() as u64 + 1;
        if frame["end"] == end {
            break;
        }
        frame["end"] = json!(end);
    }
    frame.as_object_mut().context("FRAME")?.remove("marker");
    let record = seal(frame, "marker")?;
    checked_record(&record, scope)?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn closed(scope: &Scope) -> Result<V> {
        let genesis = scope.genesis()?;
        let objects = json!([disk::descriptor("H0")?]);
        Ok(
            json!({"type":"checkpoint","scope":scope,"epoch":7,"max_epoch":7,"proposal":null,
            "tip":BASE,"tip_hash":genesis,"covered":BASE,"covered_hash":genesis,
            "frozen":BASE,"frozen_hash":genesis,"journal_end":2400,"journal_hash":EMPTY,
            "open":false,"missing":[],"replica_manifest":digest(&objects)?}),
        )
    }
    fn restamp(mut value: V) -> Result<V> {
        value.as_object_mut().context("OBJECT")?.remove("stamp");
        seal(value, "stamp")
    }
    #[test]
    fn open_loss_persists_through_replacement_and_is_not_duplicated() -> Result<()> {
        let scope = Scope::new("open-loss", "team")?;
        let mut value = closed(&scope)?;
        value["open"] = json!(true);
        let proof = seal(value, "stamp")?;
        assert!(needs_loss(true, None, &proof));
        let entry = loss_event(&scope, &proof);
        assert_eq!(entry["observed_epoch"], 7);
        assert_eq!(entry["open"], true);
        assert_eq!(entry["proof_stamp"], proof["stamp"]);
        assert!(entry.get("closed_epoch").is_none());
        assert!(!needs_loss(true, Some(EMPTY), &proof));
        assert!(!needs_loss(false, Some(EMPTY), &proof));
        assert_eq!(refusal(&proof, Some(EMPTY)), Some("REPAIR_REQUIRED"));
        assert!(active(&scope, &[], &proof, Some(EMPTY)).is_err());
        let closed = seal(closed(&scope)?, "stamp")?;
        assert!(active(&scope, &[], &closed, Some(EMPTY)).is_err());
        Ok(())
    }
    #[test]
    fn active_repair_keeps_its_original_prefix_after_new_pin() -> Result<()> {
        let scope = Scope::new("active-repair", "team")?;
        let mut raw = closed(&scope)?;
        raw["repair"] = json!({"pending":true,"phase":"copy","gap":EMPTY,"primary_gap":EMPTY});
        let proof = seal(raw, "stamp")?;
        let verified = verification(&scope, &[], &proof, b"V5")?;
        let att = attested_readback(&scope, &[], &proof, &verified, 8, b"V5")?;
        assert_eq!(att["original_end"], BASE);
        let mut pin = test_record(&scope, json!({"kind":"pin","id":"V5"}))?;
        pin["epoch"] = json!(8);
        pin["auth"]["epoch"] = json!(8);
        pin.as_object_mut().context("TEST")?.remove("marker");
        let pin = seal(pin, "marker")?;
        checked_record(&pin, &scope)?;
        let records = [pin.clone()];
        let mut now = closed(&scope)?;
        now["open"] = json!(true);
        now["epoch"] = json!(8);
        now["max_epoch"] = json!(8);
        now["tip"] = pin["end"].clone();
        now["tip_hash"] = pin["marker"].clone();
        now["covered"] = pin["end"].clone();
        now["covered_hash"] = pin["marker"].clone();
        now["journal_end"] = json!(4100);
        now["repair"] = json!({"pending":false,"phase":"attested","gap":EMPTY,
            "primary_gap":EMPTY,"attestation":att,"attestation_end":3800});
        let mut now = seal(now, "stamp")?;
        active(&scope, &records, &now, Some(EMPTY))?;
        assert!(needs_loss(true, Some(EMPTY), &now));
        now["repair"]["pending"] = json!(true);
        assert_eq!(refusal(&now, Some(EMPTY)), Some("REPAIR_PENDING"));
        active(&scope, &records, &now, Some(EMPTY)).expect_err("new observed gap");
        Ok(())
    }
    #[test]
    fn later_uncovered_retirement_does_not_suppress_an_earlier_copy() -> Result<()> {
        let scope = Scope::new("delayed-retirement", "retention")?;
        let mut state = State::new(&scope);
        let mut auth = Auth::from(&json!({"epoch":7,"tick":170}), &scope)?;
        state.apply(&json!({"kind":"pin","id":"V20"}), &auth, 1100, EMPTY, BASE)?;
        auth.tick = 180;
        for (kind, id, end) in [
            ("expire", "V20", 1200),
            ("replace", "R21", 1300),
            ("retire", "V20", 1400),
        ] {
            state.apply(&json!({"kind":kind,"id":id}), &auth, end, EMPTY, BASE)?;
        }
        assert!(state.custody.retired("V20", 1400));
        let mut proof = closed(&scope)?;
        for end in [BASE, 1100, 1200, 1300] {
            proof["covered"] = json!(end);
            assert!(copy_required(&state, &proof, "V20")?);
        }
        proof["covered"] = json!(1400);
        assert!(!copy_required(&state, &proof, "V20")?);
        assert!(!copy_required(&state, &proof, "V5")?);
        Ok(())
    }
    #[test]
    fn ordinary_replica_rejects_wrong_bytes_versions_placement_and_scope() -> Result<()> {
        let scope = Scope::new("replica-a", "team")?;
        let proof = seal(closed(&scope)?, "stamp")?;
        let replica = seal(
            json!({"type":"closed-replica","scope":scope,"proof_stamp":proof["stamp"],
            "covered":BASE,"covered_hash":scope.genesis()?,
            "copies":[{"object":disk::descriptor("H0")?,"bytes_hex":hex::encode(b"H0")}]}),
            "stamp",
        )?;
        assert_eq!(
            validate_replica(&scope, &proof, &replica)?,
            vec![("H0".to_string(), b"H0".to_vec())]
        );
        let mut wrong = replica.clone();
        wrong["copies"][0]["bytes_hex"] = json!("0000");
        assert!(validate_replica(&scope, &proof, &restamp(wrong)?).is_err());
        let mut wrong = replica.clone();
        wrong["copies"][0]["object"]["placement"] = json!("data/blob_H1.dat");
        assert!(validate_replica(&scope, &proof, &restamp(wrong)?).is_err());
        let mut wrong = replica.clone();
        wrong["copies"][0] =
            json!({"object":disk::descriptor("V5")?,"bytes_hex":hex::encode(b"V5")});
        assert!(validate_replica(&scope, &proof, &restamp(wrong)?).is_err());
        let mut wrong = replica.clone();
        wrong["scope"]["world"] = json!("replica-b");
        assert!(validate_replica(&scope, &proof, &restamp(wrong)?).is_err());
        let mut wrong = replica;
        wrong["copies"] = json!([]);
        assert!(validate_replica(&scope, &proof, &restamp(wrong)?).is_err());
        Ok(())
    }
    #[test]
    fn genesis_and_covered_pin_are_distinct_repair_origins() -> Result<()> {
        let scope = Scope::new("pin-proof", "team")?;
        let pin = test_record(&scope, json!({"kind":"pin","id":"V5"}))?;
        let records = vec![pin.clone()];
        assert_eq!(
            original(&scope, &records, BASE)?,
            (BASE, scope.genesis()?, 7)
        );
        let end = n(&pin, "end")?;
        let mut raw = closed(&scope)?;
        for name in ["covered", "tip", "frozen"] {
            raw[name] = json!(end);
        }
        for name in ["covered_hash", "tip_hash", "frozen_hash"] {
            raw[name] = pin["marker"].clone();
        }
        raw["repair"] = json!({"pending":true,"phase":"copy","gap":EMPTY,"primary_gap":EMPTY});
        let proof = seal(raw, "stamp")?;
        let verified = verification(&scope, &records, &proof, b"V5")?;
        assert_eq!(verified["original_end"], end);
        assert_eq!(verified["original_marker"], pin["marker"]);
        let att = attested_readback(&scope, &records, &proof, &verified, 8, b"V5")?;
        validate_attestation(&att)?;
        validate_origin(&scope, &records, end, &att)?;
        assert!(attested_readback(&scope, &records, &proof, &verified, 8, b"V6").is_err());
        let mut old = proof.clone();
        old["max_epoch"] = json!(9);
        assert!(attested_readback(&scope, &records, &restamp(old)?, &verified, 10, b"V5").is_err());
        let mut wrong = att.clone();
        wrong["original_end"] = json!(BASE);
        assert!(validate_origin(&scope, &records, end, &wrong).is_err());
        assert!(validate_attestation(&restamp(wrong)?).is_err());
        assert!(permitted(&proof, Some(EMPTY)).is_err());
        let mut current = proof;
        current["repair"] = json!({"pending":false,"attestation":att});
        permitted(&current, Some(EMPTY))?;
        assert!(permitted(&current, Some("different-gap")).is_err());
        Ok(())
    }
    #[test]
    fn repaired_bytes_alone_do_not_cancel_a_recorded_loss() -> Result<()> {
        let scope = Scope::new("durable-loss", "team")?;
        let base = closed(&scope)?;
        let proof = seal(base.clone(), "stamp")?;
        assert!(permitted(&proof, Some(EMPTY)).is_err());
        let mut pending = base;
        pending["repair"] = json!({"pending":true,"phase":"missing","gap":EMPTY});
        let proof = seal(pending, "stamp")?;
        assert!(permitted(&proof, None).is_err());
        let absent = seal(
            evidence(&scope, &[], &proof, "v5-report", Some(EMPTY), None)?,
            "stamp",
        )?;
        assert!(verify_report(&scope, &[], &proof, &absent)?.is_none());
        let present = seal(
            evidence(&scope, &[], &proof, "v5-report", Some(EMPTY), Some(b"V5"))?,
            "stamp",
        )?;
        assert_eq!(
            verify_report(&scope, &[], &proof, &present)?.as_deref(),
            Some(b"V5".as_slice())
        );
        let mut changed = present;
        changed["closed_epoch"] = json!(8);
        assert!(verify_report(&scope, &[], &proof, &restamp(changed)?).is_err());
        Ok(())
    }
}
