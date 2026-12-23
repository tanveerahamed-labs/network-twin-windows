//! Orders 1.0 manifest admission (§§40–40D). Only the fixed training
//! dictionary is accepted. No generic CBOR tree, recursion or skipped keys.
//! Callers must still account for the actual signature bytes, validate trust,
//! compare every file with this inventory and independently reproduce replay.

use anyhow::{Context, Result, bail, ensure};
use std::{collections::BTreeMap, fmt::Write};
use twin_core::{Audience, CONFIG, CUTOFF, EVENT, MAX_BYTES, REPLY_LIMIT, Role, digest, utc, wire};

const MAX_ENTRIES: usize = 15 - 2; // Reserve manifest.cbor and manifest.sig.
const MAX_TEXT: usize = "objects/".len() + 64;
const PROJECTION: &str = "projection/result.cbor";

#[derive(Clone, Debug)]
pub(crate) struct Manifest {
    pub scope: Audience,
    pub form: wire::Form,
    pub case: u16,
    pub root: String,
    pub omissions: BTreeMap<Role, String>,
    pub entries: BTreeMap<String, Entry>,
    pub question: Option<String>,
    pub result: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub len: usize,
    pub digest: String,
    pub role: Option<Role>,
    pub revision: String,
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (item, rest) = self.0.split_at_checked(n).context("truncated manifest")?;
        self.0 = rest;
        Ok(item)
    }

    // Accept only unsigned arguments in the shortest definite encoding.
    fn head(&mut self, major: u8) -> Result<u64> {
        let byte = self.take(1)?[0];
        ensure!(byte >> 5 == major, "wrong manifest value type");
        let (width, minimum): (usize, u64) = match byte & 31 {
            n @ 0..=23 => return Ok(n.into()),
            24 => (1, 24),
            25 => (2, 256),
            26 => (4, 65_536),
            27 => (8, 1 << 32),
            _ => bail!("reserved or indefinite CBOR argument"),
        };
        let mut word = [0; 8];
        word[8 - width..].copy_from_slice(self.take(width)?);
        let n = u64::from_be_bytes(word);
        ensure!(n >= minimum, "non-minimal CBOR argument");
        Ok(n)
    }

    fn number(&mut self, expected: u64) -> Result<()> {
        ensure!(self.head(0)? == expected, "wrong manifest key or number");
        Ok(())
    }

    fn array(&mut self, arity: usize) -> Result<()> {
        ensure!(self.head(4)? == arity as u64, "wrong array length");
        Ok(())
    }

    fn count(&mut self, limit: usize) -> Result<usize> {
        let n = self.head(4)?;
        ensure!(n <= limit as u64, "manifest list exceeds profile limit");
        Ok(n as usize)
    }

    fn text(&mut self) -> Result<&'a str> {
        let len = self.head(3)?;
        ensure!(len <= MAX_TEXT as u64, "manifest text too long");
        let bytes = self.take(len as usize)?;
        ensure!(bytes.is_ascii(), "non-ASCII manifest text");
        Ok(std::str::from_utf8(bytes)?)
    }

    fn literal(&mut self, expected: &str) -> Result<()> {
        ensure!(self.text()? == expected, "manifest identifier mismatch");
        Ok(())
    }

    fn literals(&mut self, expected: &[&str]) -> Result<()> {
        self.array(expected.len())?;
        for item in expected {
            self.literal(item)?;
        }
        Ok(())
    }

    fn hash(&mut self) -> Result<String> {
        ensure!(self.head(2)? == 32, "wrong digest length");
        let mut out = String::with_capacity(64);
        for byte in self.take(32)? {
            write!(out, "{byte:02x}")?;
        }
        Ok(out)
    }

    fn role(&mut self, scope: Audience) -> Result<Role> {
        let id = self.text()?;
        scope
            .roles()
            .iter()
            .copied()
            .find(|role| role.id() == id)
            .context("role outside manifest scope")
    }

    // Copy a question component only after validating its entire wire shape.
    fn component<T>(
        &mut self,
        question: &mut Vec<u8>,
        read: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        let start = self.0;
        let value = read(self)?;
        question.extend_from_slice(&start[..start.len() - self.0.len()]);
        Ok(value)
    }
}

struct Header {
    scope: Audience,
    case: u16,
    root: String,
    question: String,
}

fn header(c: &mut Cursor<'_>) -> Result<Header> {
    ensure!(c.head(5)? == 15, "expected 15 manifest keys");
    c.number(1)?;
    c.array(2)?;
    c.number(1)?;
    c.number(0)?;
    // §40D starts with an eleven-element array and the one-letter text Q.
    let mut q = vec![0x8b, 0x61, b'Q'];
    c.number(2)?;
    c.component(&mut q, |c| c.literal("Example"))?;
    c.number(3)?;
    c.component(&mut q, |c| c.literal("N"))?;
    c.number(4)?;
    let (scope, case, root) = c.component(&mut q, |c| {
        c.array(2)?;
        let name = c.text()?;
        let revision = u16::try_from(c.head(0)?)?;
        Ok(match (name, revision) {
            ("Limited", 1) => (Audience::Limited, 10, String::from("RL")),
            ("S1", 1) => (Audience::Full, 1, String::from("R0")),
            ("S1", n) if n >= 2 && n != 10 => (Audience::Full, n, format!("Rx{n}")),
            _ => bail!("invalid case identity"),
        })
    })?;
    c.number(5)?;
    c.component(&mut q, |c| c.literal(&root))?;
    c.number(6)?;
    c.component(&mut q, |c| {
        c.array(2)?;
        c.literal("Orders")?;
        c.number(1)
    })?;
    c.number(7)?;
    c.literals(&["Training", "T1"])?;
    c.number(8)?;
    c.array(3)?;
    let full = scope == Audience::Full;
    c.literal(if full { "Reader1" } else { "Reader2" })?;
    c.component(&mut q, |c| c.literal(scope.name()))?;
    c.number(1)?;
    c.number(9)?;
    c.component(&mut q, |c| {
        c.array(if full { 3 } else { 2 })?;
        c.number(utc(CONFIG))?;
        if full {
            c.number(utc(EVENT))?;
        }
        c.number(utc(CUTOFF))
    })?;
    c.number(10)?;
    c.component(&mut q, |c| {
        c.literals(&["orders1", "reader1", "map1", "eval1", "budget1"])
    })?;
    c.number(11)?;
    c.component(&mut q, |c| {
        c.literals(if full { &["Q1", "Q2"] } else { &["Q1"] })
    })?;
    // The fixed listener selector [ADC1, P, L, Shop] completes the question.
    q.extend_from_slice(b"\x84\x64ADC1\x61P\x61L\x64Shop");
    Ok(Header {
        scope,
        case,
        root,
        question: digest(&q),
    })
}

#[derive(Clone, Copy)]
enum Kind {
    Role(Role),
    Raw(Role),
    Result,
}

struct Row<'a> {
    path: &'a str,
    kind: Kind,
    entry: Entry,
    deps: Vec<&'a str>,
}

fn inventory_row<'a>(c: &mut Cursor<'a>, h: &Header) -> Result<Row<'a>> {
    c.array(8)?;
    let path = c.text()?;
    let kind = match c.text()? {
        "role" => Kind::Role(c.role(h.scope)?),
        "raw" => Kind::Raw(c.role(h.scope)?),
        "result" => {
            c.literal("")?;
            Kind::Result
        }
        _ => bail!("unsupported inventory kind"),
    };
    c.number(1)?;
    let len = usize::try_from(c.head(0)?)?;
    ensure!(len > 0, "empty payload");
    let digest = c.hash()?;
    c.array(2)?;
    let role = match kind {
        Kind::Role(r) => {
            ensure!(path == format!("roles/{r}.cbor"), "role path mismatch");
            Some(r)
        }
        Kind::Raw(r) => {
            ensure!(path == format!("objects/{digest}"), "raw path mismatch");
            Some(r)
        }
        Kind::Result => {
            ensure!(path == PROJECTION, "result path mismatch");
            None
        }
    };
    c.literal(role.map_or("orders1", Role::id))?;
    let revision = c.text()?;
    if role.is_some() {
        // Which sources changed is independently established by the authority.
        ensure!(
            revision == "r1"
                || (h.scope == Audience::Full && h.case > 1 && revision == format!("rx{}", h.case)),
            "source revision outside case"
        );
    } else {
        ensure!(revision == h.root, "projection root mismatch");
    }
    let deps = (0..c.count(h.scope.roles().len())?)
        .map(|_| c.text())
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        deps.windows(2).all(|pair| pair[0] < pair[1]),
        "unordered or duplicate dependencies"
    );
    Ok(Row {
        path,
        kind,
        entry: Entry {
            len,
            digest,
            role,
            revision: revision.to_owned(),
        },
        deps,
    })
}

fn omissions(c: &mut Cursor<'_>, scope: Audience) -> Result<BTreeMap<Role, String>> {
    let mut missing = BTreeMap::new();
    for _ in 0..c.count(scope.roles().len())? {
        c.array(2)?;
        let role = c.role(scope)?;
        ensure!(
            missing
                .last_key_value()
                .is_none_or(|(&prev, _)| prev < role),
            "unordered or duplicate omissions"
        );
        let reason = c.text()?;
        ensure!(
            matches!(
                reason,
                "missing" | "unsupported" | "denied" | "late" | "incomplete" | "failed"
            ),
            "invalid omission reason"
        );
        missing.insert(role, reason.to_owned());
    }
    Ok(missing)
}

// Exact edges give a three-level DAG. No link to an unlisted path, an
// unexpected role, another projection or a different source can survive.
fn validate_links(
    rows: &[Row<'_>],
    scope: Audience,
    form: wire::Form,
    missing: &BTreeMap<Role, String>,
    result: Option<&str>,
) -> Result<()> {
    let mut roles = BTreeMap::new();
    let mut raws = BTreeMap::new();
    let mut projection = None;
    for row in rows {
        match row.kind {
            Kind::Role(r) => ensure!(roles.insert(r, row).is_none(), "repeated role"),
            Kind::Raw(r) => {
                ensure!(row.deps.is_empty(), "raw object has dependencies");
                ensure!(raws.insert(r, row).is_none(), "repeated raw source");
            }
            Kind::Result => ensure!(projection.replace(row).is_none(), "repeated result"),
        }
    }
    for r in scope.roles() {
        let role = roles.get(r);
        ensure!(
            role.is_some() != missing.contains_key(r),
            "omissions do not complement inventory"
        );
        match (role, raws.get(r), form) {
            (None, None, _) => {}
            (Some(role), Some(raw), wire::Form::Original) => ensure!(
                role.deps == [raw.path] && role.entry.revision == raw.entry.revision,
                "original dependency or source mismatch"
            ),
            (Some(role), None, wire::Form::Derived | wire::Form::Intake) => {
                ensure!(role.deps.is_empty(), "derived role has dependencies")
            }
            _ => bail!("unexpected or absent raw object"),
        }
    }
    match (projection, result) {
        (None, None) => {}
        (Some(row), Some(hash)) => {
            ensure!(row.entry.digest == hash, "result commitment mismatch");
            ensure!(
                row.deps.iter().copied().eq(roles.values().map(|r| r.path)),
                "result dependency mismatch"
            );
        }
        _ => bail!("result presence disagrees with purpose"),
    }
    Ok(())
}

pub(crate) fn parse(bytes: &[u8]) -> Result<Manifest> {
    // Even thirteen maximal rows of six 72-byte links each, plus all
    // fixed fields and six omissions, fit comfortably under this bound.
    ensure!(bytes.len() <= 16 * 1024, "oversize manifest");
    let mut c = Cursor(bytes);
    let h = header(&mut c)?;
    c.number(12)?;
    let mut rows = Vec::new();
    let mut remaining = REPLY_LIMIT - bytes.len();
    let mut raw_budget = MAX_BYTES;
    let mut previous = "";
    for _ in 0..c.count(MAX_ENTRIES)? {
        let row = inventory_row(&mut c, &h)?;
        ensure!(previous < row.path, "unordered or duplicate inventory path");
        previous = row.path;
        // A detached signature is nonempty. The caller has its actual size.
        ensure!(row.entry.len < remaining, "transfer exceeds 128 MiB");
        remaining -= row.entry.len;
        if matches!(row.kind, Kind::Raw(_)) {
            raw_budget = raw_budget
                .checked_sub(row.entry.len)
                .context("combined raw inputs exceed 32 MiB")?;
        }
        rows.push(row);
    }
    c.number(13)?;
    let omissions = omissions(&mut c, h.scope)?;
    c.number(14)?;
    let level = c.text()?;
    ensure!(
        matches!(level, "Original" | "Derived"),
        "reports and other replay levels are unsupported"
    );
    c.number(15)?;
    let (form, question, result) = match (level, c.count(3)?, c.head(0)?) {
        ("Derived", 1, 0) => (wire::Form::Intake, None, None),
        (_, 3, 1) => {
            let form = if level == "Original" {
                wire::Form::Original
            } else {
                wire::Form::Derived
            };
            ensure!(c.hash()? == h.question, "question commitment mismatch");
            (form, Some(h.question), Some(c.hash()?))
        }
        _ => bail!("unsupported manifest purpose"),
    };
    ensure!(c.0.is_empty(), "trailing manifest bytes");
    ensure!(
        h.scope != Audience::Limited || (form == wire::Form::Derived && omissions.is_empty()),
        "X10 requires both visible roles and derived replay"
    );
    ensure!(
        !matches!(h.case, 23 | 25) || form == wire::Form::Intake,
        "ambiguous compact identity requires intake"
    );
    validate_links(&rows, h.scope, form, &omissions, result.as_deref())?;
    Ok(Manifest {
        scope: h.scope,
        form,
        case: h.case,
        root: h.root,
        omissions,
        entries: rows
            .into_iter()
            .map(|r| (r.path.to_owned(), r.entry))
            .collect(),
        question,
        result,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use wire::Form;

    // Independently assembled §40D full [S1,1] question at the card times.
    const Q: [u8; 32] = [
        0xed, 0xd4, 0x8f, 0x73, 0x4f, 0x0b, 0x58, 0xc4, 0xcb, 0x89, 0x2d, 0x7d, 0x98, 0xb1, 0xaf,
        0x7b, 0xad, 0x07, 0x0d, 0xe2, 0x44, 0xee, 0x30, 0xca, 0x4b, 0x3d, 0x58, 0x2c, 0xa3, 0x26,
        0x03, 0x2e,
    ];

    // Structural fixture only. One included role and five visible omissions.
    // The placeholder payload commitments confer no evidence authority.
    fn fixture(form: Form) -> Vec<u8> {
        let mut m = b"\xaf\x01\x82\x01\x00\x02\x67Example\x03\x61N\x04\x82\x62S1\x01\x05\x62R0\
            \x06\x82\x66Orders\x01\x07\x82\x68Training\x62T1\x08\x83\x67Reader1\x64full\x01\x09\x83"
            .to_vec();
        for t in [CONFIG, EVENT, CUTOFF] {
            m.push(0x1b);
            m.extend(utc(t).to_be_bytes());
        }
        m.extend(
            b"\x0a\x85\x67orders1\x67reader1\x64map1\x65eval1\x67budget1\x0b\x82\x62Q1\x62Q2\x0c",
        );
        m.push(match form {
            Form::Intake => 0x81,
            Form::Derived => 0x82,
            Form::Original => 0x83,
        });
        let raw = format!("objects/{}", "ab".repeat(32));
        if form == Form::Original {
            m.extend(b"\x88\x78\x48");
            m.extend(raw.as_bytes());
            m.extend(b"\x63raw\x62d1\x01\x01\x58\x20");
            m.extend([0xab; 32]);
            m.extend(b"\x82\x62d1\x62r1\x80");
        }
        if form != Form::Intake {
            m.extend(b"\x88\x76projection/result.cbor\x66result\x60\x01\x01\x58\x20");
            m.extend([0xcd; 32]);
            m.extend(b"\x82\x67orders1\x62R0\x81\x6droles/d1.cbor");
        }
        m.extend(b"\x88\x6droles/d1.cbor\x64role\x62d1\x01\x01\x58\x20");
        m.extend([0xef; 32]);
        m.extend(b"\x82\x62d1\x62r1");
        if form == Form::Original {
            m.extend(b"\x81\x78\x48");
            m.extend(raw.as_bytes());
        } else {
            m.push(0x80);
        }
        m.extend([13, 0x85]);
        for r in ["f1", "i1", "l1", "o1", "w1"] {
            m.extend(b"\x82\x62");
            m.extend(r.as_bytes());
            m.extend(b"\x67missing");
        }
        if form == Form::Original {
            m.extend(b"\x0e\x68Original");
        } else {
            m.extend(b"\x0e\x67Derived");
        }
        if form == Form::Intake {
            m.extend([15, 0x81, 0]);
        } else {
            m.extend([15, 0x83, 1, 0x58, 32]);
            m.extend(Q);
            m.extend([0x58, 32]);
            m.extend([0xcd; 32]);
        }
        m
    }

    fn replace(bytes: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
        let i = bytes.windows(old.len()).position(|s| s == old).unwrap();
        [&bytes[..i], new, &bytes[i + old.len()..]].concat()
    }

    #[test]
    fn forms_and_commitments() {
        for form in [Form::Original, Form::Derived, Form::Intake] {
            let m = parse(&fixture(form)).unwrap();
            assert_eq!(m.form, form);
            assert_eq!(m.scope, Audience::Full);
            assert_eq!((m.case, m.root.as_str()), (1, "R0"));
            assert_eq!(m.omissions.len(), 5);
            assert_eq!(m.entries["roles/d1.cbor"].role, Some(Role::D1));
            assert_eq!(m.entries["roles/d1.cbor"].digest, "ef".repeat(32));
            assert_eq!(m.question.is_some(), form != Form::Intake);
            assert_eq!(m.result, (form != Form::Intake).then(|| "cd".repeat(32)));
        }
    }

    #[test]
    fn strict_dictionary_bounds_and_truncation() {
        let bytes = fixture(Form::Original);
        for end in 0..bytes.len() {
            assert!(parse(&bytes[..end]).is_err());
        }
        for bad in [
            replace(&bytes, &[0xaf], &[0xbf]),
            replace(&bytes, &[0xaf], &[0xb8, 15]),
            replace(&bytes, &[0xaf, 1], &[0xaf, 2]),
            replace(&bytes, &[0xaf, 1], &[0xaf, 0x18, 1]),
            replace(&bytes, &[12, 0x83], &[12, 0x8e]),
            replace(&bytes, b"Q1\x62Q2", b"Q2\x62Q1"),
            replace(&bytes, b"Reader1", b"Reader2"),
            replace(&bytes, b"R0", b"RL"),
            replace(
                &bytes,
                b"raw\x62d1\x01\x01",
                b"raw\x62d1\x01\x1a\x02\x00\x00\x01",
            ),
            replace(
                &bytes,
                b"role\x62d1\x01\x01",
                b"role\x62d1\x01\x1a\x08\x00\x00\x00",
            ),
            replace(&bytes, b"\x68Original", b"\x66Report"),
            [&bytes[..], &[0]].concat(),
        ] {
            assert!(parse(&bad).is_err());
        }
    }

    #[test]
    fn reject_aliases_bad_edges_omissions_and_false_commitments() {
        let bytes = fixture(Form::Original);
        for bad in [
            replace(&bytes, b"objects/ab", b"objects/AB"),
            replace(&bytes, b"roles/d1.cbor", b"roles/f1.cbor"),
            replace(&bytes, b"\x88\x6droles/d1.cbor", b"\x88\x6droles/D1.cbor"),
            replace(&bytes, b"\x82\x62d1\x62r1", b"\x82\x62o1\x62r1"),
            replace(
                &bytes,
                b"r1\x81\x78\x48objects/ab",
                b"r1\x81\x78\x48objects/cd",
            ),
            replace(&bytes, b"\x62f1", b"\x62d1"),
            replace(&bytes, b"\x62f1", b"\x62i1"),
            replace(&bytes, b"missing", b"unknown"),
            replace(&bytes, &Q, &[0; 32]),
            replace(&bytes, &[0xcd; 32], &[0; 32]),
            replace(&bytes, b"\x68Original", b"\x67Derived"),
        ] {
            assert!(parse(&bad).is_err());
        }
        let mut hidden = fixture(Form::Derived);
        hidden.truncate(hidden.len() - 70);
        hidden.extend([0x81, 0]);
        assert!(parse(&hidden).is_err());
    }

    #[test]
    fn novel_case_binds_revision_without_a_fixture_lookup() {
        let original = fixture(Form::Intake);
        let changed = replace(
            &original,
            b"\x62S1\x01\x05\x62R0",
            b"\x62S1\x19\x0d\x80\x05\x66Rx3456",
        );
        let changed = replace(&changed, b"\x62r1", b"\x66rx3456");
        assert_eq!(parse(&changed).unwrap().case, 3456);
        assert!(parse(&replace(&changed, b"rx3456", b"rx3457")).is_err());
        assert!(parse(&replace(&changed, b"Rx3456", b"Rx3457")).is_err());
    }
}
