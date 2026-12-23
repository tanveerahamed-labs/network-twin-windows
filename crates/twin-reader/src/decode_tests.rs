//! Differential tests against the R4 decoder. The row validator, fact
//! constructor, digest and protocol remain shared and unchanged.
use super::*;
use std::collections::BTreeSet;
use std::fmt::Write;

fn equivalent(role: Role, bytes: &[u8], before: usize) -> std::result::Result<Sheet, String> {
    let mut expected_total = before;
    let mut actual_total = before;
    let expected = r4_decode(role, bytes, &mut expected_total).map_err(|e| e.to_string());
    let actual = decode(role, bytes, &mut actual_total).map_err(|e| e.to_string());
    assert_eq!(actual_total, expected_total);
    if bytes.len() < 1024 * 1024 {
        assert_eq!(actual, expected);
    } else {
        // Avoid printing a multi-megabyte receipt if an equality check fails.
        assert!(actual == expected, "large {role} receipt differs from R4");
    }
    actual
}

fn checked(role: Role, rows: &[&str], eol: &str) -> Sheet {
    let mut data = format!("{}{eol}", role.header());
    for row in rows {
        data.push_str(row);
        data.push_str(eol);
    }
    let sheet = equivalent(role, data.as_bytes(), 0).unwrap();
    let files = Sources::from([(role, data.into_bytes())]);
    let reply = read(&frame(&files).unwrap()).unwrap();
    reason::check_receipt(&files, &reply).unwrap();
    assert_eq!(reply[&role], sheet);
    sheet
}

fn observation(event: &str) -> String {
    format!("Obs1,{event},ADC1,P,L,inbound,W,203.0.113.5,3100,192.0.2.55,8443,TCP,09:00:00")
}

#[test]
fn changed_facts_are_admitted_and_only_the_first_unbound_copy_is_marked() {
    let a = observation("a");
    let b = observation("b");
    let z = observation("z");
    let zz = observation("zz");
    let unknown = b.replace("ADC1,P,L", "?,?,?");
    let changed = b.replace(",3100,", ",3101,");
    let range = b.replace("203.0.113.5", "203.0.113.256");
    let scope = b.replace("ADC1", "ADC2");
    let syntax = b.replace(",3100,", ",0,").replace("09:00:00", "09:00:0x");
    let partial = b.replace("ADC1", "?");
    for eol in ["\n", "\r\n"] {
        let sheet = checked(
            Role::O1,
            &[
                &a, &z, "", &unknown, &a, &b, &changed, &range, &unknown, &changed, &zz, &z, &zz,
                &scope, &syntax, &partial,
            ],
            eol,
        );
        assert_eq!(sheet.counts.list(), [16, 5, 0, 0, 5, 6, 4]);
        assert_eq!(
            sheet.rows.iter().map(|r| r.ordinal).collect::<Vec<_>>(),
            [1, 2, 4, 6, 7, 11]
        );
        assert_eq!(sheet.rows[2].time, Valid::Point(EVENT));
        assert_eq!(
            sheet.diagnostics,
            [
                Diagnostic::new(3, 0, "syntax"),
                Diagnostic::new(4, 11, "unbound"),
                Diagnostic::new(5, 0, "duplicate"),
                Diagnostic::new(8, 15, "range"),
                Diagnostic::new(9, 0, "duplicate"),
                Diagnostic::new(10, 0, "duplicate"),
                Diagnostic::new(12, 0, "duplicate"),
                Diagnostic::new(13, 0, "duplicate"),
                Diagnostic::new(14, 11, "scope"),
                Diagnostic::new(15, 3, "syntax"),
                Diagnostic::new(16, 11, "syntax"),
            ]
        );
    }
}

#[test]
fn typed_subjects_and_validity_intervals_stay_separate_from_identity() {
    let first = "Orders,North,ADC1,P,L,08:00:00,10:00:00";
    let second = "Orders,North,ADC1,P,L,10:00:00,12:00:00";
    let other = "Orders,West,ADC1,P,L,08:00:00,10:00:00";
    let sheet = checked(Role::D1, &[first, second, first, other, second], "\n");
    assert_eq!(sheet.counts.list(), [5, 0, 0, 0, 2, 3, 1]);
    assert_eq!(sheet.rows[0].time, Valid::Span(28_800, 36_000));
    assert_eq!(sheet.rows[1].time, Valid::Span(36_000, 43_200));
    assert_eq!(sheet.rows[0].fact, sheet.rows[1].fact);

    let fw = "FW1,W,firewall,10:00:00";
    let sheet = checked(Role::F1, &[fw, fw, fw], "\r\n");
    assert_eq!(sheet.counts.list(), [3, 0, 0, 0, 2, 1, 1]);

    let listener = "ADC1,P,L,orders.test,TCP,80,192.0.2.55,W,08:00:00,10:00:00";
    let alternate = listener.replace(",80,", ",81,");
    let sheet = checked(
        Role::I1,
        &[&alternate, listener, &alternate, listener],
        "\n",
    );
    assert_eq!(sheet.counts.list(), [4, 0, 0, 0, 2, 2, 1]);

    let m1 = "ADC1,P,L,Shop,a/b,c,10:00:00";
    let m2 = "ADC1,P,L,Shop,a,b/c,10:00:00";
    let sheet = checked(Role::L1, &[m1, m2, m1, m2], "\r\n");
    assert_eq!(sheet.counts.list(), [4, 0, 0, 0, 2, 2, 2]);

    let one = "ADC1,P,Shop,a/b,c,W1,08:00:00,10:00:00";
    let two = "ADC1,P,Shop,a,b/c,W1,08:00:00,10:00:00";
    let changed = two.replace(",W1,", ",W2,");
    let sheet = checked(Role::W1, &[two, one, &changed, two, &changed], "\n");
    assert_eq!(sheet.counts.list(), [5, 0, 0, 0, 2, 3, 2]);
}

#[test]
fn arbitrary_order_retains_first_ordinal_in_both_indexes() {
    // Visit every index in two different orders. Each subject has two facts.
    let mut csv = format!("{}\r\n", Role::O1.header());
    let n = 2048;
    for i in (0..n).map(|i| (i * 137) % n).chain((0..n).rev()) {
        let row = observation(&format!("event-{:04}", i / 2));
        let port = if i % 2 == 0 { ",80," } else { ",443," };
        writeln!(csv, "{}\r", row.replace(",8443,", port)).unwrap();
    }
    let sheet = equivalent(Role::O1, csv.as_bytes(), 0).unwrap();
    assert_eq!(sheet.counts.list(), [4096, 0, 0, 0, 2048, 2048, 1024]);
    assert!(sheet.rows.iter().map(|r| r.ordinal).eq(1..=2048));
    assert!(sheet.diagnostics.iter().map(|d| d.ordinal).eq(2049..=4096));
}

#[test]
fn full_row_budget_preserves_distant_duplicate_and_exact_location() {
    let mut data = format!("{}\n", Role::O1.header());
    for n in 1..MAX_ROWS {
        writeln!(data, "{}", observation(&format!("e{n:06}"))).unwrap();
    }
    let start = data.len() as u32;
    writeln!(data, "{}", observation("e000001")).unwrap();
    let sheet = equivalent(Role::O1, data.as_bytes(), 0).unwrap();
    let n = MAX_ROWS as u32;
    assert_eq!(sheet.counts.list(), [n, 0, 0, 0, 1, n - 1, n - 1]);
    assert_eq!(sheet.diagnostics, [Diagnostic::new(n, 0, "duplicate")]);
    assert_eq!(
        sheet.lines.last().unwrap().line,
        Span {
            start,
            end: data.len() as u32 - 1
        }
    );
}

#[test]
fn physical_and_cell_bounds_include_the_unretained_tail() {
    let event = "k".repeat(MAX_CELL);
    let row = observation(&event).replace("TCP", &"T".repeat(MAX_CELL));
    let wide = format!("{row},extra,,more,");
    let longest = ",".repeat(MAX_LINE);
    for eol in ["\n", "\r\n"] {
        let sheet = checked(Role::O1, &[&row, &wide, &longest, "", &row], eol);
        assert_eq!(sheet.counts.list(), [5, 3, 0, 0, 1, 1, 1]);
        let width = Role::O1.header().split(',').count();
        assert_eq!(sheet.lines[1].cells.len(), width + 1);
        assert_eq!(sheet.lines[2].cells.len(), width + 1);
        let start = (Role::O1.header().len() + row.len() + 2 * eol.len()) as u32;
        assert_eq!(
            sheet.lines[1].line,
            Span {
                start,
                end: start + wide.len() as u32
            }
        );
        let extra = start + row.len() as u32 + 1;
        assert_eq!(
            sheet.lines[1].cells[width],
            Span {
                start: extra,
                end: extra + 5
            }
        );
        let hidden = "x".repeat(MAX_CELL + 1);
        for header in [Role::O1.header(), "unknown"] {
            let csv = format!("{header}{eol}{wide}{hidden}{eol}");
            assert_eq!(
                equivalent(Role::O1, csv.as_bytes(), 0).unwrap_err(),
                "o1: cell exceeds 512 bytes at row 1",
            );
        }
    }
}

#[test]
fn rejection_precedence_header_binding_and_combined_budget_match_r4() {
    let role = Role::O1;
    let header = role.header();
    let row = observation("k");
    for csv in [
        format!("{header}\r\n{row}\n"),
        format!("{header}\n{row}\r\n"),
        format!("{header}\n{row}\rX\n"),
        format!("{header}\n{row}"),
        format!("{header}\n{}\n", ",".repeat(MAX_LINE + 1)),
        format!("{}\n", "x".repeat(MAX_CELL + 1)),
        format!("{header}\n{row}\n\u{00e9}\n"),
        String::new(),
    ] {
        assert!(equivalent(role, csv.as_bytes(), 0).is_err());
    }
    for r in Role::ALL {
        assert_eq!(checked(r, &[], "\n").counts, Counts::default());
        let unbound = format!("wrong header\r\n{row}\r\n{row}\r\n");
        let sheet = equivalent(r, unbound.as_bytes(), 0).unwrap();
        assert!(sheet.unbound.is_some());
        assert_eq!(sheet.counts.list(), [2, 2, 0, 0, 0, 0, 0]);
    }
    let csv = format!("{header}\n{row}\n{row}\n");
    assert_eq!(
        equivalent(role, csv.as_bytes(), MAX_ROWS - 1).unwrap_err(),
        "combined row limit exceeded",
    );
}

// Frozen decode() from the R4 reader (file SHA-256
// 48d1c67de6436ddd6829dace171bc7576d868182a7bd080a53e6158e4df7b53d).
fn r4_decode(role: Role, bytes: &[u8], total: &mut usize) -> Result<Sheet> {
    ensure!(bytes.len() <= MAX_BYTES, "{role}: source too large");
    ensure!(bytes.is_ascii(), "{role}: ASCII training alphabet only");
    ensure!(bytes.ends_with(b"\n"), "{role}: expected a terminal LF");
    let data = std::str::from_utf8(bytes)?;
    let mut sheet = Sheet {
        role,
        sha256: digest(bytes),
        bytes: bytes.len(),
        unbound: None,
        lines: vec![],
        rows: vec![],
        diagnostics: vec![],
        counts: Counts::default(),
    };
    let mut seen = BTreeSet::new();
    let mut pos = 0;
    let mut crlf = false;
    for (j, full) in data.split_inclusive('\n').enumerate() {
        let lf = &full[..full.len() - 1];
        if j == 0 {
            crlf = lf.ends_with('\r')
        }
        ensure!(
            lf.ends_with('\r') == crlf,
            "{role}: mixed line endings at line {}",
            j + 1
        );
        let s = lf.strip_suffix('\r').unwrap_or(lf);
        ensure!(!s.contains('\r'), "{role}: invalid carriage return");
        ensure!(
            s.len() <= MAX_LINE,
            "{role}: physical line exceeds 4096 bytes"
        );
        let start = pos;
        pos += full.len();
        if j == 0 {
            ensure!(
                s.split(',').all(|v| v.len() <= MAX_CELL),
                "{role}: header cell exceeds 512 bytes"
            );
            if s != role.header() {
                sheet.unbound = Some("unrecognized header or mismatched role".into());
            }
            continue;
        }
        *total += 1;
        ensure!(*total <= MAX_ROWS, "combined row limit exceeded");
        let ordinal = j as u32;
        sheet.counts.received += 1;
        let width = role.header().split(',').count();
        let mut fields = Vec::with_capacity(width);
        let mut cells = Vec::with_capacity(width);
        let mut local = start;
        for c in s.split(',') {
            ensure!(
                c.len() <= MAX_CELL,
                "{role}: cell exceeds 512 bytes at row {j}"
            );
            if fields.len() <= width {
                fields.push(c);
                cells.push(Span {
                    start: local as u32,
                    end: (local + c.len()) as u32,
                });
            }
            local += c.len() + 1;
        }
        // Preserve at most the declared width and one excess token. The full
        // physical range is always retained, including for an over-wide row.
        sheet.lines.push(Locator {
            line: Span {
                start: start as u32,
                end: (start + s.len()) as u32,
            },
            cells,
        });
        if sheet.unbound.is_some() {
            sheet.counts.rejected += 1;
            sheet
                .diagnostics
                .push(Diagnostic::new(ordinal, 0, "syntax"));
            continue;
        }
        match decode_row(role, &fields) {
            Err((reason, key)) => {
                sheet.counts.rejected += 1;
                sheet
                    .diagnostics
                    .push(Diagnostic::new(ordinal, key, reason));
            }
            Ok((time, fact)) => {
                if !seen.insert((time, fact.clone())) {
                    sheet.counts.duplicates += 1;
                    sheet
                        .diagnostics
                        .push(Diagnostic::new(ordinal, 0, "duplicate"));
                    continue;
                }
                if matches!(fact, Fact::Frontend { bound: false, .. }) {
                    sheet
                        .diagnostics
                        .push(Diagnostic::new(ordinal, 11, "unbound"));
                }
                sheet.counts.admitted += 1;
                sheet.rows.push(Row {
                    ordinal,
                    time,
                    fact,
                });
            }
        }
    }
    drop(seen);
    sheet.counts.distinct = sheet
        .rows
        .iter()
        .map(|r| r.fact.subject())
        .collect::<BTreeSet<_>>()
        .len() as u32;
    Ok(sheet)
}

#[test]
fn disordered_full_sheet_retains_typed_variants_and_every_locator() {
    use Role::W1;
    let name = "m".repeat(224);
    let mut text = format!("{}\r\n", W1.header());
    for physical in 0..MAX_ROWS {
        let i = (physical * 40_507 + 257) % MAX_ROWS;
        let m = i % 10_000;
        let workload = (i / 10_000) % 2;
        let hour = 8 + i / 20_000;
        writeln!(
            text,
            "ADC1,P,Shop,{name}{m:05},i,W{workload},{hour:02}:00:00,{hour:02}:30:00\r"
        )
        .unwrap();
    }
    let verified = equivalent(W1, text.as_bytes(), 0).unwrap();
    assert_eq!(
        verified.counts.list(),
        [100_000, 0, 0, 0, 0, 100_000, 10_000]
    );
    for (position, row) in verified.rows.iter().enumerate() {
        assert_eq!(row.ordinal as usize, position + 1);
    }
    let source = Sources::from([(W1, text.into_bytes())]);
    reason::check_receipt(&source, &Inputs::from([(W1, verified)])).unwrap();
}

#[test]
fn disordered_repeated_unbound_rows_avoid_extra_diagnostics_and_keep_the_first() {
    let mut text = format!("{}\n", Role::O1.header());
    let row = observation("same").replace("ADC1,P,L", "?,?,?");
    for _ in 0..MAX_ROWS {
        writeln!(text, "{row}").unwrap();
    }
    let verified = equivalent(Role::O1, text.as_bytes(), 0).unwrap();
    assert_eq!(verified.counts.list(), [100_000, 0, 0, 0, 99_999, 1, 1]);
    assert_eq!(verified.rows[0].ordinal, 1);
    assert_eq!(verified.diagnostics.len(), MAX_ROWS);
    assert_eq!(verified.diagnostics[0], Diagnostic::new(1, 11, "unbound"));
    assert_eq!(
        verified.diagnostics[MAX_ROWS - 1],
        Diagnostic::new(MAX_ROWS as u32, 0, "duplicate")
    );
}

#[test]
fn owned_orders_reply_matches_the_original_wire_bytes_and_repeated_use() {
    fn same(mut wire: Vec<u8>) -> Vec<u8> {
        let reference = postcard::to_allocvec(&WorkerReply {
            protocol: PROTOCOL.into(),
            result: read(&wire).map_err(|e| e.to_string()),
        })
        .unwrap();
        let actual = encode_orders(&mut wire).unwrap();
        assert!(actual == reference, "binary reply differs from original");
        actual
    }
    // A large reply, an error and a reply larger than the reservation must
    // all remain independent of that scratch buffer's previous contents.
    let large = same(frame(&exercise::example(exercise::F25).unwrap()).unwrap());
    let hash = digest(&large);
    assert_eq!(large.len(), 30_637_601);
    same(Vec::new());
    let empty_lines = format!("{}\n{}", Role::W1.header(), "\n".repeat(20_000));
    let many = frame(&Sources::from([(Role::W1, empty_lines.into_bytes())])).unwrap();
    let size = many.len();
    assert!(same(many).len() > size * 2);
    same(frame(&exercise::example(1).unwrap()).unwrap());
    assert_eq!(digest(&large), hash);
}

#[test]
fn plain_scan_matches_scalar_splitting_at_every_lane_and_tail() {
    fn compare(bytes: &[u8]) {
        let line = std::str::from_utf8(bytes).unwrap();
        let expected: Vec<_> = line.split(',').collect();
        let eligible = expected.iter().all(|s| {
            !s.is_empty()
                && s.len() <= MAX_CELL
                && s.bytes()
                    .all(|b| b.is_ascii_graphic() && !matches!(b, b'"' | b'?'))
        });
        let mut actual = vec!["discard"];
        let scanned = scan::plain(line, expected.len(), &mut actual);
        assert_eq!(scanned, eligible, "{bytes:?}");
        if scanned {
            assert_eq!(actual, expected);
        }
        assert!(!scan::plain(line, expected.len() + 1, &mut actual));
        assert!(!scan::plain(line, expected.len() - 1, &mut actual));
    }

    // Include borrow propagation, adjacent delimiters, repeated punctuation,
    // an unaligned trailing partial word, and every possible ASCII byte.
    for index in 0..22 {
        for first in 0..=127 {
            for second in [0, 32, 33, 34, 35, 44, 45, 63, 64, 126, 127] {
                let mut bytes = [b'!'; 23];
                bytes[index] = first;
                bytes[index + 1] = second;
                compare(&bytes);
            }
        }
    }
    compare(b"");
    for length in [1, 7, 8, 9, MAX_CELL - 1, MAX_CELL, MAX_CELL + 1] {
        compare(format!("a,{},z", "v".repeat(length)).as_bytes());
    }
}

#[test]
fn observation_fast_values_require_canonical_tokens_and_match_the_original_validator() {
    let ordinary = observation("evt-7/~#");
    let mut fields = Vec::new();
    let width = Role::O1.header().split(',').count();
    assert!(scan::plain(&ordinary, width, &mut fields));
    let fast = scan::observation(&fields).expect("canonical observation takes the typed path");
    assert_eq!(
        typed_row(Role::O1, &fields, fast),
        decode_row(Role::O1, &fields)
    );

    let mut rows = Vec::new();
    for ip in [
        "0.0.0.0",
        "255.255.255.255",
        "1.2.3.256",
        "1.2.3.00",
        "01.2.3.4",
        "1.2.003.4",
        "1.2.3.+1",
        "1.2.3.-0",
        "1..3.4",
        "1.2.3",
        "1.2.3.4.",
        "1.2.3.4.5",
    ] {
        rows.push(ordinary.replace("203.0.113.5", ip));
        rows.push(ordinary.replace("192.0.2.55", ip));
    }
    for port in [
        "1", "65535", "0", "01", "65536", "99999", "100000", "+1", "-1", "+0", "", "0x10",
    ] {
        rows.push(ordinary.replace("3100", port));
        rows.push(ordinary.replace("8443", port));
    }
    for time in [
        "09:00:00", "08:59:60", "08:60:00", "9:00:00", "09:00:0x", "09.00.00", "24:00:00",
    ] {
        rows.push(ordinary.replace("09:00:00", time));
    }
    rows.push(ordinary.replace("ADC1,P,L", "?,?,?"));
    rows.push(ordinary.replace("ADC1,P,L", "?,P,?"));
    rows.push(ordinary.replace("evt-7", "?"));
    rows.push(ordinary.replace("3100", "65536").replace("8443", "+1"));
    rows.push(
        ordinary
            .replace("09:00:00", "24:60:60")
            .replace("3100", "00"),
    );
    let refs = rows.iter().map(String::as_str).collect::<Vec<_>>();
    for eol in ["\n", "\r\n"] {
        checked(Role::O1, &refs, eol);
    }
}

#[test]
fn every_ascii_substitution_keeps_ordered_receipts_and_wire_bytes() {
    let role = Role::O1;
    let ordinary = observation("long-evt-1234567890");
    let mut data = format!("{}\n", role.header()).into_bytes();
    for at in 0..ordinary.len() {
        for byte in 0..=127 {
            // Physical newline/error precedence is tested separately.
            if matches!(byte, b'\n' | b'\r') {
                continue;
            }
            let start = data.len();
            data.extend_from_slice(ordinary.as_bytes());
            data[start + at] = byte;
            data.push(b'\n');
        }
    }
    let actual = equivalent(role, &data, 0).unwrap();
    let expected = r4_decode(role, &data, &mut 0).unwrap();
    assert!(
        postcard::to_allocvec(&actual).unwrap() == postcard::to_allocvec(&expected).unwrap(),
        "serialized sheet changed"
    );
    let files = Sources::from([(role, data)]);
    reason::check_receipt(&files, &Inputs::from([(role, actual)])).unwrap();
}

#[test]
fn original_and_staged_bindings_agree_and_reject_bad_identity() {
    let all = exercise::example(1).unwrap();
    for mask in 1..64u8 {
        let files: Sources = all
            .iter()
            .filter(|(r, _)| mask & (1u8 << **r as u8) != 0)
            .map(|(&r, v)| (r, v.clone()))
            .collect();
        let packet = frame(&files).unwrap();
        let mut table = framing::bind_staged(&packet);
        let native = read(&packet).unwrap();
        let staged = read_frame(&packet, Some(&table)).unwrap();
        assert_eq!(native, staged);
        reason::check_receipt(&files, &staged).unwrap();
        let mut stale = packet.clone();
        // Even a structurally intact header with a stale digest must be
        // independently reconciled with the original bytes in the parent.
        let first = *files.keys().next().unwrap();
        let mut other = files.clone();
        other.get_mut(&first).unwrap().push(b'\n');
        let mismatch = framing::bind_staged(&frame(&other).unwrap());
        assert!(read_frame(&packet, Some(&mismatch)).is_err());
        let mut substituted = files.clone();
        substituted.get_mut(&first).unwrap()[0] = b'#';
        let other_table = framing::bind_staged(&frame(&substituted).unwrap());
        let answer = read_frame(&packet, Some(&other_table)).unwrap();
        assert!(reason::check_receipt(&files, &answer).is_err());
        table[0] = 0;
        assert!(read_frame(&packet, Some(&table)).is_err());
        stale.push(0);
        assert!(read_frame(&stale, Some(&framing::bind_staged(&stale))).is_err());
    }
}

#[test]
fn earliest_input_error_survives_later_invalid_lengths() {
    let files = Sources::from([
        (Role::D1, b"invalid\r\nbad\n".to_vec()),
        (Role::O1, b"bad".to_vec()),
    ]);
    let pkt = frame(&files).unwrap();
    let mut sample = pkt.clone();
    sample.truncate(pkt.len() - 5);
    let err = read_frame(&sample, Some(&framing::bind_staged(&sample)))
        .unwrap_err()
        .to_string();
    assert!(err.contains("mixed line endings"), "{err}");
    for end in 0..=pkt.len() {
        let data = &pkt[..end];
        let native = read(data).unwrap_err().to_string();
        let staged = read_frame(data, Some(&framing::bind_staged(data)))
            .unwrap_err()
            .to_string();
        assert_eq!(native, staged, "end {end}");
    }
}
