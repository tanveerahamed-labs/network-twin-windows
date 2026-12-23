//! One fixed Orders question, evaluated on a single immutable observation cut.
use crate::*;
use anyhow::{Result, ensure};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Exact,
    Lower,
    Unknown,
    Conflict,
}
impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Lower => "lower",
            Self::Unknown => "unknown",
            Self::Conflict => "conflict",
        }
    }
}
#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Files,
    Card(u16),
    MatchedOnly,
}
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Origin {
    pub matched: bool,
    pub revision: String,
    pub cut: String,
    pub known: Option<u32>,
    pub terminal: bool,
    pub expected: Option<u32>,
    pub closed: bool,
}
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    pub state: State,
    pub values: Vec<String>,
    pub witnesses: Vec<String>,
    pub file_only: bool,
    pub explanation: String,
}
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Detail {
    pub member: Member,
    pub from: Vec<String>,
    pub workloads: Vec<String>,
    pub mappings: Vec<String>,
}
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct Inspection {
    pub scope: Audience,
    pub mode: Mode,
    pub cutoff: u32,
    pub identity: String,
    pub public_case: Option<u16>,
    pub sources: Inputs,
    pub origin: BTreeMap<Role, Origin>,
    pub omissions: BTreeMap<Role, String>,
    pub answers: Vec<Field>,
    pub members: Vec<Detail>,
    pub join_diagnostics: Vec<Diagnostic>,
    pub units: u64,
    pub projection_issue: Option<String>,
}
impl Inspection {
    pub fn field(&self, name: &str) -> Option<&Field> {
        self.answers.iter().find(|f| f.name == name)
    }
    pub fn title(&self) -> String {
        match self.public_case {
            Some(1) => "R0".into(),
            Some(10) => "RL".into(),
            Some(n) => format!("Rx{n}"),
            None => format!("Local-{}", &self.identity[..12]),
        }
    }
    pub fn presentation(&self) -> String {
        let mut s = format!(
            "Orders  /  {}  /  {}  /  {} UTC  /  cutoff {}\n",
            self.title(),
            self.scope.name(),
            DATE,
            clock(self.cutoff)
        );
        s.push_str(if self.public_case.is_some() {
            "Synthetic exercise. No production verification.\n"
        } else {
            "Local review. File statements cannot establish an external census.\n"
        });
        for f in &self.answers {
            let value = if f.values.is_empty() {
                if f.state == State::Exact {
                    "(empty)".into()
                } else {
                    "-".into()
                }
            } else {
                f.values.join(", ")
            };
            s.push_str(&format!(
                "{} {:<9} {:<8} {}{}  [{}]\n",
                if f.name == "events" { "09:00" } else { "10:00" },
                f.name,
                f.state.label(),
                value,
                if f.file_only { " (file only)" } else { "" },
                f.witnesses.join(", ")
            ));
            s.push_str(&format!("  {}\n", f.explanation));
        }
        s.push_str(&format!(
            "{} logical units. No operational decision.\n",
            self.units
        ));
        if self.projection_issue.is_some() {
            s.push_str("Compact output unavailable. Use full identities.\n")
        }
        s
    }
}

pub fn inspect(files: &Sources, parsed: Inputs, mode: Mode, scope: Audience) -> Result<Inspection> {
    evaluate(
        files,
        parsed,
        mode,
        scope,
        CUTOFF,
        u64::MAX,
        &AtomicBool::new(false),
    )
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fingerprint {
    pub length: u64,
    pub sha256: [u8; 32],
}
impl Fingerprint {
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            length: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
        }
    }
}
pub fn input_identity(files: &Sources, mode: Mode, scope: Audience, cutoff: u32) -> String {
    let stamps = files
        .iter()
        .map(|(r, x)| (*r, Fingerprint::of(x)))
        .collect();
    receipt_identity(&stamps, mode, scope, cutoff)
}
pub fn receipt_identity(
    stamps: &BTreeMap<Role, Fingerprint>,
    mode: Mode,
    scope: Audience,
    cutoff: u32,
) -> String {
    let mut h = Sha256::new();
    h.update(format!("NT1\0{VERSION}\0{mode:?}\0{scope:?}\0{cutoff}\0"));
    for (role, stamp) in stamps {
        h.update(role.id());
        h.update(stamp.length.to_be_bytes());
        h.update(stamp.sha256);
    }
    hex::encode(h.finalize())
}
fn token(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|x| x.is_ascii_alphanumeric() || b"._-".contains(&x))
}
fn state(closed: bool, positive: bool, conflict: bool) -> State {
    if conflict {
        State::Conflict
    } else if closed {
        State::Exact
    } else if positive {
        State::Lower
    } else {
        State::Unknown
    }
}
fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort_unstable();
    v.dedup();
    v
}
fn field(
    name: &str,
    st: State,
    values: Vec<String>,
    witnesses: Vec<String>,
    file_only: bool,
    why: &str,
) -> Field {
    Field {
        name: name.into(),
        state: st,
        values: sorted(values),
        witnesses: sorted(witnesses),
        file_only,
        explanation: why.to_owned(),
    }
}
fn active(s: &Inputs, r: Role, time: u32) -> Vec<&Row> {
    s.get(&r)
        .into_iter()
        .flat_map(|v| &v.rows)
        .filter(|row| row.time.at(time))
        .collect()
}
fn witnessed(s: &Inputs, r: Role, rows: &[&Row]) -> Vec<String> {
    let mut v = vec![];
    if s.get(&r).is_some_and(|s| s.unbound.is_none()) {
        v.push(r.id().to_string());
        v.extend(rows.iter().map(|x| x.id()))
    }
    v
}
fn is_closed(origin: &BTreeMap<Role, Origin>, r: Role) -> bool {
    origin.get(&r).is_some_and(|o| o.closed)
}
fn file_only(origin: &BTreeMap<Role, Origin>, r: Role) -> bool {
    origin.get(&r).is_some_and(|o| !o.matched)
}

fn rendered(row: &Row) -> Result<Vec<String>> {
    use std::net::Ipv4Addr;
    ensure!(
        matches!(row.time, Valid::Point(_))
            == matches!(row.fact.role(), Role::F1 | Role::L1 | Role::O1),
        "time shape outside role"
    );
    match &row.fact {
        Fact::Frontend {
            realm,
            sport,
            dport,
            ..
        } => ensure!(
            realm == "W" && *sport != 0 && *dport != 0,
            "invalid event fields"
        ),
        Fact::Listener { port, .. } => ensure!(*port != 0, "invalid listener port"),
        _ => {}
    }
    let mut out: Vec<String> = match &row.fact {
        Fact::Owner { owner } => vec![
            "Orders".into(),
            owner.clone(),
            "ADC1".into(),
            "P".into(),
            "L".into(),
        ],
        Fact::Firewall => vec!["FW1".into(), "W".into(), "firewall".into()],
        Fact::Listener {
            dns,
            protocol,
            port,
            vip,
            realm,
        } => vec![
            "ADC1".into(),
            "P".into(),
            "L".into(),
            dns.clone(),
            protocol.clone(),
            port.to_string(),
            Ipv4Addr::from(*vip).to_string(),
            realm.clone(),
        ],
        Fact::Member(m) => vec![
            "ADC1".into(),
            "P".into(),
            "L".into(),
            "Shop".into(),
            m.native.clone(),
            m.instance.clone(),
        ],
        Fact::Binding { member, workload } => vec![
            "ADC1".into(),
            "P".into(),
            "Shop".into(),
            member.native.clone(),
            member.instance.clone(),
            workload.clone(),
        ],
        Fact::Frontend {
            event,
            bound,
            realm,
            src,
            sport,
            dst,
            dport,
            protocol,
        } => {
            let [a, p, l] = if *bound {
                ["ADC1", "P", "L"]
            } else {
                ["?", "?", "?"]
            };
            vec![
                "Obs1".into(),
                event.clone(),
                a.into(),
                p.into(),
                l.into(),
                "inbound".into(),
                realm.clone(),
                Ipv4Addr::from(*src).to_string(),
                sport.to_string(),
                Ipv4Addr::from(*dst).to_string(),
                dport.to_string(),
                protocol.clone(),
            ]
        }
    };
    ensure!(
        !out.iter().any(|v| v.is_empty()
            || v.len() > MAX_CELL
            || !v
                .bytes()
                .all(|b| b.is_ascii_graphic() && b != b',' && b != b'"')),
        "inadmissible cell"
    );
    for (i, value) in out.iter().enumerate() {
        ensure!(
            !value.contains('?')
                || matches!(row.fact, Fact::Frontend { bound: false, .. })
                    && (2..5).contains(&i)
                    && value == "?",
            "reserved unknown marker outside the listener triple"
        );
    }
    match row.time {
        Valid::Point(s) => {
            ensure!(
                s == if row.fact.role() == Role::O1 {
                    EVENT
                } else {
                    CONFIG
                },
                "unexpected point"
            );
            out.push(clock(s));
        }
        Valid::Span(a, b) => {
            ensure!(a < b && b < 86400, "invalid interval");
            out.extend([clock(a), clock(b)])
        }
    }
    Ok(out)
}

fn verify_locations(f: &Sheet, data: &[u8]) -> Result<()> {
    let first_end = data
        .iter()
        .position(|&v| v == b'\n')
        .ok_or_else(|| anyhow::anyhow!("no header"))?;
    let first = &data[..first_end];
    let header = first.strip_suffix(b"\r").unwrap_or(first);
    ensure!(
        (header == f.role.header().as_bytes()) == f.unbound.is_none(),
        "header/role disagreement"
    );
    if f.unbound.is_some() {
        ensure!(f.rows.is_empty(), "unbound source cannot admit rows")
    }
    ensure!(
        header.len() <= MAX_LINE && header.split(|&b| b == b',').all(|v| v.len() <= MAX_CELL),
        "header budget exceeded"
    );
    let width = f.role.header().split(',').count();
    let eol: &[u8] = if first.ends_with(b"\r") {
        b"\r\n"
    } else {
        b"\n"
    };
    let mut pos = first_end + 1;
    for line in &f.lines {
        let start = line.line.start as usize;
        let end = line.line.end as usize;
        ensure!(
            start == pos && start <= end && end - start <= MAX_LINE && end <= data.len(),
            "non-contiguous evidence"
        );
        ensure!(
            data.get(end..end + eol.len()) == Some(eol) && !data[start..end].contains(&b'\n'),
            "bad line boundary"
        );
        let mut token_start = start;
        let mut count = 0;
        for field in data[start..end].split(|&b| b == b',') {
            ensure!(field.len() <= MAX_CELL, "field budget exceeded");
            if count <= width {
                let expected = Span {
                    start: token_start as u32,
                    end: (token_start + field.len()) as u32,
                };
                ensure!(
                    line.cells.get(count) == Some(&expected),
                    "raw token range mismatch"
                );
            }
            token_start += field.len() + 1;
            count += 1;
        }
        ensure!(
            line.cells.len() == count.min(width + 1),
            "missing or excess token ranges"
        );
        pos = end + eol.len();
    }
    ensure!(pos == data.len(), "unaccounted evidence");
    let mut subjects = BTreeSet::new();
    for row in &f.rows {
        let loc = &f.lines[row.ordinal as usize - 1];
        let expected = rendered(row)?;
        let mut pos = loc.line.start as usize;
        ensure!(loc.cells.len() == expected.len(), "missing field");
        for (index, (s, c)) in expected.iter().zip(&loc.cells).enumerate() {
            if index > 0 {
                ensure!(data.get(pos) == Some(&b','), "missing field separator");
                pos += 1
            }
            ensure!(
                pos == c.start as usize && data.get(pos..c.end as usize) == Some(s.as_bytes()),
                "cell and observation disagree"
            );
            pos = c.end as usize;
        }
        ensure!(pos == loc.line.end as usize, "row length mismatch");
        subjects.insert(row.fact.subject());
    }
    ensure!(
        subjects.len() == f.counts.distinct as usize,
        "distinct subject count mismatch"
    );
    Ok(())
}

fn compatible(a: &Fact, b: &Fact) -> bool {
    if a == b {
        return true;
    }
    if let (Fact::Frontend { bound: aa, .. }, Fact::Frontend { bound: bb, .. }) = (a, b)
        && aa != bb
    {
        let mut other = b.clone();
        if let Fact::Frontend { bound, .. } = &mut other {
            *bound = *aa;
        }
        return *a == other;
    }
    false
}

// A conservation equation alone cannot prove which line was excluded.
// Reconcile ordinals and compare every duplicate with a prior admitted line.
fn check_exercise_exclusions(sheet: &Sheet) -> Result<()> {
    // The published CSV fixtures have no range or scope failures. Their
    // only intentionally malformed line lacks the required field count.
    // Physical widths were independently checked against the pinned bytes.
    let width = sheet.role.header().split(',').count();
    for d in &sheet.diagnostics {
        match d.reason.as_str() {
            "unbound" | "duplicate" => {}
            "syntax"
                if d.key == 0
                    && sheet
                        .lines
                        .get(d.ordinal.saturating_sub(1) as usize)
                        .is_some_and(|l| l.cells.len() != width) => {}
            _ => anyhow::bail!("unsubstantiated exclusion in an exact exercise source"),
        }
    }
    Ok(())
}
fn verify_accounting(sheet: &Sheet, bytes: &[u8]) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut rejected = 0;
    let mut duplicate = 0;
    let mut row = sheet.rows.iter().peekable();
    let mut diagnostics = sheet.diagnostics.iter().peekable();
    for (index, loc) in sheet.lines.iter().enumerate() {
        let n = index as u32 + 1;
        let raw = &bytes[loc.line.start as usize..loc.line.end as usize];
        let admitted = row.next_if(|v| v.ordinal == n);
        let mut exclusion = None;
        let mut unbound = false;
        while let Some(d) = diagnostics.next_if(|d| d.ordinal == n) {
            match d.reason.as_str() {
                "conflict" => anyhow::bail!("reader cannot supply a join decision"),
                "unbound" => {
                    ensure!(!unbound && d.key == 11, "invalid unbound diagnostic");
                    unbound = true
                }
                "duplicate" | "syntax" | "range" | "scope" => {
                    ensure!(exclusion.replace(d).is_none(), "multiple exclusion reasons")
                }
                _ => anyhow::bail!("unknown reader diagnostic"),
            }
        }
        ensure!(
            unbound
                == admitted.is_some_and(|r| matches!(r.fact, Fact::Frontend { bound: false, .. })),
            "missing or unexpected unbound evidence"
        );
        if admitted.is_some() {
            ensure!(
                exclusion.is_none() && seen.insert(raw),
                "admitted line is excluded or repeated"
            );
        } else {
            let diag =
                exclusion.ok_or_else(|| anyhow::anyhow!("line lacks an accounting decision"))?;
            if diag.reason == "duplicate" {
                ensure!(diag.key == 0 && seen.contains(raw), "unproved duplicate");
                duplicate += 1;
            } else {
                ensure!(
                    !seen.contains(raw),
                    "previously admitted line classified as rejected"
                );
                let expected = if sheet.unbound.is_some() {
                    ("syntax", 0)
                } else {
                    let tokens = loc
                        .cells
                        .iter()
                        .map(|cell| {
                            std::str::from_utf8(&bytes[cell.start as usize..cell.end as usize])
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    columns::validate(sheet.role, &tokens)
                        .err()
                        .ok_or_else(|| anyhow::anyhow!("valid physical row suppressed by reader"))?
                };
                ensure!(
                    expected == (diag.reason.as_str(), diag.key),
                    "wrong rejection reason or field"
                );
                rejected += 1;
            }
        }
    }
    let c = &sheet.counts;
    ensure!(
        row.next().is_none()
            && diagnostics.next().is_none()
            && c.rejected == rejected
            && c.duplicates == duplicate
            && c.late == 0
            && c.withheld == 0,
        "diagnostics do not reconcile with input ordinals"
    );
    Ok(())
}

// Worker output must refer to the pinned bytes even though only the guest decodes CSV.
pub fn check_receipt(files: &Sources, s: &Inputs) -> Result<()> {
    ensure!(
        files.len() == s.len() && !files.is_empty(),
        "worker response role mismatch"
    );
    let mut n = 0usize;
    for (r, bytes) in files {
        let f = s
            .get(r)
            .ok_or_else(|| anyhow::anyhow!("worker omitted a role"))?;
        ensure!(
            f.role == *r && f.sha256 == digest(bytes) && f.bytes == bytes.len(),
            "receipt byte mismatch"
        );
        ensure!(
            f.counts.balanced()
                && f.lines.len() == f.counts.received as usize
                && f.rows.len() == f.counts.admitted as usize,
            "unbalanced ledger"
        );
        n += f.lines.len();
        ensure!(n <= MAX_ROWS, "row budget overrun");
        let mut end = 0;
        for loc in &f.lines {
            let l = &loc.line;
            ensure!(
                end < l.start && l.start <= l.end && l.end as usize <= bytes.len(),
                "row locator outside input"
            );
            end = l.end;
            let mut prev = l.start;
            for cell in &loc.cells {
                ensure!(
                    prev <= cell.start && cell.start <= cell.end && cell.end <= l.end,
                    "cell locator outside input"
                );
                prev = cell.end;
            }
        }
        let mut ord = 0;
        for row in &f.rows {
            ensure!(
                row.ordinal > ord && row.ordinal <= f.counts.received && row.fact.role() == *r,
                "invalid row identity"
            );
            ensure!(
                f.lines[row.ordinal as usize - 1].cells.len() == r.header().split(',').count(),
                "missing cell locator"
            );
            ord = row.ordinal;
        }
        verify_locations(f, bytes)?;
        verify_accounting(f, bytes)?;
        if f.sha256 == exercise::CARD[*r as usize].0 {
            check_exercise_exclusions(f)?;
        }
        ensure!(
            f.diagnostics
                .iter()
                .all(|i| i.ordinal > 0 && i.ordinal <= f.counts.received),
            "invalid diagnostic locator"
        );
    }
    Ok(())
}
fn expected(n: u16, r: Role) -> Option<u32> {
    match (n, r) {
        (_, Role::O1) | (13, Role::L1) | (6, Role::L1) | (2, Role::W1) => None,
        (5 | 22, Role::L1) => Some(0),
        (_, Role::L1 | Role::W1) => Some(2),
        _ => Some(1),
    }
}
fn annotate_conflicts(s: &mut Inputs) {
    // Active competing values stay admitted and retain their own intervals.
    for (r, f) in s.iter_mut() {
        let instants: &[u32] = match r {
            Role::I1 => &[EVENT, CONFIG],
            Role::O1 => &[EVENT],
            _ => &[CONFIG],
        };
        for instant in instants {
            let mut grouped: BTreeMap<_, Vec<&Row>> = BTreeMap::new();
            for row in &f.rows {
                if row.time.at(*instant) {
                    grouped.entry(row.fact.subject()).or_default().push(row)
                }
            }
            for rows in grouped.values() {
                let first = &rows[0].fact;
                if rows.iter().any(|x| !compatible(&x.fact, first)) {
                    let key = match r {
                        Role::D1 | Role::W1 => 11,
                        _ => 0,
                    };
                    f.diagnostics.extend(
                        rows.iter()
                            .map(|row| Diagnostic::new(row.ordinal, key, "conflict")),
                    );
                }
            }
        }
        f.diagnostics.sort();
        f.diagnostics.dedup();
    }
}
pub fn evaluate(
    files: &Sources,
    sources: Inputs,
    mode: Mode,
    scope: Audience,
    cutoff: u32,
    budget: u64,
    cancel: &AtomicBool,
) -> Result<Inspection> {
    evaluate_restricted(
        files,
        sources,
        mode,
        scope,
        cutoff,
        budget,
        cancel,
        &BTreeSet::new(),
    )
}
/// Independent denials can remove coverage. They cannot create authority.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_restricted(
    files: &Sources,
    sources: Inputs,
    mode: Mode,
    scope: Audience,
    cutoff: u32,
    budget: u64,
    cancel: &AtomicBool,
    disputed: &BTreeSet<Role>,
) -> Result<Inspection> {
    evaluate_request(
        files,
        sources,
        Request {
            mode,
            scope,
            cutoff,
            budget,
            disputed,
            events_only: false,
        },
        cancel,
    )
}

/// Local Q2 only. No member, owner, workload, path or result-package operation.
/// A separate response type prevents using this result as a complete full replay.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Conversation {
    pub question: &'static str,
    pub time: u32,
    pub cutoff: u32,
    pub identity: String,
    pub mode: Mode,
    pub sources: Inputs,
    pub origin: BTreeMap<Role, Origin>,
    pub omissions: BTreeMap<Role, String>,
    pub answer: Field,
    pub join_diagnostics: Vec<Diagnostic>,
    pub units: u64,
}
pub const EVENT_ROLES: [Role; 2] = [Role::I1, Role::O1];
pub fn conversation(
    files: &Sources,
    sources: Inputs,
    mode: Mode,
    budget: u64,
    cancel: &AtomicBool,
) -> Result<Conversation> {
    let request = Request {
        mode,
        scope: Audience::Full,
        cutoff: CUTOFF,
        budget,
        disputed: &BTreeSet::new(),
        events_only: true,
    };
    let mut v = evaluate_request(files, sources, request, cancel)?;
    ensure!(
        v.answers.len() == 1 && v.answers[0].name == "events",
        "unexpected local Q2 shape"
    );
    Ok(Conversation {
        question: "Q2",
        time: EVENT,
        cutoff: v.cutoff,
        identity: v.identity,
        mode,
        sources: v.sources,
        origin: v.origin,
        omissions: v.omissions,
        answer: v.answers.remove(0),
        join_diagnostics: v.join_diagnostics,
        units: v.units,
    })
}
struct Request<'a> {
    mode: Mode,
    scope: Audience,
    cutoff: u32,
    budget: u64,
    disputed: &'a BTreeSet<Role>,
    events_only: bool,
}
/// Apply global size limits before excluding stale card entries. Framing,
/// text encoding and grammar are interpreted only for the matched subset.
pub fn matched_sources(files: &Sources) -> Result<Sources> {
    ensure!(!files.is_empty(), "empty selection");
    let mut bytes = 0;
    let mut rows = 0;
    let mut exact = exercise::example(1)?;
    for (&role, data) in files {
        ensure!(
            data.len() <= MAX_BYTES - bytes,
            "combined input over 32 MiB"
        );
        bytes += data.len();
        for (i, record) in data.split_inclusive(|&b| b == b'\n').enumerate() {
            if i > 0 {
                rows += 1;
                ensure!(rows <= MAX_ROWS, "combined row limit exceeded");
            }
            let line = record.strip_suffix(b"\n").unwrap_or(record);
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            ensure!(
                line.len() <= MAX_LINE,
                "{role}: physical line exceeds 4096 bytes"
            );
            ensure!(
                line.split(|&b| b == b',')
                    .all(|cell| cell.len() <= MAX_CELL),
                "{role}: cell exceeds 512 bytes at line {}",
                i + 1
            );
        }
    }
    exact.retain(|r, data| files.get(r) == Some(data));
    Ok(exact)
}
fn evaluate_request(
    files: &Sources,
    mut sources: Inputs,
    request: Request<'_>,
    cancel: &AtomicBool,
) -> Result<Inspection> {
    use Role::*;
    let Request {
        mode,
        scope,
        cutoff,
        budget,
        disputed,
        events_only,
    } = request;
    let roles = if events_only {
        &EVENT_ROLES[..]
    } else {
        scope.roles()
    };
    ensure!(cutoff < 86400, "invalid knowledge cutoff");
    ensure!(
        files.keys().all(|r| roles.contains(r)),
        "outside the permitted scope"
    );
    ensure!(
        !cancel.load(Ordering::Relaxed),
        "cancelled before admission"
    );
    if mode == Mode::MatchedOnly {
        let retained = matched_sources(files)?;
        ensure!(
            sources.keys().all(|r| files.contains_key(r)),
            "extra receipt role"
        );
        sources.retain(|r, _| retained.contains_key(r));
        if !retained.is_empty() {
            check_receipt(&retained, &sources)?;
        }
    } else {
        check_receipt(files, &sources)?;
    }
    let card = match mode {
        Mode::Files => None,
        Mode::MatchedOnly => {
            ensure!(scope == Audience::Full, "wrong scope");
            Some((1, exercise::example(1)?))
        }
        Mode::Card(n) => {
            ensure!((n == 10) == (scope == Audience::Limited), "scope mismatch");
            Some((n, exercise::example(n)?))
        }
    };
    let public_case = card.as_ref().and_then(|(n, expected)| {
        (expected == files && cutoff == CUTOFF && disputed.is_empty()).then_some(*n)
    });
    let mut origin = BTreeMap::new();
    let mut omissions = BTreeMap::new();
    let mut units = 0u64;
    let mut charge = |step: &str| -> Result<()> {
        before_field(units, budget, step, cancel)?;
        units += 1;
        Ok(())
    };
    for &r in roles {
        charge(r.id())?;
        let mut issued = card.as_ref().and_then(|(n, base)| {
            base.get(&r)
                .filter(|expected| files.get(&r) == Some(*expected))
                .map(|_| *n)
        });
        let is_x08 = matches!(mode, Mode::Card(8)) && r == W1;
        if is_x08
            && files
                .get(&r)
                .is_some_and(|b| digest(b) == exercise::CARD[W1 as usize].0)
        {
            issued = Some(8)
        }
        let known = if is_x08 { KNOWN + 360 } else { KNOWN };
        let late = (issued.is_some() || is_x08) && cutoff < known;
        if mode == Mode::MatchedOnly && files.contains_key(&r) && issued.is_none() {
            omissions.insert(r, "failed".into());
            continue;
        }
        if !sources.contains_key(&r) || late {
            omissions.insert(
                r,
                if late && (sources.contains_key(&r) || matches!((mode, r), (Mode::Card(8), W1))) {
                    "late"
                } else {
                    "missing"
                }
                .to_string(),
            );
            sources.remove(&r);
            continue;
        }
        let sheet = &sources[&r];
        if sheet.unbound.is_some() {
            omissions.insert(r, "unsupported".into());
            continue;
        }
        if issued.is_some() {
            check_exercise_exclusions(sheet)?;
        }
        for row in &sheet.rows {
            charge(&row.id())?;
        }
        let changed = issued.is_some() && (is_x08 || exercise::CARD[r as usize].0 != sheet.sha256);
        let exp = issued.and_then(|n| expected(n, r));
        let terminal = exp.is_some() && !disputed.contains(&r);
        let closed = terminal
            && exp == Some(sheet.counts.distinct)
            && sheet.counts.received == sheet.counts.admitted
            && sheet.diagnostics.is_empty();
        let revision = match issued {
            None => "file".to_string(),
            Some(n) if changed => format!("rx{n}"),
            _ => "r1".into(),
        };
        let cut = match issued {
            None => "operator".into(),
            Some(n) if changed => format!("Cx{n}"),
            _ => r.cut().into(),
        };
        origin.insert(
            r,
            Origin {
                matched: issued.is_some(),
                revision,
                cut,
                known: issued.map(|_| known),
                terminal,
                expected: exp,
                closed,
            },
        );
    }
    annotate_conflicts(&mut sources);
    for (&r, sheet) in &sources {
        if !sheet.diagnostics.is_empty()
            && let Some(o) = origin.get_mut(&r)
        {
            o.closed = false
        }
    }
    let mut identity = input_identity(files, mode, scope, cutoff);
    if events_only {
        identity = digest(format!("local-q2\0{identity}").as_bytes())
    }

    resolve(
        Admitted {
            scope,
            mode,
            cutoff,
            identity,
            public_case,
            sources,
            origin,
            omissions,
        },
        units,
        events_only,
        budget,
        cancel,
    )
}

/// The storage-free question boundary after intake. A caller cannot import
/// answer values here. Portable role and authority validation lives in the
/// native runtime, prior to this pure function.
pub struct Admitted {
    pub scope: Audience,
    pub mode: Mode,
    pub cutoff: u32,
    pub identity: String,
    pub public_case: Option<u16>,
    pub sources: Inputs,
    pub origin: BTreeMap<Role, Origin>,
    pub omissions: BTreeMap<Role, String>,
}
pub fn reclassify_conflicts(sheets: &mut Inputs) {
    for sheet in sheets.values_mut() {
        sheet.diagnostics.retain(|d| d.reason != "conflict");
    }
    annotate_conflicts(sheets)
}
pub fn recompute(admitted: Admitted, budget: u64, cancel: &AtomicBool) -> Result<Inspection> {
    let roles = admitted.scope.roles();
    ensure!(
        admitted.cutoff == CUTOFF && admitted.sources.keys().eq(admitted.origin.keys()),
        "invalid replay universe"
    );
    ensure!(
        admitted.sources.len() + admitted.omissions.len() == roles.len()
            && roles
                .iter()
                .all(|r| admitted.sources.contains_key(r) ^ admitted.omissions.contains_key(r)),
        "role complement differs"
    );
    let mut units = 0u64;
    for r in roles {
        units += 1;
        if let Some(sheet) = admitted.sources.get(r) {
            let src = &admitted.origin[r];
            ensure!(
                src.matched
                    && src.known.is_some_and(|t| t <= admitted.cutoff)
                    && sheet.role == *r
                    && sheet.unbound.is_none()
                    && sheet.counts.balanced()
                    && sheet.rows.len() == sheet.counts.admitted as usize,
                "unverified replay role"
            );
            ensure!(
                src.closed
                    == (src.terminal
                        && src.expected == Some(sheet.counts.distinct)
                        && sheet.counts.received == sheet.counts.admitted
                        && sheet.diagnostics.is_empty()),
                "unsupported closure"
            );
            units += sheet.rows.len() as u64;
        }
        ensure!(
            !cancel.load(Ordering::Relaxed) && units <= budget,
            "incomplete replay"
        );
    }
    resolve(admitted, units, false, budget, cancel)
}
/// Report the next canonical field before doing any of its work.
#[derive(Debug)]
pub struct Interrupted {
    pub prefix: u64,
    pub next: String,
    pub cancelled: bool,
}
impl std::fmt::Display for Interrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "incomplete after {} units, before {}. No completed answer or replay digest.",
            self.prefix, self.next
        )
    }
}
impl std::error::Error for Interrupted {}
fn before_field(units: u64, budget: u64, next: &str, cancel: &AtomicBool) -> Result<()> {
    let cancelled = cancel.load(Ordering::Acquire);
    if cancelled || units >= budget {
        return Err(Interrupted {
            prefix: units,
            next: next.into(),
            cancelled,
        }
        .into());
    }
    Ok(())
}
fn resolve(
    admitted: Admitted,
    mut units: u64,
    events_only: bool,
    budget: u64,
    cancel: &AtomicBool,
) -> Result<Inspection> {
    use Role::*;
    let Admitted {
        scope,
        mode,
        cutoff,
        identity,
        public_case,
        sources,
        origin,
        omissions,
    } = admitted;
    let mut charge = |step: &str| -> Result<()> {
        before_field(units, budget, step, cancel)?;
        units += 1;
        Ok(())
    };
    let mut answers = vec![];
    let mut projection_issue = None;
    let mut details = BTreeMap::<Member, Detail>::new();
    if !events_only {
        if scope == Audience::Full {
            charge("owner")?;
            let owners = active(&sources, D1, CONFIG);
            let values = sorted(
                owners
                    .iter()
                    .filter_map(|a| match &a.fact {
                        Fact::Owner { owner } => Some(owner.clone()),
                        _ => None,
                    })
                    .collect(),
            );
            let st = state(
                is_closed(&origin, D1) && !values.is_empty(),
                !values.is_empty(),
                values.len() > 1,
            );
            answers.push(field(
                "owner",
                st,
                values,
                witnessed(&sources, D1, &owners),
                file_only(&origin, D1),
                match st {
                    State::Exact => "Scoped Orders declaration.",
                    State::Conflict => {
                        "Competing declarations. Reconcile their effective intervals."
                    }
                    _ => "Check the effective owner declaration.",
                },
            ));
            charge("firewall")?;
            let firewalls = active(&sources, F1, CONFIG);
            let vals = if firewalls.is_empty() {
                vec![]
            } else {
                vec!["FW1/W".into()]
            };
            answers.push(field(
                "firewall",
                state(
                    is_closed(&origin, F1) && !vals.is_empty(),
                    !vals.is_empty(),
                    false,
                ),
                vals,
                witnessed(&sources, F1, &firewalls),
                file_only(&origin, F1),
                "Inventory context only. This does not establish traversal.",
            ));
        }
        charge("listener")?;
        let listeners = active(&sources, I1, CONFIG);
        let listener_conflict = listeners
            .iter()
            .map(|v| &v.fact)
            .collect::<BTreeSet<_>>()
            .len()
            > 1;
        let listener_state = state(
            is_closed(&origin, I1) && !listeners.is_empty(),
            !listeners.is_empty(),
            listener_conflict,
        );
        answers.push(field(
            "listener",
            listener_state,
            if listeners.is_empty() {
                vec![]
            } else {
                vec!["ADC1/P/L".into()]
            },
            witnessed(&sources, I1, &listeners),
            file_only(&origin, I1),
            "Listener identity is scoped to ADC1 and partition P.",
        ));
        charge("members")?;
        let members = active(&sources, L1, CONFIG);
        let mut projected = BTreeMap::new();
        for row in &members {
            if let Fact::Member(key) = &row.fact {
                if !token(&key.instance)
                    || projected
                        .insert(&key.instance, &key.native)
                        .is_some_and(|prev| prev != &key.native)
                {
                    projection_issue = Some("ambiguous compact member identifier".into())
                }
                details
                    .entry(key.clone())
                    .or_insert_with(|| Detail {
                        member: key.clone(),
                        from: vec![],
                        workloads: vec![],
                        mappings: vec![],
                    })
                    .from
                    .push(row.id());
            }
        }
        let member_state = state(is_closed(&origin, L1), !details.is_empty(), false);
        let mw = witnessed(&sources, L1, &members);
        let member_labels = details
            .keys()
            .map(|x| {
                if projection_issue.is_none() {
                    x.instance.clone()
                } else {
                    format!("{:?} · {:?}", x.native, x.instance)
                }
            })
            .collect();
        answers.push(field(
            "members",
            member_state,
            member_labels,
            mw.clone(),
            file_only(&origin, L1),
            match member_state {
                State::Exact => {
                    "The matching complete exercise cut establishes the configured set."
                }
                State::Lower => {
                    "Known entries only. Obtain a complete single-cut membership listing."
                }
                _ => "Membership is unknown. Require a complete listing, even to prove zero.",
            },
        ));

        if scope == Audience::Full {
            charge("bindings")?;
            for row in active(&sources, W1, CONFIG) {
                if let Fact::Binding { member, workload } = &row.fact
                    && let Some(dst) = details.get_mut(member)
                {
                    if !token(workload) {
                        projection_issue = Some("ambiguous compact mapping".into())
                    }
                    dst.mappings.push(row.id());
                    dst.workloads.push(workload.clone());
                }
            }
            let mut bw = mw;
            let mut vals = Vec::new();
            let mut complete = member_state == State::Exact;
            let mut clash = false;
            if !details.is_empty() {
                if origin.contains_key(&W1) {
                    bw.push("w1".into())
                }
                complete &= is_closed(&origin, W1);
                for record in details.values_mut() {
                    record.workloads.sort();
                    record.workloads.dedup();
                    complete &= !record.workloads.is_empty();
                    clash |= record.workloads.len() > 1;
                    bw.extend_from_slice(&record.mappings);
                    for w in &record.workloads {
                        vals.push(if projection_issue.is_some() {
                            format!(
                                "{:?} · {:?} → {:?}",
                                record.member.native, record.member.instance, w
                            )
                        } else {
                            format!("{}/{}", record.member.instance, w)
                        });
                    }
                }
            }
            let bs = state(complete, !vals.is_empty(), clash);
            answers.push(field("bindings",bs,vals,bw,file_only(&origin,L1)||(!details.is_empty()&&file_only(&origin,W1)),match bs{
    State::Conflict=>"Competing active workload mappings. Review each interval.",
    State::Exact=>"As of 10:00 only. A workload does not identify the earlier request handler.",
    _=>"Obtain a scoped workload mapping for any unresolved member."
  }));
        }
    }
    let mut join_diagnostics = vec![];
    if scope == Audience::Full {
        charge("events")?;
        let at_event = active(&sources, I1, EVENT);
        let observed = active(&sources, O1, EVENT);
        let mut ew = witnessed(&sources, I1, &at_event);
        ew.extend(witnessed(&sources, O1, &observed));
        let mut ev = vec![];
        let mut conflict = false;
        let single = at_event
            .iter()
            .map(|r| &r.fact)
            .collect::<BTreeSet<_>>()
            .len()
            == 1;
        let mut conflicting = BTreeSet::new();
        if let Some(s) = sources.get(&O1) {
            for d in &s.diagnostics {
                if d.reason == "conflict" {
                    conflicting.insert(d.ordinal);
                }
            }
        }
        for row in &observed {
            let Fact::Frontend {
                event,
                bound,
                realm,
                dst,
                dport,
                protocol,
                ..
            } = &row.fact
            else {
                continue;
            };
            if !bound {
                continue;
            }
            if conflicting.contains(&row.ordinal) || at_event.len() > 1 && !single {
                join_diagnostics.push(Diagnostic::new(row.ordinal, 11, "conflict"));
                conflict = true;
                continue;
            }
            let Some(Row {
                fact:
                    Fact::Listener {
                        realm: ir,
                        port,
                        vip,
                        protocol: ip,
                        ..
                    },
                ..
            }) = at_event.first().copied()
            else {
                continue;
            };
            let problem = if realm != ir {
                Some(14)
            } else if dst != vip {
                Some(17)
            } else if dport != port {
                Some(18)
            } else if protocol != ip {
                Some(19)
            } else {
                None
            };
            if let Some(k) = problem {
                join_diagnostics.push(Diagnostic::new(row.ordinal, k, "conflict"));
                conflict = true
            } else {
                ev.push(event.clone())
            }
        }
        let es = state(false, !ev.is_empty(), conflict && ev.is_empty());
        answers.push(field("events",es,ev,ew,file_only(&origin,I1)||file_only(&origin,O1),match es{
   State::Conflict=>"Event and listener disagree. Preserve both records and check the frontend tuple.",
   State::Lower=>"At least this many linked conversations. Total open. Serving backend unknown. Obtain a request-correlated dispatch trace.",
   _=>"No attributable event established. Check the listener witness and the inventory at 09:00."
  }));
    }

    if cancel.load(Ordering::Relaxed) {
        anyhow::bail!("cancelled before completion")
    }
    Ok(Inspection {
        scope,
        mode,
        cutoff,
        identity,
        public_case,
        sources,
        origin,
        omissions,
        answers,
        members: details.into_values().collect(),
        join_diagnostics,
        units,
        projection_issue,
    })
}
