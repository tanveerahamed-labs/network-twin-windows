use twin_core::{
    reason::*,
    wire::{self, Form},
    *,
};
fn eval(n: u16) -> Inspection {
    let files = exercise::example(n).unwrap();
    let input = twin_reader::read(&frame(&files).unwrap()).unwrap();
    inspect(
        &files,
        input,
        Mode::Card(n),
        if n == 10 {
            Audience::Limited
        } else {
            Audience::Full
        },
    )
    .unwrap()
}
fn check(n: u16, name: &str, state: State, values: &[&str], refs: &[&str]) {
    let i = eval(n);
    let f = i.field(name).unwrap();
    assert_eq!(f.state, state, "X{n} {name}");
    assert_eq!(f.values, values, "X{n} {name}");
    assert_eq!(f.witnesses, refs, "X{n} {name}");
}
#[test]
fn current_and_historical_are_distinct() {
    use State::*;
    check(1, "owner", Exact, &["Team-Orders"], &["d1", "d1-1"]);
    check(1, "firewall", Exact, &["FW1/W"], &["f1", "f1-1"]);
    check(1, "listener", Exact, &["ADC1/P/L"], &["i1", "i1-1"]);
    check(1, "members", Exact, &["A1", "B1"], &["l1", "l1-1", "l1-2"]);
    check(
        1,
        "bindings",
        Exact,
        &["A1/WA", "B1/WB"],
        &["l1", "l1-1", "l1-2", "w1", "w1-1", "w1-2"],
    );
    check(1, "events", Lower, &["E1"], &["i1", "i1-1", "o1", "o1-1"]);
    assert_eq!(eval(1).units, 20);
    assert_eq!(eval(10).units, 7)
}
#[test]
fn missing_empty_and_incomplete_are_distinct() {
    use State::*;
    check(
        2,
        "bindings",
        Lower,
        &["A1/WA"],
        &["l1", "l1-1", "l1-2", "w1", "w1-1"],
    );
    check(3, "owner", Unknown, &[], &[]);
    check(4, "members", Unknown, &[], &[]);
    check(4, "bindings", Unknown, &[], &[]);
    for x in [5, 22] {
        for name in ["members", "bindings"] {
            check(x, name, Exact, &[], &["l1"]);
        }
    }
    for name in ["members", "bindings"] {
        check(13, name, Unknown, &[], &["l1"]);
    }
    for x in [6, 12, 21] {
        check(x, "members", Lower, &["A1"], &["l1", "l1-1"]);
        check(
            x,
            "bindings",
            Lower,
            &["A1/WA"],
            &["l1", "l1-1", "w1", "w1-1"],
        );
    }
    check(8, "bindings", Unknown, &[], &["l1", "l1-1", "l1-2"]);
    for x in [18, 212] {
        check(x, "members", Lower, &["A1", "B1"], &["l1", "l1-1", "l1-2"]);
        assert_eq!(eval(x).field("bindings").unwrap().state, Lower);
    }
}
#[test]
fn event_linkage_is_not_a_dispatch() {
    use State::*;
    for n in [7, 19] {
        check(n, "events", Unknown, &[], &["i1", "i1-1", "o1", "o1-1"])
    }
    check(20, "events", Conflict, &[], &["i1", "i1-1", "o1", "o1-1"]);
    assert_eq!(
        eval(20).join_diagnostics,
        [Diagnostic::new(1, 18, "conflict")]
    );
    check(
        201,
        "events",
        Lower,
        &["E2"],
        &["i1", "i1-1", "o1", "o1-1", "o1-2"],
    );
    assert_eq!(eval(19).units, 20);
}
#[test]
fn diagnostics_and_spans_survive_deduplication() {
    for (n, r, c, problems) in [
        (
            12,
            Role::L1,
            [2, 0, 0, 0, 1, 1, 1],
            vec![Diagnostic::new(2, 0, "duplicate")],
        ),
        (
            18,
            Role::L1,
            [3, 1, 0, 0, 0, 2, 2],
            vec![Diagnostic::new(3, 0, "syntax")],
        ),
        (
            19,
            Role::O1,
            [2, 0, 0, 0, 1, 1, 1],
            vec![
                Diagnostic::new(1, 11, "unbound"),
                Diagnostic::new(2, 0, "duplicate"),
            ],
        ),
        (
            24,
            Role::W1,
            [3, 0, 0, 0, 0, 3, 2],
            vec![
                Diagnostic::new(1, 11, "conflict"),
                Diagnostic::new(3, 11, "conflict"),
            ],
        ),
    ] {
        let view = eval(n);
        let sh = &view.sources[&r];
        assert_eq!(sh.counts.list(), c);
        assert_eq!(sh.diagnostics, problems);
        assert_eq!(sh.lines.len(), c[0] as usize);
    }
    let l = &eval(1).sources[&Role::L1].lines[1].cells[5];
    assert_eq!(
        &exercise::original()[&Role::L1][l.start as usize..l.end as usize],
        b"B1"
    )
}
#[test]
fn conflicts_and_half_open_time() {
    use State::*;
    for n in [24, 241] {
        check(
            n,
            "bindings",
            Conflict,
            &["A1/WA", "A1/WC", "B1/WB"],
            &["l1", "l1-1", "l1-2", "w1", "w1-1", "w1-2", "w1-3"],
        )
    }
    check(
        26,
        "bindings",
        Exact,
        &["A1/WC", "B1/WB"],
        &["l1", "l1-1", "l1-2", "w1", "w1-2", "w1-3"],
    );
    check(
        261,
        "bindings",
        Exact,
        &["A1/WC", "B1/WB"],
        &["l1", "l1-1", "l1-2", "w1", "w1-1", "w1-2"],
    );
    for n in [23, 25] {
        let v = eval(n);
        assert_eq!(v.members.len(), 2);
        assert!(wire::result(&v).is_err());
        assert!(
            !wire::package(&v, &exercise::example(n).unwrap(), Form::Intake)
                .unwrap()
                .contains_key("projection/result.cbor")
        );
    }
}
#[test]
fn every_public_case_reconciles() {
    for &n in exercise::VARIANTS {
        let v = eval(n);
        assert!(v.sources.values().all(|s| s.counts.balanced()));
        assert!(v.answers.iter().all(|f| f.name != "handler"));
        assert_eq!(v, eval(n));
    }
}
#[test]
fn canonical_frozen_examples() {
    let i = eval(1);
    let row = |r: Role, n: usize| hex::encode(wire::row_bytes(&i.sources[&r].rows[n], "r1"));
    assert_eq!(
        row(Role::L1, 1),
        "a701646c312d320284666d656d626572614262423183644144433161506453686f700382001b18f2edec331f40000483626c31627231020a82006453686f700b820061420c8200624231"
    );
    assert_eq!(
        row(Role::F1, 0),
        "a7016466312d31028467636f6e74657874615762573181634657310382001b18f2edec331f40000483626631627231010a8200634657310b820061570c8200686669726577616c6c"
    );
}
// Reference computations provided independently before coding.
#[test]
fn independent_interoperability_digests() {
    for (n, q, r) in [
        (
            1,
            "edd48f734f0b58c4cb892d7d98b1af7bad070de244ee30ca4b3d582ca326032e",
            "b3d2c0422c1aa8ff4ee16efc3c000691c52d5837becb2c0dfd9ffbe97ebab901",
        ),
        (
            10,
            "8f72f570870f49eb62be9337b4b2f2406e9df64156f36c61f31fca38f14f6309",
            "02bf9fa77adc34179f39bad2881a1cf6009638af30a90bcd99f14ae7d87968e3",
        ),
    ] {
        let v = eval(n);
        assert_eq!(digest(&wire::question(&v).unwrap()), q);
        assert_eq!(digest(&wire::result(&v).unwrap()), r);
    }
    for (n, f, len, hash) in [
        (
            1,
            Form::Derived,
            801,
            "5796613eb81c1e0a5ae4b14a643913df557f2e5e28bb060e86fd564b6062370c",
        ),
        (
            1,
            Form::Original,
            2008,
            "66c3fac383d1c1f02f15c053b2bfadf921f97abff817375aeffc8938f1050679",
        ),
        (
            1,
            Form::Intake,
            566,
            "472b130babf204f16feae55d0a7b88699513547c4bf862ab84ccf15d796af9dd",
        ),
        (
            10,
            Form::Derived,
            467,
            "67022a4a77886640fe268bffb2655127eb8f7fc61a070608e6d69c529c1e136f",
        ),
    ] {
        let package = wire::package(&eval(n), &exercise::example(n).unwrap(), f).unwrap();
        let manifest = &package["manifest.cbor"];
        assert_eq!(manifest.len(), len);
        assert_eq!(digest(manifest), hash, "X{n} {f:?}");
    }
}

#[test]
fn every_permutation_has_the_same_result_and_inventory() {
    for (n, scope, count) in [(1, Audience::Full, 720usize), (10, Audience::Limited, 2)] {
        let base = exercise::example(n).unwrap();
        let oracle = eval(n);
        let snapshot = wire::package(&oracle, &base, Form::Derived).unwrap();
        for index in 0..count {
            let mut available = scope.roles().to_vec();
            let mut rank = index;
            let mut input = Sources::new();
            while !available.is_empty() {
                let radix = available.len();
                let r = available.remove(rank % radix);
                rank /= radix;
                input.insert(r, base[&r].clone());
            }
            let decoded = twin_reader::read(&frame(&input).unwrap()).unwrap();
            let actual = inspect(&input, decoded, Mode::Card(n), scope).unwrap();
            assert_eq!(actual, oracle);
            assert_eq!(
                wire::package(&actual, &input, Form::Derived).unwrap(),
                snapshot
            );
        }
    }
}
#[test]
fn source_scoped_conversation_forbids_accidental_role_expansion() {
    let raw = exercise::original();
    let decoded = twin_reader::read(&frame(&raw).unwrap()).unwrap();
    assert!(
        conversation(
            &raw,
            decoded,
            Mode::Files,
            100,
            &std::sync::atomic::AtomicBool::new(false)
        )
        .is_err()
    );
    for n in [1, 7, 19, 20, 201, 23, 25] {
        let mut raw = exercise::example(n).unwrap();
        raw.retain(|r, _| EVENT_ROLES.contains(r));
        let decoded = twin_reader::read(&frame(&raw).unwrap()).unwrap();
        let q = conversation(
            &raw,
            decoded,
            Mode::Card(n),
            100,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let full = eval(n);
        assert_eq!(&q.answer, full.field("events").unwrap());
        assert_eq!(q.join_diagnostics, full.join_diagnostics);
        assert_eq!(q.sources.len(), 2);
        assert_ne!(q.identity, full.identity);
    }
}

#[test]
fn bound_queries_are_scope_aware_and_never_alias_an_instance() {
    let full = eval(1);
    let limited = eval(10);
    let key = Member {
        native: "B".into(),
        instance: "B1".into(),
    };
    assert_eq!(full.lookup_workloads(&key).unwrap(), ["WB"]);
    assert!(limited.lookup_member(&key).is_some());
    assert!(limited.lookup_workloads(&key).is_none());
    assert_eq!(full.event_page(0, 256).unwrap(), ["E1"]);
    assert!(full.event_page(usize::MAX, 2).is_none());
    assert!(limited.event_page(0, 1).is_none());
    assert!(full.event_page(0, 257).is_none());
    assert!(limited.cell_span(Role::O1, 1, 1).is_none());
    assert!(full.cell_span(Role::W1, 0, 1).is_none());
    let a = eval(23);
    assert!(a.lookup_member(&key).is_none());
    assert_eq!(
        a.lookup_workloads(&Member {
            native: "B".into(),
            instance: "A1".into()
        })
        .unwrap(),
        ["WB"]
    );
}
