//! An inert, append-only recipient journal, isolated from the primary catalog.
//! A transport departure and a recipient acceptance are deliberately two events.
use super::*;

pub(super) fn verify_receipt(scope: &Scope, key: &str, marker: &str, receipt: &V) -> Result<()> {
    check(receipt, "stamp")?;
    ensure!(
        receipt["type"] == "receipt"
            && Scope::parse(&receipt["scope"])? == *scope
            && receipt["id"] == key
            && receipt["emit_marker"] == marker
            && s(receipt, "departure_stamp")?.len() == 64,
        "RECIPIENT_MISMATCH"
    );
    Ok(())
}
pub(super) struct Sink {
    log: Log,
    departures: BTreeMap<String, V>,
    receipts: BTreeMap<String, V>,
}
impl Sink {
    pub fn load(log: Log, events: Vec<V>) -> Result<Self> {
        let mut out = Self {
            log,
            departures: BTreeMap::new(),
            receipts: BTreeMap::new(),
        };
        for event in events {
            ensure!(event["type"] == "recipient-event", "TRANSPORT_EVENT");
            let item = &event["payload"];
            check(item, "stamp")?;
            let key = id(item, "id")?;
            ensure!(
                Scope::parse(&item["scope"])? == out.log.scope,
                "RECIPIENT_SCOPE"
            );
            match s(item, "type")? {
                "departure" => ensure!(
                    out.departures.insert(key.into(), item.clone()).is_none(),
                    "DUPLICATE_DEPARTURE"
                ),
                "receipt" => {
                    let departure = out.departures.get(key).context("UNMATCHED_DEPARTURE")?;
                    verify_receipt(&out.log.scope, key, s(departure, "emit_marker")?, item)?;
                    ensure!(
                        item["departure_stamp"] == departure["stamp"]
                            && out.receipts.insert(key.into(), item.clone()).is_none(),
                        "UNMATCHED_RECEIPT"
                    );
                }
                _ => bail!("TRANSPORT_EVENT"),
            }
        }
        Ok(out)
    }
    fn append(&mut self, payload: &V) -> Result<()> {
        let event = self
            .log
            .event(json!({"type":"recipient-event","payload":payload}))?;
        self.log.append(&event)
    }
    fn depart(&mut self, q: &V) -> Result<V> {
        let p = &q["proof"];
        check_proof(&self.log.scope, p, true)?;
        check_epoch(q, p)?;
        // An open checkpoint can be fenced by an observed V5 loss even if the
        // file has since been put back. Only a closed reattestation clears it.
        repair::permitted(p, None)?;
        let r = &q["record"];
        checked_record(r, &self.log.scope)?;
        ensure!(
            p["pending"].is_null()
                && p["missing"].as_array().is_some_and(Vec::is_empty)
                && r["epoch"] == p["epoch"]
                && r["marker"] == p["tip_hash"]
                && r["end"] == p["tip"]
                && n(r, "covered_before")? <= n(p, "covered")?
                && r["cmd"]["kind"] == "emit",
            "SEND_FENCED"
        );
        let key = id(&r["cmd"], "id")?;
        ensure!(
            matches!(key, "d0" | "D1" | "D8") && !self.departures.contains_key(key),
            "ALREADY_DEPARTED"
        );
        let require = flag(q, "require_fence", false)?;
        let instrumented = flag(q, "instrumented", true)?;
        ensure!(!require || instrumented, "FENCE_UNSUPPORTED");
        let a = Auth::from(q, &self.log.scope)?;
        a.lease()?;
        let old: Auth = serde_json::from_value(r["auth"].clone()).context("SEND_AUTH")?;
        ensure!(
            a.actor == old.actor
                && a.epoch == old.epoch
                && a.grant == old.grant
                && a.control == old.control
                && a.fence == old.fence
                && a.tick >= old.tick
                && a.tick < old.lease_until
                && a.tick < old.grant_until,
            "SEND_FENCED"
        );
        if instrumented {
            ensure!(
                num(q, "final_fence", a.fence)? == a.fence
                    && num(q, "final_control", a.control)? == a.control,
                "FINAL_FENCE"
            );
        }
        let departure = seal(
            json!({"type":"departure","scope":self.log.scope,"id":key,"epoch":a.epoch,
            "tick":a.tick,"fence":a.fence,"instrumented":instrumented,"emit_marker":r["marker"],
            "emit_end":r["end"],"sink_begin":self.log.end}),
            "stamp",
        )?;
        self.append(&departure)?;
        self.departures.insert(key.into(), departure.clone());
        Ok(reply("DEPARTED", json!({"departure":departure})))
    }
    pub fn step(&mut self, q: &V) -> Result<V> {
        self.log.unchanged()?;
        match s(q, "op")? {
            "init" | "status" => Ok(reply(
                "SINK",
                json!({"departures":self.departures.values().collect::<Vec<_>>(),
                "receipts":self.receipts.values().collect::<Vec<_>>(),"tip":self.log.end}),
            )),
            "depart" => self.depart(q),
            "accept" => {
                let key = id(q, "id")?;
                let departure = self.departures.get(key).context("NO_DEPARTURE")?;
                if let Some(receipt) = self.receipts.get(key) {
                    return Ok(reply("EXISTING", json!({"receipt":receipt})));
                }
                let receipt = seal(
                    json!({"type":"receipt","scope":self.log.scope,"id":key,"departure_stamp":departure["stamp"],
                    "emit_marker":departure["emit_marker"],"sink_begin":self.log.end}),
                    "stamp",
                )?;
                self.append(&receipt)?;
                self.receipts.insert(key.into(), receipt.clone());
                Ok(reply("ACCEPTED", json!({"receipt":receipt})))
            }
            _ => bail!("SINK_OPERATION"),
        }
    }
}
