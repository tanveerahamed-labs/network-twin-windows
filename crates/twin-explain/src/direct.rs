//! A bounded synthetic direct TCP exchange. Select a packet pair or an
//! ordered fresh handshake plus request and response. Times are UTC seconds
//! within a synthetic day and evidence
//! intervals are half-open. No proxy, automatic failover, inferred attachment,
//! session creation for existing traffic, or operational access is implied.
use crate::{
    Verdict, fingerprint,
    flow::{Header, Phase},
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod examples;
mod execute;
mod state;
#[cfg(test)]
mod tests;
mod validation;
pub use examples::{CASES, example};

macro_rules! tags {
    ($($name:ident { $($item:ident),+ }),+ $(,)?) => {$(
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($item),+ }
    )+};
}
tags!(
    Direction { Forward, Reverse },
    Transport { New, Existing },
    Attachment { Incoming, Outgoing },
    Part {
        Source,
        Destination,
        Both
    },
    Hook {
        Translate,
        Policy,
        Route,
        Unsupported
    },
    Basis { Original, Current },
    Action {
        Permit,
        Deny,
        Reject,
        Log,
        Continue,
        Call,
        Jump,
        Return,
        Unsupported
    },
    Scope { Chain, Stage, Path },
    Boundary {
        Stage,
        Sender,
        Terminal
    },
    Stop {
        Denied,
        Rejected,
        Missing,
        Unsupported,
        Conflict,
        Unreachable,
        StateMiss,
        Dependent
    },
    Selection {
        Create,
        Local,
        Replica,
        Fallback
    },
);

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub realm: String,
    pub session: String,
    /// Transport generation, distinct from each address binding's generation.
    pub generation: u32,
    pub transport: Transport,
    pub cutoff: u32,
    pub original: Header,
    pub translated: Header,
    pub bindings: Vec<Binding>,
    pub forward: Pipeline,
    pub reverse: Pipeline,
    /// Optional continuation of a fresh SYN and SYN-ACK, never early data.
    pub sequence: Option<Sequence>,
    pub transfers: Option<Journal>,
    pub policies: Vec<Policy>,
    pub required_control: Option<Control>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sequence {
    pub ack_at: u32,
    pub request_at: u32,
    pub response_at: u32,
    /// Active state witnesses for subsequent lookups, never fresh creation.
    pub forward_peer: Peer,
    pub reverse_peer: Peer,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    pub source: String,
    pub from: u32,
    pub until: u32,
    pub learned: u32,
}
impl Evidence {
    fn covers(&self, at: u32, cutoff: u32) -> bool {
        self.from <= at && at < self.until && self.learned <= cutoff
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    pub object: String,
    pub incarnation: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Endpoint {
    pub address: [u8; 4],
    pub port: u16,
    pub identity: Option<Identity>,
    pub evidence: Evidence,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terminal {
    pub required: Identity,
    pub substitutes: Vec<Identity>,
    pub endpoint: Option<Endpoint>,
}
impl Terminal {
    fn accepted(&self) -> Vec<Identity> {
        std::iter::once(self.required.clone())
            .chain(self.substitutes.iter().cloned())
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pipeline {
    pub at: u32,
    pub phase: Phase,
    pub peer: Peer,
    /// Optional logical translator served by this leg's state peer.
    /// Without this binding, the translation device is the physical peer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_device: Option<String>,
    /// None means unknown fallback coverage. An attested empty fallback
    /// means there is no alternate state lookup on a definite local miss.
    pub fallback: Option<Fallback>,
    pub stages: Vec<Stage>,
    /// Forward names the worker. Reverse names the originating endpoint.
    pub terminal: Terminal,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Location {
    pub device: String,
    pub interface: String,
    pub attachment: Attachment,
    pub zone: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub id: String,
    pub order: u16,
    pub location: Location,
    pub hook: Hook,
    /// Placement evidence may be absent even when the required hook is known.
    pub evidence: Option<Evidence>,
    pub binding: Option<String>,
    /// Closed routing result only at a route hook. None is unresolved.
    pub reachable: Option<bool>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub id: String,
    pub part: Part,
    pub generation: u32,
    pub policy: String,
    /// Required for fresh creation only. Never proof of an active epoch.
    pub configured: Option<Evidence>,
    pub expires: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Peer {
    pub id: String,
    pub ownership: Option<Evidence>,
    pub installed: Option<Deployment>,
    pub inventory: Option<Inventory>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deployment {
    pub revision: String,
    pub evidence: Evidence,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    pub evidence: Evidence,
    pub complete: bool,
    pub records: Vec<State>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub source: String,
    pub session: String,
    pub session_generation: u32,
    pub binding: String,
    pub generation: u32,
    pub policy: String,
    pub origin: String,
    pub created: u32,
    pub expires: u32,
    pub original: Header,
    pub translated: Header,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fallback {
    pub evidence: Evidence,
    pub peer: Option<Peer>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Journal {
    pub evidence: Evidence,
    pub complete: bool,
    pub records: Vec<Transfer>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transfer {
    pub source: String,
    pub from: String,
    pub to: String,
    pub session: String,
    pub session_generation: u32,
    pub binding: String,
    pub generation: u32,
    pub policy: String,
    /// Unknown event order is not treated as a successful transfer.
    pub at: Option<u32>,
    pub learned: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub key: String,
    pub value: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub stage: String,
    pub location: Location,
    pub revision: String,
    pub evidence: Evidence,
    pub entry: String,
    pub rules: Vec<Rule>,
    /// False preserves an unknown suffix after the supplied prefix.
    pub complete: bool,
    pub default: Option<Action>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    /// Original means this direction's input, current means at this hook.
    pub basis: Basis,
    pub src: Option<[u8; 4]>,
    pub sport: Option<u16>,
    pub dst: Option<[u8; 4]>,
    pub dport: Option<u16>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstalledRule {
    pub id: String,
    pub version: String,
    pub source: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alternative {
    pub when: Choice,
    pub identity: InstalledRule,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub chain: String,
    pub order: u16,
    pub identity: InstalledRule,
    pub alternative: Option<Alternative>,
    /// Empty means explicit wildcard. Otherwise every clause must match.
    pub conditions: Vec<Condition>,
    pub phase: Option<Phase>,
    pub match_if: Option<Choice>,
    pub action: Action,
    pub target: Option<String>,
    pub scope: Option<Scope>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub direction: Direction,
    /// Omitted selects the initial packet of the named direction.
    pub phase: Option<Phase>,
    pub stage: String,
    pub rule: String,
    pub version: Option<String>,
    pub action: Action,
    pub scope: Scope,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pointer {
    pub chain: String,
    /// None means the end of this chain, not an invented next ordinal.
    pub order: Option<u16>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Test {
    pub condition: Condition,
    pub presented: Header,
    pub matched: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Instruction {
    pub pointer: Pointer,
    pub identity: InstalledRule,
    pub stack: Vec<Pointer>,
    pub predicates: Vec<Test>,
    pub phase_matched: bool,
    pub uncertain_match: Option<Choice>,
    pub matched: bool,
    pub action: Action,
    pub scope: Option<Scope>,
    pub continuation: Option<Pointer>,
    pub return_address: Option<Pointer>,
    pub winner: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub source: String,
    pub generation: u32,
    pub usable: bool,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lookup {
    pub selection: Selection,
    pub binding: String,
    pub required_generation: u32,
    pub peer: String,
    pub policy: String,
    pub ownership: Option<String>,
    pub installed: Option<String>,
    pub inventory: Option<String>,
    pub complete: bool,
    pub candidates: Vec<Candidate>,
    pub journal: Option<String>,
    pub journal_complete: bool,
    pub transfers: Vec<Candidate>,
    pub selected: Option<State>,
    pub stop: Option<Stop>,
    pub verdict: Verdict,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case", deny_unknown_fields)]
pub enum Event {
    Route {
        reachable: Option<bool>,
    },
    Attachment {
        applicable: Vec<String>,
        excluded: Vec<String>,
    },
    Instruction {
        instruction: Box<Instruction>,
    },
    ChainEnd {
        stack: Vec<Pointer>,
        continuation: Option<Pointer>,
    },
    Default {
        action: Option<Action>,
    },
    Translation {
        lookup: Box<Lookup>,
    },
    Fallback {
        peer: Option<String>,
    },
    Gap,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub stage: String,
    pub order: u16,
    pub location: Location,
    pub source: String,
    pub revision: Option<String>,
    pub before: Header,
    pub after: Header,
    pub detail: Event,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frontier {
    pub boundary: Boundary,
    pub stage: String,
    pub stop: Stop,
    pub reason: String,
    pub next: String,
    pub pending: Vec<Pointer>,
    pub remaining_stages: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    pub direction: Direction,
    pub phase: Phase,
    pub at: u32,
    pub peer: String,
    pub started: bool,
    pub reason: String,
    pub sender: Option<Identity>,
    pub sender_source: Option<String>,
    pub original: Header,
    pub current: Header,
    pub expected: Header,
    pub steps: Vec<Step>,
    pub frontier: Option<Frontier>,
    pub terminal_source: Option<String>,
    pub actual: Option<String>,
    pub actual_object: Option<String>,
    pub traversal: Verdict,
    pub identity: Verdict,
    pub verdict: Verdict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlProof {
    pub requirement: Control,
    pub winners: Vec<InstalledRule>,
    pub verdict: Verdict,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct World {
    pub choices: BTreeMap<String, bool>,
    pub forward: Trace,
    pub reverse: Trace,
    pub sequence: Vec<Trace>,
    pub establishment: Option<Verdict>,
    pub exchange: Option<Verdict>,
    pub packet: Verdict,
    pub control: Option<Verdict>,
    pub control_proof: Option<ControlProof>,
    pub decision: Verdict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub direction: Direction,
    pub phase: Phase,
    pub at: u32,
    pub required: String,
    pub required_object: String,
    pub authorized: Vec<String>,
    pub accepted: Vec<Identity>,
    pub actual: Option<String>,
    pub actual_object: Option<String>,
    pub header: Header,
    pub traversal: Verdict,
    pub identity: Verdict,
    pub verdict: Verdict,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Divergence {
    pub left_world: usize,
    pub right_world: usize,
    pub packet_index: usize,
    pub phase: Phase,
    pub direction: Direction,
    pub step: usize,
    pub stage: String,
    pub last_common_step: Option<usize>,
    pub keys: Vec<String>,
    pub next: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub revision: String,
    pub realm: String,
    pub session: String,
    pub generation: u32,
    pub cutoff: u32,
    /// Canonical records known by the cut let readers follow sources, see excluded
    /// epochs and inspect the unexecuted suffix without replaying it as fact.
    pub records: Input,
    pub forward: Finding,
    pub reverse: Finding,
    pub sequence: Vec<Finding>,
    pub establishment: Option<Verdict>,
    pub exchange: Option<Verdict>,
    pub packet: Verdict,
    pub control: Option<Verdict>,
    pub decision: Verdict,
    pub worlds: Vec<World>,
    pub first_divergence: Option<Divergence>,
    pub units: u64,
    pub limits: Vec<String>,
    pub next_steps: Vec<String>,
}

fn inverse(header: Header) -> Header {
    Header {
        src: header.dst,
        sport: header.dport,
        dst: header.src,
        dport: header.sport,
    }
}

impl Input {
    fn pipeline(&self, direction: Direction) -> &Pipeline {
        match direction {
            Direction::Forward => &self.forward,
            Direction::Reverse => &self.reverse,
        }
    }
}

impl World {
    fn traces(&self) -> impl Iterator<Item = &Trace> {
        [&self.forward, &self.reverse]
            .into_iter()
            .chain(&self.sequence)
    }

    fn trace(&self, index: usize) -> &Trace {
        match index {
            0 => &self.forward,
            1 => &self.reverse,
            i => &self.sequence[i - 2],
        }
    }
}

fn finding(x: &Input, index: usize, worlds: &[World]) -> Finding {
    let first = worlds[0].trace(index);
    let direction = first.direction;
    let leg = x.pipeline(direction);
    let accepted = leg.terminal.accepted();
    let traces = worlds.iter().map(|w| w.trace(index));
    let reached = traces.clone().find(|t| t.actual.is_some());
    Finding {
        direction,
        phase: first.phase,
        at: first.at,
        required: leg.terminal.required.incarnation.clone(),
        required_object: leg.terminal.required.object.clone(),
        authorized: accepted.iter().map(|id| id.incarnation.clone()).collect(),
        accepted,
        actual: reached.and_then(|t| t.actual.clone()),
        actual_object: reached.and_then(|t| t.actual_object.clone()),
        header: match direction {
            Direction::Forward => x.translated,
            Direction::Reverse => inverse(x.original),
        },
        traversal: Verdict::across(traces.clone().map(|t| t.traversal)),
        identity: Verdict::across(traces.clone().map(|t| t.identity)),
        verdict: Verdict::across(traces.map(|t| t.verdict)),
    }
}

/// Compare worlds differing in exactly one fact. The binary world domain
/// is closed under each single-bit change, so this isolates the first
/// event without blaming an unrelated simultaneously changed variable.
fn first_divergence(worlds: &[World]) -> Option<Divergence> {
    let mut first: Option<Divergence> = None;
    for (left_world, l) in worlds.iter().enumerate() {
        for (right_world, r) in worlds.iter().enumerate().skip(left_world + 1) {
            if (left_world ^ right_world).count_ones() != 1 {
                continue;
            }
            for (packet_index, (left, right)) in l.traces().zip(r.traces()).enumerate() {
                let a = &left.steps;
                let b = &right.steps;
                let step = a.iter().zip(b).take_while(|(i, j)| i == j).count();
                let Some(point) = a.get(step).or_else(|| b.get(step)) else {
                    continue;
                };
                if first
                    .as_ref()
                    .is_none_or(|p| (packet_index, step) < (p.packet_index, p.step))
                {
                    let keys: Vec<_> = l
                        .choices
                        .iter()
                        .filter(|(k, v)| r.choices.get(*k) != Some(*v))
                        .map(|(k, _)| k.clone())
                        .collect();
                    let field = match (&point.detail, b.get(step).map(|s| &s.detail)) {
                        (
                            Event::Instruction { instruction: i },
                            Some(Event::Instruction { instruction: j }),
                        ) if i.identity != j.identity => "installed rule identity and version",
                        _ => "missing match predicate",
                    };
                    first = Some(Divergence {
                        left_world,
                        right_world,
                        packet_index,
                        phase: left.phase,
                        direction: left.direction,
                        step,
                        stage: point.stage.clone(),
                        last_common_step: step.checked_sub(1),
                        next: format!(
                            "Resolve the {field} for {} at {} using {}.",
                            keys.join(", "),
                            point.stage,
                            point.source
                        ),
                        keys,
                    });
                }
                break;
            }
        }
    }
    first
}

/// Current compliance under a closed, bounded set of interpretations.
/// Required properties are conjoined within each execution before worlds
/// are compared. An empty domain cannot constitute a positive witness.
pub fn evaluate(input: &Input) -> Result<Report> {
    let x = input.canonical()?.visible();
    let keys = x.keys();
    let worlds: Vec<_> = (0..1usize << keys.len())
        .map(|bits| {
            let choices = keys
                .iter()
                .enumerate()
                .map(|(i, k)| (String::from(*k), bits & (1 << i) != 0))
                .collect();
            execute::world(&x, choices)
        })
        .collect();
    ensure!(!worlds.is_empty(), "empty direct interpretation domain");
    let first_divergence = first_divergence(&worlds);
    let mut next_steps = BTreeSet::new();
    if let Some(d) = &first_divergence {
        next_steps.insert(d.next.clone());
    }
    let mut units = 0;
    for w in &worlds {
        for t in w.traces() {
            units += t.steps.len() as u64 + 1;
            if let Some(f) = &t.frontier {
                next_steps.insert(f.next.clone());
            }
            if t.identity == Verdict::Block {
                let required = &x.pipeline(t.direction).terminal.required;
                next_steps.insert(format!(
                    "Verify the reached incarnation against {} {} and its authorized substitutes.",
                    required.object, required.incarnation
                ));
            }
        }
        if let Some(c) = &w.control_proof
            && c.verdict != Verdict::Clear
        {
            next_steps.insert(format!(
                "Verify {} at {} against the requested action, version and scope.",
                c.requirement.rule, c.requirement.stage
            ));
        }
    }
    let scope = if x.sequence.is_some() {
        "Fresh TCP in SYN, SYN-ACK, ACK, request, response order. No early data or retry. A modeled response is not a business effect."
    } else {
        "The two selected TCP packets do not establish a complete transport or application exchange."
    };
    let report = Report {
        revision: fingerprint(&x)?,
        realm: x.realm.clone(), session: x.session.clone(), generation: x.generation, cutoff: x.cutoff,
        forward: finding(&x, 0, &worlds),
        reverse: finding(&x, 1, &worlds),
        sequence: (2..2 + worlds[0].sequence.len()).map(|i| finding(&x, i, &worlds)).collect(),
        establishment: x.sequence.as_ref().map(|_| Verdict::across(worlds.iter().filter_map(|w| w.establishment))),
        exchange: x.sequence.as_ref().map(|_| Verdict::across(worlds.iter().filter_map(|w| w.exchange))),
        packet: Verdict::across(worlds.iter().map(|w| w.packet)),
        control: x.required_control.as_ref().map(|_| Verdict::across(worlds.iter().filter_map(|w| w.control))),
        decision: Verdict::across(worlds.iter().map(|w| w.decision)),
        records: x, worlds, first_divergence, units,
        limits: vec![
            scope.into(),
            "Later transmissions require the same transport endpoints and live sender evidence. An authorized delivery substitute does not transfer endpoint TCP state.".into(),
            "Each stage uses its packet's UTC second and the common knowledge cut. No receipt, installation or operational authorization is inferred.".into(),
            "Each work unit is a recorded stage event or directional finding. Unsupported continuation retains the dependent suffix as unresolved.".into(),
        ],
        next_steps: next_steps.into_iter().collect(),
    };
    ensure!(
        serde_json::to_vec(&report)?.len() <= 15 * 1024 * 1024,
        "direct witness size limit"
    );
    Ok(report)
}
