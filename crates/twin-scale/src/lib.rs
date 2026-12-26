//! Deterministic local team and scale exercises. No network acquisition or remote actions.
#![forbid(unsafe_code)]
pub mod bulk;
pub mod capacity;
pub mod ingest;
pub mod interactive;
mod model;
pub mod pilot;
pub mod procedure;
pub mod retention;
pub mod successor;
pub mod team;
pub mod transfer;
use anyhow::{Context, Result, bail, ensure};
pub use model::*;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

pub const FORMAT: &str = "ntwin-scale/1";
pub const MAX_INPUT: usize = 1 << 20;
pub const MAX_OUTPUT: usize = 2 << 20;
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const SCOPE: &str = "Local synthetic assessment. Virtual time and declared workload are model inputs. No authorization, live service guarantee or deployment follows.";
pub fn digest(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format: String,
    kind: String,
    input: Value,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct Anchor {
    pub pointer: String,
    pub sha256: String,
    pub preview: String,
    pub truncated: bool,
}
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub struct Review {
    pub format: &'static str,
    pub version: &'static str,
    pub scope: &'static str,
    pub source: Option<String>,
    pub bytes: Option<usize>,
    pub study: Study,
    pub anchors: Vec<Anchor>,
    pub digest: String,
}
impl Review {
    pub fn withheld(&self) -> bool {
        self.source.is_none()
    }
}

pub fn report_bytes(review: &Review) -> Result<Vec<u8>> {
    let mut body = serde_json::to_vec(review)?;
    body.push(b'\n');
    ensure!(body.len() <= MAX_OUTPUT, "report exceeds the local limit");
    Ok(body)
}
pub fn strict<T: DeserializeOwned>(raw: &[u8]) -> Result<T> {
    ensure!(
        !raw.is_empty() && raw.len() <= MAX_INPUT,
        "Use one nonempty JSON document up to 1 MiB."
    );
    // A streaming structural check rejects duplicate keys, including escaped
    // equivalents, before a generic JSON map can retain just the last value.
    structure::check(raw)?;
    serde_json::from_slice(raw)
        .map_err(|_| anyhow::anyhow!("Input does not match the selected profile."))
}
fn same_shape(original: &Value, decoded: &Value) -> bool {
    match (original, decoded) {
        (Value::Object(a), Value::Object(b)) => a
            .iter()
            .all(|(k, v)| b.get(k).is_some_and(|w| same_shape(v, w))),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(v, w)| same_shape(v, w))
        }
        _ => original == decoded,
    }
}
fn decode<T: DeserializeOwned + Serialize>(d: &Document) -> Result<T> {
    let body: T = serde_json::from_value(d.input.clone()).map_err(|_| {
        anyhow::anyhow!("Study fields, values or types do not match the registered profile.")
    })?;
    ensure!(
        same_shape(&d.input, &serde_json::to_value(&body)?),
        "noncanonical object shape"
    );
    Ok(body)
}
macro_rules! studies{
    ($($kind:ident => $label:literal),+$(,)?)=>{
      pub const KINDS:&[&str]=&[$(stringify!($kind)),+];
      pub fn heading(kind:&str)->&'static str{match kind{$(stringify!($kind)=>$label,)+_=>"Unknown study"}}
      pub fn examples(kind:&str)->&'static [(&'static str,&'static str)]{match kind{$(stringify!($kind)=>$kind::examples(),)+_=>&[]}}
      pub fn example(kind:&str,slug:&str)->Result<Vec<u8>>{
        let input=match kind{$(stringify!($kind)=>serde_json::to_value($kind::example(slug)?)?,)+_=>bail!("unrecognized study")};
        let mut bytes=serde_json::to_vec_pretty(&Document{format:FORMAT.to_owned(),kind:kind.into(),input})?;
        bytes.push(b'\n');ensure!(bytes.len()<=MAX_INPUT,"example is too large");
        Ok(bytes)
      }
      fn assess(doc:&Document)->Result<Study>{
       match doc.kind.as_str(){$(stringify!($kind)=>$kind::evaluate(&decode::<$kind::Input>(doc)?),)+_=>bail!("unrecognized study")}
      }
    }
}
studies! {
    team=>"Publication & recovery",procedure=>"Shared procedures",transfer=>"Child transfers",retention=>"Retention",capacity=>"Capacity planning",ingest=>"Intake & recovery",interactive=>"Query deadlines",bulk=>"Bulk progress",successor=>"Successor proof"
}
pub fn review(bytes: &[u8]) -> Result<Review> {
    let d: Document = strict(bytes)?;
    ensure!(
        d.format == FORMAT && d.input.is_object(),
        "Expected a scale study."
    );
    let simple = assess(&d).map_err(|_| {
        anyhow::anyhow!("Check the fields and limits in the selected synthetic profile.")
    })?;
    simple.validate(&d.kind)?;
    let hide = hidden(&simple);
    let source = (!hide).then(|| digest(bytes));
    let size = (!hide).then_some(bytes.len());
    let mut anchors = Vec::new();
    if !hide {
        let pointers = simple
            .findings
            .iter()
            .flat_map(|f| &f.witnesses)
            .collect::<BTreeSet<_>>();
        ensure!(pointers.len() <= 512, "evidence reference budget exceeded");
        let mut budget = 0;
        for p in pointers {
            ensure!(
                p.len() <= 256 && (p.is_empty() || p.starts_with('/')),
                "invalid evidence pointer"
            );
            let value = d
                .input
                .pointer(p)
                .context("a referenced field is missing from the input")?;
            let text = serde_json::to_string(value)?;
            budget += text.len();
            ensure!(budget <= 8 * MAX_INPUT, "field coverage exceeds budget");
            let preview = text.chars().take(210).collect::<String>();
            let truncated = preview.len() < text.len();
            anchors.push(Anchor {
                pointer: p.clone(),
                sha256: digest(text.as_bytes()),
                preview,
                truncated,
            });
        }
    }
    let tag = "ntwin-scale-report/1";
    let key = digest(&serde_json::to_vec(&(
        tag, VERSION, SCOPE, &source, size, &simple, &anchors,
    ))?);
    let report = Review {
        format: tag,
        version: VERSION,
        scope: SCOPE,
        source,
        bytes: size,
        study: simple,
        anchors,
        digest: key,
    };
    report_bytes(&report)?;
    Ok(report)
}
/// Typed local requests use the same structural limits as study files.
pub fn team_request(bytes: &[u8]) -> Result<team::Request> {
    let raw: Value = strict(bytes)?;
    let q: team::Request = serde_json::from_value(raw.clone())?;
    ensure!(
        raw.is_object() && same_shape(&raw, &serde_json::to_value(&q)?),
        "invalid request shape"
    );
    Ok(q)
}
pub fn successor_input(raw: &[u8]) -> Result<successor::Input> {
    let d: Document = strict(raw)?;
    ensure!(
        d.format == FORMAT && d.kind == "successor" && d.input.is_object(),
        "expected a successor profile"
    );
    decode(&d)
}
fn hidden(s: &Study) -> bool {
    s.kind == "procedure" && procedure::withheld(s)
}

pub mod service;
mod shelf;
mod structure;
#[cfg(test)]
mod tests;
