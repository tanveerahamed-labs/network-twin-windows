//! Return observations grouped by the full exchange key. Filtering for an
//! order is a separate operation from checking the observed path itself.
use super::*;

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    /// The original B-bound H rule class of the Orders profile.
    H,
    Named(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Use {
    DifferentExchange,
    NoBridge,
    SameFamily,
    WrongDirection,
    PureAck,
    OutsideResponse,
    MissingPath,
    Conflict,
    Discard,
    Coverage,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Applied {
    pub witness: String,
    pub revision: String,
    pub action: Action,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Segment {
    pub witness: String,
    pub at: u32,
    pub crossed_at: u32,
    pub direction: Direction,
    pub payload: Option<ByteRange>,
    pub discarded: bool,
    pub path: Option<String>,
    pub control: Option<Control>,
    pub path_witnesses: Vec<String>,
    pub rules: Vec<Applied>,
    /// Whether the observed packet agrees with its own effective path.
    /// Missing policy evidence does not erase a receiver observation.
    pub path_consistency: State,
    pub use_for_r: Use,
    pub counted_for_r: Option<ByteRange>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub exchange: Exchange,
    pub bridge_to_r: Vec<String>,
    pub establishment: Vec<String>,
    pub database_receipt: Vec<String>,
    pub segments: Vec<Segment>,
    /// Raw response payload union on this exchange after checking its
    /// own path. It has no R-specific byte limits or implicit order link.
    pub received: Vec<ByteRange>,
    pub discards: Vec<String>,
    pub conflicts: Vec<Conflict>,
}

pub(super) struct ResultSet {
    pub drop: Stage,
    pub delivery: Stage,
    pub received: Vec<ByteRange>,
    pub missing: Vec<ByteRange>,
    pub transports: Vec<Report>,
}

struct Packet<'a> {
    record: &'a Record,
    crossed_at: u32,
    direction: Direction,
    payload: Option<ByteRange>,
    discard: Option<&'a str>,
}

impl<'a> Packet<'a> {
    fn from_record(r: &'a Record) -> Option<(&'a Exchange, Self)> {
        match &r.event {
            Event::Discard {
                exchange,
                direction,
                bytes,
                revision,
            } => Some((
                exchange,
                Self {
                    record: r,
                    crossed_at: r.at,
                    direction: *direction,
                    payload: Some(*bytes),
                    discard: Some(revision),
                },
            )),
            Event::Received {
                exchange,
                direction,
                bytes,
                crossed_at,
            } => Some((
                exchange,
                Self {
                    record: r,
                    crossed_at: *crossed_at,
                    direction: *direction,
                    payload: *bytes,
                    discard: None,
                },
            )),
            _ => None,
        }
    }

    fn inspect(&self, rows: &[&'a Record], x: &Exchange, linked: bool) -> (Segment, Rows<'a>) {
        let r = self.record;
        let at = self.crossed_at;
        let paths = select(rows, |p| {
            matches!(&p.event,
            Event::ReturnPath { member, generation, .. } if *member == x.member && *generation == x.generation)
        });
        let mut path_refs = Vec::new();
        let mut candidates = BTreeSet::new();
        if self.direction == Direction::Response && self.payload.is_some() {
            for p in &paths {
                if let Event::ReturnPath {
                    path,
                    control,
                    until,
                    ..
                } = &p.event
                    && p.at <= at
                    && at < *until
                {
                    path_refs.push(*p);
                    candidates.insert((path.clone(), control.clone()));
                }
            }
            // The legacy subject carries an implicit H traversal. An
            // effective H discard remains independently inspectable when
            // its request bridge is withdrawn. A receiver on another
            // generation still needs an explicit witness to its own path.
            let applied_h = self.discard.is_some_and(|revision| rows.iter().any(|rule| {
                rule.at <= at && matches!(&rule.event, Event::HRule { revision: id, until, .. } if id == revision && at < *until)
            }));
            if (linked || applied_h) && x.member == "B" && paths.is_empty() {
                candidates.insert(("Orders database return".into(), Control::H));
            }
        }
        let installed = select(rows, |h| {
            h.at <= at
                && match &h.event {
                    Event::HRule { until, .. } => {
                        at < *until && candidates.iter().any(|(_, c)| *c == Control::H)
                    }
                    Event::ReturnRule {
                        path,
                        control,
                        until,
                        ..
                    } => {
                        at < *until
                            && candidates.iter().any(|(p, c)| {
                                p == path && matches!(c,Control::Named(id) if id==control)
                            })
                    }
                    _ => false,
                }
        });
        let mut applied = Vec::new();
        let mut incompatible = candidates.len() > 1;
        for rule in &installed {
            if let Event::HRule {
                revision, action, ..
            }
            | Event::ReturnRule {
                revision, action, ..
            } = &rule.event
            {
                incompatible |= match self.discard {
                    Some(expected) => *action != Action::Deny || revision != expected,
                    None => *action == Action::Deny,
                };
                applied.push(Applied {
                    witness: rule.id.clone(),
                    revision: revision.clone(),
                    action: *action,
                });
            }
        }
        let path_consistency = if incompatible {
            State::Conflict
        } else if applied.is_empty() {
            State::Unknown
        } else {
            State::Observed
        };
        let selected = (candidates.len() == 1)
            .then(|| candidates.pop_first())
            .flatten();
        let path_witnesses = ids(&path_refs);
        let mut proof = path_refs;
        proof.extend(installed);
        proof.push(r);
        (
            Segment {
                witness: r.id.clone(),
                at: r.at,
                crossed_at: at,
                direction: self.direction,
                payload: self.payload,
                discarded: self.discard.is_some(),
                path: selected.as_ref().map(|(p, _)| p.clone()),
                control: selected.map(|(_, c)| c),
                rules: applied,
                path_witnesses,
                path_consistency,
                use_for_r: Use::NoBridge,
                counted_for_r: None,
            },
            proof,
        )
    }
}

/// Only evidence admitted here contributes to R's ordered proof. A contradictory
/// receipt is retained in its own segment and never closes a missing byte gap.
#[derive(Default)]
struct Linked<'a> {
    drops: Rows<'a>,
    discarded_proof: Rows<'a>,
    receipts: Rows<'a>,
    receipt_proof: Rows<'a>,
    merged: Vec<ByteRange>,
    completion: Option<u32>,
    disputed_drop: bool,
    disputed_receipt: bool,
}
impl<'a> Linked<'a> {
    fn include(
        &mut self,
        timeline: &Timeline<'a>,
        p: &Packet<'a>,
        segment: &mut Segment,
        proof: Rows<'a>,
        conflicts: &mut Vec<Conflict>,
    ) -> Use {
        if !independent(&timeline.bridges, p.record) {
            return Use::SameFamily;
        }
        if p.direction != Direction::Response {
            return Use::WrongDirection;
        }
        let Some(raw) = p.payload else {
            return Use::PureAck;
        };
        let Some(bytes) = clip(raw) else {
            return Use::OutsideResponse;
        };
        if p.discard.is_some()
            && segment.control.is_none()
            && segment.path_consistency != State::Conflict
        {
            return Use::MissingPath;
        }
        let (disputed, evidence, predicate) = if p.discard.is_some() {
            (&mut self.disputed_drop, &mut self.discarded_proof, "r.drop")
        } else {
            (
                &mut self.disputed_receipt,
                &mut self.receipt_proof,
                "r.delivery",
            )
        };
        let mut witness = support(&timeline.bridges, p.record);
        witness.extend(proof);
        let impossible = !timeline.permits(p.crossed_at);
        if impossible {
            timeline.ordering_conflict(&[p.record], conflicts, predicate);
            witness.extend(timeline.prerequisites.iter().copied());
        }
        if segment.path_consistency == State::Conflict {
            conflict(
                conflicts,
                predicate,
                &witness,
                "The packet and its time-valid return path disagree.",
            );
        }
        evidence.extend(witness);
        if impossible || segment.path_consistency == State::Conflict {
            *disputed = true;
            return Use::Conflict;
        }
        if p.discard.is_some() {
            self.drops.push(p.record);
            Use::Discard
        } else {
            self.receipts.push(p.record);
            self.merged.push(bytes);
            self.merged = union(std::mem::take(&mut self.merged));
            if self.completion.is_none() && gaps(&self.merged).is_empty() {
                self.completion = Some(p.record.at);
            }
            segment.counted_for_r = Some(bytes);
            Use::Coverage
        }
    }

    fn finish(self, deadline: Option<u32>, transports: Vec<Report>) -> ResultSet {
        let mut drop = stage(
            &self.drops,
            "Enforcement",
            "Link a discard to the returning bytes and effective rule.",
            deadline,
        );
        drop.witnesses = ids(&self.discarded_proof);
        if self.disputed_drop && self.drops.is_empty() {
            mark(
                &mut drop,
                State::Conflict,
                "Reconcile the discard time, database receipt and effective revision.",
            );
        }
        let missing = gaps(&self.merged);
        let mut delivery = stage(
            &self.receipts,
            "Database transport",
            "Verify all response bytes on this generation.",
            deadline,
        );
        delivery.finish = self.completion;
        delivery.witnesses = ids(&self.receipt_proof);
        if !missing.is_empty() {
            if self.disputed_receipt {
                mark(
                    &mut delivery,
                    State::Conflict,
                    "Reconcile the receiver, database and enforcement witnesses.",
                );
            } else {
                mark(
                    &mut delivery,
                    State::Unknown,
                    "Account for the missing response byte ranges.",
                );
            }
        }
        ResultSet {
            drop,
            delivery,
            received: self.merged,
            missing,
            transports,
        }
    }
}

pub(super) fn evaluate<'a>(
    rows: &[&'a Record],
    timeline: Option<&Timeline<'a>>,
    deadline: Option<u32>,
    conflicts: &mut Vec<Conflict>,
) -> ResultSet {
    let mut groups = BTreeMap::<&Exchange, Vec<Packet<'a>>>::new();
    for r in rows {
        if let Some((x, p)) = Packet::from_record(r) {
            groups.entry(x).or_default().push(p);
        } else if let Event::DatabaseReceipt { exchange } = &r.event {
            groups.entry(exchange).or_default();
        }
    }
    if let Some(t) = timeline {
        groups.entry(t.exchange).or_default();
    }
    let mut linked = Linked::default();
    let mut transports = Vec::new();
    for (x, packets) in groups {
        let subject = timeline.filter(|t| t.exchange == x);
        let mut report = Report {
            exchange: x.clone(),
            bridge_to_r: subject.map(|t| ids(&t.bridges)).unwrap_or_default(),
            establishment: ids(&select(
                rows,
                |r| matches!(&r.event,Event::Established { member,generation } if *member==x.member && *generation==x.generation),
            )),
            database_receipt: ids(&select(
                rows,
                |r| matches!(&r.event,Event::DatabaseReceipt { exchange } if exchange==x),
            )),
            segments: Vec::new(),
            received: Vec::new(),
            discards: Vec::new(),
            conflicts: Vec::new(),
        };
        for p in packets {
            let (mut s, proof) = p.inspect(rows, x, subject.is_some());
            if s.path_consistency == State::Conflict {
                conflict(
                    &mut report.conflicts,
                    "transport.return",
                    &proof,
                    "The observed segment and the effective path or rule at traversal cannot both hold.",
                );
            } else if s.direction == Direction::Response {
                if s.discarded {
                    report.discards.push(s.witness.clone());
                } else if let Some(bytes) = s.payload {
                    report.received.push(bytes);
                }
            }
            s.use_for_r = match subject {
                Some(t) => linked.include(t, &p, &mut s, proof, conflicts),
                None if timeline.is_some() => Use::DifferentExchange,
                None => Use::NoBridge,
            };
            report.segments.push(s);
        }
        report.received = union(report.received);
        transports.push(report);
    }
    linked.finish(deadline, transports)
}

pub(super) fn example() -> Result<Input> {
    let mut input = super::example("contradiction")?;
    let original = input
        .records
        .iter()
        .find_map(|r| match &r.event {
            Event::Dispatch {
                attempt: Attempt::R,
                exchange,
                ..
            } => Some(exchange.clone()),
            _ => None,
        })
        .ok_or_else(|| anyhow::anyhow!("missing example exchange"))?;
    let other = Exchange {
        generation: "tcp-side".into(),
        stream: "db-side".into(),
        operation: "operation-side".into(),
        ..original.clone()
    };
    let mut add = |id: &str, observer, at, event| {
        input.records.push(Record {
            id: id.into(),
            family: format!("{id}-source"),
            observer,
            case: "J".into(),
            realm: "W".into(),
            service: "Orders".into(),
            at,
            known_at: at,
            event,
        });
    };
    add(
        "primary-route",
        Observer::Transport,
        35400,
        Event::ReturnPath {
            member: original.member,
            generation: original.generation,
            path: "primary".into(),
            control: Control::H,
            until: DAY,
        },
    );
    add(
        "side-open",
        Observer::Transport,
        35500,
        Event::Established {
            member: other.member.clone(),
            generation: other.generation.clone(),
        },
    );
    add(
        "side-route",
        Observer::Transport,
        35500,
        Event::ReturnPath {
            member: other.member.clone(),
            generation: other.generation.clone(),
            path: "side".into(),
            control: Control::Named("edge".into()),
            until: DAY,
        },
    );
    add(
        "side-permit",
        Observer::Enforcer,
        36000,
        Event::ReturnRule {
            path: "side".into(),
            control: "edge".into(),
            revision: "permit-v3".into(),
            action: Action::Permit,
            until: DAY,
        },
    );
    add(
        "side-db",
        Observer::Database,
        36600,
        Event::DatabaseReceipt {
            exchange: other.clone(),
        },
    );
    add(
        "side-payload",
        Observer::Receiver,
        36602,
        Event::Received {
            exchange: other,
            direction: Direction::Response,
            bytes: Some(ByteRange {
                start: FIRST,
                end: END,
            }),
            crossed_at: 36601,
        },
    );
    Ok(input)
}
