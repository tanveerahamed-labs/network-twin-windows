//! A closed worksheet grammar. Only inline string payloads are extracted.
//! Re-rendering into a comparator verifies every byte of remaining markup,
//! including coordinates, cell types, filters, style and visibility.

use super::{MAX_CELL_UNITS, MAX_COLUMNS, MAX_ROWS, MAX_SHEET_BYTES, Table, validate_text};
use anyhow::{Context, Result, ensure};
use std::fmt::{self, Write};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Sockets,
    Observations,
}

pub(super) fn encode(table: &Table, kind: Kind) -> Result<String> {
    struct BoundedXml(String);
    impl Write for BoundedXml {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            if s.len() > MAX_SHEET_BYTES - self.0.len() {
                return Err(fmt::Error);
            }
            self.0.push_str(s);
            Ok(())
        }
    }
    let mut xml = BoundedXml(String::new());
    render(&mut xml, table, kind).context("Worksheet XML exceeds 8 MiB")?;
    Ok(xml.0)
}

pub(super) fn decode(raw: &[u8], kind: Kind) -> Result<Table> {
    ensure!(raw.len() <= MAX_SHEET_BYTES, "Worksheet XML exceeds 8 MiB");
    let xml = std::str::from_utf8(raw).context("Expected UTF-8 worksheet")?;
    let (_, body) = xml.split_once("<sheetData>").context("No worksheet data")?;
    let (body, _) = body
        .split_once("</sheetData>")
        .context("Incomplete worksheet")?;
    let mut rows = body.split_terminator("</row>");
    let columns = parse_row(rows.next().context("No header row")?)?;
    ensure!(!columns.is_empty(), "Empty header row");
    let mut table = Table {
        columns,
        rows: Vec::new(),
    };
    for row in rows {
        ensure!(table.rows.len() < MAX_ROWS, "More than 4096 data rows");
        let row = parse_row(row)?;
        ensure!(row.len() == table.columns.len(), "Missing or extra cell");
        table.rows.push(row);
    }
    // Never execute general XML, follow relationships, expand entities or
    // trust the supplied cell addresses. Equality admits only our grammar.
    struct Expected<'a>(&'a str);
    impl Write for Expected<'_> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            self.0 = self.0.strip_prefix(s).ok_or(fmt::Error)?;
            Ok(())
        }
    }
    let mut expected = Expected(xml);
    ensure!(
        render(&mut expected, &table, kind).is_ok() && expected.0.is_empty(),
        "Unsupported worksheet layout or content"
    );
    Ok(table)
}

const TEXT: &str = r#"<t xml:space="preserve">"#;
const END_TEXT: &str = "</t>";

fn parse_row(row: &str) -> Result<Vec<String>> {
    let (_, cells) = row.split_once('>').context("Invalid worksheet row")?;
    let mut values = Vec::new();
    for cell in cells.split_terminator("</c>") {
        ensure!(values.len() < MAX_COLUMNS, "More than 64 columns");
        let (_, inner) = cell.split_once("><is>").context("Expected inline text")?;
        let inner = inner
            .strip_suffix("</is>")
            .context("Invalid inline string")?;
        let mut value = String::new();
        if let Some(runs) = inner
            .strip_prefix("<r>")
            .and_then(|s| s.strip_suffix("</r>"))
        {
            for run in runs.split("</r><r>") {
                parse_text(run, &mut value)?;
            }
        } else {
            parse_text(inner, &mut value)?;
        }
        validate_text(&value)?;
        values.push(value);
    }
    Ok(values)
}

fn parse_text(payload: &str, value: &mut String) -> Result<()> {
    let encoded = payload
        .strip_prefix(TEXT)
        .and_then(|s| s.strip_suffix(END_TEXT))
        .context("Expected preserved text")?;
    ensure!(encoded.len() <= MAX_CELL_UNITS * 6, "Oversized cell");
    let mut chunks = encoded.split('&');
    value.push_str(chunks.next().unwrap_or_default());
    for chunk in chunks {
        let (entity, rest) = chunk.split_once(';').context("Unterminated text escape")?;
        value.push(match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            "#13" => '\r',
            _ => anyhow::bail!("Unsupported text escape"),
        });
        value.push_str(rest);
    }
    ensure!(value.len() <= MAX_CELL_UNITS * 3, "Oversized cell");
    Ok(())
}

fn escape(out: &mut impl Write, text: &str) -> fmt::Result {
    out.write_str(TEXT)?;
    let mut start = 0;
    for (index, ch) in text.char_indices() {
        let replacement = match ch {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            '\'' => "&apos;",
            '\r' => "&#13;",
            _ => continue,
        };
        out.write_str(&text[start..index])?;
        out.write_str(replacement)?;
        start = index + 1;
    }
    out.write_str(&text[start..])?;
    out.write_str(END_TEXT)
}

fn inline_text(out: &mut impl Write, text: &str) -> fmt::Result {
    // SpreadsheetML reserves _xHHHH_ inside ST_Xstring. Split such literal
    // text across plain runs so no individual text node contains an escape.
    let mut start = 0;
    for (i, _) in text.match_indices('_') {
        let Some(token) = text.as_bytes()[i..].first_chunk::<7>() else {
            break;
        };
        if matches!(token[1], b'x' | b'X')
            && token[2..6].iter().all(u8::is_ascii_hexdigit)
            && token[6] == b'_'
        {
            out.write_str("<r>")?;
            escape(out, &text[start..=i])?;
            out.write_str("</r>")?;
            start = i + 1;
        }
    }
    if start == 0 {
        escape(out, text)
    } else {
        out.write_str("<r>")?;
        escape(out, &text[start..])?;
        out.write_str("</r>")
    }
}

fn column_name(index: usize) -> String {
    // Zero-based, bounded by MAX_COLUMNS = 64 (BL).
    let mut name = String::with_capacity(2);
    if index >= 26 {
        name.push(char::from(b'A' + (index / 26 - 1) as u8));
    }
    name.push(char::from(b'A' + (index % 26) as u8));
    name
}

fn width(line: &str) -> usize {
    line.chars()
        .map(|ch| match ch {
            '\t' => 4,
            '\u{2e80}'..='\u{9fff}'
            | '\u{ac00}'..='\u{d7af}'
            | '\u{ff01}'..='\u{ff60}'
            | '\u{1f000}'.. => 2,
            _ => 1,
        })
        .sum()
}

fn widths(table: &Table) -> Vec<usize> {
    table
        .columns
        .iter()
        .enumerate()
        .map(|(i, header)| {
            let longest = |value: &str| value.split(['\r', '\n']).map(width).max().unwrap_or(0);
            let content = table
                .rows
                .iter()
                .map(|row| longest(&row[i]))
                .max()
                .unwrap_or(0);
            (longest(header) + 9).max(content + 6).clamp(16, 52)
        })
        .collect()
}

fn row_height(row: &[String], widths: &[usize], header: bool) -> usize {
    let padding = if header { 9 } else { 6 };
    let lines = row
        .iter()
        .zip(widths)
        .map(|(text, w)| {
            text.split(['\r', '\n'])
                .map(|line| width(line).div_ceil(w - padding).max(1))
                .sum::<usize>()
        })
        .max()
        .unwrap_or(1);
    let base = if header { 32 } else { 23 };
    base + (lines.clamp(1, 16) - 1) * 16
}

fn render(out: &mut impl Write, table: &Table, kind: Kind) -> fmt::Result {
    let (color, heading) = match kind {
        Kind::Sockets => ("FF173D60", 1),
        Kind::Observations => ("FF006860", 2),
    };
    let n = table.columns.len();
    let names: Vec<_> = (0..n).map(column_name).collect();
    let range = format!("A1:{}{}", names[n - 1], table.rows.len() + 1);
    write!(
        out,
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<sheetPr><tabColor rgb="{color}"/><pageSetUpPr fitToPage="1"/></sheetPr>
<dimension ref="{range}"/>
<sheetViews><sheetView showGridLines="0" zoomScale="90" workbookViewId="0">"#
    )?;
    if n > 1 {
        out.write_str(r#"<pane xSplit="1" ySplit="1" topLeftCell="B2" activePane="bottomRight" state="frozen"/><selection pane="topRight" activeCell="B1" sqref="B1"/><selection pane="bottomLeft" activeCell="A2" sqref="A2"/><selection pane="bottomRight" activeCell="B2" sqref="B2"/>"#)?;
    } else {
        out.write_str(r#"<pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/><selection pane="bottomLeft" activeCell="A2" sqref="A2"/>"#)?;
    }
    out.write_str(
        r#"</sheetView></sheetViews>
<sheetFormatPr defaultRowHeight="23"/>
<cols>"#,
    )?;
    let widths = widths(table);
    for (i, w) in widths.iter().enumerate() {
        let c = i + 1;
        write!(
            out,
            r#"<col min="{c}" max="{c}" width="{w}" customWidth="1"/>"#
        )?;
    }
    out.write_str("</cols>\n<sheetData>")?;
    for (index, row) in std::iter::once(&table.columns)
        .chain(&table.rows)
        .enumerate()
    {
        let r = index + 1;
        let height = row_height(row, &widths, index == 0);
        write!(out, r#"<row r="{r}" ht="{height}" customHeight="1">"#)?;
        for (i, value) in row.iter().enumerate() {
            let style = if index == 0 {
                heading
            } else {
                let body = if i == 0 { 5 } else { 3 };
                body + (r % 2)
            };
            let col = &names[i];
            write!(out, r#"<c r="{col}{r}" s="{style}" t="inlineStr"><is>"#)?;
            inline_text(out, value)?;
            out.write_str("</is></c>")?;
        }
        out.write_str("</row>")?;
    }
    write!(
        out,
        r#"</sheetData>
<autoFilter ref="{range}"/>
<pageMargins left="0.3" right="0.3" top="0.5" bottom="0.5" header="0.2" footer="0.2"/>
<pageSetup orientation="landscape" fitToWidth="1" fitToHeight="0"/>
</worksheet>"#
    )
}
