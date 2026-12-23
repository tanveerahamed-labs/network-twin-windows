//! Public, deterministic teaching data only. The evaluator never constructs
//! votes, measurements, owner acceptances or missing dependency evidence.
use super::*;

pub const CASES: &[&str] = &[
    "baseline",
    "member-changed",
    "member-restored",
    "disjoint-restored",
    "fresh-approval",
    "shared-change",
    "shared-restored",
    "missing-evidence",
    "ambiguous-evidence",
    "pending-owner",
];

fn root(id: &str, kind: Kind, requires: Vec<String>) -> Root {
    Root {
        id: id.into(),
        issuer: "registry".into(),
        kind,
        requires,
    }
}

fn manifest(audit: bool, disjoint: bool) -> Input {
    let mut roots = if disjoint {
        vec![]
    } else {
        vec![root("shared-circuit", Kind::External, vec![])]
    };
    let mut services = vec![];
    for name in ["orders", "billing", "audit"] {
        if name == "audit" && !audit {
            continue;
        }
        let membership = format!("{name}-members");
        let control = format!("{name}-guard");
        let resource = format!("{name}-uplink");
        let prerequisite = format!("{name}-admission");
        roots.push(root(&membership, Kind::Membership, vec![]));
        roots.push(root(&control, Kind::Control, vec![prerequisite.clone()]));
        roots.push(root(&resource, Kind::Resource, vec![]));
        roots.push(root(
            &prerequisite,
            Kind::External,
            if name == "audit" || disjoint {
                vec![]
            } else {
                vec!["shared-circuit".into()]
            },
        ));
        let tenant = if name == "orders" { "training" } else { name };
        let controller = if name == "orders" {
            "controller".into()
        } else {
            format!("{name}-controller")
        };
        services.push(Service {
            id: name.into(),
            scope: cohorts::Scope {
                tenant: tenant.into(),
                network: "Training".into(),
                realm: "Blue".into(),
                site: "West".into(),
            },
            incarnation: "v1".into(),
            environment: "synthetic".into(),
            owner: "service-owner".into(),
            controller,
            workflow: if name == "orders" {
                "reviewed-job".into()
            } else {
                format!("{name}-job")
            },
            purpose: "repair".into(),
            policy: "review-policy-1".into(),
            reviewers: vec![format!("{name}-reviewer-1"), format!("{name}-reviewer-2")],
            quorum: 2,
            required: vec![membership, control, resource],
        });
    }
    Input {
        services,
        roots,
        events: vec![],
    }
}

fn capture(s: &Service, member: &str, end: u64, stable: bool) -> Result<change::Check> {
    let mut data = cohorts::example_for("baseline", &s.scope.tenant)?;
    data.question.id.clone_from(&s.id);
    data.question.service.clone_from(&s.id);
    for (cut, tick) in [(&mut data.a, end - 1), (&mut data.b, end)] {
        cut.root.id = format!("{}-{tick}", s.id);
        cut.root.utc_seconds = tick;
        cut.rules[0].from_utc = 0;
        let page = &mut cut
            .inventory
            .as_mut()
            .context("missing example inventory")?
            .pages[0];
        page.root.clone_from(&cut.root);
        page.cut = format!("cut-{}", cut.root.id);
        page.rows[0].key.id = member.into();
        page.rows[0].witness = format!("member-{member}-{tick}");
        if stable {
            let mut retained = page.rows[0].clone();
            retained.key.id = "Fixed".into();
            retained.witness = format!("member-fixed-{tick}");
            page.rows.push(retained);
        }
    }
    data.question.roots = [data.a.root.clone(), data.b.root.clone()];
    Ok(change::Check::Cohorts(Box::new(data)))
}

fn approve(input: &mut change::Input, tick: u64) -> Result<()> {
    let record = change::evaluate(input)?.record;
    let c = &input.plan.context;
    for reviewer in &c.reviewers {
        input.decisions.push(change::Decision {
            id: format!("vote-{reviewer}-{tick}"),
            reviewer: reviewer.clone(),
            policy: c.policy.clone(),
            purpose: c.purpose.clone(),
            record: record.clone(),
            action: change::Action::Approve,
            at: tick,
            until: 120,
        });
    }
    Ok(())
}

fn read(d: &change::Dependency, at: u64) -> change::Read {
    change::Read {
        dependency: d.id.clone(),
        issuer: d.issuer.clone(),
        revision: d.revision.clone(),
        at,
        known: at + 1,
        expires: 140,
        evidence: format!("read-{}-{at}", d.id),
    }
}

fn proposal(s: &Service, graph: &scope::Graph<'_>, stable: bool) -> Result<change::Input> {
    let mut input = change::example("baseline")?;
    input.decisions.clear();
    let p = &mut input.plan;
    p.context.branch.clone_from(&s.id);
    p.context.tenant.clone_from(&s.scope.tenant);
    p.context.controller.clone_from(&s.controller);
    p.context.intent = graph.intent(s)?;
    p.context.reviewers.clone_from(&s.reviewers);
    input.current.controller.clone_from(&s.controller);
    input.current.intent.clone_from(&p.context.intent);
    p.baseline.card.tenant.clone_from(&s.scope.tenant);
    p.proposed.card.tenant.clone_from(&s.scope.tenant);
    for step in &mut p.observation_plan.steps {
        step.scope.controller.clone_from(&s.controller);
        step.scope.workflow.clone_from(&s.workflow);
        for subject in &mut step.subjects {
            subject.terminal.clone_from(&s.id);
        }
    }
    for t in &mut p.targets {
        t.inherited = vec![format!("{}-guard", s.id)];
    }
    p.reservations.truncate(1);
    p.reservations[0].resource = format!("{}-uplink", s.id);
    p.reservations[0].owner.clone_from(&s.id);
    p.reservations[0].id = format!("claim-{}", s.id);
    p.checks = vec![capture(s, "Y", 1, stable)?];
    let membership = scope::population(s, p, 6)?.1;
    p.dependencies = graph
        .reach(s)
        .into_iter()
        .map(|r| {
            Ok(change::Dependency {
                id: r.id.clone(),
                issuer: r.issuer.clone(),
                revision: scope::modeled(p, r, &membership)?.unwrap_or_else(|| "v1".into()),
                valid_from: 0,
                valid_until: 150,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    input.current.reads = p.dependencies.iter().map(|d| read(d, 3)).collect();
    approve(&mut input, 5)?;
    Ok(input)
}

fn replace_member(
    s: &Service,
    input: &mut change::Input,
    member: &str,
    at: u64,
    stable: bool,
) -> Result<()> {
    let parent = change::evaluate(input)?.record;
    let p = &mut input.plan;
    p.context.generation += 1;
    p.context.parent = parent;
    p.observation_plan.sealed_at = at - 1;
    for step in &mut p.observation_plan.steps {
        step.scope.epoch = p.context.generation;
    }
    p.checks = vec![capture(s, member, at - 2, stable)?];
    let membership = scope::population(s, p, at)?.1;
    let d = p
        .dependencies
        .iter_mut()
        .find(|d| d.id == format!("{}-members", s.id))
        .context("membership")?;
    d.revision = membership;
    input.current.reads.push(read(d, at - 2));
    input.current.generation = p.context.generation;
    input.current.parent.clone_from(&p.context.parent);
    Ok(())
}

pub fn example(name: &str) -> Result<Input> {
    ensure!(CASES.contains(&name), "unknown service history");
    let disjoint = name == "disjoint-restored";
    let mut data = manifest(name.starts_with("shared-"), disjoint);
    let graph = scope::Graph::validate(&data)?;
    let mut proposals = data
        .services
        .iter()
        .map(|s| proposal(s, &graph, disjoint && s.id == "billing"))
        .collect::<Result<Vec<_>>>()?;
    if name == "missing-evidence" {
        proposals[1]
            .current
            .reads
            .retain(|r| r.dependency != "billing-admission");
    }
    if name == "ambiguous-evidence" {
        let mut conflict = proposals[1]
            .current
            .reads
            .iter()
            .find(|r| r.dependency == "billing-admission")
            .context("missing example prerequisite")?
            .clone();
        conflict.revision = "v2".into();
        conflict.evidence = "conflicting-cut".into();
        proposals[1].current.reads.push(conflict);
    }
    let original = change::evaluate(&proposals[0])?;
    let mut facts = Some(change::measurement_form(
        &original,
        if name == "pending-owner" {
            "pending-owner"
        } else {
            "baseline"
        },
    )?);
    let mut cuts = vec![("approved", 6), ("observed", 100)];
    match name {
        "member-changed" | "member-restored" | "disjoint-restored" | "fresh-approval" => {
            cuts.push(("changed", 104));
            if name != "member-changed" {
                cuts.push(("restored", 110));
            }
            if name == "fresh-approval" {
                cuts.push(("reviewed", 115));
            }
        }
        "shared-change" | "shared-restored" => {
            cuts.push(("circuit-changed", 104));
            if name == "shared-restored" {
                cuts.push(("circuit-restored", 110));
            }
        }
        _ => {}
    }
    let mut previous = None;
    for (id, at) in cuts {
        let mut services = vec![];
        for (s, input) in data.services.iter().zip(&mut proposals) {
            let mut new_review = id == "approved";
            if s.id == "billing" {
                if id == "changed" || id == "restored" {
                    replace_member(
                        s,
                        input,
                        if id == "changed" { "Z" } else { "Y" },
                        at,
                        disjoint,
                    )?;
                    new_review = true;
                } else if id == "reviewed" {
                    approve(input, 112)?;
                    new_review = true;
                }
            }
            if id.starts_with("circuit-")
                && let Some(d) = input
                    .plan
                    .dependencies
                    .iter()
                    .find(|d| d.id == "shared-circuit")
            {
                let mut changed = read(d, at - 2);
                if id == "circuit-changed" {
                    changed.revision = "v2".into();
                }
                input.current.reads.push(changed);
            }
            input.current.now_from = at;
            input.current.now_through = at;
            let review = if new_review {
                Review::Proposal(Box::new(input.clone()))
            } else {
                Review::Continue(input.current.clone())
            };
            let observation = if id == "observed" && s.id == "orders" {
                Some(Observation {
                    reviewed_event: "approved".into(),
                    record: original.record.clone(),
                    facts: facts.take().context("duplicate observation")?,
                })
            } else {
                None
            };
            services.push(State {
                service: s.id.clone(),
                review,
                observation,
            });
        }
        let event = Event {
            id: id.into(),
            at,
            previous,
            services,
        };
        previous = Some(fingerprint(&(
            "s3-service-frame/1",
            &data.services,
            &data.roots,
            &event,
        ))?);
        data.events.push(event);
    }
    Ok(data)
}
