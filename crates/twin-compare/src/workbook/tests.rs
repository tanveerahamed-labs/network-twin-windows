use super::{sheet::Kind, *};

fn strings<const N: usize>(values: [&str; N]) -> Vec<String> {
    values.into_iter().map(str::to_owned).collect()
}

fn fixture() -> Workbook {
    let mut sockets = Table {
        columns: strings(["Socket", "Observation state", "Label", "Colour"]),
        rows: Vec::new(),
    };
    for i in 1..=144 {
        let state = match i {
            1 => "Verified empty",
            2 => "Unobserved",
            3 => "Occupied",
            _ => "Unknown",
        };
        sockets.rows.push(vec![
            format!("01/{i:03}"),
            state.into(),
            format!("Jack {i}"),
            "#003366".into(),
        ]);
    }
    let observations = Table {
        columns: strings(["Socket", "Endpoint", "Address state", "Address"]),
        rows: vec![
            strings(["01/003", "phone-01", "Observed", "192.0.2.9"]),
            strings(["01/003", "station-01", "Unknown", ""]),
        ],
    };
    Workbook {
        sockets,
        observations,
    }
}

#[test]
fn exact_144_socket_and_child_rows_with_explicit_states() {
    let expected = fixture();
    let bytes = write(&expected).unwrap();
    assert_eq!(bytes, write(&expected).unwrap());
    let actual = read(&bytes).unwrap();
    assert_eq!(actual.sockets.rows.len(), 144);
    assert_eq!(
        actual
            .sockets
            .rows
            .iter()
            .map(|r| &r[0])
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        144
    );
    assert_eq!(actual.observations.rows.len(), 2);
    assert_eq!(actual, expected);

    let mut swapped = expected.clone();
    swapped.sockets.rows[0][0] = "01/999".into();
    let edited = read(&write(&swapped).unwrap()).unwrap();
    assert_eq!(edited.sockets.rows.len(), expected.sockets.rows.len());
    assert_ne!(edited, expected);
}

#[test]
fn text_identifier_0012_survives_and_numeric_12_is_not_an_equivalent_cell() {
    let mut book = fixture();
    book.sockets.rows[0][0] = "0012".into();
    let original = read(&write(&book).unwrap()).unwrap();
    assert_eq!(original.sockets.rows[0][0], "0012");
    let xml = sheet::encode(&original.sockets, Kind::Sockets).unwrap();
    let changed = xml.replacen(
        r#"<c r="A2" s="5" t="inlineStr"><is><t xml:space="preserve">0012</t></is></c>"#,
        r#"<c r="A2" s="5" t="n"><v>12</v></c>"#,
        1,
    );
    assert_ne!(changed, xml);
    assert!(sheet::decode(changed.as_bytes(), Kind::Sockets).is_err());
    book.sockets.rows[0][0] = "12".into();
    let edited = read(&write(&book).unwrap()).unwrap();
    let check = crate::handoff::reconcile(&original, &edited);
    assert!(!check.matches && check.proposal_only && !check.transferred_authority);
    assert_eq!(check.changed_cells, 1);
}

#[test]
fn inert_inline_strings_and_literal_excel_escapes() {
    let mut data = fixture();
    data.sockets.columns = strings(["=header", "Colour", "Address", "<Label>"]);
    data.sockets.rows = vec![
        strings(["=2+3", "+001", "-10E5", "@SUM(A1:A2)"]),
        strings([
            "  leading & trailing  ",
            "\"'<>&",
            "\t=1\r\n +2\r",
            "🧭 漢字 Ελληνικά",
        ]),
        strings(["001234567890123456789", "2027-08-03", "1/2", ""]),
        strings(["_x000D_x0020_", "á_x0041_é", "_Xabab_", "_x005F__x0042_"]),
        strings([
            "</t></is><f>1+1</f>",
            "&lt;",
            "'=AB1",
            "https://example.invalid/",
        ]),
    ];
    let xml = sheet::encode(&data.sockets, Kind::Sockets).unwrap();
    assert!(!xml.contains("<f>"));
    assert!(!xml.contains("<hyperlink"));
    assert!(!xml.contains("_x0041_"));
    assert_eq!(xml.matches("t=\"inlineStr\"").count(), 24);
    assert!(
        xml::reader::EventReader::from_str(&xml)
            .into_iter()
            .all(|e| e.is_ok())
    );
    assert_eq!(read(&write(&data).unwrap()).unwrap(), data);
}

#[test]
fn header_only_columns_and_limits_round_trip() {
    let blank = Table {
        columns: vec!["Text".into()],
        rows: Vec::new(),
    };
    let mut data = Workbook {
        sockets: blank.clone(),
        observations: blank.clone(),
    };
    assert_eq!(read(&write(&data).unwrap()).unwrap(), data);
    data.sockets.rows = vec![vec!["".into()]; MAX_ROWS];
    data.observations.columns = (1..=MAX_COLUMNS).map(|n| format!("Label {n}")).collect();
    data.observations
        .rows
        .push(data.observations.columns.clone());
    let xml = sheet::encode(&data.observations, Kind::Observations).unwrap();
    assert!(xml.contains("ref=\"A1:BL2\""));
    assert!(xml.contains("r=\"AA2\""));
    assert!(xml.contains("r=\"AZ2\""));
    assert!(xml.contains("r=\"BA2\""));
    assert_eq!(read(&write(&data).unwrap()).unwrap(), data);
    data.sockets.rows.push(vec!["".into()]);
    assert!(write(&data).is_err());
    data.sockets = blank;
    data.observations.columns.push("Extra".into());
    data.observations.rows.clear();
    assert!(write(&data).is_err());
}

#[test]
fn reject_ambiguous_or_unrepresentable_tables() {
    let mut data = fixture();
    for columns in [vec![], strings(["Name", "Name"]), strings([" "])] {
        data.sockets = Table {
            columns,
            rows: Vec::new(),
        };
        assert!(write(&data).is_err());
    }
    data.sockets.columns = strings(["Name"]);
    for row in [
        vec![],
        strings(["a", ""]),
        strings(["NUL\0"]),
        strings(["\u{ffff}"]),
        strings(["\u{b}"]),
    ] {
        data.sockets.rows = vec![row];
        assert!(write(&data).is_err());
    }
    let mut value = "😃".repeat(MAX_CELL_UNITS / 2);
    value.push('z');
    data.sockets.rows = vec![vec![value]];
    assert_eq!(read(&write(&data).unwrap()).unwrap(), data);
    data.sockets.rows[0][0].push('x');
    assert!(write(&data).is_err());
}

#[test]
fn enforce_file_json_and_xml_budgets_independently() {
    assert!(read(&vec![0; MAX_FILE_BYTES + 1]).is_err());
    let mut data = fixture();
    data.sockets.columns = strings(["Text"]);
    data.sockets.rows = vec![vec!["\t".repeat(1024)]; 2048];
    let json_err = write(&data).unwrap_err().to_string();
    assert!(json_err.contains("Normalized workbook"), "{json_err}");
    data.sockets.rows = vec![vec!["&".repeat(1024)]; 1800];
    let xml_err = write(&data).unwrap_err().to_string();
    assert!(xml_err.contains("Worksheet XML"), "{xml_err}");
}

#[test]
fn reject_noncanonical_text_and_structures() {
    let data = fixture();
    let original = sheet::encode(&data.sockets, Kind::Sockets).unwrap();
    for (from, to) in [
        ("Socket", "<f>2+2</f>"),
        ("Socket", "<![CDATA[Socket]]>"),
        ("Socket", "&other;"),
        ("Socket", "&#83;ocket"),
        ("<worksheet ", "<!DOCTYPE worksheet><worksheet "),
        ("<row r=", "<row hidden=\"1\" r="),
        ("r=\"B1\"", "r=\"A1\""),
        ("t=\"inlineStr\"", "t=\"n\""),
        ("<autoFilter", "<hyperlinks/><autoFilter"),
        ("<sheetData>", "<sheetData><row></row>"),
        ("</worksheet>", "</worksheet><!--unexpected-->"),
        ("</is></c>", "</is><f>2+2</f></c>"),
    ] {
        let modified = original.replacen(from, to, 1);
        assert_ne!(modified, original);
        assert!(
            sheet::decode(modified.as_bytes(), Kind::Sockets).is_err(),
            "Unexpectedly accepted {to}"
        );
    }
    assert!(sheet::decode(original.as_bytes(), Kind::Observations).is_err());
    assert!(sheet::decode(&[0xff], Kind::Sockets).is_err());
}

#[test]
fn reject_noncanonical_zip_headers_sizes_checksums_and_trailing_parts() {
    let valid = write(&fixture()).unwrap();
    for n in [0, 1, 29, 30, 31, 512, valid.len() / 2, valid.len() - 1] {
        assert!(read(&valid[..n]).is_err());
    }
    for i in [
        0,
        6,
        8,
        14,
        18,
        22,
        26,
        28,
        30,
        75,
        valid.len() - 25,
        valid.len() - 1,
    ] {
        let mut modified = valid.clone();
        modified[i] ^= 1;
        assert!(read(&modified).is_err(), "Accepted modified byte {i}");
    }
    for i in [18, 22] {
        let mut modified = valid.clone();
        modified[i..i + 4].fill(255);
        assert!(read(&modified).is_err());
    }
    let mut extra = valid;
    extra.extend(b"PK\x03\x04");
    assert!(read(&extra).is_err());
}
