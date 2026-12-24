use super::*;
use std::{
    fs,
    time::{SystemTime, UNIX_EPOCH},
};
use twin_core::reason::Interrupted;

fn cancel_in_replay(position: u64, label: &str, requested: bool, interruption: bool) -> Result<()> {
    let name = format!(
        "r5-cancel-{}-{}-{}",
        std::process::id(),
        position,
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    );
    let folder = crate::input::private_temp().join(name);
    fs::create_dir(&folder)?;
    let path = folder.join("origin.jsonl");
    let restart = folder.join("resume.jsonl");
    let identity = digest(b"test empty role slots during a second pass");
    let empty = Inputs::new();
    let plan = || Plan {
        identity: &identity,
        case: 1,
        scope: Audience::Full,
        derived: false,
        workers: 1,
        budget: u64::MAX,
        inputs: &empty,
    };
    let mut trace = Journal::begin(&path, None, plan())?;
    let flag = AtomicBool::new(false);
    let event = evaluate(
        Inputs::new(),
        Audience::Full,
        (false, 1, u64::MAX),
        &flag,
        &mut trace,
        |_, _| {
            // Ordered input slots have all completed. The deterministic evaluator
            // is checking the same immutable input when cancellation is observed.
            flag.store(requested, Ordering::Release);
            Err(Interrupted {
                prefix: position,
                next: label.to_owned(),
                cancelled: interruption,
            }
            .into())
        },
    );
    let in_input = position < 6;
    let legitimate = if in_input {
        requested && interruption && Role::ALL[position as usize].id() == label
    } else {
        requested && interruption && position == 7 && label == "firewall"
    };
    if legitimate {
        let mut stopped = event?;
        assert_eq!(stopped.step.status, Status::Cancelled);
        assert_eq!(stopped.step.prefix, position.max(6));
        assert_eq!(
            stopped.step.next_unit.as_deref(),
            Some(if in_input { "owner" } else { "firewall" })
        );
        assert!(stopped.step.completed_digest.is_none() && stopped.answer.is_none());
        stopped.commit(&mut trace, &flag)?;
        assert!(trace.record(&stopped.step).is_err());
        drop(trace);
        let bytes = fs::read(&path)?;
        assert_eq!(
            bytes
                .split(|c| *c == b'\n')
                .filter(|l| !l.is_empty() && l.windows(9).any(|w| w == b"cancelled"))
                .count(),
            1
        );
        let resumed = Journal::begin(&restart, Some(&path), plan())?;
        drop(resumed);
        assert_eq!(fs::read(&path)?, bytes);
        fs::remove_file(restart)?;
    } else {
        assert!(event.is_err(), "unsupported earlier cursor was accepted");
        drop(trace);
    }
    fs::remove_file(path)?;
    fs::remove_dir(folder)?;
    Ok(())
}

#[test]
fn evaluator_cancellation_during_verified_input_replay_keeps_the_durable_boundary() -> Result<()> {
    for (i, role) in Role::ALL.into_iter().enumerate() {
        cancel_in_replay(i as u64, role.id(), true, true)?;
    }
    cancel_in_replay(7, "firewall", true, true)
}

#[test]
fn unconfirmed_or_wrong_replay_positions_cannot_supply_a_terminal_receipt() -> Result<()> {
    cancel_in_replay(0, "d1", false, true)?;
    cancel_in_replay(0, "d1", true, false)?;
    cancel_in_replay(0, "wrong-slot", true, true)?;
    cancel_in_replay(7, "firewall", false, true)?;
    cancel_in_replay(7, "wrong-field", true, true)?;
    cancel_in_replay(90, "outside", true, true)
}

// Limited scope charges the absent i1 slot and the l1 slot before any rows.
// Line 129 repeats line 128, so the next admitted row after 128 is l1-130.
fn sparse_replay_fixture() -> (Sources, Inputs) {
    let role = Role::L1;
    let mut data = format!("{}\n", role.header()).into_bytes();
    let mut lines = Vec::new();
    let mut rows = Vec::new();
    for ordinal in 1..=134u32 {
        let id = if ordinal == 129 { 128 } else { ordinal };
        let native = format!("m{id:03}");
        let instance = format!("i{id:03}");
        let text = format!("ADC1,P,L,Shop,{native},{instance},10:00:00");
        let start = data.len() as u32;
        let mut pos = start;
        let cells = text
            .split(',')
            .map(|s| {
                let end = pos + s.len() as u32;
                let cell = Span { start: pos, end };
                pos = end + 1;
                cell
            })
            .collect();
        data.extend_from_slice(text.as_bytes());
        lines.push(Locator {
            line: Span {
                start,
                end: data.len() as u32,
            },
            cells,
        });
        data.push(b'\n');
        if ordinal != 129 {
            rows.push(Row {
                ordinal,
                time: Valid::Point(CONFIG),
                fact: Fact::Member(Member { native, instance }),
            });
        }
    }
    let sheet = Sheet {
        role,
        sha256: digest(&data),
        bytes: data.len(),
        unbound: None,
        lines,
        rows,
        diagnostics: vec![Diagnostic::new(129, 0, "duplicate")],
        counts: Counts {
            received: 134,
            duplicates: 1,
            admitted: 133,
            distinct: 133,
            ..Counts::default()
        },
    };
    (Sources::from([(role, data)]), Inputs::from([(role, sheet)]))
}

fn sparse_replay_records(bytes: &[u8]) -> Result<(serde_json::Value, Vec<Progress>)> {
    #[derive(serde::Deserialize)]
    struct Record {
        progress: Progress,
    }
    let mut lines = bytes
        .strip_suffix(b"\n")
        .expect("torn journal")
        .split(|b| *b == b'\n');
    let header = serde_json::from_slice(lines.next().expect("missing header"))?;
    let mut steps = Vec::new();
    for line in lines {
        steps.push(serde_json::from_slice::<Record>(line)?.progress);
    }
    Ok((header, steps))
}

#[test]
fn replay_after_a_duplicate_fences_the_verified_boundary_and_restarts_from_zero() -> Result<()> {
    let (files, inputs) = sparse_replay_fixture();
    reason::check_receipt(&files, &inputs)?;
    let scope = Audience::Limited;
    let identity = reason::input_identity(&files, Mode::Files, scope, CUTOFF);
    let plan = |workers| Plan {
        identity: &identity,
        case: 0,
        scope,
        derived: false,
        workers,
        budget: 137,
        inputs: &inputs,
    };
    let root = crate::input::private_temp().join(format!(
        "r5-sparse-{}-{}",
        std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
    ));
    let (parent, leaf) = input::safe_file_location(&root)?;
    let folder = parent.path.join(leaf);
    fs::create_dir(&folder)?;
    let running: Vec<_> = (1..=20u64).chain([128, 135]).collect();
    for (name, expected_error) in [
        (
            "gap",
            Some("cancellation outside validated replay position"),
        ),
        ("overshoot", Some("interruption outside answer field range")),
        ("cancel", None),
    ] {
        let path = folder.join(format!("{name}.jsonl"));
        let flag = AtomicBool::new(false);
        let mut trace = Journal::begin(&path, None, plan(1))?;
        let event = evaluate(
            inputs.clone(),
            scope,
            (false, 1, 137),
            &flag,
            &mut trace,
            |sheets, limit| {
                assert_eq!(limit, 137);
                // Use a real core budget stop to obtain the cursor. Inject the
                // cancellation here, without a timing race or production hook.
                let mut stop =
                    reason::evaluate(&files, sheets, Mode::Files, scope, CUTOFF, 130, &flag)
                        .unwrap_err()
                        .downcast::<Interrupted>()?;
                assert_eq!(
                    (stop.prefix, stop.next.as_str(), stop.cancelled),
                    (130, "l1-130", false)
                );
                flag.store(true, Ordering::Release);
                stop.cancelled = true;
                match name {
                    "gap" => stop.next = "l1-129".into(),
                    "overshoot" => stop.prefix = u64::MAX,
                    _ => {}
                }
                Err(stop.into())
            },
        );
        let terminal = if let Some(message) = expected_error {
            let Err(error) = event else {
                panic!("accepted {name} cursor")
            };
            assert_eq!(error.to_string(), message);
            None
        } else {
            let mut stopped = event?;
            stopped.commit(&mut trace, &flag)?;
            assert_eq!(stopped.step.status, Status::Cancelled);
            assert_eq!((stopped.step.prefix, stopped.step.total), (135, 137));
            assert_eq!(
                (stopped.step.role_slots, stopped.step.rows_verified),
                (2, 133)
            );
            assert_eq!(stopped.step.next_unit.as_deref(), Some("listener"));
            assert!(stopped.answer.is_none() && stopped.step.completed_digest.is_none());
            assert!(trace.record(&stopped.step).is_err());
            Some(stopped.step)
        };
        drop(trace);
        let original = fs::read(&path)?;
        let (header, mut steps) = sparse_replay_records(&original)?;
        assert_eq!(header["workers"], 1);
        assert_eq!(header["total"], 137);
        if terminal.is_some() {
            assert_eq!(steps.pop(), terminal);
        }
        // On both rejected cursors every durable record must still be Running.
        assert!(
            steps
                .iter()
                .all(|p| p.status == Status::Running && p.completed_digest.is_none())
        );
        assert!(steps.iter().map(|p| p.prefix).eq(running.iter().copied()));
        assert_eq!(steps[20].next_unit.as_deref(), Some("l1-127"));
        assert_eq!(steps[21].next_unit.as_deref(), Some("listener"));

        if terminal.is_some() {
            let restart = folder.join("restart.jsonl");
            let fresh = AtomicBool::new(false);
            let mut retry = Journal::begin(&restart, Some(&path), plan(4))?;
            let mut done = evaluate(
                inputs.clone(),
                scope,
                (false, 4, 137),
                &fresh,
                &mut retry,
                |sheets, limit| {
                    reason::evaluate(&files, sheets, Mode::Files, scope, CUTOFF, limit, &fresh)
                },
            )?;
            done.commit(&mut retry, &fresh)?;
            drop(retry);
            assert_eq!(done.step.status, Status::Complete);
            assert_eq!(done.step.prefix, 137);
            assert!(done.step.next_unit.is_none() && done.step.completed_digest.is_some());
            let answer = done.answer.expect("missing recomputed answer");
            assert_eq!(answer.sources, inputs);
            assert_eq!(answer.members.len(), 133);
            let (head, mut resumed) = sparse_replay_records(&fs::read(&restart)?)?;
            assert_eq!(head["workers"], 4);
            assert_eq!(head["replay_of"], digest(&original));
            assert_eq!(resumed.pop(), Some(done.step));
            assert!(resumed.iter().all(|p| p.status == Status::Running
                && p.workers_started == 4
                && p.completed_digest.is_none()));
            assert!(
                resumed
                    .iter()
                    .map(|p| p.prefix)
                    .eq(running.iter().copied().chain([136]))
            );
            assert_eq!(resumed[0].next_unit.as_deref(), Some("l1"));
            assert_eq!(
                resumed.last().unwrap().next_unit.as_deref(),
                Some("members")
            );
            assert_eq!(fs::read(&path)?, original);
            fs::remove_file(restart)?;
        }
        fs::remove_file(path)?;
    }
    fs::remove_dir(folder)?;
    Ok(())
}
