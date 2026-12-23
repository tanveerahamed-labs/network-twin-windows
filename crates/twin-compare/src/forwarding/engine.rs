use super::*;
use std::cmp::Reverse;

use Outcome::*;

/// The canonical order is for provenance only. Conflicting observations
/// never receive a tie-break based on their ID or arrival order.
fn agreed<'a, T: Clone + 'a>(
    rows: impl Iterator<Item = &'a T>,
    ids: &mut Vec<String>,
    id: fn(&T) -> &str,
    agrees: fn(&T, &T) -> bool,
    missing: Outcome,
    ambiguous: Outcome,
) -> Result<T, Outcome> {
    let mut rows = rows.inspect(|row| ids.push(id(row).to_owned()));
    let first = rows.next().ok_or(missing)?;
    let mut conflict = false;
    for row in rows {
        conflict |= !agrees(first, row);
    }
    if conflict {
        Err(ambiguous)
    } else {
        Ok(first.clone())
    }
}

fn rank(route: &Route) -> (Reverse<u8>, u16) {
    (Reverse(route.prefix.length), route.preference)
}

impl Step {
    fn resolve(&mut self, x: &Input) -> Result<String, Outcome> {
        let policy = agreed(
            x.policies.iter().filter(|p| {
                p.scope == x.scope && p.observer == self.observer && p.destination == x.destination
            }),
            &mut self.policy_ids,
            |p| &p.id,
            |a, b| a.action == b.action,
            PolicyUnsupported,
            PolicyAmbiguous,
        )?;
        let permit = policy.action == Action::Permit;
        self.policy = Some(policy);
        if !permit {
            return Err(PolicyDenied);
        }

        let matches = x.routes.iter().filter(|r| {
            r.scope == x.scope
                && r.observer == self.observer
                && r.network_for(x.destination) == r.prefix.network
        });
        let best = matches.clone().map(rank).min().ok_or(RouteUnsupported)?;
        let route = agreed(
            matches.filter(|r| rank(r) == best),
            &mut self.route_ids,
            |r| &r.id,
            |a, b| a.egress == b.egress && a.next_hop == b.next_hop,
            RouteUnsupported,
            RouteAmbiguous,
        )?;

        // Keep the selected route even on an unsupported or conflicting
        // resolution. Never retry a worse route to obtain a continuation.
        let route = self.route.insert(route);
        let adjacency = agreed(
            x.adjacencies.iter().filter(|a| {
                a.scope == route.scope
                    && a.observer == route.observer
                    && a.egress == route.egress
                    && a.next_hop == route.next_hop
            }),
            &mut self.adjacency_ids,
            |a| &a.id,
            |a, b| a.peer == b.peer,
            AdjacencyUnsupported,
            AdjacencyAmbiguous,
        )?;
        Ok(self.adjacency.insert(adjacency).peer.clone())
    }
}

pub fn evaluate(input: &Input) -> Result<Report> {
    let x = input.canonical()?;
    let evidence_revision = fingerprint(&(&x.policies, &x.routes, &x.adjacencies, &x.terminals))?;
    let mut path = vec![x.start.clone()];
    let mut seen = BTreeSet::new();
    let mut current = x.start.clone();
    let mut steps = Vec::new();
    let mut transitions = 0;
    let mut terminal = None;
    let mut terminal_ids = Vec::new();

    let outcome = loop {
        if !seen.insert(current.clone()) {
            break Loop;
        }
        // Test arrival locally, including at the starting node and exactly
        // at the edge bound. No outbound evidence is queried at that bound.
        for endpoint in x.terminals.iter().filter(|t| {
            t.scope == x.scope && t.observer == current && t.destination == x.destination
        }) {
            terminal_ids.push(endpoint.id.clone());
            terminal.get_or_insert_with(|| endpoint.clone());
        }
        if terminal.is_some() {
            break ModeledTerminal;
        }
        if transitions == x.max_transitions {
            break BoundReached;
        }
        let mut step = Step {
            observer: current.clone(),
            ..Step::default()
        };
        let next = match step.resolve(&x) {
            Ok(next) => next,
            Err(reason) => {
                steps.push(step);
                break reason;
            }
        };
        transitions += 1;
        step.transition = Some(transitions);
        steps.push(step);
        path.push(next.clone());
        current = next;
    };

    let mut report = Report {
        decision: outcome.decision(),
        findings: Vec::new(),
        scope: x.scope,
        destination: x.destination,
        evidence_revision,
        max_transitions: x.max_transitions,
        transitions,
        path,
        steps,
        outcome,
        terminal,
        terminal_ids,
        actual_delivery: Delivery::Unknown,
        next: outcome.next().into(),
    };
    report.findings = report.explain();
    Ok(report)
}
