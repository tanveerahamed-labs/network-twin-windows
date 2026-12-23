use super::*;

// Cable IDs and passive terminations describe exclusive physical resources.
// A cable can be reused after an earlier evidenced assignment has ended.
fn shared_path(trace: &Trace, others: &[Trace]) -> bool {
    others
        .iter()
        .filter(|other| other.id != trace.id)
        .any(|other| {
            trace.segments.iter().any(|a| {
                other.segments.iter().any(|b| {
                    if !a.valid.overlaps(b.valid) {
                        return false;
                    }
                    let same_id = a.id == b.id;
                    let same_from = a.from == b.from;
                    let same_to = a.to == b.to;
                    if trace.port == other.port {
                        // Adjacent segments meet at opposite sides of the
                        // same terminal. Two assignments on the *same* side
                        // must corroborate the identical physical segment.
                        return if same_id {
                            !same_from || !same_to || a.link != b.link || a.circuit != b.circuit
                        } else {
                            same_from || same_to
                        };
                    }
                    same_id || same_from || same_to || a.from == b.to || a.to == b.from
                })
            })
        })
}

fn path(trace: &Trace, target: &Target, at: u64, others: &[Trace]) -> Verdict {
    if trace.port != target.port {
        return Block;
    }
    let Some(first) = trace.segments.first() else {
        return Hold;
    };
    let Some(last) = trace.segments.last() else {
        return Hold;
    };
    if first.from.face != Face::Socket || last.to.face != Face::Far {
        return Hold;
    }
    if first.from.name != target.port.socket
        || first.from.jack != 0
        || last.to.name != target.far
        || last.to.jack != 0
    {
        return Block;
    }
    if shared_path(trace, others) {
        return Block;
    }
    let mut seen = BTreeSet::new();
    let mut visited = BTreeSet::from([(first.from.face, &first.from.name, first.from.jack)]);
    let mut status = Clear;
    for (ix, seg) in trace.segments.iter().enumerate() {
        if !valid_id(&seg.id)
            || !valid_id(&seg.from.name)
            || !valid_id(&seg.to.name)
            || !seg.valid.contains(at)
        {
            status = Hold;
        }
        if seg.circuit != target.circuit
            || !seen.insert(&seg.id)
            || !visited.insert((seg.to.face, &seg.to.name, seg.to.jack))
        {
            return Block;
        }
        if ix > 0 && trace.segments[ix - 1].to != seg.from {
            return Hold;
        }
        if (ix > 0 && seg.from.face == Face::Socket)
            || (ix + 1 < trace.segments.len() && seg.to.face == Face::Far)
        {
            return Block;
        }
        match seg.link {
            Link::Cable => {
                if !matches!(seg.from.face, Face::Socket | Face::Rear)
                    || !matches!(seg.to.face, Face::Front | Face::Far)
                {
                    return Hold;
                }
            }
            Link::Through => {
                if seg.from.face != Face::Front
                    || seg.to.face != Face::Rear
                    || seg.from.jack == 0
                    || seg.from.name != seg.to.name
                    || seg.from.jack != seg.to.jack
                {
                    return Block;
                }
            }
        }
    }
    status
}

fn receipt(
    at: u64,
    skew: u64,
    window: Window,
    tester: &str,
    authorization: &str,
    m: &Move,
) -> Verdict {
    if tester.is_empty() || authorization.is_empty() {
        return Hold;
    }
    if tester != m.technician || authorization != m.authorization {
        return Block;
    }
    if window.covers_test(at, skew) {
        Clear
    } else {
        Hold
    }
}
fn measured(value: Option<bool>) -> Verdict {
    match value {
        Some(true) => Clear,
        Some(false) => Block,
        None => Hold,
    }
}

fn passive(test: &FieldTest, m: &Move, target: &Target, window: Window, trace: &Trace) -> Verdict {
    if test.port != target.port || test.circuit != target.circuit || test.expected_far != target.far
    {
        return Block;
    }
    let admissible = receipt(
        test.at,
        test.skew,
        window,
        &test.tester,
        &test.authorization,
        m,
    );
    if admissible != Clear {
        return admissible;
    }
    if !trace
        .segments
        .iter()
        .all(|s| s.valid.covers_test(test.at, test.skew))
    {
        return Hold;
    }
    let far = match &test.measured_far {
        None => Hold,
        Some(end) if *end == target.far => Clear,
        Some(_) => Block,
    };
    Verdict::all([far, measured(test.passed)])
}
fn service(
    test: &ServiceTest,
    m: &Move,
    target: &Target,
    window: Window,
    evidence: Option<Window>,
) -> Verdict {
    if test.service != m.service || test.port != target.port {
        return Block;
    }
    match receipt(
        test.at,
        test.skew,
        window,
        &test.tester,
        &test.authorization,
        m,
    ) {
        // Only a positive receipt needs corroboration to close the phase.
        // A valid negative measurement remains a failure in its own right.
        Clear
            if test.passed == Some(true)
                && !evidence.is_some_and(|w| w.covers_test(test.at, test.skew)) =>
        {
            Hold
        }
        Clear => measured(test.passed),
        v => v,
    }
}

pub(super) fn checkpoint(
    census: &observations::Census<'_>,
    m: &Move,
    phase: Phase,
    overlaps: &[IdentityOverlap],
    findings: &mut Vec<Finding>,
) -> Checkpoint {
    let i = census.input;
    let window = m.proof(phase);
    let at = if phase == Phase::Before {
        window.start
    } else {
        window.end - 1
    };
    let on_old = phase != Phase::After;
    let target = if on_old { &m.old } else { &m.new };
    let mut old = census.compare(
        &m.old.port,
        phase,
        window,
        if on_old { &m.expected } else { &[] },
        overlaps,
    );
    let mut new = census.compare(
        &m.new.port,
        phase,
        window,
        if on_old { &[] } else { &m.expected },
        overlaps,
    );
    let mut repeated = "";
    for comparison in [&mut old, &mut new] {
        if census.reused_proof(m, phase, &comparison.socket) {
            comparison.decision = Verdict::all([comparison.decision, Hold]);
            repeated = " Distinct planned readings reuse a witness.";
        }
    }
    let traces: Vec<_> = i
        .traces
        .iter()
        .filter(|t| t.movement == m.id && t.phase == phase)
        .collect();
    let tests: Vec<_> = i
        .field_tests
        .iter()
        .filter(|t| traces.iter().any(|r| r.id == t.trace))
        .collect();
    let services: Vec<_> = i
        .service_tests
        .iter()
        .filter(|t| t.movement == m.id && t.phase == phase)
        .collect();
    let continuity = if traces.len() > 1 {
        Block
    } else {
        Verdict::all(traces.iter().map(|r| path(r, target, at, &i.traces)))
    };
    let check = |end| {
        Verdict::all(tests.iter().filter(|t| t.end == end).map(|t| {
            match traces.iter().find(|r| r.id == t.trace) {
                Some(trace) => passive(t, m, target, window, trace),
                None => Hold,
            }
        }))
    };
    let (near, far) = (check(End::Near), check(End::Far));
    let active = if on_old { &old } else { &new };
    let service_evidence = match traces.as_slice() {
        [trace] if continuity == Clear && active.decision == Clear => census
            .readings
            .get(&(target.port.socket.as_str(), phase))
            .map(|r| {
                trace
                    .segments
                    .iter()
                    .fold(r.valid.shrink(r.skew), |w, s| Window {
                        start: w.start.max(s.valid.start),
                        end: w.end.min(s.valid.end),
                    })
            }),
        _ => None,
    };
    let service = (phase != Phase::Before || !services.is_empty()).then(|| {
        Verdict::all(
            services
                .iter()
                .map(|t| service(t, m, target, window, service_evidence)),
        )
    });
    let metadata = if [
        &m.owner,
        &m.authorization,
        &m.technician,
        &m.service,
        &target.far,
        &target.circuit,
    ]
    .into_iter()
    .all(|s| !s.trim().is_empty())
    {
        Clear
    } else {
        Hold
    };
    let decision = Verdict::all(
        [old.decision, new.decision, continuity, near, far, metadata]
            .into_iter()
            .chain(service),
    );
    let mut witnesses: Vec<_> = traces
        .iter()
        .map(|t| t.id.clone())
        .chain(tests.iter().map(|t| t.id.clone()))
        .chain(services.iter().map(|t| t.id.clone()))
        .collect();
    for target in [&m.old, &m.new] {
        if let Some(r) = census.readings.get(&(target.port.socket.as_str(), phase)) {
            witnesses.push(r.id.clone());
            witnesses.push(r.witness.clone());
            if let Some(children) = census.children.get(r.id.as_str()) {
                witnesses.extend(children.iter().map(|o| o.witness.clone()));
            }
        }
    }
    let stage = match phase {
        Phase::Before => "before",
        Phase::After => "after",
        Phase::Reversed => "reversal",
    };
    note(
        findings,
        stage,
        &m.id,
        decision,
        format!(
            "Old {} {:?}, missing {:?}, unexpected {:?}. New {} {:?}, missing {:?}, unexpected {:?}. Continuity {continuity:?}, near {near:?}, far {far:?}, service {}, authority {metadata:?}.{repeated}",
            old.socket,
            old.decision,
            old.missing,
            old.unexpected,
            new.socket,
            new.decision,
            new.missing,
            new.unexpected,
            service.map_or("not required", Verdict::label)
        ),
        witnesses,
        "Verify exact identities at both sockets, the ordered trace and authorized tests for this interval.",
    );
    Checkpoint {
        phase,
        at,
        old,
        new,
        continuity,
        near,
        far,
        service,
        decision,
    }
}
