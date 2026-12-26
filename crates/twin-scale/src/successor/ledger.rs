//! Closed, fictional route populations. Only the policy interpretation can be open.
//! The grader table below is literal and does not call the compiler.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Permit,
    Deny,
    OutsideModel,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub id: u16,
    pub subject: u16,
    pub policy: u16,
    pub heavy: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub id: u16,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub route: Route,
    pub policy: Policy,
}

/// The complete object named by an Index.source. The public reader only expands
/// records in a checked root. Object identities cover both tables and the scope.
#[derive(Serialize)]
struct Catalog {
    root: Root,
    partition: Partition,
    closed: bool,
    routes: Vec<Route>,
    policies: [Policy; 3],
}

fn source(root: Root, partition: Partition) -> Catalog {
    use Action::*;
    let changed = if root == Root::Old { 1 } else { 2 };
    let mut facts = vec![
        (103, 13, 1, false),
        (104, 14, changed, false),
        (105, 15, 3, false),
        (121, 21, 1, true),
        (122, 22, 2, true),
    ];
    facts.push(match root {
        Root::Old => (102, 12, 1, true),
        Root::New => (101, 11, 2, true),
    });
    let (one, two) = match partition {
        Partition::Orders => {
            facts.extend([(123, 23, 1, true), (124, 24, 2, true)]);
            (Permit, Deny)
        }
        Partition::Billing => (Deny, Permit),
    };
    Catalog {
        root,
        partition,
        closed: true,
        routes: facts
            .into_iter()
            .map(|(id, subject, policy, heavy)| Route {
                id,
                subject,
                policy,
                heavy,
            })
            .collect(),
        policies: [
            Policy { id: 1, action: one },
            Policy { id: 2, action: two },
            Policy {
                id: 3,
                action: OutsideModel,
            },
        ],
    }
}

impl Catalog {
    fn descriptor(&self) -> Result<Object> {
        let bytes = serde_json::to_vec(self)?;
        Ok(Object {
            root: self.root,
            partition: self.partition,
            bytes: u32::try_from(bytes.len())?,
            sha256: digest(&bytes),
        })
    }
}

pub(super) fn resolve(row: &Row) -> Result<Evidence> {
    let p = row.proof;
    let catalog = source(p.root, p.partition);
    let route = catalog
        .routes
        .iter()
        .find(|r| r.id == p.route)
        .ok_or_else(|| anyhow::anyhow!("route record unavailable"))?;
    let policy = catalog
        .policies
        .iter()
        .find(|r| r.id == p.policy)
        .ok_or_else(|| anyhow::anyhow!("policy record unavailable"))?;
    ensure!(
        route.subject == row.subject && route.heavy == row.heavy && route.policy == policy.id,
        "source dependency mismatch"
    );
    Ok(Evidence {
        route: *route,
        policy: *policy,
    })
}

fn compile(root: Root, partition: Partition) -> Result<Index> {
    let catalog = source(root, partition);
    let mut rows = Vec::new();
    let mut heavy = Vec::new();
    for route in &catalog.routes {
        let policy = catalog
            .policies
            .iter()
            .find(|p| p.id == route.policy)
            .ok_or_else(|| anyhow::anyhow!("fixture dependency unavailable"))?;
        let (claim, gap) = match policy.action {
            Action::Permit => (Claim::RuleAllows, Gap::None),
            Action::Deny => (Claim::RuleDenies, Gap::None),
            Action::OutsideModel => (Claim::Unknown, Gap::UnsupportedPolicy),
        };
        rows.push(Row {
            subject: route.subject,
            heavy: route.heavy,
            claim,
            gap,
            proof: Pointer {
                root,
                partition,
                route: route.id,
                policy: policy.id,
            },
        });
        if route.heavy {
            heavy.push(route.subject);
        }
    }
    heavy.sort_unstable();
    Ok(Index {
        partition,
        source: catalog.descriptor()?,
        closed: catalog.closed,
        counts: Counts {
            rows: u16::try_from(rows.len())?,
            heavy: u16::try_from(heavy.len())?,
            gaps: u16::try_from(rows.iter().filter(|r| r.gap != Gap::None).count())?,
        },
        rows,
        heavy,
    })
}

// Independent answer cards. The raw order, compiler, and candidate are never
// consulted to produce a subject, dependency, claim, gap, count or posting.
fn expected_index(root: Root, partition: Partition) -> Index {
    use Claim::{RuleAllows as A, RuleDenies as D, Unknown as U};
    use Gap::{None as N, UnsupportedPolicy as G};
    let cards = match (root, partition) {
        (Root::Old, Partition::Orders) => vec![
            (12, 102, 1, true, A, N),
            (13, 103, 1, false, A, N),
            (14, 104, 1, false, A, N),
            (15, 105, 3, false, U, G),
            (21, 121, 1, true, A, N),
            (22, 122, 2, true, D, N),
            (23, 123, 1, true, A, N),
            (24, 124, 2, true, D, N),
        ],
        (Root::New, Partition::Orders) => vec![
            (11, 101, 2, true, D, N),
            (13, 103, 1, false, A, N),
            (14, 104, 2, false, D, N),
            (15, 105, 3, false, U, G),
            (21, 121, 1, true, A, N),
            (22, 122, 2, true, D, N),
            (23, 123, 1, true, A, N),
            (24, 124, 2, true, D, N),
        ],
        (Root::Old, Partition::Billing) => vec![
            (12, 102, 1, true, D, N),
            (13, 103, 1, false, D, N),
            (14, 104, 1, false, D, N),
            (15, 105, 3, false, U, G),
            (21, 121, 1, true, D, N),
            (22, 122, 2, true, A, N),
        ],
        (Root::New, Partition::Billing) => vec![
            (11, 101, 2, true, A, N),
            (13, 103, 1, false, D, N),
            (14, 104, 2, false, A, N),
            (15, 105, 3, false, U, G),
            (21, 121, 1, true, D, N),
            (22, 122, 2, true, A, N),
        ],
    };
    let heavy = match (root, partition) {
        (Root::Old, Partition::Orders) => vec![12, 21, 22, 23, 24],
        (Root::New, Partition::Orders) => vec![11, 21, 22, 23, 24],
        (Root::Old, Partition::Billing) => vec![12, 21, 22],
        (Root::New, Partition::Billing) => vec![11, 21, 22],
    };
    let counts = match partition {
        Partition::Orders => Counts {
            rows: 8,
            heavy: 5,
            gaps: 1,
        },
        Partition::Billing => Counts {
            rows: 6,
            heavy: 3,
            gaps: 1,
        },
    };
    let rows = cards
        .into_iter()
        .map(|(subject, route, policy, heavy, claim, gap)| Row {
            subject,
            heavy,
            claim,
            gap,
            proof: Pointer {
                root,
                partition,
                route,
                policy,
            },
        })
        .collect();
    // Independently serialized fixture object inventory (schema v1).
    let (bytes, hash) = match (root, partition) {
        (Root::Old, Partition::Orders) => (
            546,
            "7487da367e7fd46722e55b806a8538d422701007ceea4c4fe9c9f16cfc98827a",
        ),
        (Root::Old, Partition::Billing) => (
            451,
            "8ac730d843b676aed1821198c31eb563032a7294a2f0b3c0af83addd1cda5609",
        ),
        (Root::New, Partition::Orders) => (
            546,
            "0092821e167d13cac15501b0a74b0c1e235139445f935568e822244e90957c04",
        ),
        (Root::New, Partition::Billing) => (
            451,
            "47315268515d62305c914421dc0e65d9f9bc2ed7b2d8c8e6a203409cca50c771",
        ),
    };
    let source = Object {
        root,
        partition,
        bytes,
        sha256: hash.to_owned(),
    };
    Index {
        partition,
        source,
        closed: true,
        counts,
        rows,
        heavy,
    }
}

fn seal(root: Root, parent_id: String, commit: Marker, partitions: Vec<Index>) -> Result<Snapshot> {
    let mut s = Snapshot {
        root,
        model: 1,
        parent_id,
        commit,
        partitions,
        coverage: Coverage {
            through: commit,
            root_id: String::new(),
        },
    };
    s.canonicalize();
    s.coverage.root_id = s.id()?;
    Ok(s)
}

pub(super) fn compiled() -> Result<(Snapshot, Snapshot)> {
    let marker = Marker {
        history: 7,
        epoch: 3,
        position: 410,
    };
    let old = seal(
        Root::Old,
        "0".repeat(64),
        marker,
        vec![
            compile(Root::Old, Partition::Orders)?,
            compile(Root::Old, Partition::Billing)?,
        ],
    )?;
    let new = seal(
        Root::New,
        old.coverage.root_id.clone(),
        Marker {
            position: 420,
            ..marker
        },
        vec![
            compile(Root::New, Partition::Orders)?,
            compile(Root::New, Partition::Billing)?,
        ],
    )?;
    Ok((old, new))
}

pub(super) fn expected() -> (Snapshot, Snapshot) {
    // Frozen independently of seal(). A changed encoder must not silently
    // rewrite the reference when producing an example.
    let old_id = "a2b0846511c18834d1c5ee210d98c6ca917f8953dacd3aaedf297d1f45d453e1";
    let new_id = "d19737600380927fe1d518c31c68f70bf22072daa371ab676b70a9da899dffb2";
    let first = Marker {
        history: 7,
        epoch: 3,
        position: 410,
    };
    let second = Marker {
        history: 7,
        epoch: 3,
        position: 420,
    };
    let old = Snapshot {
        root: Root::Old,
        model: 1,
        parent_id: "0".repeat(64),
        commit: first,
        partitions: vec![
            expected_index(Root::Old, Partition::Orders),
            expected_index(Root::Old, Partition::Billing),
        ],
        coverage: Coverage {
            through: first,
            root_id: old_id.to_owned(),
        },
    };
    let new = Snapshot {
        root: Root::New,
        model: 1,
        parent_id: old_id.to_owned(),
        commit: second,
        partitions: vec![
            expected_index(Root::New, Partition::Orders),
            expected_index(Root::New, Partition::Billing),
        ],
        coverage: Coverage {
            through: second,
            root_id: new_id.to_owned(),
        },
    };
    (old, new)
}

pub(super) fn verify_object(object: &Object) -> Result<bool> {
    Ok(source(object.root, object.partition).descriptor()? == *object)
}
