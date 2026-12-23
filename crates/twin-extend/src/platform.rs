//! Bounded offline studies. Each cut describes one question and supplies its own evidence.
use crate::{Assessment, Decision};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub mod cloud;
pub mod multicast;
pub mod workload;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub study: Study,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Study {
    Multicast(Box<multicast::Multicast>),
    Cloud(Box<cloud::Cloud>),
    Workload(Box<workload::Workload>),
}

// Check explicit address claims at file intake. A missing claim stays
// unknown. Normalize alternate spelling only in the documented IP fields.
// Anchors and hashes still refer to the original bytes.
pub(crate) fn prepare_addresses(input: &mut Value) -> Result<()> {
    fn address(field: Option<&mut Value>) {
        let Some(Value::String(text)) = field else {
            return;
        };
        if let Ok(ip) = text.parse::<Ipv6Addr>() {
            *text = ip.to_string();
        }
    }
    fn scope(value: Option<&mut Value>) {
        if let Some(scope) = value {
            address(scope.get_mut("source"));
            address(scope.get_mut("group"));
        }
    }
    if let Some(case) = input.pointer_mut("/study/multicast") {
        scope(case.get_mut("target"));
        scope(case.pointer_mut("/control/scope"));
        if let Some(Value::Array(samples)) = case.get_mut("samples") {
            for sample in samples {
                scope(sample.get_mut("scope"));
            }
        }
    }
    if let Some(Value::Array(slices)) = input.pointer_mut("/study/workload/slices") {
        for (i, slice) in slices.iter_mut().enumerate() {
            if let Some(Value::Array(endpoints)) = slice.get_mut("endpoints") {
                for (j, endpoint) in endpoints.iter_mut().enumerate() {
                    let Some(field) = endpoint.get_mut("address") else {
                        continue;
                    };
                    if field.is_null() {
                        continue;
                    }
                    let Some(ip) = field
                        .as_str()
                        .and_then(|t| t.parse::<IpAddr>().ok())
                        .filter(|ip| individual_address(*ip))
                    else {
                        bail!(
                            "/input/study/workload/slices/{i}/endpoints/{j}/address {}",
                            crate::guidance::ADDRESS_RULE
                        );
                    };
                    *field = Value::String(ip.to_string());
                }
            }
        }
    }
    Ok(())
}

pub fn evaluate(input: &Input) -> Result<Assessment> {
    match &input.study {
        Study::Multicast(case) => multicast::evaluate(case),
        Study::Cloud(case) => cloud::evaluate(case),
        Study::Workload(case) => workload::evaluate(case),
    }
}

pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "joined-no-receiver",
        "A joined tree with no receiver observation",
    ),
    (
        "receiver-at-minimum",
        "The named receiver meets the minimum",
    ),
    ("receiver-shortfall", "The named receiver falls short"),
    ("shared-tunnel", "Two overlay paths share a tunnel"),
    (
        "missing-account",
        "An account is missing from the device evidence",
    ),
    (
        "separate-paths",
        "Two legs with distinct reported dependencies",
    ),
    (
        "repeated-endpoint",
        "Two slices advertise the same workload",
    ),
    (
        "draining-replacement",
        "An address passes to a replacement workload",
    ),
    ("missing-slice", "An expected endpoint slice is missing"),
];

pub fn example(slug: &str) -> Result<Input> {
    let study = match slug {
        "joined-no-receiver" | "receiver-at-minimum" | "receiver-shortfall" => {
            Study::Multicast(Box::new(multicast::example(slug)))
        }
        "shared-tunnel" | "missing-account" | "separate-paths" => {
            Study::Cloud(Box::new(cloud::example(slug)))
        }
        "repeated-endpoint" | "draining-replacement" | "missing-slice" => {
            Study::Workload(Box::new(workload::example(slug)))
        }
        _ => bail!("Unknown platform example"),
    };
    Ok(Input { study })
}

const MAX_RECORDS: usize = 48;
const MAX_SHORT_LIST: usize = 24;

// An IPv4-mapped literal represents the underlying IPv4 individual address.
fn individual_address(address: IpAddr) -> bool {
    let ip = address.to_canonical();
    !ip.is_unspecified() && !ip.is_multicast() && ip != IpAddr::V4(Ipv4Addr::BROADCAST)
}

fn disagree<T: Eq>(left: &Option<T>, right: &Option<T>) -> bool {
    matches!((left, right), (Some(a), Some(b)) if a != b)
}

fn id(value: &str) -> Result<()> {
    ensure!(
        (1..=64).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_/:=".contains(&b)),
        "Expected an identifier of 1 to 64 ASCII letters, digits or .-_/:="
    );
    Ok(())
}

// Validate every supplied token even if a preceding field is absent.
fn named(fields: &[&Option<String>]) -> Result<bool> {
    let mut complete = true;
    for field in fields {
        match field {
            Some(value) => id(value)?,
            None => complete = false,
        }
    }
    Ok(complete)
}

fn unique<'a>(values: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for value in values {
        id(value)?;
        ensure!(seen.insert(value), "Repeated platform record identifier");
    }
    Ok(())
}

fn gate(supported: bool) -> Decision {
    if supported {
        Decision::Clear
    } else {
        Decision::Hold
    }
}

fn record(
    report: &mut Assessment,
    reason: &str,
    decision: Decision,
    title: &str,
    detail: impl Into<String>,
    witnesses: Vec<String>,
) {
    report.decision = report.decision.max(decision);
    report.finding(reason, decision, title, detail, witnesses);
}

#[cfg(test)]
mod tests;
