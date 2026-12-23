//! ZIP32, contiguous local entries and matching directory entries. Never open
//! member paths. Restrict names before inflating and verify actual stream size.
use anyhow::{Context, Result, ensure};
use flate2::{Compression, Decompress, FlushDecompress, Status, write::DeflateEncoder};
use std::{collections::BTreeMap, io::Write};

pub(super) const TYPES: &str = "[Content_Types].xml";
pub(super) const ROOT: &str = "_rels/.rels";
pub(super) const BOOK: &str = "xl/workbook.xml";
pub(super) const RELS: &str = "xl/_rels/workbook.xml.rels";
pub(super) const STYLE: &str = "xl/styles.xml";
pub(super) const SHEET: &str = "xl/worksheets/sheet1.xml";
pub(super) const THEME: &str = "xl/theme/theme1.xml";
pub(super) const CORE: &str = "docProps/core.xml";
pub(super) const APP: &str = "docProps/app.xml";

pub(super) type Parts<'a> = BTreeMap<&'a str, Vec<u8>>;
const LIMIT: usize = 512 * 1024;

/// Called only for fixed synthetic templates and internal test fixtures.
pub(super) fn pack(parts: &[(&str, &str)]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for &(name, xml) in parts {
        let offset = out.len();
        let raw = xml.as_bytes();
        let mut writer = DeflateEncoder::new(Vec::new(), Compression::fast());
        writer.write_all(raw)?;
        let packed = writer.finish()?;
        out.extend(b"PK\x03\x04");
        for n in [20u16, 0, 8, 0, 33] {
            out.extend(n.to_le_bytes());
        }
        for n in [crc32fast::hash(raw), packed.len() as u32, raw.len() as u32] {
            out.extend(n.to_le_bytes());
        }
        out.extend((name.len() as u16).to_le_bytes());
        out.extend([0; 2]);
        directory.extend(b"PK\x01\x02\x14\x00");
        directory.extend_from_slice(&out[offset + 4..]);
        directory.extend([0; 10]);
        directory.extend((offset as u32).to_le_bytes());
        directory.extend(name.as_bytes());
        out.extend(name.as_bytes());
        out.extend(packed);
    }
    let start = out.len() as u32;
    out.extend(&directory);
    out.extend(b"PK\x05\x06\0\0\0\0");
    for _ in 0..2 {
        out.extend((parts.len() as u16).to_le_bytes());
    }
    out.extend((directory.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend([0; 2]);
    ensure!(out.len() <= LIMIT, "asset workbook file limit");
    Ok(out)
}

fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (head, tail) = bytes.split_at_checked(n).context("truncated ZIP")?;
    *bytes = tail;
    Ok(head)
}

fn u16_at(buf: &[u8], i: usize) -> usize {
    u16::from_le_bytes([buf[i], buf[i + 1]]) as usize
}

fn u32_at(buf: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]])
}

pub(super) fn unpack(file: &[u8]) -> Result<Parts<'_>> {
    ensure!(
        (22..=LIMIT).contains(&file.len()),
        "asset workbook file limit"
    );
    let (body, end) = file.split_at(file.len() - 22);
    let count = u16_at(end, 8);
    ensure!(
        &end[..8] == b"PK\x05\x06\0\0\0\0"
            && matches!(count, 6 | 9)
            && count == u16_at(end, 10)
            && end[20..] == [0, 0],
        "invalid ZIP trailer or part count"
    );
    let start = u32_at(end, 16) as usize;
    let (mut data, mut dir) = body
        .split_at_checked(start)
        .context("invalid ZIP directory")?;
    ensure!(
        dir.len() == u32_at(end, 12) as usize,
        "invalid ZIP directory size"
    );
    let mut parts = Parts::new();
    let mut remaining = LIMIT;
    for _ in 0..count {
        let offset = start - data.len();
        let local = take(&mut data, 30)?;
        let central = take(&mut dir, 46)?;
        let method = u16_at(local, 8);
        ensure!(
            &local[..8] == b"PK\x03\x04\x14\0\0\0"
                && matches!(method, 0 | 8)
                && u16_at(local, 28) == 0
                && &central[..4] == b"PK\x01\x02"
                && local[4..] == central[6..32]
                && central[32..36] == [0; 4]
                && u32_at(central, 42) as usize == offset,
            "unsupported ZIP header or directory mismatch"
        );
        let name = std::str::from_utf8(take(&mut data, u16_at(local, 26))?)?;
        ensure!(
            name.as_bytes() == take(&mut dir, name.len())?
                && !parts.contains_key(name)
                && matches!(
                    name,
                    TYPES | ROOT | BOOK | RELS | STYLE | SHEET | THEME | CORE | APP
                ),
            "unexpected or duplicate workbook part"
        );
        let size = u32_at(local, 22) as usize;
        let limit = if name == SHEET { 256 * 1024 } else { 32 * 1024 };
        ensure!(
            (1..=limit).contains(&size) && size <= remaining,
            "asset workbook XML budget"
        );
        remaining -= size;
        let packed = take(&mut data, u32_at(local, 18) as usize)?;
        let raw = if method == 0 {
            ensure!(packed.len() == size, "stored ZIP size mismatch");
            packed.to_vec()
        } else {
            let mut raw = vec![0; size + 1];
            let mut inflater = Decompress::new(false);
            let status = inflater.decompress(packed, &mut raw, FlushDecompress::Finish)?;
            ensure!(
                status == Status::StreamEnd
                    && inflater.total_in() == packed.len() as u64
                    && inflater.total_out() == size as u64,
                "workbook DEFLATE size mismatch"
            );
            raw.truncate(size);
            raw
        };
        ensure!(
            crc32fast::hash(&raw) == u32_at(local, 14),
            "workbook part checksum mismatch"
        );
        parts.insert(name, raw);
    }
    ensure!(data.is_empty() && dir.is_empty(), "unused ZIP records");
    Ok(parts)
}
