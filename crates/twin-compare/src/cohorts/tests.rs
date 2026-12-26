use super::*;

#[test]
fn every_example_roundtrips() -> Result<()> {
    for name in CASES {
        let input = example(name)?;
        let report = evaluate(&input)?;
        assert_eq!(input, serde_json::from_slice(&serde_json::to_vec(&input)?)?);
        assert_eq!(
            report,
            serde_json::from_slice(&serde_json::to_vec(&report)?)?
        );
        assert_eq!(report, evaluate(&input)?);
        let mut ids = BTreeSet::new();
        for f in &report.findings {
            assert!(ids.insert(&f.id) && f.id.len() <= 96 && f.id.is_ascii());
        }
        assert_eq!(
            report.decision,
            Verdict::all(report.findings.iter().map(|f| f.verdict)),
            "{name}"
        );
    }
    Ok(())
}

fn case(name: &str) -> Report {
    evaluate(&example(name).unwrap()).unwrap()
}
fn page(c: &mut Capture) -> &mut Page {
    &mut c.inventory.as_mut().unwrap().pages[0]
}
fn row(c: &mut Capture) -> &mut Row {
    &mut page(c).rows[0]
}
fn deliver(c: &mut Capture) {
    let mut k = row(c).key.clone();
    k.id = "Orders".into();
    row(c).steps[0].action = Action::Deliver(k);
}

#[test]
fn equal_count_swap_retains_history_and_catches_the_new_exposure() {
    let r = case("changed-selector");
    assert_eq!(r.decision, Verdict::Block);
    let (a, b) = (&r.cells[1], &r.cells[3]);
    assert_eq!(a.population.lower.len(), b.population.lower.len());
    assert_ne!(a.population.lower, b.population.lower);
    assert!(r.comparisons[1].losses.feasible.is_empty());
    let changes = &r.comparisons[1].changes;
    assert!(
        changes
            .iter()
            .any(|d| d.key.id == "Y" && d.left && d.lost_check)
    );
    assert!(
        changes
            .iter()
            .any(|d| d.key.id == "X" && d.entered && d.newly_exposed)
    );
    assert!(
        r.findings
            .iter()
            .any(|f| f.subject.ends_with("/Y@v1") && f.verdict == Verdict::Hold)
    );
}

#[test]
fn incarnation_replacement_does_not_inherit_a_deviation() {
    let mut i = example("expired-deviation").unwrap();
    i.deviations[0].until_utc = 900;
    row(&mut i.b).key.incarnation = "v2".into();
    let r = evaluate(&i).unwrap();
    assert!(
        r.cells[3].worlds[0].observations[0]
            .active_deviations
            .is_empty()
    );
    assert_eq!(r.comparisons[1].changes.len(), 2);
    assert_eq!(r.episodes.len(), 2);
    assert_eq!(r.episodes[0].gaps, vec![i.b.root]);
    assert!(r.episodes[0].verified_repair.is_none());
}

#[test]
fn paired_feasibility_filters_a_shared_uncertainty_screen_hit() {
    let r = case("shared-unknown");
    let p = &r.comparisons[1];
    assert_eq!(p.losses.investigate[0].id, "X");
    assert!(p.losses.feasible.is_empty() && p.gains.feasible.is_empty());
    assert_eq!(r.decision, Verdict::Clear);
    let r = case("conditional-regression");
    let p = &r.comparisons[1];
    assert_eq!(p.losses.feasible[0].assignments, vec![1]);
    assert!(p.losses.definite.is_empty());
    assert_eq!(r.decision, Verdict::Hold);
}

#[test]
fn complementary_failures_block_jointly_without_a_fabricated_individual_failure() {
    let mut i = example("conditional-regression").unwrap();
    deliver(&mut i.b);
    for cap in [&mut i.a, &mut i.b] {
        row(cap).member_if = Condition::When {
            variable: "shared-group".into(),
            equals: false,
        };
    }
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Verdict::Block);
    assert_eq!(r.cells[3].count_lower, 1);
    assert_eq!(r.cells[3].count_upper, Some(1));
    assert!(r.cells[3].population.lower.is_empty());
    assert_eq!(
        r.findings
            .iter()
            .filter(|f| f.verdict == Verdict::Block)
            .count(),
        1
    );
    assert_eq!(
        r.findings
            .iter()
            .find(|f| f.verdict == Verdict::Block)
            .unwrap()
            .id,
        "cohort.joint"
    );
}

#[test]
fn reader_drift_does_not_create_capture_regressions() {
    let r = case("reader-drift");
    assert_eq!(r.cells.len(), 4);
    for axis in &r.comparisons[0..2] {
        assert!(
            axis.losses.feasible.is_empty()
                && axis.gains.feasible.is_empty()
                && axis.changes.is_empty()
        );
    }
    for axis in &r.comparisons[2..4] {
        assert_eq!(axis.losses.definite.len(), 1);
        assert!(axis.changes[0].changed_outcome);
        assert_eq!(axis.changes[0].first_changed_step, Some(0));
        assert_eq!(
            axis.changes[0].first_changed_control,
            Some(Control::Ingress)
        );
    }
    let r = case("lost-reader");
    assert_eq!(r.decision, Verdict::Hold);
    assert!(r.comparisons[0].complete && r.comparisons[2].complete);
    assert!(!r.comparisons[1].complete && !r.comparisons[3].complete);
    assert!(r.comparisons[1].changes[0].unobservable);
}

#[test]
fn first_material_stage_and_terminal_are_separate_from_line_numbers() {
    let mut i = example("changed-control").unwrap();
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Verdict::Block);
    let d = &r.comparisons[1].changes[0];
    assert!(d.changed_control && !d.changed_outcome);
    assert_eq!(d.first_changed_step, Some(0));
    row(&mut i.b).steps[0].control = Control::Ingress;
    row(&mut i.b).steps[0].line += 100;
    let r = evaluate(&i).unwrap();
    assert!(r.comparisons[1].changes.is_empty());
    assert_eq!(r.decision, Verdict::Clear);
    let r = case("wrong-terminal");
    assert!(r.comparisons[1].changes[0].wrong_terminal);
    assert_eq!(r.decision, Verdict::Block);
}

#[test]
fn only_a_stable_complete_cut_can_demonstrate_absence() {
    for (name, coverage, count) in [
        ("baseline", Coverage::Admitted, 1),
        ("empty-inventory", Coverage::Empty, 0),
        ("partial-inventory", Coverage::Partial, 1),
        ("invisible", Coverage::Invisible, 0),
        ("moving-pages", Coverage::MovingPages, 0),
    ] {
        let r = case(name);
        let c = &r.cells[3];
        assert_eq!(c.coverage, coverage);
        assert_eq!(c.population.lower.len(), count);
        assert_eq!(c.population.open, !coverage.complete());
        assert_eq!(c.count_lower, count);
        assert_eq!(c.count_upper, coverage.complete().then_some(count));
        if name != "baseline" {
            assert_eq!(r.decision, Verdict::Hold);
        }
    }
    let mut i = example("baseline").unwrap();
    page(&mut i.b).root = i.a.root.clone();
    let r = evaluate(&i).unwrap();
    assert_eq!(r.cells[3].coverage, Coverage::StalePage);
    assert!(r.cells[3].population.lower.is_empty());
    assert_eq!(r.decision, Verdict::Hold);
    i.b.root.id = "substitute".into();
    assert!(evaluate(&i).is_err());
}

#[test]
fn zero_targets_inheritance_conflict_and_expiry() {
    assert_eq!(case("zero-targets").decision, Verdict::Hold);
    let r = case("inherited-rule");
    assert!(r.comparisons[1].policy_changed);
    assert!(r.comparisons[1].changes.is_empty());
    assert_eq!(r.decision, Verdict::Block);
    assert_eq!(case("conflicting-rules").decision, Verdict::Hold);
    let mut i = example("inherited-rule").unwrap();
    i.b.rules[1].until_utc = i.b.root.utc_seconds;
    assert_eq!(evaluate(&i).unwrap().decision, Verdict::Clear);
    i.question.expires_utc = i.b.root.utc_seconds;
    assert_eq!(evaluate(&i).unwrap().decision, Verdict::Hold);
    let r = case("expired-deviation");
    assert_eq!(
        r.cells[1].worlds[0].observations[0].active_deviations,
        ["temporary"]
    );
    assert_eq!(
        r.cells[3].worlds[0].observations[0].expired_deviations,
        ["temporary"]
    );
    assert_eq!(r.decision, Verdict::Block);
}

#[test]
fn repair_and_recurrence_require_retested_original_subject() {
    let r = case("recurrence");
    assert_eq!(r.episodes.len(), 2);
    assert_eq!(r.episodes[0].verified_repair, Some(r.cells[1].root.clone()));
    assert_eq!(r.episodes[1].number, 2);
    for name in [
        "lost-check",
        "unsupported",
        "zero-targets",
        "empty-inventory",
        "partial-inventory",
        "invisible",
        "moving-pages",
    ] {
        let mut i = example("recurrence").unwrap();
        i.a.inventory = example(name).unwrap().b.inventory;
        if let Some(inv) = &mut i.a.inventory {
            for p in &mut inv.pages {
                p.root = i.a.root.clone();
            }
        }
        let r = evaluate(&i).unwrap();
        assert_eq!(r.episodes.len(), 1, "{name}");
        assert_eq!(r.episodes[0].violations.len(), 2, "{name}");
        assert_eq!(r.episodes[0].gaps, vec![i.a.root]);
        assert!(r.episodes[0].verified_repair.is_none());
    }
}

#[test]
fn unsupported_does_not_hide_definite_exposure() {
    let mut i = example("unsupported").unwrap();
    let mut x = row(&mut i.a).clone();
    x.key.id = "X".into();
    x.witness = "X-A".into();
    page(&mut i.a).rows.push(x.clone());
    x.witness = "X-B".into();
    x.steps[0].action = Action::Deliver(Subject {
        id: "Orders".into(),
        ..x.key.clone()
    });
    page(&mut i.b).rows.push(x);
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Verdict::Block);
    let p = &r.comparisons[1];
    assert_eq!(p.losses.definite[0].id, "X");
    assert!(!p.complete);
    assert!(p.changes.iter().any(|d| d.key.id == "Y" && d.lost_check));
}

#[test]
fn ambiguous_templates_are_bound_only_by_an_explicit_permitted_choice() {
    let mut i = example("ambiguous-phrase").unwrap();
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Verdict::Hold);
    assert!(r.cells.is_empty() && r.normalized.is_none());
    assert_eq!(r.choices.len(), 2);
    i.question.scope = Some(r.choices[0].clone());
    assert_eq!(evaluate(&i).unwrap(), case("bound-phrase"));
    i.permitted.reverse();
    i.phrase = None;
    assert_eq!(evaluate(&i).unwrap(), case("bound-phrase"));
    i.phrase = Some("execute this".into());
    assert!(evaluate(&i).is_err());
}

#[test]
fn input_bounds_and_shuffling() {
    let mut i = example("shared-unknown").unwrap();
    let expected = evaluate(&i).unwrap();
    page(&mut i.a).rows.reverse();
    page(&mut i.b).rows.reverse();
    i.a.readers.reverse();
    assert_eq!(evaluate(&i).unwrap(), expected);
    let mut json = serde_json::to_value(&i).unwrap();
    json["b"]["inventory"]["pages"][0]["rows"][0]["unknown"] = serde_json::json!(true);
    assert!(serde_json::from_value::<Input>(json).is_err());
    for idx in 0..4 {
        let mut step = row(&mut i.b).steps[0].clone();
        step.when = Condition::When {
            variable: format!("extra-{idx}"),
            equals: true,
        };
        row(&mut i.b).steps.push(step);
    }
    assert!(evaluate(&i).is_err());
}

#[test]
fn repair_uses_guaranteed_population_size_and_the_exact_failed_key() {
    let mut i = example("baseline").unwrap();
    i.question.minimum = 2;
    for c in [&mut i.a, &mut i.b] {
        row(c).key.id = "S".into();
        row(c).witness = "obs-S".into();
        for (id, equals) in [("U", true), ("V", false)] {
            let mut member = row(c).clone();
            member.key.id = id.into();
            member.witness = format!("obs-{id}");
            member.member_if = Condition::When {
                variable: "p".into(),
                equals,
            };
            page(c).rows.push(member);
        }
    }
    deliver(&mut i.a);
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Verdict::Clear);
    for c in &r.cells {
        assert_eq!(c.count_lower, 2);
        assert_eq!(c.count_upper, Some(2));
        assert_eq!(c.population.lower.len(), 1);
        assert_eq!(c.population.lower[0].id, "S");
    }
    assert_eq!(r.episodes.len(), 1);
    assert_eq!(r.episodes[0].verified_repair, Some(i.b.root.clone()));
    assert!(r.episodes[0].gaps.is_empty());

    // One possible world now has only S. Neither a high upper bound
    // nor S's successful check alone satisfies the saved minimum.
    page(&mut i.b).rows[2].member_if = Condition::When {
        variable: "p".into(),
        equals: true,
    };
    let r = evaluate(&i).unwrap();
    assert_eq!(r.decision, Verdict::Hold);
    assert_eq!(r.cells[3].count_lower, 1);
    assert_eq!(r.cells[3].count_upper, Some(3));
    assert_eq!(r.episodes[0].gaps, vec![i.b.root.clone()]);
    assert!(r.episodes[0].verified_repair.is_none());
}

#[test]
fn a_deficit_is_proved_per_compatible_capture_pair() -> Result<()> {
    let mut input = example("baseline")?;
    input.question.minimum = 2;
    for (cap, side) in [(&mut input.a, true), (&mut input.b, false)] {
        let mut extra = row(cap).clone();
        extra.key.id = "R".into();
        extra.witness = "second-seat".into();
        extra.member_if = Condition::When {
            variable: "season".into(),
            equals: side,
        };
        page(cap).rows.push(extra);
    }
    let opposed = evaluate(&input)?;
    assert_eq!(opposed.decision, Verdict::Block);
    for c in &opposed.cells {
        assert_eq!((c.count_lower, c.count_upper), (1, Some(2)));
    }
    let status = |r: &Report, id: &str| r.findings.iter().find(|f| f.id == id).unwrap().verdict;
    assert_eq!(status(&opposed, "cohort.population"), Verdict::Block);
    assert_eq!(status(&opposed, "cohort.joint"), Verdict::Block);

    let aligned = page(&mut input.a).rows[1].member_if.clone();
    page(&mut input.b).rows[1].member_if = aligned;
    assert_eq!(evaluate(&input)?.decision, Verdict::Hold);
    for cap in [&mut input.a, &mut input.b] {
        page(cap).rows.pop();
    }
    let deficit = evaluate_equivalence(&input)?;
    assert_eq!(status(&deficit, "cohort.population"), Verdict::Block);
    assert_eq!(status(&deficit, "cohort.paired"), Verdict::Hold);
    assert_eq!(deficit.decision, Verdict::Block);
    input.b.inventory = None;
    assert_eq!(evaluate(&input)?.decision, Verdict::Block);
    page(&mut input.a).last = false;
    assert_eq!(evaluate(&input)?.decision, Verdict::Hold);
    Ok(())
}

#[test]
fn the_question_owns_the_minimum_and_its_expiry() -> Result<()> {
    for case in ["baseline", "conflicting-rules"] {
        let mut input = example(case)?;
        input.question.minimum = 2;
        let mut extra = row(&mut input.a).clone();
        extra.key.id = "extra".into();
        extra.witness = "obs-extra".into();
        page(&mut input.a).rows.push(extra);
        if case == "baseline" {
            input.b.rules.clear();
        }
        let report = evaluate(&input)?;
        assert!(matches!(
            report.cells[3].policy,
            Policy::NoActiveRule | Policy::Conflict
        ));
        assert_eq!(report.decision, Verdict::Block);
        page(&mut input.b).last = false;
        assert_eq!(evaluate(&input)?.decision, Verdict::Hold);
        input.question.expires_utc = input.b.root.utc_seconds;
        page(&mut input.a).rows.pop();
        assert_eq!(evaluate(&input)?.decision, Verdict::Hold);
    }
    Ok(())
}

#[test]
fn contested_membership_at_the_minimum_is_not_a_closed_deficit() -> Result<()> {
    let mut input = example("baseline")?;
    input.question.minimum = 2;
    for cap in [&mut input.a, &mut input.b] {
        let mut candidate = row(cap).clone();
        candidate.key.id = "contested".into();
        candidate.witness = "observation-west".into();
        page(cap).rows.push(candidate.clone());
        candidate.role = Role::Staff;
        candidate.witness = "observation-east".into();
        page(cap).rows.push(candidate);
    }
    let r = evaluate(&input)?;
    assert_eq!(r.decision, Verdict::Hold);
    assert_eq!(
        (r.cells[3].count_lower, r.cells[3].count_upper),
        (1, Some(2))
    );
    input.question.minimum = 3;
    assert_eq!(evaluate(&input)?.decision, Verdict::Block);
    Ok(())
}

#[test]
fn duplicate_rows_are_idempotent_and_conflicts_are_local() {
    let mut i = example("changed-selector").unwrap();
    let y = row(&mut i.a).clone();
    page(&mut i.b).rows.push(y.clone());
    let single = evaluate(&i).unwrap();
    assert_eq!(single.decision, Verdict::Block);
    page(&mut i.b).rows.push(y);
    assert_eq!(evaluate(&i).unwrap(), single);
    page(&mut i.b).rows[2].steps[0].action = Action::Unsupported;
    let disputed = evaluate(&i).unwrap();
    assert_eq!(disputed.decision, Verdict::Block);
    assert_eq!(disputed.cells[3].count_lower, 2);
    assert_eq!(
        disputed.cells[3].worlds[0].observations[1].trace.outcome,
        Outcome::ConflictingRows
    );
    assert!(
        disputed
            .findings
            .iter()
            .any(|f| f.subject.ends_with("/Y@v1") && f.verdict == Verdict::Hold)
    );
    assert!(
        disputed.comparisons[1]
            .changes
            .iter()
            .any(|d| d.key.id == "X" && d.newly_exposed)
    );
    page(&mut i.b).rows.reverse();
    assert_eq!(evaluate(&i).unwrap(), disputed);
    page(&mut i.b).rows[0].role = Role::Staff;
    let r = evaluate(&i).unwrap();
    assert_eq!(r.cells[3].count_lower, 1);
    assert_eq!(r.cells[3].count_upper, Some(2));
    assert!(
        !r.comparisons[1]
            .changes
            .iter()
            .any(|d| d.key.id == "Y" && d.left)
    );
}

#[test]
fn invisible_scope_never_contributes_assignment_symbols_or_private_rows() {
    let mut i = example_for("baseline", "T").unwrap();
    i.b.inventory = example_for("baseline", "privateU").unwrap().b.inventory;
    row(&mut i.b).member_if = Condition::When {
        variable: "private-variable".into(),
        equals: false,
    };
    row(&mut i.b).witness = "private-witness".into();
    let r = evaluate(&i).unwrap();
    assert_eq!(r.assignments.len(), 1);
    assert_eq!(r.cells[3].coverage, Coverage::Invisible);
    assert!(!serde_json::to_string(&r).unwrap().contains("private"));
    let foreign = row(&mut i.b).clone();
    let mut i = example_for("baseline", "T").unwrap();
    page(&mut i.b).rows.push(foreign);
    let r = evaluate(&i).unwrap();
    assert_eq!(r.assignments.len(), 1);
    assert_eq!(r.cells[3].coverage, Coverage::Partial);
    assert_eq!(r.cells[3].count_lower, 1);
    assert!(!serde_json::to_string(&r).unwrap().contains("private"));
}

#[test]
fn foreign_terminal_proves_failure_without_echoing_private_values() {
    for legacy in [false, true] {
        let mut i = example_for("wrong-terminal", "T").unwrap();
        let mut terminal = row(&mut i.b).key.clone();
        terminal.scope.site = "private-site".into();
        terminal.id = "private-id".into();
        terminal.incarnation = "private-incarnation".into();
        row(&mut i.b).steps[0].action = if legacy {
            Action::LegacyReceipt(terminal)
        } else {
            Action::Deliver(terminal)
        };
        let r = evaluate(&i).unwrap();
        assert_eq!(r.decision, Verdict::Block);
        assert!(r.comparisons[1].changes[0].wrong_terminal);
        assert_eq!(
            r.cells[3].worlds[0].observations[0].trace.outcome,
            Outcome::RestrictedDelivery
        );
        assert!(!serde_json::to_string(&r).unwrap().contains("private"));
    }
}

#[test]
fn foreign_history_is_not_an_observation_gap_or_assignment() {
    let mut i = example_for("recurrence", "T").unwrap();
    let expected = evaluate(&i).unwrap();
    let mut h = example_for("recurrence", "privateU")
        .unwrap()
        .history
        .remove(0);
    h.root.id = "private-history".into();
    h.root.utc_seconds = 60;
    page(&mut h).root = h.root.clone();
    row(&mut h).member_if = Condition::When {
        variable: "private-observation".into(),
        equals: true,
    };
    i.history.push(h);
    assert_eq!(evaluate(&i).unwrap(), expected);
    for name in CASES {
        let i = example_for(name, "T").unwrap();
        assert!(!serde_json::to_string(&i).unwrap().contains("Example"));
        evaluate(&i).unwrap();
    }
}

fn add_account(c: &mut Capture) -> &mut Row {
    let mut account = row(c).clone();
    account.witness = "second".into();
    account.steps[0].line += 100;
    page(c).rows.push(account);
    page(c).rows.last_mut().unwrap()
}

#[test]
fn repeated_delivery_preserves_the_loss_and_both_source_lines() -> Result<()> {
    let mut i = example("baseline")?;
    deliver(&mut i.b);
    add_account(&mut i.b);
    let r = evaluate(&i)?;
    assert_eq!(r.decision, Verdict::Block);
    let b = &r.cells[3];
    assert_eq!((b.count_lower, b.count_upper), (1, Some(1)));
    let o = &b.worlds[0].observations[0];
    assert!(matches!(&o.trace.outcome, Outcome::Delivered(k) if k.id == "Orders"));
    assert_eq!(o.trace.behavior, Verdict::Block);
    assert_eq!(o.trace.enforcement, Verdict::Clear);
    assert!(!o.source_disagreement);
    assert_eq!(o.witnesses, ["observation-Y", "second"]);
    assert_eq!(
        o.alternatives
            .iter()
            .map(|v| v.trace.steps[0].line)
            .collect::<Vec<_>>(),
        [10, 110]
    );
    for p in &r.comparisons[..2] {
        assert!(p.complete);
        assert_eq!(p.losses.definite.as_slice(), std::slice::from_ref(&o.key));
        assert_eq!(p.losses.feasible[0].assignments, [0]);
        assert!(p.changes[0].newly_exposed && p.changes[0].changed_outcome);
        assert!(!p.changes[0].lost_check && !p.changes[0].changed_control);
    }
    assert_eq!(r.episodes[0].violations, [i.b.root.clone()]);
    assert_eq!(r, serde_json::from_slice(&serde_json::to_vec(&r)?)?);
    page(&mut i.b).rows.reverse();
    assert_eq!(evaluate(&i)?, r);
    for account in &mut page(&mut i.b).rows {
        account.steps[0].action = Action::Deny;
    }
    let closed = evaluate_equivalence(&i)?;
    assert_eq!(closed.decision, Verdict::Clear);
    assert!(closed.comparisons[1].changes.is_empty());
    Ok(())
}

#[test]
fn membership_dispute_cannot_remove_a_pinned_transfer_or_invent_membership() -> Result<()> {
    let mut i = example("baseline")?;
    row(&mut i.a).role = Role::Staff;
    deliver(&mut i.b);
    add_account(&mut i.b).role = Role::Staff;
    let optional = evaluate(&i)?;
    assert_eq!(optional.decision, Verdict::Hold);
    assert!(optional.comparisons[1].losses.definite.is_empty());
    assert!(!optional.comparisons[1].changes[0].newly_exposed);
    i.question.pinned = Some(row(&mut i.a).key.clone());
    let r = evaluate(&i)?;
    assert_eq!(r.decision, Verdict::Block);
    let b = &r.cells[3];
    assert_eq!((b.count_lower, b.count_upper), (0, Some(1)));
    let o = &b.worlds[0].observations[0];
    assert!(o.selection_uncertain && !o.selected);
    assert_eq!(o.trace.technical, Verdict::Block);
    let p = &r.comparisons[1];
    assert!(!p.complete);
    assert_eq!(p.losses.definite.as_slice(), std::slice::from_ref(&o.key));
    assert!(p.changes[0].newly_exposed && !p.changes[0].entered);
    Ok(())
}

#[test]
fn a_disputed_control_does_not_erase_unanimous_behavior() -> Result<()> {
    let mut i = example("baseline")?;
    add_account(&mut i.b).steps[0].name = "other".into();
    let open = evaluate(&i)?;
    assert_eq!(open.decision, Verdict::Hold);
    let o = &open.cells[3].worlds[0].observations[0];
    assert_eq!(o.trace.outcome, Outcome::Denied);
    assert_eq!(o.trace.behavior, Verdict::Clear);
    assert_eq!(o.trace.enforcement, Verdict::Hold);
    assert!(o.source_disagreement && o.trace.steps.is_empty());
    assert_eq!(o.alternatives[1].trace.steps[0].name, "other");
    let d = &open.comparisons[1].changes[0];
    assert!(d.source_disagreement && !d.changed_control && !d.lost_check);
    assert_eq!(d.first_changed_step, None);
    deliver(&mut i.b);
    let action = row(&mut i.b).steps[0].action.clone();
    page(&mut i.b).rows[1].steps[0].action = action;
    for control in [Control::Ingress, Control::Zone] {
        page(&mut i.b).rows[1].steps[0].control = control;
        let r = evaluate(&i)?;
        assert_eq!(r.decision, Verdict::Block);
        assert_eq!(
            r.cells[3].worlds[0].observations[0].trace.behavior,
            Verdict::Block
        );
        let p = &r.comparisons[1];
        assert!(!p.complete && p.changes[0].newly_exposed);
        assert_eq!(p.losses.definite.len(), 1);
    }
    Ok(())
}

#[test]
fn disputed_delivery_holds_but_an_independent_control_failure_still_blocks() -> Result<()> {
    let mut i = example("baseline")?;
    deliver(&mut i.b);
    add_account(&mut i.b).steps[0].action = Action::Deny;
    let r = evaluate(&i)?;
    let o = &r.cells[3].worlds[0].observations[0];
    assert_eq!(r.decision, Verdict::Hold);
    assert_eq!(o.trace.outcome, Outcome::ConflictingRows);
    assert_eq!(o.trace.behavior, Verdict::Hold);
    assert_eq!(o.trace.enforcement, Verdict::Clear);
    let p = &r.comparisons[1];
    assert!(!p.complete && p.changes[0].conflicting_rows);
    assert!(!p.changes[0].newly_exposed && !p.changes[0].changed_outcome);
    assert!(p.losses.definite.is_empty() && p.losses.feasible.is_empty());
    page(&mut i.b).rows.reverse();
    assert_eq!(r, evaluate(&i)?);
    for account in &mut page(&mut i.b).rows {
        account.steps[0].control = Control::Route;
    }
    let blocked = evaluate(&i)?;
    assert_eq!(blocked.decision, Verdict::Block);
    assert_eq!(
        blocked.cells[3].worlds[0].observations[0].trace.enforcement,
        Verdict::Block
    );
    assert_eq!(blocked.comparisons[1].losses.definite.len(), 1);
    Ok(())
}

#[test]
fn different_receipts_can_prove_delivery_without_agreeing_on_a_terminal() -> Result<()> {
    let mut i = example("baseline")?;
    deliver(&mut i.b);
    let mut other = row(&mut i.b).key.clone();
    other.scope.site = "private-site".into();
    other.id = "private-service".into();
    add_account(&mut i.b).steps[0].action = Action::Deliver(other);
    let r = evaluate(&i)?;
    assert_eq!(r.decision, Verdict::Block);
    assert_eq!(
        r.cells[3].worlds[0].observations[0].trace.outcome,
        Outcome::ConflictingRows
    );
    assert!(r.comparisons[1].changes[0].newly_exposed);
    assert!(!r.comparisons[1].changes[0].wrong_terminal);
    assert!(!serde_json::to_string(&r)?.contains("private"));
    i.question.goal = Goal::Reach;
    deliver(&mut i.a);
    assert_eq!(evaluate(&i)?.decision, Verdict::Hold);
    Ok(())
}

#[test]
fn unchanged_winners_bind_deviations_despite_a_shadowed_rule() -> Result<()> {
    let mut i = example("expired-deviation")?;
    i.deviations[0].until_utc = 900;
    let mut shadow = i.b.rules[0].clone();
    shadow.id = "shadow".into();
    shadow.required = Control::Listener;
    shadow.priority = 0;
    i.b.rules.insert(0, shadow);
    let r = evaluate(&i)?;
    assert!(!r.comparisons[1].policy_changed);
    assert_eq!(
        r.cells[3].worlds[0].observations[0].active_deviations,
        ["temporary"]
    );
    assert_eq!(r.decision, Verdict::Block);

    for change in ["body", "site", "priority", "validity", "tie", "override"] {
        let mut changed = i.clone();
        let rules = &mut changed.b.rules;
        match change {
            "body" => rules[1].required = Control::Route,
            "site" => rules[1].site = Some(changed.question.site.clone()),
            "priority" => rules[1].priority += 1,
            "validity" => rules[1].until_utc -= 1,
            "tie" => {
                rules[0].priority = 1;
                rules[0].required = Control::Ingress;
            }
            "override" => rules[0].priority = 2,
            _ => unreachable!(),
        }
        let r = evaluate(&changed)?;
        assert!(r.comparisons[1].policy_changed, "{change}");
        assert_eq!(
            r.cells[1].worlds[0].observations[0].active_deviations,
            ["temporary"]
        );
        let o = &r.cells[3].worlds[0].observations[0];
        assert!(
            o.active_deviations.is_empty() && o.expired_deviations.is_empty(),
            "{change}"
        );
        assert_eq!(r.decision, Verdict::Block);
        assert_eq!(r.episodes.len(), 2, "{change}");
        assert_eq!(r.episodes[0].gaps, [changed.b.root.clone()]);
    }
    row(&mut i.b).steps[0].action = Action::Deny;
    assert_eq!(
        evaluate(&i)?.episodes[0].verified_repair,
        Some(i.b.root.clone())
    );
    i.b.rules[1].site = Some(i.question.site.clone());
    assert!(evaluate(&i)?.episodes[0].verified_repair.is_none());
    Ok(())
}

#[test]
fn equivalence_needs_a_supported_predecessor_for_a_new_selector_member() -> Result<()> {
    let mut i = example("baseline")?;
    for c in [&mut i.a, &mut i.b] {
        let mut x = row(c).clone();
        x.key.id = "X".into();
        x.witness = "X-observation".into();
        page(c).rows.push(x);
    }
    page(&mut i.a).rows[1].role = Role::Staff;
    page(&mut i.a).rows[1].steps[0].action = Action::Unsupported;
    let candidate = evaluate(&i)?;
    assert_eq!(candidate.decision, Verdict::Clear);
    assert!(!candidate.comparisons[1].complete);
    let pair = evaluate_equivalence(&i)?;
    assert_eq!(pair.decision, Verdict::Hold);
    assert!(
        pair.findings
            .iter()
            .any(|f| f.id == "cohort.paired" && f.verdict == Verdict::Hold)
    );
    let mut absent = i.clone();
    page(&mut absent.a).rows.pop();
    assert_eq!(evaluate(&absent)?.decision, Verdict::Clear);
    assert_eq!(evaluate_equivalence(&absent)?.decision, Verdict::Hold);
    // A proven violation remains decisive alongside the unsupported X.
    let mut failed = i.clone();
    deliver(&mut failed.b);
    add_account(&mut failed.b);
    assert_eq!(evaluate_equivalence(&failed)?.decision, Verdict::Block);
    // Same cohort member now has a supported but different prior result.
    let mut target = row(&mut i.a).key.clone();
    target.id = "Orders".into();
    page(&mut i.a).rows[1].steps[0].action = Action::Deliver(target);
    assert_eq!(evaluate(&i)?.decision, Verdict::Clear);
    assert_eq!(evaluate_equivalence(&i)?.decision, Verdict::Block);
    page(&mut i.a).rows[1].steps[0].action = Action::Deny;
    let closed = evaluate_equivalence(&i)?;
    assert!(closed.comparisons[1].complete);
    assert_eq!(closed.decision, Verdict::Clear);
    assert!(closed.findings.iter().all(|f| f.verdict == Verdict::Clear));
    Ok(())
}

#[test]
fn equivalence_and_candidate_checks_share_the_same_assignments() -> Result<()> {
    let mut i = example("conditional-regression")?;
    // X fails the candidate only when shared-group is true.
    let mut extra = row(&mut i.a).steps[0].clone();
    extra.when = Condition::When {
        variable: "shared-group".into(),
        equals: false,
    };
    extra.action = page(&mut i.b).rows[1].steps[0].action.clone();
    row(&mut i.a).steps.insert(0, extra);
    // Y was repaired only when shared-group is false.
    assert_eq!(evaluate(&i)?.decision, Verdict::Hold);
    let r = evaluate_equivalence(&i)?;
    assert_eq!(r.decision, Verdict::Block);
    assert!(
        r.findings
            .iter()
            .filter(|f| f.stage == "Recheck")
            .all(|f| f.verdict == Verdict::Hold)
    );
    assert!(
        r.findings
            .iter()
            .any(|f| f.id == "cohort.paired" && f.verdict == Verdict::Block)
    );
    Ok(())
}

#[test]
fn r4_joint_episode() -> Result<()> {
    let mut input = example("conditional-regression")?;
    deliver(&mut input.b);
    for cap in [&mut input.a, &mut input.b] {
        row(cap).member_if = Condition::When {
            variable: "shared-group".into(),
            equals: false,
        };
    }
    let report = evaluate(&input)?;
    let b = &report.cells[3];
    assert_eq!((b.count_lower, b.count_upper), (1, Some(1)));
    assert!(b.population.lower.is_empty());
    assert_eq!(b.worlds.len(), 2);
    assert_eq!(report.decision, Verdict::Block);
    let failures: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.verdict == Verdict::Block)
        .map(|f| f.id.as_str())
        .collect();
    assert_eq!(failures, ["cohort.joint"]);
    assert!(report.episodes.is_empty());

    // The public report must carry the history even when no single member is certain.
    let wire = serde_json::to_value(&report)?;
    let Some(records) = wire.get("joint_episodes") else {
        panic!("R4_R59_JOINT");
    };
    let records = records.as_array().unwrap();
    assert_eq!(records.len(), 1);
    let first = &records[0];
    let key = first["obligation_id"].as_str().unwrap();
    assert!(!key.is_empty());
    assert_eq!(first["number"], 1);
    assert_eq!(first["violations"], serde_json::to_value([&input.b.root])?);
    assert!(first["verified_repair"].is_null());

    // Row order and occurrence roots do not identify the obligation.
    page(&mut input.b).rows.reverse();
    let reordered = serde_json::to_value(evaluate(&input)?)?;
    let same = reordered["joint_episodes"].as_array().unwrap();
    assert_eq!(same.len(), 1);
    assert_eq!(same[0]["obligation_id"], key);
    assert_eq!(same[0]["violations"], first["violations"]);
    let mut revised = input.clone();
    revised.question.revision += 1;
    let other = serde_json::to_value(evaluate(&revised)?)?;
    let changed = other["joint_episodes"][0]["obligation_id"].as_str().unwrap();
    assert!(!changed.is_empty() && changed != key);

    let mut earlier = input.b.clone();
    earlier.root.id = "H".into();
    earlier.root.utc_seconds = 50;
    let root = earlier.root.clone();
    page(&mut earlier).root = root.clone();
    page(&mut earlier).cut = "cut-H".into();
    input.history.push(earlier);
    let mut gap = input.clone();
    page(&mut gap.a).last = false;
    let missed = serde_json::to_value(evaluate(&gap)?)?;
    let open = missed["joint_episodes"].as_array().unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0]["obligation_id"], key);
    let violations = serde_json::to_value([&root, &gap.b.root])?;
    assert_eq!(open[0]["violations"], violations);
    assert_eq!(open[0]["gaps"], serde_json::to_value([&gap.a.root])?);
    assert!(open[0]["verified_repair"].is_null());

    let complete = serde_json::to_value(evaluate(&input)?)?;
    let history = complete["joint_episodes"].as_array().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0]["obligation_id"], key);
    assert_eq!(history[1]["obligation_id"], key);
    assert_eq!(history[0]["number"], 1);
    assert_eq!(history[1]["number"], 2);
    let repair = serde_json::to_value(&input.a.root)?;
    assert_eq!(history[0]["verified_repair"], repair);
    assert_eq!(history[0]["violations"], serde_json::to_value([root])?);
    assert_eq!(history[1]["violations"], first["violations"]);
    assert!(history[1]["verified_repair"].is_null());
    Ok(())
}

#[test]
fn r4_joint_control() -> Result<()> {
    for (name, expected) in [
        ("shared-unknown", Verdict::Clear),
        ("conditional-regression", Verdict::Hold),
        ("recurrence", Verdict::Block),
    ] {
        let report = evaluate(&example(name)?)?;
        assert_eq!(report.decision, expected, "{name}");
        if name == "recurrence" {
            assert_eq!(report.episodes.len(), 2);
            assert_eq!(report.episodes[0].subject, report.episodes[1].subject);
            assert_eq!(report.episodes[1].number, 2);
        } else {
            assert!(report.episodes.is_empty());
        }
        let wire = serde_json::to_value(report)?;
        if let Some(joint) = wire.get("joint_episodes") {
            assert!(joint.as_array().unwrap().is_empty(), "{name}");
        }
    }
    Ok(())
}
