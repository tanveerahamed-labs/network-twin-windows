use super::*;

fn reopen(input: &Input) -> Result<Input> {
    Ok(serde_json::from_slice(&serde_json::to_vec(input)?)?)
}

fn selected(report: &Report) -> Vec<Key> {
    let mut keys: Vec<_> = report
        .rows
        .iter()
        .filter(|row| row.selected)
        .map(|row| row.key.clone())
        .collect();
    assert_eq!(report.selected_count, keys.len());
    keys.sort();
    keys
}

#[test]
fn all_examples_round_trip_with_auditable_results() -> Result<()> {
    for name in CASES {
        let original = example(name)?;
        let saved = reopen(&original)?;
        assert_eq!(saved, original);
        let report = evaluate(&saved)?;
        let restored: Report = serde_json::from_slice(&serde_json::to_vec(&report)?)?;
        assert_eq!(report, restored);
        assert_eq!(evaluate(&original)?, report);
        assert_eq!(
            selected(&report).len() + report.missing.len(),
            report.requested.len()
        );
        assert!(!report.policy.is_empty());
    }
    assert!(example("unspecified").is_err());
    Ok(())
}

#[test]
fn ra01_same_name_and_local_id_keep_the_second_phase_through_both_orders() -> Result<()> {
    let original = example("second")?;
    let saved = reopen(&approve(&original, "reader")?)?;
    let before = evaluate(&saved)?;
    let intended = &before.rows[2];
    assert_eq!(before.rows[0].display_name, "SW-01");
    assert_eq!(intended.display_name, "SW-01");
    assert_eq!(before.rows[0].key.item, intended.key.item);
    assert_eq!(intended.key.phase, "phase-2");
    for (case, position) in [("second", 2), ("reordered", 1)] {
        let mut replacement = example(case)?;
        replacement.selection = Selection::All;
        let result = evaluate(&reopen(&restore(&saved, &replacement)?)?)?;
        assert_eq!(result.rows[position].key, intended.key);
        assert_eq!(selected(&result), vec![intended.key.clone()]);
        assert_eq!(result.requested, before.requested);
        assert!(
            result
                .rows
                .iter()
                .all(|row| row.key.phase != "phase-1" || !row.selected)
        );
        assert!(result.added.is_empty() && result.removed.is_empty() && result.changed.is_empty());
        assert_eq!(result.binding, before.binding);
        assert_eq!(result.generation, before.generation);
        assert!(result.approved);
    }
    Ok(())
}

#[test]
fn ra02_live_all_empty_and_pinned_x_restore_independently() -> Result<()> {
    let replacement = example("replace-x")?;
    let all = reopen(&example("all")?)?;
    let none = reopen(&example("none")?)?;
    let only = reopen(&example("only-x")?)?;
    let x = evaluate(&only)?.requested.remove(0);
    let y = replacement.phases[0].items[1].key(&replacement.scope, "phase-1");
    assert_eq!((x.item.as_str(), y.item.as_str()), ("X", "Y"));
    assert!(evaluate(&all)?.approved && evaluate(&only)?.approved);
    for saved in [&all, &none, &only] {
        let restored = reopen(&restore(saved, &replacement)?)?;
        let result = evaluate(&restored)?;
        assert_eq!(result.added, vec![y.clone()]);
        assert_eq!(result.removed, vec![x.clone()]);
        assert!(result.changed.is_empty());
        assert!(!result.approved);
        assert_eq!(saved.decisions, result.decisions);
        assert_eq!(result.selection, saved.selection);
        match &saved.selection {
            Selection::All => {
                assert_eq!(selected(&result).len(), 4);
                assert!(result.requested.contains(&y));
                assert!(!result.requested.contains(&x));
                assert!(result.ready);
            }
            Selection::None => {
                assert!(selected(&result).is_empty() && result.requested.is_empty());
                assert!(result.missing.is_empty());
                assert!(!result.ready);
            }
            Selection::Keys(_) => {
                assert!(selected(&result).is_empty());
                assert_eq!(result.requested, vec![x.clone()]);
                assert_eq!(result.missing, vec![x.clone()]);
                assert_eq!(
                    evaluate(&restore(&restored, &replacement)?)?.missing,
                    result.missing
                );
                assert!(approve(&restored, "reader").is_err());
            }
        }
    }
    Ok(())
}

#[test]
fn ra07_identical_aliases_do_not_transfer_operational_evidence() -> Result<()> {
    let challenge = example("serial-a")?;
    let control = example("serial-b")?;
    let wrong = evaluate(&challenge)?;
    let right = evaluate(&control)?;
    let (a, b) = (&wrong.rows[0], &wrong.rows[2]);
    assert_eq!(a.hostname, b.hostname);
    assert_eq!(a.management_address, b.management_address);
    assert_eq!(a.key.interface_name, b.key.interface_name);
    assert_eq!((a.key.serial.as_str(), b.key.serial.as_str()), ("A", "B"));
    assert_eq!(a.supporting, ["link-A"]);
    assert!(a.ready && !a.selected);
    assert!(b.selected && !b.ready && b.supporting.is_empty());
    assert_eq!(b.mismatched, ["link-A"]);
    assert_eq!(
        wrong
            .observations
            .iter()
            .find(|obs| obs.id == "link-A")
            .unwrap()
            .subject,
        a.key
    );
    assert!(!wrong.ready && approve(&challenge, "reader").is_err());
    assert_eq!(right.rows[2].supporting, ["link-B"]);
    assert_eq!(
        right
            .observations
            .iter()
            .find(|obs| obs.id == "link-B")
            .unwrap()
            .subject,
        b.key
    );
    assert_eq!(right.rows[0].supporting, a.supporting);
    assert!(right.ready && evaluate(&approve(&control, "reader")?)?.approved);
    Ok(())
}

#[test]
fn ra08_inputs_change_both_phase_choices_and_evidence_without_reusing_approval() -> Result<()> {
    let a = reopen(&example("approved-a")?)?;
    let b = reopen(&example("changed-b")?)?;
    let old = evaluate(&a)?;
    let new = evaluate(&b)?;
    assert!(old.approved && old.ready);
    assert!(!new.approved && !new.ready);
    assert_eq!(old.decisions, new.decisions);
    assert_eq!(new.previous_binding.as_ref(), Some(&old.binding));
    assert_ne!(old.binding, new.binding);
    assert_eq!(old.selected_count, 2);
    assert_eq!(new.selected_count, 2);
    for phase in &old.phases {
        let before = old.requested.iter().find(|k| &k.phase == phase).unwrap();
        let after = new.requested.iter().find(|k| &k.phase == phase).unwrap();
        assert_ne!(before, after);
        assert!(new.changed.contains(after));
    }
    assert_eq!(new.rows[1].supporting, ["link-X-2"]);
    assert_eq!(new.rows[2].opposing, ["link-B-2"]);
    // Both one-sided substitutions separately fail to satisfy A's decision.
    let choices_only = Input {
        selection: b.selection.clone(),
        ..a.clone()
    };
    let facts_only = Input {
        phases: b.phases,
        observations: b.observations,
        ..a
    };
    for mixed in [choices_only, facts_only] {
        let result = evaluate(&mixed)?;
        assert!(result.ready && !result.approved);
        assert_ne!(result.binding, old.binding);
    }
    Ok(())
}

#[test]
fn menu_edits_keep_tombstones_until_explicitly_removed() -> Result<()> {
    let only = example("only-x")?;
    let pending = restore(&only, &example("replace-x")?)?;
    let report = evaluate(&pending)?;
    let x = &report.missing[0];
    let y = &report.added[0];
    let combined = toggle(&pending, y)?;
    let result = evaluate(&combined)?;
    assert_eq!(selected(&result), vec![y.clone()]);
    assert_eq!(result.missing, vec![x.clone()]);
    assert!(!result.ready);
    let current = toggle(&combined, x)?;
    assert!(evaluate(&current)?.ready && !evaluate(&current)?.approved);
    assert!(toggle(&current, x).is_err());
    let empty = toggle(&current, y)?;
    assert_eq!(empty.selection, Selection::None);
    let all = select(&empty, Selection::All)?;
    let fewer = toggle(&all, y)?;
    assert_eq!(evaluate(&fewer)?.selected_count, 3);
    let explicit = toggle(&fewer, y)?;
    assert_eq!(evaluate(&explicit)?.selected_count, 4);
    assert!(matches!(explicit.selection, Selection::Keys(_)));
    assert_ne!(evaluate(&explicit)?.binding, evaluate(&all)?.binding);
    Ok(())
}

#[test]
fn same_phase_and_item_on_another_chassis_or_port_is_a_replacement() -> Result<()> {
    let saved = approve(&example("second")?, "reviewer")?;
    let old = evaluate(&saved)?;
    for serial in [true, false] {
        let mut replacement = saved.clone();
        let item = &mut replacement.phases[1].items[0];
        if serial {
            item.serial = "B2".into();
        } else {
            item.interface_name = "Gi1/0/2".into();
        }
        let new_key = item.key(&replacement.scope, "phase-2");
        replacement.observations[2].subject = new_key.clone();
        let result = evaluate(&restore(&saved, &replacement)?)?;
        assert_eq!(result.missing, old.requested);
        assert_eq!(result.removed, old.requested);
        assert_eq!(result.added, vec![new_key]);
        assert!(result.rows[2].ready && selected(&result).is_empty());
        assert!(!result.approved);
    }
    Ok(())
}

#[test]
fn swapping_chassis_keeps_the_serial_set_but_changes_both_subjects() -> Result<()> {
    let saved = example("all")?;
    let mut swapped = saved.clone();
    for (phase, observation, serial) in [(0, 0, "B"), (1, 2, "A")] {
        swapped.phases[phase].items[0].serial = serial.into();
        swapped.observations[observation].subject.serial = serial.into();
    }
    let original = evaluate(&saved)?;
    let next = evaluate(&restore(&saved, &swapped)?)?;
    assert_eq!(selected(&original).len(), selected(&next).len());
    assert_eq!(next.added.len(), 2);
    assert_eq!(next.removed.len(), 2);
    assert!(next.ready && !next.approved);
    assert_ne!(next.binding, original.binding);
    let pinned = example("second")?;
    let unresolved = evaluate(&restore(&pinned, &swapped)?)?;
    assert_eq!(unresolved.missing, evaluate(&pinned)?.requested);
    assert!(selected(&unresolved).is_empty());
    Ok(())
}

#[test]
fn scope_phase_item_serial_and_port_each_constrain_evidence() -> Result<()> {
    for field in 0..5 {
        let mut input = example("serial-b")?;
        let subject = &mut input.observations[2].subject;
        match field {
            0 => subject.scope.push('2'),
            1 => subject.phase.push('2'),
            2 => subject.item.push('2'),
            3 => subject.serial.push('2'),
            _ => subject.interface_name.push('2'),
        }
        let report = evaluate(&input)?;
        assert!(!report.ready);
        assert_eq!(report.rows[2].mismatched, ["link-B"]);
        assert!(report.rows[2].supporting.is_empty());
    }
    Ok(())
}

#[test]
fn missing_conflicting_or_excluded_readings_cannot_prove_readiness() -> Result<()> {
    let mut input = example("second")?;
    let mut conflict = input.observations[2].clone();
    conflict.id = "contrary".into();
    conflict.operational = false;
    input.observations.push(conflict);
    let omitted = evaluate(&input)?;
    assert!(!omitted.ready);
    assert_eq!(omitted.rows[2].unreferenced, ["contrary"]);
    input.phases[1].items[0].references.push("contrary".into());
    let disputed = evaluate(&input)?;
    assert!(!disputed.ready);
    assert_eq!(disputed.rows[2].opposing, ["contrary"]);
    assert_eq!(disputed.rows[2].supporting, ["link-B"]);
    assert!(input.observations.pop().is_some());
    let absent = evaluate(&input)?;
    assert!(!absent.ready);
    assert_eq!(absent.rows[2].unresolved, ["contrary"]);
    input.phases[1].items[0].references.clear();
    let unlinked = evaluate(&input)?;
    assert_eq!(unlinked.rows[2].unreferenced, ["link-B"]);
    assert!(!unlinked.ready && unlinked.rows[2].supporting.is_empty());
    Ok(())
}

#[test]
fn order_is_irrelevant_but_a_reused_evidence_id_is_content_bound() -> Result<()> {
    let mut input = example("approved-a")?;
    let mut extra = input.observations[0].clone();
    extra.id = "also-up".into();
    input.phases[0].items[0].references.push(extra.id.clone());
    input.observations.push(extra);
    let saved = approve(&input, "new-reader")?;
    let mut reordered = saved.clone();
    reordered.phases[0].items[0].references.reverse();
    reordered.phases[0].items.reverse();
    reordered.phases.reverse();
    reordered.observations.reverse();
    if let Selection::Keys(keys) = &mut reordered.selection {
        keys.reverse();
    }
    assert_eq!(evaluate(&reordered)?.binding, evaluate(&saved)?.binding);
    assert!(evaluate(&restore(&saved, &reordered)?)?.approved);
    reordered.observations[0].source = "separate-capture".into();
    let current = evaluate(&restore(&saved, &reordered)?)?;
    assert!(current.ready && !current.approved);
    assert_eq!(current.changed, vec![saved.observations[0].subject.clone()]);
    Ok(())
}

#[test]
fn restore_cannot_import_an_approval_and_reversal_cannot_revive_one() -> Result<()> {
    let approved = example("all")?;
    let unreviewed = select(&example("none")?, Selection::All)?;
    let restored = restore(&unreviewed, &approved)?;
    assert!(restored.decisions.is_empty() && !evaluate(&restored)?.approved);
    let changed = restore(&approved, &example("replace-x")?)?;
    let returned = restore(&changed, &approved)?;
    assert_eq!(evaluate(&approved)?.binding, evaluate(&returned)?.binding);
    assert!(!evaluate(&returned)?.approved);
    let again = approve(&returned, "new-reader")?;
    assert!(evaluate(&again)?.approved);
    let edited = select(&again, Selection::None)?;
    assert!(!evaluate(&select(&edited, Selection::All)?)?.approved);
    Ok(())
}

#[test]
fn empty_inventory_and_missing_phase_never_create_vacuous_approval() -> Result<()> {
    let saved = example("all")?;
    let mut empty = saved.clone();
    empty.phases.clear();
    empty.observations.clear();
    let report = evaluate(&restore(&saved, &empty)?)?;
    assert_eq!(report.removed.len(), 4);
    assert!(report.requested.is_empty());
    assert!(!report.approved && !report.ready);
    assert!(approve(&empty, "reader").is_err());
    let pinned = example("second")?;
    let report = evaluate(&restore(&pinned, &empty)?)?;
    assert_eq!(report.missing, evaluate(&pinned)?.requested);
    assert_eq!(report.selected_count, 0);
    Ok(())
}

#[test]
fn ambiguous_or_foreign_identity_and_invalid_history_are_rejected() -> Result<()> {
    let input = example("all")?;
    let mut bad = input.clone();
    bad.scope = "other".into();
    assert!(restore(&input, &bad).is_err());
    assert!(evaluate(&bad).is_err());
    let mut bad = input.clone();
    bad.phases.push(input.phases[0].clone());
    assert!(evaluate(&bad).is_err());
    let mut bad = input.clone();
    bad.phases[0].items[1].id = "switch".into();
    assert!(evaluate(&bad).is_err());
    let mut bad = input.clone();
    bad.observations.push(input.observations[0].clone());
    assert!(evaluate(&bad).is_err());
    let mut bad = input.clone();
    bad.phases[0].items[0].references.push("link-A".into());
    assert!(evaluate(&bad).is_err());
    let mut bad = input.clone();
    bad.phases[0].items[0].management_address = "hostname".into();
    assert!(evaluate(&bad).is_err());
    let mut key = input.observations[0].subject.clone();
    assert!(select(&input, Selection::Keys(vec![])).is_err());
    assert!(select(&input, Selection::Keys(vec![key.clone(), key.clone()])).is_err());
    key.scope = "other".into();
    let mut bad = input.clone();
    bad.selection = Selection::Keys(vec![key]);
    assert!(evaluate(&bad).is_err());
    let mut bad = input.clone();
    bad.decisions[0].generation += 1;
    assert!(evaluate(&bad).is_err());
    let mut bad = input.clone();
    bad.generation = u64::MAX;
    assert!(select(&bad, Selection::None).is_err());
    let mut wire = serde_json::to_value(&input)?;
    wire["approved"] = serde_json::Value::Bool(true);
    assert!(serde_json::from_value::<Input>(wire).is_err());
    Ok(())
}
