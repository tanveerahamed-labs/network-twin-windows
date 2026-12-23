//! A report-only inventory and membership projection with an explicit
//! synthetic audience. Independent of the signed S1 transfer profile.
use crate::{Finding, Verdict, fingerprint, valid_id};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
pub const CASES: &[&str] = &[
    "baseline",
    "private-variation",
    "additional-member",
    "unknown-value",
    "wrong-selector",
    "missing-parent",
    "open-inventory",
    "membership-total",
    "membership-total-labeled",
];
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub tenant: String,
    pub realm: String,
    pub selector: String,
    pub audience: String,
    pub local_case: String,
    pub at: u64,
    pub known_by: u64,
    pub complete: bool,
    pub rows: Vec<Row>,
    pub grants: Vec<Grant>,
    /// Restrict the release to the number of granted membership records.
    /// Ordinary row grants retain their original wire representation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub membership_total: Option<TotalRelease>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TotalRelease {
    Plain,
    Labeled,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum TotalLabel {
    #[serde(rename = "Permitted memberships")]
    PermittedMemberships,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MembershipTotal {
    pub value: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<TotalLabel>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Inventory,
    Membership,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub id: String,
    pub tenant: String,
    pub realm: String,
    pub role: Role,
    pub incarnation: String,
    pub selector: Option<String>,
    pub from: u64,
    pub until: u64,
    pub received: u64,
    pub value: Option<String>,
    pub owner: Option<String>,
    pub trace: Option<String>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub source: String,
    pub role: Role,
    pub incarnation: String,
    pub local_row: String,
    pub local_subject: String,
    pub locator: String,
    pub allow_value: bool,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub role: Role,
    pub row: String,
    pub subject: String,
    pub locator: String,
    pub state: State,
    pub value: Option<String>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Present,
    Unknown,
    Withheld,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Projection {
    pub local_case: String,
    pub audience: String,
    pub selector: String,
    pub at: u64,
    pub known_by: u64,
    pub inventory: Vec<Entry>,
    pub membership: Vec<Entry>,
    pub result_revision: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    pub projection: Option<Projection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub membership_total: Option<MembershipTotal>,
    pub visible_inventory: usize,
    pub visible_memberships: usize,
    pub excluded: Vec<String>,
}
fn usable(i: &Input, row: &Row) -> bool {
    i.tenant == row.tenant
        && i.realm == row.realm
        && row.from <= i.at
        && i.at < row.until
        && row.received <= i.known_by
        && match row.role {
            Role::Inventory => row.selector.is_none(),
            Role::Membership => row.selector.as_ref() == Some(&i.selector),
        }
}
impl Projection {
    pub fn check(&self) -> Result<()> {
        self.check_rows(false)
    }
    fn check_rows(&self, allow_closed_zero: bool) -> Result<()> {
        ensure!(
            !self.inventory.is_empty() && (allow_closed_zero || !self.membership.is_empty()),
            "projection needs both declared roles"
        );
        let mut keys = BTreeSet::new();
        let mut locators = BTreeSet::new();
        let mut parents = BTreeSet::new();
        for (rows, role) in [
            (&self.inventory, Role::Inventory),
            (&self.membership, Role::Membership),
        ] {
            for e in rows {
                ensure!(
                    e.role == role
                        && keys.insert(&e.row)
                        && locators.insert(&e.locator)
                        && [&e.subject, &e.row, &e.locator]
                            .into_iter()
                            .all(|s| valid_id(s)),
                    "recipient row identity"
                );
                ensure!(
                    matches!(e.state, State::Present) == e.value.is_some(),
                    "invalid recipient cell"
                );
                if role == Role::Inventory {
                    parents.insert(&e.subject);
                } else {
                    ensure!(
                        parents.contains(&e.subject),
                        "membership has no permitted inventory record"
                    );
                }
            }
        }
        let mut body = self.clone();
        body.result_revision.clear();
        ensure!(
            self.result_revision == fingerprint(&body)?,
            "projection changed"
        );
        Ok(())
    }
}
pub fn evaluate(i: &Input) -> Result<Report> {
    use Verdict::*;
    ensure!(
        i.rows.len() <= 1024
            && i.grants.len() <= 1024
            && i.at <= i.known_by
            && [&i.tenant, &i.realm, &i.selector, &i.audience, &i.local_case]
                .into_iter()
                .all(|s| valid_id(s)),
        "ledger boundary"
    );
    let mut seen = BTreeSet::new();
    let mut authorized = BTreeMap::new();
    let mut names = BTreeMap::new();
    let mut reverse = BTreeMap::new();
    for grant in &i.grants {
        ensure!(
            [
                &grant.source,
                &grant.incarnation,
                &grant.local_row,
                &grant.local_subject,
                &grant.locator
            ]
            .into_iter()
            .all(|s| valid_id(s))
                && authorized.insert(&grant.source, grant).is_none()
                && names
                    .insert(&grant.incarnation, &grant.local_subject)
                    .is_none_or(|s| *s == grant.local_subject)
                && reverse
                    .insert(&grant.local_subject, &grant.incarnation)
                    .is_none_or(|s| *s == grant.incarnation),
            "ambiguous grant or alias"
        );
    }
    let mut inventory = vec![];
    let mut membership = vec![];
    let mut findings = vec![];
    let mut excluded = vec![];
    let mut all_assets = BTreeSet::new();
    let mut consumers = Vec::new();
    for row in &i.rows {
        ensure!(
            row.from < row.until
                && valid_id(&row.id)
                && valid_id(&row.incarnation)
                && seen.insert(&row.id),
            "ambiguous source row"
        );
        if !usable(i, row) {
            if row.received <= i.known_by {
                excluded.push(row.id.clone());
            }
            continue;
        }
        match row.role {
            Role::Inventory => {
                all_assets.insert(&row.incarnation);
            }
            Role::Membership => consumers.push((&row.id, &row.incarnation)),
        }
        let Some(g) = authorized.remove(&row.id) else {
            continue;
        };
        if row.role != g.role || row.incarnation != g.incarnation {
            return Err(anyhow::anyhow!(
                "source does not match the permitted incarnation"
            ));
        }
        let e = Entry {
            role: g.role,
            row: g.local_row.clone(),
            subject: g.local_subject.clone(),
            locator: g.locator.clone(),
            state: if !g.allow_value {
                State::Withheld
            } else if row.value.is_none() {
                State::Unknown
            } else {
                State::Present
            },
            value: if g.allow_value {
                row.value.clone()
            } else {
                None
            },
        };
        match row.role {
            Role::Inventory => inventory.push(e),
            Role::Membership => membership.push(e),
        }
    }
    inventory.sort_by(|a, b| a.row.cmp(&b.row));
    membership.sort_by(|a, b| a.row.cmp(&b.row));
    consumers.sort();
    excluded.sort();
    let counts = (inventory.len(), membership.len());
    let mut projection = Projection {
        local_case: i.local_case.clone(),
        audience: i.audience.clone(),
        selector: i.selector.clone(),
        at: i.at,
        known_by: i.known_by,
        inventory,
        membership,
        result_revision: String::new(),
    };
    projection.result_revision = fingerprint(&projection)?;
    // The total counts granted memberships only. An explicit count release
    // and a closed, validated inventory can attest zero. The ordinary
    // two-role row export still requires both roles.
    let valid = authorized.is_empty()
        && projection
            .check_rows(i.membership_total.is_some() && i.complete)
            .is_ok()
        && (i.membership_total.is_none() || i.complete);
    for (id, key) in consumers {
        let known = all_assets.contains(key);
        let status = if known {
            Clear
        } else if i.complete {
            Block
        } else {
            Hold
        };
        findings.push(Finding::new(
            format!("member-{id}"),
            key,
            "Inventory join",
            status,
            if known {
                "Membership has a scoped inventory identity."
            } else {
                "The named membership has no matching incarnation at the cut."
            },
            vec![id.clone()],
            if known {
                ""
            } else {
                "Obtain the inventory record valid at selection."
            },
        ));
    }
    findings.push(Finding::new(
        "recipient-coverage",
        &i.selector,
        "Permitted projection",
        if valid { Clear } else { Hold },
        if valid {
            "The permitted row set and its references are complete."
        } else {
            "The requested permitted rows are incomplete."
        },
        vec![],
        "Reconcile row references and parent membership.",
    ));
    if !i.complete || all_assets.is_empty() {
        findings.push(Finding::new(
            "census",
            &i.selector,
            "Inventory coverage",
            Hold,
            "The wider census is open.",
            vec![],
            "Obtain the missing census evidence.",
        ));
    }
    let decision = Verdict::all(findings.iter().map(|f| f.verdict));
    Ok(Report {
        decision,
        findings,
        membership_total: i
            .membership_total
            .filter(|_| valid)
            .map(|release| MembershipTotal {
                value: projection.membership.len(),
                label: (release == TotalRelease::Labeled)
                    .then_some(TotalLabel::PermittedMemberships),
            }),
        projection: (valid && i.membership_total.is_none()).then_some(projection),
        visible_inventory: counts.0,
        visible_memberships: counts.1,
        excluded,
    })
}
pub fn project(report: &Report, audience: &str) -> Result<Projection> {
    let p = report
        .projection
        .as_ref()
        .context("recipient scope unavailable")?;
    ensure!(p.audience == audience, "wrong recipient");
    p.check()?;
    Ok(p.clone())
}
/// Operator-side check of the exact declared selection behind two exports.
/// Replay each private source because its tenant and realm are deliberately
/// absent from the recipient rows. Clear concerns scope alone, not equality
/// of results, identities across revisions, or permission to transfer them.
/// No equivalence between distinct selector keys is inferred.
pub fn compare_export_scope(
    left: (&Input, &Projection),
    right: (&Input, &Projection),
) -> Result<Verdict> {
    let mut complete = true;
    for (source, export) in [left, right] {
        let report = evaluate(source)?;
        ensure!(
            report.projection.as_ref() == Some(export),
            "ledger export does not replay against its selection"
        );
        complete &= report.decision == Verdict::Clear;
    }
    fn grants(i: &Input) -> BTreeMap<&str, &Grant> {
        i.grants.iter().map(|g| (g.source.as_str(), g)).collect()
    }
    let (a, b) = (left.0, right.0);
    Ok(
        if a.tenant != b.tenant
            || a.realm != b.realm
            || a.selector != b.selector
            || a.audience != b.audience
            || a.local_case != b.local_case
            || a.at != b.at
            || a.known_by != b.known_by
            || grants(a) != grants(b)
        {
            Verdict::Block
        } else if complete {
            Verdict::Clear
        } else {
            Verdict::Hold
        },
    )
}

pub fn example(name: &str) -> Result<Input> {
    ensure!(CASES.contains(&name), "unknown ledger example");
    let mut i = Input {
        tenant: "training".into(),
        realm: "west".into(),
        selector: "Orders".into(),
        audience: "customer-demo".into(),
        local_case: "case-local-01".into(),
        at: 20,
        known_by: 30,
        complete: name != "open-inventory",
        rows: vec![],
        grants: vec![],
        membership_total: match name {
            "membership-total" => Some(TotalRelease::Plain),
            "membership-total-labeled" => Some(TotalRelease::Labeled),
            _ => None,
        },
    };
    let mut append = |id: &str, role: Role, unit: &str, alias: &str, subject: &str, value: &str| {
        let source = format!("private-{id}");
        let key = format!("asset-{unit}");
        i.rows.push(Row {
            id: source.clone(),
            tenant: "training".into(),
            realm: "west".into(),
            role,
            incarnation: key.clone(),
            selector: if role == Role::Membership {
                Some("Orders".into())
            } else {
                None
            },
            from: 2,
            until: 100,
            received: 10,
            value: Some(value.into()),
            owner: Some("withheld-owner".into()),
            trace: Some("withheld-trace".into()),
        });
        i.grants.push(Grant {
            source,
            role,
            incarnation: key,
            local_row: alias.into(),
            local_subject: subject.into(),
            locator: format!("evidence-{alias}"),
            allow_value: true,
        });
    };
    append("inv1", Role::Inventory, "1", "I01", "unit-a", "West");
    append("inv2", Role::Inventory, "2", "I02", "unit-b", "West");
    append("member1", Role::Membership, "1", "L01", "unit-a", "Orders");
    if name == "additional-member" || i.membership_total.is_some() {
        append("member2", Role::Membership, "2", "L02", "unit-b", "Orders");
    }
    if i.membership_total.is_some() {
        for n in 3..=12 {
            let unit = n.to_string();
            let subject = format!("unit-{n}");
            append(
                &format!("inv{n}"),
                Role::Inventory,
                &unit,
                &format!("I{n:02}"),
                &subject,
                "West",
            );
            append(
                &format!("member{n}"),
                Role::Membership,
                &unit,
                &format!("L{n:02}"),
                &subject,
                "Orders",
            );
        }
        for grant in &mut i.grants {
            grant.allow_value = false;
        }
    }
    match name {
        "private-variation" => {
            i.rows[0].owner = Some("another-owner".into());
            i.rows[1].trace = Some("a-different-trace".into());
            let mut hidden = i.rows[0].clone();
            hidden.id = "private-third".into();
            hidden.incarnation = "other".into();
            i.rows.push(hidden);
        }
        "unknown-value" => i.rows[0].value = None,
        "wrong-selector" => i.rows[2].selector = Some("another".into()),
        "missing-parent" => {
            i.rows.remove(0);
        }
        _ => {}
    }
    Ok(i)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projection_retains_each_allowed_record_only() {
        let a = project(
            &evaluate(&example("baseline").unwrap()).unwrap(),
            "customer-demo",
        )
        .unwrap();
        let b = project(
            &evaluate(&example("private-variation").unwrap()).unwrap(),
            "customer-demo",
        )
        .unwrap();
        assert_eq!(a, b);
        let wire = serde_json::to_string(&a).unwrap();
        for s in ["private-", "asset-", "withheld-", "owner", "trace"] {
            assert!(!wire.contains(s));
        }
        assert_eq!((a.inventory.len(), a.membership.len()), (2, 1));
    }
    #[test]
    fn missing_or_changed_parent_never_grants_membership() {
        for name in ["wrong-selector", "missing-parent"] {
            let r = evaluate(&example(name).unwrap()).unwrap();
            assert!(r.projection.is_none());
            assert_ne!(r.decision, Verdict::Clear);
        }
        let i = example("additional-member").unwrap();
        let mut r = evaluate(&i).unwrap().projection.unwrap();
        assert_eq!(r.membership.len(), 2);
        r.inventory[0].subject = "other".into();
        assert!(r.check().is_err());
    }
}
