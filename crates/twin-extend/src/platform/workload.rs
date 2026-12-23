//! A single inventory cut. A workload UID is an incarnation, independent of its addresses.
use super::{
    MAX_RECORDS, MAX_SHORT_LIST, disagree, gate, id, individual_address, named, record, unique,
};
use crate::{Assessment, Decision};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

const BASE: &str = "/input/study/workload";

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub cluster: Option<String>,
    pub namespace: Option<String>,
    pub service: Option<String>,
    pub selector: Option<String>,
    pub revision: Option<String>,
    pub policy_generation: Option<String>,
}

impl Scope {
    fn fields(&self) -> [&Option<String>; 6] {
        [
            &self.cluster,
            &self.namespace,
            &self.service,
            &self.selector,
            &self.revision,
            &self.policy_generation,
        ]
    }

    fn differs_from(&self, target: &Self) -> bool {
        self.fields()
            .into_iter()
            .zip(target.fields())
            .any(|(left, right)| disagree(left, right))
    }

    fn complete(&self) -> Result<bool> {
        named(&self.fields())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    pub uid: Option<String>,
    pub address: Option<IpAddr>,
    pub selected: Option<bool>,
    pub ready: Option<bool>,
    pub terminating: Option<bool>,
    pub sidecar_ready: Option<bool>,
    pub policy_allows: Option<bool>,
}

impl Endpoint {
    fn state(&self) -> [Option<bool>; 5] {
        [
            self.selected,
            self.ready,
            self.terminating,
            self.sidecar_ready,
            self.policy_allows,
        ]
    }

    fn complete(&self) -> bool {
        self.uid.is_some()
            && self.address.is_some_and(individual_address)
            && self.state().iter().all(Option::is_some)
    }

    fn eligible(&self) -> bool {
        self.complete()
            && self.state() == [Some(true), Some(true), Some(false), Some(true), Some(true)]
    }

    fn conflicts(&self, other: &Self) -> bool {
        self.state()
            .into_iter()
            .zip(other.state())
            .any(|(left, right)| matches!((left, right), (Some(a), Some(b)) if a != b))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slice {
    pub id: String,
    pub scope: Scope,
    pub complete: Option<bool>,
    pub endpoints: Vec<Endpoint>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Workload {
    pub target: Scope,
    pub minimum_ready: u8,
    pub inventory_complete: Option<bool>,
    pub expected_slices: Vec<String>,
    pub slices: Vec<Slice>,
}

struct Inventory<'a> {
    covered: bool,
    sightings: Vec<&'a Endpoint>,
    witnesses: Vec<String>,
}

fn inventory<'a>(case: &'a Workload, report: &mut Assessment) -> Result<Inventory<'a>> {
    ensure!(
        (1..=48).contains(&case.minimum_ready),
        "Expected a minimum of 1 to 48 ready workloads"
    );
    ensure!(
        case.expected_slices.len() <= MAX_SHORT_LIST && case.slices.len() <= MAX_SHORT_LIST,
        "At most 24 slices are supported"
    );
    unique(case.expected_slices.iter().map(String::as_str))?;
    let named_target = case.target.complete()?;
    let expected = case
        .expected_slices
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    let mut observed = BTreeSet::new();
    let mut sightings = Vec::new();
    let mut remaining = MAX_RECORDS;
    let mut incomplete = 0;
    let mut ambiguous = 0;
    let mut other = 0;
    let mut rows = case.slices.iter().enumerate().collect::<Vec<_>>();
    rows.sort_unstable_by_key(|(_, slice)| (&slice.id, &slice.scope));
    let mut witnesses = vec![
        format!("{BASE}/target"),
        format!("{BASE}/expected_slices"),
        if case.inventory_complete.is_some() {
            format!("{BASE}/inventory_complete")
        } else {
            BASE.into()
        },
    ];
    let mut seen = BTreeSet::new();
    for (index, slice) in rows {
        id(&slice.id)?;
        ensure!(
            seen.insert((&slice.id, &slice.scope)),
            "Repeated slice ID at one scope"
        );
        ensure!(
            slice.endpoints.len() <= remaining,
            "At most 48 endpoint sightings are supported"
        );
        remaining -= slice.endpoints.len();
        for endpoint in &slice.endpoints {
            named(&[&endpoint.uid])?;
        }
        witnesses.push(format!("{BASE}/slices/{index}"));
        let named_scope = slice.scope.complete()?;
        if slice.scope.differs_from(&case.target) {
            other += 1;
            continue;
        }
        if !named_scope || !named_target {
            ambiguous += 1;
            continue;
        }
        observed.insert(slice.id.as_str());
        if slice.complete != Some(true) {
            incomplete += 1;
        }
        sightings.extend(&slice.endpoints);
    }
    let covered = named_target
        && case.inventory_complete == Some(true)
        && observed == expected
        && ambiguous == 0
        && incomplete == 0;
    let missing = expected.difference(&observed).copied().collect::<Vec<_>>();
    let extra = observed.difference(&expected).copied().collect::<Vec<_>>();
    if observed.is_empty() || !missing.is_empty() {
        witnesses.push(format!("{BASE}/slices"));
    }
    let mut detail = format!(
        "{} expected slices and {} matched the target. {incomplete} incomplete, {ambiguous} ambiguous and {other} outside the requested scope.",
        expected.len(),
        observed.len()
    );
    if !named_target {
        detail.push_str(
            " Supply the cluster, namespace, service, selector, snapshot and policy generation.",
        );
    }
    if case.inventory_complete != Some(true) {
        detail.push_str(" The inventory has no completion witness.");
    }
    if !missing.is_empty() {
        detail.push_str(&format!(" Missing slices include {}.", missing.join(", ")));
    }
    if !extra.is_empty() {
        detail.push_str(&format!(" Unplanned slices include {}.", extra.join(", ")));
    }
    record(
        report,
        "workload-coverage",
        gate(covered),
        "Service and slice coverage",
        detail,
        witnesses.clone(),
    );
    report.metric("Expected slices", expected.len());
    report.metric("Slices at this cut", observed.len());
    report.metric("Other scopes", other);
    Ok(Inventory {
        covered,
        sightings,
        witnesses,
    })
}

#[derive(Default)]
struct Counts<'a> {
    incomplete: usize,
    invalid_addresses: usize,
    repeated: usize,
    eligible: BTreeSet<&'a str>,
    draining: BTreeSet<&'a str>,
    conflicts: BTreeSet<&'a str>,
    identified: usize,
}

fn count<'a>(sightings: &[&'a Endpoint]) -> Counts<'a> {
    let mut counts = Counts::default();
    let mut by_uid: BTreeMap<&str, Vec<&Endpoint>> = BTreeMap::new();
    let mut active: BTreeMap<IpAddr, BTreeSet<&str>> = BTreeMap::new();
    for &endpoint in sightings {
        if !endpoint.complete() {
            counts.incomplete += 1;
        }
        if endpoint.address.is_some_and(|ip| !individual_address(ip)) {
            counts.invalid_addresses += 1;
        }
        let Some(uid) = endpoint.uid.as_deref() else {
            continue;
        };
        let rows = by_uid.entry(uid).or_default();
        if !rows.is_empty() {
            counts.repeated += 1;
        }
        if rows.iter().any(|other| endpoint.conflicts(other)) {
            counts.conflicts.insert(uid);
        }
        rows.push(endpoint);
        if endpoint.terminating == Some(true) {
            counts.draining.insert(uid);
        }
    }
    // Termination belongs to the UID at this cut. An active sighting makes
    // every address of that UID relevant to collision detection, even when
    // the sighting at a particular address lacks its own termination flag.
    // This never fills in missing evidence for eligibility.
    for (&uid, rows) in &by_uid {
        if !rows.iter().any(|row| row.terminating == Some(false)) {
            continue;
        }
        for row in rows {
            if let Some(address) = row.address.filter(|ip| individual_address(*ip)) {
                active
                    .entry(address.to_canonical())
                    .or_default()
                    .insert(uid);
            }
        }
    }
    // A draining workload may release its address to its replacement. Two active
    // owners at one cut leave the identity unresolved.
    for owners in active.values().filter(|owners| owners.len() > 1) {
        counts.conflicts.extend(owners);
    }
    counts.identified = by_uid.len();
    for (uid, rows) in by_uid {
        if !counts.conflicts.contains(uid) && rows.iter().all(|row| row.eligible()) {
            counts.eligible.insert(uid);
        }
    }
    counts
}

fn names(values: &BTreeSet<&str>) -> String {
    if values.is_empty() {
        "none".to_owned()
    } else {
        values.iter().copied().collect::<Vec<_>>().join(", ")
    }
}

pub(super) fn evaluate(case: &Workload) -> Result<Assessment> {
    let mut report = Assessment::new(
        Decision::Clear,
        "Does the service have enough distinct eligible workload incarnations?",
        "",
        "",
    );
    let inventory = inventory(case, &mut report)?;
    let counts = count(&inventory.sightings);
    let eligible = counts.eligible.len();
    let consistent = counts.incomplete == 0 && counts.conflicts.is_empty();
    report.metric("Endpoint sightings", inventory.sightings.len());
    report.metric("Identified incarnations", counts.identified);
    report.metric("Repeated sightings", counts.repeated);
    report.metric("Draining incarnations", counts.draining.len());
    report.metric("Eligible incarnations", eligible);
    report.metric("Required minimum", case.minimum_ready);
    report.metric("Incomplete sightings", counts.incomplete);
    let mut detail = format!(
        "Eligible UIDs include {}. Draining UIDs include {}. {} repeated sightings add no capacity. {} sightings lack identity, address or eligibility state.",
        names(&counts.eligible),
        names(&counts.draining),
        counts.repeated,
        counts.incomplete
    );
    if counts.invalid_addresses > 0 {
        detail.push_str(&format!(" {} sightings have unspecified, multicast or broadcast addresses and cannot establish an individual endpoint.", counts.invalid_addresses));
    }
    record(
        &mut report,
        "workload-incarnations",
        gate(consistent),
        "Readiness and draining by workload UID",
        detail,
        inventory.witnesses.clone(),
    );
    if !counts.conflicts.is_empty() {
        record(
            &mut report,
            "workload-conflict",
            Decision::Hold,
            "Endpoint identities or states conflict",
            format!(
                "UIDs {} have divergent state or share an address between active incarnations. Disputed workloads are excluded from the observed total.",
                names(&counts.conflicts)
            ),
            inventory.witnesses.clone(),
        );
    }
    let minimum = usize::from(case.minimum_ready);
    let (decision, detail) = if !inventory.covered || !consistent {
        (
            Decision::Hold,
            format!(
                "Observed {eligible} eligible incarnations. The minimum of {minimum} is unverified because coverage or endpoint state is unresolved."
            ),
        )
    } else if eligible < minimum {
        (
            Decision::Block,
            format!(
                "The complete cut contains {eligible} eligible incarnations, below the required {minimum}."
            ),
        )
    } else {
        (
            Decision::Clear,
            format!(
                "The complete cut contains {eligible} eligible incarnations, meeting the required {minimum}."
            ),
        )
    };
    let mut pointers = inventory.witnesses;
    pointers.push(format!("{BASE}/minimum_ready"));
    record(
        &mut report,
        "workload-minimum",
        decision,
        "Distinct eligible workloads against the minimum",
        &detail,
        pointers,
    );
    report.summary = detail;
    report.next = match decision {
        Decision::Block => "Review unavailable and draining workloads at this cut before counting replacement capacity.",
        Decision::Hold if !inventory.covered => "Supply the complete slice manifest and matching slices at this service revision and policy generation.",
        Decision::Hold if counts.invalid_addresses > 0 => "Supply the individual address bound to each affected workload UID at this cut.",
        Decision::Hold => "Reconcile workload UIDs, addresses, readiness, termination, selector, sidecar and policy state at this cut.",
        Decision::Clear => "This counts eligible incarnations at one cut. It does not establish throughput or actual delivery.",
    }.to_owned();
    Ok(report)
}

pub(super) fn example(slug: &str) -> Workload {
    let target = Scope {
        cluster: Some("c".into()),
        namespace: Some("ns".into()),
        service: Some("svc".into()),
        selector: Some("app=api".into()),
        revision: Some("snap".into()),
        policy_generation: Some("g1".into()),
    };
    let endpoint = Endpoint {
        uid: Some("u1".into()),
        address: Some(IpAddr::from([192, 0, 2, 1])),
        selected: Some(true),
        ready: Some(true),
        terminating: Some(false),
        sidecar_ready: Some(true),
        policy_allows: Some(true),
    };
    let slice = |name: &str, row| Slice {
        id: name.into(),
        scope: target.clone(),
        complete: Some(true),
        endpoints: vec![row],
    };
    let mut first = endpoint.clone();
    let mut second = endpoint;
    if slug == "draining-replacement" {
        first.terminating = Some(true);
        second.uid = Some("u2".into());
    }
    let mut slices = vec![slice("s1", first)];
    if slug != "missing-slice" {
        slices.push(slice("s2", second));
    }
    Workload {
        target,
        minimum_ready: if slug == "repeated-endpoint" { 2 } else { 1 },
        inventory_complete: Some(true),
        expected_slices: vec!["s1".into(), "s2".into()],
        slices,
    }
}
