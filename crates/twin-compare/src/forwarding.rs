//! Deterministic, single-snapshot forwarding model for synthetic IPv4 data.
//! Each outbound lookup requires a supplied destination-specific policy
//! decision, an unambiguous best route, then separate adjacency evidence.
//! A local endpoint terminates the model on arrival. No observation in this
//! study establishes that a real packet was sent or received.
use crate::{Finding, Verdict, fingerprint, valid_id};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, net::Ipv4Addr};

pub use crate::query::Prefix;
pub use twin_explain::direct::Action;

mod engine;
mod examples;
mod findings;
#[cfg(test)]
mod tests;

pub use engine::evaluate;
pub use examples::{CASES, example};

pub const MAX_TRANSITIONS: u16 = 128;
const MAX_RECORDS: usize = 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub realm: String,
    pub vrf: String,
    pub snapshot: String,
}

impl Scope {
    fn valid(&self) -> bool {
        valid_id(&self.realm) && valid_id(&self.vrf) && valid_id(&self.snapshot)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub scope: Scope,
    pub start: String,
    pub destination: Ipv4Addr,
    /// One unit for each supported edge, including a return to a visited node.
    pub max_transitions: u16,
    pub policies: Vec<Policy>,
    pub routes: Vec<Route>,
    pub adjacencies: Vec<Adjacency>,
    pub terminals: Vec<Terminal>,
}

/// Supplied result of outbound policy evaluation for this exact destination.
/// A configured permit rule alone is insufficient to supply this result.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub id: String,
    pub scope: Scope,
    pub observer: String,
    pub destination: Ipv4Addr,
    pub action: Action,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub id: String,
    pub scope: Scope,
    pub observer: String,
    pub prefix: Prefix,
    /// Lower values win among equally specific matching prefixes.
    pub preference: u16,
    pub egress: String,
    pub next_hop: Ipv4Addr,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adjacency {
    pub id: String,
    pub scope: Scope,
    pub observer: String,
    pub egress: String,
    pub next_hop: Ipv4Addr,
    pub peer: String,
}

/// An explicit local endpoint for the destination, never inferred from a
/// missing route or the number of successors.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terminal {
    pub id: String,
    pub scope: Scope,
    pub observer: String,
    pub destination: Ipv4Addr,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    ModeledTerminal,
    BoundReached,
    PolicyUnsupported,
    PolicyAmbiguous,
    PolicyDenied,
    RouteUnsupported,
    RouteAmbiguous,
    AdjacencyUnsupported,
    AdjacencyAmbiguous,
    Loop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Unknown,
}

/// IDs include every equally ranked observation, even when they conflict.
/// A selected record represents an agreed value, with the lowest ID used
/// only to select a stable representative among corroborating observations.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub observer: String,
    pub policy: Option<Policy>,
    pub policy_ids: Vec<String>,
    pub route: Option<Route>,
    pub route_ids: Vec<String>,
    pub adjacency: Option<Adjacency>,
    pub adjacency_ids: Vec<String>,
    /// One-based edge index. None for an attempted lookup that stopped here.
    pub transition: Option<u16>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    /// Clear means only that the supplied model reached its local endpoint.
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    pub scope: Scope,
    pub destination: Ipv4Addr,
    /// Canonical supplied evidence only. The question's bound is independent.
    pub evidence_revision: String,
    pub max_transitions: u16,
    pub transitions: u16,
    pub path: Vec<String>,
    pub steps: Vec<Step>,
    pub outcome: Outcome,
    pub terminal: Option<Terminal>,
    pub terminal_ids: Vec<String>,
    pub actual_delivery: Delivery,
    pub next: String,
}

impl Route {
    // Called after validation has restricted prefixes to /24 through /32.
    fn network_for(&self, ip: Ipv4Addr) -> Ipv4Addr {
        Ipv4Addr::from(u32::from(ip) & (u32::MAX << (32 - self.prefix.length)))
    }
}

impl Input {
    fn canonical(&self) -> Result<Self> {
        ensure!(
            self.scope.valid() && valid_id(&self.start) && self.destination.is_documentation(),
            "expected a synthetic scoped start and documentation IPv4 destination"
        );
        ensure!(
            self.max_transitions <= MAX_TRANSITIONS,
            "forwarding transition limit"
        );
        ensure!(
            self.policies.len() + self.routes.len() + self.adjacencies.len() + self.terminals.len()
                <= MAX_RECORDS,
            "forwarding observation limit"
        );
        let mut seen = BTreeSet::new();
        let mut unique = |id: &str, scope: &Scope, observer: &str| {
            valid_id(id) && scope.valid() && valid_id(observer) && seen.insert(id.to_owned())
        };
        for p in &self.policies {
            ensure!(
                unique(&p.id, &p.scope, &p.observer)
                    && p.destination.is_documentation()
                    && matches!(p.action, Action::Permit | Action::Deny | Action::Reject),
                "invalid or duplicate outbound policy decision"
            );
        }
        for r in &self.routes {
            ensure!(
                unique(&r.id, &r.scope, &r.observer)
                    && valid_id(&r.egress)
                    && r.next_hop.is_documentation()
                    && r.prefix.network.is_documentation()
                    && (24..=32).contains(&r.prefix.length)
                    && r.network_for(r.prefix.network) == r.prefix.network,
                "invalid or duplicate route, expected a canonical documentation prefix"
            );
        }
        for a in &self.adjacencies {
            ensure!(
                unique(&a.id, &a.scope, &a.observer)
                    && valid_id(&a.egress)
                    && a.next_hop.is_documentation()
                    && valid_id(&a.peer),
                "invalid or duplicate adjacency observation"
            );
        }
        for t in &self.terminals {
            ensure!(
                unique(&t.id, &t.scope, &t.observer) && t.destination.is_documentation(),
                "invalid or duplicate local endpoint"
            );
        }
        let mut x = self.clone();
        x.policies.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        x.routes.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        x.adjacencies.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        x.terminals.sort_unstable_by(|a, b| a.id.cmp(&b.id));
        Ok(x)
    }
}
