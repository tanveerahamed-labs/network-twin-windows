//! A six-part export or the same profile with the three passive parts normally
//! supplied by openpyxl. Relationship IDs and targets are fixed in both cases.
use super::{
    Cell, Device, Input, MAX_ROWS, Row, StoredType,
    package::*,
    xml::{MAIN, Node, RID, parse},
};
use anyhow::{Context, Result, bail, ensure};
use std::collections::BTreeMap;

pub const CASES: &[&str] = &[
    "site-blank",
    "site-b",
    "asset-text-0012",
    "asset-number-0012",
    "asset-text-12",
];

const CONTENT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const HEADER: &str = r#"<row r="1"><c r="A1" t="inlineStr"><is><t>name</t></is></c><c r="B1" t="inlineStr"><is><t>site</t></is></c><c r="C1" t="inlineStr"><is><t>asset_id</t></is></c></row>"#;
const STYLES: &str = r#"<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<numFmts count="1"><numFmt numFmtId="164" formatCode="0000"/></numFmts>
<fonts count="1"><font><name val="Calibri"/><sz val="11"/></font></fonts>
<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="2"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/><xf numFmtId="164" fontId="0" fillId="0" borderId="0" xfId="0" applyNumberFormat="1"/></cellXfs>
<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>
</styleSheet>"#;

pub(super) fn metadata(properties: bool) -> [(&'static str, String); 3] {
    let mut types = format!(
        r#"<Types xmlns="{CONTENT}"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#
    );
    let mut root = format!(
        r#"<Relationships xmlns="{REL}"><Relationship Type="{RID}/officeDocument" Target="{BOOK}" Id="rId1"/>"#
    );
    let mut rels = format!(
        r#"<Relationships xmlns="{REL}"><Relationship Type="{RID}/worksheet" Target="/{SHEET}" Id="rId1"/><Relationship Type="{RID}/styles" Target="styles.xml" Id="rId2"/>"#
    );
    let mut part = |name: &str, kind: &str| {
        types.push_str(&format!(r#"<Override PartName="/{name}" ContentType="application/vnd.openxmlformats-{kind}+xml"/>"#))
    };
    part(STYLE, "officedocument.spreadsheetml.styles");
    if properties {
        part(THEME, "officedocument.theme");
        part(CORE, "package.core-properties");
        part(APP, "officedocument.extended-properties");
        root.push_str(&format!(r#"<Relationship Type="{REL}/metadata/core-properties" Target="{CORE}" Id="rId2"/><Relationship Type="{RID}/extended-properties" Target="{APP}" Id="rId3"/>"#));
        rels.push_str(&format!(
            r#"<Relationship Type="{RID}/theme" Target="theme/theme1.xml" Id="rId3"/>"#
        ));
    }
    part(SHEET, "officedocument.spreadsheetml.worksheet");
    part(BOOK, "officedocument.spreadsheetml.sheet.main");
    [
        (TYPES, types + "</Types>"),
        (ROOT, root + "</Relationships>"),
        (RELS, rels + "</Relationships>"),
    ]
}

pub fn example(name: &str) -> Result<(Input, Vec<u8>)> {
    let device = |id: &str, site: &str, asset: &str| Device {
        id: id.into(),
        name: "edge-01".into(),
        site: site.into(),
        asset_id: asset.into(),
    };
    let input = Input {
        devices: vec![
            device("device-a", "A", "0012"),
            device("device-b", "B", "12"),
        ],
    };
    // Both zero-padded examples use exactly the same style. Only the stored
    // representation changes. User input is never inserted into XML.
    let cells = match name {
        "site-blank" => r#"<c r="A2" t="inlineStr"><is><t>edge-01</t></is></c>"#,
        "site-b" => {
            r#"<c r="A2" t="inlineStr"><is><t>edge-01</t></is></c><c r="B2" t="inlineStr"><is><t>B</t></is></c>"#
        }
        "asset-text-0012" => r#"<c r="C2" s="1" t="inlineStr"><is><t>0012</t></is></c>"#,
        "asset-number-0012" => r#"<c r="C2" s="1" t="n"><v>12</v></c>"#,
        "asset-text-12" => r#"<c r="C2" s="1" t="inlineStr"><is><t>12</t></is></c>"#,
        _ => bail!("unknown asset lookup example"),
    };
    let workbook = format!(
        r#"<workbook xmlns="{MAIN}" xmlns:r="{RID}"><sheets><sheet name="Assets" sheetId="1" state="visible" r:id="rId1"/></sheets></workbook>"#
    );
    let sheet = format!(
        r#"<worksheet xmlns="{MAIN}"><sheetData>{HEADER}<row r="2">{cells}</row></sheetData></worksheet>"#
    );
    let metadata = metadata(false);
    let mut parts: Vec<_> = metadata.iter().map(|(k, v)| (*k, v.as_str())).collect();
    parts.extend([
        (BOOK, workbook.as_str()),
        (STYLE, STYLES),
        (SHEET, sheet.as_str()),
    ]);
    Ok((input, pack(&parts)?))
}

pub(super) fn read(parts: &Parts<'_>) -> Result<Vec<Row>> {
    let load = |part: &str, root: &str, ns: &str| {
        parse(
            parts.get(part).context("missing asset workbook part")?,
            root,
            ns,
        )
    };
    let extras = parts.len() == 9;
    for (name, template) in metadata(extras) {
        let (root, ns) = if name == TYPES {
            ("Types", CONTENT)
        } else {
            ("Relationships", REL)
        };
        ensure!(
            load(name, root, ns)? == parse(template.as_bytes(), root, ns)?,
            "unexpected workbook content types or relationships"
        );
    }
    if extras {
        load(
            CORE,
            "coreProperties",
            "http://schemas.openxmlformats.org/package/2006/metadata/core-properties",
        )?;
        load(
            APP,
            "Properties",
            "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties",
        )?;
        load(
            THEME,
            "theme",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        )?;
    }
    let book = load(BOOK, "workbook", MAIN)?;
    book.elements(&[
        "workbookPr",
        "workbookProtection",
        "bookViews",
        "sheets",
        "definedNames",
        "calcPr",
    ])?;
    let sheets = book.child("sheets")?;
    sheets.elements(&["sheet"])?;
    let sheet = sheets.child("sheet")?;
    sheet.elements(&[])?;
    sheet.attributes(&["name", "sheetId", "state", "r:id"])?;
    ensure!(
        sheet.attr("name")? == "Assets"
            && sheet.attr("sheetId")? == "1"
            && sheet.attr("r:id")? == "rId1"
            && sheet.get("state").unwrap_or("visible") == "visible",
        "expected one visible Assets sheet"
    );
    let formats = formats(&load(STYLE, "styleSheet", MAIN)?)?;
    let worksheet = load(SHEET, "worksheet", MAIN)?;
    worksheet.elements(&[
        "sheetPr",
        "dimension",
        "sheetViews",
        "sheetFormatPr",
        "sheetData",
        "pageMargins",
    ])?;
    check_views(&book, &worksheet)?;
    let data = worksheet.child("sheetData")?;
    data.elements(&["row"])?;
    ensure!(
        (2..=MAX_ROWS + 1).contains(&data.children.len()),
        "expected header and 1-256 data rows"
    );
    let mut rows = Vec::new();
    for (i, row) in data.children.iter().enumerate() {
        let number = i as u32 + 1;
        let [name, site, asset_id] =
            cells(row, number, &formats).with_context(|| format!("Assets row {number}"))?;
        if number == 1 {
            let correct = [&name, &site, &asset_id]
                .into_iter()
                .zip(["name", "site", "asset_id"])
                .all(|(cell, label)| cell.stored_type == StoredType::Text && cell.data == label);
            ensure!(correct, "expected literal name, site, asset_id headers");
        } else {
            let row = Row {
                row: number,
                name,
                site,
                asset_id,
            };
            row.check()?;
            rows.push(row);
        }
    }
    Ok(rows)
}

// Check every supplied view. A hidden zero and an empty source cell have
// different meanings, even when the workbook viewer makes them look alike.
fn check_views(book: &Node, worksheet: &Node) -> Result<()> {
    for views in book.children.iter().filter(|n| n.name == "bookViews") {
        views.elements(&["workbookView"])?;
        for view in &views.children {
            ensure!(
                matches!(view.get("visibility"), None | Some("visible")),
                "Assets requires a visible workbook view"
            );
        }
    }
    for node in &worksheet.children {
        if node.name == "sheetFormatPr" {
            ensure!(
                matches!(node.get("zeroHeight"), None | Some("0" | "false")),
                "Assets does not support hidden default rows"
            );
        }
        if node.name == "sheetViews" {
            node.elements(&["sheetView"])?;
            for view in &node.children {
                ensure!(
                    matches!(view.get("showZeros"), None | Some("1" | "true")),
                    "Assets requires visible zero values. Enable showZeros in every sheet view."
                );
                ensure!(
                    matches!(view.get("showFormulas"), None | Some("0" | "false")),
                    "Assets does not support formula display mode"
                );
            }
        }
    }
    Ok(())
}

fn counted<'a>(parent: &'a Node, group: &str, element: &str) -> Result<&'a [Node]> {
    let list = parent.child(group)?;
    list.elements(&[element])?;
    ensure!(
        list.children.len() <= 16 && list.attr("count")? == list.children.len().to_string(),
        "unsupported style count"
    );
    Ok(&list.children)
}

fn formats(style: &Node) -> Result<Vec<&'static str>> {
    style.elements(&[
        "numFmts",
        "fonts",
        "fills",
        "borders",
        "cellStyleXfs",
        "cellXfs",
        "cellStyles",
        "tableStyles",
        "colors",
    ])?;
    let mut codes = BTreeMap::from([(0u16, "General"), (49, "@")]);
    for fmt in counted(style, "numFmts", "numFmt")? {
        fmt.elements(&[])?;
        let id = fmt.attr("numFmtId")?.parse::<u16>()?;
        ensure!(
            id >= 164 && fmt.attr("formatCode")? == "0000" && codes.insert(id, "0000").is_none(),
            "unknown or duplicate numeric format"
        );
    }
    let base = counted(style, "cellStyleXfs", "xf")?;
    ensure!(
        base.len() == 1 && base[0].attr("numFmtId")? == "0",
        "unsupported style inheritance"
    );
    let mut result = Vec::new();
    for xf in counted(style, "cellXfs", "xf")? {
        xf.elements(&[])?;
        xf.attributes(&[
            "numFmtId",
            "fontId",
            "fillId",
            "borderId",
            "xfId",
            "applyNumberFormat",
            "pivotButton",
            "quotePrefix",
        ])?;
        ensure!(
            xf.get("xfId").unwrap_or("0") == "0"
                && matches!(xf.get("applyNumberFormat"), None | Some("1" | "true")),
            "unsupported inherited number format"
        );
        let id = xf.attr("numFmtId")?.parse::<u16>()?;
        result.push(*codes.get(&id).context("unsupported cell number format")?);
    }
    Ok(result)
}

fn cells(row: &Node, number: u32, formats: &[&str]) -> Result<[Cell; 3]> {
    row.attributes(&["r"])?;
    row.elements(&["c"])?;
    ensure!(
        row.attr("r")? == number.to_string() && row.children.len() <= 3,
        "invalid row or column count"
    );
    let missing = Cell::new(StoredType::Missing, "", "")?;
    let mut result = [missing.clone(), missing.clone(), missing];
    let mut next = 0;
    for cell in &row.children {
        cell.attributes(&["r", "s", "t"])?;
        let address = cell.attr("r")?;
        let index = ['A', 'B', 'C']
            .into_iter()
            .position(|col| address == format!("{col}{number}"))
            .context("invalid cell address")?;
        ensure!(index >= next, "duplicate or unordered cell");
        next = index + 1;
        let style = cell.get("s").unwrap_or("0").parse::<usize>()?;
        let format = *formats.get(style).context("missing cell style")?;
        let (kind, value) = match (cell.get("t").unwrap_or("n"), cell.children.as_slice()) {
            ("inlineStr" | "n", []) => (StoredType::Blank, ""),
            ("inlineStr", [is]) if is.name == "is" => {
                is.attributes(&[])?;
                is.elements(&["t"])?;
                let text = is.child("t")?;
                text.attributes(&["xml:space"])?;
                text.elements(&[])?;
                (StoredType::Text, text.text.as_str())
            }
            ("n", [v]) if v.name == "v" => {
                v.attributes(&[])?;
                v.elements(&[])?;
                (StoredType::Number, v.text.as_str())
            }
            _ => bail!("expected only inline text or integer cells"),
        };
        result[index] = Cell::new(
            if value.is_empty() {
                StoredType::Blank
            } else {
                kind
            },
            value,
            format,
        )?;
    }
    Ok(result)
}
