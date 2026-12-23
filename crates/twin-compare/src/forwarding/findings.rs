use super::*;

impl Outcome {
    pub(super) fn decision(self) -> Verdict {
        match self {
            Self::ModeledTerminal => Verdict::Clear,
            Self::PolicyDenied | Self::Loop => Verdict::Block,
            _ => Verdict::Hold,
        }
    }

    fn reason(self) -> &'static str {
        match self {
            Self::ModeledTerminal => "The model reached a local endpoint.",
            Self::BoundReached => {
                "Transition bound reached. The outcome beyond this prefix is unknown."
            }
            Self::PolicyUnsupported => "The outbound policy decision is unknown.",
            Self::PolicyAmbiguous => "Outbound policy decisions disagree.",
            Self::PolicyDenied => "The outbound policy stops modeled forwarding.",
            Self::RouteUnsupported => "No supplied route supports the destination here.",
            Self::RouteAmbiguous => "Equally ranked routes select different forwarding targets.",
            Self::AdjacencyUnsupported => {
                "The selected next hop has no supporting adjacency here. Its peer is unknown."
            }
            Self::AdjacencyAmbiguous => "Adjacency observations disagree about the selected peer.",
            Self::Loop => "The model returned to a previously visited node in the same scope.",
        }
    }

    pub(super) fn next(self) -> &'static str {
        match self {
            Self::ModeledTerminal => "Keep the modeled endpoint separate from packet delivery.",
            Self::BoundReached => "Review the transition limit before evaluating any further edge.",
            Self::PolicyUnsupported | Self::PolicyAmbiguous => {
                "Check the scoped outbound decision for this destination."
            }
            Self::PolicyDenied => "Review the supplied outbound denial at the stopping node.",
            Self::RouteUnsupported => "Check the scoped route evidence for this destination.",
            Self::RouteAmbiguous => "Resolve the tied forwarding targets before selecting a peer.",
            Self::AdjacencyUnsupported | Self::AdjacencyAmbiguous => {
                "Check the observer, snapshot, realm, VRF, egress and selected next-hop address together."
            }
            Self::Loop => {
                "Review the selected routes and peer observations on the repeated segment."
            }
        }
    }
}

impl Report {
    pub(super) fn explain(&self) -> Vec<Finding> {
        let witnesses = self
            .steps
            .iter()
            .flat_map(|s| {
                s.policy_ids
                    .iter()
                    .chain(&s.route_ids)
                    .chain(&s.adjacency_ids)
            })
            .chain(&self.terminal_ids)
            .cloned()
            .collect();
        let mut rows = vec![Finding::new(
            "forward-000",
            self.path.last().expect("the start node is always present"),
            "Modeled forwarding",
            self.decision,
            format!(
                "{} Path {} toward {}. Used {} of {} transitions. Actual packet delivery is unknown.",
                self.outcome.reason(),
                self.path.join(" → "),
                self.destination,
                self.transitions,
                self.max_transitions,
            ),
            witnesses,
            &self.next,
        )];

        for (index, step) in self.steps.iter().enumerate() {
            let row =
                |stage: &str, label: &str, verdict: Verdict, detail: String, ids: &[String]| {
                    Finding::new(
                        format!("forward-{:03}-{stage}", index + 1),
                        &step.observer,
                        label,
                        verdict,
                        detail,
                        ids.to_vec(),
                        if verdict == Verdict::Clear {
                            ""
                        } else {
                            &self.next
                        },
                    )
                };
            if let Some(p) = &step.policy {
                rows.push(row(
                    "1-policy",
                    "Outbound policy",
                    if p.action == Action::Permit {
                        Verdict::Clear
                    } else {
                        Verdict::Block
                    },
                    format!("Supplied decision for {} is {:?}.", p.destination, p.action),
                    &step.policy_ids,
                ));
            }
            if let Some(r) = &step.route {
                rows.push(row(
                    "2-route",
                    "Selected route",
                    Verdict::Clear,
                    format!(
                        "{}/{} with preference {} selects {} on {}.",
                        r.prefix.network, r.prefix.length, r.preference, r.next_hop, r.egress
                    ),
                    &step.route_ids,
                ));
            }
            if let (Some(a), Some(n)) = (&step.adjacency, step.transition) {
                rows.push(row(
                    "3-adjacency",
                    "Observed adjacency",
                    Verdict::Clear,
                    format!(
                        "Transition {n} from {} to {} uses {} on {}.",
                        a.observer, a.peer, a.next_hop, a.egress
                    ),
                    &step.adjacency_ids,
                ));
            }
            if step.transition.is_none() && self.decision == Verdict::Hold {
                let (stage, label, ids) = if step.policy.is_none() {
                    ("1-policy", "Outbound policy", &step.policy_ids)
                } else if step.route.is_none() {
                    ("2-route", "Route selection", &step.route_ids)
                } else {
                    ("3-adjacency", "Adjacency resolution", &step.adjacency_ids)
                };
                rows.push(row(
                    stage,
                    label,
                    Verdict::Hold,
                    self.outcome.reason().into(),
                    ids,
                ));
            }
        }
        rows
    }
}
