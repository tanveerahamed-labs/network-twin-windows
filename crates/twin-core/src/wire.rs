//! Exact, deterministic bytes for the published unsigned training corpus.
//! This is a writer, not a general-purpose parser. The exercising reader
//! compares every byte to a fresh reconstruction on an independent selection.
use crate::{
    reason::{Field, Inspection, State},
    *,
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
type Bytes = Vec<u8>;
pub type Inventory = BTreeMap<String, Bytes>;
fn head(major: u8, v: u64) -> Bytes {
    let mut out = Vec::new();
    push_head(&mut out, major, v);
    out
}
fn push_head(out: &mut Bytes, major: u8, v: u64) {
    let hi = major << 5;
    match v {
        0..=23 => out.push(hi + v as u8),
        24..=255 => out.extend([hi + 24, v as u8]),
        256..=65535 => {
            out.push(hi + 25);
            out.extend((v as u16).to_be_bytes())
        }
        65536..=4294967295 => {
            out.push(hi + 26);
            out.extend((v as u32).to_be_bytes())
        }
        _ => {
            out.push(hi + 27);
            out.extend(v.to_be_bytes())
        }
    }
}
fn u(n: u64) -> Bytes {
    head(0, n)
}
fn b(bytes: &[u8]) -> Bytes {
    let mut v = head(2, bytes.len() as u64);
    v.extend(bytes);
    v
}
fn t(s: &str) -> Bytes {
    let mut v = head(3, s.len() as u64);
    v.extend(s.as_bytes());
    v
}
fn hash(data: &[u8]) -> Bytes {
    b(&Sha256::digest(data))
}
fn a<const N: usize>(items: [Bytes; N]) -> Bytes {
    array(items.into_iter())
}
fn array(items: impl ExactSizeIterator<Item = Bytes>) -> Bytes {
    let mut v = head(4, items.len() as u64);
    for x in items {
        v.extend(x)
    }
    v
}
fn strings<T: AsRef<str>>(seq: &[T]) -> Bytes {
    array(seq.iter().map(|s| t(s.as_ref())))
}
fn map(items: Vec<(u64, Bytes)>) -> Bytes {
    let mut v = head(5, items.len() as u64);
    for (id, val) in items {
        v.extend(u(id));
        v.extend(val)
    }
    v
}
fn seqmap<const N: usize>(items: [Bytes; N]) -> Bytes {
    map(items
        .into_iter()
        .enumerate()
        .map(|(j, x)| (j as u64 + 1, x))
        .collect())
}
fn tm(sec: u32) -> Bytes {
    u(utc(sec))
}

/// Worker-local scratch space for the canonical row and its textual identifier.
/// No inputs, locators or previously computed witnesses are cached.
#[derive(Default)]
pub struct RowBuffer {
    bytes: Bytes,
    id: String,
}

struct RowWriter<'a>(&'a mut Bytes);
impl RowWriter<'_> {
    fn uint(&mut self, value: u64) {
        push_head(self.0, 0, value);
    }

    fn array(&mut self, len: usize) {
        push_head(self.0, 4, len as u64);
    }

    fn text(&mut self, text: &str) {
        push_head(self.0, 3, text.len() as u64);
        self.0.extend_from_slice(text.as_bytes());
    }

    fn strings(&mut self, values: &[&str]) {
        self.array(values.len());
        for value in values {
            self.text(value);
        }
    }

    fn missing_ref(&mut self, id: &str) {
        self.array(3);
        self.uint(2);
        self.text("no-binding");
        self.strings(&[id]);
    }
}

impl RowBuffer {
    /// Return exactly one row. Its bytes remain borrowed until the next write.
    pub fn encode(&mut self, row: &Row, revision: &str) -> &[u8] {
        self.bytes.clear();
        self.append(row, revision);
        &self.bytes
    }

    fn append(&mut self, row: &Row, revision: &str) {
        enum Cell<'a> {
            Text(&'a str),
            Port(u16),
            Ip(&'a [u8; 4]),
            Binding(bool),
        }
        use Cell::*;
        // Borrow all variable-size values. The cell slice also determines the
        // definite map length, so adding a cell cannot leave a stale header.
        let cells: &[Cell<'_>] = match &row.fact {
            Fact::Owner { owner } => &[Text("Orders"), Text(owner), Text("L")],
            Fact::Firewall => &[Text("FW1"), Text("W"), Text("firewall")],
            Fact::Listener {
                dns,
                protocol,
                port,
                vip,
                realm,
            } => &[
                Text("ADC1"),
                Text("P"),
                Text("L"),
                Text(dns),
                Text(protocol),
                Port(*port),
                Ip(vip),
                Text(realm),
            ],
            Fact::Member(m) => &[Text("Shop"), Text(&m.native), Text(&m.instance)],
            Fact::Binding { member, workload } => {
                &[Text(&member.native), Text(workload), Text(&member.instance)]
            }
            Fact::Frontend {
                event,
                bound,
                realm,
                src,
                sport,
                dst,
                dport,
                protocol,
            } => &[
                Text("Obs1"),
                Binding(*bound),
                Text(event),
                Text("inbound"),
                Text(realm),
                Ip(src),
                Port(*sport),
                Ip(dst),
                Port(*dport),
                Text(protocol),
            ],
        };
        let role = row.fact.role();
        self.id.clear();
        write!(self.id, "{role}-{}", row.ordinal).expect("writing to String");
        let (kind, name, instance, parents) = row.fact.subject();
        let mut out = RowWriter(&mut self.bytes);
        push_head(out.0, 5, 4 + cells.len() as u64);
        out.uint(1);
        out.text(&self.id);
        out.uint(2);
        out.array(4);
        out.text(kind);
        out.text(name);
        out.text(instance);
        out.strings(parents);
        out.uint(3);
        match row.time {
            Valid::Point(x) => {
                out.array(2);
                out.uint(0);
                out.uint(utc(x));
            }
            Valid::Span(x, y) => {
                out.array(3);
                out.uint(1);
                out.uint(utc(x));
                out.uint(utc(y));
            }
        }
        out.uint(4);
        out.array(3);
        out.text(role.id());
        out.text(revision);
        out.uint(u64::from(row.ordinal));

        for (index, cell) in cells.iter().enumerate() {
            out.uint(10 + index as u64);
            // A missing binding carries its own status, reason and row ID.
            if !matches!(cell, Binding(false)) {
                out.array(2);
                out.uint(0);
            }
            match cell {
                Text(value) => out.text(value),
                Port(port) => out.uint(u64::from(*port)),
                Ip(ip) => {
                    push_head(out.0, 2, ip.len() as u64);
                    out.0.extend_from_slice(*ip);
                }
                Binding(true) => out.strings(&["ADC1", "P", "L"]),
                Binding(false) => out.missing_ref(&self.id),
            }
        }
    }
}

pub fn row_bytes(row: &Row, revision: &str) -> Bytes {
    let mut buffer = RowBuffer::default();
    buffer.append(row, revision);
    buffer.bytes
}

fn rows_bytes(rows: &[Row], revision: &str) -> Bytes {
    let mut out = RowBuffer::default();
    push_head(&mut out.bytes, 4, rows.len() as u64);
    for row in rows {
        out.append(row, revision);
    }
    out.bytes
}

pub fn role_bytes(r: Role, v: &Inspection) -> Bytes {
    let sheet = &v.sources[&r];
    let src = &v.origin[&r];
    let coverage = a([
        t(&src.cut),
        t("full"),
        t("none"),
        a([u(1)]),
        vec![if src.terminal { 0xf5 } else { 0xf4 }],
        t(if src.closed { "closed" } else { "subset" }),
        src.expected
            .map_or_else(|| a([u(2)]), |n| a([u(0), u(n as u64)])),
        array(sheet.counts.list().into_iter().map(|x| u(x as u64))),
    ]);
    seqmap([
        t(r.id()),
        t("orders1"),
        t(r.kind()),
        t(&src.revision),
        strings(r.scope()),
        tm(if r == Role::O1 { EVENT } else { CONFIG }),
        tm(src.known.expect("paired training authority")),
        coverage,
        rows_bytes(&sheet.rows, &src.revision),
        array(
            sheet
                .diagnostics
                .iter()
                .map(|d| a([u(d.ordinal as u64), t(&d.reason), u(d.key as u64)])),
        ),
    ])
}
fn case(v: &Inspection) -> Result<Bytes> {
    let n = v
        .public_case
        .context("only published synthetic cases support interoperable example bytes")?;
    Ok(if v.scope == Audience::Limited {
        a([t("Limited"), u(1)])
    } else {
        a([t("S1"), u(n as u64)])
    })
}
fn ops(v: &Inspection) -> Bytes {
    if v.scope == Audience::Limited {
        strings(&["Q1"])
    } else {
        strings(&["Q1", "Q2"])
    }
}
fn times(v: &Inspection) -> Bytes {
    if v.scope == Audience::Limited {
        a([tm(CONFIG), tm(v.cutoff)])
    } else {
        a([tm(CONFIG), tm(EVENT), tm(v.cutoff)])
    }
}
fn versions() -> Bytes {
    strings(&["orders1", "reader1", "map1", "eval1", "budget1"])
}
pub fn question(v: &Inspection) -> Result<Bytes> {
    Ok(a([
        t("Q"),
        t("Example"),
        t("N"),
        case(v)?,
        t(&v.title()),
        a([t("Orders"), u(1)]),
        t(v.scope.name()),
        times(v),
        versions(),
        ops(v),
        strings(Role::L1.scope()),
    ]))
}
fn fields(fs: &[Field]) -> Bytes {
    array(fs.iter().map(|f| {
        a([
            t(&f.name),
            t(f.state.label()),
            strings(&f.values),
            strings(&f.witnesses),
        ])
    }))
}
pub fn result(v: &Inspection) -> Result<Bytes> {
    ensure!(
        v.projection_issue.is_none(),
        "compact projection refused for unresolved identifiers"
    );
    let names: &[&str] = if v.scope == Audience::Full {
        &[
            "owner", "firewall", "listener", "members", "bindings", "events",
        ]
    } else {
        &["listener", "members"]
    };
    ensure!(
        v.answers
            .iter()
            .map(|f| f.name.as_str())
            .eq(names.iter().copied()),
        "answer schema mismatch"
    );
    for f in &v.answers {
        ensure!(
            !f.file_only && (f.state != State::Unknown || f.values.is_empty()),
            "inadmissible result"
        );
    }
    let answers = if v.scope == Audience::Full {
        a([
            a([t("Q1"), fields(&v.answers[..5])]),
            a([t("Q2"), fields(&v.answers[5..])]),
        ])
    } else {
        a([a([t("Q1"), fields(&v.answers)])])
    };
    Ok(a([t("R"), hash(&question(v)?), answers]))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Derived,
    Original,
    Intake,
}

pub fn package(v: &Inspection, sources: &Sources, form: Form) -> Result<Inventory> {
    let n = v
        .public_case
        .context("export is limited to a published public training case")?;
    ensure!(
        sources == &exercise::example(n)?,
        "source contents differ from exercise reference"
    );
    // Only raw reader decisions enter re-evaluation. Conflict diagnostics
    // must be independently re-derived and still match the supplied view.
    let mut raw = v.sources.clone();
    for sheet in raw.values_mut() {
        sheet.diagnostics.retain(|d| d.reason != "conflict");
    }
    let rebuilt = reason::inspect(sources, raw, v.mode, v.scope)?;
    ensure!(rebuilt == *v, "inspection differs from fresh evaluation");
    ensure!(
        v.scope != Audience::Limited || form == Form::Derived,
        "restricted operation unavailable"
    );
    ensure!(
        v.projection_issue.is_none() || form == Form::Intake,
        "intake only for ambiguous identity"
    );
    ensure!(
        v.scope
            .roles()
            .iter()
            .copied()
            .filter(|r| sources.contains_key(r))
            .eq(v.sources.keys().copied()),
        "role set mismatch"
    );
    let mut files = Inventory::new();
    let mut entries = BTreeMap::<String, Bytes>::new();
    let mut role_paths = Vec::new();
    for (&r, src) in &v.origin {
        ensure!(src.matched, "unrecognized source card");
        let mut deps = vec![];
        let origin = a([t(r.id()), t(&src.revision)]);
        if form == Form::Original {
            let data = sources[&r].clone();
            let path = format!("objects/{}", digest(&data));
            deps.push(path.clone());
            entries.insert(
                path.clone(),
                a([
                    t(&path),
                    t("raw"),
                    t(r.id()),
                    u(1),
                    u(data.len() as u64),
                    hash(&data),
                    origin.clone(),
                    a([]),
                ]),
            );
            files.insert(path, data);
        }
        let data = role_bytes(r, v);
        let path = format!("roles/{r}.cbor");
        role_paths.push(path.clone());
        entries.insert(
            path.clone(),
            a([
                t(&path),
                t("role"),
                t(r.id()),
                u(1),
                u(data.len() as u64),
                hash(&data),
                origin,
                strings(&deps),
            ]),
        );
        files.insert(path, data);
    }
    let purpose = if form == Form::Intake {
        a([u(0)])
    } else {
        let path = "projection/result.cbor";
        let data = result(v)?;
        let usage = a([u(1), hash(&question(v)?), hash(&data)]);
        entries.insert(
            path.into(),
            a([
                t(path),
                t("result"),
                t(""),
                u(1),
                u(data.len() as u64),
                hash(&data),
                a([t("orders1"), t(&v.title())]),
                strings(&role_paths),
            ]),
        );
        files.insert(path.into(), data);
        usage
    };
    let audience = a([
        t(if v.scope == Audience::Limited {
            "Reader2"
        } else {
            "Reader1"
        }),
        t(v.scope.name()),
        u(1),
    ]);
    let manifest = seqmap([
        a([u(1), u(0)]),
        t("Example"),
        t("N"),
        case(v)?,
        t(&v.title()),
        a([t("Orders"), u(1)]),
        a([t("Training"), t("T1")]),
        audience,
        times(v),
        versions(),
        ops(v),
        array(entries.into_values()),
        array(v.omissions.iter().map(|(r, why)| a([t(r.id()), t(why)]))),
        t(if form == Form::Original {
            "Original"
        } else {
            "Derived"
        }),
        purpose,
    ]);
    files.insert("manifest.cbor".into(), manifest);
    Ok(files)
}
#[cfg(test)]
mod tests {
    use super::*;

    // R4 assembled each CBOR item separately. Keep that implementation in
    // tests so the production writer cannot become its own byte oracle.
    fn value(payload: Bytes) -> Bytes {
        a([u(0), payload])
    }
    fn text(s: &str) -> Bytes {
        value(t(s))
    }
    fn missing_ref(id: &str) -> Bytes {
        a([u(2), t("no-binding"), a([t(id)])])
    }
    fn original_row_bytes(row: &Row, revision: &str) -> Bytes {
        let id = row.id();
        let (kind, name, instance, parents) = row.fact.subject();
        let valid = match row.time {
            Valid::Point(x) => a([u(0), tm(x)]),
            Valid::Span(x, y) => a([u(1), tm(x), tm(y)]),
        };
        let mut keys = vec![
            (1, t(&id)),
            (2, a([t(kind), t(name), t(instance), strings(parents)])),
            (3, valid),
            (
                4,
                a([t(row.fact.role().id()), t(revision), u(row.ordinal as u64)]),
            ),
        ];
        let cells = match &row.fact {
            Fact::Owner { owner } => vec![text("Orders"), text(owner), text("L")],
            Fact::Firewall => vec![text("FW1"), text("W"), text("firewall")],
            Fact::Listener {
                dns,
                protocol,
                port,
                vip,
                realm,
            } => vec![
                text("ADC1"),
                text("P"),
                text("L"),
                text(dns),
                text(protocol),
                value(u(*port as u64)),
                value(b(vip)),
                text(realm),
            ],
            Fact::Member(m) => vec![text("Shop"), text(&m.native), text(&m.instance)],
            Fact::Binding { member, workload } => {
                vec![text(&member.native), text(workload), text(&member.instance)]
            }
            Fact::Frontend {
                event,
                bound,
                realm,
                src,
                sport,
                dst,
                dport,
                protocol,
            } => vec![
                text("Obs1"),
                if *bound {
                    value(strings(&["ADC1", "P", "L"]))
                } else {
                    missing_ref(&id)
                },
                text(event),
                text("inbound"),
                text(realm),
                value(b(src)),
                value(u(*sport as u64)),
                value(b(dst)),
                value(u(*dport as u64)),
                text(protocol),
            ],
        };
        keys.extend(
            cells
                .into_iter()
                .enumerate()
                .map(|(j, x)| (j as u64 + 10, x)),
        );
        map(keys)
    }

    fn assert_binding_cells(encoded: &[u8], member: &Member, workload: &str) {
        // Check just the three cells. Changing the member in the input also
        // changes the subject and could hide a writer that duplicates a cell.
        let fields = [member.native.as_str(), workload, member.instance.as_str()];
        let matches_tail = |[a, b, c]: [&str; 3]| {
            encoded.ends_with(&[u(10), text(a), u(11), text(b), u(12), text(c)].concat())
        };
        assert!(matches_tail(fields));
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            let mut swapped = fields;
            swapped.swap(i, j);
            assert!(!matches_tail(swapped));
            let mut duplicated = fields;
            duplicated[i] = fields[j];
            assert!(!matches_tail(duplicated));
            let mut duplicated = fields;
            duplicated[j] = fields[i];
            assert!(!matches_tail(duplicated));
        }
    }

    #[test]
    fn reusable_and_owned_rows_match_original_bytes_for_every_fact() {
        let mut scratch = RowBuffer::default();
        let mut rows = Vec::new();
        // Cross CBOR widths, decimal ID widths and shrinking writes.
        for (ordinal, len) in [
            (1, 1),
            (9, 23),
            (10, 24),
            (23, 255),
            (24, 256),
            (255, MAX_CELL),
            (256, 2),
            (65_535, 257),
            (65_536, 22),
            (100_000, 5),
            (u32::MAX, 3),
        ] {
            let s = "x".repeat(len);
            let member = Member {
                native: "n".repeat(len),
                instance: "i".repeat(len),
            };
            let event = |bound| Fact::Frontend {
                event: s.clone(),
                bound,
                realm: "W".into(),
                src: [192, 0, 2, 99],
                sport: 256,
                dst: [198, 51, 100, 1],
                dport: u16::MAX,
                protocol: "tcp".into(),
            };
            for fact in [
                Fact::Owner { owner: s.clone() },
                Fact::Listener {
                    dns: s.clone(),
                    protocol: "udp".into(),
                    port: 24,
                    vip: [203, 0, 113, 2],
                    realm: "W".into(),
                },
                Fact::Member(member.clone()),
                Fact::Binding {
                    member,
                    workload: "w".repeat(len),
                },
                event(true),
                event(false),
                Fact::Firewall,
            ] {
                let time = match fact.role() {
                    Role::O1 => Valid::Point(EVENT),
                    Role::L1 | Role::F1 => Valid::Point(CONFIG),
                    _ => Valid::Span(0, 86_399),
                };
                let row = Row {
                    ordinal,
                    time,
                    fact,
                };
                for revision in ["file", s.as_str(), "r1"] {
                    let original = original_row_bytes(&row, revision);
                    let encoded = scratch.encode(&row, revision);
                    assert_eq!(encoded, original.as_slice());
                    assert_eq!(row_bytes(&row, revision), original);
                    if let Fact::Binding { member, workload } = &row.fact {
                        assert_binding_cells(encoded, member, workload);
                    }
                }
                rows.push(row);
            }
        }
        for count in [0, 1, 23, 24, rows.len()] {
            let batch = &rows[..count];
            assert_eq!(
                rows_bytes(batch, "r1"),
                array(batch.iter().map(|r| original_row_bytes(r, "r1")))
            );
        }
    }

    #[test]
    fn binding_writer_distinguishes_each_empty_cell() {
        // Writer boundaries only. Empty identifiers still fail admission.
        let mut scratch = RowBuffer::default();
        for [native, workload, instance] in [["", "w", "i"], ["n", "", "i"], ["n", "w", ""]] {
            let member = Member {
                native: native.into(),
                instance: instance.into(),
            };
            let row = Row {
                ordinal: 1,
                time: Valid::Span(0, 86_399),
                fact: Fact::Binding {
                    member: member.clone(),
                    workload: workload.into(),
                },
            };
            let encoded = scratch.encode(&row, "file");
            assert_eq!(encoded, original_row_bytes(&row, "file").as_slice());
            assert_binding_cells(encoded, &member, workload);
        }
    }

    #[test]
    fn missing() {
        let mut data = Vec::new();
        RowWriter(&mut data).missing_ref("o1-1");
        assert_eq!(hex::encode(data), "83026a6e6f2d62696e64696e6781646f312d31");
    }
}
