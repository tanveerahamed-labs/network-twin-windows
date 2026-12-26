//! Ordered synthetic transfer accounting for architecture §§14B–14C.
//! The service supplies a fenced context. No receipt here authorizes an effect.

use crate::{Change, Grade, LocalContext};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod study;
pub use study::{Input, Step, evaluate, example, examples};

#[cfg(test)]
mod tests;

const MAX_COMMITS: usize = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Direction {
    #[serde(rename = "a_to_b")]
    AToB,
    #[serde(rename = "b_to_a")]
    BToA,
}

impl Direction {
    fn lane(self) -> usize {
        match self {
            Self::AToB => 0,
            Self::BToA => 1,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Configure {
        a_to_b: u16,
        b_to_a: u16,
        workers_a: u16,
        workers_b: u16,
    },
    Reserve {
        id: String,
        direction: Direction,
        payload: String,
    },
    Accept {
        id: String,
        direction: Direction,
        payload: String,
    },
    Abort {
        id: String,
        direction: Direction,
        payload: String,
    },
    Finish {
        id: String,
        direction: Direction,
        payload: String,
    },
    Fail {
        id: String,
        direction: Direction,
        payload: String,
    },
    Receipt {
        id: String,
        direction: Direction,
        payload: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Limits {
    lane: [u16; 2],
    // Both ordinary queues stay full throughout this synthetic exercise.
    full: [u16; 2],
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            lane: [1; 2],
            full: [1; 2],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Op {
    Configure,
    Reserve,
    Accept,
    Abort,
    Finish,
    Fail,
    Receipt,
}

impl Op {
    fn label(self) -> &'static str {
        match self {
            Self::Configure => "configured",
            Self::Reserve => "reserved",
            Self::Accept => "accepted",
            Self::Abort => "aborted",
            Self::Finish => "finished",
            Self::Fail => "failed",
            Self::Receipt => "receipt",
        }
    }
}

#[derive(Clone, Copy)]
enum Command<'a> {
    Configure(Limits),
    Request(Op, &'a str, Direction, &'a str),
}

fn token(s: &str) -> bool {
    (1..=48).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

impl Action {
    fn command(&self) -> Result<Command<'_>> {
        let request = match self {
            Self::Configure {
                a_to_b,
                b_to_a,
                workers_a,
                workers_b,
            } => {
                let limits = Limits {
                    lane: [*a_to_b, *b_to_a],
                    full: [*workers_a, *workers_b],
                };
                ensure!(
                    limits
                        .lane
                        .into_iter()
                        .chain(limits.full)
                        .all(|v| (1..=64).contains(&v)),
                    "Each handoff limit and full worker queue size must be 1 through 64"
                );
                return Ok(Command::Configure(limits));
            }
            Self::Reserve {
                id,
                direction,
                payload,
            } => (Op::Reserve, id, direction, payload),
            Self::Accept {
                id,
                direction,
                payload,
            } => (Op::Accept, id, direction, payload),
            Self::Abort {
                id,
                direction,
                payload,
            } => (Op::Abort, id, direction, payload),
            Self::Finish {
                id,
                direction,
                payload,
            } => (Op::Finish, id, direction, payload),
            Self::Fail {
                id,
                direction,
                payload,
            } => (Op::Fail, id, direction, payload),
            Self::Receipt {
                id,
                direction,
                payload,
            } => (Op::Receipt, id, direction, payload),
        };
        let (op, id, direction, payload) = request;
        ensure!(
            token(id) && token(payload),
            "Transfer IDs and payload tokens require 1 through 48 ASCII letters, digits, underscores or hyphens"
        );
        Ok(Command::Request(op, id, *direction, payload))
    }
}

// Store exactly the mutations, in their original authority order. Derived counters,
// lane occupancy and winners are never accepted from a deserialized snapshot.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    entries: Vec<Entry>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    action: Action,
    context: LocalContext,
}

#[derive(Clone, Copy)]
enum State {
    Reserved(u64),
    Aborted(u64),
    Accepted { at: u64, child: Option<(Op, u64)> },
}

#[derive(Clone, Copy)]
struct Ticket<'a> {
    direction: Direction,
    payload: &'a str,
    state: State,
}

#[derive(Default)]
struct Book<'a> {
    limits: Limits,
    configured: Option<u64>,
    last: Option<LocalContext>,
    tickets: BTreeMap<&'a str, Ticket<'a>>,
    used: [u16; 2],
    peak: [u16; 2],
    accepted: usize,
    aborted: usize,
    finished: usize,
    failed: usize,
}

enum Outcome {
    Commit(Op),
    Prior(Op, u64),
    Refusal(&'static str, Grade, &'static str),
}

impl Outcome {
    fn change(&self, ctx: &LocalContext) -> Change {
        match self {
            Self::Commit(op) => Change::new(
                op.label(),
                Grade::Hold,
                format!(
                    "Ordered {} at {}. Independent coverage is pending.",
                    op.label(),
                    ctx.position
                ),
                true,
            ),
            Self::Prior(op, at) => {
                let (grade, state) = if *at <= ctx.covered {
                    (Grade::Clear, "covered")
                } else {
                    (Grade::Hold, "pending coverage")
                };
                Change::new(
                    format!("receipt-{}", op.label()),
                    grade,
                    format!(
                        "Original {} at {at} is {state}. No new credit movement.",
                        op.label()
                    ),
                    false,
                )
            }
            Self::Refusal(code, grade, detail) => Change::new(*code, *grade, *detail, false),
        }
    }
}

impl<'a> Book<'a> {
    fn sources(&self) -> usize {
        self.tickets.len() - (self.accepted + self.aborted)
    }

    fn children(&self) -> usize {
        self.accepted - (self.finished + self.failed)
    }

    fn check(&self) -> Result<()> {
        let mut reservations = [0_u16; 2];
        let mut children = [0_u16; 2];
        let (mut aborted, mut finished, mut failed) = (0, 0, 0);
        for ticket in self.tickets.values() {
            let lane = ticket.direction.lane();
            match ticket.state {
                State::Reserved(_) => reservations[lane] += 1,
                State::Aborted(_) => aborted += 1,
                State::Accepted { child: None, .. } => children[lane] += 1,
                State::Accepted {
                    child: Some((Op::Finish, _)),
                    ..
                } => finished += 1,
                State::Accepted {
                    child: Some((Op::Fail, _)),
                    ..
                } => failed += 1,
                State::Accepted { .. } => anyhow::bail!("Invalid child disposition"),
            }
        }
        for i in 0..2 {
            ensure!(
                self.used[i] == reservations[i] + children[i]
                    && self.used[i] <= self.peak[i]
                    && self.peak[i] <= self.limits.lane[i],
                "Transfer lane failed credit conservation"
            );
        }
        let sources = usize::from(reservations[0] + reservations[1]);
        let open = usize::from(children[0] + children[1]);
        ensure!(
            self.accepted + self.aborted + sources == self.tickets.len()
                && self.finished + self.failed + open == self.accepted
                && (self.aborted, self.finished, self.failed) == (aborted, finished, failed),
            "Transfer terminal states disagree with the credit ledger"
        );
        Ok(())
    }

    fn apply(&mut self, action: &'a Action, ctx: &LocalContext) -> Result<Outcome> {
        use Outcome::Refusal;

        let command = action.command()?;
        ensure!(
            ctx.epoch > 0 && ctx.generation > 0 && ctx.covered < ctx.position,
            "Invalid transfer authority context"
        );
        if let Some(prev) = self.last {
            if ctx.position <= prev.position
                || ctx.epoch < prev.epoch
                || ctx.generation < prev.generation
                || ctx.covered < prev.covered
                || (prev.cancelled && !ctx.cancelled)
            {
                return Ok(Refusal(
                    "stale-context",
                    Grade::Block,
                    "Transfer authority or history regressed.",
                ));
            }
            if ctx.epoch > prev.epoch && ctx.covered < prev.position {
                return Ok(Refusal(
                    "recovery-gap",
                    Grade::Hold,
                    "Reconcile the prior epoch before continuing.",
                ));
            }
        }
        let outcome = match command {
            Command::Configure(limits) => self.configure(limits, ctx),
            Command::Request(op, id, direction, payload) => {
                self.request(op, id, direction, payload, ctx)
            }
        };
        if matches!(outcome, Outcome::Commit(_)) {
            self.last = Some(*ctx);
        }
        Ok(outcome)
    }

    fn configure(&mut self, limits: Limits, ctx: &LocalContext) -> Outcome {
        use Outcome::{Commit, Prior, Refusal};
        if let Some(at) = self.configured
            && self.limits == limits
        {
            return Prior(Op::Configure, at);
        }
        if self.last.is_some() || ctx.cancelled {
            return Refusal(
                "configuration-locked",
                Grade::Block,
                "Set both lane limits once before any transfer.",
            );
        }
        self.limits = limits;
        self.configured = Some(ctx.position);
        Commit(Op::Configure)
    }

    fn request(
        &mut self,
        op: Op,
        id: &'a str,
        direction: Direction,
        payload: &'a str,
        ctx: &LocalContext,
    ) -> Outcome {
        use Outcome::{Commit, Prior, Refusal};

        let lane = direction.lane();
        let at = ctx.position;
        let closed = ctx.cancelled || self.failed != 0;
        let no_start = Refusal(
            "closed",
            Grade::Block,
            "Cancellation or child failure prevents new work.",
        );
        let Some(ticket) = self.tickets.get_mut(id) else {
            if op != Op::Reserve {
                return Refusal(
                    "unknown",
                    Grade::Hold,
                    "No reservation for that identity. Reconcile before retrying.",
                );
            }
            if closed {
                return no_start;
            }
            if self.used[lane] >= self.limits.lane[lane] {
                return Refusal(
                    "capacity",
                    Grade::Hold,
                    "Lane full. Keep the parent at its scheduler without acquiring either credit.",
                );
            }
            self.tickets.insert(
                id,
                Ticket {
                    direction,
                    payload,
                    state: State::Reserved(at),
                },
            );
            self.used[lane] += 1;
            self.peak[lane] = self.peak[lane].max(self.used[lane]);
            return Commit(Op::Reserve);
        };

        // Identity and winner precede all checks for new work. Even a full lane,
        // epoch change, failure or cancellation cannot replace an ordered decision.
        if ticket.direction != direction || ticket.payload != payload {
            return Refusal(
                "identity-conflict",
                Grade::Block,
                "ID already binds a different direction or payload.",
            );
        }
        match (ticket.state, op) {
            (State::Reserved(pos), Op::Reserve) => Prior(Op::Reserve, pos),
            (State::Reserved(_), Op::Receipt) => Refusal(
                "undecided",
                Grade::Hold,
                "Reservation exists. No terminal decision yet.",
            ),
            (State::Reserved(_), Op::Accept) if closed => no_start,
            (State::Reserved(_), Op::Accept) => {
                // The arrival slot becomes the child's credit without a second allocation.
                ticket.state = State::Accepted { at, child: None };
                self.accepted += 1;
                Commit(op)
            }
            (State::Reserved(_), Op::Abort) => {
                ticket.state = State::Aborted(at);
                self.used[lane] -= 1;
                self.aborted += 1;
                Commit(op)
            }
            (State::Reserved(_), _) => {
                Refusal("no-acceptance", Grade::Hold, "No accepted child to settle.")
            }
            (State::Aborted(_), Op::Finish | Op::Fail) => {
                Refusal("no-child", Grade::Block, "An abort created no child.")
            }
            (State::Aborted(pos), _) => Prior(Op::Abort, pos),
            (
                State::Accepted {
                    child: Some((winner, pos)),
                    ..
                },
                Op::Finish | Op::Fail,
            ) => Prior(winner, pos),
            (
                State::Accepted {
                    at: accepted,
                    child: None,
                },
                Op::Finish | Op::Fail,
            ) => {
                if accepted > ctx.covered {
                    return Refusal(
                        "acceptance-pending",
                        Grade::Hold,
                        "Cover the acceptance before closing its child credit.",
                    );
                }
                ticket.state = State::Accepted {
                    at: accepted,
                    child: Some((op, at)),
                };
                self.used[lane] -= 1;
                if op == Op::Finish {
                    self.finished += 1;
                } else {
                    self.failed += 1;
                }
                Commit(op)
            }
            (State::Accepted { at, .. }, _) => Prior(Op::Accept, at),
        }
    }
}

impl Ledger {
    fn book(&self) -> Result<Book<'_>> {
        ensure!(
            self.entries.len() <= MAX_COMMITS,
            "Too many transfer mutations"
        );
        let mut book = Book::default();
        for entry in &self.entries {
            ensure!(
                matches!(
                    book.apply(&entry.action, &entry.context)?,
                    Outcome::Commit(_)
                ),
                "Transfer history contains an invalid or repeated mutation"
            );
        }
        book.check()?;
        Ok(book)
    }

    pub fn apply(&mut self, action: &Action, context: &LocalContext) -> Result<Change> {
        let mut book = self.book()?;
        let outcome = book.apply(action, context)?;
        if matches!(outcome, Outcome::Commit(_)) {
            if self.entries.len() == MAX_COMMITS {
                return Ok(Change::new(
                    "ledger-full",
                    Grade::Hold,
                    "Transfer journal full. Quarantine unresolved work.",
                    false,
                ));
            }
            book.check()?;
            self.entries.push(Entry {
                action: action.clone(),
                context: *context,
            });
        }
        Ok(outcome.change(context))
    }

    pub fn check(&self) -> Result<()> {
        self.book().map(|_| ())
    }

    /// Only a credit predicate. Publication also needs complete covered work and current authority.
    pub(crate) fn settlement(&self) -> Result<u64> {
        let book = self.book()?;
        Ok(u64::try_from(book.sources() + book.children())?)
    }

    pub fn drained(&self) -> bool {
        self.book().is_ok_and(|book| book.used == [0, 0])
    }

    pub fn failed(&self) -> bool {
        !self.book().is_ok_and(|book| book.failed == 0)
    }

    pub fn status(&self) -> String {
        let Ok(book) = self.book() else {
            return "Transfer history invalid. Quarantine.".into();
        };
        format!(
            "{} transfers, {} source/arrival pairs, {} open children, {} aborted, {} failed",
            book.tickets.len(),
            book.sources(),
            book.children(),
            book.aborted,
            book.failed
        )
    }
}
