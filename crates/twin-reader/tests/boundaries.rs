use std::{collections::BTreeSet, sync::atomic::AtomicBool};
use twin_core::{reason::*, *};
fn decode(x: &Sources) -> Inputs {
    twin_reader::read(&frame(x).unwrap()).unwrap()
}
fn replace(files: &mut Sources, r: Role, a: &str, b: &str) {
    let s = String::from_utf8(files[&r].clone()).unwrap();
    assert!(s.contains(a));
    files.insert(r, s.replace(a, b).into_bytes());
}
fn preview(x: &Sources) -> Inspection {
    inspect(x, decode(x), Mode::Card(1), Audience::Full).unwrap()
}

#[test]
fn wrong_fact_reused_digest_and_moved_cell_are_rejected() {
    let x = exercise::original();
    let mut source = decode(&x);
    let r = source.get_mut(&Role::D1).unwrap();
    r.rows[0].fact = Fact::Owner {
        owner: "Team-Different".into(),
    };
    assert!(check_receipt(&x, &source).is_err());
    let mut source = decode(&x);
    source.get_mut(&Role::L1).unwrap().lines[1].cells[5].start -= 1;
    assert!(check_receipt(&x, &source).is_err());
    let mut source = decode(&x);
    source.get_mut(&Role::L1).unwrap().rows.swap(0, 1);
    assert!(check_receipt(&x, &source).is_err());
    let mut view = preview(&x);
    view.answers[3].values.truncate(1);
    assert!(wire::package(&view, &x, wire::Form::Derived).is_err());
}
#[test]
fn header_failures_do_not_erase_independent_claims() {
    let mut x = exercise::original();
    x.get_mut(&Role::W1).unwrap()[0] = b'X';
    let v = preview(&x);
    assert_eq!(v.field("members").unwrap().state, State::Exact);
    assert_eq!(v.field("bindings").unwrap().state, State::Unknown);
    assert_eq!(v.field("events").unwrap().state, State::Lower);
    assert!(v.sources[&Role::W1].unbound.is_some());
    assert_eq!(v.omissions[&Role::W1], "unsupported");
    assert!(
        !v.field("bindings")
            .unwrap()
            .witnesses
            .iter()
            .any(|w| w == "w1")
    );
    assert!(v.public_case.is_none());
    let strict = inspect(&x, decode(&x), Mode::MatchedOnly, Audience::Full).unwrap();
    assert_eq!(strict.omissions[&Role::W1], "failed");
    assert_eq!(strict.units, 18);
}
#[test]
fn one_byte_loses_authority_without_deleting_other_evidence() {
    let mut x = exercise::original();
    replace(&mut x, Role::W1, ",WB,", ",WC,");
    let v = preview(&x);
    assert_eq!(v.field("members").unwrap().state, State::Exact);
    assert_eq!(v.field("bindings").unwrap().state, State::Lower);
    assert!(v.field("bindings").unwrap().file_only);
    assert_eq!(v.origin[&Role::W1].known, None);
    assert_eq!(v.origin[&Role::L1].known, Some(KNOWN));
    let strict = inspect(&x, decode(&x), Mode::MatchedOnly, Audience::Full).unwrap();
    assert_eq!(strict.field("bindings").unwrap().state, State::Unknown);
    assert_eq!(strict.units, 18);
}
#[test]
fn attestation_can_only_be_narrowed() {
    let x = exercise::example(22).unwrap();
    let disputes = BTreeSet::from([Role::L1]);
    let v = evaluate_restricted(
        &x,
        decode(&x),
        Mode::Card(22),
        Audience::Full,
        CUTOFF,
        100,
        &AtomicBool::new(false),
        &disputes,
    )
    .unwrap();
    assert_eq!(v.field("members").unwrap().state, State::Unknown);
    assert_eq!(v.field("bindings").unwrap().state, State::Unknown);
    assert!(wire::result(&v).is_err());
    let v = inspect(&x, decode(&x), Mode::Files, Audience::Full).unwrap();
    assert_eq!(v.field("members").unwrap().state, State::Unknown);
    let v = inspect(&x, decode(&x), Mode::Card(22), Audience::Full).unwrap();
    assert_eq!(v.field("members").unwrap().state, State::Exact);
    assert_eq!(v.field("members").unwrap().values.len(), 0);
}
#[test]
fn cutoff_and_successor_do_not_change_previous_result() {
    let x = exercise::original();
    let r0 = evaluate(
        &x,
        decode(&x),
        Mode::Card(8),
        Audience::Full,
        CUTOFF,
        200,
        &AtomicBool::new(false),
    )
    .unwrap();
    let r1 = evaluate(
        &x,
        decode(&x),
        Mode::Card(8),
        Audience::Full,
        36_960,
        200,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(r0.omissions[&Role::W1], "late");
    assert_eq!(r0.field("bindings").unwrap().state, State::Unknown);
    assert_eq!(r1.field("bindings").unwrap().state, State::Exact);
    assert_eq!(r1.origin[&Role::W1].known, Some(36_960));
    assert_ne!(r0.identity, r1.identity);
}
#[test]
fn compatible_and_contradictory_event_repeats() {
    let mut x = exercise::original();
    let line = String::from_utf8(x[&Role::O1].clone())
        .unwrap()
        .lines()
        .nth(1)
        .unwrap()
        .to_string();
    let gap = line.replace("ADC1,P,L", "?,?,?");
    let diff = gap.replace("51000", "51111");
    for (a, b) in [(&line, &gap), (&gap, &line)] {
        x.insert(
            Role::O1,
            format!("{}\n{a}\n{b}\n", Role::O1.header()).into_bytes(),
        );
        let v = preview(&x);
        let f = v.field("events").unwrap();
        assert_eq!(f.state, State::Lower);
        assert_eq!(f.values, ["E1"]);
        assert_eq!(f.witnesses, ["i1", "i1-1", "o1", "o1-1", "o1-2"]);
        assert!(v.join_diagnostics.is_empty());
    }
    x.insert(
        Role::O1,
        format!("{}\n{line}\n{diff}\n", Role::O1.header()).into_bytes(),
    );
    assert_eq!(preview(&x).field("events").unwrap().state, State::Conflict);
    x.get_mut(&Role::O1)
        .unwrap()
        .extend(format!("{}\n", line.replace("E1", "E2")).as_bytes());
    assert_eq!(preview(&x).field("events").unwrap().values, ["E2"]);
}
#[test]
fn budget_is_an_ordered_prefix() {
    let x = exercise::original();
    for (units, next) in [
        (0, "d1"),
        (1, "d1-1"),
        (8, "l1-2"),
        (14, "owner"),
        (15, "firewall"),
        (19, "events"),
    ] {
        let e = evaluate(
            &x,
            decode(&x),
            Mode::Card(1),
            Audience::Full,
            CUTOFF,
            units,
            &AtomicBool::new(false),
        )
        .unwrap_err()
        .to_string();
        assert!(
            e.contains(&format!("after {units} units, before {next}")),
            "{e}"
        );
    }
    assert_eq!(
        evaluate(
            &x,
            decode(&x),
            Mode::Card(1),
            Audience::Full,
            CUTOFF,
            20,
            &AtomicBool::new(false)
        )
        .unwrap()
        .units,
        20
    );
    let c = AtomicBool::new(true);
    assert!(
        evaluate(
            &x,
            decode(&x),
            Mode::Card(1),
            Audience::Full,
            CUTOFF,
            20,
            &c
        )
        .is_err()
    );
}
#[test]
fn exact_bytes_and_strict_grammar() {
    for (r, a, b) in [
        (Role::I1, ",443,", ",0443,"),
        (Role::I1, "192.0.", "192.00."),
        (Role::O1, "51000", "65536"),
        (Role::O1, "51000", "0"),
        (Role::O1, "ADC1,P,L", "?,?,L"),
        (Role::O1, "09:00:00", "9:00:00"),
        (Role::I1, "orders.example", " orders.example"),
        (Role::D1, "08:00:00", "11:00:00"),
        (Role::F1, "10:00:00", "10:00:01"),
        (Role::D1, "Team-Orders", "\"Team-Orders\""),
        (Role::L1, "Shop", "Other"),
    ] {
        let mut x = exercise::original();
        replace(&mut x, r, a, b);
        let v = preview(&x);
        assert!(v.sources[&r].counts.rejected > 0, "accepted {b}");
    }
    let mut x = exercise::original();
    replace(&mut x, Role::L1, "\n", "\r\n");
    let v = preview(&x);
    assert_eq!(v.sources[&Role::L1].counts.admitted, 2);
    assert!(!v.origin[&Role::L1].closed);
    let rg = &v.sources[&Role::L1].lines[1].cells[5];
    assert_eq!(&x[&Role::L1][rg.start as usize..rg.end as usize], b"B1");
    x.get_mut(&Role::L1).unwrap().extend(b"bad\n");
    assert!(twin_reader::read(&frame(&x).unwrap()).is_err());
}
#[test]
fn input_limits_refuse_without_truncation() {
    let mut x = exercise::original();
    replace(&mut x, Role::D1, "Team-Orders", &"a".repeat(512));
    assert_eq!(decode(&x)[&Role::D1].counts.admitted, 1);
    replace(&mut x, Role::D1, &"a".repeat(512), &"a".repeat(513));
    assert!(twin_reader::read(&frame(&x).unwrap()).is_err());
    let mut x = exercise::original();
    x.insert(
        Role::L1,
        format!("{}\n{}\n", Role::L1.header(), "x,".repeat(2049)).into_bytes(),
    );
    assert!(twin_reader::read(&frame(&x).unwrap()).is_err());
    assert!(twin_reader::read(b"twin").is_err());
    let mut extra = frame(&exercise::original()).unwrap();
    extra.push(1);
    assert!(twin_reader::read(&extra).is_err());
}

#[test]
fn exclusion_proof_requires_the_actual_physical_row() {
    let input = exercise::example(12).unwrap();
    let mut s = decode(&input);
    let l = s.get_mut(&Role::L1).unwrap();
    l.diagnostics[0].ordinal = 1;
    assert!(check_receipt(&input, &s).is_err());
    let mut s = decode(&input);
    s.get_mut(&Role::L1).unwrap().lines[1].cells[4].end -= 1;
    assert!(check_receipt(&input, &s).is_err());
    let mut s = decode(&input);
    s.get_mut(&Role::L1).unwrap().diagnostics.clear();
    assert!(check_receipt(&input, &s).is_err());
    let mut bad = exercise::original();
    bad.insert(Role::D1, format!("{}\n", "A".repeat(513)).into_bytes());
    assert!(twin_reader::read(&frame(&bad).unwrap()).is_err());
    let mut x = exercise::original();
    replace(&mut x, Role::L1, ",B1,", ",B1,extra,");
    let v = preview(&x);
    assert_eq!(v.sources[&Role::L1].counts.rejected, 1);
    assert_eq!(v.sources[&Role::L1].lines[1].cells.len(), 8);
    assert_eq!(v.field("members").unwrap().state, State::Lower);
}

#[test]
fn published_evidence_cannot_be_suppressed_by_a_mislabelled_line() {
    let raw = exercise::original();
    let mut sheets = decode(&raw);
    let l = sheets.get_mut(&Role::L1).unwrap();
    l.rows.pop();
    l.counts.admitted = 1;
    l.counts.distinct = 1;
    l.counts.rejected = 1;
    l.diagnostics.push(Diagnostic::new(2, 0, "syntax"));
    assert!(check_receipt(&raw, &sheets).is_err());
    assert!(inspect(&raw, sheets, Mode::Card(1), Audience::Full).is_err());
    let mut sheets = decode(&raw);
    sheets
        .get_mut(&Role::O1)
        .unwrap()
        .diagnostics
        .push(Diagnostic::new(1, 0, "conflict"));
    assert!(check_receipt(&raw, &sheets).is_err());
    let mut view = preview(&raw);
    view.sources
        .get_mut(&Role::O1)
        .unwrap()
        .diagnostics
        .push(Diagnostic::new(1, 0, "conflict"));
    assert!(wire::package(&view, &raw, wire::Form::Derived).is_err());
}
#[test]
fn syntax_is_checked_across_the_whole_row_before_ranges() {
    for (role, one, two, key) in [
        (Role::I1, (",443,", ",0,"), ("192.0.", "192.00."), 16),
        (Role::I1, ("08:00:00", "28:00:00"), (",443,", ",0443,"), 15),
        (Role::O1, (",51000,", ",0,"), (",443,", ",0443,"), 18),
        (
            Role::W1,
            ("09:45:00", "25:00:00"),
            ("10:30:00", "1:30:00"),
            3,
        ),
    ] {
        let mut raw = exercise::original();
        replace(&mut raw, role, one.0, one.1);
        replace(&mut raw, role, two.0, two.1);
        let sh = &decode(&raw)[&role];
        assert_eq!(sh.diagnostics[0], Diagnostic::new(1, key, "syntax"));
    }
}

#[test]
fn changed_operator_files_cannot_hide_a_valid_row_or_report_the_wrong_field() {
    let mut raw = exercise::original();
    replace(&mut raw, Role::L1, "\n", "\r\n");
    for reason in ["syntax", "range", "scope"] {
        let mut parsed = decode(&raw);
        let sh = parsed.get_mut(&Role::L1).unwrap();
        sh.rows.pop();
        sh.counts.admitted = 1;
        sh.counts.distinct = 1;
        sh.counts.rejected = 1;
        sh.diagnostics.push(Diagnostic::new(2, 0, reason));
        assert!(inspect(&raw, parsed, Mode::Files, Audience::Full).is_err());
    }
    replace(&mut raw, Role::I1, ",443,", ",0,");
    let mut parsed = decode(&raw);
    assert!(check_receipt(&raw, &parsed).is_ok());
    parsed.get_mut(&Role::I1).unwrap().diagnostics[0].key = 19;
    assert!(check_receipt(&raw, &parsed).is_err());
}

#[test]
fn historical_listener_disagreement_prevents_a_closed_ledger() {
    let mut files = exercise::original();
    files
        .get_mut(&Role::I1)
        .unwrap()
        .extend(b"ADC1,P,L,orders.example.test,TCP,444,192.0.2.10,W,08:45:00,09:15:00\n");
    let view = preview(&files);
    assert_eq!(
        view.sources[&Role::I1].diagnostics,
        vec![
            Diagnostic::new(1, 0, "conflict"),
            Diagnostic::new(2, 0, "conflict")
        ]
    );
    assert_eq!(view.field("events").unwrap().state, State::Conflict);
    assert_eq!(view.field("listener").unwrap().state, State::Lower);
}
#[test]
fn short_budget_stops_right_before_the_unrequested_field() {
    for (n, scope, limit, field) in [
        (1, Audience::Full, 19, "events"),
        (10, Audience::Limited, 6, "members"),
    ] {
        let files = exercise::example(n).unwrap();
        let attempted = evaluate(
            &files,
            decode(&files),
            Mode::Card(n),
            scope,
            CUTOFF,
            limit,
            &AtomicBool::new(false),
        )
        .unwrap_err()
        .downcast::<Interrupted>()
        .unwrap();
        assert_eq!(attempted.prefix, limit);
        assert_eq!(attempted.next, field);
        assert!(!attempted.cancelled)
    }
}
