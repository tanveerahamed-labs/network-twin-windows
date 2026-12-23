use super::*;
use capacity::{
    Check, Interval,
    Position::{Reject, Server},
    SupplyUse,
};

fn run(input: &Input) -> Result<Report> {
    evaluate(input, schedule::Options::default(), &AtomicBool::new(false))
}
fn check(name: &str) -> Result<Report> {
    run(&example(name)?)
}

#[test]
fn independent_is_not_an_optimized_split() -> Result<()> {
    let split = check("forced")?;
    assert_eq!(
        (split.current, split.robust, split.prescribed),
        (Clear, Clear, Clear)
    );
    assert_eq!(split.rows.len(), 2);
    let independent = check("independent")?;
    assert_eq!((independent.current, independent.existence), (Block, Clear));
    assert_eq!(
        independent
            .rows
            .iter()
            .map(|r| r.result)
            .collect::<Vec<_>>(),
        [Block, Clear, Clear, Block]
    );
    let collision = &independent.rows[0];
    assert_eq!(collision.selection.loads[0].peak, 120);
    assert_eq!(collision.selection.loads[0].usable, Some(100));
    assert_eq!(collision.selection.loads[0].contributors, [0, 1]);
    assert_eq!(collision.members[0].member.as_deref(), Some("A-1"));
    assert_eq!(
        independent.rows[2].members[0].member.as_deref(),
        Some("B-2")
    );
    let unknown = check("uncertain")?;
    assert_eq!(
        (unknown.current, unknown.robust, unknown.existence),
        (Hold, Block, Clear)
    );
    Ok(())
}

#[test]
fn distinct_network_and_capacity_failure_witnesses() -> Result<()> {
    let overloaded = check("overloaded")?;
    assert_eq!(
        (
            overloaded.current,
            overloaded.all_branches,
            overloaded.existence
        ),
        (Block, Clear, Block)
    );
    assert_eq!(overloaded.rows[0].network, Clear);
    let lost = check("lost-branch")?;
    assert_eq!(
        (lost.current, lost.controls, lost.existence),
        (Block, Clear, Block)
    );
    for row in &lost.rows {
        assert_eq!((row.selection.capacity, row.network), (Check::Pass, Block));
        for m in &row.members {
            assert_eq!(
                m.verdict,
                if m.subject == Some(flow::Subject::B) {
                    Block
                } else {
                    Clear
                }
            );
        }
    }
    // No single admissible vector succeeds. AA works only for the network
    // and AB works only for capacity.
    let mut i = example("lost-branch")?;
    i.capacity.scope.as_mut().unwrap().implementations[0].permitted =
        vec![vec![Server(0), Server(0)], vec![Server(0), Server(1)]];
    let r = run(&i)?;
    assert_eq!(
        (r.rows[0].network, r.rows[1].selection.capacity, r.existence),
        (Clear, Check::Pass, Block)
    );
    Ok(())
}

#[test]
fn independent_controls_survive_removal_of_a_branch() -> Result<()> {
    let bypass = check("bypass")?;
    assert_eq!(
        (bypass.current, bypass.all_branches, bypass.prescribed),
        (Clear, Block, Block)
    );
    let broad = check("broad")?;
    assert_eq!(
        (broad.delivery, broad.controls, broad.current),
        (Clear, Block, Block)
    );
    let mut i = example("bypass")?;
    i.network.card.unknown_guest_control = true;
    assert_eq!(run(&i)?.current, Hold);
    i.network = flow::example("missing-g", flow::Profile::Card)?;
    assert_eq!(run(&i)?.current, Block);
    i.network = flow::example("lost-b", flow::Profile::Card)?;
    assert_eq!(run(&i)?.current, Clear);
    i.bindings
        .iter_mut()
        .for_each(|b| b.member = i.network.card.b.member.clone());
    assert!(run(&i).is_err());
    Ok(())
}

#[test]
fn linked_observations_do_not_admit_a_cartesian_product() -> Result<()> {
    let mut i = example("correlated")?;
    let r = run(&i)?;
    assert_eq!((r.current, r.robust, r.prescribed), (Clear, Block, Hold));
    assert_eq!(r.groups.len(), 4);
    assert_eq!(r.groups.iter().filter(|g| g.installed).count(), 2);
    assert!(r.groups.iter().all(|g| g.flow_world == g.evidence));
    if let Pairing::Linked { pairs } = &mut i.pairing {
        pairs.pop();
    }
    assert!(run(&i).is_err());
    i.pairing = Pairing::Independent {};
    assert_eq!(run(&i)?.current, Hold);
    Ok(())
}

#[test]
fn scope_incompleteness_never_reverses_a_known_failure() -> Result<()> {
    let mut i = example("forced")?;
    i.capacity.scope.as_mut().unwrap().implementations[0].complete = false;
    assert_eq!(run(&i)?.current, Hold);
    i.capacity.servers[1].reserve = 50;
    assert_eq!(run(&i)?.current, Block);
    i.capacity.aggregate_complete = false;
    assert_eq!(run(&i)?.current, Block);
    i.capacity.acceptance_generation += 1;
    let r = run(&i)?;
    assert_eq!(r.current, Hold);
    assert_eq!(r.rows[0].selection.loads[1].usable, None);
    let rejection = check("rejected")?;
    assert_eq!((rejection.current, rejection.existence), (Block, Clear));
    assert_eq!(rejection.rows[0].selection.positions[1], Reject);
    assert!(rejection.rows[0].members[1].member.is_none());
    Ok(())
}

#[test]
fn shared_pool_and_release_guarantee() -> Result<()> {
    let r = check("shared")?;
    assert_eq!(r.current, Block);
    assert_eq!(r.rows[0].selection.loads.len(), 1);
    assert_eq!(r.rows[0].selection.loads[0].peak, 120);
    let mut i = example("overloaded")?;
    i.capacity.requests[1].interval = Interval { start: 10, end: 20 };
    assert_eq!(run(&i)?.current, Clear);
    i.capacity.requests[0].release_verified = false;
    let r = run(&i)?;
    assert_eq!((r.current, r.robust), (Hold, Block));
    Ok(())
}

#[test]
fn historical_and_wrong_authority_snapshots_never_enter_the_join() -> Result<()> {
    let mut i = example("forced")?;
    let scope = i.capacity.scope.as_mut().unwrap();
    let mut past = capacity::Snapshot {
        authority: scope.authority.clone(),
        at: scope.at - 1,
        generation: i.capacity.generation - 1,
        servers: i.capacity.servers.clone(),
    };
    past.servers[0].capacity = 0;
    scope.before = Some(past.clone());
    past.authority = "other".into();
    scope.alternatives.push(past);
    let r = run(&i)?;
    assert_eq!((r.current, r.rows.len()), (Clear, 2));
    let supply = &r.basis.as_ref().unwrap().supply;
    assert_eq!(
        (supply[1].status, supply[2].status),
        (SupplyUse::WrongAuthority, SupplyUse::Historical)
    );
    assert!(r.rows.iter().all(|w| w.evidence == 0));
    Ok(())
}

#[test]
fn aggregate_restriction_is_a_constant_projection() -> Result<()> {
    let mut i = example("shared")?;
    i.capacity.aggregate_authorized = false;
    let r = run(&i)?;
    i.capacity.requests[1].tenant = "withheld".into();
    i.capacity.servers.clear();
    i.network.policies.clear();
    i.capacity.scope = None;
    assert_eq!(r, run(&i)?);
    assert_eq!((r.current, r.robust, r.units), (Hold, Hold, 0));
    assert!(r.rows.is_empty() && r.basis.is_none() && r.network_worlds.is_empty());
    Ok(())
}

#[test]
fn binding_identity_and_dispatch_are_data_driven() -> Result<()> {
    let mut i = example("lost-branch")?;
    i.capacity.servers[0].capacity = 120;
    i.capacity.scope.as_mut().unwrap().implementations[0].permitted =
        vec![vec![Server(0), Server(0)]];
    assert_eq!(run(&i)?.current, Clear);
    std::mem::swap(&mut i.network.card.a.member, &mut i.network.card.b.member);
    i.network
        .support
        .actual_b
        .clone_from(&i.network.card.b.member);
    i.network
        .support
        .reviewed_b
        .clone_from(&i.network.card.b.member);
    assert_eq!(run(&i)?.current, Block);
    i.bindings[0].physical_id = "different".into();
    assert!(run(&i).is_err());
    let mut i = example("forced")?;
    i.capacity.requests[1] = i.capacity.requests[0].clone();
    assert!(run(&i).is_err());
    i.capacity.scope.as_mut().unwrap().implementations[0].permitted =
        vec![vec![Server(0), Server(0)]];
    let r = run(&i)?;
    assert_eq!(r.rows[0].selection.loads[0].peak, 60);
    Ok(())
}

#[test]
fn interrupted_rows_retain_failures_and_cannot_prove_missing_ones() -> Result<()> {
    let short = schedule::Options {
        interrupt_after: Some(6),
        ..Default::default()
    };
    let i = example("forced")?;
    let r = evaluate(&i, short, &AtomicBool::new(false))?;
    assert_eq!(
        (r.current, r.complete, r.rows.len(), r.units),
        (Hold, false, 1, 6)
    );
    let r = evaluate(&example("independent")?, short, &AtomicBool::new(false))?;
    assert_eq!((r.current, r.complete, r.rows.len()), (Block, false, 1));
    assert_eq!(evaluate(&i, short, &AtomicBool::new(true))?.units, 0);
    Ok(())
}

#[test]
fn joint_work_and_input_size_are_bounded() -> Result<()> {
    let mut i = example("independent")?;
    i.network = flow::example("withheld", flow::Profile::Card)?;
    let scope = i.capacity.scope.as_mut().unwrap();
    for n in 0..16 {
        scope.alternatives.push(capacity::Snapshot {
            authority: scope.authority.clone(),
            at: scope.at - n,
            generation: i.capacity.generation,
            servers: i.capacity.servers.clone(),
        });
    }
    assert!(
        run(&i)
            .unwrap_err()
            .to_string()
            .contains("joint evaluation limit")
    );
    i.network.card.tenant = "a".repeat(150_000);
    assert!(
        run(&i)
            .unwrap_err()
            .to_string()
            .contains("cohort input limit")
    );
    Ok(())
}

#[test]
fn canonical_reports_across_workers_and_json() -> Result<()> {
    for &name in CASES {
        let i = example(name)?;
        let reference = run(&i)?;
        assert!(reference.complete);
        assert_eq!(
            reference,
            serde_json::from_slice::<Report>(&serde_json::to_vec(&reference)?)?
        );
        let other = evaluate(
            &i,
            schedule::Options {
                workers: 4,
                delay_first: true,
                ..Default::default()
            },
            &AtomicBool::new(false),
        )?;
        assert_eq!(reference, other);
        let mut json = serde_json::to_value(&i)?;
        json["answer"] = serde_json::json!("clear");
        assert!(serde_json::from_value::<Input>(json).is_err());
        let mut report = serde_json::to_value(&reference)?;
        report["unexpected"] = serde_json::json!(true);
        assert!(serde_json::from_value::<Report>(report).is_err());
    }
    assert!(example("missing").is_err());
    Ok(())
}

#[test]
fn selected_delivery_is_separate_from_a_named_rule() -> Result<()> {
    let mut i = example("forced")?;
    i.network.card.requirements.push(flow::Enforcement {
        subject: flow::Subject::A,
        hook: flow::Hook::Ingress,
        phase: flow::Phase::Syn,
        rule: "another-permit".into(),
        action: flow::Act::Permit,
    });
    let r = run(&i)?;
    assert_eq!((r.delivery, r.controls, r.current), (Clear, Block, Block));
    assert!(
        r.rows
            .iter()
            .all(|s| s.network == Clear && s.delivery == Clear && s.result == Block)
    );
    Ok(())
}
#[test]
fn control_failure_survives_a_short_prefix() -> Result<()> {
    let mut i = example("forced")?;
    i.network.card.guest_rule = "different-rule".into();
    for budget in [3, 4, 5] {
        let r = evaluate(
            &i,
            schedule::Options {
                budget,
                ..Default::default()
            },
            &AtomicBool::new(false),
        )?;
        assert_eq!(
            (r.controls, r.current, r.prescribed, r.existence),
            (Block, Block, Block, Block)
        );
        assert!(!r.complete);
    }
    let b = example("bypass")?;
    let r = evaluate(
        &b,
        schedule::Options {
            budget: 4,
            ..Default::default()
        },
        &AtomicBool::new(false),
    )?;
    assert_eq!((r.current, r.prescribed), (Hold, Block));
    Ok(())
}
