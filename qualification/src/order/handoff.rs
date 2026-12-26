//! Reservations and their terminal decisions are one catalog transaction each.
//! No executor needs to dequeue a child in order to release its source credit.
use super::*;

const ROWS: usize = 128;
const IDS: [&str; 6] = ["job", "id", "source", "arrival", "child", "credit"];

#[derive(Clone, Debug, Default)]
pub(super) struct Handoffs {
    rows: BTreeMap<String, Transfer>,
    waiting: BTreeMap<String, Wait>,
    withdrawn: BTreeMap<String, Withdrawal>,
    canceled_at: Option<u64>,
    limits: Option<[usize; 2]>,
}

#[derive(Clone, Debug)]
struct Wait {
    direction: String,
    since: u64,
    last: u64,
    turns: u64,
}

#[derive(Clone, Debug)]
struct Withdrawal {
    wait: Wait,
    end: u64,
    marker: String,
}

impl Withdrawal {
    fn status(&self, key: &str, covered: u64) -> V {
        json!({"id":key,"direction":self.wait.direction,"queued_end":self.wait.since,
            "terminal_end":self.end, "terminal_marker":self.marker,"covered":self.end<=covered,
            "outcome":"withdrawn","child_state":"none","executions":0})
    }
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
    // Waiting IDs own a future row, not a receiving slot or an execution.
    // A withdrawn ID stays terminal across retries, just like an aborted pair.
    fn room_for_new_id(&self) -> bool {
        self.used_ids() < ROWS
    }
    fn used_ids(&self) -> usize {
        self.rows.len() + self.waiting.len() + self.withdrawn.len()
    }
    fn available_rows(&self) -> usize {
        ROWS.saturating_sub(self.rows.len() + self.withdrawn.len())
    }
    fn names_used(&self, key: &str) -> bool {
        self.rows
            .values()
            .any(|t| IDS.iter().any(|field| t.name(field) == key))
    }

    fn waiting_steps(&self) -> usize {
        let waits = self.waiting.len();
        let seats = self.available_rows().min(waits);
        if self.canceled_at.is_some() || seats == 0 {
            return waits;
        }
        // An older journal can contain more waits than remaining IDs, or a
        // waiter whose ID was used by a later transfer. Even a withdrawal
        // consumes an ID. Split the available rows between the two FIFO
        // prefixes and reserve for the longest feasible continuation.
        let mut ordered = self.waiting.iter().collect::<Vec<_>>();
        ordered.sort_unstable_by_key(|(_, wait)| wait.since);
        let mut lanes = [vec![0usize], vec![0usize]];
        for (key, wait) in ordered {
            let lane = &mut lanes[usize::from(wait.direction == "AB")];
            let eligible = lane[lane.len() - 1] + usize::from(!self.names_used(key));
            lane.push(eligible);
        }
        let [a, b] = lanes;
        let [capacity_a, capacity_b] = self.capacity();
        let mut longest = waits;
        for (left, &to_a) in a.iter().enumerate().take(seats + 1) {
            if let Some(&to_b) = b.get(seats - left) {
                let reset = (to_a > 0 && capacity_a == 0) || (to_b > 0 && capacity_b == 0);
                // Each wait needs withdrawal or reserve. Only the serviceable
                // ones need accept and finish. Both lanes can reset together.
                longest = longest.max(waits + 2 * (to_a + to_b) + usize::from(reset));
            }
        }
        longest
    }
    pub fn after_command(&self, cmd: &V) -> usize {
        // Explicit termination must remain possible on a legacy journal
        // that can no longer afford optional conversions. It creates no
        // work. Keep one actual terminal command for every remaining ID.
        if matches!(cmd["kind"].as_str(), Some("abort" | "finish")) {
            return self.waiting.len()
                + self
                    .rows
                    .values()
                    .filter(|t| t.live() || t.child_state == "queued")
                    .count();
        }
        self.settlement_steps()
    }
    pub fn settlement_steps(&self) -> usize {
        self.waiting_steps()
            + self
                .rows
                .values()
                .map(|t| {
                    if t.live() {
                        1 + usize::from(t.cancel.is_none() && self.canceled_at.is_none())
                    } else {
                        usize::from(t.child_state == "queued")
                    }
                })
                .sum::<usize>()
    }
    fn withdraw(&mut self, key: &str, end: u64, marker: &str) -> Result<()> {
        let wait = self.waiting.remove(key).context("NO_TRANSFER")?;
        self.withdrawn.insert(
            key.to_owned(),
            Withdrawal {
                wait,
                end,
                marker: marker.into(),
            },
        );
        Ok(())
    }
    pub fn cancel(&mut self, end: u64, marker: &str, rules: QueueRules) {
        self.canceled_at = Some(end);
        // The old cancel fenced admission only. A surviving wait in such a
        // prefix requires a new, explicit abort, never a backdated outcome.
        if rules == QueueRules::Historic {
            return;
        }
        for (key, wait) in std::mem::take(&mut self.waiting) {
            self.withdrawn.insert(
                key,
                Withdrawal {
                    wait,
                    end,
                    marker: marker.into(),
                },
            );
        }
        for t in self
            .rows
            .values_mut()
            .filter(|t| t.live() || t.child_state == "queued")
        {
            t.cancel.get_or_insert(end);
        }
    }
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
            .map(|(key, wait)| (key, wait.turns))
            .collect::<BTreeMap<_, _>>();
        let [a, b] = self.capacity();
        let [to_a, to_b] = self.occupied();
        let mut status = json!({"sources":active("source"),"arrivals":active("arrival"),"children":children,
            "queued":queued,"capacity":{"A":a,"B":b},"ordinary":{"A":to_b,"B":to_a},
            "pending":pending,"transfers":self.rows.len()});
        if !self.withdrawn.is_empty() {
            status["withdrawn"] = json!(self.withdrawn.keys().collect::<Vec<_>>());
        }
        if !self.waiting.is_empty() || !self.withdrawn.is_empty() {
            status["remaining_ids"] = json!(ROWS.saturating_sub(self.used_ids()));
        }
        status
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
        let key = id(q, "id")?;
        if let Some(wait) = self.waiting.get(key) {
            return Ok(reply(
                "TRANSFER",
                json!({"transfer":{
                    "id":key,"direction":wait.direction,"queued_end":wait.since,
                    "turns":wait.turns,"covered":wait.last<=covered,
                    "outcome":"waiting","executions":0,
                }}),
            ));
        }
        if let Some(closed) = self.withdrawn.get(key) {
            return Ok(reply(
                "TRANSFER",
                json!({"transfer":closed.status(key,covered)}),
            ));
        }
        let row = self.rows.get(key).context("NO_TRANSFER")?;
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
        let key = id(cmd, "id")?;
        if kind == "abort"
            && let Some(closed) = self.withdrawn.get(key)
        {
            fields(cmd, &["kind", "id"])?;
            return Ok(Some(reply(
                "EXISTING",
                json!({"transfer":closed.status(key,covered)}),
            )));
        }
        let Some(row) = self.rows.get(key) else {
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
    fn reserve(&mut self, cmd: &V, end: u64, covered: u64, rules: QueueRules) -> Result<()> {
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
        let prior = self.waiting.get(key);
        ensure!(!self.withdrawn.contains_key(key), "WAIT_TERMINAL");
        ensure!(
            !self.rows.contains_key(key)
                && self.available_rows() > 0
                && (rules == QueueRules::Historic || prior.is_some() || self.room_for_new_id()),
            "RESERVATION_LIMIT"
        );
        ensure!(
            self.occupied()[dest] < self.capacity()[dest],
            "NO_ARRIVAL_CAPACITY"
        );
        let mut unique = BTreeSet::new();
        let parent = cmd.get("parent").map(|_| id(cmd, "parent")).transpose()?;
        if let Some(wait) = prior {
            ensure!(wait.direction == direction, "QUEUE_BINDING");
        }
        if rules == QueueRules::Current {
            // The first admission position survives retries and recovery.
            // Only block arrivals at this destination, never the opposite leg.
            ensure!(
                !self
                    .waiting
                    .values()
                    .any(|w| w.direction == direction && prior.is_none_or(|p| w.since < p.since)),
                "QUEUE_ORDER"
            );
        }
        for field in IDS {
            let value = id(cmd, field)?;
            ensure!(unique.insert(value), "IDENTITY_COLLISION");
            if rules == QueueRules::Current && field != "id" {
                ensure!(
                    !self.waiting.contains_key(value) && !self.withdrawn.contains_key(value),
                    "IDENTITY_COLLISION"
                );
            }
            for (prev, t) in &self.rows {
                for old in IDS {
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
        rules: QueueRules,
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
                if rules == QueueRules::Current {
                    ensure!(!self.withdrawn.contains_key(key), "WAIT_TERMINAL");
                    ensure!(
                        self.waiting.contains_key(key) || self.room_for_new_id(),
                        "RESERVATION_LIMIT"
                    );
                    ensure!(!self.names_used(key), "IDENTITY_COLLISION");
                }
                let entry = self.waiting.entry(key.into()).or_insert_with(|| Wait {
                    direction: d.into(),
                    since: end,
                    last: end,
                    turns: 0,
                });
                ensure!(
                    entry.direction == d && entry.turns < 3,
                    "SCHEDULER_INCOMPLETE"
                );
                entry.turns += 1;
                entry.last = end;
            }
            "reserve" => self.reserve(cmd, end, covered, rules)?,
            "accept" | "abort" | "cancel_job" | "finish" => {
                fields(cmd, &["kind", "id"])?;
                let key = id(cmd, "id")?;
                if kind == "abort" && rules == QueueRules::Current && self.waiting.contains_key(key)
                {
                    return self.withdraw(key, end, marker);
                }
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
                        if rules == QueueRules::Current
                            && let Some(cut) = self.canceled_at
                        {
                            t.cancel.get_or_insert(cut);
                        }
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
