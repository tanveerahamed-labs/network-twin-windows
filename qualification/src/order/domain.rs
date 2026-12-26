//! Deterministic transition rules used by both the primary and independent replay.
use super::*;
use handoff::Handoffs;
use retention::Custody;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Auth {
    pub actor: String,
    pub epoch: u64,
    pub tick: u64,
    pub grant: u64,
    pub control: u64,
    pub fence: u64,
    pub grant_until: u64,
    pub lease_until: u64,
}
impl Auth {
    pub fn from(q: &V, scope: &Scope) -> Result<Self> {
        ensure_time(q)?;
        for (key, expected) in [
            ("cluster", "K1"),
            ("history", "L1"),
            ("branch", "north"),
            ("network", "N1"),
            ("run", "J1"),
        ] {
            ensure!(opt(q, key, expected)? == expected, "REQUEST_SCOPE");
        }
        if q["op"] != "file" {
            ensure!(opt(q, "tenant", "T1")? == "T1", "REQUEST_SCOPE");
        }
        let file = scope.profile == "file";
        let actor = opt(q, "actor", if file { "Reader8" } else { "operator" })?;
        let auth = Self {
            actor: actor.into(),
            epoch: n(q, "epoch")?,
            tick: num(
                q,
                "tick",
                if file || scope.profile == "transfer" {
                    140
                } else {
                    170
                },
            )?,
            grant: num(q, "grant", 3)?,
            control: num(q, "control", 5)?,
            fence: num(q, "fence", 11)?,
            grant_until: num(q, "grant_until", 220)?,
            lease_until: num(q, "lease_until", 220)?,
        };
        auth.current()?;
        Ok(auth)
    }
    pub fn current(&self) -> Result<()> {
        ensure!(
            valid_id(&self.actor) && self.epoch >= 7 && self.fence == 11,
            "GUARD_MISMATCH"
        );
        ensure!(self.tick < self.grant_until, "GRANT_EXPIRED");
        Ok(())
    }
    pub fn lease(&self) -> Result<()> {
        ensure!(self.tick < self.lease_until, "LEASE_EXPIRED");
        Ok(())
    }
}
#[derive(Clone, Debug)]
struct Claim {
    effect: &'static str,
    claim_end: u64,
    auth: Auth,
    emit_end: Option<u64>,
    emit_marker: Option<String>,
    confirm_end: Option<u64>,
}
impl Claim {
    fn status(&self, covered: u64, state: &State, epoch: u64) -> V {
        let stale = self.auth.epoch != epoch
            || self.auth.grant != state.grant
            || self.auth.control != state.control;
        json!({"effect":self.effect,"claim_end":self.claim_end,"emit_end":self.emit_end,"confirm_end":self.confirm_end,
            "covered":self.claim_end<=covered,"suppressed":self.emit_end.is_none() && (stale || state.cancel.is_some()),
            "reconcile":self.confirm_end.is_none() && (self.emit_end.is_some() || self.auth.epoch!=epoch)})
    }
}
#[derive(Clone, Debug)]
pub(super) struct State {
    pub scope: Scope,
    pub grant: u64,
    pub control: u64,
    cancel: Option<u64>,
    heads: Vec<(String, u64)>,
    baseline: u64,
    claims: BTreeMap<String, Claim>,
    assignment: u64,
    assigned_end: u64,
    consumed: Option<u64>,
    receipts: BTreeMap<String, u64>,
    outbound: BTreeSet<String>,
    pub versions: BTreeSet<String>,
    pub custody: Custody,
    pub transfers: Handoffs,
    versioned_queue: bool,
}
impl State {
    pub fn new(scope: &Scope) -> Self {
        Self {
            scope: scope.clone(),
            grant: 3,
            control: 5,
            cancel: None,
            heads: vec![("H0".into(), BASE)],
            baseline: 1,
            claims: BTreeMap::new(),
            assignment: 0,
            assigned_end: 0,
            consumed: None,
            receipts: BTreeMap::new(),
            outbound: BTreeSet::new(),
            versions: disk::initial(scope)
                .into_iter()
                .map(str::to_string)
                .collect(),
            custody: Custody::new(&scope.profile),
            transfers: Handoffs::default(),
            versioned_queue: false,
        }
    }
    pub fn missing(&self, covered: u64) -> Result<BTreeSet<String>> {
        let mut missing = BTreeSet::new();
        for key in &self.versions {
            if !self.custody.retired(key, covered) && !disk::verify(key)? {
                missing.insert(key.clone());
            }
        }
        Ok(missing)
    }
    pub fn auth(&self, a: &Auth) -> Result<()> {
        a.current()?;
        ensure!(self.grant == a.grant, "GRANT_STALE");
        ensure!(self.control == a.control, "CONTROL_STALE");
        ensure!(a.actor != "V" || self.grant == 3, "ACTOR_REVOKED");
        Ok(())
    }
    fn head(&self, bound: u64) -> (&str, u64) {
        self.heads
            .iter()
            .rev()
            .find(|(_, p)| *p <= bound)
            .map(|(k, p)| (k.as_str(), *p))
            .unwrap_or(("H0", BASE))
    }
    fn generation(name: &str) -> u64 {
        match name {
            "H0" => 20,
            "H2" => 22,
            _ => 21,
        }
    }
    fn publication(&self) -> Option<u64> {
        self.heads
            .iter()
            .find(|(key, _)| key == "H1")
            .map(|(_, pos)| *pos)
    }
    pub fn read_head(&self, q: &V, covered: u64, records: &[V]) -> Result<V> {
        let requested = id(q, "id")?;
        let reader = opt(q, "reader", "U")?;
        ensure!(
            matches!(reader, "U" | "V") && !(reader == "V" && self.grant != 3),
            "READER_DENIED"
        );
        let lag = num(q, "lag", covered)?;
        ensure!(lag <= covered, "LAG_NOT_COVERED");
        prefix_hash(&self.scope, records, lag)?;
        let (root, end) = self
            .heads
            .iter()
            .find(|(key, pos)| key == requested && *pos <= lag)
            .map(|(k, p)| (k.as_str(), *p))
            .unwrap_or_else(|| self.head(lag));
        ensure!(disk::verify(root)?, "MISSING_OBJECT");
        let route = if root == "H0" { "A" } else { "B" };
        Ok(reply(
            "READ",
            json!({"reader":reader,"id":requested,"requested":requested==root,
            "root":root,"end":end,"generation":Self::generation(root),"route":route,
            "a":if route=="A" {"deny"} else {"permit"},"b":if route=="B" {"deny"} else {"permit"},
            "vector":["p0","p1"],"policy_ref":format!("{root}-{route}-deny")}),
        ))
    }
    pub fn notify(&self, key: &str, covered: u64, records: &[V]) -> Result<V> {
        let (_, end) = self
            .heads
            .iter()
            .find(|(name, p)| name == key && *p <= covered && *p > BASE)
            .context("PUBLICATION_PENDING")?;
        Ok(reply(
            "NOTIFIABLE",
            json!({"id":key,"end":end,"marker":prefix_hash(&self.scope,records,*end)?}),
        ))
    }
    pub fn release(&self, key: &str, a: &Auth, covered: u64) -> Result<V> {
        self.auth(a)?;
        a.lease()?;
        let c = self.claims.get(key).context("NO_CLAIM")?;
        ensure!(c.claim_end <= covered, "CLAIM_UNCOVERED");
        ensure!(c.confirm_end.is_none(), "DELIVERY_CONFIRMED");
        ensure!(c.emit_end.is_none(), "RECONCILE_DELIVERY");
        ensure!(self.cancel.is_none(), "CANCELED");
        ensure!(
            a.epoch == c.auth.epoch
                && a.grant == c.auth.grant
                && a.control == c.auth.control
                && a.fence == c.auth.fence
                && a.actor == c.auth.actor,
            "CLAIM_FENCE"
        );
        ensure!(
            a.tick < c.auth.grant_until && a.tick < c.auth.lease_until,
            "CLAIM_EXPIRED"
        );
        Ok(reply(
            "RELEASE_ELIGIBLE",
            json!({"id":key,"eligible":true,"claim_end":c.claim_end,"effect":c.effect}),
        ))
    }
    fn file_binding() -> V {
        json!({"work":"W8","actor":"Reader8","environment":"local","tenant":"T1","profile":"P8","operation":"parse",
            "target":"Fixture8","argument":"a","observer":"O8","period":[10,20],"revision":5,"deadline":170,
            "limit":3,"grant":"g3","input":"F8","sha256":sha(b"FILE-F8"),"lease_until_inclusive":150})
    }
    pub fn file_check(&self, cmd: &V, a: &Auth) -> Result<()> {
        ensure!(
            self.scope.profile == "file" && a.actor == "Reader8",
            "FILE_AUTHORITY"
        );
        for (field, expected) in [
            ("target", "Fixture8"),
            ("argument", "a"),
            ("observer", "O8"),
            ("tenant", "T1"),
            ("payload", "FILE-F8"),
        ] {
            ensure!(opt(cmd, field, expected)? == expected, "FILE_BINDING");
        }
        ensure!(
            n(cmd, "generation")? == self.assignment && self.assignment > 0,
            "SUPERSEDED_ATTEMPT"
        );
        Ok(())
    }
    pub fn file_status(&self, covered: u64) -> V {
        let c = self.claims.get("D8");
        json!({"generation":self.assignment,"consume_end":self.consumed,"publication_end":self.publication(),
            "claim_end":c.map(|x|x.claim_end),"emit_end":c.and_then(|x|x.emit_end),"confirm_end":c.and_then(|x|x.confirm_end),
            "covered":self.consumed.is_some_and(|x|x<=covered),"binding":Self::file_binding()})
    }
    pub fn drained(&self, pending: usize) -> bool {
        self.transfers.drained() && self.outbound.is_empty() && pending == 0
    }
    pub fn status(&self, proof: &V, pending: usize, missing: &BTreeSet<String>) -> Result<V> {
        let epoch = n(proof, "epoch")?;
        let covered = n(proof, "covered")?;
        let (head, _) = self.head(u64::MAX);
        let (visible, _) = self.head(covered);
        let claims = self
            .claims
            .iter()
            .map(|(key, c)| (key, c.status(covered, self, epoch)))
            .collect::<BTreeMap<_, _>>();
        let outbox = self
            .heads
            .iter()
            .skip(1)
            .map(|(key, _)| key)
            .collect::<Vec<_>>();
        Ok(
            json!({"epoch":epoch,"tip":proof["tip"],"covered":covered,"head":head,"visible":visible,
            "generation":Self::generation(head),"visible_generation":Self::generation(visible),
            "canceled":self.cancel.is_some(),"cancel_end":self.cancel,"grant":self.grant,"control":self.control,
            "outbox":outbox,"claims":claims,"receipts":self.receipts,"outbound":self.outbound,
            "file":if self.scope.profile=="file" {self.file_status(covered)} else {V::Null},
            "accounting":self.transfers.accounting(pending),"retention":self.custody.status(missing),
            "baseline_generation":self.baseline}),
        )
    }
    pub fn existing(&self, cmd: &V, a: &Auth, covered: u64, records: &[V]) -> Result<Option<V>> {
        self.auth(a)?;
        let kind = s(cmd, "kind")?;
        if self.scope.profile == "transfer"
            && let Some(result) = self.transfers.repeat(cmd, covered)?
        {
            return Ok(Some(result));
        }
        if kind == "consume" {
            self.file_check(cmd, a)?;
        }
        if matches!(
            kind,
            "assign"
                | "consume"
                | "head"
                | "claim"
                | "cancel"
                | "confirm"
                | "slot"
                | "work"
                | "delivery"
                | "outbound"
                | "settle"
                | "delete"
                | "reclaim"
        ) {
            if kind == "assign" {
                ensure!(
                    n(cmd, "generation")? >= self.assignment,
                    "SUPERSEDED_ATTEMPT"
                );
            }
            if let Some(row) = records.iter().find(|r| r["cmd"] == *cmd) {
                return Ok(Some(reply(
                    "EXISTING",
                    json!({"record":row,"covered":n(row,"end")?<=covered}),
                )));
            }
        }
        Ok(None)
    }
    pub fn replay(&mut self, r: &V) -> Result<()> {
        checked_record(r, &self.scope)?;
        let cmd = &r["cmd"];
        let auth: Auth = serde_json::from_value(r["auth"].clone()).context("BAD_AUTH")?;
        ensure!(
            r["epoch"] == auth.epoch && disk::objects(cmd)? == r["objects"],
            "REPLAY_BINDING"
        );
        let rules = queue_rules(&self.scope, r)?;
        ensure!(
            !self.versioned_queue || rules == QueueRules::Current,
            "QUEUE_POLICY"
        );
        self.transition(
            cmd,
            &auth,
            n(r, "end")?,
            s(r, "marker")?,
            n(r, "covered_before")?,
            rules,
        )?;
        self.versioned_queue = rules == QueueRules::Current;
        Ok(())
    }
    pub fn apply(&mut self, cmd: &V, a: &Auth, end: u64, marker: &str, covered: u64) -> Result<()> {
        self.transition(cmd, a, end, marker, covered, QueueRules::Current)
    }
    fn transition(
        &mut self,
        cmd: &V,
        a: &Auth,
        end: u64,
        marker: &str,
        covered: u64,
        rules: QueueRules,
    ) -> Result<()> {
        self.auth(a)?;
        let kind = s(cmd, "kind")?;
        let file = self.scope.profile == "file";
        if matches!(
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
        ) {
            ensure!(self.cancel.is_none(), "CANCELED");
            a.lease()?;
        }
        match kind {
            "head" => {
                fields(cmd, &["kind", "id"])?;
                let key = id(cmd, "id")?;
                let parent = match key {
                    "H1" | "Hx" => "H0",
                    "H2" => "H1",
                    _ => bail!("INVALID_HEAD"),
                };
                ensure!(self.head(u64::MAX).0 == parent, "PARENT_CHANGED");
                ensure!(
                    self.outbound.is_empty() && self.transfers.drained(),
                    "UNSETTLED_WORK"
                );
                if file {
                    ensure!(
                        key == "H1"
                            && self.consumed.is_some_and(|p| p <= covered)
                            && a.actor == "Reader8",
                        "CONSUMPTION_PENDING"
                    );
                }
                self.heads.push((key.into(), end));
            }
            "baseline" => {
                fields(cmd, &["kind", "id", "generation"])?;
                ensure!(n(cmd, "generation")? == self.baseline, "BASELINE_STALE");
                ensure!(id(cmd, "id")? == self.head(covered).0, "BASELINE_PENDING");
                self.baseline += 1;
            }
            "cancel" => {
                fields(cmd, &["kind"])?;
                ensure!(self.cancel.is_none(), "ALREADY_CANCELED");
                if self.scope.profile == "transfer" {
                    self.transfers.cancel(end, marker, rules);
                }
                self.cancel = Some(end);
            }
            "revoke" | "control" => {
                fields(cmd, &["kind"])?;
                if kind == "revoke" {
                    self.grant += 1;
                } else {
                    self.control += 1;
                }
            }
            "claim" => {
                fields(cmd, &["kind", "id"])?;
                let key = id(cmd, "id")?;
                ensure!(!self.claims.contains_key(key), "ALREADY_CLAIMED");
                let effect = match key {
                    "d0" if self.scope.profile == "team" => "E0",
                    "D1" if self.scope.profile == "team"
                        && self.publication().is_some_and(|p| p <= covered) =>
                    {
                        "E1"
                    }
                    "D8" if file
                        && a.actor == "Reader8"
                        && self.publication().is_some_and(|p| p <= covered) =>
                    {
                        "W8"
                    }
                    _ => bail!("EFFECT_NOT_COVERED"),
                };
                self.claims.insert(
                    key.into(),
                    Claim {
                        effect,
                        claim_end: end,
                        auth: a.clone(),
                        emit_end: None,
                        emit_marker: None,
                        confirm_end: None,
                    },
                );
            }
            "emit" => {
                fields(cmd, &["kind", "id"])?;
                let key = id(cmd, "id")?;
                self.release(key, a, covered)?;
                let c = self.claims.get_mut(key).context("NO_CLAIM")?;
                c.emit_end = Some(end);
                c.emit_marker = Some(marker.into());
            }
            "confirm" => {
                fields(cmd, &["kind", "id", "receipt"])?;
                let key = id(cmd, "id")?;
                let c = self.claims.get_mut(key).context("NO_CLAIM")?;
                ensure!(c.confirm_end.is_none(), "DELIVERY_CONFIRMED");
                sink::verify_receipt(
                    &self.scope,
                    key,
                    c.emit_marker.as_deref().context("NO_EMISSION")?,
                    &cmd["receipt"],
                )?;
                c.confirm_end = Some(end);
            }
            "assign" => {
                fields(cmd, &["kind", "generation"])?;
                let generation = n(cmd, "generation")?;
                ensure!(
                    file && a.actor == "Reader8" && a.tick <= 150 && a.grant == 3,
                    "ASSIGNMENT_AUTHORITY"
                );
                ensure!(
                    self.consumed.is_none() && generation == self.assignment + 1 && generation <= 3,
                    "CONSUMED_OR_SUPERSEDED"
                );
                self.assignment = generation;
                self.assigned_end = end;
            }
            "consume" => {
                fields(
                    cmd,
                    &[
                        "kind",
                        "generation",
                        "target",
                        "argument",
                        "observer",
                        "tenant",
                        "payload",
                    ],
                )?;
                self.file_check(cmd, a)?;
                ensure!(
                    self.assigned_end <= covered && self.consumed.is_none(),
                    "ASSIGNMENT_NOT_COVERED"
                );
                ensure!(a.grant == 3 && a.tick <= 150, "WORK_LEASE");
                self.consumed = Some(end);
            }
            "slot" | "work" | "delivery" | "outbound" | "settle" => {
                fields(cmd, &["kind", "id"])?;
                let key = id(cmd, "id")?;
                ensure!(
                    matches!(self.scope.profile.as_str(), "team" | "local"),
                    "FIXTURE_SCOPE"
                );
                match (kind, key) {
                    ("slot", "S1") | ("work", "W9") | ("delivery", "D9") => {}
                    ("outbound", "X9") => {
                        ensure!(self.outbound.insert(key.into()), "DUPLICATE_OUTBOUND");
                    }
                    ("settle", "X9") => {
                        ensure!(self.outbound.remove(key), "NO_OUTBOUND");
                    }
                    _ => bail!("FIXTURE_BINDING"),
                }
                if kind != "settle" {
                    ensure!(
                        self.receipts.insert(key.into(), end).is_none(),
                        "DUPLICATE_RECEIPT"
                    );
                }
            }
            "reserve" | "capacity" | "queue" | "accept" | "abort" | "cancel_job" | "finish" => {
                ensure!(self.scope.profile == "transfer", "TRANSFER_PROFILE");
                self.transfers.apply(cmd, a, end, marker, covered, rules)?;
            }
            "pin" | "hold" | "renew" | "expire" | "delete" | "retire" | "reclaim" | "block"
            | "manifest_gap" | "replace" => {
                self.custody
                    .apply(cmd, a, end, covered, &self.scope.profile)?;
            }
            _ => bail!("UNKNOWN_DECISION"),
        }
        for item in disk::objects(cmd)?.as_array().context("OBJECTS")? {
            self.versions.insert(id(item, "id")?.into());
        }
        Ok(())
    }
}
