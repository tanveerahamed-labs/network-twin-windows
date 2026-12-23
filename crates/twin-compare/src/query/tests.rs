use super::*;
use serde_json::json;

fn case(name: &str) -> Input {
    example(name).expect("valid synthetic example")
}

fn baseline() -> Input {
    case("baseline")
}

fn check(input: &Input) -> Report {
    evaluate(input).expect("well-bound query")
}

fn first(input: &Input) -> Page {
    preview(input, None).expect("authorized first page")
}

fn advance(input: &Input, c: &Cursor) -> Page {
    preview(input, Some(c)).expect("fresh cursor")
}

#[test]
fn deterministic_round_trip_for_every_case() -> Result<()> {
    assert_eq!(CASES[0], "baseline");
    let mut distinct = BTreeSet::new();
    for name in CASES {
        let input = example(name)?;
        let wire = serde_json::to_vec(&input)?;
        let replay = serde_json::from_slice(&wire)?;
        assert_eq!(input, replay);
        let a = evaluate(&input)?;
        assert!(a.findings.iter().all(|f| distinct.insert(f.id.clone())));
        let b = evaluate(&replay)?;
        assert_eq!(a, b);
        assert_eq!(a, serde_json::from_slice(&serde_json::to_vec(&a)?)?);
        assert_eq!(a.proof.result_revision, first(&input).result_revision);
        assert!(a.findings.iter().all(|f| validate::identifier(&f.id)));
    }
    assert!(example("arbitrary").is_err());
    Ok(())
}

#[test]
fn four_truths_and_declared_units() {
    let mut i = case("comparable-scope");
    let r = check(&i);
    assert_eq!(
        r.totals,
        Totals {
            confirmed: 3,
            excluded: 1,
            unknown: 1,
            conflict: 1
        }
    );
    assert_eq!(r.result_ids, ["p5", "p3", "p1", "p2"]);
    assert_eq!(r.proof.classifications.len(), 7);
    assert_eq!(r.proof.classifications[5].truth, Truth::Unknown);
    assert_eq!(r.proof.classifications[6].truth, Truth::Conflict);
    assert_eq!(r.decision, Verdict::Hold);
    assert!(!r.exportable);
    assert_eq!(r.groups.len(), 2);
    assert_eq!(r.groups[0].totals.confirmed, 2);
    assert_eq!(r.groups[1].totals.confirmed, 1);
    i.question.unit = Unit::Record;
    assert_eq!(check(&i).totals.confirmed, 4);
    i.question.filter = Filter::Not(Box::new(i.question.filter));
    let r = check(&i);
    assert_eq!(
        r.totals,
        Totals {
            confirmed: 1,
            excluded: 4,
            unknown: 1,
            conflict: 1
        }
    );
    assert_eq!(r.result_ids, ["p4"]);
}

#[test]
fn existential_unit_keeps_per_record_gaps_and_rejects_split_grouping() {
    let mut i = baseline();
    i.snapshot.rows[0].data = Data::Inventory {
        speed_mbps: vec![],
        interface_count: vec![],
        prefixes: vec![],
        roles: vec![],
        bays: vec![],
        operational_states: vec![],
    };
    let r = check(&i);
    assert_eq!(r.proof.classifications[0].truth, Truth::Unknown);
    assert_eq!(r.proof.classifications[0].unit_truth, Truth::True);
    assert_eq!(r.totals.confirmed, 3);
    assert!(!r.exportable);
    i.question.group_by = vec![Field::Speed];
    assert!(evaluate(&i).is_err());
    i.question.unit = Unit::Record;
    assert!(evaluate(&i).is_ok());
}

#[test]
fn stable_scoped_order_and_normalized_sets() {
    let mut i = case("typed-path");
    let a = check(&i);
    assert_eq!(a.result_ids, ["p3", "p1", "p2"]);
    assert_eq!(a.totals.confirmed, 2);
    i.snapshot.rows.reverse();
    i.snapshot.entities.reverse();
    i.snapshot.coverage.expected_ids.reverse();
    if let Filter::And(terms) = &mut i.question.filter {
        terms.reverse();
        terms.push(terms[0].clone());
        for f in terms {
            if let Filter::In { values, .. } = f {
                values.push(values[0].clone());
            }
        }
    }
    assert_eq!(check(&i), a);
    i.question.join = None;
    assert!(evaluate(&i).is_err());
}

#[test]
fn no_cross_realm_or_stale_generation_join() {
    let mut i = case("typed-path");
    let mut other = i.snapshot.entities[1].key.clone();
    other.realm = "green".into();
    i.snapshot.entities[2].upstream = Link::Peer(other);
    assert!(evaluate(&i).is_err());
    let mut i = case("typed-path");
    let mut stale = i.snapshot.entities[1].key.clone();
    stale.generation += 1;
    i.question.filter = Filter::Related { target: stale };
    assert!(evaluate(&i).is_err());
    let mut i = case("typed-path");
    i.snapshot.entities.push(i.snapshot.entities[0].clone());
    assert!(evaluate(&i).is_err());
    let mut i = baseline();
    i.question.filter = Filter::Related {
        target: i.snapshot.entities[1].key.clone(),
    };
    assert!(evaluate(&i).is_err());
}

#[test]
fn incomplete_relationships_and_cycles_cannot_prove_absence() {
    let mut i = case("typed-path");
    i.question.filter = Filter::PathContains {
        target: i.snapshot.entities[0].key.clone(),
    };
    i.snapshot.entities[1].upstream = Link::Peer(i.snapshot.entities[2].key.clone());
    assert_eq!(check(&i).totals.unknown, 2);
    i.snapshot.entities[1].upstream = Link::Conflict;
    assert_eq!(check(&i).totals.conflict, 2);
    i.snapshot.entities[1].upstream = Link::Unknown;
    assert_eq!(check(&i).totals.unknown, 2);
    i.snapshot.entities[1].upstream = Link::End;
    assert_eq!(check(&i).totals.excluded, 4);
}

#[test]
fn half_open_clock_and_canonical_prefix() {
    let mut i = baseline();
    i.question.filter = Filter::Overlaps {
        field: Field::Effective,
        interval: Interval {
            start: 130,
            end: 131,
        },
    };
    assert_eq!(check(&i).totals.confirmed, 0);
    i.question.filter = Filter::Within {
        field: Field::Prefix,
        network: Prefix {
            network: Ipv4Addr::UNSPECIFIED,
            length: 0,
        },
    };
    assert_eq!(check(&i).totals.confirmed, 4);
    for length in [24, 33, 255] {
        i.question.filter = Filter::Within {
            field: Field::Prefix,
            network: Prefix {
                network: Ipv4Addr::new(192, 0, 2, 1),
                length,
            },
        };
        assert!(evaluate(&i).is_err());
    }
    i.question.filter = Filter::Less {
        field: Field::Speed,
        value: Value::Number(1000),
    };
    assert_eq!(check(&i).result_ids, ["p4"]);
    i.snapshot.rows[0].known_at = 151;
    assert!(evaluate(&i).is_err());
    i.snapshot.rows[0].known_at = 150;
    i.snapshot.rows[0].effective.end = 100;
    assert!(evaluate(&i).is_err());
}

#[test]
fn schema_rejects_arbitrary_operators_fields_and_wrong_types() -> Result<()> {
    let mut i = baseline();
    for bad in [
        json!({"run_script":"return true"}),
        json!({"eq":{"field":"row.id.v2","value":{"text":"p1"}}}),
        json!({"eq":{"field":"row.id.v1","value":{"text":"p1"},"extra":10}}),
    ] {
        assert!(serde_json::from_value::<Filter>(bad).is_err());
    }
    let mut wire = serde_json::to_value(&i)?;
    wire["question"]["join"] = json!("bare_address");
    assert!(serde_json::from_value::<Input>(wire).is_err());
    for bad in [
        Filter::Eq {
            field: Field::Speed,
            value: Value::Text("1000".into()),
        },
        Filter::AtLeast {
            field: Field::Site,
            value: Value::Text("west".into()),
        },
        Filter::In {
            field: Field::Id,
            values: vec![],
        },
        Filter::And(vec![]),
        Filter::Or(vec![Filter::All; 65]),
        Filter::Eq {
            field: Field::Verdict,
            value: Value::Verdict(Verdict::Clear),
        },
    ] {
        i.question.filter = bad;
        assert!(evaluate(&i).is_err());
    }
    Ok(())
}

#[test]
fn scope_authorized_before_name_resolution() {
    let mut i = baseline();
    i.question.pin.scope = "elsewhere".into();
    i.snapshot.rows[0].subject.object = "unbound-secret".into();
    let msg = evaluate(&i).unwrap_err().to_string();
    assert!(msg.contains("not authorized"));
    assert!(!msg.contains("unbound"));
    let mut i = baseline();
    i.snapshot.pin.root = "substitution".into();
    assert!(evaluate(&i).is_err());
    let mut i = baseline();
    i.grant.released = false;
    assert!(evaluate(&i).is_err());
}

#[test]
fn bound_pages_cover_precise_order_and_cannot_export_partially() -> Result<()> {
    let mut i = baseline();
    let r = evaluate(&i)?;
    let p = first(&i);
    assert!(r.exportable && !p.exportable);
    let c = p.next.expect("second page");
    let c: Cursor = serde_json::from_slice(&serde_json::to_vec(&c)?)?;
    i.now += 1;
    i.snapshot.rows.reverse();
    let last = advance(&i, &c);
    assert_eq!(p.totals, last.totals);
    assert_eq!(p.result_revision, last.result_revision);
    assert!(!last.exportable && last.next.is_none());
    assert_eq!(
        p.rows
            .into_iter()
            .chain(last.rows)
            .map(|x| x.id)
            .collect::<Vec<_>>(),
        r.result_ids
    );
    i.question.page_size = 4;
    assert!(first(&i).exportable);
    i.grant.allow_export = false;
    assert!(!first(&i).exportable);
    assert!(!check(&i).exportable);
    Ok(())
}

#[test]
fn changed_authorization_parameters_or_result_reject_a_cursor() {
    let original = baseline();
    let cursor = first(&original).next.expect("second page");
    let stale = |i: &Input| assert!(preview(i, Some(&cursor)).is_err());
    let mut i = original.clone();
    i.grant.access_version += 1;
    i.question.access_version += 1;
    stale(&i);
    let mut i = original.clone();
    i.question.audience = "other".into();
    i.grant.audience = "other".into();
    stale(&i);
    let mut i = original.clone();
    i.question.pin.root = "other".into();
    i.grant.pin = i.question.pin.clone();
    i.snapshot.pin = i.question.pin.clone();
    stale(&i);
    let mut i = original.clone();
    i.question.order.descending = false;
    stale(&i);
    let mut i = original.clone();
    i.question.columns.pop();
    stale(&i);
    let mut i = original.clone();
    i.question.filter = Filter::All;
    stale(&i);
    let mut i = original.clone();
    i.question.unit = Unit::Record;
    stale(&i);
    let mut i = original.clone();
    i.snapshot.rows[3].known_at -= 1; // only an excluded row changed
    assert_eq!(check(&original).result_ids, check(&i).result_ids);
    stale(&i);
    let mut i = original.clone();
    i.now = i.question.expires_at;
    stale(&i);
    let mut i = original.clone();
    i.now -= 1;
    stale(&i);
    let mut i = original.clone();
    i.grant.released = false;
    stale(&i);
    let mut i = original.clone();
    i.grant.expires_at = i.now;
    stale(&i);
    let mut i = original.clone();
    i.grant.allow_export = false;
    stale(&i);
    for offset in [0, 1, 3, usize::MAX] {
        let mut c = cursor.clone();
        c.offset = offset;
        assert!(preview(&original, Some(&c)).is_err());
    }
}

#[test]
fn budget_is_global_and_truncation_never_exports() -> Result<()> {
    let mut i = case("truncated");
    let r = check(&i);
    let p = first(&i);
    assert!(r.proof.truncated && !r.exportable);
    assert_eq!(r.result_ids.len(), 4);
    let last = advance(&i, &p.next.expect("next page"));
    assert_eq!(last.rows.len(), 1);
    assert!(last.truncated && !last.exportable && last.next.is_none());
    i.question.output_budget = serde_json::to_vec(&p.rows)?.len();
    let p = first(&i);
    assert_eq!(p.rows.len(), 2);
    assert!(p.next.is_none() && p.truncated && !p.exportable);
    i.question.output_budget = 1;
    let p = first(&i);
    assert!(p.rows.is_empty() && p.next.is_none() && p.truncated && !p.exportable);
    Ok(())
}

#[test]
fn distinguish_verified_empty_partial_invisible_and_restricted() {
    let empty = check(&case("verified-empty"));
    assert_eq!(empty.proof.population, Population::Empty);
    assert!(empty.exportable);
    let invisible = check(&case("invisible"));
    assert_eq!(invisible.proof.population, Population::Invisible);
    assert_eq!(invisible.proof.hidden_subjects, Some(5));
    assert!(invisible.proof.gaps.is_empty() && !invisible.exportable);
    let partial = check(&case("moving-boundary"));
    assert_eq!(partial.proof.population, Population::Partial);
    assert_eq!(
        partial.proof.gaps,
        [Gap::MovingPageBoundary, Gap::MissingRecords]
    );
    assert!(!partial.exportable);
    let missing = check(&case("missing-controller"));
    assert_eq!(missing.proof.gaps, [Gap::MissingControllerScope]);
    let mut i = case("limited");
    let limited = check(&i);
    assert_eq!(limited.proof.hidden_subjects, None);
    assert_eq!(limited.proof.population, Population::Restricted);
    assert!(!limited.exportable);
    let page = first(&i);
    i.snapshot.coverage.hidden_subjects = 0;
    assert_eq!(check(&i), limited);
    assert_eq!(first(&i), page);
}

#[test]
fn exact_population_detects_equal_count_substitution() {
    let mut i = baseline();
    i.snapshot.rows[0].id = "substitute".into();
    let result = check(&i);
    assert_eq!(result.proof.missing_ids, ["p1"]);
    assert_eq!(result.proof.unexpected_ids, ["substitute"]);
    assert_eq!(
        result.proof.gaps,
        [Gap::MissingRecords, Gap::UnexpectedRecords]
    );
    assert!(!result.exportable);
    i.snapshot.rows[0].id = i.snapshot.rows[1].id.clone();
    assert!(evaluate(&i).is_err());
}

#[test]
fn incomplete_projection_is_independent_of_filter_truth() {
    let mut i = case("comparable-scope");
    i.question.filter = Filter::All;
    let report = check(&i);
    assert_eq!(report.totals.confirmed, 6);
    assert_eq!(report.totals.unknown, 0);
    assert_eq!(
        report.proof.classifications[5].unresolved_fields,
        [Field::Speed]
    );
    assert_eq!(
        report.proof.classifications[6].unresolved_fields,
        [Field::Speed]
    );
    assert!(!report.exportable);
    i.question.columns = vec![Field::Id];
    assert!(!check(&i).exportable); // still sorting by an unresolved field
    i.question.order.field = Field::Id;
    assert!(check(&i).exportable); // the question no longer requests that evidence
    i.question.group_by = vec![Field::Speed];
    assert!(!check(&i).exportable);
}

#[test]
fn unprojected_unknown_and_conflict_survive_page_and_proof_rendering() -> Result<()> {
    let mut input = case("comparable-scope");
    let s = &mut input.snapshot;
    s.rows.retain(|r| matches!(r.id.as_str(), "p6" | "p7"));
    s.coverage.expected_ids = vec!["p6".into(), "p7".into()];
    s.rows[1].data = Data::Inventory {
        speed_mbps: vec![10, 20],
        interface_count: vec![],
        prefixes: vec![],
        roles: vec![],
        bays: vec![],
        operational_states: vec![],
    };
    s.coverage.hidden_subjects = 42;
    input.grant.disclose_hidden_count = false;
    input.question.columns = vec![Field::Id];
    input.question.filter = Filter::All;
    input.question.explanation = Explanation::Witness;
    input.question.page_size = 1;
    for (sort, group) in [
        (Field::Speed, vec![]),
        (Field::Id, vec![Field::Speed]),
        (Field::Speed, vec![Field::Speed]),
    ] {
        input.question.order = Order {
            field: sort,
            descending: false,
        };
        input.question.group_by = group;
        let report = evaluate(&input)?;
        assert_eq!(report.totals.confirmed, 2);
        assert_eq!(report.proof.hidden_subjects, None);
        assert!(!report.exportable);
        if !input.question.group_by.is_empty() {
            assert_eq!(report.groups[0].key, [Cell::Unknown]);
            assert_eq!(report.groups[1].key, [Cell::Conflict(vec![])]);
        }
        let proof = serde_json::to_value(&report.proof)?;
        let a = first(&input);
        let c: Cursor = serde_json::from_value(serde_json::to_value(a.next.as_ref().unwrap())?)?;
        let b = advance(&input, &c);
        assert!(b.next.is_none());
        for (index, page, id, reason) in [
            (0, a, "p6", UnresolvedReason::Unknown),
            (1, b, "p7", UnresolvedReason::Conflict),
        ] {
            assert_eq!(page.result_revision, report.proof.result_revision);
            assert!(!page.exportable);
            let rendered = serde_json::to_value(&page)?;
            let row = &rendered["rows"][0];
            assert_eq!(row["cells"], json!([{"known":{"text":id}}]));
            assert_eq!(row["witness"], proof["classifications"][index]);
            assert_eq!(
                row["witness"]["unresolved_fields"],
                json!(["inventory.speed_mbps.v1"])
            );
            assert_eq!(
                row["witness"]["unresolved_reasons"],
                json!({"inventory.speed_mbps.v1":reason})
            );
            assert_eq!(row["witness"]["truth"], json!("true"));
            assert_eq!(serde_json::from_value::<Page>(rendered)?, page);
        }
        let mut changed = input.clone();
        changed.snapshot.rows[0].data = Data::Inventory {
            speed_mbps: vec![10, 20],
            interface_count: vec![],
            prefixes: vec![],
            roles: vec![],
            bays: vec![],
            operational_states: vec![],
        };
        assert!(preview(&changed, Some(&c)).is_err());
    }
    Ok(())
}

#[test]
fn interface_count_lower_bound_is_the_only_change_and_unknown_survives() -> Result<()> {
    let low = interface_count_example(2)?;
    let high = interface_count_example(10)?;
    let mut wire = serde_json::to_value(&low)?;
    let rows = &wire["snapshot"]["rows"];
    assert_eq!(rows[0]["data"]["inventory"]["interface_count"], json!([2]));
    assert_eq!(rows[1]["data"]["inventory"]["interface_count"], json!([10]));
    assert!(
        rows[2]["data"]["inventory"]
            .get("interface_count")
            .is_none()
    );
    assert_eq!(
        wire["question"]["filter"],
        json!({"at_least":{"field":"inventory.interface_count.v1","value":{"number":2}}})
    );
    wire["question"]["filter"]["at_least"]["value"]["number"] = json!(10);
    assert_eq!(wire, serde_json::to_value(&high)?);
    let a = evaluate(&low)?;
    let b = evaluate(&high)?;
    assert_ne!(a.proof.question_id, b.proof.question_id);
    assert_ne!(a.proof.result_revision, b.proof.result_revision);
    assert_eq!(a.result_ids, ["obs-a", "obs-b"]);
    assert_eq!(b.result_ids, ["obs-b"]);
    for (input, report, truth, counts) in [
        (&low, &a, Truth::True, vec![2, 10]),
        (&high, &b, Truth::False, vec![10]),
    ] {
        let page = first(input);
        assert_eq!(page.result_revision, report.proof.result_revision);
        assert!(page.next.is_none() && !page.truncated);
        assert_eq!(report.proof.population, Population::Admitted);
        assert_eq!(report.decision, Verdict::Hold);
        assert!(!report.exportable && !page.exportable);
        assert_eq!(
            report.totals,
            Totals {
                confirmed: counts.len(),
                excluded: 2 - counts.len(),
                unknown: 1,
                conflict: 0,
            }
        );
        assert_eq!(page.totals, report.totals);
        assert_eq!(page.rows.len(), counts.len());
        for (row, count) in page.rows.iter().zip(counts) {
            assert_eq!(row.cells[2], Cell::Known(Value::Number(count)));
        }
        let classes = &report.proof.classifications;
        assert_eq!(classes.len(), 3);
        for ((class, original), expected) in
            classes
                .iter()
                .zip(&low.snapshot.rows)
                .zip([truth, Truth::True, Truth::Unknown])
        {
            assert_eq!(class.id, original.id);
            assert_eq!(class.subject, original.subject);
            assert_eq!((class.truth, class.unit_truth), (expected, expected));
        }
        assert!(classes[0].predicate_causes.is_empty());
        assert!(classes[0].unresolved_fields.is_empty());
        assert_eq!(
            classes[2].predicate_causes,
            [PredicateCause {
                leaf: 0,
                field: Some(Field::InterfaceCount),
                reason: UnresolvedReason::Unknown,
            }]
        );
    }
    assert_eq!(a.proof.classifications[2], b.proof.classifications[2]);
    Ok(())
}

fn interface_counts(row: &mut Record) -> &mut Vec<u64> {
    let Data::Inventory {
        interface_count, ..
    } = &mut row.data
    else {
        panic!("expected inventory")
    };
    interface_count
}

#[test]
fn interface_count_does_not_coerce_missing_to_zero_or_round_large_integers() -> Result<()> {
    let mut input = interface_count_example(0)?;
    *interface_counts(&mut input.snapshot.rows[0]) = vec![0];
    let report = check(&input);
    assert_eq!(report.result_ids, ["obs-a", "obs-b"]);
    assert_eq!(report.totals.unknown, 1);
    let above_exact_float = (1_u64 << 53) + 1;
    *interface_counts(&mut input.snapshot.rows[1]) = vec![above_exact_float];
    *interface_counts(&mut input.snapshot.rows[0]) = vec![above_exact_float - 1];
    input.question.filter = Filter::interface_count_at_least(above_exact_float);
    let replay: Input = serde_json::from_slice(&serde_json::to_vec(&input)?)?;
    assert_eq!(check(&replay).result_ids, ["obs-b"]);
    *interface_counts(&mut input.snapshot.rows[0]) = vec![u64::MAX];
    input.question.filter = Filter::interface_count_at_least(u64::MAX);
    assert_eq!(check(&input).result_ids, ["obs-a"]);
    Ok(())
}

#[test]
fn interface_count_set_evidence_and_question_bind_the_cursor() -> Result<()> {
    let mut input = interface_count_example(2)?;
    input.question.page_size = 1;
    let cursor = first(&input).next.unwrap();
    let original = check(&input);
    interface_counts(&mut input.snapshot.rows[0]).push(2);
    input.snapshot.rows.reverse();
    assert_eq!(check(&input), original);
    assert_eq!(advance(&input, &cursor).rows[0].id, "obs-b");
    input.question.filter = Filter::interface_count_at_least(1);
    assert_eq!(check(&input).result_ids, original.result_ids);
    assert!(preview(&input, Some(&cursor)).is_err());
    input.question.filter = Filter::interface_count_at_least(2);
    interface_counts(&mut input.snapshot.rows[2]).push(10);
    let disputed = check(&input);
    assert_eq!(disputed.result_ids, ["obs-b"]);
    assert_eq!(disputed.proof.classifications[0].truth, Truth::Conflict);
    assert_eq!(disputed.totals.conflict, 1);
    assert_eq!(disputed.totals.unknown, 1);
    assert!(preview(&input, Some(&cursor)).is_err());
    *interface_counts(&mut input.snapshot.rows[2]) = vec![2; 9];
    assert!(evaluate(&input).is_err());
    Ok(())
}

#[test]
fn interface_count_requires_inventory_and_unsigned_numeric_evidence() -> Result<()> {
    let old = r#"{"inventory":{"speed_mbps":[100],"prefixes":[],"roles":["edge"],"bays":[10],"operational_states":["up"]}}"#;
    assert_eq!(
        serde_json::to_string(&serde_json::from_str::<Data>(old)?)?,
        old
    );
    let mut prior = case("role-bay");
    prior.question.filter = Filter::interface_count_at_least(0);
    let result = check(&prior);
    assert_eq!(result.totals.unknown, 6);
    assert!(result.result_ids.is_empty());
    let mut input = interface_count_example(2)?;
    for invalid in [
        json!(null),
        json!(2),
        json!(["2"]),
        json!([-1]),
        json!([2.5]),
    ] {
        let mut wire = serde_json::to_value(&input.snapshot.rows[0].data)?;
        wire["inventory"]["interface_count"] = invalid;
        assert!(serde_json::from_value::<Data>(wire).is_err());
    }
    input.question.filter = Filter::AtLeast {
        field: Field::InterfaceCount,
        value: Value::Text("10".into()),
    };
    assert!(evaluate(&input).is_err());
    let mut findings = from_findings(&[])?;
    findings.question.filter = Filter::interface_count_at_least(2);
    assert!(evaluate(&findings).is_err());
    findings.question.filter = Filter::All;
    findings.question.columns.push(Field::InterfaceCount);
    assert!(evaluate(&findings).is_err());
    Ok(())
}

#[test]
fn role_bay_units_numeric_order_and_scoped_ties() {
    let mut i = case("role-bay");
    let r = check(&i);
    assert_eq!(
        r.totals,
        Totals {
            confirmed: 4,
            excluded: 0,
            unknown: 1,
            conflict: 1
        }
    );
    assert_eq!(r.result_ids, ["p4", "p3", "p5", "p1", "p2"]);
    assert_eq!(r.groups.len(), 4);
    assert_eq!(r.groups[0].key, [Cell::Known(Value::Text("edge".into()))]);
    assert_eq!(r.groups[0].totals.confirmed, 2);
    assert_eq!(r.groups[1].totals.confirmed, 2);
    assert!(!r.exportable);
    let page = first(&i);
    assert_eq!(page.rows[0].cells[3], Cell::Known(Value::Number(2)));
    i.snapshot.rows.reverse();
    let middle = advance(&i, &page.next.unwrap());
    assert_eq!(middle.rows[0].id, "p5");
    assert_eq!(middle.rows[1].id, "p1");
    assert_eq!(advance(&i, &middle.next.unwrap()).rows[0].id, "p2");
    assert_eq!(check(&i), r);
    i.question.unit = Unit::Record;
    assert_eq!(check(&i).totals.confirmed, 5);
    i.question.order.field = Field::Role;
    assert_eq!(check(&i).result_ids, ["p1", "p2", "p4", "p3", "p5"]);
    i.question.filter = Filter::Eq {
        field: Field::Role,
        value: Value::Text("uplink".into()),
    };
    assert_eq!(check(&i).result_ids, ["p3", "p5"]);
    i.question.filter = Filter::Less {
        field: Field::Bay,
        value: Value::Number(10),
    };
    assert_eq!(check(&i).result_ids, ["p4", "p3", "p5"]);
}

#[test]
fn role_bay_repeated_and_competing_readings_stay_distinct() {
    let mut i = case("role-bay");
    let r = check(&i);
    if let Data::Inventory { roles, bays, .. } = &mut i.snapshot.rows[0].data {
        roles.push("edge".into());
        bays.push(10);
    }
    if let Data::Inventory { roles, bays, .. } = &mut i.snapshot.rows[6].data {
        roles.reverse();
        bays.reverse();
    }
    assert_eq!(check(&i), r);
    let cursor = first(&i).next.unwrap();
    if let Data::Inventory { bays, .. } = &mut i.snapshot.rows[0].data {
        bays.push(11);
    }
    assert!(preview(&i, Some(&cursor)).is_err());
    let r = check(&i);
    assert_eq!(r.proof.classifications[0].truth, Truth::Conflict);
    assert_eq!(r.proof.classifications[0].unit_truth, Truth::True);
    i.question.group_by = vec![Field::Bay];
    assert!(evaluate(&i).is_err());
    i.question.unit = Unit::Record;
    assert_eq!(check(&i).totals.conflict, 2);
}

#[test]
fn role_bay_limited_witness_retains_reasons_without_values() -> Result<()> {
    let mut i = case("role-bay");
    i.question.filter = Filter::All;
    i.question.columns = vec![Field::Id];
    i.grant.disclose_hidden_count = false;
    i.snapshot.coverage.hidden_subjects = 78;
    let report = check(&i);
    assert_eq!(report.proof.hidden_subjects, None);
    assert_eq!(report.proof.population, Population::Restricted);
    assert!(!report.exportable);
    for (n, reason) in [
        (5, UnresolvedReason::Unknown),
        (6, UnresolvedReason::Conflict),
    ] {
        let row = &report.proof.classifications[n];
        assert_eq!(
            serde_json::to_value(&row.unresolved_reasons)?,
            json!({
                "inventory.role.v1":reason, "inventory.bay.v1":reason
            })
        );
    }
    assert!(!serde_json::to_string(&report)?.contains("backup"));
    let p = first(&i);
    i.snapshot.coverage.hidden_subjects = 0;
    assert_eq!(first(&i), p);
    assert_eq!(check(&i), report);
    Ok(())
}

#[test]
fn optional_role_bay_preserve_prior_json_and_enforce_type_boundaries() -> Result<()> {
    let wire = json!({"inventory":{"speed_mbps":[100],"prefixes":[]}});
    let old: Data = serde_json::from_value(wire.clone())?;
    assert_eq!(serde_json::to_value(old)?, wire);
    let mut i = baseline();
    i.question.filter = Filter::In {
        field: Field::Bay,
        values: vec![Value::Number(0), Value::Number(u64::MAX)],
    };
    assert_eq!(check(&i).totals.unknown, 4);
    for bad in [
        Filter::Eq {
            field: Field::Bay,
            value: Value::Text("2".into()),
        },
        Filter::Eq {
            field: Field::Role,
            value: Value::Number(2),
        },
        Filter::Less {
            field: Field::Role,
            value: Value::Text("uplink".into()),
        },
        Filter::In {
            field: Field::Role,
            values: vec![Value::Text(String::new())],
        },
    ] {
        i.question.filter = bad;
        assert!(evaluate(&i).is_err());
    }
    let mut findings = from_findings(&[])?;
    for f in [Field::Role, Field::Bay] {
        findings.question.columns = vec![f];
        assert!(evaluate(&findings).is_err());
    }
    Ok(())
}

#[test]
fn operational_any_counts_separate_observations_without_merging_their_readings() {
    use OperationalState::{Down, Up};
    let mut i = case("operational-any");
    let r = check(&i);
    assert_eq!(
        r.totals,
        Totals {
            confirmed: 3,
            excluded: 1,
            unknown: 3,
            conflict: 1
        }
    );
    assert_eq!(r.result_ids, ["p1", "p3", "p4"]);
    assert_eq!(r.decision, Verdict::Hold);
    assert!(!r.exportable);
    let c = &r.proof.classifications;
    assert_eq!(c.len(), 9);
    assert_eq!(c[0].subject, c[1].subject);
    let up = c[0].operational_evidence.as_ref().unwrap();
    let down = c[1].operational_evidence.as_ref().unwrap();
    assert_eq!((up.known_at, up.effective), (down.known_at, down.effective));
    assert_eq!(up.readings, [Up]);
    assert_eq!(down.readings, [Down]);
    assert_eq!((c[0].truth, c[1].truth), (Truth::True, Truth::False));
    assert_eq!(
        (c[0].unit_truth, c[1].unit_truth),
        (Truth::True, Truth::True)
    );
    assert_eq!(c[6].truth, Truth::Conflict);
    assert_eq!(c[6].unit_truth, Truth::Conflict);
    assert_eq!(
        c[6].operational_evidence.as_ref().unwrap().readings,
        [Up, Down]
    );
    let a = first(&i);
    assert_eq!(a.rows[0].witness.as_ref(), Some(&c[0]));
    let cursor = a.next.unwrap();
    i.snapshot.rows.reverse();
    if let Data::Inventory {
        operational_states, ..
    } = &mut i.snapshot.rows[2].data
    {
        *operational_states = vec![Down, Up, Up];
    }
    assert_eq!(check(&i), r);
    assert_eq!(advance(&i, &cursor).rows[0].id, "p4");
    // Changing one excluded observation keeps the selected IDs but
    // invalidates the old evidence revision and its continuation.
    if let Data::Inventory {
        operational_states, ..
    } = &mut i.snapshot.rows[7].data
    {
        *operational_states = vec![OperationalState::Dormant];
    }
    assert_eq!(check(&i).result_ids, r.result_ids);
    assert!(preview(&i, Some(&cursor)).is_err());
    i.question.unit = Unit::Record;
    assert_eq!(check(&i).totals.excluded, 2);
}

#[test]
fn operational_unknown_unsupported_missing_and_conflict_remain_distinct_across_pages() -> Result<()>
{
    let mut i = case("operational-observations");
    let r = check(&i);
    assert_eq!(r.totals.confirmed, 9);
    assert_eq!(r.groups.len(), 6);
    assert!(!r.exportable);
    let mut page = first(&i);
    let mut rows = Vec::new();
    loop {
        assert_eq!(page.result_revision, r.proof.result_revision);
        assert!(!page.exportable);
        rows.extend(page.rows);
        match page.next {
            Some(c) => page = advance(&i, &c),
            None => break,
        }
    }
    assert_eq!(rows.len(), 9);
    for (index, why, wire) in [
        (5, UnresolvedReason::Unknown, json!([])),
        (6, UnresolvedReason::Conflict, json!(["up", "down"])),
        (7, UnresolvedReason::ReportedUnknown, json!(["unknown"])),
        (8, UnresolvedReason::Unsupported, json!(["unsupported"])),
    ] {
        let witness = rows[index].witness.as_ref().unwrap();
        assert_eq!(witness, &r.proof.classifications[index]);
        assert_eq!(witness.unresolved_reasons[&Field::OperationalState], why);
        assert_eq!(
            serde_json::to_value(witness)?["operational_evidence"]["readings"],
            wire
        );
    }
    i.question.filter = Filter::Not(Box::new(Filter::In {
        field: Field::OperationalState,
        values: vec![
            Value::OperationalState(OperationalState::Up),
            Value::OperationalState(OperationalState::Down),
        ],
    }));
    i.question.group_by.clear();
    i.question.columns = vec![Field::Id];
    let r = check(&i);
    assert_eq!(
        r.totals,
        Totals {
            confirmed: 0,
            excluded: 5,
            unknown: 3,
            conflict: 1
        }
    );
    assert!(
        r.proof
            .classifications
            .iter()
            .all(|c| c.operational_evidence.is_none())
    );
    assert_eq!(
        r.proof.classifications[7].unresolved_reasons[&Field::OperationalState],
        UnresolvedReason::ReportedUnknown
    );
    Ok(())
}

#[test]
fn operational_realm_is_evaluated_per_row_before_counting_scoped_incarnations() {
    let mut i = case("operational-realm");
    let blue = &i.snapshot.rows[1].subject;
    let green = &i.snapshot.rows[4].subject;
    assert_eq!(blue.object, green.object);
    assert_eq!(blue.generation, green.generation);
    assert_ne!(blue.realm, green.realm);
    let report = check(&i);
    assert_eq!(report.result_ids, ["p5"]);
    assert_eq!(
        report.totals,
        Totals {
            confirmed: 1,
            excluded: 7,
            unknown: 0,
            conflict: 0
        }
    );
    assert_eq!(report.proof.classifications[1].unit_truth, Truth::False);
    assert_eq!(report.proof.classifications[4].unit_truth, Truth::True);
    i.question.filter = Filter::And(vec![
        Filter::Eq {
            field: Field::Subject,
            value: Value::Subject(blue.clone()),
        },
        Filter::Eq {
            field: Field::OperationalState,
            value: Value::OperationalState(OperationalState::Down),
        },
    ]);
    assert_eq!(check(&i).result_ids, ["p2"]);
    i.question.filter = Filter::And(vec![
        Filter::Eq {
            field: Field::Realm,
            value: Value::Text(green.realm.clone()),
        },
        Filter::Eq {
            field: Field::OperationalState,
            value: Value::OperationalState(OperationalState::Up),
        },
    ]);
    assert_eq!(check(&i).totals.confirmed, 0);
    i.question.filter = Filter::And(vec![
        Filter::Eq {
            field: Field::OperationalState,
            value: Value::OperationalState(OperationalState::Up),
        },
        Filter::Eq {
            field: Field::OperationalState,
            value: Value::OperationalState(OperationalState::Down),
        },
    ]);
    let r = check(&i);
    assert!(r.result_ids.is_empty());
    assert_eq!(r.proof.classifications[0].unit_truth, Truth::False);
    assert_eq!(r.proof.classifications[6].truth, Truth::Conflict);
}

#[test]
fn operational_wire_is_typed_and_older_snapshots_keep_missing_evidence() -> Result<()> {
    let mut i = baseline();
    let up =
        json!({"eq":{"field":"inventory.operational_state.v1","value":{"operational_state":"up"}}});
    i.question.filter = serde_json::from_value(up.clone())?;
    assert_eq!(serde_json::to_value(&i.question.filter)?, up);
    assert_eq!(check(&i).totals.unknown, 4);
    let mut input = serde_json::to_value(&i)?;
    input["snapshot"]["rows"][0]["data"]["inventory"]["operational_states"] =
        json!(["unknown_token"]);
    assert!(serde_json::from_value::<Input>(input).is_err());
    for value in [
        Value::Text("up".into()),
        Value::OperationalState(OperationalState::Unknown),
        Value::OperationalState(OperationalState::Unsupported),
    ] {
        i.question.filter = Filter::Eq {
            field: Field::OperationalState,
            value,
        };
        assert!(evaluate(&i).is_err());
    }
    let mut other = from_findings(&[])?;
    other.question.columns = vec![Field::OperationalState];
    assert!(evaluate(&other).is_err());
    Ok(())
}

#[test]
fn empty_result_requires_the_serialized_array_budget() {
    let mut i = case("verified-empty");
    i.question.output_budget = 1;
    assert!(!first(&i).exportable);
    i.question.output_budget = 2;
    assert!(first(&i).exportable);
}

#[test]
fn adapter_preserves_original_ids_and_independent_verdict_groups() -> Result<()> {
    let row = |id: &str, verdict| {
        Finding::new(
            id,
            "same subject",
            "review",
            verdict,
            "example",
            vec![],
            "inspect",
        )
    };
    let mut source = vec![
        row("z", Verdict::Block),
        row("b", Verdict::Hold),
        row("a", Verdict::Clear),
    ];
    let mut i = from_findings(&source)?;
    let result = evaluate(&i)?;
    assert_eq!(result.result_ids, ["a", "b", "z"]);
    assert_eq!(result.groups.len(), 3);
    assert_eq!(result.totals.confirmed, 3);
    source.reverse();
    assert_eq!(i, from_findings(&source)?);
    i.question.filter = Filter::Eq {
        field: Field::Verdict,
        value: Value::Verdict(Verdict::Block),
    };
    assert_eq!(check(&i).result_ids, ["z"]);
    source.push(source[0].clone());
    assert!(from_findings(&source).is_err());
    assert_eq!(
        evaluate(&from_findings(&[])?)?.proof.population,
        Population::Empty
    );
    Ok(())
}

#[test]
fn every_page_reports_the_same_authorized_census_as_the_proof() -> Result<()> {
    for name in CASES {
        let input = case(name);
        let report = check(&input);
        let mut page = first(&input);
        loop {
            assert_eq!(page.decision, report.decision);
            assert_eq!(page.population, report.proof.population);
            assert_eq!(page.gaps, report.proof.gaps);
            let wire = serde_json::to_value(&page)?;
            for key in ["hidden_subjects", "missing_ids", "unexpected_ids"] {
                assert!(wire.get(key).is_none());
            }
            assert_eq!(serde_json::from_value::<Page>(wire)?, page);
            let Some(cursor) = &page.next else { break };
            page = advance(&input, cursor);
        }
    }
    Ok(())
}

#[test]
fn identical_empty_previews_distinguish_visible_incomplete_and_restricted_views() -> Result<()> {
    let mut input = case("verified-empty");
    input.grant.allow_export = false;
    let empty = first(&input);
    assert_eq!(
        serde_json::to_value(&empty)?,
        json!({
            "result_revision": empty.result_revision,
            "decision": Verdict::Clear,
            "population": "empty",
            "gaps": [],
            "rows": [],
            "next": null,
            "totals": Totals::default(),
            "exportable": false,
            "truncated": false
        })
    );
    input.snapshot.coverage.hidden_subjects = 12;
    let invisible = first(&input);
    assert_eq!(invisible.population, Population::Invisible);
    input.grant.disclose_hidden_count = false;
    let restricted = first(&input);
    assert_eq!(restricted.population, Population::Restricted);
    input.snapshot.coverage.hidden_subjects = 0;
    assert_eq!(first(&input), restricted);
    input
        .snapshot
        .coverage
        .expected_ids
        .push("missing-sample".into());
    input.snapshot.coverage.controller_scope_complete = false;
    let partial = first(&input);
    assert_eq!(partial.population, Population::Partial);
    assert_eq!(
        partial.gaps,
        [Gap::MissingControllerScope, Gap::MissingRecords]
    );
    assert!(!serde_json::to_string(&partial)?.contains("missing-sample"));
    for page in [partial, restricted, invisible] {
        assert_eq!(page.decision, Verdict::Hold);
        assert_eq!(page.rows, empty.rows);
        assert_eq!(page.totals, empty.totals);
        assert!(!page.exportable);
    }
    Ok(())
}

/// All observations reference the same incarnation. No other row supplies
/// evidence for an individual record.
fn observations(readings: &[(&str, &[u64])]) -> Input {
    let mut input = baseline();
    let template = input.snapshot.rows[0].clone();
    input.snapshot.rows = readings
        .iter()
        .map(|(id, speeds)| Record {
            id: (*id).into(),
            data: Data::Inventory {
                speed_mbps: speeds.to_vec(),
                interface_count: vec![],
                prefixes: vec![],
                roles: vec![],
                bays: vec![],
                operational_states: vec![OperationalState::Unsupported],
            },
            ..template.clone()
        })
        .collect();
    input.snapshot.coverage.expected_ids =
        input.snapshot.rows.iter().map(|r| r.id.clone()).collect();
    input.question.columns = vec![Field::Id];
    input.question.group_by.clear();
    input.question.order = Order {
        field: Field::Id,
        descending: false,
    };
    input.question.filter = Filter::All;
    input
}

#[test]
fn incarnation_group_identity_uses_only_reported_conflict_detail() {
    let mut input = observations(&[("r", &[10, 20]), ("s", &[10, 30])]);
    input.question.group_by = vec![Field::Speed];
    let report = check(&input);
    assert_eq!(report.decision, Verdict::Hold);
    assert_eq!(report.result_ids, ["r", "s"]);
    assert_eq!(report.totals.confirmed, 1);
    assert_eq!(report.groups.len(), 1);
    assert_eq!(report.groups[0].key, [Cell::Conflict(vec![])]);
    assert_eq!(report.groups[0].totals, report.totals);
    input.snapshot.rows.reverse();
    assert_eq!(check(&input), report);
    input.question.columns.push(Field::Speed);
    assert!(evaluate(&input).is_err());
    input.question.unit = Unit::Record;
    let groups = check(&input).groups;
    assert_eq!(groups.len(), 2);
    for (group, second) in groups.iter().zip([20, 30]) {
        assert_eq!(
            group.key,
            [Cell::Conflict(vec![
                Value::Number(10),
                Value::Number(second)
            ])]
        );
    }
    for other in [&[][..], &[10][..]] {
        let mut different = observations(&[("r", &[10, 20]), ("s", other)]);
        different.question.group_by = vec![Field::Speed];
        assert!(evaluate(&different).is_err());
    }
}

fn operational_up() -> Filter {
    Filter::Eq {
        field: Field::OperationalState,
        value: Value::OperationalState(OperationalState::Up),
    }
}

fn speed_is_100() -> Filter {
    Filter::Eq {
        field: Field::Speed,
        value: Value::Number(100),
    }
}

#[test]
fn false_conjunction_does_not_blame_unsupported_state_for_missing_speed() {
    let mut input = observations(&[("r", &[])]);
    let false_branch = Filter::And(vec![
        Filter::Eq {
            field: Field::Id,
            value: Value::Text("other".into()),
        },
        operational_up(),
    ]);
    input.question.filter = Filter::Or(vec![false_branch.clone(), speed_is_100()]);
    let report = check(&input);
    let c = &report.proof.classifications[0];
    assert_eq!(c.truth, Truth::Unknown);
    assert_eq!(c.unresolved_fields, [Field::Speed]);
    assert_eq!(
        c.unresolved_reasons,
        BTreeMap::from([(Field::Speed, UnresolvedReason::Unknown)])
    );
    assert_eq!(
        c.predicate_causes,
        [PredicateCause {
            leaf: 0,
            field: Some(Field::Speed),
            reason: UnresolvedReason::Unknown
        }]
    );
    assert!(c.presentation_fields.is_empty() && c.operational_evidence.is_none());
    assert!(!report.exportable && first(&input).rows.is_empty());
    input.question.filter = Filter::Or(vec![speed_is_100(), false_branch.clone()]);
    assert_eq!(check(&input), report);

    // A requested group may independently require the masked field.
    input.question.group_by = vec![Field::OperationalState, Field::Speed];
    let grouped = check(&input);
    let g = &grouped.proof.classifications[0];
    assert_eq!(g.predicate_causes, c.predicate_causes);
    assert_eq!(
        g.presentation_fields,
        [Field::Speed, Field::OperationalState]
    );
    assert_eq!(
        g.unresolved_reasons[&Field::OperationalState],
        UnresolvedReason::Unsupported
    );

    // Masked leaves still occupy their positions in the normalized filter.
    input.question.group_by.clear();
    input.question.filter = Filter::Or(vec![false_branch, Filter::Not(Box::new(speed_is_100()))]);
    let negated = check(&input);
    assert_eq!(
        negated.proof.classifications[0].predicate_causes,
        [PredicateCause {
            leaf: 2,
            ..c.predicate_causes[0]
        }]
    );
}

#[test]
fn true_disjunction_masks_conflict_without_erasing_independent_presentation_issues() {
    let mut input = observations(&[("r", &[10, 20])]);
    let settled = Filter::Or(vec![Filter::All, speed_is_100()]);
    input.question.filter = Filter::And(vec![settled.clone(), operational_up()]);
    let report = check(&input);
    let c = &report.proof.classifications[0];
    assert_eq!(c.truth, Truth::Unknown);
    assert_eq!(c.unresolved_fields, [Field::OperationalState]);
    assert_eq!(
        c.predicate_causes,
        [PredicateCause {
            leaf: 0,
            field: Some(Field::OperationalState),
            reason: UnresolvedReason::Unsupported,
        }]
    );
    input.question.filter = settled;
    assert!(check(&input).exportable);
    input.question.order.field = Field::Speed;
    let page = first(&input);
    let witness = page.rows[0].witness.as_ref().unwrap();
    assert_eq!(page.decision, Verdict::Hold);
    assert_eq!(witness.truth, Truth::True);
    assert!(witness.predicate_causes.is_empty());
    assert_eq!(witness.presentation_fields, [Field::Speed]);
    assert_eq!(
        witness.unresolved_reasons[&Field::Speed],
        UnresolvedReason::Conflict
    );
}

#[test]
fn unresolved_terms_keep_distinct_leaf_indices_including_paths() {
    let mut input = observations(&[("r", &[10, 20])]);
    let subject = &input.snapshot.rows[0].subject;
    input
        .snapshot
        .entities
        .iter_mut()
        .find(|e| &e.key == subject)
        .unwrap()
        .upstream = Link::Unknown;
    input.question.join = Some(Join::ScopedUpstreamV1);
    input.question.filter = Filter::And(vec![
        speed_is_100(),
        Filter::Less {
            field: Field::Speed,
            value: Value::Number(200),
        },
        Filter::PathContains {
            target: input.snapshot.entities[0].key.clone(),
        },
    ]);
    let report = check(&input);
    let c = &report.proof.classifications[0];
    assert_eq!(c.truth, Truth::Conflict);
    assert_eq!(c.unresolved_fields, [Field::Speed]);
    assert_eq!(
        c.predicate_causes,
        [
            PredicateCause {
                leaf: 0,
                field: Some(Field::Speed),
                reason: UnresolvedReason::Conflict
            },
            PredicateCause {
                leaf: 1,
                field: Some(Field::Speed),
                reason: UnresolvedReason::Conflict
            },
            PredicateCause {
                leaf: 2,
                field: None,
                reason: UnresolvedReason::Unknown
            },
        ]
    );
}
