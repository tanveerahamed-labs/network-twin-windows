//! Reservations and their terminal decisions are one catalog transaction each.
//! No executor needs to dequeue a child in order to release its source credit.
use super::*;

#[derive(Clone, Debug, Default)]
pub(super) struct Handoffs {
    rows: BTreeMap<String, Transfer>,
    waiting: BTreeMap<String, (String, u64)>,
    limits: Option<[usize; 2]>,
}
#[derive(Clone, Debug)]
struct Transfer {
    terms: V,
    reserved: u64,
    cancel: Option<u64>,
    terminal: Option<(bool, u64, String)>,
    child_state: &'static str,
    finish: Option<u64>,
}
impl Transfer {
    fn name(&self, field: &str) -> &str {
        self.terms[field].as_str().unwrap_or("")
    }
    fn destination(&self) -> usize {
        usize::from(self.name("direction") == "AB")
    }
    fn live(&self) -> bool {
        self.terminal.is_none()
    }
    fn status(&self, covered: u64) -> V {
        let (accepted, position, marker) = match &self.terminal {
            Some((won, end, hash)) => (*won, Some(*end), Some(hash)),
            None => (false, None, None),
        };
        let mut row = self.terms.clone();
        if let Some(obj) = row.as_object_mut() {
            obj.remove("kind");
        }
        row["parent"] = self.terms["parent"].clone();
        let extra = json!({
            "reserve_end":self.reserved,"cancel_end":self.cancel,"canceled":self.cancel.is_some(),
            "outcome":if position.is_none() {"reserved"} else if accepted {"accepted"} else {"aborted"},
            "terminal_end":position,"terminal_marker":marker,"covered":position.is_some_and(|end|end<=covered),
            "source_retired":!self.live(),"arrival_released":!self.live(),"arrival_converted":accepted,
            "child_state":self.child_state,"finish_end":self.finish,"executions":usize::from(self.child_state=="complete")
        });
        if let (Some(obj), Some(more)) = (row.as_object_mut(), extra.as_object()) {
            obj.extend(more.clone());
        }
        row
    }
}

fn direction(value: &V) -> Result<&str> {
    let d = s(value, "direction")?;
    ensure!(matches!(d, "AB" | "BA"), "DIRECTION");
    Ok(d)
}

impl Handoffs {
    fn capacity(&self) -> [usize; 2] {
        self.limits.unwrap_or([2, 2])
    }
    fn occupied(&self) -> [usize; 2] {
        let mut slots = [0; 2];
        for row in self.rows.values().filter(|t| t.live()) {
            slots[row.destination()] += 1;
        }
        slots
    }
    pub fn drained(&self) -> bool {
        self.waiting.is_empty()
            && !self
                .rows
                .values()
                .any(|t| t.live() || t.child_state == "queued")
    }
    pub fn accounting(&self, pending: usize) -> V {
        let active = |field| {
            self.rows
                .values()
                .filter(|t| t.live())
                .map(|t| t.name(field))
                .collect::<Vec<_>>()
        };
        let children = self
            .rows
            .values()
            .filter(|t| t.child_state == "queued")
            .map(|t| t.name("credit"))
            .collect::<Vec<_>>();
        let queued = self
            .waiting
            .iter()
            .map(|(key, (_, turns))| (key, *turns))
            .collect::<BTreeMap<_, _>>();
        let [a, b] = self.capacity();
        let [to_a, to_b] = self.occupied();
        json!({"sources":active("source"),"arrivals":active("arrival"),"children":children,
            "queued":queued,"capacity":{"A":a,"B":b},"ordinary":{"A":to_b,"B":to_a},
            "pending":pending,"transfers":self.rows.len()})
    }
    pub fn query(&self, q: &V, covered: u64) -> Result<V> {
        if q["op"] == "ledger" {
            let start = usize::try_from(num(q, "start", 0)?)?;
            ensure!(start <= self.rows.len(), "PAGE_RANGE");
            let rows: Vec<_> = self
                .rows
                .values()
                .skip(start)
                .take(16)
                .map(|row| row.status(covered))
                .collect();
            let after = start + rows.len();
            return Ok(reply(
                "LEDGER",
                json!({"rows":rows,"next":(after<self.rows.len()).then_some(after),"total":self.rows.len()}),
            ));
        }
        let row = self.rows.get(id(q, "id")?).context("NO_TRANSFER")?;
        Ok(reply("TRANSFER", json!({"transfer":row.status(covered)})))
    }
    pub fn repeat(&self, cmd: &V, covered: u64) -> Result<Option<V>> {
        let kind = s(cmd, "kind")?;
        if !matches!(
            kind,
            "reserve" | "cancel_job" | "accept" | "abort" | "finish"
        ) {
            return Ok(None);
        }
        let Some(row) = self.rows.get(id(cmd, "id")?) else {
            return Ok(None);
        };
        if kind != "reserve" {
            fields(cmd, &["kind", "id"])?;
        }
        let known = match kind {
            "reserve" => {
                ensure!(&row.terms == cmd, "TRANSFER_BINDING");
                true
            }
            "cancel_job" => row.cancel.is_some(),
            "accept" | "abort" => !row.live(),
            "finish" => row.finish.is_some(),
            _ => false,
        };
        Ok(known.then(|| reply("EXISTING", json!({"transfer":row.status(covered)}))))
    }
    fn reserve(&mut self, cmd: &V, end: u64, covered: u64) -> Result<()> {
        fields(
            cmd,
            &[
                "kind",
                "id",
                "direction",
                "job",
                "source",
                "arrival",
                "child",
                "credit",
                "parent",
            ],
        )?;
        let key = id(cmd, "id")?;
        let direction = direction(cmd)?;
        let dest = usize::from(direction == "AB");
        ensure!(
            !self.rows.contains_key(key) && self.rows.len() < 128,
            "RESERVATION_LIMIT"
        );
        ensure!(
            self.occupied()[dest] < self.capacity()[dest],
            "NO_ARRIVAL_CAPACITY"
        );
        let mut unique = BTreeSet::new();
        let parent = cmd.get("parent").map(|_| id(cmd, "parent")).transpose()?;
        let ids = ["job", "id", "source", "arrival", "child", "credit"];
        for field in ids {
            let value = id(cmd, field)?;
            ensure!(unique.insert(value), "IDENTITY_COLLISION");
            for (prev, t) in &self.rows {
                for old in ids {
                    if value != t.name(old) {
                        continue;
                    }
                    let loan =
                        parent == Some(prev.as_str()) && field == "source" && old == "credit";
                    let shared_job = parent.is_some() && field == "job" && old == "job";
                    ensure!(loan || shared_job, "IDENTITY_COLLISION");
                }
            }
        }
        if let Some((waiting, _)) = self.waiting.get(key) {
            ensure!(waiting == direction, "QUEUE_BINDING");
        }
        if let Some(borrow) = parent {
            let t = self.rows.get_mut(borrow).context("LOAN_SOURCE")?;
            ensure!(
                t.child_state == "queued"
                    && t.cancel.is_none()
                    && t.destination() != dest
                    && t.terminal
                        .as_ref()
                        .is_some_and(|(won, position, _)| *won && *position <= covered)
                    && t.terms["credit"] == cmd["source"]
                    && t.terms["job"] == cmd["job"],
                "LOAN_BINDING"
            );
            t.child_state = "lent";
        }
        self.waiting.remove(key);
        self.rows.insert(
            key.into(),
            Transfer {
                terms: cmd.clone(),
                reserved: end,
                cancel: None,
                terminal: None,
                child_state: "none",
                finish: None,
            },
        );
        Ok(())
    }
    pub fn apply(
        &mut self,
        cmd: &V,
        auth: &Auth,
        end: u64,
        marker: &str,
        covered: u64,
    ) -> Result<()> {
        let kind = s(cmd, "kind")?;
        if matches!(kind, "reserve" | "queue" | "accept") {
            ensure!(auth.tick < 160, "TRANSFER_LEASE");
        }
        match kind {
            "capacity" => {
                fields(cmd, &["kind", "a", "b"])?;
                let next = [
                    usize::try_from(n(cmd, "a")?)?,
                    usize::try_from(n(cmd, "b")?)?,
                ];
                let used = self.occupied();
                ensure!(
                    (0..2).all(|i| next[i] <= 2 && next[i] >= used[i]),
                    "CAPACITY"
                );
                self.limits = Some(next);
            }
            "queue" => {
                fields(cmd, &["kind", "id", "direction"])?;
                let key = id(cmd, "id")?;
                let d = direction(cmd)?;
                let dest = usize::from(d == "AB");
                ensure!(
                    !self.rows.contains_key(key) && self.occupied()[dest] >= self.capacity()[dest],
                    "NO_SHORTAGE"
                );
                ensure!(
                    self.waiting.len() < 8 || self.waiting.contains_key(key),
                    "SCHEDULER_LIMIT"
                );
                let entry = self.waiting.entry(key.into()).or_insert((d.to_string(), 0));
                ensure!(entry.0 == d && entry.1 < 3, "SCHEDULER_INCOMPLETE");
                entry.1 += 1;
            }
            "reserve" => self.reserve(cmd, end, covered)?,
            "accept" | "abort" | "cancel_job" | "finish" => {
                fields(cmd, &["kind", "id"])?;
                let key = id(cmd, "id")?;
                let t = self.rows.get_mut(key).context("NO_TRANSFER")?;
                match kind {
                    "cancel_job" => {
                        ensure!(t.cancel.is_none(), "ALREADY_CANCELED");
                        let job = t.name("job").to_owned();
                        for row in self.rows.values_mut().filter(|r| r.name("job") == job) {
                            row.cancel.get_or_insert(end);
                        }
                    }
                    "accept" | "abort" => {
                        ensure!(t.live(), "ALREADY_SETTLED");
                        let accepted = kind == "accept";
                        ensure!(!accepted || t.cancel.is_none(), "JOB_CANCELED");
                        if accepted {
                            t.child_state = "queued";
                        }
                        t.terminal = Some((accepted, end, marker.into()));
                    }
                    _ => {
                        ensure!(
                            t.child_state == "queued"
                                && t.terminal
                                    .as_ref()
                                    .is_some_and(|(won, p, _)| *won && *p <= covered),
                            "CHILD_INELIGIBLE"
                        );
                        t.child_state = if t.cancel.is_some() {
                            "canceled"
                        } else {
                            "complete"
                        };
                        t.finish = Some(end);
                    }
                }
            }
            _ => bail!("UNKNOWN_TRANSFER_ACTION"),
        }
        Ok(())
    }
}
