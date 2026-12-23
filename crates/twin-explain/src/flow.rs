//! Bounded, input-driven Orders transfer profile. Only documentation
//! endpoints and the declared W boundary have operational meaning here.
//! This module is deliberately unable to consult the history or service logs.
use crate::{Verdict, fingerprint};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;

mod card;
pub use card::*;
mod conditions;
pub use conditions::*;
mod exercises;

pub const CASES: &[&str] = &[
    "baseline",
    "narrow",
    "broad",
    "withheld",
    "unconditional",
    "narrow-first",
    "broad-first",
    "opaque",
    "opaque-same",
    "bypass",
    "translation-gap",
    "shared-gap",
    "replacement",
    "state-lost",
    "early-data",
    "missing-fragment",
    "fragment-loss",
    "log-return",
    "egress-stop",
    "guest-route",
    "conflict",
    "missing-g",
    "swapped",
    "late",
    "unready",
    "wrong-attachment",
    "unknown-peer",
    "prior-deny",
    "allow-then-deny",
    "loop",
    "phase-deny",
    "first-uncertain",
    "unplaced",
    "named-winner",
    "missing-guest",
    "large-b",
    "lost-b",
    "recovered-b",
    "unknown-recovery",
    "alternate-effect",
    "shared-stage",
    "independent-stages",
    "linked-stages",
    "separate-sockets",
    "renamed-control",
    "retry-uncertain",
];
macro_rules! tags{($($name:ident {$($v:ident),+}),+ $(,)?)=>{$(
 #[derive(Clone,Copy,Debug,Eq,PartialEq,Ord,PartialOrd,Serialize,Deserialize)]
 #[serde(rename_all="snake_case")]
 pub enum $name{$($v),+}
 )+}}
tags!(
    Realm { W, Z },
    Profile { Card, Incident },
    Hook {
        Ingress,
        ReturnEgress
    },
    Phase {
        Syn,
        SynAck,
        Ack,
        Request,
        Response
    },
    Class {
        Warehouse,
        Guest,
        Database,
        Control
    },
    Pattern {
        All,
        Warehouse,
        Guest,
        Database,
        Control,
        Returns
    },
    Tail {
        Permit,
        Deny,
        Missing,
        OneAction
    },
    Act {
        Permit,
        Deny,
        Log,
        Call,
        Jump,
        Return
    },
    Presence {
        Known,
        Absent,
        Unknown,
        Conflict
    },
    Fragments {
        Unsupported,
        Reassembled,
        Loss
    },
    Subject { A, B, Guest, X },
    ResultKind {
        Permit,
        Deny,
        Stop,
        Open,
        Conflict,
        NotSelected
    },
);
impl Subject {
    pub const ALL: [Self; 4] = [Self::A, Self::B, Self::Guest, Self::X];
    pub fn name(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::Guest => "G",
            Self::X => "X",
        }
    }
    pub fn obligation(self) -> &'static str {
        match self {
            Self::A => "A completes",
            Self::B => "B completes",
            Self::Guest => "Guest denied by G",
            Self::X => "X isolated",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub chain: u8,
    pub order: u16,
    pub pattern: Pattern,
    pub phase: Option<Phase>,
    pub action: Act,
    pub target: Option<u8>,
    pub uncertain_match: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub realm: Realm,
    pub hook: Hook,
    pub device: String,
    pub interface: String,
    pub revision: String,
    pub from: u32,
    pub until: u32,
    pub learned: u32,
    pub rules: Vec<Rule>,
    pub tail: Tail,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Support {
    pub dnat: Presence,
    pub reverse_binding: Presence,
    pub owner: String,
    pub reverse_peer: String,
    pub session_generation: u32,
    pub reverse_generation: u32,
    pub listener: Presence,
    pub path_a: Presence,
    pub path_b: Presence,
    pub path_x: Presence,
    pub eligible_a: Presence,
    pub eligible_b: Presence,
    pub monitored_a: bool,
    pub monitored_b: bool,
    pub guest_route: Presence,
    pub final_policy: Presence,
    pub prior_control: Presence,
    pub return_path: Presence,
    pub effective_mtu: u16,
    pub response_bytes: u16,
    pub fragments: Fragments,
    pub early_data: bool,
    pub reviewed_b: String,
    pub actual_b: String,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub profile: Profile,
    pub at: u32,
    pub cutoff: u32,
    pub policies: Vec<Policy>,
    pub support: Support,
    #[serde(default)]
    pub card: Card,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    pub src: [u8; 4],
    pub sport: u16,
    pub dst: [u8; 4],
    pub dport: u16,
}
impl Header {
    fn reverse(self) -> Self {
        Self {
            src: self.dst,
            dst: self.src,
            sport: self.dport,
            dport: self.sport,
        }
    }
    pub fn describe(&self) -> String {
        format!(
            "{}:{} → {}:{}",
            std::net::Ipv4Addr::from(self.src),
            self.sport,
            std::net::Ipv4Addr::from(self.dst),
            self.dport
        )
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub stage: String,
    pub reference: String,
    pub decision: String,
    pub leg: String,
    pub direction: String,
    pub phase: Phase,
    pub original: Header,
    pub before: Header,
    pub after: Header,
    pub epoch: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Trace {
    pub subject: Subject,
    pub result: Verdict,
    pub kind: ResultKind,
    pub terminal: String,
    pub reason: String,
    pub steps: Vec<Step>,
    pub database_established: Option<bool>,
    pub application_sent: Option<bool>,
    pub listener_receipt: Option<bool>,
    pub dispatch: Option<bool>,
    pub database_syn_ack: Option<bool>,
    pub application_receipt: Option<bool>,
    pub database_reply: Option<bool>,
    pub backend_reply: Option<bool>,
    pub transport: Option<Transport>,
    pub payload: Option<PayloadFinding>,
    pub packet: Verdict,
    pub attribution: Vec<Attribution>,
    pub winners: Vec<Winner>,
    pub control_phases: Vec<PhaseEnd>,
    pub boundary: Option<Step>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct World {
    pub choices: BTreeMap<String, bool>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub assumptions: Vec<Assignment>,
    pub traces: Vec<Trace>,
    pub result: Verdict,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Obligation {
    pub subject: Subject,
    pub verdict: Verdict,
    pub supporting_world: Option<usize>,
    pub failing_world: Option<usize>,
    pub open_world: Option<usize>,
    pub packet: Verdict,
    pub enforcement: Option<Verdict>,
    pub possible_winners: Vec<String>,
    pub frontier: Option<Step>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub revision: String,
    pub realm: Realm,
    pub profile: Profile,
    pub at: u32,
    pub cutoff: u32,
    pub subjects: Vec<Obligation>,
    pub card: Card,
    pub coverage: Vec<Coverage>,
    pub prerequisites: Support,
    pub remaining: Vec<WorkItem>,
    pub decision: Verdict,
    pub reviewed_b: String,
    pub actual_b: String,
    pub worlds: Vec<World>,
    pub supporting_world: Option<usize>,
    pub failing_world: Option<usize>,
    pub open_world: Option<usize>,
    pub units: u64,
    pub reason: String,
    pub review_identity_matches: bool,
    pub limits: Vec<String>,
    pub next_steps: Vec<String>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkItem {
    pub world: usize,
    pub subject: Subject,
}
impl Report {
    pub fn caption(&self, subject: Subject) -> String {
        if subject == Subject::Guest {
            format!("Guest denied by {}", self.card.guest_rule)
        } else {
            subject.obligation().to_owned()
        }
    }
    pub fn verdict(&self, subject: Subject) -> Option<Verdict> {
        self.subjects
            .iter()
            .find(|s| s.subject == subject)
            .map(|s| s.verdict)
    }
}
type Choice = BTreeMap<String, bool>;
fn token(x: &str) -> bool {
    !x.is_empty()
        && x.len() <= 64
        && x.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-._".contains(&c))
}
fn placement(h: Hook) -> (&'static str, &'static str) {
    match h {
        Hook::Ingress => ("edge", "client-in"),
        Hook::ReturnEgress => ("service-router", "toward-b"),
    }
}
impl Input {
    pub fn canonical(&self) -> Result<Self> {
        ensure!(
            self.policies.len() <= 24 && self.at < 86400 && self.cutoff < 86400,
            "outside synthetic evidence limits"
        );
        let s = &self.support;
        ensure!(
            [&s.owner, &s.reverse_peer, &s.reviewed_b, &s.actual_b]
                .into_iter()
                .all(|v| token(v)),
            "invalid subject identity"
        );
        ensure!(
            s.session_generation > 0
                && s.reverse_generation > 0
                && s.effective_mtu >= 60
                && s.response_bytes >= 40,
            "invalid TCP profile"
        );
        let mut x = self.clone();
        x.card.validate()?;
        if let Some(q) = &x.card.unknown_prefix {
            ensure!(
                token(&q.variable)
                    && x.policies.iter().any(|p| p.realm == Realm::W
                        && p.hook == q.hook
                        && p.revision == q.revision
                        && p.tail == Tail::Missing
                        && p.rules.len() == 1
                        && p.rules[0].id == q.rule
                        && p.rules[0].chain == 0
                        && matches!(p.rules[0].action, Act::Deny | Act::Permit))
                    && !x
                        .card
                        .variants
                        .iter()
                        .any(|v| v.hook == q.hook && v.revision == q.revision),
                "unplaced insertion needs one known instruction and unavailable prior table"
            );
        }
        for v in &x.card.variants {
            ensure!(
                x.policies.iter().any(|p| p.realm == Realm::W
                    && v.hook == p.hook
                    && v.revision == p.revision
                    && p.rules.iter().any(|r| r.id == v.original_id)),
                "instruction origin missing"
            );
        }
        x.card.normalize_conditions(s)?;
        let mut seen = BTreeSet::new();
        for p in &mut x.policies {
            ensure!(
                p.from < p.until
                    && p.until <= 86400
                    && p.learned < 86400
                    && token(&p.revision)
                    && token(&p.device)
                    && token(&p.interface),
                "invalid policy source"
            );
            ensure!(p.rules.len() <= 64, "policy rule bound");
            ensure!(
                seen.insert((p.realm, p.hook, p.revision.clone())),
                "duplicate policy revision"
            );
            let mut ids = BTreeSet::new();
            let mut ordinals = BTreeSet::new();
            for r in &p.rules {
                ensure!(
                    token(&r.id) && ids.insert(r.id.clone()) && ordinals.insert((r.chain, r.order)),
                    "repeated or missing rule identity or order"
                );
                ensure!(
                    r.chain <= 8
                        && r.target.is_none_or(|v| v <= 8)
                        && matches!(r.action, Act::Call | Act::Jump) == r.target.is_some(),
                    "invalid rule target"
                );
                ensure!(
                    r.uncertain_match.as_deref().is_none_or(token),
                    "invalid uncertainty token"
                );
            }
            p.rules.sort_by_key(|r| (r.chain, r.order));
        }
        x.policies
            .sort_by(|a, b| (a.realm, a.hook, &a.revision).cmp(&(b.realm, b.hook, &b.revision)));
        Ok(x)
    }
    fn applicable(&self, hook: Hook) -> Vec<&Policy> {
        let (device, interface) = placement(hook);
        self.policies
            .iter()
            .filter(|p| {
                p.realm == Realm::W
                    && p.hook == hook
                    && p.device == device
                    && p.interface == interface
                    && p.from <= self.at
                    && self.at < p.until
                    && p.learned <= self.cutoff
            })
            .collect()
    }
}

// Each disputed default or rule observation gets one stable choice per
// world. Equal keys are shared across subjects and all TCP phases.
fn tail_key(hook: Hook, class: Class, tail: Tail) -> String {
    if tail == Tail::OneAction {
        format!("{hook:?}/same-action")
    } else {
        format!("{hook:?}/{class:?}")
    }
}
fn alternatives(x: &Input) -> Result<Vec<Choice>> {
    let mut keys = BTreeSet::new();
    keys.extend(x.card.keys());
    for v in &x.card.variants {
        if x.applicable(v.hook)
            .iter()
            .any(|p| v.revision == p.revision)
        {
            keys.insert(format!("instruction/{}", v.variable));
            if let Some(k) = &v.alternative.uncertain_match {
                keys.insert(format!("match/{k}"));
            }
        }
    }
    for (h, classes) in [
        (Hook::Ingress, [Class::Warehouse, Class::Guest]),
        (Hook::ReturnEgress, [Class::Database, Class::Control]),
    ] {
        let records = x.applicable(h);
        if records.len() > 1 {
            continue;
        }
        let tail = if let Some(p) = records.first() {
            if let Some(q) = x
                .card
                .unknown_prefix
                .as_ref()
                .filter(|q| q.hook == h && q.revision == p.revision)
            {
                for class in classes {
                    if matches_class(p.rules[0].pattern, class) {
                        keys.insert(format!("earlier/{}/{class:?}", q.variable));
                    }
                }
            }
            for r in &p.rules {
                if let Some(u) = &r.uncertain_match {
                    keys.insert(format!("match/{u}"));
                }
            }
            p.tail
        } else {
            Tail::Missing
        };
        if matches!(tail, Tail::Missing | Tail::OneAction) {
            for class in classes {
                keys.insert(tail_key(h, class, tail));
            }
        }
    }
    ensure!(
        keys.len() <= 6,
        "too many interacting unknowns for this bounded profile"
    );
    Ok((0..1usize << keys.len())
        .map(|n| {
            keys.iter()
                .enumerate()
                .map(|(i, k)| (k.clone(), n & (1 << i) != 0))
                .collect()
        })
        .collect())
}

struct Path<'a> {
    facts: &'a Input,
    choices: &'a Choice,
    trace: Trace,
    leg: &'static str,
    direction: &'static str,
    phase: Phase,
    original: Header,
    current: Header,
    epoch: String,
}
fn hdr(src: [u8; 4], sport: u16, dst: [u8; 4], dport: u16) -> Header {
    Header {
        src,
        sport,
        dst,
        dport,
    }
}
fn matches_class(pattern: Pattern, c: Class) -> bool {
    matches!(
        (pattern, c),
        (Pattern::All, _)
            | (Pattern::Warehouse, Class::Warehouse)
            | (Pattern::Guest, Class::Guest)
            | (Pattern::Database, Class::Database)
            | (Pattern::Control, Class::Control)
            | (Pattern::Returns, Class::Control | Class::Database)
    )
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Passed {
    Yes,
    Stop,
}
impl<'a> Path<'a> {
    fn new(facts: &'a Input, choices: &'a Choice, subject: Subject, header: Header) -> Self {
        Self {
            facts,
            choices,
            trace: Trace {
                subject,
                result: Verdict::Hold,
                kind: ResultKind::Open,
                terminal: "unresolved".into(),
                reason: "incomplete".into(),
                steps: vec![],
                database_established: None,
                application_sent: None,
                listener_receipt: None,
                dispatch: None,
                database_syn_ack: None,
                application_receipt: None,
                database_reply: None,
                backend_reply: None,
                transport: None,
                payload: None,
                packet: Verdict::Hold,
                attribution: vec![],
                winners: vec![],
                control_phases: vec![],
                boundary: None,
            },
            leg: "frontend",
            direction: "forward",
            phase: Phase::Syn,
            original: header,
            current: header,
            epoch: "frontend-1".into(),
        }
    }
    fn leg(
        &mut self,
        label: &'static str,
        direction: &'static str,
        phase: Phase,
        epoch: &str,
        header: Header,
    ) {
        self.leg = label;
        self.direction = direction;
        self.phase = phase;
        self.epoch = epoch.to_owned();
        self.original = header;
        self.current = header;
    }
    fn push(&mut self, stage: &str, reference: &str, decision: &str, after: Header) {
        self.trace.steps.push(Step {
            stage: stage.into(),
            reference: reference.into(),
            decision: decision.into(),
            leg: self.leg.into(),
            direction: self.direction.into(),
            phase: self.phase,
            original: self.original,
            before: self.current,
            after,
            epoch: self.epoch.clone(),
        });
        self.current = after;
    }
    fn record(&mut self, stage: &str, reference: &str, decision: &str) {
        self.push(stage, reference, decision, self.current)
    }
    fn end(&mut self, kind: ResultKind, terminal: &str, reason: &str) -> Passed {
        let decision = match (self.trace.subject, kind) {
            (_, ResultKind::Open | ResultKind::Conflict) => Verdict::Hold,
            (Subject::Guest, ResultKind::Deny)
                if self.trace.winners.last().is_some_and(|w| {
                    w.hook == Hook::Ingress
                        && w.action == Act::Deny
                        && w.rule.as_ref() == Some(&self.facts.card.guest_rule)
                }) =>
            {
                Verdict::Clear
            }
            (Subject::X, ResultKind::Deny | ResultKind::Stop) => Verdict::Clear,
            (Subject::A | Subject::B, ResultKind::Permit) => Verdict::Clear,
            _ => Verdict::Block,
        };
        if matches!(kind, ResultKind::Open | ResultKind::Conflict) {
            self.trace.boundary = self.trace.steps.last().cloned();
        }
        self.trace.kind = kind;
        self.trace.result = decision;
        self.trace.terminal = terminal.into();
        self.trace.reason = reason.into();
        Passed::Stop
    }
    fn require(&mut self, p: Presence, stage: &str, reference: &str) -> Passed {
        match p {
            Presence::Known => {
                self.record(stage, reference, "available in model");
                Passed::Yes
            }
            Presence::Unknown => {
                self.record(stage, reference, "unknown");
                self.end(ResultKind::Open, reference, "Required observation missing")
            }
            Presence::Conflict => {
                self.record(stage, reference, "conflict");
                self.end(
                    ResultKind::Conflict,
                    reference,
                    "Contradictory evidence for this step",
                )
            }
            Presence::Absent => {
                self.record(stage, reference, "unavailable");
                self.end(
                    ResultKind::Stop,
                    reference,
                    "Required leg unavailable with no fallback",
                )
            }
        }
    }
    fn policy(&mut self, hook: Hook, class: Class) -> Passed {
        if class == Class::Guest && self.facts.card.unknown_guest_control {
            self.record(
                "Perimeter ingress",
                &self.facts.card.guest_rule,
                "guest enforcement evidence withdrawn",
            );
            return self.end(
                ResultKind::Open,
                &self.facts.card.guest_rule,
                "Confirm the guest match, order and effective action before any later route.",
            );
        }
        let list = self.facts.applicable(hook);
        let stage = if hook == Hook::Ingress {
            "Perimeter ingress"
        } else {
            "Router egress to B"
        };
        if list.len() > 1 {
            for p in list {
                self.record(stage, &p.revision, "conflicting effective policy");
            }
            return self.end(
                ResultKind::Conflict,
                stage,
                "Multiple applicable policy revisions",
            );
        }
        let p = list.first().copied();
        let tail = p.map_or(Tail::Missing, |p| p.tail);
        if let Some(p) = p {
            self.record(stage, &p.revision, "attached");
            let mut chain = 0;
            let mut position = 0usize;
            let mut stack = Vec::new();
            let mut visited = BTreeSet::new();
            // Bounded chain language. Each pointer includes the continuation.
            for _ in 0..=256 {
                if !visited.insert((chain, position, stack.clone()))
                    || stack.len() > 8
                    || visited.len() > 256
                {
                    self.record(stage, &p.revision, "unresolved control cycle");
                    return self.end(
                        ResultKind::Open,
                        stage,
                        "Rule continuation did not terminate",
                    );
                }
                let here = p.rules.iter().filter(|r| r.chain == chain).nth(position);
                let Some(rule) = here else {
                    if let Some((c, n)) = stack.pop() {
                        chain = c;
                        position = n;
                        continue;
                    }
                    break;
                };
                position += 1;
                let loc = format!(
                    "{} · {} · {}:{}",
                    p.revision, rule.id, rule.chain, rule.order
                );
                let matches = matches_class(rule.pattern, class)
                    && rule.phase.is_none_or(|phase| phase == self.phase)
                    && rule
                        .uncertain_match
                        .as_ref()
                        .is_none_or(|k| self.choices.get(&format!("match/{k}")) == Some(&true));
                if !matches {
                    self.record(stage, &loc, "no match");
                    continue;
                }
                if let Some(q) = self
                    .facts
                    .card
                    .unknown_prefix
                    .as_ref()
                    .filter(|q| q.hook == hook && q.revision == p.revision)
                {
                    let key = format!("earlier/{}/{class:?}", q.variable);
                    if self.choices[&key] {
                        // An earlier applicable terminal, with the old
                        // policy's unknown outcome. No invented rule ID.
                        let permit = self.choices[&tail_key(hook, class, Tail::Missing)];
                        let action = if permit { Act::Permit } else { Act::Deny };
                        self.record(
                            stage,
                            &key,
                            if permit {
                                "earlier permit possible"
                            } else {
                                "earlier deny possible"
                            },
                        );
                        self.win(hook, class, Some(p), None, action, true);
                        if class == Class::Guest {
                            return if permit {
                                self.end(
                                    ResultKind::Permit,
                                    &key,
                                    "Guest may pass before the known control",
                                )
                            } else {
                                self.end(ResultKind::Open, &key, "Earlier deny identity unknown")
                            };
                        }
                        if !permit {
                            return self.end(
                                ResultKind::Deny,
                                &key,
                                "Earlier unseen instruction may terminate this class",
                            );
                        }
                        return Passed::Yes;
                    }
                    self.record(
                        stage,
                        &key,
                        "known insertion reached in this interpretation",
                    );
                }
                match rule.action {
                    Act::Log => self.record(stage, &loc, "log and continue"),
                    Act::Return => {
                        self.record(stage, &loc, "return");
                        if let Some((c, n)) = stack.pop() {
                            chain = c;
                            position = n
                        } else {
                            break;
                        }
                    }
                    Act::Call | Act::Jump => {
                        if rule.action == Act::Call {
                            stack.push((chain, position));
                        }
                        self.record(
                            stage,
                            &loc,
                            if rule.action == Act::Call {
                                "call"
                            } else {
                                "jump"
                            },
                        );
                        chain = rule.target.expect("checked target");
                        position = 0;
                        if !p.rules.iter().any(|r| r.chain == chain) {
                            return self.end(ResultKind::Open, &loc, "Unresolved rule chain");
                        }
                    }
                    Act::Permit => {
                        self.record(stage, &loc, "permit this stage");
                        self.win(hook, class, Some(p), Some(rule), Act::Permit, false);
                        if class == Class::Guest {
                            return self.end(
                                ResultKind::Permit,
                                &rule.id,
                                "Required guest deny did not apply",
                            );
                        }
                        return Passed::Yes;
                    }
                    Act::Deny => {
                        self.record(stage, &loc, "deny");
                        self.win(hook, class, Some(p), Some(rule), Act::Deny, false);
                        return self.end(
                            ResultKind::Deny,
                            &rule.id,
                            if class == Class::Guest && rule.id == self.facts.card.guest_rule {
                                "Guest stopped by the required rule before route lookup"
                            } else if class == Class::Guest {
                                "A different rule denied the guest"
                            } else {
                                "Terminated by first applicable deny"
                            },
                        );
                    }
                }
            }
        }
        let open = matches!(tail, Tail::Missing | Tail::OneAction);
        let key = tail_key(hook, class, tail);
        let accept = match tail {
            Tail::Permit => true,
            Tail::Deny => false,
            _ => self.choices[&key],
        };
        if open && class == Class::Guest && !accept {
            self.record(
                stage,
                &key,
                "denied in this interpretation, control identity unknown",
            );
            self.win(hook, class, p, None, Act::Deny, true);
            return self.end(
                ResultKind::Open,
                &self.facts.card.guest_rule,
                "The named deny is not established",
            );
        }
        let id = if open { key.as_str() } else { "default" };
        self.record(
            stage,
            id,
            if accept {
                "permit at boundary"
            } else {
                "deny at boundary"
            },
        );
        self.win(
            hook,
            class,
            p,
            None,
            if accept { Act::Permit } else { Act::Deny },
            open,
        );
        if !accept {
            return self.end(ResultKind::Deny, id, "Default or admitted policy decision");
        }
        if class == Class::Guest {
            return self.end(
                ResultKind::Permit,
                id,
                "Required guest deny was not witnessed",
            );
        }
        Passed::Yes
    }
}
fn simulate(facts: &Input, choices: &Choice, subject: Subject) -> Trace {
    use Subject::*;
    let s = &facts.support;
    let c = &facts.card;
    let branch = if subject == A { &c.a } else { &c.b };
    let front = if subject == Guest {
        c.guest
    } else {
        c.warehouse
    };
    let mut p = Path::new(facts, choices, subject, front);
    macro_rules! require {
        ($state:expr,$stage:expr,$ref:expr) => {
            if p.require($state, $stage, $ref) == Passed::Stop {
                return p.trace;
            }
        };
    }
    macro_rules! finish {
        ($kind:expr,$id:expr,$reason:expr) => {{
            p.end($kind, $id, $reason);
            return p.trace;
        }};
    }
    if subject == X {
        let h = c.control;
        let mut results = Vec::new();
        for phase in [Phase::SynAck, Phase::Response] {
            let mut sample = Path::new(facts, choices, subject, h);
            sample.leg("control", "toward B", phase, &c.control_id, h);
            if sample.require(s.prior_control, "Sender path", "X.ingress") == Passed::Yes
                && sample.require(s.path_x, "Resolve adjacency", "W.to-H") == Passed::Yes
                && sample.policy(Hook::ReturnEgress, Class::Control) == Passed::Yes
            {
                sample.record("Interface", &c.interface, "delivered");
                sample.end(
                    ResultKind::Permit,
                    &c.interface,
                    "A restricted packet reaches B's database-facing interface",
                );
            }
            results.push(sample.trace);
        }
        let decisive = results
            .iter()
            .find(|t| t.result == Verdict::Block)
            .or_else(|| results.iter().find(|t| t.result == Verdict::Hold))
            .unwrap_or(&results[0]);
        p.trace = decisive.clone();
        p.trace.steps.clear();
        p.trace.winners.clear();
        for t in results {
            let offset = p.trace.steps.len();
            if let Some(last) = t.steps.last() {
                p.trace.control_phases.push(PhaseEnd {
                    phase: last.phase,
                    terminal: t.terminal,
                    kind: t.kind,
                    non_delivery: t.result,
                    header: last.after,
                });
            }
            p.trace.steps.extend(t.steps);
            p.trace.winners.extend(t.winners.into_iter().map(|mut w| {
                w.step += offset;
                w
            }));
        }
        return p.trace;
    }
    if subject != Guest
        && (if subject == A {
            s.eligible_a
        } else {
            s.eligible_b
        }) == Presence::Absent
    {
        p.record(
            "Member eligibility",
            subject.name(),
            "required branch unavailable",
        );
        finish!(
            ResultKind::NotSelected,
            subject.name(),
            "A mandatory target is absent from the selector"
        );
    }
    let class = if subject == Guest {
        Class::Guest
    } else {
        Class::Warehouse
    };
    p.record("Bind ingress", "W.client-in", "fresh IPv4 TCP");
    if p.policy(Hook::Ingress, class) == Passed::Stop {
        return p.trace;
    }
    if subject == Guest {
        // Reachability elsewhere cannot substitute for the named control.
        finish!(
            ResultKind::Permit,
            &c.guest_rule,
            "The required ingress deny did not run"
        )
    }
    require!(s.dnat, "Translation evidence", "edge.dnat");
    let inside = c.translated;
    let owner = format!("{}/{}", s.owner, s.session_generation);
    p.epoch = owner.clone();
    p.push("Destination translation", "edge.dnat", "new state", inside);
    require!(s.listener, "Route to listener", "proxy.frontend");
    p.record("Full proxy", &c.listener_id, "frontend terminated");
    p.leg(
        "frontend",
        "reverse",
        Phase::SynAck,
        &owner,
        inside.reverse(),
    );
    require!(s.reverse_binding, "Return state", "edge.session");
    if s.owner != s.reverse_peer || s.session_generation != s.reverse_generation {
        p.record("Reverse binding", "edge.session", "wrong owner or epoch");
        finish!(
            ResultKind::Stop,
            "edge.session",
            "Reverse path has no matching session state"
        )
    }
    p.push(
        "Reverse translation",
        "edge.dnat.inverse",
        "same binding",
        front.reverse(),
    );
    p.leg("frontend", "forward", Phase::Ack, &owner, front);
    if p.policy(Hook::Ingress, class) == Passed::Stop {
        return p.trace;
    }
    p.push(
        "Complete TCP handshake",
        "edge.session",
        "established",
        inside,
    );
    p.leg("frontend", "forward", Phase::Request, &owner, front);
    if p.policy(Hook::Ingress, class) == Passed::Stop {
        return p.trace;
    }
    p.push(
        "Continue translation",
        "edge.session",
        "same binding",
        inside,
    );
    p.record("Client request", &c.listener_id, "accepted");
    p.trace.listener_receipt = Some(true);
    let name = subject.name();
    let available = if subject == A {
        s.eligible_a
    } else {
        s.eligible_b
    };
    require!(available, "Member eligibility", name);
    if subject == B && c.b.member != s.actual_b {
        p.record(
            "Identity",
            "B.incarnation",
            "socket and selected member disagree",
        );
        finish!(
            ResultKind::Conflict,
            "B.incarnation",
            "The socket identity and selected incarnation conflict"
        )
    }
    if subject == B && s.actual_b != s.reviewed_b {
        p.record("Identity", "B.incarnation", "target replaced");
        finish!(
            ResultKind::Open,
            "B.incarnation",
            "The reviewed and selected incarnations differ"
        )
    }
    let back = branch.upstream;
    let upstream = format!("upstream-{name}-1");
    p.leg("upstream", "forward", Phase::Syn, &upstream, back);
    require!(
        if subject == A { s.path_a } else { s.path_b },
        "Proxy adjacency",
        name
    );
    p.leg(
        "upstream",
        "reverse",
        Phase::SynAck,
        &upstream,
        back.reverse(),
    );
    p.record("Proxy return", "backend.syn-ack", "same generation");
    p.leg("upstream", "forward", Phase::Ack, &upstream, back);
    p.record("Proxy handshake", name, "established");
    p.phase = Phase::Request;
    p.record("Send request", &branch.member, "prescribed branch");
    p.trace.dispatch = Some(true);
    let transport = branch.transport(name, s);
    let early = transport.early_data;
    let ordinary =
        transport.retry == Presence::Absent && transport.alternate_path == Presence::Absent;
    let conn = format!("{}/{}", transport.connection, transport.generation);
    p.trace.transport = Some(transport);
    let query = branch.database;
    p.leg("database", "forward", Phase::Syn, &conn, query);
    p.record("Database route", "DB.interface", "TCP synchronization");
    if early {
        p.record(
            "Early data",
            "TCP.assumption",
            "request bytes may precede establishment",
        )
    }
    p.leg("database", "reverse", Phase::SynAck, &conn, query.reverse());
    if subject == B {
        p.record("Independent reply path", "W.db-egress", "toward B");
        if p.policy(Hook::ReturnEgress, Class::Database) == Passed::Stop {
            if p.trace.kind == ResultKind::Deny {
                p.trace.database_established = Some(false);
                p.trace.database_syn_ack = Some(false);
                if !early {
                    p.trace.application_sent = Some(false);
                    p.trace.application_receipt = Some(false);
                }
                p.trace.reason = if early {
                    "Fresh handshake denied. Early request receipt remains unknown."
                } else {
                    "Fresh SYN-ACK denied before a database request could be sent."
                }
                .into();
                if !ordinary {
                    p.record(
                        "Retry or fallback",
                        "DB.retry",
                        "No closed retry or fallback evidence",
                    );
                    p.trace.boundary = p.trace.steps.last().cloned();
                    p.trace.reason.push_str(
                        " The failed fresh connection does not resolve a retry or fallback.",
                    );
                    p.trace.kind = ResultKind::Open;
                    p.trace.result = Verdict::Hold;
                }
            }
            return p.trace;
        }
    } else {
        p.record("Return adjacency", "A.independent", "H is outside this leg")
    }
    p.trace.database_syn_ack = Some(true);
    p.leg("database", "forward", Phase::Ack, &conn, query);
    p.record("Complete TCP handshake", "DB.session", "established");
    p.trace.database_established = Some(true);
    p.phase = Phase::Request;
    p.record("Database request", "DB.session", "sent after establishment");
    p.trace.application_sent = Some(true);
    p.trace.application_receipt = Some(true);
    p.leg(
        "database",
        "reverse",
        Phase::Response,
        &conn,
        query.reverse(),
    );
    if subject == B && p.policy(Hook::ReturnEgress, Class::Database) == Passed::Stop {
        if p.trace.kind == ResultKind::Deny {
            p.trace.database_reply = Some(false);
            if !ordinary {
                p.record(
                    "Retry or fallback",
                    "DB.retry",
                    "No closed retry or fallback evidence",
                );
                p.trace.boundary = p.trace.steps.last().cloned();
                p.trace
                    .reason
                    .push_str(" Retry or alternate delivery remains unresolved.");
                p.trace.kind = ResultKind::Open;
                p.trace.result = Verdict::Hold;
            }
        }
        return p.trace;
    }
    let payload = branch.payload(name, s);
    let outcome = payload.complete;
    let witness = payload.profile.witness.clone();
    let reason = payload.reason.clone();
    p.record(
        if payload.fragmented {
            "Reassembly"
        } else {
            "Payload size"
        },
        &witness,
        &reason,
    );
    p.trace.payload = Some(payload);
    match outcome {
        Verdict::Hold => finish!(ResultKind::Open, &witness, &reason),
        Verdict::Block => {
            p.trace.database_reply = Some(false);
            if !ordinary {
                finish!(
                    ResultKind::Open,
                    &witness,
                    "The loss is established for this attempt. Alternate path or retry is unresolved."
                )
            }
            finish!(ResultKind::Stop, &witness, &reason)
        }
        Verdict::Clear => {}
    }
    require!(s.final_policy, "Independent egress", "egress.final");
    p.record("Database reply", &branch.member, "received in model");
    p.trace.database_reply = Some(true);
    p.leg(
        "upstream",
        "reverse",
        Phase::Response,
        &upstream,
        back.reverse(),
    );
    p.record("Backend reply", "proxy.upstream", "complete");
    p.trace.backend_reply = Some(true);
    p.leg(
        "frontend",
        "reverse",
        Phase::Response,
        &owner,
        inside.reverse(),
    );
    require!(s.return_path, "Client return path", "edge.reverse");
    p.push(
        "Reverse translation",
        "edge.dnat.inverse",
        "reply restored",
        front.reverse(),
    );
    p.record("Terminal", &c.warehouse_id, "modeled response received");
    p.end(
        ResultKind::Permit,
        &c.warehouse_id,
        "All required modeled legs complete",
    );
    p.trace
}

// One atomic logical job is one bounded subject trajectory in one
// coherent completion. Stage and branch counts are capped before work.
pub fn evaluate(
    input: &Input,
    only: Option<Subject>,
    options: crate::schedule::Options,
    stop: &AtomicBool,
) -> Result<Report> {
    let facts = input.canonical()?;
    let mut visible = facts.clone();
    visible.policies.retain(|p| {
        p.realm == Realm::W && p.learned <= facts.cutoff && p.from <= facts.at && facts.at < p.until
    });
    visible.card.variants.retain(|v| {
        visible
            .policies
            .iter()
            .any(|p| v.revision == p.revision && v.hook == p.hook)
    });
    if visible.card.unknown_prefix.as_ref().is_some_and(|q| {
        !visible
            .policies
            .iter()
            .any(|p| q.revision == p.revision && q.hook == p.hook)
    }) {
        visible.card.unknown_prefix = None;
    }
    let revision = fingerprint(&visible)?;
    let cases = alternatives(&facts)?;
    let subjects = only.map_or_else(|| Subject::ALL.to_vec(), |id| vec![id]);
    let count = subjects.len();
    let jobs = cases.len() * count;
    let configurations = cases
        .iter()
        .map(|choices| facts.resolve(choices))
        .collect::<Result<Vec<_>>>()?;
    let mut answers = crate::schedule::map(jobs, options, stop, |n| {
        let selected = &configurations[n / count];
        simulate(selected, &cases[n / count], subjects[n % count]).attribute(selected)
    })?
    .into_iter();
    let units = answers.len() as u64;
    let mut worlds = Vec::new();
    for choices in cases {
        let traces: Vec<_> = answers.by_ref().take(count).collect();
        let result = Verdict::all(
            traces
                .iter()
                .map(|t| t.result)
                .chain((traces.len() != count).then_some(Verdict::Hold)),
        );
        worlds.push(World {
            assumptions: facts.card.assign(&choices),
            choices,
            traces,
            result,
        });
    }
    let decision = Verdict::across(worlds.iter().map(|w| w.result));
    let mut next_steps = BTreeSet::new();
    let mut limits=vec!["Model only. Installation, actual receipt, business effect and owner acceptance require separate evidence.".into()];
    if units < jobs as u64 {
        limits.push(format!(
            "Incomplete canonical prefix of {units} / {jobs} trajectories. No completed replay."
        ));
        next_steps.insert("Re-evaluate the same inputs with sufficient budget.".to_string());
    }
    let mut obligations = Vec::new();
    for (index, subject) in subjects.into_iter().enumerate() {
        let mut values = vec![];
        for w in &worlds {
            values.push(w.traces.get(index).map_or(Verdict::Hold, |t| t.result))
        }
        let verdict = Verdict::across(values.iter().copied());
        if verdict != Verdict::Clear {
            next_steps.insert(match subject{
     Subject::Guest=>"Confirm the identity and precedence of the ingress guest control.",
     Subject::X=>"Confirm the complete egress policy and non-delivery at B's interface.",
     Subject::A=>"Check A's required path, eligibility and reverse translation state.",
     Subject::B=>"Check B's identity, selection, transit and database reply, including SYN-ACK.",
    }.to_owned());
        }
        let traces = worlds
            .iter()
            .filter_map(|w| w.traces.get(index))
            .collect::<Vec<_>>();
        let packet = Verdict::across(
            worlds
                .iter()
                .map(|w| w.traces.get(index).map_or(Verdict::Hold, |t| t.packet)),
        );
        let enforcement = (subject == Subject::Guest
            || facts.card.requirements.iter().any(|r| r.subject == subject))
        .then(|| {
            Verdict::across(worlds.iter().map(|w| {
                w.traces.get(index).map_or(Verdict::Hold, |t| {
                    Verdict::all(t.attribution.iter().map(|a| a.verdict))
                })
            }))
        });
        let possible_winners = traces
            .iter()
            .flat_map(|t| t.winners.iter().filter_map(|w| w.rule.clone()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let frontier = traces.iter().find_map(|t| t.boundary.clone()).or_else(|| {
            traces.first().and_then(|t| {
                t.steps
                    .iter()
                    .enumerate()
                    .find(|(n, step)| {
                        traces
                            .iter()
                            .skip(1)
                            .any(|r| r.steps.get(*n) != Some(*step))
                    })
                    .map(|(_, s)| s.clone())
            })
        });
        obligations.push(Obligation {
            packet,
            enforcement,
            possible_winners,
            frontier,
            subject,
            verdict,
            supporting_world: values.iter().position(|v| *v == Verdict::Clear),
            failing_world: values.iter().position(|v| *v == Verdict::Block),
            open_world: values.iter().position(|v| *v == Verdict::Hold),
        });
    }
    let review_identity_matches = facts.support.reviewed_b == facts.support.actual_b
        && facts.card.b.member == facts.support.actual_b;
    if !review_identity_matches {
        limits.push(
            "The current target differs from the reviewed incarnation. Re-review required.".into(),
        )
    }
    if only.is_some() {
        limits.push("This answer covers the selected subject only.".into())
    }
    let reason=match decision{
    Verdict::Clear=>"All requested properties hold in every admitted completion.",
    Verdict::Block if obligations.iter().all(|s|s.verdict!=Verdict::Block)=>"Every shared completion violates a requirement, even though the failing subject varies.",
    Verdict::Block=>"An independently required property fails in every admitted completion.",
    Verdict::Hold=>"The available evidence does not establish a single joint answer.",
 }.into();
    if next_steps.is_empty() {
        next_steps
            .insert("Check the actual installation and independently linked outcomes.".to_owned());
    }
    let remaining = (units as usize..jobs)
        .map(|n| WorkItem {
            world: n / count,
            subject: obligations[n % count].subject,
        })
        .collect();
    if let Some(q) = &visible.card.unknown_prefix {
        next_steps.insert(format!("Verify whether {} precedes every applicable terminal, then obtain the remaining rules and default for {}.",q.rule,q.revision));
    }
    for v in &visible.card.variants {
        next_steps.insert(format!(
            "Resolve {} at {} on {} using the effective order, class and action.",
            v.variable, v.original_id, v.revision
        ));
    }
    for condition in &facts.card.support_choices {
        next_steps.insert(condition.request());
    }
    if !facts.card.support_choices.is_empty() {
        limits.push("Availability in each listed interpretation is conditional. These branches are not installation observations.".into());
    }
    let coverage = facts.coverage();
    Ok(Report {
        coverage,
        card: visible.card,
        prerequisites: facts.support.clone(),
        remaining,
        revision,
        realm: Realm::W,
        profile: facts.profile,
        at: facts.at,
        cutoff: facts.cutoff,
        reviewed_b: facts.support.reviewed_b,
        actual_b: facts.support.actual_b,
        subjects: obligations,
        decision,
        supporting_world: worlds.iter().position(|w| w.result == Verdict::Clear),
        failing_world: worlds.iter().position(|w| w.result == Verdict::Block),
        open_world: worlds.iter().position(|w| w.result == Verdict::Hold),
        worlds,
        units,
        review_identity_matches,
        limits,
        reason,
        next_steps: next_steps.into_iter().collect(),
    })
}
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
pub struct Change {
    pub subject: Subject,
    pub before: Verdict,
    pub after: Verdict,
    pub first_control: Option<String>,
    pub first_stage: Option<String>,
    pub previous_step: Option<Step>,
    pub candidate_step: Option<Step>,
    pub paired_worlds: usize,
    pub selected_pair: Option<[usize; 2]>,
    pub equivalence: Verdict,
    pub dependencies: Vec<String>,
    pub same_question: bool,
}
/// Equivalence and mandatory compliance are distinct. A policy that
/// restores an earlier fault can be equivalent without being compliant.
pub fn compare(base: &Report, new: &Report) -> Result<Vec<Change>> {
    ensure!(
        base.at == new.at
            && base.cutoff == new.cutoff
            && base.profile == new.profile
            && base.realm == new.realm
            && base.card.tenant == new.card.tenant
            && base
                .subjects
                .iter()
                .map(|s| s.subject)
                .eq(new.subjects.iter().map(|s| s.subject))
            && base.remaining.is_empty()
            && new.remaining.is_empty(),
        "comparison scope changed or incomplete"
    );
    let mut changes = Vec::new();
    for item in &base.subjects {
        let after = new
            .verdict(item.subject)
            .context("missing comparison subject")?;
        let compatible =
            subject_identity(base, item.subject) == subject_identity(new, item.subject);
        let incarnation = item.subject == Subject::B && base.reviewed_b != new.actual_b;
        let mut dependencies = BTreeSet::new();
        let mut pairs = 0;
        let mut equivalent = BTreeSet::new();
        let mut divergence = None;
        for (l, left_world) in base.worlds.iter().enumerate() {
            let left = left_world
                .traces
                .iter()
                .find(|t| t.subject == item.subject)
                .context("incomplete baseline")?;
            let before = left
                .steps
                .iter()
                .filter(|s| s.decision != "no match")
                .collect::<Vec<_>>();
            for (r, right_world) in new.worlds.iter().enumerate() {
                if !compatible_pair(base, new, left_world, right_world) {
                    continue;
                }
                let right = right_world
                    .traces
                    .iter()
                    .find(|t| t.subject == item.subject)
                    .context("incomplete candidate")?;
                pairs += 1;
                let outcome = trace_equivalence(left, right);
                equivalent.insert(outcome);
                let mut after_steps = right.steps.iter().filter(|s| s.decision != "no match");
                // Inspect only the common executed prefix. No-match events
                // remain in both traces but cannot be a changed winner.
                for i in 0..=before.len() {
                    let a = before.get(i).copied();
                    let b = after_steps.next();
                    if a.is_none() && b.is_none() {
                        break;
                    }
                    if a.map(compare_step) != b.map(compare_step) {
                        let priority = (outcome != Verdict::Block, i);
                        if divergence.as_ref().is_none_or(|(p, _, _, _)| priority < *p) {
                            divergence = Some((priority, a.cloned(), b.cloned(), [l, r]));
                        }
                        break;
                    }
                }
            }
        }
        ensure!(pairs > 0, "no comparable worlds");
        for world in base.worlds.iter().chain(&new.worlds) {
            for trace in world.traces.iter().filter(|t| t.subject == item.subject) {
                for step in &trace.steps {
                    dependencies.insert(step.stage.clone());
                }
            }
        }
        let (before_step, after_step, selected_pair) = match divergence {
            Some((_, a, b, p)) => (a, b, Some(p)),
            None => (None, None, None),
        };
        let first = after_step.as_ref().or(before_step.as_ref());
        let same_question = compatible && !incarnation;
        let equivalence = if !same_question || equivalent.len() != 1 {
            Verdict::Hold
        } else {
            *equivalent.first().unwrap()
        };
        let (control, stage) = if incarnation {
            (
                Some("B.incarnation".into()),
                Some("Reviewed target changed".into()),
            )
        } else if !compatible {
            (
                Some("query.identity".into()),
                Some("Required subject or predicate changed".into()),
            )
        } else {
            (
                first.map(|s| s.reference.clone()),
                first.map(|s| s.stage.clone()),
            )
        };
        changes.push(Change {
            subject: item.subject,
            before: item.verdict,
            after: if same_question { after } else { Verdict::Hold },
            first_control: control,
            first_stage: stage,
            previous_step: before_step,
            candidate_step: after_step,
            paired_worlds: pairs,
            selected_pair,
            equivalence,
            dependencies: dependencies.into_iter().collect(),
            same_question,
        });
    }
    Ok(changes)
}
/// First conjoin all mandatory properties in each compatible pair.
/// Quantifying separately per property would lose disjoint failures.
pub fn joint_equivalence(base: &Report, new: &Report, changes: &[Change]) -> Verdict {
    if !base.remaining.is_empty() || !new.remaining.is_empty() || changes.is_empty() {
        return Verdict::Hold;
    }
    Verdict::across(base.worlds.iter().flat_map(|l| {
        new.worlds
            .iter()
            .filter(move |r| compatible_pair(base, new, l, r))
            .map(move |r| {
                Verdict::all(changes.iter().map(|c| {
                    if !c.same_question {
                        return Verdict::Hold;
                    }
                    let a = l.traces.iter().find(|t| t.subject == c.subject);
                    let b = r.traces.iter().find(|t| t.subject == c.subject);
                    match (a, b) {
                        (Some(x), Some(y)) => trace_equivalence(x, y),
                        _ => Verdict::Hold,
                    }
                }))
            })
    }))
}
fn compatible_pair(base: &Report, new: &Report, a: &World, b: &World) -> bool {
    a.choices.iter().all(|(key, v)| {
        // A tail without a common installed record is independent. Names
        // like 'Database' identify a traffic class, not a shared policy.
        if let Some(hook) = if key.starts_with("Ingress/") {
            Some(Hook::Ingress)
        } else if key.starts_with("ReturnEgress/") {
            Some(Hook::ReturnEgress)
        } else {
            None
        } {
            let l = base.coverage.iter().find(|p| p.hook == hook);
            let r = new.coverage.iter().find(|p| p.hook == hook);
            if l != r || l.is_none_or(|c| c.revisions.len() != 1) {
                return true;
            }
        }
        b.choices.get(key).is_none_or(|other| v == other)
    })
}
fn trace_equivalence(a: &Trace, b: &Trace) -> Verdict {
    let same = |x: Verdict, y: Verdict| {
        if x == Verdict::Hold || y == Verdict::Hold {
            Verdict::Hold
        } else if x == y {
            Verdict::Clear
        } else {
            Verdict::Block
        }
    };
    if a.attribution.len() != b.attribution.len() {
        return Verdict::Hold;
    }
    Verdict::all(std::iter::once(same(a.packet, b.packet)).chain(
        a.attribution.iter().zip(&b.attribution).map(|(x, y)| {
            if x.requirement == y.requirement {
                same(x.verdict, y.verdict)
            } else {
                Verdict::Hold
            }
        }),
    ))
}
fn subject_identity(model: &Report, subject: Subject) -> String {
    let c = &model.card;
    let requirements = c
        .requirements
        .iter()
        .filter(|r| r.subject == subject)
        .collect::<Vec<_>>();
    let id = match subject {
        Subject::Guest => (&c.guest_id, c.guest, &c.guest_rule, None),
        Subject::X => (&c.control_id, c.control, &c.interface, None),
        Subject::A | Subject::B => {
            let member = if subject == Subject::A { &c.a } else { &c.b };
            (
                &c.warehouse_id,
                c.warehouse,
                &c.listener_id,
                Some((&member.member, member.database)),
            )
        }
    };
    format!("{id:?}:{requirements:?}")
}
fn compare_step(step: &Step) -> (&str, &str, &str, Header, Header, Phase, &str, &str, &str) {
    let control = if step.decision == "attached" {
        "attached"
    } else {
        step.reference
            .split_once(" · ")
            .map_or(step.reference.as_str(), |(_, s)| s)
    };
    (
        &step.stage,
        control,
        &step.decision,
        step.before,
        step.after,
        step.phase,
        &step.epoch,
        &step.direction,
        &step.leg,
    )
}

fn rule(id: &str, n: u16, pattern: Pattern, action: Act) -> Rule {
    Rule {
        id: id.into(),
        chain: 0,
        order: n,
        pattern,
        action,
        target: None,
        phase: None,
        uncertain_match: None,
    }
}
fn policy(realm: Realm, hook: Hook, rev: &str, rules: Vec<Rule>) -> Policy {
    let (d, i) = placement(hook);
    Policy {
        realm,
        hook,
        device: d.into(),
        interface: i.into(),
        revision: rev.into(),
        from: 36000,
        until: 86400,
        learned: 36000,
        rules,
        tail: Tail::Deny,
    }
}
/// Original synthetic input records only. The resolver does not know
/// the example name. Z deliberately supplies a different complete policy.
pub fn example(name: &str, profile: Profile) -> Result<Input> {
    use Act::*;
    use Pattern::*;
    use Presence::*;
    if let Some(parent) = exercises::base(name) {
        let mut seed = example(parent, profile)?;
        exercises::adjust(&mut seed, name)?;
        return Ok(seed);
    }
    let mut g = policy(
        Realm::W,
        Hook::Ingress,
        "edge-17",
        vec![
            rule("G", 10, Guest, Deny),
            rule("W-allow", 20, Warehouse, Permit),
        ],
    );
    let mut h = policy(
        Realm::W,
        Hook::ReturnEgress,
        "h-1",
        vec![
            rule("H-D", 10, Database, Deny),
            rule("H-X", 20, Control, Deny),
        ],
    );
    let other = policy(
        Realm::Z,
        Hook::ReturnEgress,
        "z-unrelated",
        vec![rule("Z-allow", 1, Returns, Permit)],
    );
    let mut s = Support {
        dnat: Known,
        reverse_binding: Known,
        owner: "P".into(),
        reverse_peer: "P".into(),
        session_generation: 7,
        reverse_generation: 7,
        listener: Known,
        path_a: Known,
        path_b: Known,
        path_x: Known,
        eligible_a: Known,
        eligible_b: Known,
        monitored_a: true,
        monitored_b: true,
        guest_route: Known,
        final_policy: Known,
        prior_control: Known,
        return_path: Known,
        effective_mtu: 1500,
        response_bytes: 440,
        fragments: Fragments::Unsupported,
        early_data: false,
        reviewed_b: "B-2".into(),
        actual_b: "B-2".into(),
    };
    ensure!(CASES.contains(&name), "unknown flow exercise");
    if matches!(
        name,
        "narrow"
            | "broad"
            | "bypass"
            | "opaque"
            | "opaque-same"
            | "translation-gap"
            | "shared-gap"
            | "replacement"
            | "state-lost"
            | "unready"
            | "missing-fragment"
            | "fragment-loss"
            | "unknown-peer"
            | "wrong-attachment"
            | "allow-then-deny"
            | "narrow-first"
            | "broad-first"
            | "late"
            | "log-return"
            | "egress-stop"
            | "guest-route"
            | "missing-g"
            | "prior-deny"
            | "loop"
    ) {
        h.revision = "h-2".into();
        if profile == Profile::Incident {
            h.rules.clear();
            h.rules.push(rule("H-X", 20, Control, Deny));
        }
        let broad = matches!(
            name,
            "broad" | "broad-first" | "translation-gap" | "shared-gap"
        );
        h.rules.push(rule(
            if broad { "H-broad" } else { "H-narrow" },
            5,
            if broad { Returns } else { Database },
            Permit,
        ));
    }
    let mut include_h = true;
    let mut additional = vec![];
    match name {
        "withheld" => include_h = false,
        "unconditional" => {
            h.rules.clear();
            h.tail = Tail::OneAction;
        }
        "narrow-first" | "broad-first" => {
            h.rules.retain(|r| r.order == 5);
            h.tail = Tail::Missing;
        }
        "late" => h.learned = 36901,
        "wrong-attachment" => h.interface = "unverified".into(),
        "opaque" | "opaque-same" => {
            let mut r = rule(
                "H-earlier",
                1,
                Database,
                if name == "opaque-same" { Permit } else { Deny },
            );
            r.uncertain_match = Some("earlier".into());
            h.rules.push(r);
        }
        "conflict" => additional.push(policy(
            Realm::W,
            Hook::ReturnEgress,
            "h-other",
            vec![rule("other", 1, Returns, Permit)],
        )),
        "state-lost" => s.reverse_peer = "Q".into(),
        "unknown-peer" => s.reverse_binding = Unknown,
        "missing-fragment" | "fragment-loss" => {
            s.response_bytes = 1700;
            if name == "fragment-loss" {
                s.fragments = Fragments::Loss;
            }
        }
        "bypass" => s.eligible_b = Absent,
        "unready" => s.path_b = Unknown,
        "translation-gap" => s.dnat = Unknown,
        "shared-gap" => {
            s.dnat = Unknown;
            s.prior_control = Unknown;
        }
        "early-data" => s.early_data = true,
        "replacement" => s.actual_b = "B-3".into(),
        "guest-route" => s.guest_route = Absent,
        "missing-g" => g.rules.retain(|r| r.id != "G"),
        "swapped" => {
            h.rules.push(rule("H-late", 35, Database, Permit));
        }
        "allow-then-deny" | "egress-stop" => s.final_policy = Absent,
        "prior-deny" => h.rules.push(rule("H-first-deny", 1, Database, Deny)),
        "log-return" | "loop" => {
            let mut call = rule("H-child", 1, Database, Call);
            call.target = Some(1);
            let mut r = rule("H-log", 1, Database, Log);
            r.chain = 1;
            let mut end = rule("H-return", 2, Database, Return);
            end.chain = 1;
            if name == "loop" {
                end.action = Jump;
                end.target = Some(1);
            }
            h.rules.retain(|r| r.id != "H-narrow");
            h.rules.extend([call, r, end]);
        }
        _ => {}
    }
    let mut policies = vec![g, other];
    if include_h {
        policies.push(h)
    }
    policies.append(&mut additional);
    let mut card = Card::default();
    card.b.member.clone_from(&s.actual_b);
    Ok(Input {
        profile,
        at: 36600,
        cutoff: 36900,
        policies,
        support: s,
        card,
    })
}
