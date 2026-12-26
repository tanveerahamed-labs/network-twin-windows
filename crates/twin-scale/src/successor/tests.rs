use super::*;

fn reseal(s: &mut Snapshot) -> Result<()> {
    s.canonicalize();
    s.coverage.root_id = s.id()?;
    Ok(())
}

fn check_grade(input: &Input, grade: Grade) -> Result<()> {
    let study = evaluate(input)?;
    assert_eq!(study.grade, grade, "{:?}", study.findings);
    let value = serde_json::to_value(input)?;
    let mut ids = std::collections::BTreeSet::new();
    for finding in study.findings {
        assert!(ids.insert(finding.id));
        assert!(!finding.witnesses.is_empty());
        for path in finding.witnesses {
            assert!(value.pointer(&path).is_some(), "missing witness {path}");
        }
    }
    Ok(())
}

#[test]
fn serialized_examples_and_real_anchors() -> Result<()> {
    for (slug, _) in examples() {
        let bytes = serde_json::to_vec_pretty(&example(slug)?)?;
        assert!(bytes.len() < 200_000);
        let input: Input = serde_json::from_slice(&bytes)?;
        let grade = match *slug {
            "clean" => Grade::Clear,
            "lag" => Grade::Hold,
            _ => Grade::Block,
        };
        check_grade(&input, grade)?;
        let old = request("old", "orders", "withdrawn", "membership", None)?;
        let new = Request {
            root: Root::New,
            ..old.clone()
        };
        assert!(query(&input, &old)?.results[0].current.present);
        assert_eq!(query(&input, &new).is_ok(), grade == Grade::Clear);
    }
    assert!(example("missing").is_err());
    Ok(())
}

#[test]
fn independent_cards_and_both_content_ids_match() -> Result<()> {
    let i = example("clean")?;
    let (a, b) = ledger::expected();
    assert_eq!(a, i.old);
    assert_eq!(b, i.new);
    assert_eq!(a.id()?, a.coverage.root_id);
    assert_eq!(b.id()?, b.coverage.root_id);
    assert_eq!(b.parent_id, a.coverage.root_id);
    assert_ne!(b.coverage.root_id, a.coverage.root_id);
    let reader = open(&i)?;
    assert_eq!(reader::controls(&reader, &a, None)?, 45);
    assert_eq!(reader::controls(&reader, &b, Some(&a))?, 45);
    assert_eq!(reader::reject_cross_bindings(&reader)?, 8);
    Ok(())
}

#[test]
fn inserted_withdrawn_changed_and_known_gap_in_both_services() -> Result<()> {
    let i = example("clean")?;
    let reader = open(&i)?;
    for (service, first, second) in [
        ("orders", Claim::RuleAllows, Claim::RuleDenies),
        ("billing", Claim::RuleDenies, Claim::RuleAllows),
    ] {
        for (focus, before, after) in [
            ("added", None, Some(second)),
            ("withdrawn", Some(first), None),
            ("changed", Some(first), Some(second)),
            ("unchanged", Some(first), Some(first)),
            ("gap", Some(Claim::Unknown), Some(Claim::Unknown)),
        ] {
            let q = request("new", service, focus, "history", None)?;
            let page = reader.query(&q)?;
            assert!(page.continuation.is_none());
            let now = &page.results[0].current;
            let past = page.results[0].previous.as_ref().expect("old cut");
            assert_eq!(now.root_id, i.new.coverage.root_id);
            assert_eq!(past.root_id, i.old.coverage.root_id);
            assert_eq!(now.row.map(|r| r.claim), after);
            assert_eq!(past.row.map(|r| r.claim), before);
            assert_eq!(now.present, after.is_some());
            assert_eq!(past.present, before.is_some());
            assert!(past.closed && now.closed);
            if focus == "gap" {
                assert_eq!(now.row.expect("gap row").gap, Gap::UnsupportedPolicy);
            }
            let old = reader.query(&Request {
                root: Root::Old,
                ..q
            })?;
            assert_eq!(old.results[0].current, *past);
            assert!(old.results[0].previous.is_none());
        }
    }
    Ok(())
}

#[test]
fn heavy_members_are_exact_and_tokens_are_scoped() -> Result<()> {
    let i = example("clean")?;
    let reader = open(&i)?;
    for (root, expected) in [
        ("old", vec![12, 21, 22, 23, 24]),
        ("new", vec![11, 21, 22, 23, 24]),
    ] {
        let mut q = request(root, "orders", "heavy", "evidence", None)?;
        let mut ids = Vec::new();
        for _ in 0..3 {
            let page = reader.query(&q)?;
            assert_eq!(page.total, 5);
            assert!(serde_json::to_vec_pretty(&page)?.len() < 200_000);
            for item in page.results {
                ids.push(item.subject);
                let evidence = item.current.evidence.expect("expanded route and policy");
                assert_eq!(evidence.route.subject, item.subject);
                assert_eq!(evidence.route.policy, evidence.policy.id);
            }
            q.continuation = page.continuation;
            if let Some(token) = q.continuation.as_deref() {
                let other = if root == "old" { "new" } else { "old" };
                for bad in [
                    request(other, "orders", "heavy", "evidence", Some(token))?,
                    request(root, "billing", "heavy", "evidence", Some(token))?,
                    request(root, "orders", "heavy", "history", Some(token))?,
                    request(root, "orders", "changed", "evidence", Some(token))?,
                    request(root, "orders", "heavy", "evidence", Some(&"0".repeat(64)))?,
                ] {
                    assert!(reader.query(&bad).is_err());
                }
            }
        }
        assert!(q.continuation.is_none());
        assert_eq!(ids, expected);
    }
    Ok(())
}

#[test]
fn every_row_requires_a_fresh_proof_even_after_resealing() -> Result<()> {
    let clean = example("clean")?;
    for r in [Root::Old, Root::New] {
        for (p, segment) in clean.new.partitions.iter().enumerate() {
            for row in 0..segment.rows.len() {
                let mut i = clean.clone();
                let snap = if r == Root::Old {
                    &mut i.old
                } else {
                    &mut i.new
                };
                snap.partitions[p].rows[row].proof.root =
                    if r == Root::Old { Root::New } else { Root::Old };
                reseal(snap)?;
                let report = evaluate(&i)?;
                assert_eq!(report.grade, Grade::Block);
                assert!(report.findings.iter().any(|f| f.id.ends_with("-rows")));
                let reader = open(&i)?;
                assert!(reader.new.is_none());
                assert_eq!(reader.old.is_some(), r == Root::New);
            }
        }
    }
    Ok(())
}

#[test]
fn physical_order_is_irrelevant_but_posting_order_matters() -> Result<()> {
    let mut i = example("clean")?;
    let before = open(&i)?;
    let q = request("new", "orders", "heavy", "membership", None)?;
    let page = before.query(&q)?;
    for s in [&mut i.old, &mut i.new] {
        s.partitions.reverse();
        for p in &mut s.partitions {
            p.rows.reverse();
        }
    }
    check_grade(&i, Grade::Clear)?;
    assert_eq!(query(&i, &q)?, page);
    i.new.partitions[0].heavy.swap(1, 2);
    check_grade(&i, Grade::Block)?;
    assert_eq!(before.query(&q)?, page);
    assert!(query(&i, &q).is_err());
    Ok(())
}

#[test]
fn equal_counts_do_not_prove_identity_or_dependencies() -> Result<()> {
    for mutate in [
        |p: &mut Index| p.rows[7] = p.rows[6],
        |p: &mut Index| p.rows[7].proof.partition = Partition::Billing,
        |p: &mut Index| p.rows[7].proof.policy = 1,
        |p: &mut Index| p.rows[7].proof.route = 123,
        |p: &mut Index| p.rows[7].heavy = false,
        |p: &mut Index| p.rows[3].gap = Gap::None,
        |p: &mut Index| p.rows[3].claim = Claim::RuleAllows,
        |p: &mut Index| p.rows[2].claim = Claim::RuleAllows,
        |p: &mut Index| p.source.root = Root::Old,
        |p: &mut Index| p.source.bytes += 1,
        |p: &mut Index| p.source.sha256 = "0".repeat(64),
        |p: &mut Index| p.counts.gaps = 0,
        |p: &mut Index| p.counts.heavy += 1,
        |p: &mut Index| p.counts.rows -= 1,
        |p: &mut Index| p.heavy[2] = p.heavy[1],
        |p: &mut Index| {
            p.rows.remove(2);
            p.counts.rows -= 1;
        },
        |p: &mut Index| {
            p.heavy.clear();
            p.counts.heavy = 0;
        },
    ] {
        let mut i = example("clean")?;
        mutate(&mut i.new.partitions[0]);
        reseal(&mut i.new)?;
        check_grade(&i, Grade::Block)?;
    }
    Ok(())
}

#[test]
fn parent_inventory_history_and_exact_coverage_are_mandatory() -> Result<()> {
    for change in [
        |s: &mut Snapshot| s.parent_id = "0".repeat(64),
        |s: &mut Snapshot| s.model += 1,
        |s: &mut Snapshot| s.root = Root::Old,
        |s: &mut Snapshot| s.commit.position -= 1,
        |s: &mut Snapshot| s.coverage.through.position += 1,
        |s: &mut Snapshot| s.coverage.through.history += 1,
        |s: &mut Snapshot| s.coverage.through.epoch -= 1,
        |s: &mut Snapshot| s.partitions[1] = s.partitions[0].clone(),
        |s: &mut Snapshot| {
            s.partitions.pop();
        },
    ] {
        let mut i = example("clean")?;
        change(&mut i.new);
        reseal(&mut i.new)?;
        check_grade(&i, Grade::Block)?;
    }
    let mut i = example("clean")?;
    i.old.coverage.through.position -= 1;
    check_grade(&i, Grade::Hold)?;
    let unavailable = open(&i)?;
    assert!(unavailable.old.is_none() && unavailable.new.is_none());
    i.old.coverage.through = i.old.commit;
    i.old_route = Root::New;
    check_grade(&i, Grade::Block)?;
    Ok(())
}

#[test]
fn duration_and_absolute_finish_have_separate_inclusive_edges() -> Result<()> {
    for (start, end, grade) in [
        (4_400_001, 4_490_000, Grade::Clear),
        (4_400_000, 4_490_000, Grade::Clear),
        (4_399_999, 4_490_000, Grade::Block),
        (4_450_000, 4_499_999, Grade::Clear),
        (4_450_000, 4_500_000, Grade::Clear),
        (4_450_000, 4_500_001, Grade::Block),
    ] {
        let mut i = example("clean")?;
        i.clock = Clock {
            vector_ready_ms: start,
            checks_finished_ms: end,
        };
        check_grade(&i, grade)?;
    }
    Ok(())
}

#[test]
fn invalid_shapes_and_ranges_are_errors() -> Result<()> {
    let mut i = example("clean")?;
    let mut v = serde_json::to_value(&i)?;
    v["new"]["partitions"][0]["rows"][0]["proof"]["extra"] = serde_json::json!(true);
    assert!(serde_json::from_value::<Input>(v).is_err());
    i.new.partitions[0].heavy = vec![1; 33];
    assert!(evaluate(&i).is_err());
    i = example("clean")?;
    i.clock.checks_finished_ms = 1;
    assert!(evaluate(&i).is_err());
    i = example("clean")?;
    i.new.coverage.root_id = "invalid".to_owned();
    assert!(open(&i).is_err());
    for invalid in [
        request("latest", "orders", "added", "history", None),
        request("new", "other", "added", "history", None),
        request("new", "orders", "all", "history", None),
        request("new", "orders", "added", "other", None),
        request("old", "orders", "unchanged", "membership", Some("x")),
    ] {
        assert!(invalid.is_err());
    }
    Ok(())
}
