use super::*;
use crate::Decision::{Block, Clear, Hold};
use serde_json::json;

fn sample() -> Input {
    example("index-reset").unwrap()
}

fn update(input: &mut Input) -> &mut Refresh {
    input.refresh.as_mut().unwrap()
}

fn reference(input: &mut Input) -> &mut Vec<Table> {
    update(input).reference.as_mut().unwrap()
}

fn finding<'a>(result: &'a Assessment, id: &str) -> &'a crate::model::Finding {
    result.findings.iter().find(|f| f.id == id).unwrap()
}

fn assert_witnesses(input: &Input, result: &Assessment) {
    let wire = json!({"format":"ntwin-extend/1","kind":"inventory","input":input});
    let mut ids = BTreeSet::new();
    for item in &result.findings {
        assert!(ids.insert(&item.id));
        assert!(!item.witnesses.is_empty() && item.witnesses.len() <= 64);
        assert!(item.detail.len() <= 16 * 1024);
        for pointer in &item.witnesses {
            assert!(wire.pointer(pointer).is_some(), "Broken witness {pointer}");
        }
    }
    assert!(serde_json::to_vec(result).unwrap().len() <= 1024 * 1024);
}

#[test]
fn public_cases_use_replayable_evidence() {
    for &(slug, _) in EXAMPLES {
        let input = example(slug).unwrap();
        let expected = match slug {
            "closed-empty" | "index-reset" => Clear,
            "index-conflict" | "basis-change" | "age-change" => Block,
            _ => Hold,
        };
        let bytes = serde_json::to_vec(&input).unwrap();
        let copy: Input = serde_json::from_slice(&bytes).unwrap();
        let report = evaluate(&copy).unwrap();
        assert_eq!(report.decision, expected, "{slug}");
        assert_witnesses(&copy, &report);
    }
    assert!(example("unseen").is_err());
}

#[test]
fn new_epoch_retires_old_bindings_without_mixing_sources() {
    let report = evaluate(&sample()).unwrap();
    let prior = finding(&report, "original-edge");
    let current = finding(&report, "candidate-edge");
    let control = finding(&report, "candidate-manager");
    assert!(prior.detail.contains("edge-old#10 index 7 west up"));
    assert!(current.detail.contains("edge-new#31 index 7 spare down"));
    assert!(!current.detail.contains("west"));
    assert!(control.detail.contains("controller"));
    assert!(
        control
            .detail
            .contains("manager-old#20 index 7 logical-a up")
    );
    assert!(control.detail.contains("age 15 s"));
    assert!(
        finding(&report, "bindings-edge")
            .detail
            .contains("prior bindings reset")
    );
    assert!(
        finding(&report, "bindings-edge")
            .detail
            .contains("1 scoped withdrawals")
    );
}

fn continuity_case(candidate_changes: bool, reference_changes: bool) -> Input {
    let mut input = example("old-binding").unwrap();
    let replacement = &mut update(&mut input).replacements[0];
    replacement.epoch = "boot-1".into();
    if !candidate_changes {
        replacement.pages[0].rows[0].port = "west".into();
    }
    let full = &mut reference(&mut input)[1];
    full.epoch = "boot-1".into();
    if !reference_changes {
        full.pages[0].rows[1].port = "west".into();
    }
    input
}

#[test]
fn same_epoch_rebinding_stops_direct_and_transitive_paths_before_using_the_new_port() {
    let mut input = continuity_case(true, true);
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Block);
    assert_eq!(finding(&report, "bindings-edge").decision, Block);
    assert_eq!(finding(&report, "original-manager").decision, Clear);
    assert!(
        finding(&report, "original-manager")
            .detail
            .contains("with chain up")
    );
    for id in [
        "candidate-manager",
        "reference-manager",
        "candidate-edge",
        "reference-edge",
    ] {
        let item = finding(&report, id);
        assert_eq!(item.decision, Hold, "{id}");
        assert!(
            item.detail
                .contains("conflicting binding for edge/boot-1/7")
        );
        assert!(item.detail.contains("with chain open"));
        assert!(!item.detail.contains("with chain down"));
        assert!(
            item.witnesses
                .iter()
                .any(|w| w == "/input/original/tables/0")
        );
    }
    let inherited = finding(&report, "candidate-manager");
    assert!(
        inherited
            .witnesses
            .iter()
            .any(|w| w == "/input/refresh/replacements/0")
    );
    assert!(
        finding(&report, "reference-manager")
            .witnesses
            .iter()
            .any(|w| w == "/input/refresh/reference/1")
    );
    assert_eq!(finding(&report, "compare-manager").decision, Hold);
    assert_eq!(finding(&report, "compare-edge").decision, Hold);
    assert_witnesses(&input, &report);
    let before = without_physical_pointers(&input);
    reorder(&mut input);
    assert_eq!(before, without_physical_pointers(&input));
}

#[test]
fn each_successor_checks_continuity_against_its_own_history() {
    for (candidate_changes, reference_changes) in [(false, true), (true, false), (false, false)] {
        let input = continuity_case(candidate_changes, reference_changes);
        let report = evaluate(&input).unwrap();
        let disputed = candidate_changes || reference_changes;
        assert_eq!(report.decision, if disputed { Block } else { Clear });
        assert_eq!(
            finding(&report, "compare-manager").decision,
            if disputed { Hold } else { Clear }
        );
        for (id, changed) in [
            ("candidate-manager", candidate_changes),
            ("reference-manager", reference_changes),
        ] {
            let item = finding(&report, id);
            assert_eq!(item.decision, if changed { Hold } else { Clear });
            assert_eq!(item.detail.contains("with chain down"), !changed);
        }
        assert_witnesses(&input, &report);
    }
}

#[test]
fn successors_quarantine_a_new_binding_on_both_sides_and_retain_the_raw_disagreement() {
    for history in 0..4 {
        let mut input = peer_case();
        match history {
            1 => input.original.tables[0].epoch = "b".into(),
            2 => input.original.tables.clear(),
            3 => input.original.tables[0].view = View::Partial,
            _ => {}
        }
        let before = without_physical_pointers(&input);
        for position in [0, 1] {
            let report = evaluate(&input).unwrap();
            assert_witnesses(&input, &report);
            assert_eq!(report.decision, Block);
            let prior = finding(&report, "original-edge");
            assert_eq!(prior.decision, if history < 2 { Clear } else { Hold });
            assert!(!prior.detail.contains("disputed identity"));
            let binding = finding(&report, "bindings-edge");
            assert_eq!(binding.decision, Block);
            assert!(
                binding
                    .detail
                    .contains("Index 7 names p2 at r2#7 and p3 at r3#2")
            );
            assert!(binding.detail.contains("No withdrawal accepted"));
            let comparison = finding(&report, "compare-edge");
            assert_eq!(comparison.decision, Block);
            assert!(
                comparison
                    .detail
                    .contains("candidate reports port p2 and the reference reports port p3")
            );
            for (id, port) in [("candidate-edge", "p2"), ("reference-edge", "p3")] {
                let item = finding(&report, id);
                assert_eq!(item.decision, Hold);
                assert!(item.detail.contains("2 rows, 2 distinct indices"));
                assert!(item.detail.contains("Scoped total 2."));
                assert!(item.detail.contains(&format!(
                    "index 7 {port} down via admin with disputed identity"
                )));
                assert!(
                    item.detail
                        .contains("index 8 p8 up needs edge/b/7 with chain open")
                );
                assert!(!item.detail.contains("with chain down"));
                assert!(item.detail.contains("conflicting binding for edge/b/7"));
            }
            for id in [
                "candidate-edge",
                "reference-edge",
                "bindings-edge",
                "compare-edge",
            ] {
                let item = finding(&report, id);
                for side in ["replacements", "reference"] {
                    let path = format!("/input/refresh/{side}/0/pages/0/rows/{position}");
                    assert!(item.witnesses.contains(&path), "{id} missing {path}");
                    assert!(item.witnesses.contains(&format!("{path}/port")));
                }
            }
            reorder(&mut input);
            assert_eq!(before, without_physical_pointers(&input));
        }
    }
}

fn peer_case() -> Input {
    let mut input = sample();
    input.scopes.truncate(1);
    input.original.tables.truncate(1);
    let original = &mut input.original.tables[0];
    original.epoch = "a".into();
    original.reported = Some(0);
    original.pages[0].rows.clear();
    let refresh = update(&mut input);
    let full = refresh.reference.as_mut().unwrap();
    full.remove(0);
    for (table, receipt, ordinal, port) in [
        (&mut refresh.replacements[0], "r2", 7, "p2"),
        (&mut full[0], "r3", 2, "p3"),
    ] {
        table.receipt = receipt.into();
        table.epoch = "b".into();
        table.observed = 108;
        table.pages.truncate(1);
        table.pages[0].terminal = true;
        table.pages[0].rows = vec![
            Row {
                ordinal,
                if_index: 7,
                port: port.into(),
                state: State::Down,
                basis: Some("admin".into()),
                depends_on: None,
            },
            Row {
                ordinal: 8,
                if_index: 8,
                port: "p8".into(),
                state: State::Up,
                basis: None,
                depends_on: Some(Binding {
                    scope: "edge".into(),
                    epoch: "b".into(),
                    if_index: 7,
                }),
            },
        ];
        table.reported = Some(2);
    }
    input
}

#[test]
fn successor_disputes_follow_dependencies_without_spreading_to_independent_paths() {
    let mut input = peer_case();
    let base = sample();
    input.scopes.push(base.scopes[1].clone());
    input.original.tables.push(base.original.tables[1].clone());
    let refresh = update(&mut input);
    refresh.replace.push("manager".into());
    let full = refresh.reference.as_mut().unwrap();
    for (tables, receipt) in [
        (&mut refresh.replacements, "manager-later"),
        (full, "manager-full"),
    ] {
        let edge = &mut tables[0];
        let mut down = edge.pages[0].rows[0].clone();
        down.ordinal = 9;
        down.if_index = 9;
        down.port = "p9".into();
        let mut independent = edge.pages[0].rows[1].clone();
        independent.ordinal = 10;
        independent.if_index = 10;
        independent.port = "p10".into();
        independent.depends_on.as_mut().unwrap().if_index = 9;
        edge.pages[0].rows.extend([down, independent]);
        edge.reported = Some(4);
        let mut manager = base.original.tables[1].clone();
        manager.receipt = receipt.into();
        manager.observed = 108;
        manager.pages[0].rows[0].depends_on = Some(Binding {
            scope: "edge".into(),
            epoch: "b".into(),
            if_index: 8,
        });
        tables.push(manager);
    }
    let before = without_physical_pointers(&input);
    for (table, position) in [(0, 0), (1, 3)] {
        let report = evaluate(&input).unwrap();
        assert_eq!(report.decision, Block);
        assert_eq!(finding(&report, "compare-edge").decision, Block);
        assert_eq!(finding(&report, "compare-manager").decision, Hold);
        assert_eq!(finding(&report, "original-manager").decision, Clear);
        for side in ["candidate", "reference"] {
            let edge = finding(&report, &format!("{side}-edge"));
            assert!(
                edge.detail
                    .contains("index 10 p10 up needs edge/b/9 with chain down")
            );
            assert!(
                edge.detail
                    .contains("index 8 p8 up needs edge/b/7 with chain open")
            );
            assert_eq!(edge.detail.matches("disputed identity").count(), 1);
            let manager = finding(&report, &format!("{side}-manager"));
            assert_eq!(manager.decision, Hold);
            assert!(manager.detail.contains("needs edge/b/8 with chain open"));
            assert!(!manager.detail.contains("disputed identity"));
            for cut in ["replacements", "reference"] {
                let path = format!("/input/refresh/{cut}/{table}/pages/0/rows/{position}/port");
                assert!(manager.witnesses.contains(&path));
            }
        }
        reorder(&mut input);
        assert_eq!(before, without_physical_pointers(&input));
    }
}

#[test]
fn an_unusable_peer_or_another_epoch_never_disputes_an_independent_binding() {
    for variant in 0..7 {
        let mut input = peer_case();
        match variant {
            0 => {
                let full = &mut reference(&mut input)[0];
                full.epoch = "c".into();
                full.pages[0].rows[1].depends_on.as_mut().unwrap().epoch = "c".into();
            }
            1 => {
                let row = &mut reference(&mut input)[0].pages[0].rows[0];
                row.port = "p2".into();
                row.state = State::Up;
            }
            2 => reference(&mut input)[0].view = View::Unsupported,
            3 => update(&mut input).replacements[0].view = View::Partial,
            4 => reference(&mut input)[0].pages[0].terminal = false,
            5 => input.scopes[0].origin = Origin::Unsupported,
            _ => reference(&mut input)[0].pages[0].rows[0].port = "p2".into(),
        }
        let report = evaluate(&input).unwrap();
        let expected = match variant {
            0 | 1 => Block,
            6 => Clear,
            _ => Hold,
        };
        assert_eq!(report.decision, expected);
        assert_eq!(finding(&report, "compare-edge").decision, expected);
        assert_ne!(finding(&report, "bindings-edge").decision, Block);
        for (id, open) in [
            ("candidate-edge", matches!(variant, 3 | 5)),
            ("reference-edge", matches!(variant, 2 | 4 | 5)),
        ] {
            let item = finding(&report, id);
            assert_eq!(item.decision, if open { Hold } else { Clear });
            assert!(!item.detail.contains("disputed identity"));
            if !open {
                let state = if variant == 1 && id == "reference-edge" {
                    "up"
                } else {
                    "down"
                };
                assert!(item.detail.contains(&format!("with chain {state}")));
            }
        }
        let before = without_physical_pointers(&input);
        reorder(&mut input);
        assert_eq!(before, without_physical_pointers(&input));
    }
}

#[test]
fn full_tables_with_many_conflicts_keep_evidence_pairs_within_the_finding_budget() {
    let mut input = peer_case();
    let refresh = update(&mut input);
    for (table, label) in [
        (&mut refresh.replacements[0], "candidate"),
        (&mut refresh.reference.as_mut().unwrap()[0], "reference"),
    ] {
        let template = table.pages[0].clone();
        table.pages = (1..=MAX_PAGES)
            .map(|number| {
                let mut page = template.clone();
                page.number = number;
                page.terminal = number == MAX_PAGES;
                page.rows = (1..=4)
                    .map(|offset| {
                        let index = 4 * u32::from(number - 1) + offset;
                        Row {
                            ordinal: index as u16,
                            if_index: index,
                            port: format!("{label}-{index}"),
                            state: State::Down,
                            basis: None,
                            depends_on: None,
                        }
                    })
                    .collect();
                page
            })
            .collect();
        table.reported = Some(MAX_ROWS as u32);
    }
    let baseline = without_physical_pointers(&input);
    for _ in 0..2 {
        let wire = json!({"format": crate::FORMAT, "kind": "inventory", "input": input});
        let raw = serde_json::to_vec(&wire).unwrap();
        let crate::Product::Review(reading) =
            crate::analyze(&raw, crate::Mode::Inspect, &[]).unwrap()
        else {
            panic!("expected an inventory review");
        };
        reading.validate(&raw).unwrap();
        for (id, expected) in [
            ("candidate-edge", Hold),
            ("reference-edge", Hold),
            ("compare-edge", Block),
            ("bindings-edge", Block),
        ] {
            let item = finding(&reading.assessment, id);
            assert_eq!(item.decision, expected);
            if expected == Hold {
                assert_eq!(item.detail.matches("disputed identity").count(), MAX_ROWS);
            }
            let mut fields = BTreeSet::new();
            for path in item.witnesses.iter().filter(|p| p.ends_with("/port")) {
                fields.insert(wire.pointer(path).unwrap().as_str().unwrap());
            }
            assert!(fields.contains("candidate-1"));
            for index in 1..=MAX_ROWS {
                assert_eq!(
                    fields.contains(format!("candidate-{index}").as_str()),
                    fields.contains(format!("reference-{index}").as_str())
                );
            }
        }
        reorder(&mut input);
        assert_eq!(baseline, without_physical_pointers(&input));
    }
}

#[test]
fn a_dispute_does_not_poison_other_bindings_or_other_origins() {
    let input = example("index-conflict").unwrap();
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Block);
    // Manager uses the same numeric index in an independent source scope.
    for id in ["candidate-manager", "reference-manager", "compare-manager"] {
        assert_eq!(finding(&report, id).decision, Clear);
    }
    for id in ["candidate-edge", "reference-edge"] {
        let item = finding(&report, id);
        assert!(
            item.detail
                .contains("index 7 spare down via admin with disputed identity")
        );
        assert!(
            item.detail.contains(
                "index 11 east up via carrier needs manager/generation-1/7 with chain up"
            )
        );
    }
}

#[test]
fn explicitly_updated_dependency_can_follow_a_reused_index_in_a_new_epoch() {
    let mut input = example("old-binding").unwrap();
    let mut manager = input.original.tables[1].clone();
    manager.receipt = "controller-later".into();
    manager.observed = 108;
    manager.pages[0].rows[0].depends_on.as_mut().unwrap().epoch = "boot-2".into();
    update(&mut input).replace.push("manager".into());
    update(&mut input).replacements.push(manager);
    let full = &mut reference(&mut input)[0];
    full.observed = 108;
    full.pages[0].rows[0].depends_on.as_mut().unwrap().epoch = "boot-2".into();
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Clear);
    for id in ["candidate-manager", "reference-manager"] {
        assert!(
            finding(&report, id)
                .detail
                .contains("needs edge/boot-2/7 with chain down")
        );
    }
    assert_eq!(finding(&report, "compare-manager").decision, Clear);
    assert_witnesses(&input, &report);
}

#[test]
fn a_reference_port_at_a_different_index_contradicts_a_candidate_omission() {
    let mut input = sample();
    let mut west = input.original.tables[0].pages[0].rows[0].clone();
    west.if_index = 9;
    west.ordinal = 53;
    let full = &mut reference(&mut input)[1];
    full.pages[0].rows.push(west);
    full.reported = Some(3);
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Block);
    let item = finding(&report, "bindings-edge");
    assert_eq!(item.decision, Block);
    assert!(item.detail.contains("Candidate-only absences"));
    assert!(item.detail.contains("west at index 9 in edge-check#53"));
    assert!(item.detail.contains("No withdrawal accepted"));
    assert!(!item.detail.contains("1 scoped withdrawals"));
    assert!(
        item.witnesses
            .iter()
            .any(|w| w == "/input/refresh/reference/1")
    );
    assert_eq!(finding(&report, "compare-edge").decision, Block);
    assert_eq!(finding(&report, "compare-manager").decision, Clear);
    assert_witnesses(&input, &report);
    let before = without_physical_pointers(&input);
    reorder(&mut input);
    assert_eq!(before, without_physical_pointers(&input));
}

#[test]
fn an_open_or_disagreeing_reference_cannot_accept_a_candidate_absence() {
    for variant in 0..3 {
        let mut input = sample();
        match variant {
            0 => update(&mut input).reference = None,
            1 => reference(&mut input)[1].view = View::Partial,
            _ => input = example("basis-change").unwrap(),
        }
        let report = evaluate(&input).unwrap();
        let item = finding(&report, "bindings-edge");
        assert_eq!(item.decision, Hold);
        assert!(item.detail.contains("west"));
        assert!(item.detail.contains("No withdrawal accepted"));
        assert!(!item.detail.contains("1 scoped withdrawals"));
        assert_eq!(report.decision, if variant == 2 { Block } else { Hold });
        assert_witnesses(&input, &report);
    }
}

#[test]
fn failed_replacements_do_not_change_the_original_or_borrow_from_reference() {
    let mut saved = sample();
    saved.refresh = None;
    let baseline = evaluate(&saved).unwrap();
    for slug in ["missing-replacement", "missing-page", "old-binding"] {
        let input = example(slug).unwrap();
        let report = evaluate(&input).unwrap();
        let mut before = input.clone();
        before.refresh = None;
        let old = evaluate(&before).unwrap();
        assert_eq!(old.decision, Clear);
        assert!(old.findings.iter().all(|f| report.findings.contains(f)));
        if slug != "old-binding" {
            assert_eq!(old, baseline);
            assert!(
                finding(&report, "candidate-edge")
                    .detail
                    .contains("Scoped total unknown")
            );
            assert!(
                finding(&report, "bindings-edge")
                    .detail
                    .contains("No withdrawal inferred")
            );
            assert_eq!(finding(&report, "compare-edge").decision, Hold);
        } else {
            assert!(
                finding(&report, "candidate-manager")
                    .detail
                    .contains("obsolete epoch")
            );
            assert_eq!(finding(&report, "compare-manager").decision, Hold);
        }
    }
}

#[test]
fn semantic_differences_are_measured_even_with_a_separate_gap() {
    let mut input = example("basis-change").unwrap();
    let result = evaluate(&input).unwrap();
    let reason = finding(&result, "compare-edge");
    assert!(
        reason.detail.contains(
            "Facts match, ages match, dependencies match, gaps match, explanations differ"
        )
    );
    reference(&mut input).retain(|table| table.scope != "manager");
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Block);
    assert_eq!(finding(&report, "reference-manager").decision, Hold);
    assert!(
        finding(&report, "compare-edge")
            .detail
            .contains("gaps differ")
    );
    assert_witnesses(&input, &report);

    let mut input = sample();
    reference(&mut input)[1].pages[0].rows[0].depends_on = None;
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Block);
    assert!(
        finding(&report, "compare-edge")
            .detail
            .contains("dependencies differ")
    );
    let mut input = sample();
    reference(&mut input)[1].pages[0].rows[1].state = State::Up;
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Block);
    assert!(
        finding(&report, "compare-edge")
            .detail
            .contains("Facts differ")
    );
    let report = evaluate(&example("age-change").unwrap()).unwrap();
    assert!(
        finding(&report, "compare-manager")
            .detail
            .contains("ages differ")
    );
}

#[test]
fn unknown_state_never_supplies_the_proof_for_a_later_disagreement() {
    for (field, expected) in [
        ("", ""),
        (
            "state",
            "candidate reports state Up and the reference reports state Down",
        ),
        (
            "port",
            "candidate reports port east and the reference reports port north",
        ),
        (
            "basis",
            "candidate reports basis \"carrier\" and the reference reports basis \"admin\"",
        ),
        (
            "depends_on",
            "candidate requires manager/generation-1/7 and the reference requires manager/generation-1/9",
        ),
    ] {
        let mut input = sample();
        update(&mut input).replacements[0].pages[0].rows[0].state = State::Unknown;
        let row = &mut reference(&mut input)[1].pages[0].rows[0];
        match field {
            "state" => row.state = State::Down,
            "port" => row.port = "north".into(),
            "basis" => row.basis = Some("admin".into()),
            "depends_on" => row.depends_on.as_mut().unwrap().if_index = 9,
            _ => {}
        }
        let baseline = without_physical_pointers(&input);
        for (page, table, position) in [(1, 1, 0), (0, 0, 1)] {
            let report = evaluate(&input).unwrap();
            assert_witnesses(&input, &report);
            let item = finding(&report, "compare-edge");
            assert_eq!(finding(&report, "candidate-edge").decision, Hold);
            assert!(
                item.detail
                    .contains("Candidate unresolved indices include 7.")
            );
            assert!(!item.detail.contains("At index 7 "));
            assert!(!item.detail.contains("For index 7 "));
            if field.is_empty() {
                assert_eq!(report.decision, Hold);
                assert_eq!(item.decision, Hold);
                assert!(item.detail.contains("Facts unknown"));
                assert!(!item.detail.contains("disagree"));
            } else {
                assert_eq!(report.decision, Block);
                assert_eq!(item.decision, Block);
                assert!(item.detail.contains("index 11 "), "{}", item.detail);
                assert!(item.detail.contains(expected), "{}", item.detail);
                let rows = [
                    format!("/input/refresh/replacements/0/pages/{page}/rows/0"),
                    format!("/input/refresh/reference/{table}/pages/0/rows/{position}"),
                ];
                for path in rows {
                    assert!(item.witnesses.contains(&path));
                    assert!(item.witnesses.contains(&format!("{path}/{field}")));
                }
                assert_eq!(
                    item.witnesses
                        .iter()
                        .filter(|p| p.contains("/rows/"))
                        .count(),
                    4
                );
            }
            reorder(&mut input);
            assert_eq!(baseline, without_physical_pointers(&input));
        }
    }
}

#[test]
fn absent_basis_and_literal_unspecified_are_distinct_even_after_an_open_step() {
    for absent_on_candidate in [true, false] {
        let mut input = sample();
        update(&mut input).replacements[0].pages[1].rows[0].state = State::Unknown;
        let token = || Some("unspecified".to_owned());
        input.original.tables[1].pages[0].rows[0].basis =
            if absent_on_candidate { None } else { token() };
        reference(&mut input)[0].pages[0].rows[0].basis =
            if absent_on_candidate { token() } else { None };
        let baseline = without_physical_pointers(&input);
        for (old, full) in [(1, 0), (0, 1)] {
            let candidate = format!("/input/original/tables/{old}/pages/0/rows/0");
            let reference = format!("/input/refresh/reference/{full}/pages/0/rows/0");
            let (missing, present, reason) = if absent_on_candidate {
                (
                    &candidate,
                    &reference,
                    "candidate reports no basis and the reference reports basis \"unspecified\"",
                )
            } else {
                (
                    &reference,
                    &candidate,
                    "candidate reports basis \"unspecified\" and the reference reports no basis",
                )
            };
            let mut wire = json!({"format": crate::FORMAT, "kind": "inventory", "input": input});
            // Exercise both an explicit null and an omitted field through the reader.
            for omit in [false, true] {
                if omit {
                    wire.pointer_mut(missing)
                        .unwrap()
                        .as_object_mut()
                        .unwrap()
                        .remove("basis");
                }
                let raw = serde_json::to_vec(&wire).unwrap();
                let crate::Product::Review(reading) =
                    crate::analyze(&raw, crate::Mode::Inspect, &[]).unwrap()
                else {
                    panic!("expected an inventory review");
                };
                reading.validate(&raw).unwrap();
                for id in ["compare-manager", "compare-edge"] {
                    let item = finding(&reading.assessment, id);
                    assert_eq!(item.decision, Block);
                    assert!(item.detail.contains(reason), "{}", item.detail);
                    assert!(item.detail.contains("manager/generation-1/7"));
                    assert!(item.witnesses.contains(missing));
                    assert!(!item.witnesses.contains(&format!("{missing}/basis")));
                    assert!(item.witnesses.contains(present));
                    assert!(item.witnesses.contains(&format!("{present}/basis")));
                }
            }
            reorder(&mut input);
            assert_eq!(baseline, without_physical_pointers(&input));
        }
    }
}

#[test]
fn a_downstream_extension_cites_the_branch_and_its_actual_continuation() {
    let mut input = sample();
    reference(&mut input)[0].pages[0].rows[0].depends_on = Some(Binding {
        scope: "edge".into(),
        epoch: "boot-2".into(),
        if_index: 7,
    });
    let before = without_physical_pointers(&input);
    for (old, full) in [(1, 0), (0, 1)] {
        let report = evaluate(&input).unwrap();
        assert_witnesses(&input, &report);
        let item = finding(&report, "compare-edge");
        assert_eq!(item.decision, Block);
        assert!(
            item.detail
                .contains("For index 11 at manager/generation-1/7")
        );
        assert!(item.detail.contains("candidate path ends here"));
        assert!(
            item.detail
                .contains("reference path continues to edge/boot-2/7")
        );
        let candidate = format!("/input/original/tables/{old}/pages/0/rows/0");
        let reference = format!("/input/refresh/reference/{full}/pages/0/rows/0");
        assert!(item.witnesses.contains(&candidate));
        assert!(!item.witnesses.contains(&format!("{candidate}/depends_on")));
        assert!(item.witnesses.contains(&format!("{reference}/depends_on")));
        reorder(&mut input);
        assert_eq!(before, without_physical_pointers(&input));
    }
}

#[test]
fn inherited_receipt_preserves_the_cut_that_rejected_it_and_rechecks_current_age() {
    for observed in [100, 105, 110, 111] {
        let mut input = sample();
        input.original.tables[1].observed = observed;
        reference(&mut input)[0].observed = observed;
        let baseline = without_physical_pointers(&input);
        for _ in 0..2 {
            let report = evaluate(&input).unwrap();
            assert_witnesses(&input, &report);
            let original = finding(&report, "original-manager");
            let inherited = finding(&report, "candidate-manager");
            let expected = if observed > 100 { Hold } else { Clear };
            assert_eq!(report.decision, expected);
            assert_eq!(original.decision, expected);
            assert_eq!(inherited.decision, expected);
            assert_eq!(finding(&report, "compare-manager").decision, expected);
            assert!(inherited.detail.contains("At second 110"));
            for item in [original, inherited] {
                assert_eq!(
                    item.detail.contains("after the original cut at second 100"),
                    observed > 100
                );
            }
            assert_eq!(
                inherited
                    .detail
                    .contains("after the successor cut at second 110"),
                observed > 110
            );
            if let Some(age) = 110_u32.checked_sub(observed) {
                assert!(
                    inherited
                        .detail
                        .contains(&format!("observed at {observed}, age {age} s"))
                );
            } else {
                assert!(inherited.detail.contains("age unknown"));
            }
            if observed > 100 {
                assert!(original.detail.contains("age unknown"));
                assert!(inherited.detail.contains("Scoped total unknown"));
            }
            for pointer in ["/input/original/at", "/input/refresh/at"] {
                assert!(inherited.witnesses.iter().any(|p| p == pointer));
            }
            reorder(&mut input);
            assert_eq!(baseline, without_physical_pointers(&input));
        }
    }
}

#[test]
fn retained_observation_is_rechecked_for_expiry_and_replacement_must_advance() {
    let mut input = sample();
    input.scopes[1].max_age = 15;
    assert_eq!(evaluate(&input).unwrap().decision, Clear);
    input.scopes[1].max_age = 14;
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Hold);
    assert_eq!(finding(&report, "original-manager").decision, Clear);
    assert!(
        finding(&report, "candidate-manager")
            .detail
            .contains("expired")
    );
    assert_eq!(finding(&report, "candidate-edge").decision, Hold);

    let mut input = sample();
    update(&mut input).replacements[0].observed = 99;
    assert_eq!(evaluate(&input).unwrap().decision, Hold);
    update(&mut input).replacements[0].observed = 111;
    assert_eq!(evaluate(&input).unwrap().decision, Hold);
}

#[test]
fn no_walk_shortcuts_even_when_the_count_matches() {
    for variant in 0..10 {
        let mut input = sample();
        let table = &mut update(&mut input).replacements[0];
        match variant {
            0 => table.pages[0].snapshot = "moving".into(),
            1 => table.pages[0].terminal = true,
            2 => table.pages[1].terminal = false,
            3 => table.pages[1].number = 3,
            4 => table.pages[1].number = 1,
            5 => table.pages[0].rows[0].ordinal = 32,
            6 => table.pages[0].rows[0].if_index = 11,
            7 => table.pages[0].rows[0].port = "east".into(),
            8 => table.reported = Some(0),
            _ => table.pages.clear(),
        }
        let report = evaluate(&input).unwrap();
        assert_eq!(report.decision, Hold, "{variant}");
        assert_eq!(finding(&report, "candidate-edge").decision, Hold);
        assert_eq!(finding(&report, "bindings-edge").decision, Hold);
    }
    for view in [
        View::Denied,
        View::Failed,
        View::Unsupported,
        View::Filtered,
        View::Partial,
    ] {
        let mut input = sample();
        update(&mut input).replacements[0].view = view;
        assert_eq!(evaluate(&input).unwrap().decision, Hold);
    }
}

#[test]
fn absence_of_full_reference_and_reused_receipts_withhold_equivalence() {
    let mut input = sample();
    update(&mut input).reference = None;
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Hold);
    assert_eq!(finding(&report, "candidate-edge").decision, Clear);
    assert_witnesses(&input, &report);

    let mut input = sample();
    reference(&mut input)[0].receipt = "manager-old".into();
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Hold);
    assert_eq!(finding(&report, "original-manager").decision, Clear);
    assert!(
        finding(&report, "reference-manager")
            .detail
            .contains("reused receipt")
    );
    let mut input = sample();
    let mut extra = input.original.tables[1].clone();
    extra.receipt = "unplanned".into();
    update(&mut input).replacements.push(extra);
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Hold);
    assert_eq!(finding(&report, "plan").decision, Hold);
    assert!(
        finding(&report, "candidate-manager")
            .detail
            .contains("Inherited receipt")
    );
}

#[test]
fn cycles_unknown_state_and_unavailable_bindings_are_not_absences() {
    for variant in 0..4 {
        let mut input = sample();
        input.refresh = None;
        let row = &mut input.original.tables[1].pages[0].rows[0];
        if variant == 0 {
            row.state = State::Unknown;
        } else {
            row.depends_on = Some(Binding {
                scope: "edge".into(),
                epoch: if variant == 1 { "stale" } else { "boot-1" }.into(),
                if_index: if variant == 2 { 99 } else { 11 },
            });
        }
        let report = evaluate(&input).unwrap();
        assert_eq!(report.decision, Hold);
        assert_eq!(finding(&report, "original-edge").decision, Hold);
        assert_eq!(finding(&report, "original-manager").decision, Hold);
        assert!(
            finding(&report, "original-manager")
                .detail
                .contains("Scoped total 1")
        );
    }
}

#[test]
fn malformed_shapes_and_scope_escape_are_errors() {
    for variant in 0..13 {
        let mut input = sample();
        match variant {
            0 => input.scopes.clear(),
            1 => input.scopes[1].id = "edge".into(),
            2 => input.scopes[0].context = "x".repeat(49),
            3 => input.scopes[0].issuer = "a/b".into(),
            4 => input.original.tables[0].pages[0].number = 0,
            5 => input.original.tables[0].pages[0].rows[0].ordinal = 0,
            6 => input.original.tables[0].pages[0].rows[0].if_index = 0,
            7 => input.original.tables[1].scope = "unplanned".into(),
            8 => {
                input.original.tables[0].pages[0].rows[1]
                    .depends_on
                    .as_mut()
                    .unwrap()
                    .scope = "foreign".into()
            }
            9 => update(&mut input).at = 100,
            10 => update(&mut input).replace.push("edge".into()),
            11 => update(&mut input).replace.clear(),
            _ => {
                let rows = &mut input.original.tables[0].pages[0].rows;
                rows.resize(33, rows[0].clone());
            }
        }
        assert!(evaluate(&input).is_err(), "{variant}");
    }
    let mut wire = serde_json::to_value(sample()).unwrap();
    wire["original"]["tables"][0]["pages"][0]["rows"][0]["answer"] = json!("clear");
    assert!(serde_json::from_value::<Input>(wire).is_err());
}

fn reorder(input: &mut Input) {
    input.scopes.reverse();
    let refresh = input.refresh.as_mut().unwrap();
    refresh.replace.reverse();
    for tables in [
        &mut input.original.tables,
        &mut refresh.replacements,
        refresh.reference.as_mut().unwrap(),
    ] {
        tables.reverse();
        for table in tables {
            table.pages.reverse();
            for page in &mut table.pages {
                page.rows.reverse();
            }
        }
    }
}

fn without_physical_pointers(input: &Input) -> Assessment {
    let mut report = evaluate(input).unwrap();
    assert_witnesses(input, &report);
    for item in &mut report.findings {
        item.witnesses.clear();
    }
    report
}

#[test]
fn permutation_never_picks_a_winner_for_disputed_receipts_or_duplicate_keys() {
    for variant in 0..4 {
        let mut input = sample();
        if variant == 1 {
            let mut dispute = update(&mut input).replacements[0].clone();
            dispute.view = View::Partial;
            update(&mut input).replacements.push(dispute);
        } else if variant == 2 {
            update(&mut input).replacements[0].pages[0].rows[0].if_index = 11;
        } else if variant == 3 {
            input = example("basis-change").unwrap();
        }
        let baseline = without_physical_pointers(&input);
        reorder(&mut input);
        assert_eq!(baseline, without_physical_pointers(&input));
    }
}

#[test]
fn boundary_values_include_zero_age_and_largest_native_index() {
    let mut input = sample();
    input.refresh = None;
    input.original.at = u32::MAX;
    for scope in &mut input.scopes {
        scope.max_age = 0;
    }
    for table in &mut input.original.tables {
        table.observed = u32::MAX;
    }
    let row = &mut input.original.tables[0].pages[0].rows[0];
    row.if_index = u32::MAX;
    row.ordinal = u16::MAX;
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Clear);
    assert_witnesses(&input, &report);
}

#[test]
fn bounded_full_roster_traces_every_link_without_recursion() {
    let name = |index: usize| format!("{index:048}");
    let scopes = (0..MAX_SCOPES)
        .map(|i| Scope {
            id: name(i),
            issuer: name(i),
            origin: Origin::Device,
            subject: name(i),
            context: name(i),
            max_age: 20,
        })
        .collect::<Vec<_>>();
    let tables = |round: usize, observed: u32| {
        (0..MAX_SCOPES)
            .map(|s| {
                let snapshot = name(100 * round + s);
                let pages = (0..MAX_PAGES)
                    .map(|p| {
                        let rows = (0..4)
                            .map(|i| {
                                let index = usize::from(p) * 4 + i;
                                let next = s * MAX_ROWS + index + 1;
                                let depends_on = (next < MAX_SCOPES * MAX_ROWS).then(|| Binding {
                                    scope: name(next / MAX_ROWS),
                                    epoch: name(next / MAX_ROWS),
                                    if_index: (next % MAX_ROWS + 1) as u32,
                                });
                                Row {
                                    ordinal: (index + 1) as u16,
                                    if_index: (index + 1) as u32,
                                    port: name(index),
                                    state: State::Up,
                                    basis: Some(name(index)),
                                    depends_on,
                                }
                            })
                            .collect();
                        Page {
                            number: p + 1,
                            terminal: p + 1 == MAX_PAGES,
                            snapshot: snapshot.clone(),
                            rows,
                        }
                    })
                    .collect();
                Table {
                    scope: name(s),
                    receipt: snapshot.clone(),
                    epoch: name(s),
                    snapshot,
                    observed,
                    view: View::Full,
                    reported: Some(MAX_ROWS as u32),
                    pages,
                }
            })
            .collect::<Vec<_>>()
    };
    let mut input = Input {
        scopes,
        original: Cut {
            at: 10,
            tables: tables(1, 10),
        },
        refresh: Some(Refresh {
            at: 20,
            replace: (0..MAX_SCOPES).map(name).collect(),
            replacements: tables(2, 20),
            reference: Some(tables(3, 20)),
        }),
    };
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Clear);
    assert_eq!(report.findings.len(), 41);
    assert_witnesses(&input, &report);
    let last = &mut reference(&mut input)[MAX_SCOPES - 1].pages[usize::from(MAX_PAGES) - 1].rows[3];
    last.basis = Some("different".into());
    let changed = evaluate(&input).unwrap();
    assert_eq!(changed.decision, Block);
    let first = finding(&changed, &format!("compare-{}", name(0)));
    assert_eq!(first.decision, Block);
    assert!(first.detail.contains("explanations differ"));
    assert_witnesses(&input, &changed);
}

#[test]
fn declared_edges_survive_an_unknown_prefix_or_an_unresolved_target() {
    for from_candidate in [true, false] {
        for (left, right, expected) in [
            (None, Some(7), Block),      // known edge
            (None, Some(11), Block),     // cycle
            (None, Some(91), Block),     // unobserved target
            (Some(92), Some(91), Block), // both unobserved but different
            (Some(91), Some(91), Hold),  // equal declarations cannot prove the suffix
            (None, None, Hold),          // no observed disagreement
        ] {
            let mut input = sample();
            update(&mut input).replacements[0].pages[1].rows[0].state = State::Unknown;
            let edge = |if_index| Binding {
                scope: "edge".into(),
                epoch: "boot-2".into(),
                if_index,
            };
            let (l, r) = if from_candidate {
                (right, left)
            } else {
                (left, right)
            };
            input.original.tables[1].pages[0].rows[0].depends_on = l.map(edge);
            reference(&mut input)[0].pages[0].rows[0].depends_on = r.map(edge);
            let baseline = without_physical_pointers(&input);
            for (old, full) in [(1, 0), (0, 1)] {
                let report = evaluate(&input).unwrap();
                assert_witnesses(&input, &report);
                let item = finding(&report, "compare-edge");
                assert_eq!(item.decision, expected, "{}", item.detail);
                assert!(item.detail.contains("unresolved indices include 11"));
                if expected == Block {
                    assert!(item.detail.contains("at manager/generation-1/7"));
                    assert_eq!(finding(&report, "compare-manager").decision, Block);
                    for (path, has_field) in [
                        (
                            format!("/input/original/tables/{old}/pages/0/rows/0"),
                            l.is_some(),
                        ),
                        (
                            format!("/input/refresh/reference/{full}/pages/0/rows/0"),
                            r.is_some(),
                        ),
                    ] {
                        assert!(item.witnesses.contains(&path));
                        assert_eq!(
                            item.witnesses.contains(&format!("{path}/depends_on")),
                            has_field
                        );
                    }
                    if right.is_some_and(|v| v != 7) {
                        assert!(item.detail.contains("next step is unresolved"));
                        assert!(!item.detail.contains("continues to"));
                    }
                }
                reorder(&mut input);
                assert_eq!(baseline, without_physical_pointers(&input));
            }
        }
    }
}

#[test]
fn equal_edges_with_a_missing_successor_are_not_a_proven_path_change() {
    let mut input = sample();
    reference(&mut input)[0].view = View::Partial;
    let same = without_physical_pointers(&input);
    for _ in 0..2 {
        let report = evaluate(&input).unwrap();
        let comparison = finding(&report, "compare-edge");
        assert_eq!(comparison.decision, Hold, "{}", comparison.detail);
        assert!(!comparison.detail.contains("ends here"));
        assert!(!comparison.detail.contains("successor results disagree"));
        assert_witnesses(&input, &report);
        reorder(&mut input);
        assert_eq!(same, without_physical_pointers(&input));
    }
}
