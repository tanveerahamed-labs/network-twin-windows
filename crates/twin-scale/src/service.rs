//! Local rehearsal API. The owner may inspect the public teaching timeline.
//! Role labels exercise conditional operations, never authenticate a user.
//! The decision log and recovery witness share one machine, not one rollback file.
mod database;
use crate::{
    Change, Grade, VERSION, digest, pilot,
    shelf::{Area, Shelf},
    strict, successor,
    team::{self, Operation, Request, State},
};
use anyhow::{Context, Result, ensure};
use database::{CATALOG, Item, Log, OBSERVER};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Write,
    time::{SystemTime, UNIX_EPOCH},
};
pub use team::FLOWS;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Step {
    pub number: usize,
    pub actor: String,
    pub operation: String,
    pub code: String,
    pub grade: Grade,
    pub detail: String,
    pub position: u64,
    pub covered: u64,
    pub epoch: u64,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Snapshot {
    pub name: String,
    pub flow: String,
    pub revision: String,
    pub cursor: usize,
    pub total: usize,
    pub next: String,
    pub visible: String,
    pub epoch: u64,
    pub generation: u64,
    pub position: u64,
    pub covered: u64,
    pub publications: u32,
    pub starts: u32,
    pub delivery: String,
    pub transfers: String,
    pub retention: String,
    pub steps: Vec<Step>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Identity {
    format: String,
    version: String,
    name: String,
    flow: String,
    branch: String,
    nonce: String,
    plan: String,
    previous: String,
    candidate: String,
    // The old immutable view plus the new manifest, initially without any new rows.
    seed: successor::Input,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum Event {
    Attempt { command: Request },
    Restore { from: u64 },
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    prev: String,
    sequence: usize,
    event: Event,
    disposition: Change,
    // The complete synthetic index is staged before the slot receipt. Its
    // defining bytes, rather than a mutable path, are bound into both logs.
    staged: Option<String>,
    state: String,
}

struct Replay {
    identity: Identity,
    plan: Vec<Request>,
    cursor: usize,
    restores: u64,
    head: String,
    state: State,
    views: successor::Input,
    steps: Vec<Step>,
}
impl Identity {
    fn build(name: &str, flow: &str, nonce: String) -> Result<(Self, Vec<Request>)> {
        ensure!(
            flow == "manual" || FLOWS.iter().any(|(k, _)| *k == flow),
            "unknown rehearsal"
        );
        let plan = if flow == "manual" {
            Vec::new()
        } else {
            team::example(flow)?.requests
        };
        let mut fixture = team::fixture()?;
        fixture.new.partitions.clear();
        Ok((
            Self {
                format: "ntwin-local-room/1".into(),
                version: VERSION.into(),
                name: name.into(),
                flow: flow.into(),
                branch: "example/west/orders".into(),
                nonce,
                plan: digest(&serde_json::to_vec(&plan)?),
                previous: fixture.old.coverage.root_id.clone(),
                candidate: fixture.new.coverage.root_id.clone(),
                seed: fixture,
            },
            plan,
        ))
    }
    fn read(room: &Shelf, name: &str) -> Result<(Self, Vec<Request>)> {
        ensure!(room.exists("identity.json")?, "room unavailable");
        let p = room.dir.join("identity.json");
        ensure!(p.metadata()?.len() <= 8192, "room identity length");
        let bytes = fs::read(p)?;
        let id: Self = strict(&bytes)?;
        ensure!(
            id.nonce.len() == 64 && id.nonce.bytes().all(|v| v.is_ascii_hexdigit()),
            "invalid room identity"
        );
        let (expected, plan) = Self::build(name, &id.flow, id.nonce.clone())?;
        ensure!(
            serde_json::to_vec(&expected)? == bytes,
            "unbound room definition"
        );
        Ok((id, plan))
    }
}
impl Replay {
    fn new(id: Identity, plan: Vec<Request>) -> Result<Self> {
        let head = digest(&serde_json::to_vec(&id)?);
        Ok(Self {
            views: id.seed.clone(),
            identity: id,
            plan,
            cursor: 0,
            restores: 0,
            state: State::default(),
            head,
            steps: vec![],
        })
    }
    fn next(&self) -> Option<Request> {
        let mut q = self.plan.get(self.cursor)?.clone();
        // Only the trusted tutorial controller renews its own recovery epoch.
        // A manually supplied request always retains its original stamp.
        q.epoch += self.restores;
        Some(q)
    }
    // A recovered tutorial never silently carries an obsolete approval.
    // Insert explicit operator steps and shift only the downstream cut
    // positions. The prior receipts remain byte for byte unchanged.
    fn replan(&mut self, renew: bool) -> Result<()> {
        if self.identity.flow == "manual" || self.cursor == self.plan.len() {
            return Ok(());
        }
        let mut start = self.cursor;
        let mut pending = Vec::new();
        let mut next = self.state.position;
        if self.state.reconciling {
            if self
                .plan
                .get(start)
                .is_some_and(|q| matches!(q.action,Operation::Cover{through}if through==next))
            {
                start += 1;
            } else {
                pending.push(Operation::Cover { through: next });
            }
            next += 1;
        }
        if renew && !self.state.cancelled {
            pending.push(Operation::Approve {
                root: successor::Root::New,
            });
            pending.push(Operation::Cover { through: next + 1 });
        }
        let extra = pending.len() as u64;
        ensure!(
            self.plan.len() + pending.len() <= 512,
            "recovery plan capacity"
        );
        for q in &mut self.plan[start..] {
            if let Operation::Cover { through } = &mut q.action {
                *through = through.checked_add(extra).context("coverage overflow")?;
            }
        }
        let mut inserts = Vec::new();
        for op in pending {
            let mut q = Request::new(op);
            q.epoch = self.state.epoch - self.restores;
            q.generation = self.state.generation;
            q.grant = self.state.grant;
            q.earliest = self.state.last_clock.max(12);
            q.latest = q.earliest;
            inserts.push(q);
        }
        self.plan.splice(start..start, inserts);
        Ok(())
    }

    fn snapshot(&self) -> Snapshot {
        let s = &self.state;
        let visible = if s.new_visible() {
            format!("Successor · {}", &self.identity.candidate[..12])
        } else {
            format!("Previous · {}", &self.identity.previous[..12])
        };
        let next = if self.identity.flow == "manual" {
            "Supply a scoped request using the local CLI.".into()
        } else {
            self.next().map(|q| q.action.label()).unwrap_or_else(|| {
                "End of the recorded exercise. Inspect any outstanding obligations.".into()
            })
        };
        Snapshot {
            name: self.identity.name.clone(),
            flow: self.identity.flow.clone(),
            revision: self.head.clone(),
            cursor: self.cursor,
            total: self.plan.len(),
            next,
            visible,
            epoch: s.epoch,
            generation: s.generation,
            position: s.position,
            covered: s.covered,
            publications: u32::from(s.publication.is_some()),
            starts: s.starts(),
            delivery: s.delivery().into(),
            transfers: s.transfers.status(),
            retention: s.retention.status(),
            steps: self.steps.clone(),
        }
    }
    fn transact(&mut self, event: Event) -> Result<(Item, Change)> {
        ensure!(self.steps.len() < database::MAX_EVENTS, "room capacity");
        let mut staged = None;
        let (actor, operation, c) = match &event {
            Event::Restore { from } => {
                ensure!(
                    self.restores < (database::MAX_EVENTS - 512) as u64,
                    "recovery fence limit"
                );
                ensure!(*from == self.state.epoch, "wrong recovery history");
                let renew = self.state.approval.is_some() && self.state.publication.is_none();
                self.state.restore_fence()?;
                self.restores += 1;
                self.replan(renew)?;
                (
                    "Observer".to_owned(),
                    "Restore verified prefix".to_owned(),
                    Change::new(
                        "restored",
                        Grade::Clear,
                        format!(
                            "Replayed {} records. Epoch {} fences older requests. Pending decisions stay pending.",
                            self.steps.len(),
                            self.state.epoch
                        ),
                        true,
                    ),
                )
            }
            Event::Attempt { command } => {
                if self.identity.flow != "manual" {
                    ensure!(
                        self.next().as_ref() == Some(command),
                        "wrong procedure step"
                    )
                }
                let c = self.state.apply(command)?;
                if c.changed
                    && let Operation::Stage { parcel, .. } = command.action
                {
                    staged = Some(String::from_utf8(team::object(parcel)?)?);
                }
                self.cursor += 1;
                (command.actor.name().into(), command.action.label(), c)
            }
        };
        let sequence = self.steps.len() + 1;
        let body = serde_json::to_vec(&Decision {
            prev: self.head.clone(),
            sequence,
            event,
            disposition: c.clone(),
            staged,
            state: digest(&serde_json::to_vec(&self.state)?),
        })?;
        ensure!(body.len() <= 16384, "bounded action exceeded");
        self.head = digest(&body);
        self.steps.push(Step {
            number: sequence,
            actor,
            operation,
            grade: c.grade,
            code: c.code.clone(),
            detail: c.detail.clone(),
            position: self.state.position,
            covered: self.state.covered,
            epoch: self.state.epoch,
        });
        Ok((
            Item {
                hash: self.head.clone(),
                body: Some(body),
            },
            c,
        ))
    }
    fn replay(&mut self, items: &[Item]) -> Result<()> {
        for item in items {
            let bytes = item.body.as_deref().context("unresolved decision")?;
            ensure!(digest(bytes) == item.hash, "receipt mismatch");
            let row: Decision = strict(bytes)?;
            ensure!(
                row.sequence == self.steps.len() + 1 && row.prev == self.head,
                "broken room history"
            );
            let (actual, _) = self.transact(row.event)?;
            ensure!(&actual == item, "recomputed decision disagrees");
            // Use the actual attested bytes from storage. Do not satisfy a
            // query by fabricating a fresh copy from the reference fixture.
            if let Some(bytes) = row.staged {
                let part: successor::Index = strict(bytes.as_bytes())?;
                let partitions = &mut self.views.new.partitions;
                partitions.retain(|p| p.partition != part.partition);
                partitions.push(part);
            }
        }
        self.state.check()
    }
}

/// Test observation points for the local fixture supervisor. No action is ever
/// sent to an external system. A barrier has no influence on ledger decisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Barrier {
    Initializing,
    Reserved,
    Committed,
    Witnessed,
}
struct Room {
    primary: Log,
    witness: Log,
    history: Replay,
    _lease: Shelf,
}
impl Room {
    fn load(name: &str, write: bool) -> Result<Self> {
        let room = if write {
            Shelf::get(name, Area::Session, false)?
        } else {
            Shelf::reader(name)?
        };
        let (id, plan) = Identity::read(&room, name)?;
        let mut history = Replay::new(id, plan)?;
        let witness = Log::open(&room, OBSERVER, &history.head, false, write)?;
        ensure!(!witness.quarantined()?, "recovery in progress");
        let primary = Log::open(&room, CATALOG, &history.head, false, write)?;
        ensure!(
            primary.clock()? == witness.clock()? && !primary.quarantined()?,
            "observation requires reconciliation"
        );
        let evidence = witness.items()?;
        ensure!(
            evidence == primary.items()?,
            "catalog requires reconciliation"
        );
        history.replay(&evidence)?;
        Ok(Self {
            primary,
            witness,
            history,
            _lease: room,
        })
    }
    fn record_observation(&self, q: &Request) -> Result<()> {
        // Return no answer until both independent stores have persisted the
        // time floor. An interrupted update closes the room until recovery.
        self.witness.observe_time(q.earliest, q.latest)?;
        self.primary.observe_time(q.earliest, q.latest)?;
        ensure!(
            self.primary.clock()? == self.witness.clock()?,
            "time continuity unavailable"
        );
        Ok(())
    }
    fn append(
        &mut self,
        q: Request,
        mut pause: impl FnMut(Barrier) -> Result<()>,
    ) -> Result<Change> {
        if self.history.state.gate(&q).is_none() && q.earliest < self.witness.clock()? {
            return Err(anyhow::anyhow!("clock precedes the recorded observation"));
        }
        if self.history.identity.flow == "manual" {
            // Noncommitting receipts must remain available even at capacity.
            let mut checked = self.history.state.clone();
            let decision = checked.apply(&q)?;
            if !decision.changed {
                if decision.grade == Grade::Clear {
                    self.record_observation(&q)?;
                }
                return Ok(decision);
            }
        }
        let count = self.history.steps.len();
        let previous = self.history.head.clone();
        let (item, verdict) = self.history.transact(Event::Attempt { command: q })?;
        // Scripted refusals are public teaching records only.
        self.witness.write(
            count,
            &previous,
            &[Item {
                hash: item.hash.clone(),
                body: None,
            }],
        )?;
        pause(Barrier::Reserved)?;
        self.primary
            .write(count, &previous, std::slice::from_ref(&item))?;
        pause(Barrier::Committed)?;
        let observed = self.primary.last(count + 1)?;
        ensure!(observed == item, "unmatched commit");
        self.witness.witness(count + 1, &observed)?;
        ensure!(
            self.witness.last(count + 1)? == observed,
            "unwitnessed command"
        );
        pause(Barrier::Witnessed)?;
        Ok(verdict)
    }
}
/// Exclusive creation is the only initialization path. Never replace a missing
/// observer during open or recovery.
pub fn create(name: &str, flow: &str) -> Result<Snapshot> {
    let nonce = digest(&serde_json::to_vec(&(
        name,
        flow,
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)?
            .as_nanos()
            .to_string(),
    ))?);
    let (id, plan) = Identity::build(name, flow, nonce)?;
    let history = Replay::new(id, plan)?;
    let room = Shelf::get(name, Area::Session, true)?;
    let mut header = File::create_new(room.dir.join("identity.json"))?;
    header.write_all(&serde_json::to_vec(&history.identity)?)?;
    header.sync_all()?;
    drop(header);
    let witness = Log::open(&room, OBSERVER, &history.head, true, true)?;
    let primary = Log::open(&room, CATALOG, &history.head, true, true)?;
    ensure!(
        witness.items()?.is_empty() && primary.items()?.is_empty(),
        "nonempty room"
    );
    Ok(history.snapshot())
}
pub fn open(name: &str) -> Result<Snapshot> {
    Ok(Room::load(name, false)?.history.snapshot())
}
pub fn summary(name: &str) -> Result<Snapshot> {
    open(name)
}
pub fn step(name: &str, revision: &str) -> Result<Snapshot> {
    step_with(name, revision, |_| Ok(()))
}
pub fn step_with(
    name: &str,
    revision: &str,
    pause: impl FnMut(Barrier) -> Result<()>,
) -> Result<Snapshot> {
    let mut room = Room::load(name, true)?;
    ensure!(
        room.history.head == revision,
        "revision changed; reopen before advancing"
    );
    let cmd = room.history.next().context("no further planned step")?;
    room.append(cmd, pause)?;
    Ok(room.history.snapshot())
}
/// A caller may exercise the same protocol manually. This returns only the
/// action result, never a case, listing, or prior data on refused access.
pub fn submit(name: &str, revision: &str, q: Request) -> Result<Change> {
    let mut room = Room::load(name, true)?;
    ensure!(
        room.history.identity.flow == "manual" && room.history.head == revision,
        "manual room revision required"
    );
    room.append(q, |_| Ok(()))
}
pub fn page(name: &str, access: &Request, query: &successor::Request) -> Result<successor::Page> {
    ensure!(
        access.actor == team::Actor::Analyst
            && access.scope == team::Scope::West
            && access.procedure == 1
            && access.authority
            && access.action == Operation::Read { root: query.root },
        "view withheld"
    );
    let mut room = Room::load(name, true)?;
    // A clock supplied for an external page cannot strand a tutorial's
    // remaining immutable requests. Manual clocks still advance monotonically.
    ensure!(
        room.history.identity.flow == "manual"
            || room.history.plan[room.history.cursor..]
                .iter()
                .all(|q| access.latest <= q.earliest),
        "view withheld"
    );
    let answer = checked_page(&mut room, access, query)?;
    room.record_observation(access)?;
    Ok(answer)
}

/// Desktop access is limited to the fixed tutorial analyst. Never import
/// an authority stamp from the GUI, infer new visibility or amend the clock.
pub fn inspect_at(
    name: &str,
    revision: &str,
    query: &successor::Request,
) -> Result<successor::Page> {
    let mut room = Room::load(name, false)?;
    ensure!(
        room.history.head == revision && room.history.identity.flow != "manual",
        "view withheld"
    );
    let s = &room.history.state;
    let mut access = Request::new(Operation::Read { root: query.root });
    access.epoch = s.epoch;
    access.generation = s.generation;
    access.grant = s.grant;
    access.earliest = s.last_clock.max(room.witness.clock()?);
    access.latest = access.earliest;
    checked_page(&mut room, &access, query)
}

fn checked_page(
    room: &mut Room,
    access: &Request,
    query: &successor::Request,
) -> Result<successor::Page> {
    ensure!(access.earliest >= room.witness.clock()?, "view withheld");
    ensure!(
        room.history.state.apply(access)?.grade == Grade::Clear,
        "view withheld"
    );
    let reader = successor::open(&room.history.views)?;
    let page = reader.query(query)?;
    let expected = match query.root {
        successor::Root::Old => &room.history.identity.previous,
        successor::Root::New => &room.history.identity.candidate,
    };
    ensure!(page.root_id == *expected, "wrong view");
    Ok(page)
}

fn finish_recovery(primary: &Log, witness: &Log) -> Result<()> {
    let floor = primary.clock()?.max(witness.clock()?);
    // A verified intact copy may raise the other copy's clock, never lower it.
    primary.restore_clock(floor)?;
    witness.restore_clock(floor)?;
    ensure!(primary.clock()? == witness.clock()?, "observation mismatch");
    witness.quarantine(false)
}

pub fn recover(name: &str) -> Result<Snapshot> {
    recover_with(name, |_| Ok(()))
}
pub fn recover_with(name: &str, mut pause: impl FnMut(Barrier) -> Result<()>) -> Result<Snapshot> {
    let room = Shelf::get(name, Area::Session, false)?;
    let (id, plan) = Identity::read(&room, name)?;
    let mut history = Replay::new(id, plan)?;
    let seed = history.head.clone();
    let mut witness = Log::open(&room, OBSERVER, &seed, false, true)?;
    let mut items = witness.items()?;
    let missing = !room.exists(CATALOG)?;
    let mut present = if missing {
        None
    } else {
        Some(Log::open(&room, CATALOG, &seed, false, true)?)
    };
    let mut clock_diff = false;
    let actual = if let Some(db) = &present {
        ensure!(!db.quarantined()?, "catalog unexpectedly quarantined");
        clock_diff = db.clock()? != witness.clock()?;
        db.items()?
    } else {
        Vec::new()
    };
    ensure!(
        missing || actual != items || clock_diff || witness.quarantined()?,
        "catalog already current"
    );
    ensure!(actual.len() <= items.len(), "missing authority history");
    // One exact unwitnessed commit can be reconciled from the surviving
    // primary. Losing both its payload and proof is indeterminate.
    let partial = items.last().is_some_and(|r| r.body.is_none());
    if partial && actual.len() < items.len() && witness.quarantined()? {
        // Only our deterministic recovery fence is reconstructible. Losing
        // an ordinary primary commit cannot be reconciled from a hash alone.
        let pending = items.pop().context("missing recovery intent")?;
        ensure!(items.starts_with(&actual), "recovery history mismatch");
        history.replay(&items)?;
        let (fence, _) = history.transact(Event::Restore {
            from: history.state.epoch,
        })?;
        ensure!(fence.hash == pending.hash, "unresolved work intent");
        let mut primary = match present {
            Some(log) => log,
            None => Log::new_catalog(&room, &seed, || pause(Barrier::Initializing))?,
        };
        let head = actual.last().map_or(seed.as_str(), |r| &r.hash);
        items.push(fence.clone());
        primary.write(actual.len(), head, &items[actual.len()..])?;
        ensure!(primary.items()? == items, "recovery incomplete");
        witness.witness(items.len(), &fence)?;
        ensure!(witness.items()? == items, "incomplete coverage");
        finish_recovery(&primary, &witness)?;
        return Ok(history.snapshot());
    }
    if partial {
        ensure!(
            actual.len() == items.len()
                && actual
                    .last()
                    .is_some_and(|q| q.hash == items.last().unwrap().hash && q.body.is_some()),
            "missing commit cannot be guessed"
        );
        *items.last_mut().unwrap() = actual.last().unwrap().clone();
    }
    ensure!(items.starts_with(&actual), "different history");
    history.replay(&items)?;
    if witness.quarantined()?
        && actual == items
        && let Some(last) = items.last()
        && let Some(body) = &last.body
        && matches!(strict::<Decision>(body)?.event, Event::Restore { .. })
    {
        if partial {
            witness.witness(items.len(), last)?;
        }
        ensure!(witness.items()? == items, "pending recovery");
        finish_recovery(
            present.as_ref().context("missing restored catalog")?,
            &witness,
        )?;
        return Ok(history.snapshot());
    }
    let count = items.len();
    let previous = history.head.clone();
    let (fence, _) = history.transact(Event::Restore {
        from: history.state.epoch,
    })?;
    let predecessor = if partial { items.last() } else { None };
    witness.reserve_recovery(count, &previous, predecessor, &fence)?;
    pause(Barrier::Reserved)?;
    let mut primary = match present.take() {
        Some(log) => log,
        None => Log::new_catalog(&room, &seed, || pause(Barrier::Initializing))?,
    };
    let head = actual.last().map_or(seed.as_str(), |r| &r.hash);
    items.push(fence.clone());
    primary.write(actual.len(), head, &items[actual.len()..])?;
    ensure!(primary.items()? == items, "incomplete catalog restore");
    pause(Barrier::Committed)?;
    witness.witness(count + 1, &fence)?;
    ensure!(witness.items()? == items, "incomplete recovery prefix");
    pause(Barrier::Witnessed)?;
    finish_recovery(&primary, &witness)?;
    Ok(history.snapshot())
}

pub fn drill(
    name: &str,
    tier: &str,
    batch: u32,
    active: bool,
    action: &str,
    ready: impl FnOnce(&pilot::Report) -> Result<()>,
) -> Result<pilot::Report> {
    pilot::validate_spec(tier, batch, active)?;
    let room = Shelf::get(name, Area::Pilot, matches!(action, "prepare" | "arm"))?;
    if action == "arm" {
        pilot::arm(&room.dir, tier, batch, active, ready)
    } else {
        pilot::run(&room.dir, tier, batch, active, action)
    }
}
#[cfg(test)]
mod tests;
