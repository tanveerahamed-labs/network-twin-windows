//! Orders 1.0 role decoding. A derived ledger records exclusions without
//! supplying the omitted bytes. Only an Original replay can reclassify them.
#![forbid(unsafe_code)]

use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    net::Ipv4Addr,
};
use twin_core::{
    CONFIG, Counts, Diagnostic, EVENT, Fact, KNOWN, MAX_CELL, MAX_LINE, MAX_ROWS, Member,
    REPLY_LIMIT, Role, Row, Sheet, Valid, clock,
    columns::{self, NetworkFields},
    reason, utc, wire,
};

/// The caller budgets the whole inventory separately and verifies authority.
/// Charge physical rows across roles, committing the charge only on success.
pub(crate) fn parse(
    role: Role,
    bytes: &[u8],
    remaining: &mut usize,
) -> Result<(Sheet, reason::Origin)> {
    ensure!(bytes.len() <= REPLY_LIMIT, "role exceeds transfer limit");
    ensure!(*remaining <= MAX_ROWS, "invalid shared row budget");
    let mut d = Decoder(bytes);
    d.map(10)?;
    d.key(1)?;
    d.literal(role.id())?;
    d.key(2)?;
    d.literal("orders1")?;
    d.key(3)?;
    d.literal(role.kind())?;
    d.key(4)?;
    let revision = d.text()?;
    d.key(5)?;
    d.strings(role.scope())?;
    d.key(6)?;
    let at = if role == Role::O1 { EVENT } else { CONFIG };
    ensure!(d.instant()? == at, "wrong observation time");
    d.key(7)?;
    ensure!(d.instant()? == KNOWN, "wrong knowledge time");
    d.key(8)?;
    let (origin, counts) = d.coverage(role, revision)?;
    let left = remaining
        .checked_sub(counts.received as usize)
        .context("combined physical row limit exceeded")?;
    d.key(9)?;
    d.array(counts.admitted as usize)?;
    let mut rows = Vec::new();
    let mut previous = 0;
    for _ in 0..counts.admitted {
        let row = d.row(role, revision)?;
        ensure!(
            previous < row.ordinal && row.ordinal <= counts.received,
            "invalid physical ordinal"
        );
        previous = row.ordinal;
        rows.push(row);
    }
    d.key(10)?;
    let n = d.length(4, 2 * counts.received as usize)?;
    let mut diagnostics = Vec::new();
    for _ in 0..n {
        d.array(3)?;
        let ordinal = d.counter()?;
        let label = d.text()?;
        ensure!(label.len() <= 9, "invalid diagnostic reason");
        let key = u8::try_from(d.head(0)?)?;
        diagnostics.push(Diagnostic::new(ordinal, key, label));
    }
    ensure!(d.0.is_empty(), "trailing role data");
    let sheet = Sheet {
        role,
        sha256: String::new(),
        bytes: 0,
        unbound: None,
        lines: Vec::new(),
        rows,
        diagnostics,
        counts,
    };
    check_ledger(&sheet, at)?;
    let closed = origin.terminal
        && origin.expected == Some(sheet.counts.distinct)
        && sheet.counts.received == sheet.counts.admitted
        && sheet.diagnostics.is_empty();
    ensure!(closed == origin.closed, "inconsistent coverage state");
    *remaining = left;
    Ok((sheet, origin))
}

// The schema fixes all nesting. There is no recursive skip or arbitrary
// value tree, including for data that will be checked by re-encoding.
struct Decoder<'a>(&'a [u8]);

impl<'a> Decoder<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (bytes, rest) = self.0.split_at_checked(n).context("truncated role")?;
        self.0 = rest;
        Ok(bytes)
    }

    fn head(&mut self, major: u8) -> Result<u64> {
        let h = self.take(1)?[0];
        ensure!(h >> 5 == major, "wrong CBOR type");
        let (n, min) = match h & 31 {
            n @ 0..=23 => return Ok(n.into()),
            24 => (u64::from(self.take(1)?[0]), 24),
            25 => (u16::from_be_bytes(self.take(2)?.try_into()?) as u64, 256),
            26 => (u32::from_be_bytes(self.take(4)?.try_into()?) as u64, 65_536),
            27 => (u64::from_be_bytes(self.take(8)?.try_into()?), 1 << 32),
            _ => bail!("indefinite or reserved CBOR encoding"),
        };
        ensure!(n >= min, "nonpreferred CBOR width");
        Ok(n)
    }

    fn length(&mut self, major: u8, limit: usize) -> Result<usize> {
        let n = usize::try_from(self.head(major)?)?;
        ensure!(n <= limit, "role field exceeds limit");
        Ok(n)
    }

    fn counter(&mut self) -> Result<u32> {
        Ok(self.length(0, MAX_ROWS)? as u32)
    }

    fn key(&mut self, n: u64) -> Result<()> {
        ensure!(self.head(0)? == n, "unexpected key or tag");
        Ok(())
    }

    fn map(&mut self, n: u64) -> Result<()> {
        ensure!(self.head(5)? == n, "unexpected map size");
        Ok(())
    }

    fn array(&mut self, n: usize) -> Result<()> {
        ensure!(self.head(4)? == n as u64, "unexpected array size");
        Ok(())
    }

    fn text(&mut self) -> Result<&'a str> {
        let n = self.length(3, MAX_CELL)?;
        let bytes = self.take(n)?;
        ensure!(
            !bytes.is_empty()
                && bytes
                    .iter()
                    .all(|b| b.is_ascii_graphic() && !matches!(*b, b',' | b'"' | b'?')),
            "invalid Orders text"
        );
        Ok(std::str::from_utf8(bytes)?)
    }

    fn literal(&mut self, expected: &str) -> Result<()> {
        ensure!(self.text()? == expected, "wrong Orders token");
        Ok(())
    }

    fn strings(&mut self, expected: &[&str]) -> Result<()> {
        self.array(expected.len())?;
        for s in expected {
            self.literal(s)?;
        }
        Ok(())
    }

    fn instant(&mut self) -> Result<u32> {
        let ns = self.head(0)?;
        ensure!((utc(0)..utc(86_400)).contains(&ns), "wrong Orders date");
        let sec = ((ns - utc(0)) / 1_000_000_000) as u32;
        ensure!(utc(sec) == ns, "subsecond time outside profile");
        Ok(sec)
    }

    fn coverage(&mut self, role: Role, revision: &str) -> Result<(reason::Origin, Counts)> {
        self.array(8)?;
        let cut = self.text()?;
        if revision == "r1" {
            ensure!(cut == role.cut(), "wrong source cut");
        } else {
            let n = revision.strip_prefix("rx").context("invalid revision")?;
            ensure!(
                !n.starts_with('0')
                    && n.bytes().all(|b| b.is_ascii_digit())
                    && n.parse::<u64>().is_ok()
                    && cut.strip_prefix("Cx") == Some(n),
                "invalid revision and cut pair"
            );
        }
        self.literal("full")?;
        self.literal("none")?;
        self.array(1)?;
        self.key(1)?;
        let terminal = match self.take(1)?[0] {
            0xf4 => false,
            0xf5 => true,
            _ => bail!("invalid terminal flag"),
        };
        ensure!(role != Role::O1 || !terminal, "event total must stay open");
        let closed = match self.text()? {
            "closed" => true,
            "subset" => false,
            _ => bail!("invalid coverage state"),
        };
        let expected = if terminal {
            self.array(2)?;
            self.key(0)?;
            Some(self.counter()?)
        } else {
            self.array(1)?;
            self.key(2)?;
            None
        };
        self.array(7)?;
        let counts = Counts {
            received: self.counter()?,
            rejected: self.counter()?,
            late: self.counter()?,
            withheld: self.counter()?,
            duplicates: self.counter()?,
            admitted: self.counter()?,
            distinct: self.counter()?,
        };
        // One full, unfiltered, known-in-time source per role. Late or
        // inaccessible sources are omissions, never synthetic row gaps.
        ensure!(
            counts.balanced() && counts.late == 0 && counts.withheld == 0,
            "inconsistent role counts"
        );
        Ok((
            reason::Origin {
                matched: false,
                revision: revision.into(),
                cut: cut.into(),
                known: Some(KNOWN),
                terminal,
                expected,
                closed,
            },
            counts,
        ))
    }

    fn row(&mut self, role: Role, revision: &str) -> Result<Row> {
        let start = self.0;
        self.map(match role {
            Role::I1 => 12,
            Role::O1 => 14,
            _ => 7,
        })?;
        self.key(1)?;
        let id = self.text()?;
        self.key(2)?;
        self.array(4)?;
        let subject = (self.text()?, self.text()?, self.text()?);
        let mut parents = [""; 3];
        let n = self.length(4, parents.len())?;
        for item in &mut parents[..n] {
            *item = self.text()?;
        }
        self.key(3)?;
        let time = match role {
            Role::F1 | Role::L1 | Role::O1 => {
                self.array(2)?;
                self.key(0)?;
                Valid::Point(self.instant()?)
            }
            Role::I1 | Role::W1 | Role::D1 => {
                self.array(3)?;
                self.key(1)?;
                Valid::Span(self.instant()?, self.instant()?)
            }
        };
        self.key(4)?;
        self.array(3)?;
        self.literal(role.id())?;
        self.literal(revision)?;
        let ordinal = self.counter()?;
        let fact = self.fact(role, time, id)?;
        ensure!(
            fact.subject() == (subject.0, subject.1, subject.2, &parents[..n]),
            "subject and data disagree"
        );
        let row = Row {
            ordinal,
            time,
            fact,
        };
        let consumed = &start[..start.len() - self.0.len()];
        ensure!(
            row.id() == id && wire::row_bytes(&row, revision).as_slice() == consumed,
            "row or locator does not reproduce"
        );
        Ok(row)
    }

    fn value(&mut self, key: u64) -> Result<()> {
        self.key(key)?;
        self.array(2)?;
        self.key(0)
    }

    fn cell(&mut self, key: u64) -> Result<&'a str> {
        self.value(key)?;
        self.text()
    }

    fn port(&mut self, key: u64) -> Result<String> {
        self.value(key)?;
        Ok(u16::try_from(self.head(0)?)?.to_string())
    }

    fn ip(&mut self, key: u64) -> Result<String> {
        self.value(key)?;
        ensure!(self.head(2)? == 4, "wrong IPv4 width");
        let octets: [u8; 4] = self.take(4)?.try_into()?;
        Ok(Ipv4Addr::from(octets).to_string())
    }

    fn listener(&mut self, id: &str) -> Result<[&'static str; 3]> {
        self.key(11)?;
        match self.head(4)? {
            2 => {
                self.key(0)?;
                let target = ["ADC1", "P", "L"];
                self.strings(&target)?;
                Ok(target)
            }
            3 => {
                self.key(2)?;
                self.literal("no-binding")?;
                self.strings(&[id])?;
                Ok(["?"; 3])
            }
            _ => bail!("invalid event reference"),
        }
    }

    fn fact(&mut self, role: Role, time: Valid, id: &str) -> Result<Fact> {
        let (start, end) = match time {
            Valid::Point(at) => (clock(at), String::new()),
            Valid::Span(a, b) => (clock(a), clock(b)),
        };
        let check = |fields: &[&str]| -> Result<NetworkFields> {
            let width = fields.iter().map(|s| s.len()).sum::<usize>() + fields.len() - 1;
            ensure!(width <= MAX_LINE, "row exceeds logical line limit");
            let (valid, network) = columns::validate(role, fields)
                .map_err(|_| anyhow::anyhow!("inadmissible Orders fields"))?;
            ensure!(valid == time, "validity mismatch");
            Ok(network)
        };
        Ok(match role {
            Role::D1 => {
                let service = self.cell(10)?;
                let owner = self.cell(11)?;
                let listener = self.cell(12)?;
                check(&[service, owner, "ADC1", "P", listener, &start, &end])?;
                Fact::Owner {
                    owner: owner.into(),
                }
            }
            Role::F1 => {
                check(&[self.cell(10)?, self.cell(11)?, self.cell(12)?, &start])?;
                Fact::Firewall
            }
            Role::L1 => {
                let pool = self.cell(10)?;
                let native = self.cell(11)?;
                let instance = self.cell(12)?;
                check(&["ADC1", "P", "L", pool, native, instance, &start])?;
                Fact::Member(Member {
                    native: native.into(),
                    instance: instance.into(),
                })
            }
            Role::W1 => {
                let native = self.cell(10)?;
                let workload = self.cell(11)?;
                let instance = self.cell(12)?;
                check(&[
                    "ADC1", "P", "Shop", native, instance, workload, &start, &end,
                ])?;
                Fact::Binding {
                    member: Member {
                        native: native.into(),
                        instance: instance.into(),
                    },
                    workload: workload.into(),
                }
            }
            Role::I1 => {
                let adc = self.cell(10)?;
                let partition = self.cell(11)?;
                let listener = self.cell(12)?;
                let dns = self.cell(13)?;
                let protocol = self.cell(14)?;
                let port = self.port(15)?;
                let vip = self.ip(16)?;
                let realm = self.cell(17)?;
                let NetworkFields::Listener { port, vip } = check(&[
                    adc, partition, listener, dns, protocol, &port, &vip, realm, &start, &end,
                ])?
                else {
                    bail!("unexpected listener shape")
                };
                Fact::Listener {
                    dns: dns.into(),
                    protocol: protocol.into(),
                    port,
                    vip,
                    realm: realm.into(),
                }
            }
            Role::O1 => {
                let observer = self.cell(10)?;
                let [adc, partition, listener] = self.listener(id)?;
                let event = self.cell(12)?;
                let direction = self.cell(13)?;
                let realm = self.cell(14)?;
                let src = self.ip(15)?;
                let sport = self.port(16)?;
                let dst = self.ip(17)?;
                let dport = self.port(18)?;
                let protocol = self.cell(19)?;
                let NetworkFields::Observation {
                    bound,
                    src,
                    sport,
                    dst,
                    dport,
                } = check(&[
                    observer, event, adc, partition, listener, direction, realm, &src, &sport,
                    &dst, &dport, protocol, &start,
                ])?
                else {
                    bail!("unexpected observation shape")
                };
                Fact::Frontend {
                    event: event.into(),
                    bound,
                    realm: realm.into(),
                    src,
                    sport,
                    dst,
                    dport,
                    protocol: protocol.into(),
                }
            }
        })
    }
}

// A missing event reference cannot contradict a known reference by itself.
// Preserve it in duplicate equality, but compare only asserted tuple fields
// for a conflict within a single observer-qualified event.
fn compatible<'a>(a: &'a Fact, b: &'a Fact) -> bool {
    let tuple = |fact: &'a Fact| match fact {
        Fact::Frontend {
            event,
            realm,
            src,
            sport,
            dst,
            dport,
            protocol,
            ..
        } => Some((event, realm, src, sport, dst, dport, protocol)),
        _ => None,
    };
    a == b || matches!((tuple(a), tuple(b)), (Some(x), Some(y)) if x == y)
}

fn possible_rejection(role: Role, d: &Diagnostic) -> bool {
    let numeric = matches!((role, d.key), (Role::I1, 15 | 16) | (Role::O1, 15..=18));
    let reference = role == Role::O1 && d.key == 11;
    match d.reason.as_str() {
        "syntax" => matches!(d.key, 0 | 3) || numeric || reference,
        "range" => d.key == 3 || numeric,
        "scope" => d.key == 0 || reference,
        _ => false,
    }
}

fn check_ledger(sheet: &Sheet, at: u32) -> Result<()> {
    let counts = &sheet.counts;
    let mut seen = BTreeSet::new();
    let mut subjects = BTreeMap::new();
    let mut old_listener = None;
    let mut historical_conflict = false;
    for row in &sheet.rows {
        ensure!(seen.insert((row.time, &row.fact)), "repeated admitted row");
        let (first, conflict) = subjects.entry(row.fact.subject()).or_insert((None, false));
        if sheet.role == Role::I1 && row.time.at(EVENT) {
            let first = old_listener.get_or_insert(&row.fact);
            historical_conflict |= !compatible(first, &row.fact);
        }
        if row.time.at(at) {
            let prior = first.get_or_insert(&row.fact);
            *conflict |= !compatible(prior, &row.fact);
        }
    }
    ensure!(
        subjects.len() == counts.distinct as usize,
        "wrong distinct count"
    );

    // Consume the only valid order directly. Conflict key 0 precedes
    // unbound key 11 for an event with both. A join conflict is never a
    // role diagnostic. No sorting, quadratic pairing, or gap skipping.
    let mut rows = sheet.rows.iter().peekable();
    let mut diagnostics = sheet.diagnostics.iter();
    let mut admitted = 0;
    let mut duplicates = 0;
    let mut rejected = 0;
    for ordinal in 1..=counts.received {
        if let Some(row) = rows.next_if(|row| row.ordinal == ordinal) {
            admitted += 1;
            if (row.time.at(at) && subjects[&row.fact.subject()].1)
                || (historical_conflict && row.time.at(EVENT))
            {
                let key = if matches!(sheet.role, Role::D1 | Role::W1) {
                    11
                } else {
                    0
                };
                ensure!(
                    diagnostics.next() == Some(&Diagnostic::new(ordinal, key, "conflict")),
                    "active conflict diagnostic mismatch"
                );
            }
            if matches!(row.fact, Fact::Frontend { bound: false, .. }) {
                ensure!(
                    diagnostics.next() == Some(&Diagnostic::new(ordinal, 11, "unbound")),
                    "unbound diagnostic mismatch"
                );
            }
        } else {
            let d = diagnostics.next().context("unaccounted physical row")?;
            ensure!(d.ordinal == ordinal, "missing or unordered exclusion");
            if d.reason == "duplicate" {
                ensure!(d.key == 0 && admitted != 0, "impossible duplicate");
                duplicates += 1;
            } else {
                ensure!(possible_rejection(sheet.role, d), "impossible rejection");
                rejected += 1;
            }
        }
    }
    ensure!(
        rows.next().is_none()
            && diagnostics.next().is_none()
            && admitted == counts.admitted
            && duplicates == counts.duplicates
            && rejected == counts.rejected,
        "unreconciled role ledger"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Construct tiny independent envelopes. The test payloads include new
    // identities, source gaps and competing assertions outside the examples.
    fn envelope(
        role: Role,
        rows: &[Row],
        counts: [u8; 7],
        diagnostics: &[(u8, &str, u8)],
        expected: Option<u8>,
        closed: bool,
    ) -> Vec<u8> {
        fn t(v: &mut Vec<u8>, s: &str) {
            assert!(s.len() <= 23);
            v.push(0x60 + s.len() as u8);
            v.extend(s.as_bytes());
        }
        let mut v = vec![0xaa, 1];
        t(&mut v, role.id());
        v.push(2);
        t(&mut v, "orders1");
        v.push(3);
        t(&mut v, role.kind());
        v.push(4);
        t(&mut v, "rx2501");
        v.extend([5, 0x80 + role.scope().len() as u8]);
        for s in role.scope() {
            t(&mut v, s);
        }
        v.extend([6, 0x1b]);
        v.extend(utc(if role == Role::O1 { EVENT } else { CONFIG }).to_be_bytes());
        v.extend([7, 0x1b]);
        v.extend(utc(KNOWN).to_be_bytes());
        v.extend([8, 0x88]);
        for s in ["Cx2501", "full", "none"] {
            t(&mut v, s);
        }
        v.extend([0x81, 1, if expected.is_some() { 0xf5 } else { 0xf4 }]);
        t(&mut v, if closed { "closed" } else { "subset" });
        match expected {
            Some(n) => v.extend([0x82, 0, n]),
            None => v.extend([0x81, 2]),
        }
        v.push(0x87);
        v.extend(counts);
        v.extend([9, 0x80 + rows.len() as u8]);
        for row in rows {
            v.extend(wire::row_bytes(row, "rx2501"));
        }
        v.extend([10, 0x80 + diagnostics.len() as u8]);
        for &(n, label, key) in diagnostics {
            v.extend([0x83, n]);
            t(&mut v, label);
            v.push(key);
        }
        v
    }

    fn member(ordinal: u32) -> Row {
        Row {
            ordinal,
            time: Valid::Point(CONFIG),
            fact: Fact::Member(Member {
                native: "Zebra".into(),
                instance: "Z-8/team".into(),
            }),
        }
    }

    fn accepted(r: Role, bytes: &[u8]) -> bool {
        let mut budget = MAX_ROWS;
        parse(r, bytes, &mut budget).is_ok()
    }

    #[test]
    fn canonical_only_and_transactional_budget() {
        let bytes = envelope(
            Role::L1,
            &[member(1)],
            [1, 0, 0, 0, 0, 1, 1],
            &[],
            Some(1),
            true,
        );
        let mut left = 1;
        for i in 0..bytes.len() {
            assert!(parse(Role::L1, &bytes[..i], &mut left).is_err());
            assert_eq!(left, 1);
        }
        for (offset, replace) in [(0, 0xbf), (1, 2), (5, 1)] {
            let mut bad = bytes.clone();
            bad[offset] = replace;
            assert!(!accepted(Role::L1, &bad));
        }
        for needle in [&b"Shop"[..], b"Zebra", b"l1-1", b"Cx2501", b"rx2501"] {
            let mut bad = bytes.clone();
            let i = bad
                .windows(needle.len())
                .rposition(|s| s == needle)
                .unwrap();
            bad[i] = b'X';
            assert!(!accepted(Role::L1, &bad));
        }
        for stamp in [KNOWN, CONFIG] {
            let mut bad = bytes.clone();
            let i = bad
                .windows(8)
                .position(|s| s == utc(stamp).to_be_bytes())
                .unwrap();
            bad[i + 7] ^= 1;
            assert!(!accepted(Role::L1, &bad));
        }
        let mut wide = bytes.clone();
        wide.insert(1, 0x18);
        assert!(!accepted(Role::L1, &wide));
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(!accepted(Role::L1, &extra));
        assert!(!accepted(Role::W1, &bytes));
        let (s, origin) = parse(Role::L1, &bytes, &mut left).unwrap();
        assert_eq!(left, 0);
        assert!(parse(Role::L1, &bytes, &mut left).is_err());
        assert!(origin.closed && !origin.matched);
        assert!(s.lines.is_empty() && s.sha256.is_empty() && s.bytes == 0);
        assert_eq!(s.rows, vec![member(1)]);
    }

    #[test]
    fn reconcile_every_omitted_ordinal() {
        let make = |ds: &[(u8, &str, u8)]| {
            envelope(
                Role::L1,
                &[member(2)],
                [3, 1, 0, 0, 1, 1, 1],
                ds,
                Some(2),
                false,
            )
        };
        let mut left = 3;
        let (s, _) = parse(
            Role::L1,
            &make(&[(1, "syntax", 0), (3, "duplicate", 0)]),
            &mut left,
        )
        .unwrap();
        assert_eq!(left, 0);
        assert_eq!(s.rows[0].ordinal, 2);
        for ds in [
            [(1, "duplicate", 0), (3, "syntax", 0)],
            [(1, "syntax", 0), (2, "duplicate", 0)],
            [(1, "range", 11), (3, "duplicate", 0)],
            [(1, "syntax", 0), (3, "duplicate", 11)],
            [(3, "duplicate", 0), (1, "syntax", 0)],
        ] {
            assert!(!accepted(Role::L1, &make(&ds)));
        }
        assert!(!accepted(Role::L1, &make(&[(1, "syntax", 0)])));
        let repeated = envelope(
            Role::L1,
            &[member(1), member(2)],
            [2, 0, 0, 0, 0, 2, 1],
            &[],
            Some(1),
            true,
        );
        assert!(!accepted(Role::L1, &repeated));
    }

    #[test]
    fn empty_requires_terminal_proof_and_consistent_expected_count() {
        for (expected, closed, ok) in [
            (None, false, true),
            (Some(0), true, true),
            (Some(0), false, false),
            (None, true, false),
            (Some(1), true, false),
        ] {
            let b = envelope(Role::L1, &[], [0; 7], &[], expected, closed);
            assert_eq!(accepted(Role::L1, &b), ok);
        }
    }

    #[test]
    fn unbound_has_exactly_one_self_reference_and_diagnostic() {
        let row = Row {
            ordinal: 1,
            time: Valid::Point(EVENT),
            fact: Fact::Frontend {
                event: "Another".into(),
                bound: false,
                realm: "W".into(),
                src: [198, 51, 100, 1],
                sport: 65535,
                dst: [192, 0, 2, 17],
                dport: 443,
                protocol: "TCP".into(),
            },
        };
        let make = |ds: &[(u8, &str, u8)]| {
            envelope(
                Role::O1,
                std::slice::from_ref(&row),
                [2, 0, 0, 0, 1, 1, 1],
                ds,
                None,
                false,
            )
        };
        let mut b = make(&[(1, "unbound", 11), (2, "duplicate", 0)]);
        assert!(accepted(Role::O1, &b));
        let id = b.windows(4).rposition(|s| s == b"o1-1").unwrap();
        b[id + 3] = b'2';
        assert!(!accepted(Role::O1, &b));
        assert!(!accepted(Role::O1, &make(&[(2, "duplicate", 0)])));
        assert!(!accepted(
            Role::O1,
            &make(&[(1, "conflict", 18), (2, "duplicate", 0)])
        ));
    }

    #[test]
    fn derive_active_conflict_and_respect_half_open_end() {
        let binding = |ordinal, name: &str, time| Row {
            ordinal,
            time,
            fact: Fact::Binding {
                member: Member {
                    native: "M".into(),
                    instance: "I".into(),
                },
                workload: name.into(),
            },
        };
        let make = |until, ds: &[(u8, &str, u8)]| {
            let rows = [
                binding(1, "WA", Valid::Span(CONFIG - 60, until)),
                binding(2, "WC", Valid::Span(CONFIG, CONFIG + 60)),
            ];
            envelope(
                Role::W1,
                &rows,
                [2, 0, 0, 0, 0, 2, 1],
                ds,
                Some(1),
                ds.is_empty(),
            )
        };
        let conflicts = [(1, "conflict", 11), (2, "conflict", 11)];
        assert!(accepted(Role::W1, &make(CONFIG + 1, &conflicts)));
        assert!(!accepted(Role::W1, &make(CONFIG + 1, &[])));
        assert!(accepted(Role::W1, &make(CONFIG, &[])));
        assert!(!accepted(Role::W1, &make(CONFIG, &conflicts)));
    }
}
