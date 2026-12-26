//! Typed public exercises and replayable explanations. A forecast has
//! no observation slot. The two channels meet only in the incident report.
use crate::{
    Verdict, capacity, cohort, direct, fingerprint, flow, history, restore, schedule, service,
    worlds,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

pub const SCHEMA: &str = "orders-explain/1";
pub const BOUND: usize = 512 * 1024;
pub const HISTORY: &[&str] = &[
    "base",
    "queued",
    "withdrawn",
    "no-drop",
    "retry",
    "half",
    "ack",
    "linked",
    "unlinked",
    "contradiction",
    "later",
    "wrong-account",
    "unrelated",
    "no-deadline",
    "scoped-selection",
    "selection-point",
    "selection-tick",
    "selection-crossing",
    "address-window",
    "address-before",
    "address-after",
    "independent-path",
];
pub const SERVICE: &[&str] = &[
    "shared",
    "missing",
    "cache",
    "conflict",
    "unrelated",
    "wrong-account",
    "retry",
    "duplicate",
    "double",
    "closed",
    "copies",
    "corroborated",
    "backend-cache",
    "journal-complete",
    "journal-partial",
    "journal-absent",
    "stream-conflict",
    "stream-reused",
    "multiple-effects",
    "dispatch-window",
    "dispatch-unbridged",
    "dispatch-conflict",
    "payload-match",
    "payload-mismatch",
    "payload-conflict",
];
pub const CAPACITY: &[&str] = &[
    "independent",
    "split",
    "uncertain",
    "shared",
    "disjoint",
    "unknown-overlap",
    "entitled",
    "rejected",
    "possible-pair",
    "coupled",
    "single-vector",
    "supply-change",
    "supply-uncertain",
    "repeated-report",
    "partial-rejection",
    "aliased-pool",
    "selector-guarantee",
    "possible-vector",
];

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Study {
    Flow,
    History,
    Service,
    Capacity,
    Incident,
    Order,
    Compare,
    Worlds,
    Cohort,
    Direct,
    Restore,
}
impl Study {
    pub fn label(self) -> &'static str {
        match self {
            Self::Flow => "flow",
            Self::History => "history",
            Self::Service => "service",
            Self::Capacity => "capacity",
            Self::Incident => "incident",
            Self::Order => "order",
            Self::Compare => "compare",
            Self::Worlds => "worlds",
            Self::Cohort => "cohort",
            Self::Direct => "direct",
            Self::Restore => "restore",
        }
    }
    pub fn cases(self) -> &'static [&'static str] {
        match self {
            Self::Flow | Self::Compare => flow::CASES,
            Self::History => HISTORY,
            Self::Worlds => worlds::CASES,
            Self::Cohort => cohort::CASES,
            Self::Direct => direct::CASES,
            Self::Restore => restore::CASES,
            Self::Service => SERVICE,
            Self::Capacity => CAPACITY,
            Self::Incident => &[
                "baseline",
                "narrow",
                "broad",
                "withheld",
                "unconditional",
                "queued",
                "withdrawn",
                "retry",
                "linked",
                "later",
                "replacement",
                "bypass",
                "no-deadline",
                "opaque",
                "unlinked",
                "contradiction",
                "wrong-account",
                "unrelated",
                "translation-gap",
                "shared-gap",
                "half",
                "ack",
            ],
            Self::Order => &["good-first", "bad-first"],
        }
    }
    pub fn from_name(name: &str) -> Result<Self> {
        [
            Self::Flow,
            Self::History,
            Self::Service,
            Self::Capacity,
            Self::Incident,
            Self::Order,
            Self::Compare,
            Self::Worlds,
            Self::Direct,
            Self::Restore,
            Self::Cohort,
        ]
        .into_iter()
        .find(|x| x.label() == name)
        .context("unknown study")
    }
}
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Incident {
    pub forecast: flow::Input,
    pub historical: history::Input,
}
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pair {
    pub baseline: flow::Input,
    pub candidate: flow::Input,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "study",
    content = "input",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Evidence {
    Flow(Box<flow::Input>),
    History(Box<history::Input>),
    Service(Box<service::Input>),
    Capacity(Box<capacity::Input>),
    Incident(Box<Incident>),
    Order(Box<schedule::Input>),
    Compare(Box<Pair>),
    Worlds(Box<worlds::Input>),
    Cohort(Box<cohort::Input>),
    Direct(Box<direct::Input>),
    Restore(Box<restore::Input>),
}
#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub schema: String,
    pub evidence: Evidence,
}
impl Document {
    pub fn study(&self) -> Study {
        match &self.evidence {
            Evidence::Flow(_) => Study::Flow,
            Evidence::History(_) => Study::History,
            Evidence::Service(_) => Study::Service,
            Evidence::Capacity(_) => Study::Capacity,
            Evidence::Incident(_) => Study::Incident,
            Evidence::Order(_) => Study::Order,
            Evidence::Compare(_) => Study::Compare,
            Evidence::Worlds(_) => Study::Worlds,
            Evidence::Cohort(_) => Study::Cohort,
            Evidence::Direct(_) => Study::Direct,
            Evidence::Restore(_) => Study::Restore,
        }
    }
    pub fn example(study: Study, name: &str) -> Result<Self> {
        ensure!(
            study.cases().contains(&name),
            "case is not part of this question"
        );
        let evidence = match study {
            Study::Flow => Evidence::Flow(Box::new(flow::example(name, flow::Profile::Card)?)),
            Study::History => Evidence::History(Box::new(history::example(name)?)),
            Study::Worlds => Evidence::Worlds(Box::new(worlds::example(name)?)),
            Study::Cohort => Evidence::Cohort(Box::new(cohort::example(name)?)),
            Study::Direct => Evidence::Direct(Box::new(direct::example(name)?)),
            Study::Restore => Evidence::Restore(Box::new(restore::example(name)?)),
            Study::Service => Evidence::Service(Box::new(service::example(name)?)),
            Study::Capacity => Evidence::Capacity(Box::new(capacity::example(name)?)),
            Study::Order => Evidence::Order(Box::new(schedule::example(name)?)),
            Study::Compare => Evidence::Compare(Box::new(Pair {
                baseline: flow::example("baseline", flow::Profile::Card)?,
                candidate: flow::example(name, flow::Profile::Card)?,
            })),
            Study::Incident => {
                let historic = if matches!(name, "withheld" | "unconditional") {
                    "no-drop"
                } else if HISTORY.contains(&name) {
                    name
                } else {
                    "base"
                };
                let forecast = if flow::CASES.contains(&name) {
                    name
                } else {
                    "baseline"
                };
                Evidence::Incident(Box::new(Incident {
                    forecast: flow::example(forecast, flow::Profile::Incident)?,
                    historical: history::example(historic)?,
                }))
            }
        };
        Ok(Self {
            schema: SCHEMA.into(),
            evidence,
        })
    }
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        ensure!(
            (1..=BOUND).contains(&bytes.len()),
            "exercise exceeds 512 KiB"
        );
        let d: Document =
            serde_json::from_slice(bytes).context("unrecognized synthetic exercise")?;
        ensure!(d.schema == SCHEMA, "unsupported S2 version");
        d.bounds()?;
        Ok(d)
    }
    pub fn bounds(&self) -> Result<()> {
        ensure!(self.schema == SCHEMA, "unsupported S2 version");
        let v = serde_json::to_value(self)?;
        fn inspect(v: &serde_json::Value, depth: usize) -> Result<()> {
            ensure!(depth <= 24, "exercise nesting limit");
            match v {
                serde_json::Value::String(s) => ensure!(
                    s.len() <= 256 && !s.chars().any(char::is_control),
                    "unsupported text field"
                ),
                serde_json::Value::Object(o) => {
                    ensure!(o.len() <= 128, "record width limit");
                    for x in o.values() {
                        inspect(x, depth + 1)?;
                    }
                }
                serde_json::Value::Array(a) => {
                    ensure!(a.len() <= 1024, "record count limit");
                    for x in a {
                        inspect(x, depth + 1)?;
                    }
                }
                _ => {}
            }
            Ok(())
        }
        inspect(&v, 0)?;
        match &self.evidence {
            Evidence::Incident(j) => ensure!(
                j.forecast.profile == flow::Profile::Incident && j.historical.incident_compatible(),
                "wrong network root for incident J"
            ),
            Evidence::Service(s) => {
                service::payload::bounds(s)?;
                service::dispatch::bounds(s)?;
                ensure!(
                    s.requests.len() <= 32
                        && s.events.len() <= 512
                        && s.observers.len() <= 128
                        && s.members.len() <= 128,
                    "service scope too large"
                );
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Combined {
    pub network: flow::Report,
    pub forecast_commitment: String,
    pub history: history::Report,
    pub network_contract: Verdict,
    pub service: Verdict,
    pub recovery: Verdict,
    pub owner_acceptance: Verdict,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Comparison {
    pub baseline: flow::Report,
    pub candidate: flow::Report,
    pub changes: Vec<flow::Change>,
    pub warehouse: Verdict,
    pub isolation: Verdict,
    pub mandatory: Verdict,
    pub predicate_equivalence: Verdict,
    pub same_support: bool,
    pub scope: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(
    tag = "study",
    content = "result",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Answer {
    Flow(Box<flow::Report>),
    History(Box<history::Report>),
    Service(Box<service::Report>),
    Capacity(Box<capacity::Report>),
    Incident(Box<Combined>),
    Order(Box<schedule::Report>),
    Compare(Box<Comparison>),
    Worlds(Box<worlds::Report>),
    Cohort(Box<cohort::Report>),
    Direct(Box<direct::Report>),
    Restore(Box<restore::Report>),
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Output {
    pub schema: String,
    pub synthetic_only: bool,
    pub installation_observed: bool,
    pub change_authorized: bool,
    pub complete: bool,
    pub result_digest: Option<String>,
    pub analysis: Answer,
}
#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
#[serde(
    tag = "visibility",
    content = "permitted",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Limited {
    Timeout(history::Receipt),
    Allocation(capacity::Receipt),
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Settings {
    pub options: schedule::Options,
    pub only: Option<flow::Subject>,
}

fn complete(r: &flow::Report) -> bool {
    r.units as usize == r.subjects.len() * r.worlds.len()
}
pub fn evaluate(doc: &Document, cfg: Settings, cancel: &AtomicBool) -> Result<Output> {
    doc.bounds()?;
    let options = cfg.options;
    options.validate()?;
    ensure!(!cancel.load(Ordering::Acquire), "review cancelled");
    ensure!(
        cfg.only.is_none() || doc.study() == Study::Flow,
        "scoped subjects require flow"
    );
    if !matches!(
        doc.study(),
        Study::Order | Study::Flow | Study::Incident | Study::Cohort
    ) {
        ensure!(
            options.budget == 4096 && options.interrupt_after.is_none(),
            "this question has no partial profile"
        )
    }
    let (answer, done) = match &doc.evidence {
        Evidence::Flow(f) => {
            let r = flow::evaluate(f, cfg.only, options, cancel)?;
            let complete = complete(&r);
            (Answer::Flow(Box::new(r)), complete)
        }
        Evidence::Order(i) => {
            let r = schedule::evaluate(i, options, cancel)?;
            let complete = r.complete;
            (Answer::Order(Box::new(r)), complete)
        }
        Evidence::History(h) => (Answer::History(Box::new(history::evaluate(h)?)), true),
        Evidence::Worlds(w) => (Answer::Worlds(Box::new(worlds::evaluate(w)?)), true),
        Evidence::Cohort(v) => {
            ensure!(
                v.capacity.aggregate_authorized,
                "joint review requires aggregate authorization"
            );
            let r = cohort::evaluate(v, options, cancel)?;
            let complete = r.complete;
            (Answer::Cohort(Box::new(r)), complete)
        }
        Evidence::Direct(d) => (Answer::Direct(Box::new(direct::evaluate(d)?)), true),
        Evidence::Restore(r) => (
            Answer::Restore(Box::new(restore::evaluate(r, options, cancel)?)),
            true,
        ),
        Evidence::Service(s) => (Answer::Service(Box::new(service::evaluate(s)?)), true),
        Evidence::Capacity(c) => {
            ensure!(
                c.aggregate_authorized,
                "select the limited allocation review for this input"
            );
            (Answer::Capacity(Box::new(capacity::evaluate(c)?)), true)
        }
        Evidence::Incident(i) => {
            let network = flow::evaluate(&i.forecast, None, options, cancel)?;
            if !complete(&network) {
                return Ok(Output {
                    schema: SCHEMA.into(),
                    synthetic_only: true,
                    installation_observed: false,
                    change_authorized: false,
                    complete: false,
                    result_digest: None,
                    analysis: Answer::Flow(Box::new(network)),
                });
            }
            let forecast_commitment = fingerprint(&network)?;
            let network_contract = network.decision;
            // Only after the forecast is closed do historical observations open.
            let history = history::evaluate(&i.historical)?;
            let service = history.service;
            let c = Combined {
                network,
                forecast_commitment,
                history,
                network_contract,
                service,
                recovery: Verdict::Hold,
                owner_acceptance: Verdict::Hold,
            };
            (Answer::Incident(Box::new(c)), true)
        }
        Evidence::Compare(pair) => {
            let baseline = flow::evaluate(&pair.baseline, None, options, cancel)?;
            let mut candidate = flow::evaluate(&pair.candidate, None, options, cancel)?;
            ensure!(
                complete(&baseline) && complete(&candidate),
                "both evaluations must finish"
            );
            let changes = flow::compare(&baseline, &candidate)?;
            if baseline.reviewed_b != candidate.actual_b {
                candidate.review_identity_matches = false;
                candidate.limits.push("The candidate's target incarnation differs from the baseline. The earlier requirement and approval do not carry forward.".into());
            }
            // Two individually possible paths can require opposite values of
            // the same observation. Keep the common assignment until the last
            // required path has been checked, including for the subtotal.
            let joint = |required: fn(flow::Subject) -> bool| {
                Verdict::across(candidate.worlds.iter().map(|world| {
                    Verdict::all(changes.iter().filter(|c| required(c.subject)).map(|c| {
                        if !c.same_question {
                            return Verdict::Hold;
                        }
                        world
                            .traces
                            .iter()
                            .find(|t| t.subject == c.subject)
                            .map_or(Verdict::Hold, |t| t.result)
                    }))
                }))
            };
            let warehouse = joint(|s| matches!(s, flow::Subject::A | flow::Subject::B));
            let mandatory = joint(|_| true);
            let isolation = changes
                .iter()
                .find(|c| c.subject == flow::Subject::X)
                .context("missing X")?
                .after;
            let predicate_equivalence = flow::joint_equivalence(&baseline, &candidate, &changes);
            let same_support = baseline.prerequisites == candidate.prerequisites
                && baseline.card == candidate.card;
            let scope=if same_support{"Only the policy evidence varies. All four modeled obligations are required."}
                else{"Supporting evidence or the population differs. A changed subject cannot inherit its previous result."}.to_owned();
            (
                Answer::Compare(Box::new(Comparison {
                    baseline,
                    candidate,
                    changes,
                    warehouse,
                    isolation,
                    mandatory,
                    predicate_equivalence,
                    same_support,
                    scope,
                })),
                true,
            )
        }
    };
    let done = done && !cancel.load(Ordering::Acquire);
    let result_digest = if done {
        Some(fingerprint(&answer)?)
    } else {
        None
    };
    Ok(Output {
        schema: SCHEMA.into(),
        synthetic_only: true,
        change_authorized: false,
        installation_observed: false,
        complete: done,
        result_digest,
        analysis: answer,
    })
}
pub fn restricted(doc: &Document) -> Result<Limited> {
    ensure!(doc.schema == SCHEMA, "unsupported S2 version");
    match &doc.evidence {
        Evidence::Incident(i) => {
            ensure!(
                i.historical.incident_compatible(),
                "wrong history root for incident J"
            );
            Ok(Limited::Timeout(history::restricted(&i.historical)?))
        }
        Evidence::History(i) => Ok(Limited::Timeout(history::restricted(i)?)),
        Evidence::Capacity(i) => Ok(Limited::Allocation(capacity::restricted(i)?)),
        _ => bail!("restricted operation unavailable"),
    }
}
