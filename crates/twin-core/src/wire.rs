//! Exact, deterministic bytes for the published unsigned training corpus.
//! This is a writer, not a general-purpose parser. The exercising reader
//! compares every byte to a fresh reconstruction on an independent selection.
use crate::{
    reason::{Field, Inspection, State},
    *,
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
type Bytes = Vec<u8>;
pub type Inventory = BTreeMap<String, Bytes>;
fn head(major: u8, v: u64) -> Bytes {
    let mut out = Vec::new();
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
    out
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
fn value(payload: Bytes) -> Bytes {
    a([u(0), payload])
}
fn text(s: &str) -> Bytes {
    value(t(s))
}
fn tm(sec: u32) -> Bytes {
    u(utc(sec))
}
fn missing_ref(id: &str) -> Bytes {
    a([u(2), t("no-binding"), a([t(id)])])
}
pub fn row_bytes(row: &Row, revision: &str) -> Bytes {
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
        array(sheet.rows.iter().map(|row| row_bytes(row, &src.revision))),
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
    #[test]
    fn missing() {
        assert_eq!(
            hex::encode(super::missing_ref("o1-1")),
            "83026a6e6f2d62696e64696e6781646f312d31"
        );
    }
}
