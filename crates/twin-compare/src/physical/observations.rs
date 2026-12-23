use super::*;

pub(super) struct Census<'a> {
    pub input: &'a Input,
    pub sockets: BTreeMap<&'a str, &'a Socket>,
    pub readings: BTreeMap<(&'a str, Phase), &'a Reading>,
    pub by_id: BTreeMap<&'a str, &'a Reading>,
    pub children: BTreeMap<&'a str, Vec<&'a Observation>>,
    conflicts: BTreeMap<&'a str, Verdict>,
}

impl<'a> Census<'a> {
    pub fn new(input: &'a Input) -> Self {
        let mut children = BTreeMap::<_, Vec<_>>::new();
        for o in &input.observations {
            children.entry(o.reading.as_str()).or_default().push(o);
        }
        let mut census = Self {
            input,
            sockets: input.sockets.iter().map(|s| (s.id.as_str(), s)).collect(),
            readings: input
                .readings
                .iter()
                .map(|r| ((r.port.socket.as_str(), r.phase), r))
                .collect(),
            by_id: input.readings.iter().map(|r| (r.id.as_str(), r)).collect(),
            children,
            conflicts: BTreeMap::new(),
        };
        census.conflicts = census.coverage_conflicts();
        census
    }

    // The same proof can appear in different fields of two records. Include
    // the parent phone when judging a downstream attachment in either view.
    pub(super) fn witnesses(&self, o: &Observation) -> Vec<String> {
        let r = self.by_id[o.reading.as_str()];
        let mut witnesses = vec![r.witness.clone(), o.witness.clone()];
        if let Some(phone) = &o.behind {
            witnesses.extend(
                self.children[r.id.as_str()]
                    .iter()
                    .filter(|p| p.role == Role::Phone && &p.endpoint == phone)
                    .map(|p| p.witness.clone()),
            );
        }
        witnesses
    }

    fn reading_proof<'b>(&'b self, r: &'b Reading) -> impl Iterator<Item = &'b str> {
        std::iter::once(r.witness.as_str()).chain(
            self.children
                .get(r.id.as_str())
                .into_iter()
                .flatten()
                .map(|o| o.witness.as_str()),
        )
    }

    fn independent(&self, a: &Reading, b: &Reading) -> bool {
        let left: BTreeSet<_> = self.reading_proof(a).collect();
        !self.reading_proof(b).any(|w| left.contains(w))
    }

    // A plan compares two sockets over multiple phases. A single proof
    // cannot independently certify two of those readings in different roles.
    pub(super) fn reused_proof(&self, m: &Move, phase: Phase, socket: &str) -> bool {
        let Some(&reading) = self.readings.get(&(socket, phase)) else {
            return false;
        };
        for p in [Phase::Before, Phase::After, Phase::Reversed] {
            if p == Phase::Reversed && m.reversal.is_none() {
                continue;
            }
            for target in [&m.old, &m.new] {
                if self
                    .readings
                    .get(&(target.port.socket.as_str(), p))
                    .is_some_and(|other| {
                        other.id != reading.id && !self.independent(reading, other)
                    })
                {
                    return true;
                }
            }
        }
        false
    }

    // A phase name cannot override contradictory observations that remain
    // authoritative over the same interval on the same physical socket.
    fn coverage_conflicts(&self) -> BTreeMap<&'a str, Verdict> {
        let mut conflicts = BTreeMap::new();
        for a in &self.input.readings {
            for p in [Phase::After, Phase::Reversed]
                .into_iter()
                .filter(|p| *p > a.phase)
            {
                let Some(&b) = self.readings.get(&(a.port.socket.as_str(), p)) else {
                    continue;
                };
                if a.port != b.port || !a.valid.expand(a.skew).overlaps(b.valid.expand(b.skew)) {
                    continue;
                }
                let left = self.snapshot(&a.port.socket, a.phase);
                let right = self.snapshot(&b.port.socket, p);
                let complete =
                    |s: &Snapshot| matches!(s.occupancy, Occupancy::Empty | Occupancy::Direct);
                let contradicts = |known: &Snapshot, other: &Snapshot| {
                    complete(known)
                        && !matches!(other.occupancy, Occupancy::Disputed | Occupancy::Unobserved)
                        && other.direct.iter().any(|e| !known.direct.contains(e))
                };
                if !contradicts(&left, &right) && !contradicts(&right, &left) {
                    continue;
                }
                let outcome = if self.independent(a, b)
                    && a.valid.shrink(a.skew).overlaps(b.valid.shrink(b.skew))
                {
                    Block
                } else {
                    Hold
                };
                for id in [&a.id, &b.id] {
                    let existing = conflicts.entry(id.as_str()).or_insert(Clear);
                    *existing = Verdict::all([*existing, outcome]);
                }
            }
        }
        conflicts
    }
    pub fn note_conflicts(&self, findings: &mut Vec<Finding>) {
        let mut by_socket = BTreeMap::<_, Vec<_>>::new();
        for (&id, &status) in &self.conflicts {
            by_socket
                .entry(&self.by_id[id].port.socket)
                .or_default()
                .push((id, status));
        }
        for (socket, conflicts) in by_socket {
            note(
                findings,
                "coverage",
                socket,
                Verdict::all(conflicts.iter().map(|c| c.1)),
                "Different endpoint sets have overlapping validity on this physical socket.",
                conflicts.iter().map(|c| c.0.to_owned()).collect(),
                "Reconcile the socket readings, expiration and clock bounds before accepting either phase.",
            );
        }
    }
    fn trusted(&self, r: &Reading) -> bool {
        self.sockets.get(r.port.socket.as_str()).is_some_and(|s| {
            s.location == r.port.location
                && s.member_verified == Some(true)
                && s.valid.covers(r.valid.expand(r.skew))
        }) && valid_id(&r.witness)
            && r.valid.start.checked_sub(r.skew).is_some()
            && r.valid.end.checked_add(r.skew).is_some()
            && r.valid.shrink(r.skew).valid()
    }
    fn snapshot(&self, socket: &str, phase: Phase) -> Snapshot {
        let mut snap = Snapshot {
            phase,
            occupancy: Occupancy::Unobserved,
            reading: None,
            direct: vec![],
            transit: vec![],
            observations: vec![],
            unknown_address: vec![],
        };
        let Some(&reading) = self.readings.get(&(socket, phase)) else {
            return snap;
        };
        snap.reading = Some(reading.id.clone());
        let children = self
            .children
            .get(reading.id.as_str())
            .map_or(&[][..], Vec::as_slice);
        let mut supported = self.trusted(reading);
        let mut witnesses = BTreeSet::from([&reading.witness]);
        let mut roles = BTreeMap::new();
        for o in children {
            snap.observations.push(o.id.clone());
            if o.address.as_ref().is_none_or(|a| a.trim().is_empty()) {
                snap.unknown_address.push(o.id.clone());
            }
            supported &= valid_id(&o.witness) && witnesses.insert(&o.witness);
            let role = (o.role, o.behind.as_deref());
            supported &= roles
                .insert(o.endpoint.as_str(), role)
                .is_none_or(|prior| prior == role);
            if o.role == Role::Downstream {
                supported &= children.iter().any(|p| {
                    p.role == Role::Phone
                        && p.endpoint != o.endpoint
                        && Some(&p.endpoint) == o.behind.as_ref()
                });
            } else {
                supported &= o.behind.is_none();
            }
            if o.role == Role::Transit {
                snap.transit.push(o.endpoint.clone());
            } else {
                snap.direct.push(o.endpoint.clone());
            }
        }
        snap.direct.sort();
        snap.direct.dedup();
        snap.transit.sort();
        snap.transit.dedup();
        snap.occupancy = match reading.coverage {
            Coverage::VerifiedEmpty if children.is_empty() && supported => Occupancy::Empty,
            Coverage::Unobserved if children.is_empty() => Occupancy::Unobserved,
            Coverage::Partial if supported => Occupancy::Partial,
            Coverage::Enumerated if supported && !children.is_empty() => {
                match (snap.direct.is_empty(), snap.transit.is_empty()) {
                    (true, _) => Occupancy::Transit,
                    (_, true) => Occupancy::Direct,
                    _ => Occupancy::Mixed,
                }
            }
            _ => Occupancy::Disputed,
        };
        if self.conflicts.contains_key(reading.id.as_str()) {
            snap.occupancy = Occupancy::Disputed;
        }
        snap
    }
    pub fn socket_rows(&self, reservations: &[ReservationReview]) -> Vec<SocketReview> {
        self.sockets
            .values()
            .map(|s| {
                let bound = reservations.iter().filter(|r| r.claim.port.socket == s.id);
                SocketReview {
                    port: s.binding(),
                    phase_states: [Phase::Before, Phase::After, Phase::Reversed]
                        .into_iter()
                        .map(|p| self.snapshot(&s.id, p))
                        .collect(),
                    reservations: bound.clone().map(|r| r.id.clone()).collect(),
                    impacted_moves: bound
                        .filter(|r| r.decision != Clear)
                        .filter_map(|r| r.movement.clone())
                        .collect(),
                }
            })
            .collect()
    }
    pub fn compare(
        &self,
        port: &Binding,
        phase: Phase,
        window: Window,
        expected: &[String],
        overlaps: &[IdentityOverlap],
    ) -> Comparison {
        let snap = self.snapshot(&port.socket, phase);
        let mut expected = expected.to_vec();
        expected.sort();
        let missing: Vec<_> = expected
            .iter()
            .filter(|e| !snap.direct.contains(e))
            .cloned()
            .collect();
        let unexpected: Vec<_> = snap
            .direct
            .iter()
            .filter(|e| !expected.contains(e))
            .cloned()
            .collect();
        let at = if phase == Phase::Before {
            window.start
        } else {
            window.end - 1
        };
        let binding = self.sockets.get(port.socket.as_str()).map_or(Hold, |s| {
            if port.location != s.location || s.member_verified == Some(false) {
                Block
            } else if s.member_verified.is_none() || !s.valid.contains(at) {
                Hold
            } else {
                Clear
            }
        });
        let measured = self
            .readings
            .get(&(port.socket.as_str(), phase))
            .map_or(Hold, |r| {
                if &r.port != port {
                    return Block;
                }
                if let Some(&conflict) = self.conflicts.get(r.id.as_str()) {
                    return conflict;
                }
                if !r.valid.shrink(r.skew).contains(at)
                    || (phase != Phase::Before
                        && r.valid.start.saturating_sub(r.skew) < window.start)
                {
                    return Hold;
                }
                match snap.occupancy {
                    Occupancy::Direct | Occupancy::Empty
                        if unexpected.is_empty() && missing.is_empty() =>
                    {
                        Clear
                    }
                    Occupancy::Direct | Occupancy::Empty => Block,
                    Occupancy::Mixed if !unexpected.is_empty() => Block,
                    _ => Hold,
                }
            });
        let related = overlaps.iter().filter(|o| {
            expected.contains(&o.endpoint)
                && (snap.observations.contains(&o.first) || snap.observations.contains(&o.second))
        });
        let decision = Verdict::all(
            [binding, measured]
                .into_iter()
                .chain(related.map(|o| o.decision)),
        );
        Comparison {
            socket: port.socket.clone(),
            expected,
            observed: snap.direct,
            missing,
            unexpected,
            decision,
        }
    }
    pub fn overlaps(&self, findings: &mut Vec<Finding>) -> Vec<IdentityOverlap> {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for o in &self.input.observations {
            if o.role != Role::Transit {
                groups.entry(&o.endpoint).or_default().push(o);
            }
        }
        let mut out = Vec::new();
        for (endpoint, children) in groups {
            let start = out.len();
            for (index, a) in children.iter().enumerate() {
                let ra = self.by_id[a.reading.as_str()];
                let first = self.witnesses(a);
                for b in &children[index + 1..] {
                    let rb = self.by_id[b.reading.as_str()];
                    let wa = ra.valid.expand(ra.skew);
                    let wb = rb.valid.expand(rb.skew);
                    if ra.port.socket == rb.port.socket || !wa.overlaps(wb) {
                        continue;
                    }
                    let common = Window {
                        start: wa.start.max(wb.start),
                        end: wa.end.min(wb.end),
                    };
                    let authoritative = self.trusted(ra)
                        && self.trusted(rb)
                        && self.snapshot(&ra.port.socket, ra.phase).occupancy == Occupancy::Direct
                        && self.snapshot(&rb.port.socket, rb.phase).occupancy == Occupancy::Direct
                        && !self.witnesses(b).iter().any(|w| first.contains(w));
                    let confirmed = authoritative
                        && ra.valid.shrink(ra.skew).overlaps(rb.valid.shrink(rb.skew));
                    let allowed = authoritative
                        && self.input.multihoming.iter().any(|h| {
                            h.endpoint == *endpoint
                                && h.valid.covers(common)
                                && valid_id(&h.witness)
                                && h.ports.contains(&ra.port)
                                && h.ports.contains(&rb.port)
                        });
                    let (decision, reason) = if allowed {
                        (
                            Clear,
                            "Both bindings and the full possible overlap are authorized.",
                        )
                    } else if confirmed && self.input.exclusive.contains(endpoint) {
                        (
                            Block,
                            "Exclusive endpoint has overlapping confirmed socket intervals.",
                        )
                    } else if !confirmed {
                        (
                            Hold,
                            "Clock bounds or incomplete evidence leave the overlap uncertain.",
                        )
                    } else {
                        (
                            Hold,
                            "Concurrent observations require explicit multihoming authority.",
                        )
                    };
                    out.push(IdentityOverlap {
                        endpoint: endpoint.clone(),
                        first: a.id.clone(),
                        second: b.id.clone(),
                        decision,
                        reason: reason.into(),
                    });
                }
            }
            let rows = &out[start..];
            if !rows.is_empty() {
                note(
                    findings,
                    "identity",
                    endpoint,
                    Verdict::all(rows.iter().map(|x| x.decision)),
                    format!(
                        "{} cross-socket overlaps require joint identity review.",
                        rows.len()
                    ),
                    rows.iter()
                        .flat_map(|x| [x.first.clone(), x.second.clone()])
                        .collect(),
                    "Recheck authoritative times, forwarding role and multihoming permission.",
                );
            }
        }
        out
    }
}
