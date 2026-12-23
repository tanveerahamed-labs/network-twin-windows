//! Attachment history is separate from change intent. It does not consult
//! move plans, phase order, field actions or service receipts.
use super::*;
use AttachmentStatus::*;

fn explanation(status: AttachmentStatus) -> (&'static str, &'static str) {
    match status {
        Verified => (
            "Verified socket and endpoint evidence for this interval.",
            "Compare with the next independently evidenced interval for the same incarnation.",
        ),
        TransitCandidate => (
            "A transit sighting cannot establish direct attachment.",
            "Follow the evidenced forwarding domain to the next hop and check its access-side observations.",
        ),
        UnverifiedBinding => (
            "The socket incarnation, member or evidence binding is unverified.",
            "Reconcile the full physical binding and obtain distinct observation witnesses.",
        ),
        IncompleteCoverage => (
            "Coverage is incomplete, mixed or disputed.",
            "Obtain a complete access-side reading with the parent phone where applicable.",
        ),
        StaleEvidence => (
            "The recorded interval is outside the supplied socket lifetime.",
            "Obtain a dated observation for this socket incarnation.",
        ),
        UncertainClock => (
            "Clock bounds leave no verified interval within the socket lifetime.",
            "Recheck clock uncertainty, expiry and the socket lifetime.",
        ),
        PossibleOverlap => (
            "Clock bounds permit overlapping assignments.",
            "Narrow the clock bounds before inferring the direction of a move.",
        ),
        PermittedMultihoming => (
            "Explicit authority covers both bindings and the possible overlap.",
            "Keep the concurrent attachments separate while the multihoming authority applies.",
        ),
        ExclusiveConflict => (
            "An exclusive identity has confirmed overlapping socket assignments.",
            "Reconcile the conflicting access observations and their expiry.",
        ),
        CompetingRows => (
            "Competing or repeated evidence prevents a unique attachment history.",
            "Reconcile the competing sightings and obtain independent evidence.",
        ),
        MissingAuthority => (
            "The sighting is verified. Exclusive attachment is unknown for this identity.",
            "Confirm whether this endpoint incarnation is exclusive or legitimately multihomed.",
        ),
        RoleChange => (
            "The forwarding role or downstream parent differs between observations.",
            "Verify the role and phone relationship at each socket before comparing them.",
        ),
    }
}

fn assess(
    census: &observations::Census<'_>,
    o: &Observation,
    state: Occupancy,
) -> AttachmentReview {
    let r = census.by_id[o.reading.as_str()];
    let port = census.sockets[r.port.socket.as_str()];
    let possible = r.valid.expand(r.skew);
    let core = r.valid.shrink(r.skew);
    let witnesses = census.witnesses(o);
    let status = if o.role == Role::Transit {
        TransitCandidate
    } else if port.location != r.port.location
        || port.member_verified != Some(true)
        || !valid_id(&r.witness)
        || !valid_id(&o.witness)
        || r.witness == o.witness
    {
        UnverifiedBinding
    } else if !port.valid.covers(r.valid) {
        StaleEvidence
    } else if !core.valid()
        || r.valid.start.checked_sub(r.skew).is_none()
        || r.valid.end.checked_add(r.skew).is_none()
        || !port.valid.covers(possible)
    {
        UncertainClock
    } else if r.coverage != Coverage::Enumerated || state != Occupancy::Direct {
        IncompleteCoverage
    } else {
        Verified
    };
    let evidence = AttachmentEvidence {
        endpoint: o.endpoint.clone(),
        observation: o.id.clone(),
        reading: r.id.clone(),
        port: r.port.clone(),
        role: o.role,
        behind: o.behind.clone(),
        valid: r.valid,
        skew: r.skew,
        possible,
        confirmed: core.valid().then_some(core),
        witnesses,
    };
    AttachmentReview {
        evidence,
        status,
        related: vec![],
        reason: String::new(),
        next: String::new(),
    }
}

fn priority(s: AttachmentStatus) -> u8 {
    match s {
        Verified => 0,
        MissingAuthority => 1,
        RoleChange => 2,
        PermittedMultihoming => 3,
        PossibleOverlap => 4,
        CompetingRows => 5,
        ExclusiveConflict => 6,
        TransitCandidate | UnverifiedBinding | IncompleteCoverage | StaleEvidence
        | UncertainClock => 7,
    }
}

fn flag(row: &mut AttachmentReview, status: AttachmentStatus, other: &str) {
    if priority(status) > priority(row.status) {
        row.status = status;
    }
    row.related.push(other.into());
}

fn overlap<'a>(
    input: &'a Input,
    a: &AttachmentReview,
    b: &AttachmentReview,
) -> Option<(AttachmentStatus, Option<&'a str>)> {
    let (x, y) = (&a.evidence, &b.evidence);
    if x.reading == y.reading || x.witnesses.iter().any(|w| y.witnesses.contains(w)) {
        return Some((CompetingRows, None));
    }
    if !x.possible.overlaps(y.possible) {
        return None;
    }
    if priority(a.status) == 7 || priority(b.status) == 7 {
        return Some((CompetingRows, None));
    }
    if x.port == y.port {
        return (x.role != y.role || x.behind != y.behind).then_some((RoleChange, None));
    }
    let common = Window {
        start: x.possible.start.max(y.possible.start),
        end: x.possible.end.min(y.possible.end),
    };
    if let Some(h) = input.multihoming.iter().find(|h| {
        h.endpoint == x.endpoint
            && h.ports.contains(&x.port)
            && h.ports.contains(&y.port)
            && h.valid.covers(common)
            && valid_id(&h.witness)
    }) {
        return Some((PermittedMultihoming, Some(&h.witness)));
    }
    if !x
        .confirmed
        .zip(y.confirmed)
        .is_some_and(|(l, r)| l.overlaps(r))
    {
        return Some((PossibleOverlap, None));
    }
    Some((
        if input.exclusive.contains(&x.endpoint) {
            ExclusiveConflict
        } else {
            CompetingRows
        },
        None,
    ))
}

fn classify(input: &Input, rows: &mut [AttachmentReview], group: &[usize]) {
    for (offset, &i) in group.iter().enumerate() {
        for &j in &group[offset + 1..] {
            let (left, right) = rows.split_at_mut(j);
            let (a, b) = (&mut left[i], &mut right[0]);
            if let Some((status, witness)) = overlap(input, a, b) {
                flag(a, status, &b.evidence.observation);
                flag(b, status, &a.evidence.observation);
                if let Some(w) = witness {
                    a.related.push(w.into());
                    b.related.push(w.into());
                }
            }
        }
    }
    if group.len() > 1 {
        for &k in group {
            let row = &mut rows[k];
            if row.status == Verified && !input.exclusive.contains(&row.evidence.endpoint) {
                row.status = MissingAuthority;
            }
        }
    }
    for pair in group.windows(2) {
        let (left, right) = rows.split_at_mut(pair[1]);
        let (a, b) = (&mut left[pair[0]], &mut right[0]);
        if a.evidence.role != b.evidence.role || a.evidence.behind != b.evidence.behind {
            flag(a, RoleChange, &b.evidence.observation);
            flag(b, RoleChange, &a.evidence.observation);
        }
    }
}

pub(super) fn infer(
    census: &observations::Census<'_>,
    sockets: &[SocketReview],
) -> (Vec<AttachmentReview>, Vec<AttachmentChange>) {
    let states: BTreeMap<_, _> = sockets
        .iter()
        .flat_map(|s| s.phase_states.iter())
        .filter_map(|s| s.reading.as_deref().map(|r| (r, s.occupancy)))
        .collect();
    let mut rows: Vec<_> = census
        .input
        .observations
        .iter()
        .map(|o| assess(census, o, states[o.reading.as_str()]))
        .collect();
    rows.sort_by(|a, b| {
        let (x, y) = (&a.evidence, &b.evidence);
        (
            &x.endpoint,
            x.possible.start,
            x.possible.end,
            &x.observation,
        )
            .cmp(&(
                &y.endpoint,
                y.possible.start,
                y.possible.end,
                &y.observation,
            ))
    });
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    for (index, row) in rows.iter().enumerate() {
        if row.evidence.role != Role::Transit {
            groups
                .entry(row.evidence.endpoint.clone())
                .or_default()
                .push(index);
        }
    }
    for group in groups.values() {
        classify(census.input, &mut rows, group);
    }
    // A downstream identity has its own witnesses. Its apparent transition
    // additionally needs a verified transition by the same parent phone.
    let observed = |r: &AttachmentReview| matches!(r.status, Verified | MissingAuthority);
    let mut transitions = Vec::new();
    let mut phones = BTreeSet::new();
    for downstream in [false, true] {
        for group in groups.values() {
            for pair in group.windows(2) {
                let (a, b) = (&rows[pair[0]], &rows[pair[1]]);
                let (from, to) = (&a.evidence, &b.evidence);
                if (from.role == Role::Downstream) != downstream
                    || !observed(a)
                    || !observed(b)
                    || from.port.socket == to.port.socket
                    || from.possible.end > to.possible.start
                    || from.role != to.role
                    || from.behind != to.behind
                {
                    continue;
                }
                if downstream
                    && !from.behind.as_ref().is_some_and(|id| {
                        phones.contains(&(id.clone(), from.reading.clone(), to.reading.clone()))
                    })
                {
                    let (left, right) = rows.split_at_mut(pair[1]);
                    let (a, b) = (&mut left[pair[0]], &mut right[0]);
                    flag(a, CompetingRows, &b.evidence.observation);
                    flag(b, CompetingRows, &a.evidence.observation);
                    continue;
                }
                if from.role == Role::Phone {
                    phones.insert((
                        from.endpoint.clone(),
                        from.reading.clone(),
                        to.reading.clone(),
                    ));
                }
                let parent_exclusive = from
                    .behind
                    .as_ref()
                    .is_none_or(|id| census.input.exclusive.contains(id));
                transitions.push(AttachmentChange {
                    exclusive_move: if a.status == Verified
                        && b.status == Verified
                        && parent_exclusive
                    {
                        Clear
                    } else {
                        Hold
                    },
                    endpoint: from.endpoint.clone(),
                    role: from.role,
                    behind: from.behind.clone(),
                    from: from.clone(),
                    to: to.clone(),
                });
            }
        }
    }
    // A later dependent check can also disqualify the shared middle row
    // of a longer downstream history. Never emit a disputed source or end.
    let admitted: BTreeSet<_> = rows
        .iter()
        .filter(|r| observed(r))
        .map(|r| r.evidence.observation.as_str())
        .collect();
    transitions.retain(|m| {
        admitted.contains(m.from.observation.as_str())
            && admitted.contains(m.to.observation.as_str())
    });
    for row in &mut rows {
        row.related.sort();
        row.related.dedup();
        let (reason, next) = explanation(row.status);
        row.reason = reason.into();
        row.next = next.into();
    }
    (rows, transitions)
}
