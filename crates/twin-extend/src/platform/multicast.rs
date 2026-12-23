//! A tree is control evidence. Only totals at the named receiver test delivery.
use super::{MAX_RECORDS, gate, id, individual_address, named, record, unique};
use crate::{Assessment, Decision};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::net::{IpAddr, Ipv4Addr};

const BASE: &str = "/input/study/multicast";
const TARGET: &str = "/input/study/multicast/target";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub source: IpAddr,
    pub group: IpAddr,
    pub instance: String,
    pub receiver: Option<String>,
    pub start: u64,
    pub end: u64,
}

impl Scope {
    fn matches(&self, other: &Self) -> bool {
        self.source.to_canonical() == other.source.to_canonical()
            && self.group.to_canonical() == other.group.to_canonical()
            && self.instance == other.instance
            && self.receiver == other.receiver
            && self.start == other.start
            && self.end == other.end
    }

    fn validate(&self) -> Result<()> {
        let source = self.source.to_canonical();
        let group = self.group.to_canonical();
        ensure!(
            individual_address(source)
                && group.is_multicast()
                && group.is_ipv4() == source.is_ipv4(),
            "Expected a unicast source and multicast group in the same IP family"
        );
        ensure!(
            self.start < self.end,
            "Multicast interval must have positive duration"
        );
        id(&self.instance)?;
        named(&[&self.receiver])?;
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Criterion {
    pub owner: Option<String>,
    pub minimum_packets: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub id: String,
    pub scope: Scope,
    pub upstream: Option<String>,
    pub rpf: Option<bool>,
    pub joined: Option<bool>,
    pub outgoing: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sample {
    pub id: String,
    pub scope: Scope,
    pub observer: Option<String>,
    pub complete: Option<bool>,
    pub packets: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Multicast {
    pub target: Scope,
    pub criterion: Option<Criterion>,
    pub control: Option<Control>,
    pub samples: Vec<Sample>,
}

fn state(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    }
}

fn control(case: &Multicast, report: &mut Assessment) -> Result<()> {
    let Some(tree) = &case.control else {
        record(
            report,
            "multicast-control",
            Decision::Hold,
            "Control state is missing",
            "No upstream, reverse path, tree membership or outgoing interfaces were supplied.",
            vec![BASE.into()],
        );
        return Ok(());
    };
    id(&tree.id)?;
    tree.scope.validate()?;
    named(&[&tree.upstream])?;
    let outgoing = match &tree.outgoing {
        Some(links) => {
            ensure!(
                links.len() <= 16,
                "At most 16 outgoing interfaces are supported"
            );
            unique(links.iter().map(String::as_str))?;
            let mut names = links.iter().map(String::as_str).collect::<Vec<_>>();
            names.sort_unstable();
            if names.is_empty() {
                "none".to_owned()
            } else {
                names.join(", ")
            }
        }
        None => "unknown".to_owned(),
    };
    let exact = case.target.receiver.is_some() && tree.scope.matches(&case.target);
    let supported = exact
        && tree.upstream.is_some()
        && tree.rpf == Some(true)
        && tree.joined == Some(true)
        && tree
            .outgoing
            .as_ref()
            .is_some_and(|links| !links.is_empty());
    let scope = if exact {
        "matches the target"
    } else {
        "cannot be tied to the named receiver and interval"
    };
    record(
        report,
        "multicast-control",
        gate(supported),
        "Reported multicast control state",
        format!(
            "Record {} {scope}. Upstream {}. Reverse path accepted {}. Joined {}. Outgoing interfaces {}. This is control evidence only.",
            tree.id,
            tree.upstream.as_deref().unwrap_or("unknown"),
            state(tree.rpf),
            state(tree.joined),
            outgoing
        ),
        vec![TARGET.into(), format!("{BASE}/control")],
    );
    Ok(())
}

fn owner(case: &Multicast, report: &mut Assessment) -> Result<Option<u64>> {
    let mut pointers = vec![TARGET.into()];
    let mut minimum = None;
    let mut detail = "The file lacks an owner, a packet minimum or a named receiver.".to_owned();
    if let Some(criterion) = &case.criterion {
        pointers.push(format!("{BASE}/criterion"));
        named(&[&criterion.owner])?;
        ensure!(
            criterion.minimum_packets != Some(0),
            "The owner's packet minimum must be positive"
        );
        if let (Some(owner), Some(count), Some(name)) = (
            &criterion.owner,
            criterion.minimum_packets,
            &case.target.receiver,
        ) {
            minimum = Some(count);
            detail = format!(
                "{owner} requires at least {count} packets at {name} in the specified interval."
            );
        }
    } else {
        pointers.push(BASE.into());
    }
    record(
        report,
        "multicast-owner",
        gate(minimum.is_some()),
        "Owner's delivery criterion",
        detail,
        pointers,
    );
    Ok(minimum)
}

pub(super) fn evaluate(case: &Multicast) -> Result<Assessment> {
    ensure!(
        case.samples.len() <= MAX_RECORDS,
        "At most 48 receiver samples are supported"
    );
    case.target.validate()?;
    unique(case.samples.iter().map(|row| row.id.as_str()))?;
    let name = case
        .target
        .receiver
        .as_deref()
        .unwrap_or("unnamed receiver");
    let mut report = Assessment::new(
        Decision::Clear,
        "Does the named receiver meet the multicast service criterion?",
        "",
        "",
    );
    report.metric("Receiver", name);
    report.metric(
        "Source and group",
        format!(
            "{} → {}",
            case.target.source.to_canonical(),
            case.target.group.to_canonical()
        ),
    );
    report.metric("Routing instance", &case.target.instance);
    report.metric(
        "Interval in seconds",
        format!("[{}, {})", case.target.start, case.target.end),
    );
    control(case, &mut report)?;
    let minimum = owner(case, &mut report)?;
    let mut rows = case.samples.iter().enumerate().collect::<Vec<_>>();
    rows.sort_unstable_by_key(|(_, sample)| &sample.id);
    let mut witnesses = vec![TARGET.into()];
    let mut counts = BTreeSet::new();
    let mut incomplete = 0;
    let mut complete = 0;
    let mut other = 0;
    let mut first = None;
    let mut failed = None;
    for (index, row) in rows {
        row.scope.validate()?;
        named(&[&row.observer])?;
        if !row.scope.matches(&case.target)
            || row.observer.is_none()
            || row.observer != case.target.receiver
        {
            other += 1;
            continue;
        }
        witnesses.push(format!("{BASE}/samples/{index}"));
        match (row.complete, row.packets) {
            (Some(true), Some(packets)) => {
                complete += 1;
                counts.insert(packets);
                first.get_or_insert((row.id.as_str(), packets));
                if minimum.is_some_and(|threshold| packets < threshold) {
                    failed.get_or_insert((row.id.as_str(), packets));
                }
            }
            _ => incomplete += 1,
        }
    }
    if complete == 0 {
        // The array is a valid witness for absence, including an empty array.
        witnesses.push(format!("{BASE}/samples"));
    }
    report.metric("Complete receiver samples", complete);
    report.metric("Incomplete receiver samples", incomplete);
    report.metric("Outside target or wrong observer", other);
    let conflict = counts.len() > 1 || (complete > 0 && incomplete > 0);
    let detail = match first {
        Some((sample, packets)) => format!(
            "Record {sample} reports {packets} packets at {name}. Each total covers the full interval. Totals are never added."
        ),
        None => format!(
            "No complete count from {name} covers this source, group, routing instance and exact interval. Missing evidence cannot establish zero packets."
        ),
    };
    record(
        &mut report,
        "multicast-receiver",
        gate(complete > 0),
        "Delivery at the named end receiver",
        detail,
        witnesses.clone(),
    );
    if conflict {
        record(
            &mut report,
            "multicast-conflict",
            Decision::Hold,
            "Receiver observations need reconciliation",
            format!(
                "The file has {} different complete totals and {incomplete} partial records for the same observation.",
                counts.len()
            ),
            witnesses.clone(),
        );
    }
    witnesses.push(if case.criterion.is_some() {
        format!("{BASE}/criterion")
    } else {
        BASE.into()
    });
    let (decision, detail) = match (minimum, failed, first) {
        (Some(limit), Some((sample, count)), _) => (
            Decision::Block,
            format!(
                "Record {sample} reports {count} packets at {name}, below the required {limit}."
            ),
        ),
        (Some(limit), _, Some((sample, count))) if !conflict => (
            Decision::Clear,
            format!(
                "Record {sample} reports {count} packets at {name}, meeting the required {limit}."
            ),
        ),
        _ => (
            Decision::Hold,
            "Delivery against the owner's minimum is unverified for this receiver and interval."
                .to_owned(),
        ),
    };
    record(
        &mut report,
        "multicast-criterion",
        decision,
        "Receiver count against the minimum",
        &detail,
        witnesses,
    );
    report.summary = match (report.decision, decision) {
        (Decision::Hold, Decision::Clear) => {
            format!("{detail} The control path remains unverified.")
        }
        _ => detail,
    };
    report.next = match report.decision {
        Decision::Block => "Review the below-minimum sample with the owner. A joined tree cannot negate that observation.",
        Decision::Clear => "This covers the stated packet count only. Latency, quality and other receivers remain outside the study.",
        Decision::Hold if minimum.is_none() => "Supply the named end receiver and its owner's packet minimum for this interval.",
        Decision::Hold if complete == 0 => "Supply a complete receiver-side count for the same source, group, instance and interval.",
        Decision::Hold if conflict => "Reconcile the conflicting or incomplete totals from the named receiver.",
        Decision::Hold => "Supply matching upstream, reverse-path, membership and outgoing interface evidence.",
    }.to_owned();
    Ok(report)
}

pub(super) fn example(slug: &str) -> Multicast {
    let target = Scope {
        source: Ipv4Addr::new(192, 0, 2, 9).into(),
        group: Ipv4Addr::new(239, 10, 0, 1).into(),
        instance: "red".into(),
        receiver: Some("studio-4".into()),
        start: 100,
        end: 160,
    };
    let samples = if slug == "joined-no-receiver" {
        Vec::new()
    } else {
        vec![Sample {
            id: "rx-2".into(),
            scope: target.clone(),
            observer: target.receiver.clone(),
            complete: Some(true),
            packets: Some(if slug == "receiver-shortfall" {
                599
            } else {
                600
            }),
        }]
    };
    Multicast {
        criterion: Some(Criterion {
            owner: Some("studio".into()),
            minimum_packets: Some(600),
        }),
        control: Some(Control {
            id: "tree-9".into(),
            scope: target.clone(),
            upstream: Some("edge-a".into()),
            rpf: Some(true),
            joined: Some(true),
            outgoing: Some(vec!["link-3".into()]),
        }),
        target,
        samples,
    }
}
