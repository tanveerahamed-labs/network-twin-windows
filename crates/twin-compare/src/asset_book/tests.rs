use super::{package::*, *};

fn rewrite(case: &str, part: &str, before: &str, after: &str) -> Vec<u8> {
    let (_, bytes) = example(case).unwrap();
    let mut parts = unpack(&bytes).unwrap();
    let old = std::str::from_utf8(&parts[part]).unwrap();
    let new = old.replacen(before, after, 1);
    assert_ne!(old, new, "counterexample did not change its source");
    *parts.get_mut(part).unwrap() = new.into_bytes();
    let entries: Vec<_> = parts
        .iter()
        .map(|(&k, v)| (k, std::str::from_utf8(v).unwrap()))
        .collect();
    pack(&entries).unwrap()
}

fn run(case: &str) -> (Input, Workbook, Report) {
    let (input, bytes) = example(case).unwrap();
    let book = read(&bytes).unwrap();
    let report = evaluate(&input, &book).unwrap();
    assert_eq!(report.source_sha256, hex::encode(Sha256::digest(&bytes)));
    (input, book, report)
}

#[test]
fn blank_site_keeps_both_ids_and_only_adding_b_selects_device_b() {
    let (mut inventory, blank, report) = run("site-blank");
    let (same, b, scoped) = run("site-b");
    assert_eq!(inventory, same);
    assert_eq!(blank.rows[0].name, b.rows[0].name);
    assert_eq!(blank.rows[0].asset_id, b.rows[0].asset_id);
    assert_ne!(report.source_sha256, scoped.source_sha256);
    assert_eq!(report.inventory_sha256, scoped.inventory_sha256);
    let row = &report.rows[0];
    assert_eq!(row.row, 2);
    assert_eq!(row.site.stored_type, StoredType::Missing);
    assert_eq!(row.verdict, Verdict::Ambiguous);
    assert_eq!(row.candidate_ids, ["device-a", "device-b"]);
    assert!(row.matched_id.is_none() && row.unknown.is_some());
    assert_eq!(scoped.rows[0].site.data, "B");
    assert_eq!(scoped.rows[0].verdict, Verdict::Exact);
    assert_eq!(scoped.rows[0].matched_id.as_deref(), Some("device-b"));
    inventory.devices.reverse();
    assert_eq!(evaluate(&inventory, &blank).unwrap(), report);
    inventory.devices[0].id = "device-a".into();
    assert!(evaluate(&inventory, &blank).is_err());
}

#[test]
fn same_display_does_not_identify_either_textual_asset() {
    let (input, _, padded) = run("asset-text-0012");
    let (same, mut book, numeric) = run("asset-number-0012");
    let (_, _, plain) = run("asset-text-12");
    assert_eq!(input, same);
    let text = &padded.rows[0];
    let number = &numeric.rows[0];
    assert_eq!(text.asset_id.stored_type, StoredType::Text);
    assert_eq!(text.asset_id.data, "0012");
    assert_eq!(text.asset_id.displayed, number.asset_id.displayed);
    assert_eq!(text.matched_id.as_deref(), Some("device-a"));
    assert_eq!(plain.rows[0].matched_id.as_deref(), Some("device-b"));
    assert_eq!(number.asset_id.stored_type, StoredType::Number);
    assert_eq!(number.asset_id.data, "12");
    assert_eq!(number.asset_id.number_format, "0000");
    assert_eq!(number.asset_id.displayed, "0012");
    assert_eq!(number.verdict, Verdict::Withheld);
    assert!(
        number.unknown.is_some() && number.matched_id.is_none() && number.candidate_ids.is_empty()
    );
    assert!(numeric.policy.contains("No numeric conversion"));
    book.rows[0].asset_id.displayed = "12".into();
    assert!(evaluate(&same, &book).is_err());
}

#[test]
fn no_fallback_from_conflicting_keys_duplicate_assets_or_changed_case() {
    let (mut input, book, _) = run("asset-text-0012");
    input.devices[1].asset_id = "0012".into();
    assert_eq!(
        evaluate(&input, &book).unwrap().rows[0].verdict,
        Verdict::Ambiguous
    );
    let (input, _) = example("site-b").unwrap();
    for (before, after, expected) in [
        ("edge-01", "Edge-01", Verdict::NoMatch),
        (
            "</row></sheetData>",
            r#"<c r="C2" t="inlineStr"><is><t>0012</t></is></c></row></sheetData>"#,
            Verdict::NoMatch,
        ),
        (
            "</row></sheetData>",
            r#"<c r="C2"><v>12</v></c></row></sheetData>"#,
            Verdict::Withheld,
        ),
        ("<is><t>B</t></is>", "", Verdict::Ambiguous),
    ] {
        let bytes = rewrite("site-b", SHEET, before, after);
        let row = &evaluate(&input, &read(&bytes).unwrap()).unwrap().rows[0];
        assert_eq!(row.verdict, expected);
        assert!(row.matched_id.is_none());
        if expected == Verdict::Ambiguous {
            assert_eq!(row.site.stored_type, StoredType::Blank);
        }
    }
}

#[test]
fn numeric_zero_needs_a_visible_zero_view() {
    // Independent worksheet emitted by openpyxl 3.1.5 for Assets, the three
    // headers and C2 = 0 (General). Only showZeros changes across these cases.
    const ZERO: &str = concat!(
        r#"<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">"#,
        r#"<sheetPr><outlinePr summaryBelow="1" summaryRight="1"/><pageSetUpPr/></sheetPr><dimension ref="A1:C2"/>"#,
        r#"<sheetViews><sheetView showZeros="0" workbookViewId="0"><selection activeCell="A1" sqref="A1"/></sheetView></sheetViews>"#,
        r#"<sheetFormatPr baseColWidth="8" defaultRowHeight="15"/><sheetData><row r="1">"#,
        r#"<c r="A1" t="inlineStr"><is><t>name</t></is></c><c r="B1" t="inlineStr"><is><t>site</t></is></c>"#,
        r#"<c r="C1" t="inlineStr"><is><t>asset_id</t></is></c></row><row r="2"><c r="C2" t="n"><v>0</v></c></row></sheetData>"#,
        r#"<pageMargins left="0.75" right="0.75" top="1" bottom="1" header="0.5" footer="0.5"/></worksheet>"#
    );
    let (input, bytes) = example("site-blank").unwrap();
    let base = unpack(&bytes).unwrap();
    let original = std::str::from_utf8(&base[SHEET]).unwrap();
    let with_view = |flag: &str| {
        let sheet = ZERO.replace(r#"showZeros="0" "#, flag);
        rewrite("site-blank", SHEET, original, &sheet)
    };
    for hidden in [r#"showZeros="0" "#, r#"showZeros="false" "#] {
        let error = read(&with_view(hidden)).unwrap_err();
        assert!(error.to_string().contains("showZeros"));
    }
    for visible in ["", r#"showZeros="1" "#, r#"showZeros="true" "#] {
        let book = read(&with_view(visible)).unwrap();
        let cell = &book.rows[0].asset_id;
        assert_eq!(cell.stored_type, StoredType::Number);
        assert_eq!(cell.number_format, "General");
        assert_eq!(cell.data, "0");
        assert_eq!(cell.displayed, "0");
        assert_eq!(
            evaluate(&input, &book).unwrap().rows[0].verdict,
            Verdict::Withheld
        );
    }
}

#[test]
fn refuse_active_content_wrong_sheet_and_misleading_xml() {
    for (part, before, after) in [
        (SHEET, "<v>12</v>", "<f>6+6</f><v>12</v>"),
        (SHEET, "<v>12</v>", "<v>0012.0</v>"),
        (SHEET, "<v>12</v>", "<v>12</v><v>13</v>"),
        (SHEET, "<worksheet", "<!DOCTYPE worksheet><worksheet"),
        (SHEET, "<sheetData>", "<mergeCells/><sheetData>"),
        (
            SHEET,
            "<sheetData>",
            r#"<sheetViews><sheetView/><sheetView showZeros="0"/></sheetViews><sheetData>"#,
        ),
        (
            SHEET,
            "<sheetData>",
            r#"<sheetViews><sheetView showFormulas="1"/></sheetViews><sheetData>"#,
        ),
        (
            SHEET,
            "<sheetData>",
            r#"<sheetFormatPr zeroHeight="1"/><sheetData>"#,
        ),
        (
            BOOK,
            "<sheets>",
            r#"<bookViews><workbookView visibility="hidden"/></bookViews><sheets>"#,
        ),
        (SHEET, "asset_id", "asset_Id"),
        (SHEET, "C2", "B2"),
        (SHEET, "C2", "C3"),
        (SHEET, "C1", "B1"),
        (SHEET, r#"t="n""#, r#"t="s""#),
        (SHEET, r#"s="1""#, r#"s="42""#),
        (SHEET, r#"<row r="2""#, r#"<row hidden="1" r="2""#),
        (STYLE, "0000", "00-00"),
        (
            STYLE,
            r#"applyNumberFormat="1""#,
            r#"applyNumberFormat="0""#,
        ),
        (BOOK, "Assets", "Other"),
        (BOOK, "visible", "hidden"),
        (BOOK, "</workbook>", "<externalReferences/></workbook>"),
        (
            RELS,
            "<Relationship Type",
            r#"<Relationship TargetMode="External" Type"#,
        ),
        (RELS, "styles.xml", "../other.xml"),
        (TYPES, "sheet.main", "sheet.macroEnabled.main"),
    ] {
        let bytes = rewrite("asset-number-0012", part, before, after);
        assert!(read(&bytes).is_err(), "{part} accepted {after}");
    }
    let wrong = rewrite("site-blank", SHEET, "edge-01", "_x0031_");
    assert!(read(&wrong).is_err());
}

#[test]
fn refuse_inconsistent_zip_or_oversize_expansion() {
    let (_, bytes) = example("site-blank").unwrap();
    for length in [0, 21, 22, bytes.len() - 1] {
        assert!(read(&bytes[..length]).is_err());
    }
    let mut corrupt = bytes.clone();
    let start = bytes.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    corrupt[14] ^= 1;
    corrupt[start + 16] ^= 1;
    assert!(read(&corrupt).is_err());
    let mut appended = bytes;
    appended.push(0);
    assert!(read(&appended).is_err());
    let oversized = rewrite("site-blank", SHEET, "edge-01", &"a".repeat(256 * 1024));
    assert!(read(&oversized).is_err());
}

#[test]
fn optional_properties_and_sparse_inline_rows_in_one_document() {
    // Exercise the nine-part shape with minimal passive properties. Cell and
    // style conventions follow openpyxl 3.1.5. This is a synthetic fixture.
    let (input, bytes) = example("site-blank").unwrap();
    let base = unpack(&bytes).unwrap();
    let part = |name: &str| std::str::from_utf8(&base[name]).unwrap();
    let style = part(STYLE).replace(
        r#"applyNumberFormat="1""#,
        r#"pivotButton="0" quotePrefix="0""#,
    );
    let sheet = part(SHEET).replace("</sheetData>",r#"
        <row r="3"><c r="A3" t="inlineStr"><is><t>edge-01</t></is></c><c r="B3" t="inlineStr"><is><t>B</t></is></c></row>
        <row r="4"><c r="C4" t="inlineStr"><is><t>0012</t></is></c></row>
        <row r="5"><c r="C5" s="1" t="n"><v>12</v></c></row>
        <row r="6"><c r="C6" t="inlineStr"><is><t>12</t></is></c></row>
        </sheetData>"#);
    let metadata = profile::metadata(true);
    let mut parts: Vec<_> = metadata.iter().map(|(k, v)| (*k, v.as_str())).collect();
    parts.extend([
        (BOOK,part(BOOK)),(STYLE,style.as_str()),(SHEET,sheet.as_str()),
        (CORE,r#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties"><dc:creator xmlns:dc="http://purl.org/dc/elements/1.1/">Synthetic</dc:creator></cp:coreProperties>"#),
        (APP,r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Application>Example</Application></Properties>"#),
        (THEME,r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Office Theme"/>"#),
    ]);
    let book = read(&pack(&parts).unwrap()).unwrap();
    let report = evaluate(&input, &book).unwrap();
    assert_eq!(report.rows.len(), 5);
    for (row, name) in report.rows.iter().zip(CASES) {
        let expected = run(name).2;
        assert_eq!(row.verdict, expected.rows[0].verdict);
        assert_eq!(row.matched_id, expected.rows[0].matched_id);
        assert_eq!(row.candidate_ids, expected.rows[0].candidate_ids);
    }
}

#[test]
fn exact_row_limit_and_roundtrip_examples() {
    let mut rows = String::new();
    for i in 3..=MAX_ROWS + 2 {
        rows.push_str(&format!(
            r#"<row r="{i}"><c r="C{i}" t="inlineStr"><is><t>12</t></is></c></row>"#
        ));
        if i > MAX_ROWS {
            let bytes = rewrite(
                "site-blank",
                SHEET,
                "</sheetData>",
                &format!("{rows}</sheetData>"),
            );
            if i == MAX_ROWS + 1 {
                let book = read(&bytes).unwrap();
                assert_eq!(book.rows.len(), MAX_ROWS);
                assert_eq!(book.rows.last().unwrap().row, i as u32);
            } else {
                assert!(read(&bytes).is_err());
            }
        }
    }
    for name in CASES {
        let (_, bytes) = example(name).unwrap();
        assert_eq!(bytes, example(name).unwrap().1);
        assert!(crate::workbook::read(&bytes).is_err());
        let (_, _, report) = run(name);
        let json = serde_json::to_vec(&report).unwrap();
        assert_eq!(serde_json::from_slice::<Report>(&json).unwrap(), report);
    }
}
