//! Orders 1.0 regression vectors. No timings or worker implementation details.
use twin_core::{
    Audience, Diagnostic, Fact, Inputs,
    Role::*,
    Sources, Span, Valid, exercise, frame,
    reason::{Mode, State, check_receipt, inspect},
};

const HEADER: &str =
    "observer,event,adc,partition,listener,direction,realm,src,sport,dst,dport,protocol,at";
const BASE: &str = "Obs1,shared,ADC1,P,L,inbound,W,198.51.100.7,1,203.0.113.9,9443,TCP,09:00:00";

fn decode(files: &Sources) -> Inputs {
    twin_reader::read(&frame(files).unwrap()).unwrap()
}

#[test]
fn f25_preserves_every_event_and_witness_with_an_open_total() {
    let files = exercise::example(exercise::F25).unwrap();
    assert_eq!(files.values().map(Vec::len).sum::<usize>(), 26_214_400);
    let parsed = decode(&files);
    assert_eq!(parsed.len(), 6);
    for (role, bytes, rows) in [
        (D1, 93, 1),
        (F1, 50, 1),
        (I1, 129, 1),
        (L1, 103, 2),
        (O1, 26_213_895, 65_535),
        (W1, 130, 2),
    ] {
        let s = &parsed[&role];
        assert_eq!((s.role, s.bytes), (role, bytes));
        assert_eq!(s.counts.list(), [rows, 0, 0, 0, 0, rows, rows]);
        assert!(s.unbound.is_none() && s.diagnostics.is_empty());
    }
    assert_eq!(
        parsed[&O1].sha256,
        "e54647a33a27b9d3339cfc3b63a0e4d53d5afedc6519934b77f68fd5e29b843c"
    );

    // This also runs the host's receipt checks against the six source files.
    let view = inspect(&files, parsed, Mode::Card(exercise::F25), Audience::Full).unwrap();
    assert_eq!(view.public_case, Some(2501));
    assert_eq!(view.units, 65_554);
    assert!(view.join_diagnostics.is_empty());
    let origin = &view.origin[&O1];
    assert!(origin.matched && !origin.closed && !origin.terminal);
    assert_eq!(origin.expected, None);
    let events = view.field("events").unwrap();
    assert_eq!(events.state, State::Lower);
    assert!(!events.file_only);
    assert_eq!(events.values.len(), 65_535);
    assert_eq!(events.witnesses.len(), 65_538);
    assert_eq!(&events.witnesses[..3], ["i1", "i1-1", "o1"]);
    let mut witnesses: Vec<_> = (1..=65_535).map(|n| format!("o1-{n}")).collect();
    witnesses.sort_unstable();
    for (actual, expected) in events.witnesses[3..].iter().zip(witnesses) {
        assert_eq!(actual, &expected);
    }

    let sheet = &view.sources[&O1];
    let padding = "x".repeat(321);
    for (i, value) in events.values.iter().enumerate() {
        let n = i as u32 + 1;
        let tail = if n == 65_535 {
            &padding[..130]
        } else {
            &padding
        };
        assert_eq!(value, &format!("E{n:05}{tail}"));
        let row = &sheet.rows[i];
        assert_eq!(row.ordinal, n);
        assert!(matches!(&row.fact, Fact::Frontend { event, bound: true, .. } if event == value));
        // The last physical record is 191 bytes shorter than its predecessors.
        let start = 86 + (n - 1) * 400;
        let end = start + if n == 65_535 { 208 } else { 399 };
        assert_eq!(sheet.lines[i].line, Span { start, end });
        assert_eq!(
            view.cell_span(O1, n, 1),
            Some(&Span {
                start: start + 5,
                end: start + 5 + value.len() as u32
            })
        );
        assert_eq!(
            view.cell_span(O1, n, 12),
            Some(&Span {
                start: end - 8,
                end
            })
        );
    }
    assert_eq!(
        view.event_page(65_534, 256).unwrap(),
        &events.values[65_534..]
    );
    assert!(view.event_page(65_535, 1).unwrap().is_empty());
    assert!(view.event_page(65_536, 1).is_none());
    assert!(view.cell_span(O1, 65_536, 1).is_none());
}

#[test]
fn distant_repeats_keep_the_first_ordinal_of_each_typed_observation() {
    // All seven facts share one subject. Each variant changes a single typed field.
    let mut variants = [
        BASE.to_owned(),
        BASE.replace("198.51.100.7", "198.51.100.8"),
        BASE.replace(",1,", ",65535,"),
        BASE.replace("203.0.113.9", "203.0.113.10"),
        BASE.replace(",9443,", ",9444,"),
        BASE.replace("TCP", "UDP"),
        BASE.replace("ADC1,P,L", "?,?,?"),
    ];
    let listener = b"adc,partition,listener,dns,protocol,port,vip,realm,start,end\r\nADC1,P,L,probe.example,TCP,9443,203.0.113.9,W,08:59:59,09:00:01\r\n";
    let prefix = "z".repeat(508);
    let keys: Vec<_> = (1..=2048).map(|n| format!("{prefix}{n:04}")).collect();
    for unbound in [7, 1] {
        let mut csv = format!("{HEADER}\r\n{}\r\n", variants.join("\r\n"));
        for key in keys.iter().rev() {
            csv.push_str(&BASE.replace("shared", key));
            csv.push_str("\r\n");
        }
        variants.reverse();
        csv.push_str(&variants.join("\r\n"));
        csv.push_str("\r\n");
        let files = Sources::from([(I1, listener.to_vec()), (O1, csv.into_bytes())]);
        let parsed = decode(&files);
        let s = &parsed[&O1];
        assert_eq!(s.counts.list(), [2062, 0, 0, 0, 7, 2055, 2049]);
        let mut diagnostics = vec![Diagnostic::new(unbound, 11, "unbound")];
        diagnostics.extend((2056..=2062).map(|i| Diagnostic::new(i, 0, "duplicate")));
        assert_eq!(s.diagnostics, diagnostics);
        for (i, row) in s.rows.iter().enumerate() {
            assert_eq!(row.ordinal, i as u32 + 1);
            assert_eq!(row.time, Valid::Point(32_400));
        }
        assert_eq!(
            s.rows[7].fact,
            Fact::Frontend {
                event: keys[2047].clone(),
                bound: true,
                realm: "W".into(),
                src: [198, 51, 100, 7],
                sport: 1,
                dst: [203, 0, 113, 9],
                dport: 9443,
                protocol: "TCP".into(),
            }
        );

        // A balanced receipt still cannot drop a different fact under the same ID.
        let mut forged = parsed.clone();
        let bad = forged.get_mut(&O1).unwrap();
        bad.rows.remove(3);
        bad.counts.admitted -= 1;
        bad.counts.duplicates += 1;
        bad.diagnostics.push(Diagnostic::new(4, 0, "duplicate"));
        bad.diagnostics.sort();
        assert!(bad.counts.balanced());
        assert!(check_receipt(&files, &forged).is_err());

        let view = inspect(&files, parsed, Mode::Files, Audience::Full).unwrap();
        let events = view.field("events").unwrap();
        assert_eq!(events.state, State::Lower);
        assert!(events.file_only);
        assert_eq!(events.values.len(), keys.len());
        for (actual, expected) in events.values.iter().zip(&keys) {
            assert_eq!(actual, expected);
        }
        assert_eq!(events.witnesses.len(), 2058);
        let conflicts: Vec<_> = (1..=7)
            .filter(|&i| i != unbound)
            .map(|i| Diagnostic::new(i, 11, "conflict"))
            .collect();
        assert_eq!(view.join_diagnostics, conflicts);
    }
}

#[test]
fn equal_width_headers_cannot_exchange_roles_or_erase_interval_changes() {
    let owner = b"service,owner,adc,partition,listener,start,end\n\
        Orders,Other,ADC1,P,L,08:00:00,10:00:00\n\
        Orders,Other,ADC1,P,L,08:00:00,10:00:01\n\
        Orders,Other,ADC1,P,L,08:00:00,10:00:00\n";
    let member = b"adc,partition,listener,pool,member,instance,at\n\
        ADC1,P,L,Shop,M,M9,10:00:00\n";
    let files = Sources::from([(D1, owner.to_vec()), (L1, member.to_vec())]);
    let mut parsed = decode(&files);
    check_receipt(&files, &parsed).unwrap();
    let s = &parsed[&D1];
    assert_eq!(s.counts.list(), [3, 0, 0, 0, 1, 2, 1]);
    assert_eq!(s.diagnostics, [Diagnostic::new(3, 0, "duplicate")]);
    assert_eq!(s.rows[0].time, Valid::Span(28_800, 36_000));
    assert_eq!(s.rows[1].time, Valid::Span(28_800, 36_001));
    assert_eq!(s.rows[0].fact, s.rows[1].fact);
    parsed.get_mut(&D1).unwrap().rows[1].time = Valid::Span(28_800, 36_000);
    assert!(check_receipt(&files, &parsed).is_err());

    let swapped = Sources::from([(D1, member.to_vec()), (L1, owner.to_vec())]);
    let receipt = decode(&swapped);
    check_receipt(&swapped, &receipt).unwrap();
    for (role, rows) in [(D1, 1), (L1, 3)] {
        let s = &receipt[&role];
        assert!(s.unbound.is_some());
        assert_eq!(s.counts.list(), [rows, rows, 0, 0, 0, 0, 0]);
        assert!(s.lines.iter().all(|line| line.cells.len() == 7));
    }
}

#[test]
fn scattered_rejections_retain_precise_diagnostics_and_physical_ranges() {
    let bad = [
        (2, HEADER.to_owned(), 3, "syntax"),
        (59, String::new(), 0, "syntax"),
        (128, BASE.replace(",1,", ",65536,"), 16, "range"),
        (255, BASE.replace("ADC1,P,L", "?,P,L"), 11, "syntax"),
        (257, format!("{BASE},excess,still,more"), 0, "syntax"),
        (311, BASE.replace("ADC1", "ADC2"), 11, "scope"),
        (
            390,
            BASE.replace("203.0.113.9", "203.0.113.256"),
            17,
            "range",
        ),
        (
            432,
            BASE.replace(",1,", ",0,").replace("9443", "09443"),
            18,
            "syntax",
        ),
        (512, HEADER.to_owned(), 3, "syntax"),
    ];
    let records: Vec<_> = (1..=513)
        .map(|n| match bad.iter().find(|(ordinal, ..)| *ordinal == n) {
            Some((_, raw, ..)) => raw.clone(),
            None => BASE.replace("shared", &format!("edge-{n}")),
        })
        .collect();
    let csv = format!("{HEADER}\r\n{}\r\n", records.join("\r\n"));
    let files = Sources::from([(O1, csv.into_bytes())]);
    let mut parsed = decode(&files);
    check_receipt(&files, &parsed).unwrap();
    let s = &parsed[&O1];
    assert_eq!(s.counts.list(), [513, 9, 0, 0, 0, 504, 504]);
    let expected: Vec<_> = bad
        .iter()
        .map(|(n, _, key, reason)| Diagnostic::new(*n, *key, reason))
        .collect();
    assert_eq!(s.diagnostics, expected);
    assert_eq!(s.rows.last().unwrap().ordinal, 513);
    let mut start = HEADER.len() as u32 + 2;
    for (line, raw) in s.lines.iter().zip(&records) {
        let end = start + raw.len() as u32;
        assert_eq!(line.line, Span { start, end });
        // Preserve only the first excess cell, but account for the entire line.
        let mut offset = start;
        let fields = raw.split(',').take(14);
        assert_eq!(line.cells.len(), fields.clone().count());
        for (cell, field) in line.cells.iter().zip(fields) {
            assert_eq!(cell.start, offset);
            assert_eq!(cell.end, offset + field.len() as u32);
            offset = cell.end + 1;
        }
        start = end + 2;
    }
    assert_eq!(start as usize, files[&O1].len());
    parsed.get_mut(&O1).unwrap().diagnostics[7].key = 16;
    assert!(check_receipt(&files, &parsed).is_err());
    parsed.get_mut(&O1).unwrap().diagnostics[7].key = 18;
    parsed.get_mut(&O1).unwrap().lines[256].cells[13].end -= 1;
    assert!(check_receipt(&files, &parsed).is_err());
}

#[test]
fn fatal_suffixes_cannot_return_a_valid_prefix_even_for_unmatched_headers() {
    for header in [HEADER, "wrong,role"] {
        let prefix = format!("{header}\n{}", format!("{BASE}\n").repeat(256));
        let make = |suffix: &str| Sources::from([(O1, format!("{prefix}{suffix}").into_bytes())]);
        let accepted = make(&format!("{}\n", ",".repeat(4096)));
        let parsed = decode(&accepted);
        check_receipt(&accepted, &parsed).unwrap();
        let s = &parsed[&O1];
        let expected = if header == HEADER {
            [257, 1, 0, 0, 255, 1, 1]
        } else {
            [257, 257, 0, 0, 0, 0, 0]
        };
        assert_eq!(s.counts.list(), expected);
        assert_eq!(s.unbound.is_some(), header != HEADER);
        assert_eq!(s.lines[256].cells.len(), 14);
        for suffix in [
            format!("{BASE},extra,{}\n", "x".repeat(513)),
            format!("{}\n", ",".repeat(4097)),
            format!("{BASE}\r\n"),
            "bad\rcell\n".to_owned(),
            "nonascii-é\n".to_owned(),
            BASE.to_owned(),
        ] {
            assert!(twin_reader::read(&frame(&make(&suffix)).unwrap()).is_err());
        }
    }
}
