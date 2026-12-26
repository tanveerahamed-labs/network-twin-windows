//! One-way intake for a fictional local backup. No catalog is ever opened for use,
//! no old commands are executed, and there is no transition out of quarantine.
use anyhow::{Context, Result, ensure};
use rand_core::{OsRng, RngCore};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufRead, Read, Write};

const ROLE: &str = "inputs/lineage-role.txt";
const INPUT: &str = "inputs/local-backup.bin";
const GRANT: &str = "inputs/inspection.json";
const STORE: &str = "data/quarantine.bin";
const IMAGE: &[u8] = b"NT.LOCAL.1\n";
const SEALED: &[u8] = b"NT.QUARANTINE.1\n";
const FRAME: usize = 65_536;
const MAX_IMAGE: usize = 66_048;
const MAX_STORE: usize = SEALED.len() + 32 + MAX_IMAGE + 32;
const BLOBS: [(&[u8], &[u8]); 6] = [
    (b"blob_E0.dat\n", b"E0"),
    (b"blob_H0.dat\n", b"H0"),
    (b"blob_H1.dat\n", b"H1"),
    (b"blob_V5.dat\n", b"V5"),
    (b"blob_V6.dat\n", b"V6"),
    (b"blob_Z.dat\n", b"Z"),
];

fn plain(name: &'static str, directory: bool) -> Result<()> {
    let m = fs::symlink_metadata(name)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(m.file_attributes() & 0x400 == 0, "reparse");
    }
    ensure!(
        !m.is_symlink() && if directory { m.is_dir() } else { m.is_file() },
        "node"
    );
    Ok(())
}

fn bounded(name: &'static str, limit: usize) -> Result<Vec<u8>> {
    plain(name, false)?;
    let file = File::open(name)?;
    let len = file.metadata()?.len();
    ensure!(len <= limit as u64, "bound");
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 == len, "changed");
    Ok(bytes)
}

fn cell() -> Result<()> {
    plain("inputs", true)?;
    plain("data", true)?;
    ensure!(bounded(ROLE, 32)? == b"local-intake-v1\n", "role");
    for item in fs::read_dir("inputs")? {
        ensure!(
            matches!(
                item?.file_name().to_str(),
                Some("probe.txt" | "lineage-role.txt" | "local-backup.bin" | "inspection.json")
            ),
            "unexpected input"
        );
    }
    Ok(())
}

fn checked_body<'a>(bytes: &'a [u8], magic: &[u8]) -> Result<&'a [u8]> {
    let end = bytes.len().checked_sub(32).context("short")?;
    let (body, tag) = bytes.split_at(end);
    ensure!(Sha256::digest(body)[..] == *tag, "digest");
    body.strip_prefix(magic).context("format")
}

// These names are compared in memory. No name from the image reaches a filesystem call.
fn member<'a>(bytes: &mut &'a [u8], name: &[u8], max: usize) -> Result<&'a [u8]> {
    let rest = (*bytes).strip_prefix(name).context("member")?;
    let n = u32::from_be_bytes(rest.get(..4).context("length")?.try_into()?) as usize;
    ensure!(n <= max && rest.len() - 4 >= n, "member bound");
    let (value, tail) = rest[4..].split_at(n);
    *bytes = tail;
    Ok(value)
}

fn check_tag(value: &Value, key: &str) -> Result<()> {
    let other: BTreeMap<_, _> = value
        .as_object()
        .context("object")?
        .iter()
        .filter(|(k, _)| k.as_str() != key)
        .collect();
    ensure!(
        value[key] == hex::encode(Sha256::digest(serde_json::to_vec(&other)?)),
        "tag"
    );
    Ok(())
}

// Check framing and connected byte positions without constructing any live domain state.
fn catalog(bytes: &[u8]) -> Result<()> {
    let base = bytes.get(..1000).context("header")?;
    let header: Value = serde_json::from_slice(base)?;
    let mut exact = serde_json::to_vec(&header)?;
    ensure!(exact.len() < 1000, "header size");
    exact.resize(999, b' ');
    exact.push(b'\n');
    ensure!(exact == base, "header bytes");
    check_tag(&header, "stamp")?;
    let scope = &header["scope"];
    let world = scope["world"].as_str().context("world")?;
    ensure!(
        header["type"] == "order-v1"
            && header["role"] == "primary"
            && header["epoch"] == 7
            && header["base"] == 1000
            && world.len() == 21
            && world.starts_with('w')
            && world[1..].bytes().all(|b| b.is_ascii_hexdigit())
            && scope
                == &json!({"world":world, "profile":"local", "history":"L1",
                "cluster":"K1", "branch":"north", "tenant":"T1", "network":"N1", "run":"J1"}),
        "local scope"
    );
    let genesis =
        json!({"base":1000,"effect":"E0","epoch":7,"head":"H0","scope":scope,"version":1});
    let mut previous = hex::encode(Sha256::digest(serde_json::to_vec(&genesis)?));
    ensure!(
        header["genesis"] == previous && bytes.len() > 1000,
        "genesis"
    );
    let mut begin = 1000usize;
    for row in bytes[1000..].split_inclusive(|b| *b == b'\n') {
        ensure!(row.len() <= 12_288 && row.last() == Some(&b'\n'), "frame");
        let record: Value = serde_json::from_slice(row)?;
        ensure!(
            serde_json::to_vec(&record)? == row[..row.len() - 1],
            "record bytes"
        );
        check_tag(&record, "marker")?;
        let end = begin + row.len();
        ensure!(
            record["type"] == "transaction"
                && &record["scope"] == scope
                && record["epoch"] == 7
                && record["begin"] == begin
                && record["end"] == end
                && record["prev"] == previous
                && record["cmd"].is_object()
                && record["auth"].is_object(),
            "disconnected record"
        );
        previous = record["marker"].as_str().context("marker")?.to_owned();
        begin = end;
    }
    Ok(())
}

fn validate_image(bytes: &[u8]) -> Result<()> {
    ensure!(bytes.len() <= MAX_IMAGE, "image bound");
    let mut body = checked_body(bytes, IMAGE)?;
    catalog(member(&mut body, b"catalog.log\n", 65_536)?)?;
    for (name, content) in BLOBS {
        ensure!(member(&mut body, name, 16)? == content, "blob");
    }
    ensure!(body.is_empty(), "extra member");
    Ok(())
}

fn reopen() -> Result<String> {
    let mut items = fs::read_dir("data")?;
    ensure!(
        items.next().context("empty")??.file_name() == "quarantine.bin" && items.next().is_none(),
        "foreign store"
    );
    let bytes = bounded(STORE, MAX_STORE)?;
    let body = checked_body(&bytes, SEALED)?;
    let nonce = body.get(..32).context("identity")?;
    ensure!(nonce.iter().any(|&b| b != 0), "identity");
    validate_image(&body[32..])?;
    Ok(format!("local-{}", hex::encode(nonce)))
}

fn import() -> Result<String> {
    // Never convert a populated workspace, overwrite a prior import or repair torn bytes.
    ensure!(fs::read_dir("data")?.next().is_none(), "not empty");
    let backup = bounded(INPUT, MAX_IMAGE)?;
    validate_image(&backup)?;
    let mut nonce = [0u8; 32];
    OsRng
        .try_fill_bytes(&mut nonce)
        .map_err(|_| anyhow::anyhow!("random"))?;
    ensure!(nonce.iter().any(|&b| b != 0), "random");
    let mut sealed = Vec::with_capacity(MAX_STORE);
    sealed.extend_from_slice(SEALED);
    sealed.extend_from_slice(&nonce);
    sealed.extend_from_slice(&backup);
    let tag = Sha256::digest(&sealed);
    sealed.extend_from_slice(&tag);
    let mut store = File::create_new(STORE)?;
    store.write_all(&sealed)?;
    store.sync_all()?;
    drop(store);
    ensure!(bounded(STORE, MAX_STORE)? == sealed, "readback");
    reopen()
}

// The trusted controller can attest a fresh, short-lived inspection-only grant.
// Recognizing that grant never establishes access eligibility or changes the store.
fn inspection(q: &Value, lineage: &str) -> Result<bool> {
    let grant: Value = twin_scale::strict(&bounded(GRANT, 1024)?)?;
    let nonce = grant["nonce"].as_str().context("nonce")?;
    Ok(nonce.len() == 32
        && nonce.bytes().all(|b| b.is_ascii_hexdigit())
        && grant
            == json!({"actor":"Inspector","permission":"inspect","lineage":lineage,
                           "nonce":nonce,"issued":180,"until":190})
        && q["inspection"] == grant
        && q["actor"] == "Inspector"
        && q.get("clock_ok").is_none_or(|c| c.as_bool() == Some(true))
        && q["tick"].as_u64().is_some_and(|t| (180..190).contains(&t)))
}

fn deny(code: &str) -> Value {
    json!({"ok":false,"code":code})
}

fn answer(q: &Value) -> Result<Value> {
    cell()?;
    if q == &json!({"op":"import"}) {
        return Ok(match import() {
            Ok(lineage) => json!({"ok":true,"code":"QUARANTINED","lineage":lineage}),
            Err(_) => deny("IMPORT_REFUSED"),
        });
    }
    let lineage = reopen()?;
    if q == &json!({"op":"status"}) {
        return Ok(json!({"ok":true,"code":"QUARANTINED","lineage":lineage}));
    }
    if q.get("inspection").is_some() && inspection(q, &lineage).unwrap_or(false) {
        if q == &json!({"op":"inspect","inspection":q["inspection"],"tick":q["tick"],
                        "actor":"Inspector"})
        {
            return Ok(json!({"ok":true,"code":"INSPECTION_ONLY"}));
        }
        return Ok(deny("ELIGIBILITY_UNPROVEN"));
    }
    Ok(deny("QUARANTINED"))
}

pub fn serve(i: &mut impl BufRead, o: &mut impl Write) -> Result<()> {
    let mut frame = Vec::new();
    loop {
        frame.clear();
        if (&mut *i)
            .take(FRAME as u64 + 1)
            .read_until(b'\n', &mut frame)?
            == 0
        {
            return Ok(());
        }
        let invalid = frame.len() > FRAME || frame.last() != Some(&b'\n');
        let reply = if invalid {
            deny("INVALID_FRAME")
        } else {
            let parsed: std::result::Result<Value, _> = twin_scale::strict(&frame);
            match parsed {
                Ok(q) if q.is_object() => answer(&q).unwrap_or_else(|_| deny("STORE_UNAVAILABLE")),
                _ => deny("INVALID_REQUEST"),
            }
        };
        serde_json::to_writer(&mut *o, &reply)?;
        o.write_all(b"\n")?;
        o.flush()?;
        if invalid {
            return Ok(());
        }
    }
}
