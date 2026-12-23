use super::{Alarm, Cut, Input, Kind, Mode, Result, Row, Signal, State};

pub const EXAMPLES: &[(&str, &str)] = &[
    ("brief-outage", "A short failure between healthy snapshots"),
    ("measured-zero", "A measured zero at its own tick"),
    (
        "missing-sample",
        "A later zero leaves an earlier sample missing",
    ),
    ("late-evidence", "One event window at two knowledge cuts"),
    (
        "counter-reset",
        "Counter continuity breaks while state is fresh",
    ),
    ("updates-only", "A sync without an initial snapshot"),
    ("sequence-break", "A jump in the delivery sequence"),
    ("alarm-conflict", "Repeated and disputed external alarm IDs"),
    ("restart", "A fresh reading in a new counter epoch"),
];

fn healthy() -> Input {
    let signal = Signal {
        tenant: "a".into(),
        source: "sensor".into(),
        scope: "site1".into(),
        observer: "west".into(),
        subscription: "s".into(),
        generation: 1,
        path: "/ports/1".into(),
        filter: "all".into(),
        service: "booking".into(),
        identity: "port1-v1".into(),
        dependency: "uplink1".into(),
    };
    let row = |id: &str, kind: Kind, event, known, seq, counter| Row {
        id: id.into(),
        signal: signal.clone(),
        kind,
        event,
        known,
        uncertainty: Some(0),
        seq,
        state: kind.measured().then_some(State::Up),
        counter,
    };
    let rows = vec![
        row("first", Kind::Snapshot, 0, 0, None, None),
        row("reading", Kind::Sample, 10, 10, Some(1), Some(0)),
        row("early-pulse", Kind::Heartbeat, 10, 11, Some(2), None),
        row("steady", Kind::Sample, 20, 20, Some(3), Some(1)),
        row("pulse", Kind::Heartbeat, 20, 21, Some(4), None),
        row("last", Kind::Snapshot, 20, 22, None, None),
    ];
    Input {
        signal,
        start: 0,
        stop: 50,
        mode: Mode::Fixed,
        sample_period: Some(10),
        heartbeat_period: Some(10),
        grace: 1,
        max_age: 5,
        // Synthetic local deliveries have an exact receipt timestamp even
        // when a test varies the uncertainty of a source observation.
        receipt_error_seconds: Some(0),
        sequenced: true,
        cut: Cut {
            event: 20,
            known: 24,
        },
        earlier: vec![],
        rows,
        alarms: vec![],
    }
}

pub fn example(slug: &str) -> Result<Input> {
    let mut input = healthy();
    let alert = |id: &str, start, end, known| Alarm {
        id: id.into(),
        signal: input.signal.clone(),
        start,
        end,
        known,
        uncertainty: Some(0),
    };
    match slug {
        "brief-outage" => {
            input.earlier.push(Cut {
                event: 10,
                known: 11,
            });
            input.rows[1].id = "outage".into();
            input.rows[1].state = Some(State::Down);
            input.rows[1].known = 12;
            input.rows[3].seq = Some(2);
            input.rows[4].seq = Some(3);
            input.rows.remove(2);
            input.alarms = vec![
                alert("external1", 9, 11, 12),
                alert("external2", 10, 12, 13),
            ];
        }
        "measured-zero" => {}
        "missing-sample" => {
            input.rows[3].counter = Some(0);
            input.rows.remove(1);
        }
        "late-evidence" => {
            input.earlier.push(input.cut);
            input.cut.known = 30;
            input.rows[1].known = 28;
            input.rows[1].state = Some(State::Down);
        }
        "counter-reset" => {
            input.rows[1].counter = Some(50);
            input.rows[3].counter = Some(0);
        }
        "updates-only" => {
            input.mode = Mode::OnChange;
            input.sample_period = None;
            input.rows[0].kind = Kind::Sync;
            input.rows[0].state = None;
            input.rows[0].seq = Some(0);
            input.rows[1].kind = Kind::Update;
            input.rows[3].kind = Kind::Update;
            input.rows.pop();
        }
        "sequence-break" => input.rows[4].seq = Some(8),
        "alarm-conflict" => {
            input.alarms = vec![
                alert("external1", 9, 11, 12),
                alert("external1", 9, 11, 15),
                alert("external2", 10, 12, 13),
                alert("external2", 8, 10, 13),
            ];
        }
        "restart" => {
            let marker = Row {
                id: "new-epoch".into(),
                kind: Kind::Restart,
                event: 11,
                known: 11,
                seq: None,
                counter: None,
                state: None,
                uncertainty: Some(0),
                signal: input.signal.clone(),
            };
            input.rows[3].seq = Some(1);
            input.rows[4].seq = Some(2);
            input.rows.push(marker);
        }
        _ => anyhow::bail!("Unknown stream example"),
    }
    Ok(input)
}
