//! Compare three witnessed configuration descriptions with one explicit
//! rollback target. No evidence about installed state or service health
//! can be manufactured from two matching policy tables.
use crate::{Verdict, fingerprint, flow, schedule};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicBool;

pub const CASES: &[&str] = &[
    "baseline",
    "different-rule",
    "incomplete",
    "changed-assumption",
];
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Root {
    pub id: String,
    pub model: flow::Input,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Input {
    pub original: Root,
    pub intervention: Root,
    pub restore: Root,
    pub intervention_parent: String,
    pub restore_parent: String,
    pub restore_target: String,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub id: String,
    pub revision: String,
    pub configuration: String,
    pub assumptions: String,
    pub complete_configuration: bool,
    pub rule_ids: Vec<String>,
    pub parent: Option<String>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub lineage: [Binding; 3],
    pub restore_target: String,
    pub original: flow::Report,
    pub intervention: flow::Report,
    pub restored: flow::Report,
    pub change: Vec<flow::Change>,
    pub return_to_original: Vec<flow::Change>,
    pub same_assumptions: bool,
    pub configuration_restored: Verdict,
    pub predicate_equivalence: Verdict,
    pub technical: Verdict,
    pub installation: Verdict,
    pub service_recovery: Verdict,
    pub owner_acceptance: Verdict,
    pub reason: String,
    pub next_steps: Vec<String>,
}
fn bind(root: &Root, r: &flow::Report, parent: Option<String>) -> Result<Binding> {
    let input = root.model.canonical()?;
    // Learned-at and edition identify evidence, not an effective instruction.
    // Complete policy identity still includes attachment and rule identity.
    let mut effective = input
        .policies
        .iter()
        .filter(|p| {
            p.realm == flow::Realm::W
                && p.learned <= input.cutoff
                && p.from <= input.at
                && input.at < p.until
                && r.coverage
                    .iter()
                    .any(|h| h.hook == p.hook && h.device == p.device && h.interface == p.interface)
        })
        .collect::<Vec<_>>();
    effective.sort_by_key(|p| p.hook);
    let configuration = fingerprint(
        &effective
            .iter()
            .map(|p| (p.realm, p.hook, &p.device, &p.interface, &p.rules, p.tail))
            .collect::<Vec<_>>(),
    )?;
    let rule_ids = effective
        .into_iter()
        .flat_map(|p| {
            p.rules
                .iter()
                .map(move |v| format!("{:?}/{}:{}:{}", p.hook, v.chain, v.order, v.id))
        })
        .collect();
    let mut card = r.card.clone();
    card.variants.clear();
    card.unknown_guest_control = false;
    let assumptions = fingerprint(&(r.realm, r.profile, r.at, r.cutoff, card, &r.prerequisites))?;
    let complete_configuration = r.coverage.iter().all(|h| {
        h.revisions.len() == 1 && matches!(h.tail, Some(flow::Tail::Deny | flow::Tail::Permit))
    }) && r.card.variants.is_empty()
        && r.card.unknown_prefix.is_none()
        && !r.card.unknown_guest_control
        && input
            .policies
            .iter()
            .filter(|p| {
                r.coverage.iter().any(|h| {
                    p.realm == flow::Realm::W
                        && h.hook == p.hook
                        && h.revisions.contains(&p.revision)
                })
            })
            .all(|p| p.rules.iter().all(|v| v.uncertain_match.is_none()));
    Ok(Binding {
        id: root.id.clone(),
        revision: r.revision.clone(),
        configuration,
        assumptions,
        complete_configuration,
        rule_ids,
        parent,
    })
}
pub fn evaluate(i: &Input, opts: schedule::Options, cancel: &AtomicBool) -> Result<Report> {
    let a = &i.original;
    let b = &i.intervention;
    let c = &i.restore;
    ensure!(
        [a, b, c].iter().all(|v| crate::valid_id(&v.id))
            && a.id != b.id
            && b.id != c.id
            && a.id != c.id
            && i.intervention_parent == a.id
            && i.restore_parent == b.id
            && i.restore_target == a.id,
        "inconsistent restoration lineage"
    );
    let original = flow::evaluate(&a.model, None, opts, cancel)?;
    let intervention = flow::evaluate(&b.model, None, opts, cancel)?;
    let restored = flow::evaluate(&c.model, None, opts, cancel)?;
    let change = flow::compare(&original, &intervention)?;
    let return_to_original = flow::compare(&original, &restored)?;
    let one = bind(a, &original, None)?;
    let two = bind(b, &intervention, Some(one.revision.clone()))?;
    let three = bind(c, &restored, Some(two.revision.clone()))?;
    let same_assumptions =
        one.assumptions == two.assumptions && one.assumptions == three.assumptions;
    let configuration_restored = if !(one.complete_configuration && three.complete_configuration) {
        Verdict::Hold
    } else if one.configuration == three.configuration {
        Verdict::Clear
    } else {
        Verdict::Block
    };
    let predicate_equivalence = if same_assumptions {
        flow::joint_equivalence(&original, &restored, &return_to_original)
    } else {
        Verdict::Hold
    };
    let technical = restored.decision;
    let reason=match (configuration_restored,technical){
        (Verdict::Clear,Verdict::Block)=>"The effective configuration matches the original. A required network property still fails.",
        (Verdict::Clear,_)=>"The effective configuration matches the original. Service recovery needs a separate observation.",
        (Verdict::Hold,_)=>"Incomplete or disputed control evidence prevents an exact restoration claim.",
        (Verdict::Block,_)=>"The effective control identities or actions differ from the original.",
    }.to_owned();
    let mut next_steps = vec![
        "Verify the actual installed revision independently.".into(),
        "Check service performance, outstanding operations and owner acceptance.".into(),
    ];
    if !same_assumptions {
        next_steps.insert(
            0,
            "Reconcile changes in external assumptions before comparing predicates.".into(),
        )
    }
    Ok(Report {
        lineage: [one, two, three],
        restore_target: original.revision.clone(),
        original,
        intervention,
        restored,
        change,
        return_to_original,
        same_assumptions,
        configuration_restored,
        predicate_equivalence,
        technical,
        installation: Verdict::Hold,
        service_recovery: Verdict::Hold,
        owner_acceptance: Verdict::Hold,
        reason,
        next_steps,
    })
}
pub fn example(name: &str) -> Result<Input> {
    ensure!(CASES.contains(&name), "unknown restore example");
    let original = Root {
        id: "first".into(),
        model: flow::example("baseline", flow::Profile::Card)?,
    };
    let intervention = Root {
        id: "trial".into(),
        model: flow::example("narrow", flow::Profile::Card)?,
    };
    let mut restore = Root {
        id: "restoration".into(),
        model: original.model.clone(),
    };
    for p in &mut restore.model.policies {
        if p.realm == flow::Realm::W && p.hook == flow::Hook::ReturnEgress {
            p.revision = "h-3".into();
            if name == "different-rule" {
                p.rules[0].id = "replacement".into();
            }
            if name == "incomplete" {
                p.tail = flow::Tail::Missing;
            }
        }
    }
    if name == "changed-assumption" {
        restore.model.support.path_a = flow::Presence::Unknown;
    }
    Ok(Input {
        original,
        intervention,
        restore,
        intervention_parent: "first".into(),
        restore_parent: "trial".into(),
        restore_target: "first".into(),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_restore_can_recreate_a_failure() {
        let check = |n| {
            evaluate(
                &example(n).unwrap(),
                schedule::Options::default(),
                &AtomicBool::new(false),
            )
            .unwrap()
        };
        let r = check("baseline");
        assert_eq!(r.configuration_restored, Verdict::Clear);
        assert_ne!(r.original.revision, r.restored.revision);
        assert_eq!(r.predicate_equivalence, Verdict::Clear);
        assert_eq!(r.intervention.decision, Verdict::Clear);
        assert_eq!(r.technical, Verdict::Block);
        assert_eq!(
            (r.installation, r.service_recovery, r.owner_acceptance),
            (Verdict::Hold, Verdict::Hold, Verdict::Hold)
        );
        let d = check("different-rule");
        assert_eq!(
            (d.configuration_restored, d.predicate_equivalence),
            (Verdict::Block, Verdict::Clear)
        );
        assert_eq!(check("incomplete").configuration_restored, Verdict::Hold);
        assert_eq!(
            check("changed-assumption").predicate_equivalence,
            Verdict::Hold
        );
    }
    #[test]
    fn prior_root_is_mandatory() {
        let mut i = example("baseline").unwrap();
        i.restore_target = i.intervention.id.clone();
        assert!(evaluate(&i, schedule::Options::default(), &AtomicBool::new(false)).is_err());
    }
}
