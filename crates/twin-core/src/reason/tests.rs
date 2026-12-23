use super::*;
use Role::O1;

// Build both sides independently of the host's cell projection. Excluded
// ordinals start as duplicate claims so tests can also forge individual ones.
fn events(records: &[(&str, bool, u16)], excluded: &[u32]) -> (Sources, Inputs) {
    let mut data = format!("{}\r\n", O1.header()).into_bytes();
    let mut rows = Vec::new();
    let mut lines = Vec::new();
    let mut diagnostics = Vec::new();
    let mut distinct = BTreeSet::new();
    for (index, &(name, bound, sport)) in records.iter().enumerate() {
        let ordinal = index as u32 + 1;
        let listener = if bound { "ADC1,P,L" } else { "?,?,?" };
        let text = format!(
            "Obs1,{name},{listener},inbound,W,0.10.99.255,{sport},192.0.2.25,443,TCP,09:00:00"
        );
        let start = data.len() as u32;
        let mut next = start;
        let cells = text
            .split(',')
            .map(|field| {
                let start = next;
                let end = start + field.len() as u32;
                next = end + 1;
                Span { start, end }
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
        data.extend_from_slice(b"\r\n");
        if excluded.contains(&ordinal) {
            diagnostics.push(Diagnostic::new(ordinal, 0, "duplicate"));
            continue;
        }
        if !bound {
            diagnostics.push(Diagnostic::new(ordinal, 11, "unbound"));
        }
        distinct.insert(name);
        rows.push(Row {
            ordinal,
            time: Valid::Point(EVENT),
            fact: Fact::Frontend {
                event: name.into(),
                bound,
                realm: "W".into(),
                src: [0, 10, 99, 255],
                sport,
                dst: [192, 0, 2, 25],
                dport: 443,
                protocol: "TCP".into(),
            },
        });
    }
    let sheet = Sheet {
        role: O1,
        sha256: digest(&data),
        bytes: data.len(),
        unbound: None,
        counts: Counts {
            received: lines.len() as u32,
            admitted: rows.len() as u32,
            distinct: distinct.len() as u32,
            duplicates: excluded.len() as u32,
            ..Counts::default()
        },
        lines,
        rows,
        diagnostics,
    };
    (Sources::from([(O1, data)]), Inputs::from([(O1, sheet)]))
}

fn failure(files: &Sources, inputs: &Inputs) -> String {
    check_receipt(files, inputs).unwrap_err().to_string()
}

#[test]
fn duplicate_proofs_use_exact_prior_admissions_across_inversions() {
    let a = ("A", true, 1);
    let b = ("B", true, 2);
    let c = ("C", true, 3);
    for records in [[a, b, c, a], [a, c, b, a], [c, a, b, c], [a, b, c, c]] {
        let (files, mut inputs) = events(&records, &[4]);
        check_receipt(&files, &inputs).unwrap();
        let sheet = inputs.get_mut(&O1).unwrap();
        sheet.counts.duplicates = 0;
        sheet.counts.rejected = 1;
        sheet.diagnostics[0].reason = "syntax".into();
        assert_eq!(
            failure(&files, &inputs),
            "previously admitted line classified as rejected"
        );
        let (files, inputs) = events(&records, &[]);
        assert_eq!(
            failure(&files, &inputs),
            "admitted line is excluded or repeated"
        );
    }
    for records in [[a, b, c, b], [c, b, a, b], [a, ("A", true, 9), c, b]] {
        let (files, inputs) = events(&records, &[2]);
        assert_eq!(failure(&files, &inputs), "unproved duplicate");
    }
    let (files, inputs) = events(&[c, a, c, b, b, a], &[3, 5, 6]);
    check_receipt(&files, &inputs).unwrap();
}

#[test]
fn rejection_proofs_remain_per_line_after_valid_and_invalid_rows() {
    let (files, mut inputs) = events(
        &[
            ("C", true, 1),
            ("D", true, 0),
            ("A", true, 2),
            ("?", true, 1),
        ],
        &[2, 4],
    );
    let sheet = inputs.get_mut(&O1).unwrap();
    sheet.counts.duplicates = 0;
    sheet.counts.rejected = 2;
    sheet.diagnostics = vec![
        Diagnostic::new(2, 16, "range"),
        Diagnostic::new(4, 0, "syntax"),
    ];
    check_receipt(&files, &inputs).unwrap();
    inputs.get_mut(&O1).unwrap().diagnostics[1].key = 16;
    assert_eq!(failure(&files, &inputs), "wrong rejection reason or field");
}

#[test]
fn bound_and_unbound_events_group_by_name_in_any_order() {
    let a = ("A", true, 1);
    let gap = ("A", false, 1);
    let b = ("B", true, 2);
    let disagreement = ("B", false, 3);
    for records in [
        [a, gap, b, disagreement],
        [disagreement, a, b, gap],
        [b, a, gap, disagreement],
    ] {
        let (files, mut inputs) = events(&records, &[]);
        check_receipt(&files, &inputs).unwrap();
        inputs.get_mut(&O1).unwrap().counts.distinct = 3;
        assert_eq!(failure(&files, &inputs), "distinct subject count mismatch");
        inputs.get_mut(&O1).unwrap().counts.distinct = 2;
        let mut expected = inputs[&O1].diagnostics.clone();
        let mut joins = Vec::new();
        for (i, &(name, bound, _)) in records.iter().enumerate() {
            if name == "B" {
                let ordinal = i as u32 + 1;
                expected.push(Diagnostic::new(ordinal, 0, "conflict"));
                if bound {
                    joins.push(Diagnostic::new(ordinal, 11, "conflict"));
                }
            }
        }
        expected.sort();
        let mut result = inspect(&files, inputs, Mode::Files, Audience::Full).unwrap();
        assert_eq!(result.sources[&O1].diagnostics, expected);
        assert_eq!(result.join_diagnostics, joins);
        assert_eq!(
            result.field("events").unwrap().witnesses,
            ["o1", "o1-1", "o1-2", "o1-3", "o1-4"]
        );
        reclassify_conflicts(&mut result.sources);
        assert_eq!(result.sources[&O1].diagnostics, expected);
    }
}

#[test]
fn cell_validation_precedes_mismatch_and_accounting() {
    let name = "Z".repeat(MAX_CELL);
    let (files, mut inputs) = events(&[(&name, true, u16::MAX)], &[]);
    check_receipt(&files, &inputs).unwrap();
    let sheet = inputs.get_mut(&O1).unwrap();
    sheet.counts.distinct = 0;
    sheet.rows[0].time = Valid::Point(EVENT + 1);
    for (event, protocol, port, message) in [
        ("?", " ", 0, "invalid event fields"),
        ("?", " ", 1, "inadmissible cell"),
        (
            "?",
            "TCP",
            1,
            "reserved unknown marker outside the listener triple",
        ),
        ("different", "TCP", 1, "unexpected point"),
    ] {
        let Fact::Frontend {
            event: id,
            protocol: proto,
            sport,
            ..
        } = &mut inputs.get_mut(&O1).unwrap().rows[0].fact
        else {
            unreachable!()
        };
        *id = event.into();
        *proto = protocol.into();
        *sport = port;
        assert_eq!(failure(&files, &inputs), message);
    }
    inputs.get_mut(&O1).unwrap().rows[0].time = Valid::Point(EVENT);
    assert_eq!(failure(&files, &inputs), "cell and observation disagree");
    let name = "Z".repeat(MAX_CELL + 1);
    let (files, inputs) = events(&[(&name, true, 1)], &[]);
    assert_eq!(failure(&files, &inputs), "field budget exceeded");
}

#[test]
fn interruptions_name_the_next_admitted_ordinal_after_duplicates() {
    let a = ("A", true, 1);
    let (files, inputs) = events(&[a, a, ("B", true, 2)], &[2]);
    let cancel = AtomicBool::new(false);
    let stop = conversation(&files, inputs, Mode::Files, 3, &cancel)
        .unwrap_err()
        .downcast::<Interrupted>()
        .unwrap();
    assert_eq!(
        (stop.prefix, stop.next.as_str(), stop.cancelled),
        (3, "o1-3", false)
    );
    before_field(3, 4, || panic!("unused row label"), &cancel).unwrap();
    cancel.store(true, Ordering::Release);
    let stop = before_field(3, 4, || "o1-3".into(), &cancel)
        .unwrap_err()
        .downcast::<Interrupted>()
        .unwrap();
    assert_eq!(
        (stop.prefix, stop.next.as_str(), stop.cancelled),
        (3, "o1-3", true)
    );
}

#[test]
fn receipt_cannot_turn_a_fatal_byte_or_mixed_ending_into_a_row_rejection() {
    // A short row normally has a local syntax diagnostic. The same receipt
    // must fail if a locator swallows an illegal byte instead of a field.
    fn check(header: &str, eol: &[u8], body: &[u8]) -> Result<()> {
        let role = Role::F1;
        let mut data = header.as_bytes().to_vec();
        data.extend_from_slice(eol);
        let start = data.len() as u32;
        data.extend_from_slice(body);
        let end = data.len() as u32;
        data.extend_from_slice(eol);
        let sheet = Sheet {
            role,
            sha256: digest(&data),
            bytes: data.len(),
            unbound: (header != role.header())
                .then(|| "unrecognized header or mismatched role".to_owned()),
            counts: Counts {
                received: 1,
                rejected: 1,
                ..Counts::default()
            },
            lines: vec![Locator {
                line: Span { start, end },
                cells: vec![Span { start, end }],
            }],
            rows: vec![],
            diagnostics: vec![Diagnostic::new(1, 0, "syntax")],
        };
        check_receipt(
            &Sources::from([(role, data)]),
            &Inputs::from([(role, sheet)]),
        )
    }
    let header = Role::F1.header();
    for eol in [b"\n".as_slice(), b"\r\n"] {
        check(header, eol, b"short").unwrap();
        check("other", eol, b"short").unwrap();
        for body in [b"short\r".as_slice(), b"sh\rt", b"a\xc3\xa9"] {
            assert!(check(header, eol, body).is_err(), "{body:?}");
        }
        assert!(check("oth\rer", eol, b"short").is_err());
        assert!(check("autré", eol, b"short").is_err());
    }
}
