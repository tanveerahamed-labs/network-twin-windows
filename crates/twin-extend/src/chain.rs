//! P43 is one closed synthetic case. The catalog fixes each item's identity,
//! direction, release and role. No observation transfers to another trial.

use crate::{Assessment, Decision};
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const SCOPE: &str = "trial-1";
const FILTER: &str = "gate-1";
const MAX_ROWS: usize = 32;
// Of the 16 KiB detail limit, reserve half for the heading, scope and
// 32 complete record IDs, states and release diagnostics (under 240 bytes each).
const INLINE_ALTERNATIVE_BYTES: usize = 8 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    replies: Vec<Reply>,
    observations: Vec<Observation>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    id: String,
    scope: String,
    release: Option<String>,
    item: Item,
    state: ReplyState,
    // Named records admit an explicit [] and an omitted collection.
    // Preserve both shapes through the subsequent field-by-field check.
    #[serde(default)]
    alternatives: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Item {
    SourcePort,
    UplinkPort,
    IngressPort,
    Filter,
    VlanCandidate,
    PolicyCandidate,
    ForwardPort,
    NextPort,
    TargetPort,
    RouteCandidate,
    NeighborCandidate,
    ReturnCandidate,
    SideNeighborA,
    SideNeighborB,
    SpareA,
    SpareB,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ReplyState {
    Present,
    Candidate,
    Ambiguous,
    Empty,
    Malformed,
    Unseen,
}

impl ReplyState {
    fn description(self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::Candidate => "candidate only",
            Self::Ambiguous => "ambiguous",
            Self::Empty => "complete empty result",
            Self::Malformed => "malformed payload",
            Self::Unseen => "unseen variant",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    id: String,
    scope: String,
    release: Option<String>,
    fact: Fact,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Fact {
    Attachment {
        attached: Option<bool>,
    },
    Vlan {
        member: Option<bool>,
    },
    Route {
        state: Option<Route>,
    },
    NextHop {
        state: Option<Resolution>,
    },
    IngressPolicy {
        filter: Option<String>,
        tcp443: Option<Action>,
        tcp22: Option<Action>,
    },
    Return {
        observed: Option<bool>,
    },
    Receipt {
        observed: Option<bool>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Route {
    Installed,
    Candidate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Resolution {
    Resolved,
    Incomplete,
    Ambiguous,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Permit,
    Deny,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Need {
    Both,
    Forward,
    Side,
}

// The ordered catalogs also set the reporting order. No input position or
// caller-provided record ID carries semantic weight.
const ITEMS: &[(Item, &str, &str, &str, ReplyState, Need)] = {
    use Item::*;
    use Need::*;
    use ReplyState::*;
    &[
        (
            SourcePort,
            "source_port",
            "Source access port",
            "r1",
            Present,
            Both,
        ),
        (
            UplinkPort,
            "uplink_port",
            "Access uplink",
            "r1",
            Present,
            Both,
        ),
        (
            IngressPort,
            "ingress_port",
            "Filter ingress port",
            "r2",
            Present,
            Both,
        ),
        (
            Filter,
            "filter",
            "Required filter gate-1",
            "r2",
            Present,
            Both,
        ),
        (
            VlanCandidate,
            "vlan_candidate",
            "Candidate VLAN",
            "r1",
            Candidate,
            Both,
        ),
        (
            PolicyCandidate,
            "policy_candidate",
            "Candidate ingress policy",
            "r2",
            Candidate,
            Both,
        ),
        (
            ForwardPort,
            "forward_port",
            "Forwarding port",
            "r2",
            Present,
            Forward,
        ),
        (
            NextPort,
            "next_port",
            "Next-hop port",
            "r2",
            Present,
            Forward,
        ),
        (
            TargetPort,
            "target_port",
            "Service port",
            "r2",
            Present,
            Forward,
        ),
        (
            RouteCandidate,
            "route_candidate",
            "Candidate route",
            "r2",
            Candidate,
            Forward,
        ),
        (
            NeighborCandidate,
            "neighbor_candidate",
            "Candidate neighbor",
            "r2",
            Candidate,
            Forward,
        ),
        (
            ReturnCandidate,
            "return_candidate",
            "Candidate return path",
            "r2",
            Candidate,
            Forward,
        ),
        (
            SideNeighborA,
            "side_neighbor_a",
            "Other neighbor A",
            "r1",
            Ambiguous,
            Side,
        ),
        (
            SideNeighborB,
            "side_neighbor_b",
            "Other neighbor B",
            "r2",
            Ambiguous,
            Side,
        ),
        (SpareA, "spare_a", "Spare A", "r1", Present, Side),
        (SpareB, "spare_b", "Spare B", "r2", Present, Side),
    ]
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Stage {
    Attachment,
    Vlan,
    Route,
    NextHop,
    Policy,
    Return,
    Receipt,
}

const STAGES: &[(Stage, &str, &str, &str, Need)] = {
    use Need::*;
    use Stage::*;
    &[
        (Attachment, "attachment", "Source attachment", "r1", Both),
        (Vlan, "vlan", "VLAN membership", "r1", Both),
        (Route, "route", "Installed forward route", "r2", Forward),
        (NextHop, "next_hop", "Next-hop resolution", "r2", Forward),
        (
            Policy,
            "ingress_policy",
            "Effective ingress decisions",
            "r2",
            Both,
        ),
        (Return, "return", "Return observation", "r2", Forward),
        (Receipt, "receipt", "Terminal receipt", "r2", Forward),
    ]
};

fn identifier(value: &str) -> Result<()> {
    ensure!(
        (1..=48).contains(&value.len())
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)),
        "Expected an ASCII identifier of 1 to 48 letters, digits, dots, underscores or hyphens"
    );
    Ok(())
}

fn validate(input: &Input) -> Result<()> {
    ensure!(
        input.replies.len() <= MAX_ROWS && input.observations.len() <= MAX_ROWS,
        "At most 32 replies and 32 observations are supported"
    );
    let mut ids = BTreeSet::new();
    let replies = input.replies.iter().map(|r| (&r.id, &r.scope, &r.release));
    let observations = input
        .observations
        .iter()
        .map(|r| (&r.id, &r.scope, &r.release));
    for (id, scope, release) in replies.chain(observations) {
        identifier(id)?;
        identifier(scope)?;
        if let Some(release) = release {
            identifier(release)?;
        }
        ensure!(ids.insert(id), "Repeated evidence ID {id}");
    }
    for reply in &input.replies {
        if reply.state == ReplyState::Ambiguous {
            ensure!(
                (2..=8).contains(&reply.alternatives.len()),
                "Record {} needs two to eight alternatives",
                reply.id
            );
            let mut distinct = BTreeSet::new();
            for alternative in &reply.alternatives {
                identifier(alternative)?;
                ensure!(
                    distinct.insert(alternative),
                    "Record {} repeats an alternative",
                    reply.id
                );
            }
        } else {
            ensure!(
                reply.alternatives.is_empty(),
                "Only ambiguous replies can have alternatives"
            );
        }
    }
    for row in &input.observations {
        if let Fact::IngressPolicy {
            filter: Some(filter),
            ..
        } = &row.fact
        {
            identifier(filter)?;
        }
    }
    Ok(())
}

fn release_description(actual: Option<&str>, required: &str) -> String {
    match actual {
        Some(value) if value == required => value.to_owned(),
        Some(value) => format!("unsupported release {value} for this item, expected {required}"),
        None => format!("missing release, expected {required}"),
    }
}

fn policy_action(action: Option<Action>, expected: Action) -> Decision {
    match action {
        None => Decision::Hold,
        Some(value) if value == expected => Decision::Clear,
        Some(_) => Decision::Block,
    }
}

fn action_label(action: Option<Action>) -> &'static str {
    match action {
        Some(Action::Permit) => "permit",
        Some(Action::Deny) => "deny",
        None => "unknown",
    }
}

impl Fact {
    fn stage(&self) -> Stage {
        match self {
            Self::Attachment { .. } => Stage::Attachment,
            Self::Vlan { .. } => Stage::Vlan,
            Self::Route { .. } => Stage::Route,
            Self::NextHop { .. } => Stage::NextHop,
            Self::IngressPolicy { .. } => Stage::Policy,
            Self::Return { .. } => Stage::Return,
            Self::Receipt { .. } => Stage::Receipt,
        }
    }

    // These are local judgments. The caller separately checks release,
    // uniqueness and scope before using either decision.
    fn read(&self) -> (Decision, Decision, String) {
        use Decision::{Clear, Hold};
        let (decision, detail) = match self {
            Self::Attachment { attached } => match attached {
                Some(true) => (Clear, "source attached"),
                Some(false) => (Hold, "source detached (attached=false)"),
                None => (Hold, "attachment unknown"),
            },
            Self::Vlan { member } => match member {
                Some(true) => (Clear, "VLAN membership confirmed"),
                Some(false) => (Hold, "source is not a VLAN member (member=false)"),
                None => (Hold, "VLAN membership unknown"),
            },
            Self::Route { state } => match state {
                Some(Route::Installed) => (Clear, "route installed"),
                Some(Route::Candidate) => (Hold, "candidate route only, installation unproven"),
                None => (Hold, "installation state unknown"),
            },
            Self::NextHop { state } => match state {
                Some(Resolution::Resolved) => (Clear, "next hop resolved"),
                Some(Resolution::Ambiguous) => (Hold, "next hop ambiguous"),
                Some(Resolution::Incomplete) => (Hold, "next hop incomplete"),
                None => (Hold, "next-hop resolution unknown"),
            },
            Self::IngressPolicy {
                filter,
                tcp443,
                tcp22,
            } => {
                let label = filter.as_deref().unwrap_or("(missing)");
                let detail = format!(
                    "filter {label} reports TCP 443 {} and TCP 22 {}",
                    action_label(*tcp443),
                    action_label(*tcp22)
                );
                if label != FILTER {
                    return (Hold, Hold, format!("{detail}, required gate-1 unproven"));
                }
                return (
                    policy_action(*tcp443, Action::Permit),
                    policy_action(*tcp22, Action::Deny),
                    detail,
                );
            }
            Self::Return { observed } => match observed {
                Some(true) => (Clear, "return observed"),
                Some(false) => (Hold, "return unobserved"),
                None => (Hold, "return unknown"),
            },
            Self::Receipt { observed } => match observed {
                Some(true) => (Clear, "terminal receipt observed"),
                Some(false) => (Hold, "terminal receipt unobserved"),
                None => (Hold, "terminal receipt unknown"),
            },
        };
        (decision, decision, detail.to_owned())
    }
}

struct Question {
    decision: Decision,
    gaps: Vec<&'static str>,
    witnesses: Vec<String>,
    replies: usize,
    stages: usize,
}

impl Question {
    fn new() -> Self {
        Self {
            decision: Decision::Clear,
            gaps: Vec::new(),
            witnesses: Vec::new(),
            replies: 0,
            stages: 0,
        }
    }

    fn add(&mut self, decision: Decision, title: &'static str, witnesses: &[String], stage: bool) {
        self.decision = self.decision.max(decision);
        match decision {
            Decision::Hold => self.gaps.push(title),
            Decision::Clear if stage => self.stages += 1,
            Decision::Clear => self.replies += 1,
            Decision::Block => {}
        }
        for pointer in witnesses {
            if !self.witnesses.contains(pointer) {
                self.witnesses.push(pointer.clone());
            }
        }
    }

    fn emit(mut self, report: &mut Assessment, id: &str, conclusion: &str) {
        // 64 actual rows plus two parent pointers can exceed the finding cap.
        // Each item finding still points to every individual source row.
        if self.witnesses.len() > 64 {
            self.witnesses = vec![
                "/input/replies".to_owned(),
                "/input/observations".to_owned(),
            ];
        }
        let mut detail = match self.decision {
            Decision::Clear if id == "tcp-443" =>
                "The synthetic records support ingress permit, installed forwarding, resolution, return and terminal receipt.".to_owned(),
            Decision::Clear =>
                "The attachment, VLAN and effective gate-1 denial establish only the scoped ingress decision.".to_owned(),
            Decision::Hold =>
                "The supplied records cannot establish the complete claim.".to_owned(),
            Decision::Block =>
                "The effective gate-1 action directly contradicts the required action.".to_owned(),
        };
        if !self.gaps.is_empty() {
            detail.push_str(&format!(
                " Unresolved evidence includes {}.",
                self.gaps.join(", ")
            ));
        }
        report.finding(id, self.decision, conclusion, detail, self.witnesses);
    }
}

fn describe_group(rows: Vec<String>, required: &str) -> String {
    match rows.len() {
        0 => format!("Missing in trial-1. This item requires {required}."),
        1 => format!("{}.", rows.join(" ")),
        _ => format!(
            "Multiple records for one item in trial-1. Reconcile all versions before use. {}.",
            rows.join(". ")
        ),
    }
}

// Report what the matching observations said without combining distinct
// observations into a synthetic policy record or taking a majority vote.
fn action_agreement(actions: impl Iterator<Item = Option<Action>>) -> &'static str {
    let mut permit = false;
    let mut deny = false;
    let mut unknown = false;
    for action in actions {
        match action {
            Some(Action::Permit) => permit = true,
            Some(Action::Deny) => deny = true,
            None => unknown = true,
        }
    }
    match (permit, deny, unknown) {
        (true, true, true) => "conflicting permit and deny actions plus missing values",
        (true, true, false) => "conflicting permit and deny actions",
        (true, false, false) => "only permit actions",
        (false, true, false) => "only deny actions",
        (true, false, true) => "permit actions and missing values",
        (false, true, true) => "deny actions and missing values",
        (false, false, _) => "no recorded action",
    }
}

fn off_scope(report: &mut Assessment, id: &str, scope: &str, pointer: String) {
    report.finding(
        format!("record-{id}"),
        Decision::Clear,
        format!("{id} belongs to a different trial"),
        format!("Scope {scope} differs from trial-1. Excluded from both decisions."),
        vec![pointer],
    );
}

pub fn evaluate(input: &Input) -> Result<Assessment> {
    validate(input)?;
    let mut report = Assessment::new(
        Decision::Hold,
        "Can trial-1 explain TCP 443 and show TCP 22 denied at gate-1?",
        "",
        "",
    );
    let mut tcp443 = Question::new();
    let mut tcp22 = Question::new();
    let mut replies: Vec<_> = input.replies.iter().enumerate().collect();
    let mut observations: Vec<_> = input.observations.iter().enumerate().collect();
    replies.sort_by(|(_, a), (_, b)| a.id.cmp(&b.id));
    observations.sort_by(|(_, a), (_, b)| a.id.cmp(&b.id));
    for &(index, row) in &replies {
        if row.scope != SCOPE {
            off_scope(
                &mut report,
                &row.id,
                &row.scope,
                format!("/input/replies/{index}"),
            );
        }
    }
    for &(index, row) in &observations {
        if row.scope != SCOPE {
            off_scope(
                &mut report,
                &row.id,
                &row.scope,
                format!("/input/observations/{index}"),
            );
        }
    }
    replies.retain(|(_, row)| row.scope == SCOPE);
    observations.retain(|(_, row)| row.scope == SCOPE);
    let excluded =
        input.replies.len() + input.observations.len() - replies.len() - observations.len();
    let mut empty = 0;
    let mut side = 0;
    let mut unsupported = 0;
    for &(item, key, title, release, expected, need) in ITEMS {
        // Use the same representation for the whole group. Reordering the
        // source rows must never select which alternatives remain visible.
        let inline_options = replies
            .iter()
            .filter(|(_, row)| row.item == item)
            .flat_map(|(_, row)| &row.alternatives)
            .map(|name| name.len() + " or ".len())
            .sum::<usize>()
            <= INLINE_ALTERNATIVE_BYTES;
        let mut pointers = Vec::new();
        let mut notes = Vec::new();
        let mut meets = false;
        for &(index, row) in &replies {
            if row.item != item {
                continue;
            }
            pointers.push(format!("/input/replies/{index}"));
            let applicable = row.release.as_deref() == Some(release);
            if need == Need::Side {
                side += 1;
            }
            if !applicable {
                unsupported += 1;
            } else if row.state == ReplyState::Empty {
                empty += 1;
            }
            meets = applicable && row.state == expected;
            let mut description = format!(
                "{} reports {} ({})",
                row.id,
                row.state.description(),
                release_description(row.release.as_deref(), release)
            );
            if !row.alternatives.is_empty() {
                if inline_options {
                    let mut options = row.alternatives.clone();
                    options.sort();
                    description.push_str(&format!(", alternatives {}", options.join(" or ")));
                } else {
                    description.push_str(&format!(
                        ", {} alternatives listed in the cited reply",
                        row.alternatives.len()
                    ));
                }
            }
            if applicable && row.state == ReplyState::Empty {
                description.push_str(", supported with zero rows");
            }
            notes.push(description);
        }
        let repeated = notes.len() > 1;
        let supported = notes.len() == 1 && meets;
        let mut detail = describe_group(notes, release);
        if pointers.is_empty() {
            pointers.push("/input/replies".to_owned());
        }
        let decision = if need == Need::Side {
            detail.push_str(" Side inventory only. Excluded from both decisions.");
            if repeated {
                Decision::Hold
            } else {
                Decision::Clear
            }
        } else if supported {
            Decision::Clear
        } else {
            detail.push_str(&format!(
                " The required reply must report {}.",
                expected.description()
            ));
            Decision::Hold
        };
        if need != Need::Side {
            tcp443.add(decision, title, &pointers, false);
            if need == Need::Both {
                tcp22.add(decision, title, &pointers, false);
            }
        }
        report.finding(format!("reply-{key}"), decision, title, detail, pointers);
    }
    let mut duplicate_policy = String::new();
    for &(stage, key, title, release, need) in STAGES {
        let mut pointers = Vec::new();
        let mut notes = Vec::new();
        let mut matching_actions = Vec::new();
        let mut outcomes = (Decision::Hold, Decision::Hold);
        for &(index, row) in &observations {
            if row.fact.stage() != stage {
                continue;
            }
            pointers.push(format!("/input/observations/{index}"));
            let (forward, ingress, description) = row.fact.read();
            notes.push(format!(
                "{} reports {} ({})",
                row.id,
                description,
                release_description(row.release.as_deref(), release)
            ));
            if row.release.as_deref() == Some(release) {
                outcomes = (forward, ingress);
                if let Fact::IngressPolicy {
                    filter,
                    tcp443,
                    tcp22,
                } = &row.fact
                    && filter.as_deref() == Some(FILTER)
                {
                    matching_actions.push((*tcp443, *tcp22));
                }
            } else {
                unsupported += 1;
            }
        }
        if notes.len() != 1 {
            outcomes = (Decision::Hold, Decision::Hold);
        }
        if stage == Stage::Policy && notes.len() > 1 {
            duplicate_policy = format!(
                " Both questions require exactly one trial-1 ingress policy observation. Received {}. Among {} matching r2 gate-1 records, TCP 443 has {} and TCP 22 has {}.",
                notes.len(),
                matching_actions.len(),
                action_agreement(matching_actions.iter().map(|pair| pair.0)),
                action_agreement(matching_actions.iter().map(|pair| pair.1)),
            );
        }
        if pointers.is_empty() {
            pointers.push("/input/observations".to_owned());
        }
        tcp443.add(outcomes.0, title, &pointers, true);
        if need == Need::Both {
            tcp22.add(outcomes.1, title, &pointers, true);
        }
        let mut detail = describe_group(notes, release);
        if stage == Stage::Policy {
            detail.push_str(&duplicate_policy);
        }
        report.finding(
            format!("observation-{key}"),
            outcomes.0.max(outcomes.1),
            title,
            detail,
            pointers,
        );
    }
    report.decision = tcp443.decision.max(tcp22.decision);
    let forward_title = match tcp443.decision {
        Decision::Clear => "TCP 443 explained through synthetic receipt",
        Decision::Hold => "TCP 443 explanation incomplete",
        Decision::Block => "TCP 443 denied at gate-1 despite the required permit",
    };
    let ingress_title = match tcp22.decision {
        Decision::Clear => "TCP 22 denied as required at gate-1",
        Decision::Hold => "TCP 22 denial at gate-1 unproven",
        Decision::Block => "TCP 22 permitted at gate-1 despite the required denial",
    };
    report.summary = format!("Synthetic trial-1 only. {forward_title}. {ingress_title}.");
    report.summary.push_str(&duplicate_policy);
    report.next = match report.decision {
        Decision::Clear => "Keep the result within this trial. It certifies no native reader or actual delivery.".to_owned(),
        Decision::Hold => format!(
            "Reconcile the trial-1 evidence for {} and review the remaining holds.",
            tcp443.gaps.first().or_else(|| tcp22.gaps.first()).copied().unwrap_or("both questions")
        ),
        Decision::Block => "Review the contrary gate-1 observation alongside any unresolved stages in the synthetic record.".to_owned(),
    };
    report.metric("Replies in trial-1", replies.len());
    report.metric("Observations in trial-1", observations.len());
    report.metric("TCP 443 required replies", format!("{}/12", tcp443.replies));
    report.metric(
        "TCP 443 supporting observations",
        format!("{}/7", tcp443.stages),
    );
    report.metric("TCP 22 required replies", format!("{}/6", tcp22.replies));
    report.metric(
        "TCP 22 supporting observations",
        format!("{}/3", tcp22.stages),
    );
    report.metric("Side replies", side);
    report.metric("Other-scope records", excluded);
    report.metric("Unsupported or missing releases", unsupported);
    report.metric("Supported empty replies", empty);
    for (label, state) in [
        ("Ambiguous replies", ReplyState::Ambiguous),
        ("Malformed replies", ReplyState::Malformed),
        ("Unseen reply variants", ReplyState::Unseen),
    ] {
        report.metric(
            label,
            replies.iter().filter(|(_, row)| row.state == state).count(),
        );
    }
    tcp443.emit(&mut report, "tcp-443", forward_title);
    tcp22.emit(&mut report, "tcp-22", ingress_title);
    report.findings.rotate_right(2);
    report.finding(
        "scope",
        Decision::Clear,
        "One synthetic trial",
        "The catalog fixes the source, service, context and ports. Candidate state alone cannot prove installation, a filter outcome or receipt. Side records confer no reader qualification.",
        vec!["/input".to_owned()],
    );
    Ok(report)
}

pub const EXAMPLES: &[(&str, &str)] = &[
    (
        "complete",
        "Sixteen replies and seven decisive observations",
    ),
    ("inventory", "Inventory and candidates alone"),
    ("missing-port", "Withhold the service port"),
    ("candidate-route", "Route installation unproven"),
    ("conflict", "Two incompatible ingress observations"),
    (
        "opposite",
        "Effective decisions contradict both requirements",
    ),
    ("empty", "Supported empty replies in both releases"),
    ("malformed", "Malformed payloads in both releases"),
    ("unseen", "Unseen variants in both releases"),
];

fn trial_observation(id: &str, release: &str, fact: Fact) -> Observation {
    Observation {
        id: id.to_owned(),
        scope: SCOPE.to_owned(),
        release: Some(release.to_owned()),
        fact,
    }
}

fn contrary_policy() -> Fact {
    Fact::IngressPolicy {
        filter: Some(FILTER.to_owned()),
        tcp443: Some(Action::Deny),
        tcp22: Some(Action::Permit),
    }
}

pub fn example(slug: &str) -> Result<Input> {
    let mut replies: Vec<_> = ITEMS
        .iter()
        .enumerate()
        .map(|(index, &(item, _, _, release, state, _))| {
            let alternatives = match item {
                Item::SideNeighborA => vec!["north".to_owned(), "south".to_owned()],
                Item::SideNeighborB => vec!["east".to_owned(), "west".to_owned()],
                _ => Vec::new(),
            };
            Reply {
                id: format!("i{:02}", index + 1),
                scope: SCOPE.to_owned(),
                release: match item {
                    Item::SpareA | Item::SpareB => None,
                    _ => Some(release.to_owned()),
                },
                item,
                state,
                alternatives,
            }
        })
        .collect();
    let mut observations = vec![
        trial_observation(
            "w1",
            "r1",
            Fact::Attachment {
                attached: Some(true),
            },
        ),
        trial_observation("w2", "r1", Fact::Vlan { member: Some(true) }),
        trial_observation(
            "w3",
            "r2",
            Fact::Route {
                state: Some(Route::Installed),
            },
        ),
        trial_observation(
            "w4",
            "r2",
            Fact::NextHop {
                state: Some(Resolution::Resolved),
            },
        ),
        trial_observation(
            "w5",
            "r2",
            Fact::IngressPolicy {
                filter: Some(FILTER.to_owned()),
                tcp443: Some(Action::Permit),
                tcp22: Some(Action::Deny),
            },
        ),
        trial_observation(
            "w6",
            "r2",
            Fact::Return {
                observed: Some(true),
            },
        ),
        trial_observation(
            "w7",
            "r2",
            Fact::Receipt {
                observed: Some(true),
            },
        ),
    ];
    match slug {
        "complete" => {}
        "inventory" => observations.clear(),
        "missing-port" => replies.retain(|row| row.item != Item::TargetPort),
        "candidate-route" => {
            for row in &mut observations {
                if row.fact.stage() == Stage::Route {
                    row.fact = Fact::Route {
                        state: Some(Route::Candidate),
                    };
                }
            }
        }
        "conflict" => observations.push(trial_observation("w8", "r2", contrary_policy())),
        "opposite" => {
            for row in &mut observations {
                if row.fact.stage() == Stage::Policy {
                    row.fact = contrary_policy();
                }
            }
        }
        "empty" | "malformed" | "unseen" => {
            for row in &mut replies {
                if matches!(row.item, Item::SourcePort | Item::IngressPort) {
                    row.state = match slug {
                        "empty" => ReplyState::Empty,
                        "malformed" => ReplyState::Malformed,
                        _ => ReplyState::Unseen,
                    };
                }
            }
        }
        _ => bail!("Unknown chain example"),
    }
    Ok(Input {
        replies,
        observations,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Decision::{Block, Clear, Hold};
    use serde_json::json;

    fn complete() -> Input {
        example("complete").unwrap()
    }

    fn assert_questions(input: &Input, forward: Decision, ingress: Decision) -> Assessment {
        let report = evaluate(input).unwrap();
        assert_eq!(report.decision, forward.max(ingress));
        for (id, expected) in [("tcp-443", forward), ("tcp-22", ingress)] {
            let question = report.findings.iter().find(|row| row.id == id).unwrap();
            assert_eq!(question.decision, expected, "{id} in {}", report.summary);
        }
        let wire = json!({"input": input});
        let mut ids = BTreeSet::new();
        assert!(report.findings.len() <= 512 && report.metrics.len() <= 20);
        for row in &report.findings {
            assert!(ids.insert(&row.id));
            assert!((1..=64).contains(&row.witnesses.len()));
            assert!(
                row.detail.len() <= 16 * 1024,
                "{} exceeds the detail limit",
                row.id
            );
            for pointer in &row.witnesses {
                assert!(
                    wire.pointer(pointer).is_some(),
                    "{} cites {pointer}",
                    row.id
                );
            }
        }
        report
    }

    fn metric<'a>(report: &'a Assessment, label: &str) -> &'a str {
        &report
            .metrics
            .iter()
            .find(|m| m.label == label)
            .unwrap()
            .value
    }

    #[test]
    fn examples_round_trip_and_keep_distinct_decisions() {
        assert_eq!(EXAMPLES.len(), 9);
        for &(slug, _) in EXAMPLES {
            let wire = serde_json::to_string(&example(slug).unwrap()).unwrap();
            let input: Input = serde_json::from_str(&wire).unwrap();
            let (forward, ingress) = match slug {
                "complete" => (Clear, Clear),
                "missing-port" | "candidate-route" => (Hold, Clear),
                "opposite" => (Block, Block),
                _ => (Hold, Hold),
            };
            let report = assert_questions(&input, forward, ingress);
            match slug {
                "complete" => {
                    assert_eq!(input.replies.len(), 16);
                    assert_eq!(input.observations.len(), 7);
                    assert_eq!(metric(&report, "Ambiguous replies"), "2");
                    assert_eq!(metric(&report, "Unsupported or missing releases"), "2");
                    assert_eq!(metric(&report, "TCP 443 supporting observations"), "7/7");
                    assert_eq!(metric(&report, "TCP 22 supporting observations"), "3/3");
                    assert_eq!(report.findings[0].witnesses.len(), 19);
                    assert_eq!(report.findings[1].witnesses.len(), 9);
                }
                "inventory" => {
                    assert!(input.observations.is_empty());
                    assert_eq!(metric(&report, "TCP 443 supporting observations"), "0/7");
                    assert_eq!(metric(&report, "TCP 22 supporting observations"), "0/3");
                }
                "empty" => assert_eq!(metric(&report, "Supported empty replies"), "2"),
                "malformed" => {
                    assert_eq!(metric(&report, "Malformed replies"), "2");
                    assert_eq!(metric(&report, "Supported empty replies"), "0");
                }
                "unseen" => {
                    assert_eq!(metric(&report, "Unseen reply variants"), "2");
                    assert_eq!(metric(&report, "Supported empty replies"), "0");
                }
                "conflict" => {
                    let item = report
                        .findings
                        .iter()
                        .find(|r| r.id == "observation-ingress_policy")
                        .unwrap();
                    assert_eq!(item.witnesses.len(), 2);
                    assert!(item.detail.contains("w5") && item.detail.contains("w8"));
                }
                _ => {}
            }
        }
        assert!(example("unknown").is_err());
    }

    #[test]
    fn removing_each_reply_holds_only_the_dependent_questions() {
        for (index, &(_, key, _, _, _, _)) in ITEMS.iter().enumerate() {
            let mut input = complete();
            input.replies.remove(index);
            let expected = match key {
                "side_neighbor_a" | "side_neighbor_b" | "spare_a" | "spare_b" => (Clear, Clear),
                "source_port" | "uplink_port" | "ingress_port" | "filter" | "vlan_candidate"
                | "policy_candidate" => (Hold, Hold),
                _ => (Hold, Clear),
            };
            let report = assert_questions(&input, expected.0, expected.1);
            let missing = report
                .findings
                .iter()
                .find(|row| row.id == format!("reply-{key}"))
                .unwrap();
            assert_eq!(missing.witnesses, ["/input/replies"]);
        }
    }

    #[test]
    fn every_observation_is_independently_required() {
        for index in 0..7 {
            let mut input = complete();
            let removed = input.observations.remove(index);
            let shared = matches!(removed.id.as_str(), "w1" | "w2" | "w5");
            let report = assert_questions(&input, Hold, if shared { Hold } else { Clear });
            assert!(
                report.findings[0]
                    .witnesses
                    .iter()
                    .any(|p| p == "/input/observations")
            );
        }
        assert_questions(
            &Input {
                replies: vec![],
                observations: vec![],
            },
            Hold,
            Hold,
        );
    }

    #[test]
    fn actions_are_independent_and_opposition_survives_other_gaps() {
        for (tcp443, forward) in [
            (Some(Action::Permit), Clear),
            (Some(Action::Deny), Block),
            (None, Hold),
        ] {
            for (tcp22, ingress) in [
                (Some(Action::Permit), Block),
                (Some(Action::Deny), Clear),
                (None, Hold),
            ] {
                let mut input = complete();
                input.observations[4].fact = Fact::IngressPolicy {
                    filter: Some(FILTER.to_owned()),
                    tcp443,
                    tcp22,
                };
                assert_questions(&input, forward, ingress);
            }
        }
        let mut input = example("opposite").unwrap();
        input.observations.remove(0);
        input.replies.clear();
        let report = assert_questions(&input, Block, Block);
        assert!(report.findings[0].detail.contains("Source attachment"));
        input.observations[3].release = Some("r1".to_owned());
        assert_questions(&input, Hold, Hold);
    }

    #[test]
    fn other_filter_and_unsupported_release_cannot_supply_an_action() {
        for filter in [None, Some("gate-2".to_owned()), Some("GATE-1".to_owned())] {
            let mut input = complete();
            input.observations[4].fact = Fact::IngressPolicy {
                filter,
                tcp443: Some(Action::Deny),
                tcp22: Some(Action::Permit),
            };
            assert_questions(&input, Hold, Hold);
        }
        for release in [None, Some("r1".to_owned()), Some("r3".to_owned())] {
            let mut input = complete();
            input.observations[4].release = release.clone();
            assert_questions(&input, Hold, Hold);
            let mut input = complete();
            input.replies[8].release = release;
            assert_questions(&input, Hold, Clear);
            input.replies[8].state = ReplyState::Empty;
            let report = assert_questions(&input, Hold, Clear);
            assert_eq!(metric(&report, "Supported empty replies"), "0");
        }
    }

    #[test]
    fn incomplete_or_adverse_observations_never_become_supported() {
        for (index, fact) in [
            (
                0,
                Fact::Attachment {
                    attached: Some(false),
                },
            ),
            (0, Fact::Attachment { attached: None }),
            (
                1,
                Fact::Vlan {
                    member: Some(false),
                },
            ),
            (1, Fact::Vlan { member: None }),
            (2, Fact::Route { state: None }),
            (
                3,
                Fact::NextHop {
                    state: Some(Resolution::Incomplete),
                },
            ),
            (
                3,
                Fact::NextHop {
                    state: Some(Resolution::Ambiguous),
                },
            ),
            (3, Fact::NextHop { state: None }),
            (
                5,
                Fact::Return {
                    observed: Some(false),
                },
            ),
            (5, Fact::Return { observed: None }),
            (
                6,
                Fact::Receipt {
                    observed: Some(false),
                },
            ),
            (6, Fact::Receipt { observed: None }),
        ] {
            let mut input = complete();
            input.observations[index].fact = fact;
            assert_questions(&input, Hold, if index < 2 { Hold } else { Clear });
        }
    }

    #[test]
    fn candidate_and_confirmed_states_cannot_replace_one_another() {
        let mut input = complete();
        input.replies[0].state = ReplyState::Candidate;
        assert_questions(&input, Hold, Hold);
        let mut input = complete();
        input.replies[9].state = ReplyState::Present;
        assert_questions(&input, Hold, Clear);
        let mut input = complete();
        input.replies[10].state = ReplyState::Ambiguous;
        input.replies[10].alternatives = vec!["upper".to_owned(), "lower".to_owned()];
        let report = assert_questions(&input, Hold, Clear);
        assert!(
            report
                .findings
                .iter()
                .any(|r| r.detail.contains("lower or upper"))
        );
    }

    #[test]
    fn repeated_records_do_not_outvote_a_gap_or_a_conflict() {
        let mut input = complete();
        let mut repeated = input.replies[8].clone();
        repeated.id = "extra".to_owned();
        input.replies.push(repeated);
        assert_questions(&input, Hold, Clear);
        input.replies[16].state = ReplyState::Empty;
        assert_questions(&input, Hold, Clear);
        input
            .observations
            .push(trial_observation("extra2", "r2", contrary_policy()));
        assert_questions(&input, Hold, Hold);
    }

    #[test]
    fn a_repeated_side_item_holds_only_its_group_in_either_order() {
        for (index, key) in [
            (12, "side_neighbor_a"),
            (13, "side_neighbor_b"),
            (14, "spare_a"),
            (15, "spare_b"),
        ] {
            for (slug, forward, ingress) in [
                ("complete", Clear, Clear),
                ("candidate-route", Hold, Clear),
                ("opposite", Block, Block),
            ] {
                let mut input = example(slug).unwrap();
                let baseline = assert_questions(&input, forward, ingress);
                let mut repeat = input.replies[index].clone();
                repeat.id = "other".into();
                input.replies.push(repeat);
                let group_id = format!("reply-{key}");
                let mut details = Vec::new();
                for _ in 0..2 {
                    let report = assert_questions(&input, forward, ingress);
                    let group = report.findings.iter().find(|r| r.id == group_id).unwrap();
                    assert_eq!(group.decision, Hold);
                    assert!(group.detail.contains("Reconcile all versions"));
                    assert!(group.detail.contains("Excluded from both decisions"));
                    assert_eq!(group.witnesses.len(), 2);
                    let wire = json!({"input": input});
                    for (path, id) in group
                        .witnesses
                        .iter()
                        .zip([format!("i{}", index + 1), "other".into()])
                    {
                        assert_eq!(wire.pointer(path).unwrap()["id"], id);
                        assert!(group.detail.contains(&id));
                    }
                    for (before, after) in baseline.findings[..2].iter().zip(&report.findings) {
                        assert_eq!(before.id, after.id);
                        assert_eq!(before.detail, after.detail);
                        assert_eq!(before.witnesses.len(), after.witnesses.len());
                        assert!(after.witnesses.iter().all(|p| !group.witnesses.contains(p)));
                    }
                    details.push(group.detail.clone());
                    input.replies.reverse();
                    input.observations.reverse();
                }
                assert_eq!(details[0], details[1]);
                input.replies.last_mut().unwrap().scope = "trial-2".into();
                let other = assert_questions(&input, forward, ingress);
                let local = other.findings.iter().find(|r| r.id == group_id).unwrap();
                assert_eq!(local.decision, Clear);
                assert_eq!(local.witnesses.len(), 1);
                assert!(other.findings.iter().any(|r| r.id == "record-other"));
            }
        }
    }

    #[test]
    fn different_scope_cannot_complete_or_conflict_with_the_trial() {
        let mut input = complete();
        let mut other = trial_observation("outside", "r2", contrary_policy());
        other.scope = "trial-2".to_owned();
        input.observations.push(other);
        let mut side = input.replies[0].clone();
        side.id = "different".to_owned();
        side.scope = "trial-2".to_owned();
        side.state = ReplyState::Empty;
        input.replies.push(side);
        let report = assert_questions(&input, Clear, Clear);
        assert_eq!(metric(&report, "Other-scope records"), "2");
        assert_eq!(metric(&report, "Supported empty replies"), "0");
        input.observations.remove(4);
        assert_questions(&input, Hold, Hold);
    }

    #[test]
    fn reordering_keeps_reasons_and_tracks_original_witnesses() {
        let mut input = example("conflict").unwrap();
        let mut first = assert_questions(&input, Hold, Hold);
        input.replies.reverse();
        input.observations.reverse();
        for row in &mut input.replies {
            row.alternatives.reverse();
        }
        let mut second = assert_questions(&input, Hold, Hold);
        let policy = second
            .findings
            .iter()
            .find(|r| r.id == "observation-ingress_policy")
            .unwrap();
        assert_eq!(
            policy.witnesses,
            ["/input/observations/3", "/input/observations/0"]
        );
        for report in [&mut first, &mut second] {
            for finding in &mut report.findings {
                finding.witnesses.clear();
            }
        }
        assert_eq!(first, second);
    }

    #[test]
    fn rejects_bad_shapes_but_supports_omitted_fact_values() {
        let mut wire = json!(complete());
        wire["observations"][4]["fact"] =
            json!({"kind":"ingress_policy","filter":"gate-1","tcp22":"deny"});
        let input = serde_json::from_value(wire.clone()).unwrap();
        assert_questions(&input, Hold, Clear);
        for fact in [
            json!({"kind":"receipt","observed":"true"}),
            json!({"kind":"receipt","unexpected":true}),
            json!({"kind":"ingress_policy","tcp22":"allow"}),
            json!({"kind":"route","state":"denied"}),
            json!({"kind":"unknown"}),
        ] {
            wire["observations"][4]["fact"] = fact;
            assert!(serde_json::from_value::<Input>(wire.clone()).is_err());
        }
        let mut wire = json!(complete());
        wire["replies"][0]["unexpected"] = json!(true);
        assert!(serde_json::from_value::<Input>(wire).is_err());
    }

    #[test]
    fn rejects_repeated_ids_bad_identifiers_and_invalid_alternatives() {
        for id in ["", "a b", "a/b", "é", "w1", "i02", &"a".repeat(49)] {
            let mut input = complete();
            input.replies[0].id = id.to_owned();
            assert!(evaluate(&input).is_err());
        }
        let mut input = complete();
        input.replies[0].id = "a".repeat(48);
        input.replies[12].alternatives = (0..8).map(|i| format!("a{i}")).collect();
        assert_questions(&input, Clear, Clear);
        input.replies[12].alternatives.push("a8".to_owned());
        assert!(evaluate(&input).is_err());
        for invalid in [vec![], vec!["one"], vec!["a", "a"], vec!["a", "b c"]] {
            let mut input = complete();
            input.replies[12].alternatives = invalid.into_iter().map(str::to_owned).collect();
            assert!(evaluate(&input).is_err());
        }
        let mut input = complete();
        input.replies[0].alternatives.push("none".to_owned());
        assert!(evaluate(&input).is_err());
    }

    #[test]
    fn policy_agreement_is_visible_but_never_bypasses_uniqueness() {
        let mut input = complete();
        let mut second = input.observations[4].clone();
        second.id = "second".to_owned();
        input.observations.push(second);
        let same = assert_questions(&input, Hold, Hold);
        assert!(
            same.summary
                .contains("exactly one trial-1 ingress policy observation")
        );
        assert!(same.summary.contains("TCP 443 has only permit actions"));
        assert!(same.summary.contains("TCP 22 has only deny actions"));

        input.observations[7].fact = Fact::IngressPolicy {
            filter: Some(FILTER.to_owned()),
            tcp443: Some(Action::Permit),
            tcp22: Some(Action::Permit),
        };
        let mixed = assert_questions(&input, Hold, Hold);
        assert!(mixed.summary.contains("TCP 443 has only permit actions"));
        assert!(
            mixed
                .summary
                .contains("TCP 22 has conflicting permit and deny actions")
        );
        let policy = mixed
            .findings
            .iter()
            .find(|row| row.id == "observation-ingress_policy")
            .unwrap();
        assert_eq!(policy.witnesses.len(), 2);
        assert!(
            policy
                .detail
                .contains("exactly one trial-1 ingress policy observation")
        );

        input.observations[7].release = None;
        let wrong_release = assert_questions(&input, Hold, Hold);
        assert!(
            wrong_release
                .summary
                .contains("TCP 22 has only deny actions")
        );
        assert!(!wrong_release.summary.contains("conflicting"));
        input.observations[7].release = Some("r2".to_owned());
        input.observations[7].fact = Fact::IngressPolicy {
            filter: Some("other".to_owned()),
            tcp443: Some(Action::Deny),
            tcp22: Some(Action::Permit),
        };
        let wrong_filter = assert_questions(&input, Hold, Hold);
        assert_eq!(wrong_filter.summary, wrong_release.summary);
    }

    #[test]
    fn maximum_size_groups_preserve_every_id_scope_and_original_pointer() {
        let mut input = Input {
            replies: (0..32)
                .map(|i| Reply {
                    id: format!("i{i:047}"),
                    scope: SCOPE.to_owned(),
                    release: Some(format!("r{i:047}")),
                    item: Item::SideNeighborA,
                    state: ReplyState::Ambiguous,
                    alternatives: (0..8).map(|j| format!("a{i:046}{j}")).collect(),
                })
                .collect(),
            observations: (0..32)
                .map(|i| Observation {
                    id: format!("w{i:047}"),
                    scope: SCOPE.to_owned(),
                    release: Some(format!("r{i:047}")),
                    fact: Fact::IngressPolicy {
                        filter: Some(format!("g{i:047}")),
                        tcp443: None,
                        tcp22: None,
                    },
                })
                .collect(),
        };
        let report = assert_questions(&input, Hold, Hold);
        let side = report
            .findings
            .iter()
            .find(|r| r.id == "reply-side_neighbor_a")
            .unwrap();
        let policy = report
            .findings
            .iter()
            .find(|r| r.id == "observation-ingress_policy")
            .unwrap();
        assert_eq!(side.witnesses.len(), 32);
        assert_eq!(side.decision, Hold);
        assert_eq!(policy.witnesses.len(), 32);
        assert_eq!(
            side.detail
                .matches("8 alternatives listed in the cited reply")
                .count(),
            32
        );
        assert!(side.detail.contains("trial-1"));
        assert!(side.detail.contains("Excluded from both decisions"));
        assert_eq!(metric(&report, "Unsupported or missing releases"), "64");
        assert_eq!(metric(&report, "Ambiguous replies"), "32");
        for i in 0..32 {
            assert_eq!(input.replies[i].id.len(), 48);
            assert!(input.replies[i].alternatives.iter().all(|s| s.len() == 48));
            assert!(side.detail.contains(&input.replies[i].id));
            assert!(
                side.detail
                    .contains(&format!("unsupported release r{i:047}"))
            );
            assert!(policy.detail.contains(&input.observations[i].id));
            assert_eq!(side.witnesses[i], format!("/input/replies/{i}"));
            assert_eq!(policy.witnesses[i], format!("/input/observations/{i}"));
        }
        input.replies.reverse();
        let reversed = assert_questions(&input, Hold, Hold);
        let reordered = reversed
            .findings
            .iter()
            .find(|r| r.id == "reply-side_neighbor_a")
            .unwrap();
        assert_eq!(side.detail, reordered.detail);
        assert_eq!(reordered.witnesses.len(), 32);
        for (i, witness) in reordered.witnesses.iter().enumerate() {
            assert_eq!(witness, &format!("/input/replies/{}", 31 - i));
        }

        // Exactly 8 KiB including separator allowances, then one byte over.
        for (i, reply) in input.replies.iter_mut().enumerate() {
            reply.item = Item::NeighborCandidate;
            reply.alternatives = (0..8).map(|j| format!("a{i:026}{j}")).collect();
        }
        let inline = assert_questions(&input, Hold, Hold);
        let material = inline
            .findings
            .iter()
            .find(|r| r.id == "reply-neighbor_candidate")
            .unwrap();
        assert!(material.detail.contains(&input.replies[0].alternatives[0]));
        input.replies[0].alternatives[0].push('x');
        let compact = assert_questions(&input, Hold, Hold);
        let condensed = compact
            .findings
            .iter()
            .find(|r| r.id == "reply-neighbor_candidate")
            .unwrap();
        assert_eq!(condensed.decision, Hold);
        assert_eq!(material.witnesses, condensed.witnesses);
        assert!(
            condensed
                .detail
                .contains("8 alternatives listed in the cited reply")
        );
        assert!(
            condensed
                .detail
                .contains("required reply must report candidate")
        );
    }

    #[test]
    fn maximum_wire_rows_obey_the_witness_cap() {
        let mut input = complete();
        input.replies.truncate(1);
        input.observations.truncate(1);
        for i in 1..32 {
            let mut reply = input.replies[0].clone();
            reply.id = format!("reply{i}");
            input.replies.push(reply);
            let mut observation = input.observations[0].clone();
            observation.id = format!("observation{i}");
            input.observations.push(observation);
        }
        let report = assert_questions(&input, Hold, Hold);
        assert_eq!(
            report.findings[0].witnesses,
            ["/input/replies", "/input/observations"]
        );
        input.replies.push(input.replies[0].clone());
        assert!(evaluate(&input).is_err());
        input.replies.pop();
        input.observations.push(input.observations[0].clone());
        assert!(evaluate(&input).is_err());
    }
}
