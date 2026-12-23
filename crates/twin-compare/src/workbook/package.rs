//! Minimal ZIP profile. Restrict the local records, central directory and
//! trailer to the identical, contiguous seven-member layout we emit. Inputs
//! never select a path, decompression limit, part type or relationship.

use super::{
    MAX_FILE_BYTES, MAX_SHEET_BYTES, Workbook,
    sheet::{self, Kind},
    template::{FIXED, OBSERVATIONS, SOCKETS},
};
use anyhow::{Context, Result, ensure};
use flate2::{Compression, Decompress, FlushDecompress, Status, write::DeflateEncoder};
use std::io::Write;

const PART_COUNT: u16 = FIXED.len() as u16 + 2;
const LOCAL_HEADER: usize = 30;
const LOCAL_SIGNATURE: u32 = 0x04034b50;
const CENTRAL_SIGNATURE: u32 = 0x02014b50;
const END_SIGNATURE: u32 = 0x06054b50;

struct Member {
    name: &'static str,
    crc: u32,
    packed: u32,
    raw: u32,
    offset: u32,
}

impl Member {
    /// Names, sizes and offsets are bounded well below ZIP32 limits.
    fn header(&self, out: &mut Vec<u8>, central: bool) {
        if central {
            out.extend(CENTRAL_SIGNATURE.to_le_bytes());
            out.extend(20u16.to_le_bytes()); // made by v2.0, DOS
        } else {
            out.extend(LOCAL_SIGNATURE.to_le_bytes());
        }
        for field in [20u16, 0, 8, 0, 33] {
            // v2.0, no flags, DEFLATE, midnight, 1980-01-01
            out.extend(field.to_le_bytes());
        }
        for field in [self.crc, self.packed, self.raw] {
            out.extend(field.to_le_bytes());
        }
        out.extend((self.name.len() as u16).to_le_bytes());
        out.extend(0u16.to_le_bytes()); // no extra field
        if central {
            out.extend([0; 10]); // no comment, disk or attributes
            out.extend(self.offset.to_le_bytes());
        }
        out.extend(self.name.as_bytes());
    }
}

fn finish_directory(mut directory: Vec<u8>, start: usize) -> Vec<u8> {
    let size = directory.len() as u32;
    directory.extend(END_SIGNATURE.to_le_bytes());
    directory.extend([0; 4]);
    directory.extend(PART_COUNT.to_le_bytes());
    directory.extend(PART_COUNT.to_le_bytes());
    directory.extend(size.to_le_bytes());
    directory.extend((start as u32).to_le_bytes());
    directory.extend(0u16.to_le_bytes());
    directory
}

pub(super) fn encode(data: &Workbook) -> Result<Vec<u8>> {
    let mut file = Vec::new();
    let mut directory = Vec::new();
    let mut add = |name, raw: &[u8]| -> Result<()> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(raw)?;
        let packed = encoder.finish()?;
        let member = Member {
            name,
            crc: crc32fast::hash(raw),
            packed: packed.len() as u32,
            raw: raw.len() as u32,
            offset: file.len() as u32,
        };
        member.header(&mut file, false);
        member.header(&mut directory, true);
        ensure!(
            file.len() + packed.len() <= MAX_FILE_BYTES,
            "XLSX exceeds 4 MiB"
        );
        file.extend(packed);
        Ok(())
    };
    for (name, xml) in FIXED {
        add(name, xml.as_bytes())?;
    }
    add(
        SOCKETS,
        sheet::encode(&data.sockets, Kind::Sockets)?.as_bytes(),
    )?;
    add(
        OBSERVATIONS,
        sheet::encode(&data.observations, Kind::Observations)?.as_bytes(),
    )?;
    let trailer = finish_directory(directory, file.len());
    ensure!(
        file.len() + trailer.len() <= MAX_FILE_BYTES,
        "XLSX exceeds 4 MiB"
    );
    file.extend(trailer);
    Ok(file)
}

pub(super) fn decode(file: &[u8]) -> Result<Workbook> {
    let mut start = 0;
    let mut directory = Vec::new();
    let mut load = |name, limit: usize| -> Result<Vec<u8>> {
        let remaining = &file[start..];
        let header = remaining
            .first_chunk::<LOCAL_HEADER>()
            .context("Missing ZIP header")?;
        let number =
            |i| u32::from_le_bytes([header[i], header[i + 1], header[i + 2], header[i + 3]]);
        let member = Member {
            name,
            crc: number(14),
            packed: number(18),
            raw: number(22),
            offset: start as u32,
        };
        let size = member.raw as usize;
        ensure!((1..=limit).contains(&size), "Invalid XLSX part size");
        let mut expected = Vec::new();
        member.header(&mut expected, false);
        member.header(&mut directory, true);
        let packed = remaining
            .strip_prefix(expected.as_slice())
            .context("Unsupported ZIP header or member")?
            .get(..member.packed as usize)
            .context("Missing ZIP member data")?;
        start += expected.len() + packed.len();

        // One spare byte disambiguates a stream ending at the declared size
        // from a stream with additional output. Never trust a raw ZIP length.
        let mut raw = vec![0; size + 1];
        let mut inflater = Decompress::new(false);
        let result = inflater
            .decompress(packed, &mut raw, FlushDecompress::Finish)
            .map_err(|_| anyhow::anyhow!("Invalid XLSX compression"))?;
        ensure!(
            result == Status::StreamEnd
                && inflater.total_in() == packed.len() as u64
                && inflater.total_out() == size as u64,
            "XLSX part length mismatch"
        );
        raw.truncate(size);
        ensure!(
            crc32fast::hash(&raw) == member.crc,
            "XLSX part checksum mismatch"
        );
        Ok(raw)
    };
    for (name, expected) in FIXED {
        ensure!(
            load(name, expected.len())? == expected.as_bytes(),
            "Unsupported XLSX template"
        );
    }
    let sockets = sheet::decode(&load(SOCKETS, MAX_SHEET_BYTES)?, Kind::Sockets)?;
    let observations = sheet::decode(&load(OBSERVATIONS, MAX_SHEET_BYTES)?, Kind::Observations)?;
    ensure!(
        file[start..] == finish_directory(directory, start),
        "Unexpected ZIP directory or trailer"
    );
    Ok(Workbook {
        sockets,
        observations,
    })
}
