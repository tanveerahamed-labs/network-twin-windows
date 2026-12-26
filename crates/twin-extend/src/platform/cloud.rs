//! Compare two specified effective paths. A controller record describes intent.
use super::{MAX_RECORDS, disagree, gate, named, record, unique};
use crate::{Assessment, Decision};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const BASE: &str = "/input/study/cloud";
const ROWS: &str = "/input/study/cloud/observations";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub provider: Option<String>,
    pub account: Option<String>,
    pub region: Option<String>,
    pub zone: Option<String>,
    pub network: Option<String>,
    pub resource: Option<String>,
    pub incarnation: Option<String>,
    pub nic: Option<String>,
    pub attachment: Option<String>,
    pub revision: Option<String>,
}

impl Scope {
    fn attachment_fields(&self) -> [(&'static str, &Option<String>); 9] {
        [
            ("provider", &self.provider),
            ("account", &self.account),
            ("region", &self.region),
            ("zone", &self.zone),
            ("routing scope", &self.network),
            ("resource", &self.resource),
            ("incarnation", &self.incarnation),
            ("NIC", &self.nic),
            ("attachment", &self.attachment),
        ]
    }

    fn fields(&self) -> impl Iterator<Item = (&'static str, &Option<String>)> {
        self.attachment_fields()
            .into_iter()
            .chain([("orchestrator revision", &self.revision)])
    }

    fn same_named_attachment(&self, other: &Self) -> bool {
        self.attachment_fields()
            .into_iter()
            .zip(other.attachment_fields())
            .all(|((_, left), (_, right))| left.is_some() && left == right)
    }

    fn differs_from(&self, target: &Self) -> bool {
        self.fields()
            .zip(target.fields())
            .any(|((_, left), (_, right))| disagree(left, right))
    }

    fn gaps(&self) -> Result<BTreeSet<&'static str>> {
        let mut gaps = BTreeSet::new();
        for (label, value) in self.fields() {
            if !named(&[value])? {
                gaps.insert(label);
            }
        }
        Ok(gaps)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    Primary,
    Fallback,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Observer {
    Device,
    Controller,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
    pub id: String,
    pub lane: Lane,
    pub observer: Observer,
    pub scope: Scope,
    pub complete: Option<bool>,
    pub permitted: Option<bool>,
    pub effective_route: Option<String>,
    pub route_policy: Option<bool>,
    pub interface_security: Option<bool>,
    pub overlay: Option<String>,
    pub tunnel: Option<String>,
    pub underlay: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cloud {
    pub primary: Scope,
    pub fallback: Scope,
    pub observations: Vec<Observation>,
}

impl Observation {
    // A scope-only controller entry describes a source, not a path.
    // No intent field from that entry can participate in an effective decision.
    fn scope_only_controller(&self) -> bool {
        self.observer == Observer::Controller
            && self.effective_route.is_none()
            && self.route_policy.is_none()
            && self.interface_security.is_none()
            && self.overlay.is_none()
            && self.tunnel.is_none()
            && self.underlay.is_none()
    }

    fn conflicts(&self, other: &Self) -> bool {
        disagree(&self.effective_route, &other.effective_route)
            || disagree(&self.route_policy, &other.route_policy)
            || disagree(&self.interface_security, &other.interface_security)
            || disagree(&self.overlay, &other.overlay)
            || disagree(&self.tunnel, &other.tunnel)
            || disagree(&self.underlay, &other.underlay)
    }

    fn missing(&self) -> impl Iterator<Item = &'static str> {
        [
            (self.complete != Some(true), "coverage"),
            (self.effective_route.is_none(), "effective route"),
            (self.route_policy.is_none(), "route policy"),
            (self.interface_security.is_none(), "interface security"),
            (self.overlay.is_none(), "overlay"),
            (self.tunnel.is_none(), "tunnel"),
            (self.underlay.is_none(), "underlay"),
        ]
        .into_iter()
        .filter_map(|(absent, name)| absent.then_some(name))
    }
}

type Row<'a> = (usize, &'a Observation);

struct Evidence<'a> {
    devices: Vec<Row<'a>>,
    witnesses: Vec<String>,
    claims: Vec<&'a Observation>,
    gaps: BTreeSet<&'static str>,
    denied: BTreeSet<&'a str>,
    unrelated: usize,
}

fn inspect<'a>(scope: &Scope, lane: Lane, rows: &[Row<'a>]) -> Result<Evidence<'a>> {
    let mut gaps = scope.gaps()?;
    let named_target = gaps.is_empty();
    let mut devices = Vec::new();
    let mut claims = Vec::new();
    let mut unrelated = 0;
    let mut witnesses = Vec::new();
    for &(index, row) in rows {
        if row.lane != lane {
            continue;
        }
        witnesses.push(format!("{ROWS}/{index}"));
        named(&[
            &row.effective_route,
            &row.overlay,
            &row.tunnel,
            &row.underlay,
        ])?;
        let missing = row.scope.gaps()?;
        if row.scope.differs_from(scope) {
            unrelated += 1;
            continue;
        }
        if !named_target || !missing.is_empty() {
            gaps.extend(missing);
            continue;
        }
        if row.scope_only_controller() {
            continue;
        }
        // Scope selects the cut. Read authority admits observations at that cut.
        // Partial authorized records can still establish a specific failure.
        if row.permitted != Some(true) {
            gaps.insert("read authority");
            continue;
        }
        claims.push(row);
        if row.observer == Observer::Device {
            devices.push((index, row));
            gaps.extend(row.missing());
        }
    }
    if devices.is_empty() {
        gaps.insert("matching device evidence");
    }
    Ok(Evidence {
        devices,
        witnesses,
        claims,
        gaps,
        denied: BTreeSet::new(),
        unrelated,
    })
}

// Lane labels assign evidence to targets, but cannot split contradictory
// authorized claims about the very same attachment at the same revision.
fn conflicts<'a>(primary: &Evidence<'a>, fallback: &Evidence<'a>) -> BTreeSet<&'a str> {
    let mut disputed = BTreeSet::new();
    let claims = primary
        .claims
        .iter()
        .chain(&fallback.claims)
        .copied()
        .collect::<Vec<_>>();
    for (index, &row) in claims.iter().enumerate() {
        for &other in &claims[..index] {
            if row.scope == other.scope && row.conflicts(other) {
                disputed.insert(row.id.as_str());
                disputed.insert(other.id.as_str());
            }
        }
    }
    disputed
}

fn list<T: AsRef<str> + Ord>(values: &BTreeSet<T>) -> String {
    values
        .iter()
        .map(AsRef::as_ref)
        .collect::<Vec<_>>()
        .join(", ")
}

impl Evidence<'_> {
    // Only admitted devices can contradict an effective allow bit. Resolve
    // the two fields separately, even if the same cut appears on both legs.
    fn resolve_policy(&mut self, peer: &Self) {
        let mut peer_sources = BTreeSet::new();
        for &(_, row) in &self.devices {
            let mut route_disputed = false;
            let mut interface_disputed = false;
            for &(index, other) in self.devices.iter().chain(&peer.devices) {
                if row.scope == other.scope {
                    let route = disagree(&row.route_policy, &other.route_policy);
                    let interface = disagree(&row.interface_security, &other.interface_security);
                    route_disputed |= route;
                    interface_disputed |= interface;
                    if row.lane != other.lane && (route || interface) {
                        peer_sources.insert(index);
                    }
                }
            }
            if route_disputed {
                self.gaps.insert("conflicting route policy");
            }
            if interface_disputed {
                self.gaps.insert("conflicting interface security");
            }
            if (row.route_policy == Some(false) && !route_disputed)
                || (row.interface_security == Some(false) && !interface_disputed)
            {
                self.denied.insert(row.id.as_str());
            }
        }
        self.witnesses
            .extend(peer_sources.into_iter().map(|i| format!("{ROWS}/{i}")));
    }

    fn add_lane(&self, report: &mut Assessment, lane: Lane) {
        let (name, reason, title) = match lane {
            Lane::Primary => ("primary", "cloud-primary", "Primary effective path"),
            Lane::Fallback => ("fallback", "cloud-fallback", "Fallback effective path"),
        };
        let mut pointers = vec![format!("{BASE}/{name}")];
        pointers.extend(self.witnesses.iter().cloned());
        if self.devices.is_empty() {
            pointers.push(ROWS.into());
        }
        let mut detail = format!(
            "{} matching device records with read authority. {} records outside the specified scope or revision.",
            self.devices.len(),
            self.unrelated
        );
        if !self.gaps.is_empty() {
            detail.push_str(&format!(
                " Unverified fields or evidence include {}.",
                list(&self.gaps)
            ));
        }
        let decision = if !self.denied.is_empty() {
            detail.push_str(&format!(
                " Device records {} report a route policy or interface security denial.",
                list(&self.denied)
            ));
            Decision::Block
        } else {
            gate(self.gaps.is_empty())
        };
        if let [(_, row)] = self.devices.as_slice() {
            detail.push_str(&format!(
                " Device record {} reports route {}, overlay {}, tunnel {} and underlay {}.",
                row.id,
                row.effective_route.as_deref().unwrap_or("unknown"),
                row.overlay.as_deref().unwrap_or("unknown"),
                row.tunnel.as_deref().unwrap_or("unknown"),
                row.underlay.as_deref().unwrap_or("unknown")
            ));
        }
        record(report, reason, decision, title, detail, pointers);
    }

    fn shared(&self, other: &Evidence<'_>) -> (BTreeSet<String>, BTreeSet<usize>) {
        let mut result = BTreeSet::new();
        let mut sources = BTreeSet::new();
        for &(left_index, primary) in &self.devices {
            for &(right_index, fallback) in &other.devices {
                for (layer, left, right) in [
                    ("overlay", &primary.overlay, &fallback.overlay),
                    ("tunnel", &primary.tunnel, &fallback.tunnel),
                    ("underlay", &primary.underlay, &fallback.underlay),
                ] {
                    if let Some(common) = left.as_ref().filter(|_| left == right) {
                        result.insert(format!("{layer} {common}"));
                        sources.extend([left_index, right_index]);
                    }
                }
            }
        }
        (result, sources)
    }
}

pub(super) fn evaluate(case: &Cloud) -> Result<Assessment> {
    ensure!(
        case.observations.len() <= MAX_RECORDS,
        "At most 48 cloud observations are supported"
    );
    unique(case.observations.iter().map(|row| row.id.as_str()))?;
    let mut rows = case.observations.iter().enumerate().collect::<Vec<_>>();
    rows.sort_unstable_by_key(|(_, row)| &row.id);
    let mut primary = inspect(&case.primary, Lane::Primary, &rows)?;
    let mut fallback = inspect(&case.fallback, Lane::Fallback, &rows)?;
    primary.resolve_policy(&fallback);
    fallback.resolve_policy(&primary);
    let mut report = Assessment::new(
        Decision::Clear,
        "Do the two effective paths have distinct overlay, tunnel and underlay dependencies?",
        "",
        "",
    );
    let mut controller = rows
        .iter()
        .filter(|(_, row)| row.observer == Observer::Controller)
        .map(|(index, _)| format!("{ROWS}/{index}"))
        .collect::<Vec<_>>();
    let intent_count = controller.len();
    if controller.is_empty() {
        controller.push(ROWS.into());
    }
    report.metric("Controller records", intent_count);
    report.metric("Primary device matches", primary.devices.len());
    report.metric("Fallback device matches", fallback.devices.len());
    report.metric(
        "Other scope or revision",
        primary.unrelated + fallback.unrelated,
    );
    record(
        &mut report,
        "cloud-controller",
        Decision::Clear,
        "Controller intent is separate",
        format!(
            "{intent_count} controller records supplied. Only matching effective device observations can support the two paths."
        ),
        controller,
    );
    primary.add_lane(&mut report, Lane::Primary);
    fallback.add_lane(&mut report, Lane::Fallback);
    let mut pointers = vec![format!("{BASE}/primary"), format!("{BASE}/fallback")];
    let conflicts = conflicts(&primary, &fallback);
    if !conflicts.is_empty() {
        let mut disputed = pointers.clone();
        disputed.extend(
            rows.iter()
                .filter(|(_, row)| conflicts.contains(row.id.as_str()))
                .map(|(index, _)| format!("{ROWS}/{index}")),
        );
        record(
            &mut report,
            "cloud-conflict",
            Decision::Hold,
            "Records disagree at the same scope and revision",
            format!(
                "Reconcile records {} before inferring independent paths.",
                list(&conflicts)
            ),
            disputed,
        );
    }
    // Revisions can be local to distinct resources. Two versions of one
    // attachment cannot be compared as simultaneously effective paths.
    let same_attachment = case.primary.same_named_attachment(&case.fallback);
    let different_versions =
        same_attachment && disagree(&case.primary.revision, &case.fallback.revision);
    let (mut shared, shared_rows) = if different_versions {
        Default::default()
    } else {
        primary.shared(&fallback)
    };
    if same_attachment && case.primary.revision.is_some() && case.primary == case.fallback {
        shared.insert("identical path target".into());
    }
    if shared.is_empty() {
        pointers.extend(primary.witnesses.iter().chain(&fallback.witnesses).cloned());
        if primary.devices.is_empty() || fallback.devices.is_empty() {
            pointers.push(ROWS.into());
        }
    } else {
        // Cite only the two targets and the authorized rows establishing overlap.
        pointers.extend(
            rows.iter()
                .filter(|(index, _)| shared_rows.contains(index))
                .map(|(index, _)| format!("{ROWS}/{index}")),
        );
    }
    report.metric(
        "Shared dependencies",
        if different_versions {
            "unverified".into()
        } else {
            shared.len().to_string()
        },
    );
    let (decision, detail) = if different_versions {
        (
            Decision::Hold,
            "Both targets name the same attachment at different revisions. These versions cannot establish simultaneous paths or shared dependencies.".into(),
        )
    } else if !shared.is_empty() {
        (
            Decision::Block,
            format!(
                "The declared legs share {}. They cannot demonstrate diversity.",
                list(&shared)
            ),
        )
    } else if report.decision == Decision::Clear {
        (Decision::Clear, "Both effective paths are reported allowed and have distinct overlay, tunnel and underlay IDs.".into())
    } else {
        (
            Decision::Hold,
            "The records cannot establish two allowed paths with distinct dependencies.".into(),
        )
    };
    record(
        &mut report,
        "cloud-diversity",
        decision,
        "Failure dependencies across the two legs",
        &detail,
        pointers,
    );
    report.summary = if !primary.denied.is_empty() || !fallback.denied.is_empty() {
        format!("An effective device policy denies at least one path. {detail}")
    } else {
        detail
    };
    report.next = match report.decision {
        Decision::Block if !shared.is_empty() => "Review the common dependency before relying on the fallback. This study tests only the declared pair.",
        Decision::Block => "Review the denying effective policy at the stated interface and revision.",
        Decision::Hold if different_versions => "Supply two separately identified attachments and effective observations for the same service cut.",
        Decision::Hold if primary.gaps.contains("read authority") || fallback.gaps.contains("read authority") =>
            "Supply matching records with explicit read authority for the named scope and revision.",
        Decision::Hold if !conflicts.is_empty() =>
            "Reconcile the conflicting observations at each named revision and recheck both paths.",
        Decision::Hold if !primary.gaps.is_empty() || !fallback.gaps.is_empty() =>
            "Supply the missing device scope, coverage or effective state for the named cut.",
        Decision::Hold => "Reconcile the controller and device records for each path at the same revision.",
        Decision::Clear => "This checks only the supplied dependencies. Physical independence, fleet coverage and packet delivery remain unverified.",
    }.to_owned();
    Ok(report)
}

pub(super) fn example(slug: &str) -> Cloud {
    let scope = |index| Scope {
        provider: Some("p".into()),
        account: Some("ac".into()),
        region: Some("west".into()),
        zone: Some(format!("z{index}")),
        network: Some("red".into()),
        resource: Some(format!("r{index}")),
        incarnation: Some(format!("i{index}")),
        nic: Some(format!("n{index}")),
        attachment: Some(format!("a{index}")),
        revision: Some("v7".into()),
    };
    let primary = scope(1);
    let fallback = scope(2);
    let device = |lane, scope, index| Observation {
        id: format!("device-{index}"),
        lane,
        observer: Observer::Device,
        scope,
        complete: Some(true),
        permitted: Some(true),
        effective_route: Some(format!("rt{index}")),
        route_policy: Some(true),
        interface_security: Some(true),
        overlay: Some(format!("o{index}")),
        tunnel: Some(format!("t{index}")),
        underlay: Some(format!("u{index}")),
    };
    let first = device(Lane::Primary, primary.clone(), 1);
    let mut second = device(Lane::Fallback, fallback.clone(), 2);
    if slug == "shared-tunnel" {
        second.tunnel.clone_from(&first.tunnel);
    }
    if slug == "missing-account" {
        second.scope.account = None;
    }
    Cloud {
        primary,
        fallback,
        observations: vec![first, second],
    }
}
