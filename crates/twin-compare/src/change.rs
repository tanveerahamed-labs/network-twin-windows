//! Deterministic proposal review. Nothing here authorizes installation.
//! The reviewed identity includes the effective policy and every required
//! component, including full selector evidence, and excludes operator votes.
use crate::{
    Finding, Verdict, cohorts, fingerprint, inventory, physical, resources, transition, valid_id,
    waves,
};
use Verdict::{Block, Clear, Hold};
use anyhow::{Context, Result, ensure};
use flow::Subject;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicBool;
use twin_explain::{flow, schedule, worlds};

pub mod coverage;

pub const CASES: &[&str] = &[
    "baseline",
    "broad",
    "translation-gap",
    "shared-gap",
    "narrow-first",
    "lost-member",
    "stale-approval",
    "same-text-new-generation",
    "rewritten",
    "review-expired",
    "missing-review",
    "waiver",
    "dependency-gap",
    "reservation-collision",
    "shared-deletion",
    "unconfirmed-mapping",
    "wrong-terminal",
    "known-incident",
    "reviewed-checks",
    "full-plan",
    "full-swap",
    "full-transient",
    "full-dependency",
    "full-replacement",
];
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Goal {
    Repair,
    Equivalence,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ContextKey {
    pub tenant: String,
    pub environment: String,
    pub purpose: String,
    pub branch: String,
    pub generation: u64,
    pub parent: String,
    pub owner: String,
    pub controller: String,
    pub installed: String,
    pub intent: String,
    pub intent_until: u64,
    pub model: String,
    pub policy: String,
    pub reviewers: Vec<String>,
    pub quorum: usize,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub subject: Subject,
    pub required: String,
    pub actual: String,
    pub render: String,
    pub inherited: Vec<String>,
    pub precedence_known: bool,
    pub source: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Correspondence {
    pub subject: Subject,
    pub ingress: bool,
    pub ports: bool,
    pub zones: bool,
    pub routing_domain: bool,
    pub translation: bool,
    pub service: bool,
    pub enforcement: bool,
    pub evidence: String,
}
impl Correspondence {
    fn complete(&self) -> bool {
        self.ingress
            && self.ports
            && self.zones
            && self.routing_domain
            && self.translation
            && self.service
            && self.enforcement
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    pub id: String,
    pub issuer: String,
    pub revision: String,
    pub valid_from: u64,
    pub valid_until: u64,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Read {
    pub dependency: String,
    pub issuer: String,
    pub revision: String,
    pub at: u64,
    pub known: u64,
    pub expires: u64,
    pub evidence: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reservation {
    pub id: String,
    pub resource: String,
    pub owner: String,
    pub from: u64,
    pub until: u64,
    pub units: u32,
    pub capacity: u32,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "area",
    content = "input",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Check {
    Cohorts(Box<cohorts::Input>),
    Inventory(Box<inventory::Input>),
    Resources(Box<resources::Input>),
    Physical(Box<physical::Input>),
    Transition(Box<transition::Input>),
    Strategy(Box<worlds::Input>),
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub context: ContextKey,
    /// UTC second at tick zero, only for relating a required cohort question
    /// to this change's review clock. Zero means the same time coordinates.
    #[serde(default, skip_serializing_if = "zero_epoch")]
    pub cohort_epoch_utc: u64,
    pub goal: Goal,
    pub baseline: flow::Input,
    pub proposed: flow::Input,
    pub targets: Vec<Target>,
    pub correspondence: Vec<Correspondence>,
    pub dependencies: Vec<Dependency>,
    pub reservations: Vec<Reservation>,
    pub steps: Vec<String>,
    pub checkpoints: Vec<String>,
    pub stop_rule: String,
    pub compensation: String,
    pub recovery_evidence: Vec<String>,
    pub checks: Vec<Check>,
    pub observation_plan: waves::Forecast,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Approve,
    Reject,
    Waive,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub id: String,
    pub reviewer: String,
    pub policy: String,
    pub purpose: String,
    pub record: String,
    pub action: Action,
    pub at: u64,
    pub until: u64,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Current {
    pub parent: String,
    pub generation: u64,
    pub policy: String,
    pub controller: String,
    pub installed: String,
    pub intent: String,
    pub now_from: u64,
    pub now_through: u64,
    pub reads: Vec<Read>,
    pub revoked: Vec<String>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub plan: Plan,
    pub current: Current,
    pub decisions: Vec<Decision>,
    /// Absent on v1 reviews. An explicit (possibly empty) set is part of
    /// the v2 approval scope. Reading an old document never upgrades it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "coverage::read_sites"
    )]
    pub covered_sites: Option<Vec<String>>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Component {
    pub area: String,
    pub decision: Verdict,
    pub digest: String,
    pub findings: Vec<Finding>,
    /// Keep a checkpoint-only decision distinguishable from an interval guarantee.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_scope: Option<TransitionScope>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TransitionScope {
    pub requirement: transition::Requirement,
    pub checkpoints: Verdict,
    pub continuous: Verdict,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    pub subject: Subject,
    pub requested: String,
    pub selected: String,
    pub render: String,
    pub supported: bool,
    pub before: Verdict,
    pub after: Verdict,
    pub equivalence: Verdict,
    pub first_control: Option<String>,
    pub first_stage: Option<String>,
    pub previous: Option<flow::Step>,
    pub proposed: Option<flow::Step>,
    pub dependencies: Vec<String>,
    pub evidence: Vec<String>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub decision: Verdict,
    pub findings: Vec<Finding>,
    pub context: ContextKey,
    pub goal: Goal,
    pub baseline: String,
    pub candidate: String,
    pub deltas: Vec<Delta>,
    pub checks: Vec<Component>,
    pub repair: Verdict,
    pub equivalence: Verdict,
    pub technical: Verdict,
    pub dependencies: Verdict,
    pub record: String,
    /// The declared scope of this record. Approval is evaluated separately.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "coverage::read_sites"
    )]
    pub covered_sites: Option<Vec<String>>,
    pub current: Verdict,
    pub approval: Verdict,
    pub counted_votes: Vec<Decision>,
    /// Exclusive upper bound on applying the current approval to a new action.
    pub eligible_until: Option<u64>,
    /// Step-specific upper bounds prevent an earlier deadline for one
    /// participant from canceling another participant's authorized window.
    pub issue_before: BTreeMap<String, u64>,
    pub approvals: Vec<String>,
    pub stale: Vec<String>,
    pub rejected: Vec<String>,
    pub waivers: Vec<String>,
    pub observation_plan: waves::Forecast,
    pub order: Vec<String>,
    pub checkpoint_order: Vec<String>,
    pub subject_roots: Vec<String>,
    pub protected_subjects: Vec<waves::Subject>,
    pub reviewed_at: u64,
    pub release_authorized: bool,
    pub installation_observed: bool,
    pub recovery: Verdict,
}
fn zero_epoch(t: &u64) -> bool {
    *t == 0
}
fn id_list(ids: &[String], limit: usize, required: bool) -> bool {
    ids.len() <= limit
        && (!required || !ids.is_empty())
        && ids.iter().all(|s| valid_id(s))
        && ids.iter().collect::<BTreeSet<_>>().len() == ids.len()
}
fn canonical(p: &Plan) -> Result<Plan> {
    let c = &p.context;
    ensure!(
        [
            &c.tenant,
            &c.environment,
            &c.purpose,
            &c.branch,
            &c.parent,
            &c.owner,
            &c.controller,
            &c.installed,
            &c.intent,
            &c.model,
            &c.policy,
            &p.stop_rule,
            &p.compensation
        ]
        .into_iter()
        .all(|s| valid_id(s))
            && c.generation > 0
            && c.quorum > 0
            && c.quorum <= c.reviewers.len()
            && id_list(&c.reviewers, 32, true),
        "review identity or quorum"
    );
    ensure!(
        p.baseline.card.tenant == c.tenant && p.proposed.card.tenant == c.tenant,
        "tenant outside proposal"
    );
    ensure!(
        id_list(&p.steps, 32, true)
            && id_list(&p.checkpoints, 64, true)
            && id_list(&p.recovery_evidence, 32, true),
        "incomplete procedure"
    );
    ensure!(
        p.targets.len() == 4
            && p.correspondence.len() <= 4
            && p.dependencies.len() <= 64
            && !p.dependencies.is_empty()
            && p.reservations.len() <= 256
            && p.checks.len() <= 6,
        "plan bounds"
    );
    let mut x = p.clone();
    x.context.reviewers.sort();
    x.targets.sort_by_key(|t| t.subject);
    for (t, expected) in x.targets.iter().zip(Subject::ALL) {
        ensure!(
            t.subject == expected
                && [&t.required, &t.actual, &t.render, &t.source]
                    .into_iter()
                    .all(|s| valid_id(s))
                && id_list(&t.inherited, 32, false),
            "target identity or precedence"
        );
    }
    x.correspondence.sort_by_key(|m| m.subject);
    ensure!(
        !x.correspondence
            .windows(2)
            .any(|w| w[0].subject == w[1].subject)
            && x.correspondence.iter().all(|m| valid_id(&m.evidence)),
        "correspondence identity"
    );
    x.dependencies.sort_by(|a, b| a.id.cmp(&b.id));
    ensure!(
        !x.dependencies.windows(2).any(|w| w[0].id == w[1].id)
            && x.dependencies.iter().all(|d| d.valid_from < d.valid_until
                && [&d.id, &d.issuer, &d.revision]
                    .into_iter()
                    .all(|s| valid_id(s))),
        "dependency scope"
    );
    x.reservations.sort_by(|a, b| a.id.cmp(&b.id));
    ensure!(
        !x.reservations.windows(2).any(|w| w[0].id == w[1].id)
            && x.reservations.iter().all(|r| r.from < r.until
                && r.units > 0
                && [&r.id, &r.resource, &r.owner]
                    .into_iter()
                    .all(|s| valid_id(s))),
        "reservation identity"
    );
    x.baseline = x.baseline.canonical()?;
    x.proposed = x.proposed.canonical()?;
    for test in &mut x.checks {
        match test {
            Check::Physical(i) => {
                // A socket census is a set keyed by stable socket ID. Physical
                // validation rejects duplicate IDs and resolves every reference
                // by binding, never by the supplier's list position. Keep every
                // value and all ordered traces. The archive still pins the
                // original input bytes separately.
                i.sockets.sort_by(|a, b| a.id.cmp(&b.id));
            }
            Check::Cohorts(i) => {
                ensure!(
                    i.question.owner == c.owner
                        && i.question
                            .scope
                            .as_ref()
                            .is_some_and(|s| s.tenant == c.tenant)
                        && i.permitted.iter().all(|s| s.tenant == c.tenant),
                    "cohort outside reviewed ownership"
                );
            }
            Check::Inventory(i) => ensure!(
                i.asset.tenant == c.tenant && i.asset.environment == c.environment,
                "asset outside review"
            ),
            _ => {}
        }
    }
    x.checks.sort_by_key(Check::name);
    ensure!(
        !x.checks.windows(2).any(|v| v[0].name() == v[1].name()),
        "repeated scope"
    );
    x.observation_plan = workflow(&x)?;
    Ok(x)
}
impl Check {
    fn name(&self) -> &'static str {
        match self {
            Self::Cohorts(_) => "Cohorts",
            Self::Inventory(_) => "Inventory",
            Self::Resources(_) => "Resources",
            Self::Transition(_) => "Transition",
            Self::Strategy(_) => "Strategy",
            Self::Physical(_) => "Physical",
        }
    }
    fn evaluate(&self, goal: Goal) -> Result<Component> {
        macro_rules! assess {
            ($expr:expr) => {{
                let r = $expr?;
                Component {
                    area: self.name().into(),
                    decision: r.decision,
                    digest: fingerprint(&r)?,
                    findings: r.findings,
                    transition_scope: None,
                }
            }};
        }
        Ok(match self {
            Self::Cohorts(i) if goal == Goal::Equivalence => {
                assess!(cohorts::evaluate_equivalence(i))
            }
            Self::Cohorts(i) => assess!(cohorts::evaluate(i)),
            Self::Inventory(i) => assess!(inventory::evaluate(i)),
            Self::Resources(i) => assess!(resources::evaluate(i)),
            Self::Physical(i) => assess!(physical::evaluate(i)),
            Self::Transition(i) => {
                let t = transition::evaluate(i)?;
                Component {
                    area: self.name().into(),
                    decision: t.decision,
                    digest: fingerprint(&t)?,
                    transition_scope: Some(TransitionScope {
                        requirement: t.requirement,
                        checkpoints: t.checkpoints,
                        continuous: t.continuous,
                    }),
                    findings: t.findings,
                }
            }
            Self::Strategy(i) => {
                let r = worlds::evaluate(i)?;
                // A successful fixed action, possible outcome or family of
                // per-state choices is a different question. Do not convert it
                // into a proof about one policy across indistinguishable worlds.
                let eligible = i.mode == worlds::Mode::Strategy;
                let v = if eligible {
                    r.decision.context("missing strategy decision")?
                } else {
                    Hold
                };
                let digest = fingerprint(&r)?;
                Component {
                    area: self.name().into(),
                    decision: v,
                    digest: digest.clone(),
                    transition_scope: None,
                    findings: vec![Finding::new(
                        "strategy",
                        "chooser",
                        "Observation before choice",
                        v,
                        if eligible {
                            r.reason.clone()
                        } else {
                            format!(
                                "The supplied {:?} assessment cannot establish a shared decision strategy.",
                                i.mode
                            )
                        },
                        vec![digest],
                        if eligible {
                            r.reads.first().cloned().unwrap_or_default()
                        } else {
                            "Submit a strategy question using only signals available to the chooser.".into()
                        },
                    )],
                }
            }
        })
    }
}
fn reservations(list: &[Reservation]) -> Vec<Finding> {
    let mut pools = BTreeMap::<&str, Vec<&Reservation>>::new();
    for r in list {
        pools.entry(&r.resource).or_default().push(r)
    }
    let mut out = Vec::new();
    for (pool, claims) in pools {
        // Capacity declarations are local to their half-open intervals.
        let ticks = claims
            .iter()
            .flat_map(|c| [c.from, c.until])
            .collect::<BTreeSet<_>>();
        let mut rows = Vec::new();
        for when in ticks {
            let active = claims
                .iter()
                .filter(|c| c.from <= when && when < c.until)
                .collect::<Vec<_>>();
            if active.is_empty() {
                continue;
            }
            let peak = active.iter().map(|r| u64::from(r.units)).sum::<u64>();
            let caps = active.iter().map(|c| c.capacity).collect::<BTreeSet<_>>();
            let status = if peak > u64::from(*caps.last().unwrap()) {
                Block
            } else if caps.len() > 1 {
                Hold
            } else {
                Clear
            };
            rows.push((status, peak, when, caps));
        }
        let status = Verdict::all(rows.iter().map(|r| r.0));
        let (_, peak, when, caps) = rows
            .into_iter()
            .filter(|r| r.0 == status)
            .max_by_key(|r| r.1)
            .unwrap();
        out.push(Finding::new(
            format!("reservation-{pool}"),
            pool,
            "Concurrent claims",
            status,
            format!("{peak} units at tick {when}. Declared limits {caps:?}."),
            claims
                .iter()
                .filter(|r| r.from <= when && when < r.until)
                .map(|r| r.id.clone())
                .collect(),
            if status == Clear {
                ""
            } else {
                "Reconcile the shared limit and reserve disjoint capacity."
            },
        ));
    }
    out
}
/// Reconstruct only the dependency knowledge available during this closed
/// interval. A later matching read cannot fill an earlier missing interval.
/// Visit receipt boundaries instead of iterating through every clock tick.
struct Validity {
    decision: Verdict,
    evidence: BTreeSet<String>,
    until: u64,
}
fn span(d: &Dependency, a: &Current, start: u64) -> Validity {
    let mut by_cut = BTreeMap::<u64, Vec<&Read>>::new();
    by_cut.entry(start).or_default();
    for r in &a.reads {
        if r.dependency == d.id
            && r.issuer == d.issuer
            && r.known <= a.now_through
            && (d.valid_from..d.valid_until).contains(&r.at)
        {
            by_cut.entry(r.known.max(start)).or_default().push(r);
        }
    }
    let mut result = Validity {
        decision: if start < d.valid_from || a.now_through >= d.valid_until {
            Hold
        } else {
            Clear
        },
        evidence: BTreeSet::new(),
        until: d.valid_until,
    };
    let mut visible: Vec<&Read> = vec![];
    let mut cuts = by_cut.into_iter().peekable();
    while let Some((cut, rows)) = cuts.next() {
        for r in rows {
            if visible.first().is_some_and(|v| v.at > r.at) {
                continue;
            }
            if visible.first().is_some_and(|v| v.at < r.at) {
                visible.clear();
            }
            visible.push(r);
        }
        let through = cuts.peek().map_or(a.now_through, |(next, _)| next - 1);
        result
            .evidence
            .extend(visible.iter().map(|r| r.evidence.clone()));
        result.until = visible
            .iter()
            .map(|r| r.expires)
            .min()
            .unwrap_or(cut)
            .min(d.valid_until);
        let verdict = match visible.first() {
            None => Hold,
            Some(first)
                if visible.iter().any(|r| r.revision != first.revision) || result.until <= cut =>
            {
                Hold
            }
            Some(first) if first.revision != d.revision => Block,
            Some(_) if result.until <= through => Hold,
            Some(_) => Clear,
        };
        result.decision = Verdict::all([result.decision, verdict]);
    }
    result
}
fn prerequisites(p: &Plan, a: &Current) -> Result<(Vec<Finding>, u64)> {
    ensure!(
        a.now_from <= a.now_through && a.reads.len() <= 512 && id_list(&a.revoked, 64, false),
        "invalid current context"
    );
    for r in &a.reads {
        ensure!(
            r.at <= r.known
                && r.at < r.expires
                && [&r.dependency, &r.issuer, &r.revision, &r.evidence]
                    .into_iter()
                    .all(|s| valid_id(s)),
            "check the dependency observation"
        );
    }
    let mut until = p.context.intent_until;
    let mut findings = Vec::new();
    for d in &p.dependencies {
        let covered = span(d, a, a.now_from);
        until = until.min(covered.until);
        let why = match covered.decision {
            Hold => "A required interval has missing, conflicting or expired dependency evidence.",
            Block => "The authoritative revision diverges during the required interval.",
            Clear => "Current evidence matches throughout the reviewed interval.",
        };
        findings.push(Finding::new(
            format!("dependency-{}", d.id),
            &d.id,
            "Dependency",
            covered.decision,
            why,
            covered.evidence.into_iter().collect(),
            if covered.decision == Clear {
                String::new()
            } else {
                format!("Read {} from {} at the current cut.", d.id, d.issuer)
            },
        ));
    }
    Ok((findings, until))
}
/// Every reviewed wave inherits all modeled obligations. A proposed
/// subset of workload subjects cannot silently remove the protected set.
/// Original and candidate incarnations are independent when replaced.
fn protected(plan: &Plan) -> Result<Vec<waves::Subject>> {
    let mut required = Vec::new();
    for t in &plan.targets {
        let same = t.required == t.actual;
        for (name, identity, original, candidate) in [
            ("original", &t.required, true, same),
            ("candidate", &t.actual, false, true),
        ] {
            if same && !original {
                continue;
            }
            required.push(waves::Subject {
                id: format!("guard-{}-{name}", t.subject.name()),
                identity: identity.clone(),
                original,
                candidate,
                terminal: match t.subject {
                    Subject::A | Subject::B => plan.baseline.card.warehouse_id.clone(),
                    Subject::Guest => plan.baseline.card.guest_rule.clone(),
                    Subject::X => plan.baseline.card.interface.clone(),
                },
                latency_ms: 50,
                transaction: None,
            });
        }
    }
    for test in &plan.checks {
        if let Check::Cohorts(input) = test {
            let r = cohorts::evaluate(input)?;
            let mut population = BTreeMap::<cohorts::Subject, (bool, bool)>::new();
            for (cell, original) in [(r.cells.get(1), true), (r.cells.get(3), false)] {
                if let Some(cell) = cell {
                    for key in &cell.population.upper {
                        let flags = population.entry(key.clone()).or_default();
                        if original {
                            flags.0 = true;
                        } else {
                            flags.1 = true;
                        }
                    }
                }
            }
            // A pin expresses an extra obligation across both cuts. It
            // does not create selector membership or change its reported count.
            if let Some(key) = &input.question.pinned {
                population.insert(key.clone(), (true, true));
            }
            for (key, (original, candidate)) in population {
                required.push(waves::Subject {
                    id: format!("cohort-{}", &fingerprint(&key)?[..48]),
                    identity: key.incarnation,
                    original,
                    candidate,
                    terminal: input.question.service_incarnation.clone(),
                    latency_ms: 50,
                    transaction: None,
                });
            }
        }
    }
    required.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(required)
}

fn bind_population(f: &mut waves::Forecast, subjects: &[waves::Subject]) -> Result<()> {
    for step in &mut f.steps {
        ensure!(
            step.subjects.len() + subjects.len() <= 128
                && !step
                    .subjects
                    .iter()
                    .any(|s| s.id.starts_with("guard-") || s.id.starts_with("cohort-")),
            "protected subject namespace or limit"
        );
        step.subjects.extend_from_slice(subjects);
        step.subjects.sort_by(|a, b| a.id.cmp(&b.id));
    }
    Ok(())
}
fn workflow(plan: &Plan) -> Result<waves::Forecast> {
    let mut f = plan.observation_plan.clone();
    ensure!(
        f.preflight.is_empty()
            && !f.steps.is_empty()
            && f.steps.len() <= 32
            && valid_id(&f.revision),
        "forecast is not a blank linked plan"
    );
    let mut ids = BTreeSet::new();
    for step in &f.steps {
        ensure!(
            ids.insert(&step.id)
                && step.scope.controller == plan.context.controller
                && step.scope.owner == plan.context.owner
                && step.scope.epoch == plan.context.generation,
            "step outside the reviewed owner, controller or generation"
        );
        ensure!(
            step.dependencies
                .iter()
                .all(|x| plan.steps.iter().position(|v| v == x)
                    < plan.steps.iter().position(|v| v == &step.id)
                    && plan.steps.contains(x)),
            "step order does not respect prerequisite"
        );
    }
    ensure!(ids == plan.steps.iter().collect(), "incomplete step order");
    f.canonicalize();
    Ok(f)
}
fn target_id(s: Subject, c: &flow::Input) -> &str {
    match s {
        Subject::A => &c.card.a.member,
        Subject::B => &c.card.b.member,
        Subject::Guest => &c.card.guest_id,
        Subject::X => &c.card.interface,
    }
}
fn render(p: &Plan) -> Result<(flow::Report, flow::Report, Vec<Delta>, Verdict, Verdict)> {
    let stop = AtomicBool::new(false);
    let eval = |x: &flow::Input| flow::evaluate(x, None, schedule::Options::default(), &stop);
    let a = eval(&p.baseline)?;
    let b = eval(&p.proposed)?;
    let mut changes = flow::compare(&a, &b)?;
    let mut deltas = vec![];
    for change in &mut changes {
        let s = change.subject;
        let t = p
            .targets
            .iter()
            .find(|t| t.subject == s)
            .context("missing reviewed target")?;
        let m = p.correspondence.iter().find(|v| v.subject == s);
        let identity =
            t.required == target_id(s, &p.baseline) && t.actual == target_id(s, &p.proposed);
        let mapped = t.precedence_known && m.is_some_and(Correspondence::complete);
        let mut after = change.after;
        if !identity {
            after = Hold;
        } else if t.required != t.actual {
            after = Block;
        } else if !mapped {
            after = Hold;
        }
        if !mapped || !identity || t.required != t.actual {
            change.same_question = false;
        }
        let target_diff = (!identity || t.required != t.actual || !mapped).then(|| {
            if !identity {
                "Target binding"
            } else if t.required != t.actual {
                "Terminal identity"
            } else {
                "Unconfirmed correspondence"
            }
        });
        let first_control = if target_diff.is_some() {
            Some(t.source.clone())
        } else {
            change.first_control.clone()
        };
        let first_stage = target_diff
            .map(str::to_owned)
            .or_else(|| change.first_stage.clone());
        deltas.push(Delta {
            subject: s,
            requested: t.required.clone(),
            selected: t.actual.clone(),
            render: t.render.clone(),
            supported: change.same_question,
            before: change.before,
            after,
            equivalence: if !identity {
                Hold
            } else if t.required != t.actual {
                Block
            } else if !mapped {
                Hold
            } else {
                change.equivalence
            },
            first_control,
            first_stage,
            previous: change.previous_step.clone(),
            proposed: change.candidate_step.clone(),
            dependencies: change.dependencies.clone(),
            evidence: std::iter::once(t.source.clone())
                .chain(m.map(|v| v.evidence.clone()))
                .collect(),
        });
    }
    let equivalent = if deltas.iter().any(|d| d.equivalence == Block) {
        Block
    } else {
        flow::joint_equivalence(&a, &b, &changes)
    };
    let repair = Verdict::across(b.worlds.iter().map(|w| {
        Verdict::all(deltas.iter().map(|d| {
            if d.supported {
                w.traces
                    .iter()
                    .find(|t| t.subject == d.subject)
                    .map_or(Hold, |t| t.result)
            } else {
                d.after
            }
        }))
    }));
    Ok((a, b, deltas, repair, equivalent))
}
pub fn evaluate(input: &Input) -> Result<Report> {
    let covered_sites = coverage::canonical_sites(input)?;
    let p = canonical(&input.plan)?;
    let mut observation_plan = p.observation_plan.clone();
    let c = &p.context;
    let a = &input.current;
    let (base, candidate, deltas, repair, equivalence) = render(&p)?;
    let mut findings = Vec::new();
    for d in &deltas {
        let label = d.subject.name();
        let value = if p.goal == Goal::Equivalence {
            d.equivalence
        } else {
            d.after
        };
        let mut refs = d.evidence.clone();
        if let Some(id) = &d.first_control {
            refs.push(id.clone());
        }
        let description = d
            .first_stage
            .as_deref()
            .unwrap_or("No changed effective control");
        findings.push(Finding::new(
            format!("control-{label}"),
            label,
            "Effective comparison",
            value,
            format!(
                "{description}. Original {}. Proposed {}. Same behavior {}.",
                d.before.label(),
                d.after.label(),
                d.equivalence.label()
            ),
            refs,
            if value == Clear {
                String::new()
            } else {
                format!(
                    "Check the effective {} control, its target and all required phases.",
                    label
                )
            },
        ));
    }
    let purpose = match p.goal {
        Goal::Repair => repair,
        Goal::Equivalence => equivalence,
    };
    findings.push(Finding::new(
        "joint-flow",
        "Orders",
        "Joint requirement",
        purpose,
        "All four obligations are evaluated in compatible worlds.",
        vec![base.revision.clone(), candidate.revision.clone()],
        "Inspect paired positive and negative witnesses.",
    ));
    let checks = p
        .checks
        .iter()
        .map(|check| check.evaluate(p.goal))
        .collect::<Result<Vec<_>>>()?;
    for check in &checks {
        findings.push(Finding::new(
            format!("area-{}", check.area),
            &check.area,
            "Related review",
            check.decision,
            match &check.transition_scope {
                Some(t) => format!(
                    "Required scope is {}. Checkpoints {}. Continuous protection {}.",
                    if t.requirement == transition::Requirement::Checkpoints {
                        "checkpoints only"
                    } else {
                        "continuous"
                    },
                    t.checkpoints.label(),
                    t.continuous.label()
                ),
                None => format!(
                    "{} supporting findings. The entire component is required.",
                    check.findings.len()
                ),
            },
            vec![check.digest.clone()],
            if check.decision == Clear {
                String::new()
            } else {
                format!("Inspect the {} evidence before continuing.", check.area)
            },
        ));
    }
    let mut claims = reservations(&p.reservations);
    let asset = p.checks.iter().find_map(|c| {
        if let Check::Inventory(i) = c {
            Some(i)
        } else {
            None
        }
    });
    for physical in p.checks.iter().filter_map(|c| {
        if let Check::Physical(i) = c {
            Some(i)
        } else {
            None
        }
    }) {
        for replace in &physical.replacements {
            let covered = asset.filter(|i| {
                i.asset.kind == inventory::AssetKind::Chassis
                    && i.asset.incarnation == replace.candidate
                    && i.at >= replace.valid.start
                    && i.at < replace.valid.end
            });
            let verdict = if let Some(i) = covered {
                inventory::evaluate(i)?.lifecycle.decision
            } else {
                Hold
            };
            claims.push(Finding::new(format!("candidate-{}",replace.id),&replace.candidate,"Replacement lifecycle",verdict,
                if covered.is_none(){"No exact scoped inventory cut for the proposed incarnation."}else{"Lifecycle evaluated against the exact proposed incarnation and date."},
                vec![replace.id.clone()],if verdict==Clear{""}else{"Obtain the exact manufacturer, part, release and effective advisory for this candidate."}));
        }
    }
    let technical = Verdict::all(
        std::iter::once(purpose)
            .chain(checks.iter().map(|r| r.decision))
            .chain(claims.iter().map(|r| r.verdict)),
    );
    findings.extend(claims);
    let (pending, mut evidence_until) = prerequisites(&p, a)?;
    let mut cohort_current = true;
    for item in &p.checks {
        if let Check::Cohorts(i) = item {
            let earliest = p.cohort_epoch_utc.checked_add(observation_plan.sealed_at);
            let end = cohorts::current_until(i).and_then(|t| t.checked_sub(p.cohort_epoch_utc));
            cohort_current &= earliest
                .is_some_and(|s| i.question.roots.iter().all(|r| r.utc_seconds <= s))
                && end.is_some_and(|until| a.now_through < until);
            if let Some(limit) = end {
                evidence_until = evidence_until.min(limit);
            }
        }
    }
    let dependencies = Verdict::all(pending.iter().map(|f| f.verdict));
    findings.extend(pending);
    let current = if c.generation != a.generation
        || c.parent != a.parent
        || c.policy != a.policy
        || c.controller != a.controller
        || c.installed != a.installed
        || c.intent != a.intent
    {
        Block
    } else if !cohort_current
        || a.now_through >= c.intent_until
        || a.now_from < observation_plan.sealed_at
        || observation_plan
            .steps
            .iter()
            .any(|s| s.deadline <= a.now_through)
    {
        Hold
    } else {
        Clear
    };
    findings.push(Finding::new(
        "continuity",
        &c.branch,
        "Current revision",
        current,
        format!(
            "Reviewed generation {}. Current generation {}.",
            c.generation, a.generation
        ),
        vec![c.parent.clone(), a.parent.clone()],
        if current == Clear {
            ""
        } else {
            if cohort_current {"Recheck the generation, intent, policy, installed state and remaining step deadlines."}else{"Recheck the cohort capture clock, expiry or effective rule before applying this proposal."}
        },
    ));
    let protected_subjects = protected(&p)?;
    bind_population(&mut observation_plan, &protected_subjects)?;
    let original = fingerprint(&(
        coverage::V1,
        &protected_subjects,
        &p,
        technical,
        repair,
        equivalence,
        &deltas,
        &checks,
    ))?;
    // V1 remains byte-for-byte replayable. For v2 even the empty set
    // requires fresh votes, and a stripped field invalidates those votes.
    let record = match &covered_sites {
        None => original,
        Some(sites) => fingerprint(&(coverage::V2, original, "covered_sites", sites))?,
    };
    observation_plan.preflight = record.clone();
    observation_plan.validate_for_review()?;
    let mut approvals = BTreeSet::new();
    let mut counted_votes = Vec::new();
    let mut stale = BTreeSet::new();
    let mut rejected = BTreeSet::new();
    let mut waivers = BTreeSet::new();
    ensure!(input.decisions.len() <= 64, "too many decisions");
    let mut ids = BTreeMap::new();
    for d in &input.decisions {
        ensure!(
            [&d.id, &d.reviewer, &d.record, &d.policy, &d.purpose]
                .into_iter()
                .all(|v| valid_id(v))
                && d.at < d.until,
            "decision shape"
        );
        if let Some(old) = ids.insert(&d.id, d) {
            ensure!(old == d, "inconsistent decision ID");
            continue;
        }
        // Any intervening incompatible revision permanently invalidates
        // this vote, even if a later read restores the original value.
        // Positive assent must cover the whole review. A valid rejection
        // intersecting even one tick disqualifies the requested interval.
        let in_scope = if d.action == Action::Reject {
            d.at <= a.now_through && d.until > a.now_from
        } else {
            d.at <= a.now_from && d.until > a.now_through
        };
        let drift = p.dependencies.iter().any(|need| {
            !in_scope
                || span(need, a, d.at).decision != Clear
                || a.reads.iter().any(|r| {
                    need.id == r.dependency
                        && need.issuer == r.issuer
                        && r.known <= a.now_through
                        && r.known >= d.at
                        && r.at >= need.valid_from
                        && r.at < need.valid_until
                        && r.revision != need.revision
                })
        });
        if drift
            || dependencies != Clear
            || d.record != record
            || d.policy != c.policy
            || d.purpose != c.purpose
            || d.at < observation_plan.sealed_at
            || !in_scope
            || current != Clear
            || !c.reviewers.contains(&d.reviewer)
            || a.revoked.contains(&d.reviewer)
        {
            stale.insert(d.id.clone());
            continue;
        }
        match d.action {
            Action::Approve => {
                approvals.insert(d.reviewer.clone());
                counted_votes.push(d.clone());
            }
            Action::Reject => {
                rejected.insert(d.id.clone());
            }
            Action::Waive => {
                waivers.insert(d.id.clone());
            }
        }
    }
    let approval = if !rejected.is_empty() {
        Block
    } else if approvals.len() >= c.quorum {
        Clear
    } else {
        Hold
    };
    findings.push(Finding::new(
        "approval",
        &c.owner,
        "Review eligibility",
        approval,
        format!(
            "{} of {} reviewers required. {} stale decisions and {} separate waivers.",
            approvals.len(),
            c.quorum,
            stale.len(),
            waivers.len()
        ),
        approvals
            .iter()
            .cloned()
            .chain(stale.iter().cloned())
            .chain(rejected.iter().cloned())
            .chain(waivers.iter().cloned())
            .collect(),
        if approval == Clear {
            ""
        } else {
            "Obtain current decisions for the exact rendered review."
        },
    ));
    let decision = Verdict::all([technical, current, dependencies, approval]);
    counted_votes.sort_by(|a, b| a.id.cmp(&b.id));
    // Multiple decisions from one reviewer have one vote, lasting only
    // until that reviewer's last still-valid decision expires.
    let mut ends: Vec<_> = approvals
        .iter()
        .filter_map(|reviewer| {
            counted_votes
                .iter()
                .filter(|v| &v.reviewer == reviewer)
                .map(|v| v.until)
                .max()
        })
        .collect();
    ends.sort_unstable_by(|a, b| b.cmp(a));
    let mut issue_before = BTreeMap::new();
    if decision == Clear {
        let common = ends[c.quorum - 1].min(evidence_until);
        for s in &observation_plan.steps {
            issue_before.insert(s.id.clone(), common.min(s.deadline));
        }
    }
    let eligible_until = issue_before.values().copied().min();
    Ok(Report {
        decision,
        findings,
        protected_subjects,
        reviewed_at: a.now_through,
        context: p.context,
        goal: p.goal,
        baseline: base.revision,
        candidate: candidate.revision,
        deltas,
        checks,
        repair,
        equivalence,
        technical,
        dependencies,
        record,
        covered_sites,
        current,
        approval,
        counted_votes,
        eligible_until,
        issue_before,
        approvals: approvals.into_iter().collect(),
        stale: stale.into_iter().collect(),
        rejected: rejected.into_iter().collect(),
        waivers: waivers.into_iter().collect(),
        order: p.steps,
        checkpoint_order: p.checkpoints,
        subject_roots: p.targets.iter().map(|t| t.required.clone()).collect(),
        observation_plan,
        release_authorized: false,
        installation_observed: false,
        recovery: Hold,
    })
}
/// Public synthetic fixtures are constructed here. Review never creates
/// or refreshes a decision from an input document.
pub fn example(name: &str) -> Result<Input> {
    synthetic_example(name, None)
}

fn synthetic_example(name: &str, covered_sites: Option<Vec<String>>) -> Result<Input> {
    ensure!(CASES.contains(&name), "unknown change example");
    let flow = |n| flow::example(n, flow::Profile::Card);
    let mut baseline = flow("baseline")?;
    let mut proposed = flow(match name {
        "broad" => "broad",
        "translation-gap" => "translation-gap",
        "shared-gap" => "shared-gap",
        "narrow-first" => "narrow-first",
        "lost-member" => "bypass",
        "wrong-terminal" => "replacement",
        _ => "narrow",
    })?;
    if name.starts_with("full-") {
        baseline.card.tenant = "training".into();
        proposed.card.tenant.clone_from(&baseline.card.tenant);
    }
    let targets = Subject::ALL
        .into_iter()
        .map(|s| Target {
            subject: s,
            required: target_id(s, &baseline).into(),
            actual: target_id(s, &proposed).into(),
            render: format!("render-{}", s.name()),
            inherited: vec!["shared-defaults".into(), "local-orders".into()],
            precedence_known: true,
            source: format!("install-{}", s.name()),
        })
        .collect();
    let correspondence = Subject::ALL
        .into_iter()
        .map(|s| Correspondence {
            subject: s,
            ingress: true,
            ports: true,
            zones: true,
            routing_domain: true,
            translation: !(name == "unconfirmed-mapping" && s == Subject::B),
            service: true,
            enforcement: true,
            evidence: format!("mapping-{}", s.name()),
        })
        .collect();
    let checks = if name.starts_with("full-") {
        let asset = inventory::example(if name == "full-replacement" {
            "near-model"
        } else {
            "baseline"
        })?;
        let mut hardware = physical::example(match name {
            "full-swap" => "equal-count-swap",
            "full-replacement" => "replacement-limits",
            _ => "baseline",
        })?;
        // The combined exercise reviews the *same* candidate in both ledgers.
        hardware.replacements[0]
            .candidate
            .clone_from(&asset.asset.incarnation);
        vec![
            Check::Inventory(Box::new(asset)),
            Check::Cohorts(Box::new(cohorts::example_for(
                "baseline",
                &baseline.card.tenant,
            )?)),
            Check::Physical(Box::new(hardware)),
            Check::Resources(Box::new(resources::example(
                if name == "full-dependency" {
                    "shared-deletion"
                } else {
                    "baseline"
                },
            )?)),
            Check::Transition(Box::new(transition::example(
                if name == "full-transient" {
                    "temporary-broad"
                } else {
                    "baseline"
                },
            )?)),
            Check::Strategy(Box::new(worlds::example("observed")?)),
        ]
    } else if name == "shared-deletion" {
        vec![Check::Resources(Box::new(resources::example(
            "shared-deletion",
        )?))]
    } else {
        vec![]
    };
    let context = ContextKey {
        tenant: baseline.card.tenant.clone(),
        environment: "synthetic".into(),
        purpose: "repair".into(),
        branch: "review".into(),
        generation: 7,
        parent: "review-6".into(),
        owner: "service-owner".into(),
        controller: "controller".into(),
        installed: "v1".into(),
        intent: "orders-v2".into(),
        intent_until: 180,
        model: "orders-3".into(),
        policy: "review-policy-1".into(),
        reviewers: vec!["reviewer-1".into(), "reviewer-2".into()],
        quorum: 2,
    };
    let mut observation_plan = waves::template();
    if name == "reviewed-checks" {
        observation_plan
            .steps
            .iter_mut()
            .find(|s| s.id == "pilot")
            .context("pilot missing")?
            .require_check_receipts = true;
    }
    if name == "known-incident" {
        observation_plan
            .steps
            .iter_mut()
            .find(|s| s.id == "pilot")
            .context("pilot missing")?
            .known_incident = true;
    }
    let reservations = (1..=2)
        .map(|n| Reservation {
            id: format!("claim-{n}"),
            resource: if name == "reservation-collision" {
                "uplink-1".into()
            } else {
                format!("uplink-{n}")
            },
            owner: format!("consumer-{n}"),
            from: 10,
            until: 50,
            units: 60,
            capacity: 100,
        })
        .collect();
    let dependencies = vec![Dependency {
        id: "membership".into(),
        issuer: "registry".into(),
        revision: "m4".into(),
        valid_from: 0,
        valid_until: 150,
    }];
    let current = Current {
        parent: context.parent.clone(),
        generation: context.generation,
        policy: context.policy.clone(),
        controller: context.controller.clone(),
        installed: context.installed.clone(),
        intent: context.intent.clone(),
        now_from: 6,
        now_through: 6,
        revoked: vec![],
        reads: vec![Read {
            dependency: "membership".into(),
            issuer: "registry".into(),
            revision: "m4".into(),
            at: 3,
            known: 4,
            expires: 140,
            evidence: "registry-read-3".into(),
        }],
    };
    let mut input = Input {
        plan: Plan {
            context,
            cohort_epoch_utc: if name.starts_with("full-") { 200 } else { 0 },
            goal: Goal::Repair,
            baseline,
            proposed,
            targets,
            correspondence,
            dependencies,
            reservations,
            steps: vec!["pilot".into(), "dependent".into(), "independent".into()],
            checkpoints: vec![
                "before".into(),
                "pilot-results".into(),
                "all-results".into(),
            ],
            stop_rule: "stop-on-missing-or-failed".into(),
            compensation: "restore-review-6".into(),
            recovery_evidence: vec!["both-peers".into(), "workload".into(), "isolation".into()],
            checks,
            observation_plan,
        },
        current,
        decisions: vec![],
        covered_sites,
    };
    let reviewed = evaluate(&input)?.record;
    for reviewer in &input.plan.context.reviewers {
        input.decisions.push(Decision {
            id: if input.covered_sites.is_some() {
                fingerprint(&("s3-synthetic-vote/2", &reviewed, reviewer))?
            } else {
                format!("decision-{reviewer}")
            },
            reviewer: reviewer.clone(),
            policy: input.plan.context.policy.clone(),
            purpose: input.plan.context.purpose.clone(),
            record: reviewed.clone(),
            action: Action::Approve,
            at: 5,
            until: 120,
        });
    }
    match name {
        "stale-approval" => input.plan.targets[1]
            .inherited
            .push("group-revision-2".into()),
        "same-text-new-generation" => input.current.generation += 2,
        "rewritten" => input.plan.proposed = flow("broad")?,
        "review-expired" => input.current.now_through = 120,
        "missing-review" => input.decisions.clear(),
        "waiver" => input.decisions[1].action = Action::Waive,
        "dependency-gap" => input.current.reads.clear(),
        _ => (),
    }
    Ok(input)
}

/// An example measurement is released only after a saved review has
/// reopened. The actual model never sees these observations as inputs.
pub fn measurement_form(report: &Report, name: &str) -> Result<waves::Input> {
    if name == "blank" {
        return Ok(waves::Input {
            forecast: report.observation_plan.clone(),
            sealed: fingerprint(&report.observation_plan)?,
            as_of: report.reviewed_at,
            receipts: vec![],
            check_receipts: vec![],
            checkpoints: vec![],
            histories: vec![],
            barriers: vec![],
        });
    }
    let mut data = waves::example(name)?;
    // Sample measurements belong to one of the published artificial
    // populations. Never derive a passing observation from a custom target.
    let reference = if report
        .protected_subjects
        .iter()
        .any(|s| s.id.starts_with("cohort-"))
    {
        "full-plan"
    } else {
        "baseline"
    };
    let fixtures = protected(&example(reference)?.plan)?;
    ensure!(
        report.protected_subjects == fixtures,
        "use the blank form for a custom population"
    );
    // Sample choice does not decide whether the operator required receipts.
    // Carry the frozen requirement through even when the sample supplies none.
    for step in &mut data.forecast.steps {
        let recorded = report
            .observation_plan
            .steps
            .iter()
            .find(|s| s.id == step.id)
            .context("sample step mismatch")?;
        step.require_check_receipts = recorded.require_check_receipts;
    }
    bind_population(&mut data.forecast, &fixtures)?;
    for cp in &mut data.checkpoints {
        for s in &fixtures {
            cp.sample.checks.push(waves::Check {
                subject: s.id.clone(),
                identity: s.identity.clone(),
                terminal: s.terminal.clone(),
                path: Clear,
                service: Clear,
                isolation: Clear,
                latency_ms: Some(20),
                transaction: None,
                path_reference: None,
            });
        }
    }
    waves::bind(&mut data, &report.record)?;
    ensure!(
        data.forecast == report.observation_plan,
        "measurement is for a different step plan"
    );
    Ok(data)
}
pub fn measure(report: &Report, facts: &waves::Input) -> Result<waves::Report> {
    let mut forecast = facts.forecast.clone();
    forecast.canonicalize();
    ensure!(
        forecast == report.observation_plan,
        "reported steps differ from the frozen forecast"
    );
    let mut measured = waves::evaluate_bound(facts, &report.record)?;
    // Preserve measured outcomes even when their use for continuation is
    // ineligible. Only affected steps and their transitive dependents stop.
    let mut gates = BTreeMap::<String, (Verdict, Vec<String>)>::new();
    for id in &report.order {
        let forecast = report
            .observation_plan
            .steps
            .iter()
            .find(|s| &s.id == id)
            .context("missing forecast step")?;
        let mut disposition = report.decision;
        let mut refs = BTreeSet::new();
        if report.decision != Clear {
            refs.insert("proposal-review".to_owned());
        }
        // A controller may reveal work which has no separate issue receipt.
        // Its observation bounds the issue from above only. An observation
        // after expiry does not, on its own, prove a late issue.
        for h in measured.histories.iter().filter(|h| {
            h.step == *id
                && h.scope == forecast.scope
                && h.observer == forecast.controller_observer
                && !h.operations.is_empty()
                && !measured.conflicts.contains(&h.id)
                && h.at < report.reviewed_at
        }) {
            disposition = Block;
            refs.insert(h.id.clone());
        }
        let limit = report.issue_before.get(id).copied();
        for w in waves::issue_windows(forecast, &measured.receipts, &measured.histories, |key| {
            measured.disputed(key)
        }) {
            let status = if w.lower.is_some_and(|t| t > w.upper) {
                Hold
            } else if w.upper < report.reviewed_at
                || limit.is_some_and(|t| w.lower.is_some_and(|v| v >= t))
            {
                Block
            } else if w.lower.is_none_or(|t| t < report.reviewed_at)
                || limit.is_some_and(|t| w.upper >= t)
            {
                Hold
            } else {
                Clear
            };
            if status != Clear {
                disposition = Verdict::all([disposition, status]);
                refs.insert(w.operation.to_owned());
                refs.insert(w.upper_witness.to_owned());
                refs.extend(w.lower_witness.map(str::to_owned));
            }
        }
        for predecessor in &forecast.dependencies {
            let (status, _) = gates.get(predecessor).context("missing earlier step")?;
            if *status != Clear {
                disposition = Verdict::all([disposition, *status]);
                refs.insert(predecessor.clone());
            }
        }
        gates.insert(id.clone(), (disposition, refs.into_iter().collect()));
    }
    for step in &mut measured.steps {
        let (gate, mut refs) = gates.remove(&step.id).context("unreviewed step")?;
        if gate == Clear {
            continue;
        }
        step.decision = Verdict::all([step.decision, gate]);
        step.decision_at = None;
        step.paused_by.extend(refs.iter().cloned());
        step.paused_by.sort();
        step.paused_by.dedup();
        refs.push(report.record.clone());
        measured.findings.push(Finding::new(
            format!("continuation-{}", step.id),
            &step.id,
            "Continuation",
            gate,
            if report.decision != Clear {
                "Current proposal eligibility is not established."
            } else {
                if gate==Hold {"The available issue-time bounds cannot establish every prerequisite."}else{"A required action was outside its review interval or depended on such an action."}
            },
            refs,
            "Obtain a fresh complete review. Keep the original measurements attached.",
        ));
    }
    measured.decision = Verdict::all(measured.steps.iter().map(|s| s.decision));
    Ok(measured)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(n: &str) -> Report {
        evaluate(&example(n).unwrap()).unwrap()
    }
    #[test]
    fn a_socket_census_permutation_is_not_a_destination_change() {
        let input = example("full-plan").unwrap();
        let original = evaluate(&input).unwrap();
        assert_eq!(original.approval, Clear);
        assert_eq!(original.counted_votes.len(), 2);
        let physical = |i: &mut Input| {
            i.plan
                .checks
                .iter()
                .position(|v| matches!(v, Check::Physical(_)))
                .unwrap()
        };
        for shift in [1, 25, 97, 144] {
            let mut d = input.clone();
            let index = physical(&mut d);
            let Check::Physical(p) = &mut d.plan.checks[index] else {
                unreachable!()
            };
            assert_eq!(p.sockets.len(), 144);
            if shift == 144 {
                p.sockets.reverse();
            } else {
                p.sockets.rotate_left(shift);
            }
            let before = d.clone();
            assert_ne!(fingerprint(&d).unwrap(), fingerprint(&input).unwrap());
            assert_eq!(evaluate(&d).unwrap(), original);
            assert_eq!(d, before);
            let Check::Physical(p) = &mut d.plan.checks[index] else {
                unreachable!()
            };
            let moved = p
                .moves
                .iter_mut()
                .find(|m| m.new.port.socket == "port-050")
                .unwrap();
            let other = p.sockets.iter().find(|s| s.id == "port-052").unwrap();
            moved.new.port = physical::Binding {
                socket: other.id.clone(),
                location: other.location.clone(),
            };
            let changed = evaluate(&d).unwrap();
            assert_ne!(changed.record, original.record);
            assert!(changed.counted_votes.is_empty());
            assert_eq!(changed.stale.len(), 2);
            assert_ne!(changed.approval, Clear);
        }
        let mut d = input.clone();
        let index = physical(&mut d);
        let Check::Physical(p) = &mut d.plan.checks[index] else {
            unreachable!()
        };
        p.sockets[1].id = p.sockets[0].id.clone();
        assert!(evaluate(&d).is_err());
    }
    #[test]
    fn never_borrow_a_missing_control_or_drop_an_unrelated_failure() {
        let b = run("translation-gap");
        assert_eq!(b.decision, Block);
        assert_eq!(b.equivalence, Block);
        assert_eq!(b.deltas[0].after, Hold);
        assert_eq!(b.deltas[3].after, Block);
        assert_eq!(run("shared-gap").decision, Hold);
        assert_eq!(run("baseline").decision, Clear);
        assert_eq!(run("broad").technical, Block);
        assert_eq!(run("wrong-terminal").decision, Block);
        assert_eq!(run("unconfirmed-mapping").technical, Hold);
    }
    #[test]
    fn stale_decisions_cannot_be_applied_to_the_next_generation() {
        for name in [
            "stale-approval",
            "same-text-new-generation",
            "rewritten",
            "review-expired",
            "missing-review",
            "waiver",
        ] {
            let r = run(name);
            assert_ne!(r.approval, Clear, "{name}");
            assert_ne!(r.decision, Clear);
        }
        let mut i = example("baseline").unwrap();
        i.decisions[1].reviewer = i.decisions[0].reviewer.clone();
        assert_eq!(evaluate(&i).unwrap().approval, Hold);
        i.decisions[1].action = Action::Reject;
        assert_eq!(evaluate(&i).unwrap().decision, Block);
    }
    #[test]
    fn approval_does_not_revive_and_capacity_is_time_scoped() {
        let mut i = example("baseline").unwrap();
        let mut other = i.current.reads[0].clone();
        other.revision = "m5".into();
        other.evidence = "change".into();
        other.at = 6;
        other.known = 6;
        i.current.reads.push(other);
        assert_eq!(evaluate(&i).unwrap().approval, Hold);
        let mut restored = i.current.reads[0].clone();
        restored.at = 7;
        restored.known = 7;
        restored.evidence = "restored".into();
        i.current.reads.push(restored);
        i.current.now_from = 7;
        i.current.now_through = 7;
        let r = evaluate(&i).unwrap();
        assert_eq!(
            (r.dependencies, r.approval, r.decision),
            (Clear, Hold, Hold)
        );
        let mut i = example("reservation-collision").unwrap();
        let mut newer = i.plan.reservations[0].clone();
        newer.id = "later".into();
        newer.capacity = 200;
        newer.from = 50;
        newer.until = 60;
        i.plan.reservations.push(newer);
        assert_eq!(evaluate(&i).unwrap().technical, Block);
    }
    #[test]
    fn late_effect_and_modified_bindings_are_not_clean_replays() {
        let r = run("baseline");
        let mut w = measurement_form(&r, "late-effect").unwrap();
        let before = r.record.clone();
        let v = measure(&r, &w).unwrap();
        assert!(v.steps.iter().any(|s| {
            s.recovery
                .as_ref()
                .is_some_and(|e| !e.reopened_by.is_empty())
        }));
        w.forecast.steps[0].actor = "substitute".into();
        waves::bind(&mut w, &r.record).unwrap();
        assert!(measure(&r, &w).is_err());
        assert_eq!(r.record, before);
    }
    #[test]
    fn later_success_does_not_revive_a_rejected_review() {
        let mut input = example("baseline").unwrap();
        let ok = evaluate(&input).unwrap();
        let data = measurement_form(&ok, "baseline").unwrap();
        assert_eq!(measure(&ok, &data).unwrap().decision, Clear);
        input.decisions[0].action = Action::Reject;
        let no = evaluate(&input).unwrap();
        let result = measure(&no, &data).unwrap();
        assert_eq!(result.decision, Block);
        assert!(
            result
                .steps
                .iter()
                .all(|s| s.measured == Clear && s.decision_at.is_none())
        );
    }
    #[test]
    fn the_post_change_observer_cannot_reduce_the_denominator() {
        let review = run("full-plan");
        assert!(review.protected_subjects.len() >= 5);
        let mut data = measurement_form(&review, "baseline").unwrap();
        assert_eq!(measure(&review, &data).unwrap().decision, Clear);
        for cp in &mut data.checkpoints {
            cp.sample
                .checks
                .retain(|s| !s.subject.starts_with("guard-"));
        }
        waves::bind(&mut data, &review.record).unwrap();
        assert_ne!(measure(&review, &data).unwrap().decision, Clear);
        for s in &mut data.forecast.steps {
            s.subjects.truncate(1);
        }
        waves::bind(&mut data, &review.record).unwrap();
        assert!(measure(&review, &data).is_err());
    }
    #[test]
    fn same_approval_cannot_cover_a_different_population() {
        let mut c = example("full-plan").unwrap();
        assert_eq!(evaluate(&c).unwrap().decision, Clear);
        let mut mismatch = c.clone();
        for item in &mut mismatch.plan.checks {
            if let Check::Physical(w) = item {
                w.replacements[0].candidate = "unverified-replacement".into();
            }
        }
        let different = evaluate(&mismatch).unwrap();
        assert_eq!(different.technical, Hold);
        assert_eq!(different.approval, Hold);
        for item in &mut c.plan.checks {
            if let Check::Cohorts(x) = item {
                **x = cohorts::example_for("baseline", "other").unwrap();
            }
        }
        assert!(evaluate(&c).is_err());
        let bad = run("full-replacement");
        assert_eq!(bad.technical, Block);
        assert!(
            bad.findings
                .iter()
                .any(|f| f.stage == "Replacement lifecycle" && f.verdict == Hold)
        );
    }
    #[test]
    fn approval_requires_coverage_at_the_vote_and_across_the_cut() {
        let mut input = example("baseline").unwrap();
        let registry = input.current.reads[0].clone();
        let mut changed = registry.clone();
        changed.revision = "m5".into();
        changed.evidence = "other-reading".into();
        changed.at = 7;
        changed.known = 7;
        input.current.reads.push(changed);
        assert_eq!(
            evaluate(&input).unwrap().decision,
            Clear,
            "future knowledge"
        );
        input.current.now_through = 7;
        let changed = evaluate(&input).unwrap();
        assert_eq!(changed.dependencies, Block);
        assert_eq!(changed.approval, Hold);
        input.current.now_from = 7;
        input.current.reads[0].revision = "m5".into();
        input.current.reads[1].revision = "m4".into();
        let back = evaluate(&input).unwrap();
        assert_eq!((back.dependencies, back.approval), (Clear, Hold));
        input.current.reads.reverse();
        assert_eq!(evaluate(&input).unwrap(), back);
        input.current.reads[1].revision = "m4".into();
        input.current.reads[1].expires = 6;
        assert_eq!(
            evaluate(&input).unwrap().approval,
            Hold,
            "a gap before the restored read"
        );
        input.current.reads[1].expires = 7;
        assert_eq!(
            evaluate(&input).unwrap().approval,
            Clear,
            "half-open evidence abuts"
        );
        input.current.reads.remove(1);
        assert_eq!(
            evaluate(&input).unwrap().approval,
            Hold,
            "unknown at decision time"
        );
    }
    #[test]
    fn vote_expiry_changes_the_review_but_not_its_technical_record() {
        let mut input = example("baseline").unwrap();
        let first = evaluate(&input).unwrap();
        assert_eq!(first.eligible_until, Some(120));
        let data = measurement_form(&first, "baseline").unwrap();
        input.decisions[0].until = 7;
        let second = evaluate(&input).unwrap();
        assert_eq!(first.record, second.record);
        assert_ne!(fingerprint(&first).unwrap(), fingerprint(&second).unwrap());
        assert_eq!(second.eligible_until, Some(7));
        let m = measure(&second, &data).unwrap();
        assert_eq!(m.decision, Block);
        assert!(
            m.steps
                .iter()
                .all(|s| s.decision_at.is_none() && s.measured == Clear)
        );
        let mut newer = input.decisions[0].clone();
        newer.id = "new-decision".into();
        newer.until = 80;
        input.decisions.push(newer);
        let third = evaluate(&input).unwrap();
        assert_eq!(third.approvals.len(), 2);
        assert_eq!(third.eligible_until, Some(80));
        assert_eq!(measure(&third, &data).unwrap().decision, Clear);
        input.current.reads[0].expires = 61;
        let e = evaluate(&input).unwrap();
        assert_eq!(e.eligible_until, Some(61));
        let limited = measure(&e, &data).unwrap();
        assert_eq!(limited.decision, Block);
        for s in limited.steps {
            assert_eq!(s.decision, if s.id == "dependent" { Block } else { Clear });
        }
    }
    #[test]
    fn a_trusted_history_can_establish_work_before_any_issue_receipt() {
        let r = run("baseline");
        let mut data = measurement_form(&r, "baseline").unwrap();
        let cp = data
            .checkpoints
            .iter_mut()
            .find(|p| p.step == "pilot" && p.phase == waves::Phase::Before)
            .unwrap();
        cp.sample.from = 3;
        cp.sample.through = 3;
        let mut early = data
            .histories
            .iter()
            .find(|h| h.step == "pilot")
            .unwrap()
            .clone();
        early.id = "early-history".into();
        early.at = 4;
        early.operations[0].id = "earlier-operation".into();
        early.received_at = Some(90);
        data.histories.push(early);
        waves::bind(&mut data, &r.record).unwrap();
        data.as_of = 89;
        assert_eq!(measure(&r, &data).unwrap().decision, Clear);
        data.as_of = 90;
        let d = measure(&r, &data).unwrap();
        let result = |id: &str| d.steps.iter().find(|s| s.id == id).unwrap();
        assert!(
            result("pilot")
                .paused_by
                .contains(&"early-history".to_string())
        );
        assert_eq!(result("pilot").decision, Block);
        assert_eq!(result("dependent").decision, Block);
        assert_eq!(result("independent").decision, Clear);
        data.histories
            .iter_mut()
            .find(|h| h.id == "early-history")
            .unwrap()
            .observer = "other-observer".into();
        let x = measure(&r, &data).unwrap();
        assert!(
            !x.steps
                .iter()
                .any(|s| s.paused_by.contains(&"early-history".to_string()))
        );
    }
    #[test]
    fn early_issue_only_invalidates_its_downstream_closure() {
        let r = run("baseline");
        let mut facts = measurement_form(&r, "baseline").unwrap();
        let clean = measure(&r, &facts).unwrap();
        let previous = clean.steps.iter().find(|s| s.id == "independent").unwrap();
        facts
            .receipts
            .iter_mut()
            .find(|e| e.step == "pilot")
            .unwrap()
            .issued_at = 5;
        let x = measure(&r, &facts).unwrap();
        assert_eq!(x.decision, Block);
        assert_eq!(
            x.steps.iter().find(|s| s.id == "independent").unwrap(),
            previous
        );
        for s in x.steps.iter().filter(|s| s.id != "independent") {
            assert_eq!(s.decision, Block);
            assert!(s.decision_at.is_none());
        }
    }
    #[test]
    fn active_rejection_anywhere_in_the_cut_disqualifies_the_review() {
        let mut d = example("baseline").unwrap();
        d.current.now_from = 30;
        d.current.now_through = 32;
        let mut reject = d.decisions[0].clone();
        reject.id = "in-window".into();
        reject.at = 31;
        reject.action = Action::Reject;
        d.decisions.push(reject);
        assert_eq!(evaluate(&d).unwrap().decision, Block);
        d.decisions.reverse();
        let r = evaluate(&d).unwrap();
        assert_eq!(r.rejected, ["in-window"]);
        assert_eq!(r.approval, Block);
        d.decisions[0].until = 32;
        assert_eq!(
            evaluate(&d).unwrap().decision,
            Block,
            "intersects the requested cut"
        );
        d.current.now_from = 32;
        assert_eq!(evaluate(&d).unwrap().decision, Clear, "expiry is exclusive");
        d.current.now_from = 30;
        d.current.now_through = 30;
        assert_eq!(evaluate(&d).unwrap().decision, Clear, "future rejection");
        d.current.now_through = 32;
        d.decisions[0].action = Action::Approve;
        d.decisions[0].until = 100;
        d.decisions.remove(2);
        assert_eq!(
            evaluate(&d).unwrap().decision,
            Hold,
            "late assent cannot cover earlier ticks"
        );
    }
    #[test]
    fn retained_receipts_bind_a_named_measurement_after_population_resolution() {
        let r = run("reviewed-checks");
        assert_eq!(r.decision, Clear);
        let clean = measurement_form(&r, "check-clean").unwrap();
        let keys = waves::measurement_keys(&clean).unwrap();
        assert!(
            clean
                .check_receipts
                .iter()
                .all(|e| keys[&e.checkpoint] == e.result)
        );
        assert_eq!(measure(&r, &clean).unwrap().decision, Clear);
        let no_check = measurement_form(&r, "baseline").unwrap();
        assert_eq!(measure(&r, &no_check).unwrap().decision, Hold);
        let data = measurement_form(&r, "check-before-failed").unwrap();
        let result = measure(&r, &data).unwrap();
        assert_eq!(result.decision, Block);
        let pilot = result.steps.iter().find(|s| s.id == "pilot").unwrap();
        assert_eq!(pilot.reported, Clear);
        assert!(
            pilot
                .checkpoints
                .iter()
                .any(|s| s.phase == waves::Phase::Before && s.check_receipt == Some(Block))
        );
        assert!(
            pilot
                .checkpoints
                .iter()
                .any(|s| s.phase == waves::Phase::Candidate && s.check_receipt == Some(Clear))
        );
        assert!(
            result
                .steps
                .iter()
                .any(|s| s.id == "independent" && s.decision == Clear)
        );
    }

    #[test]
    fn independent_deadlines_limit_new_work_per_step() {
        let mut i = example("baseline").unwrap();
        i.plan
            .observation_plan
            .steps
            .iter_mut()
            .find(|s| s.id == "pilot")
            .unwrap()
            .deadline = 40;
        let new_record = evaluate(&i).unwrap().record;
        for v in &mut i.decisions {
            v.record = new_record.clone();
        }
        let r = evaluate(&i).unwrap();
        assert_eq!(r.eligible_until, Some(40));
        assert_eq!(r.issue_before["independent"], 120);
        assert_eq!(r.issue_before["pilot"], 40);
        i.current.now_through = 40;
        let r = evaluate(&i).unwrap();
        assert_eq!(r.current, Hold);
        assert!(r.issue_before.is_empty());
    }
    #[test]
    fn weaker_choice_questions_cannot_fulfil_a_mandatory_strategy() {
        let mut i = example("full-plan").unwrap();
        let pos = i
            .plan
            .checks
            .iter()
            .position(|v| matches!(v, Check::Strategy(_)))
            .unwrap();
        let mut s = worlds::example("hidden").unwrap();
        assert_eq!(worlds::evaluate(&s).unwrap().decision, Some(Block));
        s.mode = worlds::Mode::Attempt;
        assert_eq!(worlds::evaluate(&s).unwrap().decision, Some(Clear));
        i.plan.checks[pos] = Check::Strategy(Box::new(s));
        let r = evaluate(&i).unwrap();
        assert_eq!(r.technical, Hold);
        assert_eq!(
            r.checks
                .iter()
                .find(|v| v.area == "Strategy")
                .unwrap()
                .decision,
            Hold
        );
        i.plan.checks[pos] = Check::Strategy(Box::new(worlds::example("hidden").unwrap()));
        assert_eq!(evaluate(&i).unwrap().technical, Block);
        i.plan.checks[pos] = Check::Strategy(Box::new(worlds::example("observed").unwrap()));
        assert_eq!(evaluate(&i).unwrap().technical, Clear);
    }
    #[test]
    fn checkpoint_decision_and_interval_violation_stay_distinct_in_the_parent() {
        let mut i = example("full-plan").unwrap();
        for v in &mut i.plan.checks {
            if let Check::Transition(t) = v {
                **t = transition::example("checkpoint-only").unwrap();
            }
        }
        let r = evaluate(&i).unwrap();
        let scope = r
            .checks
            .iter()
            .find_map(|item| item.transition_scope.as_ref())
            .unwrap();
        assert_eq!(scope.requirement, transition::Requirement::Checkpoints);
        assert_eq!((scope.checkpoints, scope.continuous), (Clear, Block));
        assert_eq!(r.technical, Clear);
        assert_eq!(
            r.approval, Hold,
            "changed required predicate needs its own vote"
        );
    }
    #[test]
    fn current_bounds_include_question_expiry_without_rewriting_capture_history() {
        let mut i = example("full-plan").unwrap();
        for v in &mut i.plan.checks {
            if let Check::Cohorts(t) = v {
                t.question.expires_utc = 220;
            }
        }
        let binding = evaluate(&i).unwrap().record;
        for d in &mut i.decisions {
            d.record = binding.clone();
        }
        let r = evaluate(&i).unwrap();
        assert_eq!(r.eligible_until, Some(20));
        i.current.now_through = 19;
        assert_eq!(evaluate(&i).unwrap().decision, Clear);
        i.current.now_through = 20;
        let expired = evaluate(&i).unwrap();
        assert_eq!(
            (expired.technical, expired.current, expired.decision),
            (Clear, Hold, Hold)
        );
        i.current.now_through = 6;
        i.plan.cohort_epoch_utc = 0;
        assert_eq!(
            evaluate(&i).unwrap().current,
            Hold,
            "required evidence comes after seal"
        );
    }
    #[test]
    fn a_change_and_its_blank_form_use_one_physical_peer_order() {
        let mut i = example("baseline").unwrap();
        let before = evaluate(&i).unwrap();
        i.plan.observation_plan.steps.reverse();
        for s in &mut i.plan.observation_plan.steps {
            s.peers.reverse();
            s.subjects.reverse();
        }
        let r = evaluate(&i).unwrap();
        assert_eq!(before, r);
        let blank = measurement_form(&r, "blank").unwrap();
        assert_eq!(measure(&r, &blank).unwrap().binding, Clear);
        let mut completed = measurement_form(&r, "baseline").unwrap();
        let first = measure(&r, &completed).unwrap();
        completed.forecast.steps.reverse();
        completed.forecast.steps[0].peers.reverse();
        assert_eq!(measure(&r, &completed).unwrap(), first);
    }
    #[test]
    fn invalid_observers_and_expired_deadlines_never_qualify() {
        let mut input = example("baseline").unwrap();
        let s = &mut input.plan.observation_plan.steps[0];
        s.deadline = 0;
        assert!(evaluate(&input).is_err());
        input.plan.observation_plan.steps[0].deadline = input.current.now_through;
        assert_eq!(evaluate(&input).unwrap().current, Hold);
        let s = &mut input.plan.observation_plan.steps[0];
        s.deadline = 120;
        s.service_observer.clone_from(&s.actor);
        assert!(evaluate(&input).is_err());
    }
    #[test]
    fn pinned_obligation_is_distinct_from_selected_membership() {
        let mut h = example("full-plan").unwrap();
        let before = protected(&h.plan).unwrap();
        for c in &mut h.plan.checks {
            if let Check::Cohorts(x) = c {
                x.question.pinned = Some(cohorts::Subject {
                    scope: x.question.scope.clone().unwrap(),
                    id: "extra-identity".into(),
                    incarnation: "not-a-selector-member".into(),
                });
            }
        }
        let after = protected(&h.plan).unwrap();
        assert_eq!(after.len(), before.len() + 1);
        assert!(
            after
                .iter()
                .any(|s| s.identity == "not-a-selector-member" && s.original && s.candidate)
        );
    }
    #[test]
    fn rollback_transaction_is_bound_to_its_phase_and_measured_path() {
        let r = run("known-incident");
        let mut facts = measurement_form(&r, "failed-restoration").unwrap();
        let x = measure(&r, &facts).unwrap();
        let pilot = x.steps.iter().find(|s| s.id == "pilot").unwrap();
        let old = pilot.recovery.as_ref().unwrap();
        assert_eq!(old.incident, Some(waves::Incident::Open));
        let cp = pilot
            .checkpoints
            .iter()
            .find(|cp| cp.phase == waves::Phase::Recovery)
            .unwrap();
        assert!(
            cp.checks
                .iter()
                .filter_map(|x| x.comparison.as_ref())
                .any(|t| t.phase == waves::Phase::Recovery
                    && t.forecast == Clear
                    && t.observed == Block
                    && t.agrees == Block
                    && t.expected_path == "pilot-v1"
                    && t.path_matches == Clear)
        );
        let cp = facts
            .checkpoints
            .iter_mut()
            .find(|cp| cp.phase == waves::Phase::Recovery)
            .unwrap();
        let at = cp
            .sample
            .checks
            .iter_mut()
            .find(|x| x.transaction.is_some())
            .unwrap();
        let id = at.subject.clone();
        at.path_reference = Some("detour".into());
        waves::bind(&mut facts, &r.record).unwrap();
        let x = measure(&r, &facts).unwrap();
        let cp = x
            .steps
            .iter()
            .find(|s| s.id == "pilot")
            .unwrap()
            .checkpoints
            .iter()
            .find(|s| s.phase == waves::Phase::Recovery)
            .unwrap();
        let c = cp
            .checks
            .iter()
            .find(|x| x.subject == id)
            .unwrap()
            .comparison
            .as_ref()
            .unwrap();
        assert_eq!(c.observed_path.as_deref(), Some("detour"));
        assert_eq!((c.path_matches, c.agrees), (Block, Hold));
    }
    #[test]
    fn independent_checks_and_reservations_block_a_narrow_repair() {
        for name in [
            "shared-deletion",
            "reservation-collision",
            "full-swap",
            "full-transient",
            "full-dependency",
        ] {
            let r = run(name);
            assert_eq!(r.repair, Clear);
            assert_eq!(r.technical, Block, "{name}");
        }
    }
}
