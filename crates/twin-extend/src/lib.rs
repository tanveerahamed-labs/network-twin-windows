//! S4 Extend. Explicitly scoped synthetic input only. No acquisition capability.
//! The desktop and CLI submit the same inert bytes to the paired guest.
#![deny(unsafe_code)]
pub mod chain;
pub mod demand;
mod guidance;
pub mod incident;
pub mod inventory;
pub mod journey;
mod locations;
mod model;
pub mod operation;
pub mod platform;
pub mod reader;
pub mod recovery;
pub mod replay;
pub mod stream;
use anyhow::{Context, Result, ensure};
pub use model::{Assessment, Decision, Finding, Metric};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const FORMAT: &str = "ntwin-extend/1";
pub const REPORT: &str = "ntwin-extend-report/1";
pub const MAX_INPUT: usize = 1024 * 1024;
pub const MAX_OUTPUT: usize = 2 * 1024 * 1024;
pub const MAX_PAYLOAD: usize = 32768;
pub const MAGIC: &[u8] = b"ntwin-extension/1\0";
pub const MAX_PACKET: usize = MAX_INPUT + MAX_PAYLOAD + 32;
pub const LIMIT: &str = "Synthetic offline review of the supplied file only. Source authority, equipment behavior and live delivery are unverified.";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub fn digest(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub pointer: String,
    pub start: u32,
    pub end: u32,
    pub line: u32,
    pub column: u32,
    pub sha256: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub format: String,
    pub kind: String,
    pub source: String,
    pub bytes: u32,
    pub version: String,
    pub reader: String,
    pub assessment: Assessment,
    pub anchors: Vec<Anchor>,
    pub digest: String,
    pub scope: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub kind: String,
    pub source: String,
    pub bytes: u32,
    pub assessment: Assessment,
    pub anchors: Vec<Anchor>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Product {
    Review(Box<Reading>),
    Record(Box<Record>),
    // A transformation creates only input. It must pass a new, independent reader invocation.
    Input {
        source: String,
        attachment: String,
        bytes: Vec<u8>,
    },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    Inspect = 1,
    Minimize = 2,
    Withdraw = 3,
    Attach = 4,
    Record = 5,
    WithdrawRealm = 6,
}
/// Detached parent references are private hints, never evidence of the
/// original's authenticity. A fresh evaluation can corroborate the link.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    pub action: String,
    pub parent_input: String,
    pub parent_result: String,
    pub previous_record: String,
    pub payload: Option<String>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub format: String,
    pub kind: String,
    pub source: String,
    pub reader: String,
    pub rule_version: String,
    pub report: String,
    pub origin: Option<Origin>,
    pub checksum: String,
}
impl Record {
    pub fn new(item: &Report, answer: &[u8], origin: Option<Origin>) -> Result<Self> {
        let mut r = Self {
            format: "ntwin-extend-save/1".into(),
            kind: item.kind.clone(),
            source: item.source.clone(),
            reader: item.reader.clone(),
            rule_version: item.version.clone(),
            report: digest(answer),
            origin,
            checksum: String::new(),
        };
        r.checksum = r.identity()?;
        Ok(r)
    }
    fn identity(&self) -> Result<String> {
        Ok(digest(&serde_json::to_vec(&(
            &self.format,
            &self.kind,
            &self.source,
            &self.reader,
            &self.rule_version,
            &self.report,
            &self.origin,
        ))?))
    }
    fn verify(&self) -> Result<()> {
        let valid = |s: &str| {
            s.len() == 64
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        };
        ensure!(
            self.format == "ntwin-extend-save/1"
                && KINDS.contains(&self.kind.as_str())
                && valid(&self.source)
                && valid(&self.reader)
                && valid(&self.report)
                && self.checksum == self.identity()?,
            "unsupported or changed saved record"
        );
        if let Some(x) = &self.origin {
            ensure!(
                valid(&x.parent_input) && valid(&x.parent_result) && valid(&x.previous_record),
                "invalid detached parent reference"
            );
            match (self.kind.as_str(), x.action.as_str(), x.payload.as_deref()) {
                ("reader", "replace_payload", Some(h)) if valid(h) => (),
                ("replay", "minimize" | "withdraw" | "withdraw_w", None) => (),
                _ => anyhow::bail!("unexpected parent operation"),
            }
        }
        ensure!(self.rule_version == VERSION, "{}", guidance::RULE_CHANGE);
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    format: String,
    kind: String,
    input: Value,
}

fn encode(kind: &str, input: impl Serialize) -> Result<Vec<u8>> {
    let item = Envelope {
        format: FORMAT.into(),
        kind: kind.into(),
        input: serde_json::to_value(input)?,
    };
    let mut bytes = serde_json::to_vec_pretty(&item)?;
    bytes.push(b'\n');
    ensure!(
        bytes.len() <= MAX_INPUT,
        "edited file exceeds the size limit"
    );
    Ok(bytes)
}

// A struct encoded as a positional sequence and an enum encoded using a map
// can both be accepted by serde. Only the documented named JSON shapes apply.
fn consistent(value: &Value, normal: &Value) -> bool {
    match (value, normal) {
        (Value::Object(a), Value::Object(b)) => a
            .iter()
            .all(|(k, v)| b.get(k).is_some_and(|n| consistent(v, n))),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(v, n)| consistent(v, n))
        }
        _ => value == normal,
    }
}
fn typed<T: DeserializeOwned + Serialize>(raw: &Value) -> Result<T> {
    let item: T = serde_json::from_value(raw.clone()).map_err(|_| {
        anyhow::anyhow!("study fields or types do not match the selected file profile")
    })?;
    ensure!(
        consistent(raw, &serde_json::to_value(&item)?),
        "noncanonical record shape or native value"
    );
    Ok(item)
}
macro_rules! studies{
 ($($ident:ident => $label:literal),+ $(,)?)=>{
  pub const KINDS:&[&str]=&[$(stringify!($ident)),+];
  pub fn heading(kind:&str)->&'static str{
    match kind{$(stringify!($ident)=>$label,)+_=>"Unknown study"}
  }
  pub fn examples(kind:&str)->&'static [(&'static str,&'static str)]{
    match kind{$(stringify!($ident)=>$ident::EXAMPLES,)+_=>&[]}
  }
  pub fn make_example(kind:&str,slug:&str)->Result<Vec<u8>>{
    match kind{$(stringify!($ident)=>encode(kind,$ident::example(slug)?),)+_=>anyhow::bail!("unrecognized study family")}
  }
  fn evaluate(doc:&Envelope)->Result<Assessment>{
    match doc.kind.as_str(){$(stringify!($ident)=>$ident::evaluate(&typed::<$ident::Input>(&doc.input)?),)+_=>anyhow::bail!("unrecognized study family")}
  }
 };
}

studies! {
 reader=>"Reader profiles",
 inventory=>"Inventory cuts",
 chain=>"Service evidence",
 journey=>"Client journeys",
 stream=>"Signal history",
 demand=>"Coverage priorities",
 platform=>"Cloud and receivers",
 recovery=>"Recovery clock",
 replay=>"Minimal replay",
 operation=>"Operation receipts",
 incident=>"Incident review",
}

fn valid_text(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && !s.chars().any(|c| {
            matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                || c.is_control() && !matches!(c, '\n' | '\t')
        })
}
fn references(a: &Assessment) -> Result<BTreeSet<String>> {
    ensure!(
        valid_text(&a.title, 1024) && valid_text(&a.summary, 16_384) && valid_text(&a.next, 16_384),
        "invalid review text"
    );
    ensure!(
        a.metrics.len() <= 20 && (1..=512).contains(&a.findings.len()),
        "review output limits exceeded"
    );
    for m in &a.metrics {
        ensure!(
            valid_text(&m.label, 512) && valid_text(&m.value, 16_384),
            "invalid displayed measure"
        );
    }
    let mut ids = BTreeSet::new();
    let mut paths = BTreeSet::new();
    for f in &a.findings {
        ensure!(
            valid_text(&f.id, 160)
                && ids.insert(&f.id)
                && valid_text(&f.title, 1024)
                && valid_text(&f.detail, 16_384),
            "ambiguous or oversized finding"
        );
        ensure!(f.witnesses.len() <= 64, "too many supporting fields");
        for p in &f.witnesses {
            ensure!(
                p == "/input" || p.starts_with("/input/"),
                "invalid evidence pointer"
            );
            paths.insert(p.clone());
        }
    }
    // Always retain the overall input context, including empty evidence sets.
    paths.insert("/input".to_string());
    ensure!(paths.len() <= 4096, "evidence reference limit");
    Ok(paths)
}
fn line_index(raw: &[u8]) -> Vec<usize> {
    std::iter::once(0)
        .chain(
            raw.iter()
                .enumerate()
                .filter_map(|(i, b)| (*b == b'\n').then_some(i + 1)),
        )
        .collect()
}
fn coordinate(lines: &[usize], offset: usize) -> (u32, u32) {
    let n = lines.partition_point(|&p| p <= offset);
    (n as u32, (offset - lines[n - 1] + 1) as u32)
}
fn analyze(raw: &[u8], mode: Mode, aux: &[u8]) -> Result<Product> {
    if mode == Mode::Record {
        ensure!(raw.len() <= 4096, "record limit");
        locations::scan(raw)?;
        let data: Record =
            serde_json::from_slice(raw).map_err(|_| anyhow::anyhow!("malformed record"))?;
        data.verify()?;
        return Ok(Product::Record(Box::new(data)));
    }
    let spans = locations::scan(raw)?;
    let mut doc: Envelope =
        serde_json::from_slice(raw).map_err(|_| anyhow::anyhow!("invalid JSON envelope"))?;
    ensure!(
        doc.format == FORMAT
            && doc.input.is_object()
            && spans.contains_key("/format")
            && spans.contains_key("/kind"),
        "expected ntwin-extend/1 with a named kind and input object"
    );
    let source = digest(raw);
    if mode != Mode::Inspect {
        let bytes = match (mode, doc.kind.as_str()) {
            (Mode::Minimize, "replay") => encode("replay", replay::minimize(&typed(&doc.input)?)?)?,
            (Mode::Withdraw, "replay") => encode("replay", replay::withdraw(&typed(&doc.input)?)?)?,
            (Mode::WithdrawRealm, "replay") => {
                encode("replay", replay::withdraw_realm(&typed(&doc.input)?)?)?
            }
            (Mode::Attach, "reader") => {
                let mut item: reader::Input = typed(&doc.input)?;
                item.payload = std::str::from_utf8(aux)
                    .context("expected a UTF-8 lane file")?
                    .into();
                encode("reader", item)?
            }
            _ => anyhow::bail!("that operation does not apply to this study"),
        };
        return Ok(Product::Input {
            source,
            attachment: digest(aux),
            bytes,
        });
    }
    if doc.kind == "platform" {
        platform::prepare_addresses(&mut doc.input)?;
    }
    let assessment = evaluate(&doc)?;
    let lines = line_index(raw);
    let mut anchors = Vec::new();
    let mut total = 0usize;
    for pointer in references(&assessment)? {
        let &(start, end) = spans
            .get(&pointer)
            .context("missing source for a finding")?;
        let bytes = &raw[start as usize..end as usize];
        total += bytes.len();
        ensure!(
            total <= 8 * MAX_INPUT,
            "source coverage exceeds verification budget"
        );
        let (line, column) = coordinate(&lines, start as usize);
        anchors.push(Anchor {
            pointer,
            start,
            end,
            line,
            column,
            sha256: digest(bytes),
        });
    }
    let r = Reading {
        kind: doc.kind,
        source,
        bytes: raw.len() as u32,
        assessment,
        anchors,
    };
    ensure!(
        serde_json::to_vec(&r)?.len() <= MAX_OUTPUT - 2048,
        "review result exceeds file limit"
    );
    Ok(Product::Review(Box::new(r)))
}
pub fn request(raw: &[u8], mode: Mode, attachment: &[u8]) -> Result<Vec<u8>> {
    ensure!(
        (1..=MAX_INPUT).contains(&raw.len()) && attachment.len() <= MAX_PAYLOAD,
        "input file size limit"
    );
    ensure!(
        mode == Mode::Attach || attachment.is_empty(),
        "unexpected attached bytes"
    );
    let mut b = Vec::with_capacity(raw.len() + attachment.len() + MAGIC.len() + 5);
    b.extend_from_slice(MAGIC);
    b.push(mode as u8);
    b.extend_from_slice(&(raw.len() as u32).to_be_bytes());
    b.extend_from_slice(raw);
    b.extend_from_slice(attachment);
    Ok(b)
}
fn decode(packet: &[u8]) -> Result<Product> {
    ensure!(packet.len() <= MAX_PACKET, "packet limit");
    let header = packet.strip_prefix(MAGIC).context("missing S4 header")?;
    ensure!(header.len() >= 5, "short S4 frame");
    let mode = match header[0] {
        1 => Mode::Inspect,
        2 => Mode::Minimize,
        3 => Mode::Withdraw,
        4 => Mode::Attach,
        5 => Mode::Record,
        6 => Mode::WithdrawRealm,
        _ => anyhow::bail!("unknown operation"),
    };
    let len = u32::from_be_bytes(header[1..5].try_into()?) as usize;
    ensure!(
        (1..=MAX_INPUT).contains(&len) && len <= header.len() - 5,
        "invalid S4 length"
    );
    let (raw, aux) = header[5..].split_at(len);
    ensure!(
        aux.len() <= MAX_PAYLOAD && (mode == Mode::Attach || aux.is_empty()),
        "trailing or oversized input"
    );
    analyze(raw, mode, aux)
}
/// The worker sends bounded answers only. All errors are inert data.
pub fn receive(packet: &[u8]) -> Result<Vec<u8>> {
    let result = decode(packet).map_err(|e| {
        let msg = e.to_string();
        if valid_text(&msg, 300) {
            msg
        } else {
            "invalid or unsupported evidence".to_string()
        }
    });
    let encoded = postcard::to_allocvec(&result)?;
    ensure!(encoded.len() <= MAX_OUTPUT, "oversized reader reply");
    Ok(encoded)
}
/// Invalid user data is distinct from a missing reader or a failed process.
#[derive(Debug)]
pub struct Rejected(String);
impl std::fmt::Display for Rejected {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        fmt.write_str(&self.0)
    }
}
impl std::error::Error for Rejected {}
pub fn unpack(bytes: &[u8]) -> Result<Product> {
    ensure!(bytes.len() <= MAX_OUTPUT, "oversized reader reply");
    let (val, unread) = postcard::take_from_bytes::<std::result::Result<Product, String>>(bytes)
        .context("invalid reader reply")?;
    ensure!(unread.is_empty(), "trailing reader data");
    val.map_err(|msg| anyhow::Error::new(Rejected(msg)))
}
impl Reading {
    /// The trusted parent independently verifies all byte commitments. Semantic
    /// accuracy is qualified separately against independent outcomes.
    pub fn validate(&self, raw: &[u8]) -> Result<()> {
        ensure!(
            (1..=MAX_INPUT).contains(&raw.len())
                && self.bytes as usize == raw.len()
                && self.source == digest(raw)
                && KINDS.contains(&self.kind.as_str()),
            "reader source differs"
        );
        let structure = locations::scan(raw)?;
        for (key, name) in [("/kind", self.kind.as_str()), ("/format", FORMAT)] {
            let &(lo, hi) = structure.get(key).context("missing source label")?;
            let actual: &[u8] = &raw[lo as usize..hi as usize];
            ensure!(
                actual.len() <= 128 && serde_json::from_slice::<String>(actual)? == name,
                "reader kind or format differs"
            );
        }
        let expected = references(&self.assessment)?;
        ensure!(
            expected.len() == self.anchors.len(),
            "incomplete evidence index"
        );
        let lines = line_index(raw);
        let mut covered = 0usize;
        for (p, a) in expected.iter().zip(&self.anchors) {
            let start = a.start as usize;
            let end = a.end as usize;
            ensure!(
                &a.pointer == p
                    && start < end
                    && end <= raw.len()
                    && structure.get(p) == Some(&(a.start, a.end)),
                "invalid source range"
            );
            covered += end - start;
            ensure!(
                covered <= 8 * MAX_INPUT
                    && coordinate(&lines, start) == (a.line, a.column)
                    && digest(&raw[start..end]) == a.sha256,
                "source bytes differ"
            );
        }
        Ok(())
    }
    pub fn report(self, reader: &str) -> Result<Report> {
        ensure!(
            reader.len() == 64 && reader.bytes().all(|b| b.is_ascii_hexdigit()),
            "unbound reader"
        );
        let fingerprint = digest(&serde_json::to_vec(&(
            REPORT, VERSION, LIMIT, reader, &self,
        ))?);
        Ok(Report {
            format: REPORT.to_owned(),
            version: VERSION.to_owned(),
            scope: LIMIT.to_owned(),
            kind: self.kind,
            source: self.source,
            bytes: self.bytes,
            assessment: self.assessment,
            anchors: self.anchors,
            digest: fingerprint,
            reader: reader.to_string(),
        })
    }
}
#[cfg(target_arch = "wasm32")]
#[allow(unsafe_code)]
mod isolated {
    use super::*;
    use std::cell::RefCell;
    thread_local! {static BUFFER:RefCell<Vec<u8>>=const{RefCell::new(Vec::new())};}
    #[unsafe(no_mangle)]
    pub extern "C" fn stage(len: u32) -> u32 {
        if len == 0 || len as usize > MAX_PACKET {
            return 0;
        }
        BUFFER.with(|b| {
            let mut slot = b.borrow_mut();
            slot.resize(len as usize, 0);
            slot.as_ptr() as u32
        })
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn parse_frame() -> u32 {
        BUFFER.with(|b| {
            let mut slot = b.borrow_mut();
            match receive(&slot) {
                Ok(v) => {
                    *slot = v;
                    slot.len() as u32
                }
                Err(_) => 0,
            }
        })
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn response_ptr() -> u32 {
        BUFFER.with(|b| b.borrow().as_ptr() as u32)
    }
}

#[cfg(test)]
mod tests;
