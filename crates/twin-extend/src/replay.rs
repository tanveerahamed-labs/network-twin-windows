//! R33. The only named predicates are the public J controls in W.
//! Rebuild the proof from the statements on every trial, including deletions.

use crate::{Assessment, Decision};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const MAX_FACTS: usize = 48;
const SENDER: &str = "192.0.2.30";
const TERMINAL: &str = "198.51.100.20";
const INTERFACE: &str = "database_facing";
const LIMITS: [Exclusion; 5] = [
    Exclusion::Equipment,
    Exclusion::OperatingSystems,
    Exclusion::OtherTransports,
    Exclusion::PhysicalEffects,
    Exclusion::OtherObligations,
];

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    exclusions: Vec<Exclusion>,
    facts: Vec<Fact>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Exclusion {
    Equipment,
    OperatingSystems,
    OtherTransports,
    PhysicalEffects,
    OtherObligations,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fact {
    id: String,
    realm: Realm,
    statement: Statement,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
enum Realm {
    W,
    Z,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Side {
    Baseline,
    Candidate,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Permit,
    Deny,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Statement {
    XRestriction,
    XSender {
        address: String,
        tcp_port: u16,
    },
    BTerminal {
        address: String,
        tcp_port: u16,
        interface: String,
    },
    XPath {
        egress: String,
        rewrite: bool,
    },
    Prior {
        side: Side,
        action: Action,
    },
    H {
        side: Side,
        d: Action,
        x: Action,
    },
    HOutcome {
        side: Side,
        x: Action,
    },
    GuestRestriction,
    GIngress {
        action: Action,
    },
}

fn validate(input: &Input) -> Result<()> {
    ensure!(
        input.exclusions.len() == LIMITS.len()
            && LIMITS.iter().all(|x| input.exclusions.contains(x)),
        "Replay requires the five original exclusions exactly once each"
    );
    ensure!(
        input.facts.len() <= MAX_FACTS,
        "Replay accepts at most {MAX_FACTS} facts"
    );
    let mut ids = BTreeSet::new();
    let token = |s: &str| (1..=48).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic());
    for fact in &input.facts {
        ensure!(
            (1..=40).contains(&fact.id.len())
                && fact
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
            "Invalid replay fact ID"
        );
        ensure!(ids.insert(fact.id.as_str()), "Duplicate replay fact ID");
        let valid = match &fact.statement {
            Statement::XSender { address, tcp_port } => token(address) && *tcp_port != 0,
            Statement::BTerminal {
                address,
                tcp_port,
                interface,
            } => token(address) && *tcp_port != 0 && token(interface),
            Statement::XPath { egress, .. } => token(egress),
            _ => true,
        };
        ensure!(valid, "Invalid replay identity, port or path");
    }
    Ok(())
}

// Once two observations disagree, more repetitions cannot resolve the conflict.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Claim<T> {
    #[default]
    Missing,
    Known(T),
    Conflict,
}

impl<T: Copy + Eq> Claim<T> {
    fn add(&mut self, value: T) {
        *self = match *self {
            Self::Missing => Self::Known(value),
            Self::Known(v) if v == value => Self::Known(v),
            _ => Self::Conflict,
        };
    }

    fn label(self, known: impl FnOnce(T) -> &'static str) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Conflict => "conflicting",
            Self::Known(v) => known(v),
        }
    }
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Permit => "permit",
            Self::Deny => "deny",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Gates {
    prior: Claim<Action>,
    table: Claim<(Action, Action)>,
    effective_x: Claim<Action>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Trace {
    StoppedEarlier,
    AtH(Action),
}

impl Gates {
    fn trace(self) -> Option<Trace> {
        match (self.prior, self.effective_x) {
            (Claim::Known(Action::Deny), _) => Some(Trace::StoppedEarlier),
            (Claim::Known(Action::Permit), Claim::Known(x)) => Some(Trace::AtH(x)),
            _ => None,
        }
    }

    fn comparable(self) -> Option<Trace> {
        let trace = self.trace()?;
        match trace {
            Trace::AtH(_) if !matches!(self.table, Claim::Known(_)) => None,
            _ => Some(trace),
        }
    }

    fn describe(self) -> String {
        if self.trace() == Some(Trace::StoppedEarlier) {
            return "prior deny, H not reached".to_owned();
        }
        let prior = self.prior.label(Action::label);
        let effective = self.effective_x.label(Action::label);
        let table = self.table.label(|pair| match pair {
            (Action::Deny, Action::Deny) => "denies D and X",
            (Action::Permit, Action::Permit) => "permits D and X",
            (Action::Permit, Action::Deny) => "permits D and denies X",
            (Action::Deny, Action::Permit) => "denies D and permits X",
        });
        format!("prior {prior}, H table {table}, H action for X {effective}")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Divergence {
    Prior,
    H,
    None,
}

#[derive(Default)]
struct Proof<'a> {
    restricted: bool,
    sender: Claim<(&'a str, u16)>,
    terminal: Claim<(&'a str, u16, &'a str)>,
    path: Claim<(&'a str, bool)>,
    baseline: Gates,
    candidate: Gates,
    guest_restricted: bool,
    guest: Claim<Action>,
}

impl<'a> Proof<'a> {
    fn read(input: &'a Input) -> Self {
        let mut proof = Self::default();
        for fact in input.facts.iter().filter(|f| f.realm == Realm::W) {
            match &fact.statement {
                Statement::XRestriction => proof.restricted = true,
                Statement::XSender { address, tcp_port } => proof.sender.add((address, *tcp_port)),
                Statement::BTerminal {
                    address,
                    tcp_port,
                    interface,
                } => proof.terminal.add((address, *tcp_port, interface)),
                Statement::XPath { egress, rewrite } => proof.path.add((egress, *rewrite)),
                Statement::Prior { side, action } => proof.gates(*side).prior.add(*action),
                Statement::H { side, d, x } => {
                    let gates = proof.gates(*side);
                    gates.table.add((*d, *x));
                    gates.effective_x.add(*x);
                }
                Statement::HOutcome { side, x } => proof.gates(*side).effective_x.add(*x),
                Statement::GuestRestriction => proof.guest_restricted = true,
                Statement::GIngress { action } => proof.guest.add(*action),
            }
        }
        proof
    }

    fn gates(&mut self, side: Side) -> &mut Gates {
        match side {
            Side::Baseline => &mut self.baseline,
            Side::Candidate => &mut self.candidate,
        }
    }

    fn path_bound(&self) -> bool {
        self.sender == Claim::Known((SENDER, 5432))
            && self.terminal == Claim::Known((TERMINAL, 51000, INTERFACE))
            && self.path == Claim::Known(("H", false))
    }

    fn bound(&self) -> bool {
        self.restricted && self.path_bound()
    }

    fn binding_detail(&self) -> String {
        let restriction = if self.restricted {
            "present"
        } else {
            "missing"
        };
        let status = |matches| {
            if matches {
                "bound"
            } else {
                "outside this case"
            }
        };
        let sender = self.sender.label(|v| status(v == (SENDER, 5432)));
        let terminal = self
            .terminal
            .label(|v| status(v == (TERMINAL, 51000, INTERFACE)));
        let path = self.path.label(|v| status(v == ("H", false)));
        format!("X restriction {restriction}, sender {sender}, B terminal {terminal}, path {path}.")
    }

    fn x(&self) -> Decision {
        if !self.bound() {
            return Decision::Hold;
        }
        match self.candidate.trace() {
            Some(Trace::AtH(Action::Permit)) => Decision::Block,
            Some(Trace::AtH(Action::Deny) | Trace::StoppedEarlier) => Decision::Clear,
            None => Decision::Hold,
        }
    }

    fn g(&self) -> Decision {
        match (self.guest_restricted, self.guest) {
            (true, Claim::Known(Action::Deny)) => Decision::Clear,
            (true, Claim::Known(Action::Permit)) => Decision::Block,
            _ => Decision::Hold,
        }
    }

    fn divergence(&self) -> Option<Divergence> {
        // The saved endpoints and path identify the actions to compare.
        // Only grading X isolation requires the restriction itself.
        if !self.path_bound() {
            return None;
        }
        // A change at the first gate is witnessed before either side needs
        // an H table. It says nothing about the eventual candidate outcome.
        let (Claim::Known(before), Claim::Known(after)) =
            (self.baseline.prior, self.candidate.prior)
        else {
            return None;
        };
        if before != after {
            return Some(Divergence::Prior);
        }
        let before = self.baseline.comparable()?;
        let after = self.candidate.comparable()?;
        Some(if before == after {
            Divergence::None
        } else {
            Divergence::H
        })
    }

    // Binding fixes the sender, restriction, terminal and path. Comparing both
    // tables also prevents an outcome alone from replacing either rule set.
    fn broad_failure(&self) -> bool {
        self.x() == Decision::Block
            && self.g() == Decision::Clear
            && self.divergence() == Some(Divergence::H)
            && self.baseline.table == Claim::Known((Action::Deny, Action::Deny))
            && self.candidate.table == Claim::Known((Action::Permit, Action::Permit))
    }
}

/// Delete only surplus facts. Rebuilding after each trial preserves competing
/// evidence and refuses any input that does not already reproduce the failure.
pub fn minimize(input: &Input) -> Result<Input> {
    validate(input)?;
    ensure!(
        Proof::read(input).broad_failure(),
        "R33 requires the complete broad H failure and a verified independent G denial"
    );
    let mut reduced = input.clone();
    reduced.exclusions = LIMITS.to_vec();
    reduced.facts.sort_by(|a, b| a.id.cmp(&b.id));
    let mut index = 0;
    while index < reduced.facts.len() {
        let removed = reduced.facts.remove(index);
        if !Proof::read(&reduced).broad_failure() {
            reduced.facts.insert(index, removed);
            index += 1;
        }
    }
    Ok(reduced)
}

/// Count and remove precisely the same class of observations in both
/// the W-only and the all-realms exercise.
fn candidate_h(fact: &Fact) -> bool {
    matches!(
        &fact.statement,
        Statement::H {
            side: Side::Candidate,
            ..
        } | Statement::HOutcome {
            side: Side::Candidate,
            ..
        }
    )
}

fn without_candidate(input: &Input, only_w: bool) -> Result<Input> {
    validate(input)?;
    let mut next = input.clone();
    next.facts
        .retain(|fact| (only_w && fact.realm != Realm::W) || !candidate_h(fact));
    Ok(next)
}

/// Retain records in every other realm, including independent controls.
pub fn withdraw_realm(input: &Input) -> Result<Input> {
    without_candidate(input, true)
}

/// Withdraw every candidate H rule and equivalent outcome.
pub fn withdraw(input: &Input) -> Result<Input> {
    without_candidate(input, false)
}

#[derive(Clone, Copy)]
enum View {
    Candidate,
    Guest,
    Comparison,
    PriorComparison,
}

fn belongs(statement: &Statement, view: View) -> bool {
    match statement {
        Statement::GuestRestriction | Statement::GIngress { .. } => matches!(view, View::Guest),
        Statement::Prior {
            side: Side::Baseline,
            ..
        } => matches!(view, View::Comparison | View::PriorComparison),
        Statement::H { .. } | Statement::HOutcome { .. }
            if matches!(view, View::PriorComparison) =>
        {
            false
        }
        Statement::H {
            side: Side::Baseline,
            ..
        }
        | Statement::HOutcome {
            side: Side::Baseline,
            ..
        } => matches!(view, View::Comparison),
        _ => !matches!(view, View::Guest),
    }
}

// Prefer a rule to an agreeing outcome and the last ID among repetitions.
// These are exactly the representatives retained by ascending deletion.
// Pointers always refer to the original array, even for shuffled inputs.
fn cite(input: &Input, view: View, mut detail: String, incomplete: bool) -> (String, Vec<String>) {
    let mut selected: Vec<_> = input
        .facts
        .iter()
        .enumerate()
        .filter(|(_, f)| f.realm == Realm::W && belongs(&f.statement, view))
        .filter(|(_, fact)| {
            !input.facts.iter().any(|other| {
                other.realm == Realm::W
                    && ((other.id > fact.id && other.statement == fact.statement)
                        || matches!((&fact.statement, &other.statement),
                    (Statement::HOutcome { side, x }, Statement::H { side: s, x: action, .. })
                    if side == s && x == action))
            })
        })
        .collect();
    selected.sort_by(|a, b| a.1.id.cmp(&b.1.id));
    let ids: Vec<_> = selected.iter().map(|(_, fact)| fact.id.as_str()).collect();
    if !ids.is_empty() {
        detail.push_str(" Evidence IDs ");
        detail.push_str(&ids.join(", "));
        detail.push('.');
    }
    let mut witnesses: Vec<_> = selected
        .iter()
        .map(|(index, _)| format!("/input/facts/{index}"))
        .collect();
    if incomplete {
        witnesses.push("/input/facts".to_owned());
    }
    (detail, witnesses)
}

pub fn evaluate(input: &Input) -> Result<Assessment> {
    validate(input)?;
    let proof = Proof::read(input);
    let x = proof.x();
    let g = proof.g();
    let divergence = proof.divergence();
    let comparison = if divergence.is_some() {
        Decision::Clear
    } else {
        Decision::Hold
    };
    let decision = x.max(g).max(comparison);
    let x_summary = match x {
        Decision::Block => "The model delivers restricted X to B’s database-facing interface.",
        Decision::Clear => "The model stops X before B’s database-facing interface.",
        Decision::Hold if !proof.restricted => {
            "X isolation is unknown. The X restriction is missing in W."
        }
        Decision::Hold => "X isolation at B’s database-facing interface is unknown.",
    };
    let g_summary = match g {
        Decision::Clear => "G independently denies guests.",
        Decision::Block => "G permits guests in violation of the ingress restriction.",
        Decision::Hold => "Guest denial at G is unresolved.",
    };
    let stage = match divergence {
        Some(Divergence::H) => "H at router egress",
        Some(Divergence::Prior) => "Prior control before H",
        Some(Divergence::None) => "No changed X action",
        None => "Unknown",
    };
    let comparison_summary = match divergence {
        Some(Divergence::H) => "The first changed X action is at H.",
        Some(Divergence::Prior) => "The first changed X action precedes H.",
        Some(Divergence::None) => "The compared X actions agree.",
        None if x == Decision::Clear && g == Decision::Clear => {
            "Both candidate checks pass. The replay stays on hold because the required baseline comparison cannot establish whether or where the X action changed."
        }
        None => "The baseline comparison cannot establish whether or where the X action changed.",
    };
    let next = if proof.broad_failure() {
        "Reopen the reduced evidence in a fresh reader. Withhold candidate H and every equivalent H outcome to check that X becomes unknown while G still denies."
    } else if !proof.restricted && proof.path_bound() && proof.candidate.trace().is_some() {
        "Supply the X restriction in W to grade isolation. The candidate action alone cannot establish that obligation."
    } else if x == Decision::Hold {
        "Resolve the missing or competing X restriction, endpoints, path, prior gate or candidate H action in W."
    } else if g == Decision::Hold {
        "Supply the independent guest restriction and one consistent ingress action at G in W."
    } else if comparison == Decision::Hold
        && proof.baseline.prior == Claim::Known(Action::Permit)
        && proof.baseline.table == Claim::Missing
    {
        "Supply the missing baseline H table in W to compare the X actions."
    } else if comparison == Decision::Hold {
        "Recover the prior controls and complete applicable H tables for both sides before comparing them."
    } else if decision == Decision::Block {
        "Review the failed restriction against a separate synthetic candidate. Keep this failure as evidence."
    } else {
        "Keep this result limited to the saved X and guest predicates. No broader assessment follows."
    };
    let mut report = Assessment::new(
        decision,
        "Does the candidate isolate X and deny guests, and can we compare X actions with the baseline?",
        format!("{x_summary} {g_summary} {comparison_summary}"),
        next,
    );
    report.metric("Case and realm", "J in W");
    report.metric(
        "Candidate H records in W",
        input
            .facts
            .iter()
            .filter(|f| f.realm == Realm::W && candidate_h(f))
            .count(),
    );
    report.metric(
        "Candidate H records overall",
        input.facts.iter().filter(|f| candidate_h(f)).count(),
    );
    report.metric("First changed X action", stage);
    report.metric(
        "W facts",
        input.facts.iter().filter(|f| f.realm == Realm::W).count(),
    );
    report.metric(
        "Excluded Z facts",
        input.facts.iter().filter(|f| f.realm == Realm::Z).count(),
    );
    report.metric(
        "Broad failure reproducible",
        if proof.broad_failure() { "Yes" } else { "No" },
    );

    let binding = if proof.bound() {
        format!(
            "X at {SENDER} TCP 5432 is restricted from B at {TERMINAL} TCP 51000 through H with no rewriting."
        )
    } else {
        proof.binding_detail()
    };
    let (detail, pointers) = cite(
        input,
        View::Candidate,
        format!(
            "{binding} Candidate has {}. {x_summary}",
            proof.candidate.describe()
        ),
        x == Decision::Hold,
    );
    let x_title = if proof.restricted {
        "Restricted sender X"
    } else {
        "X restriction missing"
    };
    report.finding("x-isolation", x, x_title, detail, pointers);

    let restriction = if proof.guest_restricted {
        "present"
    } else {
        "missing"
    };
    let (detail, pointers) = cite(
        input,
        View::Guest,
        format!(
            "Guest restriction {restriction}, independent ingress action {}. {g_summary}",
            proof.guest.label(Action::label)
        ),
        g == Decision::Hold,
    );
    report.finding(
        "guest-control",
        g,
        "Independent guest control G",
        detail,
        pointers,
    );

    let (view, explanation) = if divergence == Some(Divergence::Prior) {
        (
            View::PriorComparison,
            format!(
                "{comparison_summary} The prior control changed from {} to {}. Downstream H evidence is unnecessary for this comparison.",
                proof.baseline.prior.label(Action::label),
                proof.candidate.prior.label(Action::label)
            ),
        )
    } else {
        (
            View::Comparison,
            format!(
                "{comparison_summary} Baseline has {}. Candidate has {}.",
                proof.baseline.describe(),
                proof.candidate.describe()
            ),
        )
    };
    let (detail, pointers) = cite(input, view, explanation, comparison == Decision::Hold);
    report.finding(
        "first-divergence",
        comparison,
        "First change on the X path",
        detail,
        pointers,
    );
    report.finding("replay-scope", Decision::Clear, "Saved predicates only",
        "Synthetic J in W only. This review excludes new equipment, operating systems, other transports, physical effects and all other obligations. D identifies the H table only. No installation or service outcome is established.",
        vec!["/input/exclusions".to_owned()]);
    Ok(report)
}

pub const EXAMPLES: &[(&str, &str)] = &[
    ("broad", "Broad H permits restricted X"),
    (
        "withdrawn",
        "Candidate H and equivalent observations withheld",
    ),
    ("narrow", "Narrow H preserves both saved restrictions"),
    ("conflict", "Candidate rule and H observation disagree"),
    ("missing-prior", "Candidate prior control is missing"),
    (
        "missing-control",
        "X fails with independent guest evidence missing",
    ),
    (
        "outcome-only",
        "Effective H action without the replacement table",
    ),
];

pub fn example(slug: &str) -> Result<Input> {
    use Action::{Deny, Permit};
    use Side::{Baseline, Candidate};
    use Statement::*;
    let fact = |id: &str, statement| Fact {
        id: id.to_owned(),
        realm: Realm::W,
        statement,
    };
    let mut input = Input {
        exclusions: LIMITS.to_vec(),
        facts: vec![
            fact("01", XRestriction),
            fact(
                "02",
                XSender {
                    address: SENDER.to_owned(),
                    tcp_port: 5432,
                },
            ),
            fact(
                "03",
                BTerminal {
                    address: TERMINAL.to_owned(),
                    tcp_port: 51000,
                    interface: INTERFACE.to_owned(),
                },
            ),
            fact(
                "04",
                XPath {
                    egress: "H".to_owned(),
                    rewrite: false,
                },
            ),
            fact(
                "05",
                Prior {
                    side: Baseline,
                    action: Permit,
                },
            ),
            fact(
                "06",
                Prior {
                    side: Candidate,
                    action: Permit,
                },
            ),
            fact(
                "07",
                H {
                    side: Baseline,
                    d: Deny,
                    x: Deny,
                },
            ),
            fact(
                "08",
                H {
                    side: Candidate,
                    d: Permit,
                    x: Permit,
                },
            ),
            fact("09", GuestRestriction),
            fact("10", GIngress { action: Deny }),
            fact(
                "11",
                HOutcome {
                    side: Candidate,
                    x: Permit,
                },
            ),
            Fact {
                id: "12".to_owned(),
                realm: Realm::Z,
                statement: H {
                    side: Candidate,
                    d: Deny,
                    x: Deny,
                },
            },
        ],
    };
    match slug {
        "broad" => {}
        "withdrawn" => return withdraw(&input),
        "narrow" => {
            input = withdraw(&input)?;
            input.facts.push(fact(
                "08",
                H {
                    side: Candidate,
                    d: Permit,
                    x: Deny,
                },
            ));
        }
        "conflict" => input.facts.push(fact(
            "13",
            HOutcome {
                side: Candidate,
                x: Deny,
            },
        )),
        "missing-prior" => input.facts.retain(|f| f.id != "06"),
        "missing-control" => input.facts.retain(|f| f.id != "10"),
        "outcome-only" => input.facts.retain(|f| f.id != "08"),
        _ => anyhow::bail!("Unknown replay example"),
    }
    Ok(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Action::{Deny, Permit};
    use Decision::{Block, Clear, Hold};
    use Side::{Baseline, Candidate};
    use Statement::*;

    fn check(
        input: &Input,
        overall: Decision,
        x: Decision,
        g: Decision,
        comparison: Decision,
    ) -> Result<Assessment> {
        let report = evaluate(input)?;
        assert_eq!(report.decision, overall);
        let document = serde_json::json!({"input":input});
        for (id, expected) in [
            ("x-isolation", x),
            ("guest-control", g),
            ("first-divergence", comparison),
            ("replay-scope", Clear),
        ] {
            let finding = report
                .findings
                .iter()
                .find(|f| f.id == id)
                .ok_or_else(|| anyhow::anyhow!("Missing finding {id}"))?;
            assert_eq!(finding.decision, expected, "{id}");
            assert!((1..=64).contains(&finding.witnesses.len()));
            for pointer in &finding.witnesses {
                assert!(
                    document.pointer(pointer).is_some(),
                    "Missing witness {pointer}"
                );
            }
        }
        Ok(report)
    }

    fn row<'a>(input: &'a mut Input, id: &str) -> &'a mut Fact {
        input
            .facts
            .iter_mut()
            .find(|f| f.id == id)
            .expect("example fact")
    }

    #[test]
    fn independent_decode_keeps_failure_and_control() -> Result<()> {
        let original = example("broad")?;
        let original_report = check(&original, Block, Block, Clear, Clear)?;
        let minimal = minimize(&original)?;
        let bytes = serde_json::to_vec(&minimal)?;
        let reopened: Input = serde_json::from_slice(&bytes)?;
        assert_eq!(
            reopened
                .facts
                .iter()
                .map(|f| f.id.as_str())
                .collect::<Vec<_>>(),
            ["01", "02", "03", "04", "05", "06", "07", "08", "09", "10"]
        );
        assert_eq!(reopened.exclusions, original.exclusions);
        assert_eq!(minimize(&reopened)?, reopened);
        let report = check(&reopened, Block, Block, Clear, Clear)?;
        assert_eq!(original_report.findings, report.findings);
        assert!(report.summary.contains("first changed X action is at H"));
        assert!(report.summary.contains("database-facing interface"));
        for position in 0..reopened.facts.len() {
            let mut trial = reopened.clone();
            trial.facts.remove(position);
            assert!(minimize(&trial).is_err());
        }
        for source in [&original, &reopened] {
            let withdrawn = withdraw(source)?;
            assert_eq!(withdraw(&withdrawn)?, withdrawn);
            let reopened: Input = serde_json::from_slice(&serde_json::to_vec(&withdrawn)?)?;
            assert_eq!(reopened.facts.len(), 9);
            let report = check(&reopened, Hold, Hold, Clear, Hold)?;
            assert_eq!(
                report.findings[1].detail,
                original_report.findings[1].detail
            );
            assert!(minimize(&reopened).is_err());
        }
        Ok(())
    }

    #[test]
    fn independent_wire_shape_has_no_answer_fields() -> Result<()> {
        let encoded = serde_json::to_value(example("broad")?)?;
        assert_eq!(encoded["facts"][0]["statement"], "x_restriction");
        assert_eq!(
            encoded["facts"][1]["statement"]["x_sender"]["tcp_port"],
            5432
        );
        assert_eq!(
            encoded["facts"][2]["statement"]["b_terminal"]["interface"],
            "database_facing"
        );
        assert_eq!(encoded["facts"][3]["statement"]["x_path"]["egress"], "H");
        assert_eq!(encoded["facts"][7]["statement"]["h"]["x"], "permit");
        assert_eq!(
            encoded["facts"][10]["statement"]["h_outcome"]["x"],
            "permit"
        );
        for path in ["", "/facts/0", "/facts/7/statement/h"] {
            let mut altered = encoded.clone();
            altered.pointer_mut(path).expect("object")["decision"] = serde_json::json!("clear");
            assert!(serde_json::from_value::<Input>(altered).is_err());
        }
        let mut altered = encoded;
        altered["facts"][1]["statement"]["x_sender"]["tcp_port"] = serde_json::json!(65536);
        assert!(serde_json::from_value::<Input>(altered).is_err());
        Ok(())
    }

    #[test]
    fn every_example_and_empty_observations() -> Result<()> {
        for &(slug, _) in EXAMPLES {
            let input = example(slug)?;
            let expected = match slug {
                "broad" => [Block, Block, Clear, Clear],
                "narrow" => [Clear, Clear, Clear, Clear],
                "missing-control" => [Block, Block, Hold, Clear],
                "outcome-only" => [Block, Block, Clear, Hold],
                "conflict" | "withdrawn" | "missing-prior" => [Hold, Hold, Clear, Hold],
                _ => anyhow::bail!("Untested replay example"),
            };
            let [overall, x, g, compare] = expected;
            check(&input, overall, x, g, compare)?;
            assert_eq!(minimize(&input).is_ok(), slug == "broad");
        }
        assert!(example("unlisted").is_err());
        let mut empty = example("broad")?;
        empty.facts.clear();
        check(&empty, Hold, Hold, Hold, Hold)?;
        Ok(())
    }

    #[test]
    fn shuffled_redundancies_keep_canonical_semantics_and_original_pointers() -> Result<()> {
        let mut input = example("broad")?;
        for fact in input.facts.clone() {
            input.facts.push(Fact {
                id: format!("z-{}", fact.id),
                ..fact
            });
        }
        let expected = minimize(&input)?;
        assert!(expected.facts.iter().all(|fact| fact.id.starts_with("z-")));
        let original = check(&input, Block, Block, Clear, Clear)?;
        input.facts.reverse();
        input.exclusions.reverse();
        assert_eq!(minimize(&input)?, expected);
        let reordered = check(&input, Block, Block, Clear, Clear)?;
        assert_eq!(original.summary, reordered.summary);
        assert_eq!(original.metrics, reordered.metrics);
        for (before, after) in original.findings.iter().zip(&reordered.findings) {
            assert_eq!(before.detail, after.detail);
            for pointer in after
                .witnesses
                .iter()
                .filter(|p| p.starts_with("/input/facts/"))
            {
                let doc = serde_json::json!({"input":input});
                let fact = doc.pointer(pointer).expect("fact");
                assert_eq!(fact["realm"], "W");
                let id = fact["id"].as_str().expect("ID");
                assert!(id.starts_with("z-") && after.detail.contains(id));
            }
        }
        check(&withdraw(&input)?, Hold, Hold, Clear, Hold)?;
        Ok(())
    }

    #[test]
    fn unknowns_and_conflicts_stay_local() -> Result<()> {
        let base = example("broad")?;
        let mut foreign = base.clone();
        row(&mut foreign, "01").realm = Realm::Z;
        check(&foreign, Hold, Hold, Clear, Clear)?;
        assert!(minimize(&foreign).is_err());
        for id in ["02", "03", "04", "06"] {
            let mut input = base.clone();
            row(&mut input, id).realm = Realm::Z;
            check(&input, Hold, Hold, Clear, Hold)?;
        }
        for id in ["05", "07"] {
            let mut input = base.clone();
            row(&mut input, id).realm = Realm::Z;
            check(&input, Block, Block, Clear, Hold)?;
        }
        let mut input = base.clone();
        input.facts.push(Fact {
            id: "d".into(),
            realm: Realm::W,
            statement: H {
                side: Candidate,
                d: Deny,
                x: Permit,
            },
        });
        check(&input, Block, Block, Clear, Hold)?;
        assert!(minimize(&input).is_err());
        input.facts.push(Fact {
            id: "g".into(),
            realm: Realm::W,
            statement: GIngress { action: Permit },
        });
        check(&input, Block, Block, Hold, Hold)?;
        let mut input = example("withdrawn")?;
        row(&mut input, "10").statement = GIngress { action: Permit };
        check(&input, Block, Hold, Block, Hold)?;
        input.facts.push(Fact {
            id: "other".into(),
            realm: Realm::Z,
            statement: HOutcome {
                side: Candidate,
                x: Permit,
            },
        });
        check(&input, Block, Hold, Block, Hold)?;
        Ok(())
    }

    #[test]
    fn action_comparison_does_not_require_the_isolation_obligation() -> Result<()> {
        for (slug, stage) in [
            ("broad", "H at router egress"),
            ("narrow", "No changed X action"),
        ] {
            let mut input = example(slug)?;
            input.facts.retain(|fact| fact.id != "01");
            let report = check(&input, Hold, Hold, Clear, Clear)?;
            assert!(report.summary.contains("X restriction is missing in W"));
            assert!(report.next.contains("Supply the X restriction"));
            assert!(report.metrics.iter().any(|m| m.value == stage));
            assert!(
                report
                    .metrics
                    .iter()
                    .any(|m| m.label == "Broad failure reproducible" && m.value == "No")
            );
            assert!(minimize(&input).is_err());
            let comparison = &report.findings[2];
            assert!(
                comparison
                    .detail
                    .contains("Evidence IDs 02, 03, 04, 05, 06, 07, 08.")
            );
            assert!(!comparison.witnesses.iter().any(|p| p == "/input/facts"));
            let mut changed_guest = input.clone();
            row(&mut changed_guest, "10").statement = GIngress { action: Permit };
            check(&changed_guest, Block, Hold, Block, Clear)?;
            for id in ["02", "03", "04", "05", "06", "07", "08"] {
                let mut missing = input.clone();
                missing.facts.retain(|fact| fact.id != id);
                check(&missing, Hold, Hold, Clear, Hold)?;
            }
        }
        let mut prior = example("withdrawn")?;
        prior.facts.retain(|fact| fact.id != "01");
        row(&mut prior, "05").statement = Prior {
            side: Baseline,
            action: Deny,
        };
        let report = check(&prior, Hold, Hold, Clear, Clear)?;
        assert!(report.summary.contains("precedes H"));
        assert!(minimize(&prior).is_err());
        Ok(())
    }

    #[test]
    fn passing_candidate_still_requires_a_baseline_comparison() -> Result<()> {
        let mut input = example("narrow")?;
        input.facts.retain(|f| f.id != "07");
        let report = check(&input, Hold, Clear, Clear, Hold)?;
        assert!(report.title.contains("baseline"));
        assert!(report.summary.contains("Both candidate checks pass"));
        assert!(
            report
                .summary
                .contains("on hold because the required baseline comparison")
        );
        assert!(report.next.contains("missing baseline H table"));
        assert!(report.findings[2].detail.contains("H table missing"));
        assert!(
            report.findings[2]
                .witnesses
                .iter()
                .any(|p| p == "/input/facts")
        );
        input.facts.push(Fact {
            id: "07".into(),
            realm: Realm::W,
            statement: H {
                side: Baseline,
                d: Deny,
                x: Deny,
            },
        });
        check(&input, Clear, Clear, Clear, Clear)?;
        Ok(())
    }

    #[test]
    fn earlier_divergence_survives_withdrawn_or_conflicting_h() -> Result<()> {
        let mut input = example("withdrawn")?;
        row(&mut input, "05").statement = Prior {
            side: Baseline,
            action: Deny,
        };
        let report = check(&input, Hold, Hold, Clear, Clear)?;
        assert!(report.summary.contains("precedes H"));
        assert!(report.summary.contains("is unknown"));
        assert!(report.findings[2].detail.contains("from deny to permit"));
        assert!(
            report
                .metrics
                .iter()
                .any(|m| m.value == "Prior control before H")
        );
        let comparison = &report.findings[2];
        assert_eq!(
            comparison.witnesses,
            [
                "/input/facts/0",
                "/input/facts/1",
                "/input/facts/2",
                "/input/facts/3",
                "/input/facts/4",
                "/input/facts/5",
            ]
        );
        assert!(minimize(&input).is_err());
        input.facts.retain(|f| f.id != "07");
        assert_eq!(
            &check(&input, Hold, Hold, Clear, Clear)?.findings[2],
            comparison
        );
        for (id, x) in [("a", Deny), ("b", Permit)] {
            input.facts.push(Fact {
                id: id.into(),
                realm: Realm::W,
                statement: HOutcome { side: Candidate, x },
            });
        }
        assert_eq!(
            &check(&input, Hold, Hold, Clear, Clear)?.findings[2],
            comparison
        );
        input.facts.push(Fact {
            id: "c".into(),
            realm: Realm::W,
            statement: Prior {
                side: Baseline,
                action: Permit,
            },
        });
        check(&input, Hold, Hold, Clear, Hold)?;
        Ok(())
    }

    #[test]
    fn earlier_gates_and_exact_binding_matter() -> Result<()> {
        let mut input = example("withdrawn")?;
        row(&mut input, "06").statement = Prior {
            side: Candidate,
            action: Deny,
        };
        let report = check(&input, Clear, Clear, Clear, Clear)?;
        assert!(report.summary.contains("precedes H"));
        let mut input = example("broad")?;
        row(&mut input, "05").statement = Prior {
            side: Baseline,
            action: Deny,
        };
        check(&input, Block, Block, Clear, Clear)?;
        assert!(minimize(&input).is_err());
        for (id, unsupported) in [
            (
                "02",
                XSender {
                    address: SENDER.into(),
                    tcp_port: u16::MAX,
                },
            ),
            (
                "03",
                BTerminal {
                    address: TERMINAL.into(),
                    tcp_port: 51000,
                    interface: "other".into(),
                },
            ),
            (
                "04",
                XPath {
                    egress: "H".into(),
                    rewrite: true,
                },
            ),
        ] {
            let mut altered = example("broad")?;
            row(&mut altered, id).statement = unsupported.clone();
            check(&altered, Hold, Hold, Clear, Hold)?;
            let mut competing = example("broad")?;
            competing.facts.push(Fact {
                id: "extra".into(),
                realm: Realm::W,
                statement: unsupported,
            });
            check(&competing, Hold, Hold, Clear, Hold)?;
        }
        Ok(())
    }

    #[test]
    fn malformed_limits_and_bounds_fail_before_any_result() -> Result<()> {
        let reject = |input: &Input| {
            assert!(evaluate(input).is_err());
            assert!(withdraw(input).is_err());
            assert!(minimize(input).is_err());
        };
        let mut limits = example("broad")?;
        limits.exclusions[0] = limits.exclusions[1];
        reject(&limits);
        limits.exclusions.pop();
        reject(&limits);
        let mut input = example("broad")?;
        for invalid in [
            "".to_owned(),
            "not valid".into(),
            "02".into(),
            "a".repeat(41),
        ] {
            input.facts[0].id = invalid;
            reject(&input);
        }
        input.facts[0].id = "x".repeat(40);
        while input.facts.len() < MAX_FACTS {
            input.facts.push(Fact {
                id: format!("w{}", input.facts.len()),
                realm: Realm::W,
                statement: XRestriction,
            });
        }
        check(&input, Block, Block, Clear, Clear)?;
        assert_eq!(minimize(&input)?.facts.len(), 10);
        input.facts.push(Fact {
            id: "last".into(),
            realm: Realm::W,
            statement: XRestriction,
        });
        reject(&input);
        let mut bad = example("broad")?;
        row(&mut bad, "02").statement = XSender {
            address: SENDER.into(),
            tcp_port: 0,
        };
        reject(&bad);
        row(&mut bad, "02").statement = XSender {
            address: "a".repeat(49),
            tcp_port: 1,
        };
        reject(&bad);
        Ok(())
    }
}

#[cfg(test)]
mod realm_tests {
    use super::*;
    #[test]
    fn scoped_omission_keeps_foreign_candidate_without_settling_x() -> Result<()> {
        let raw = example("broad")?;
        let foreign: Vec<_> = raw
            .facts
            .iter()
            .filter(|f| f.realm == Realm::Z)
            .cloned()
            .collect();
        assert!(!foreign.is_empty());
        let b = withdraw_realm(&raw)?;
        assert_eq!(
            b.facts
                .iter()
                .filter(|f| f.realm == Realm::Z)
                .cloned()
                .collect::<Vec<_>>(),
            foreign
        );
        assert_eq!(b.facts.len(), 10);
        let a = evaluate(&b)?;
        assert_eq!(a.decision, Decision::Hold);
        assert_eq!(a.findings[1].decision, Decision::Clear);
        assert_eq!(withdraw_realm(&b)?, b);
        Ok(())
    }
}
