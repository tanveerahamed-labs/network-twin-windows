use super::*;

fn finding<'a>(report: &'a Assessment, id: &str) -> (&'a str, &'a str, Decision) {
    let f = report.findings.iter().find(|f| f.id == id).unwrap();
    (&f.title, &f.detail, f.decision)
}

fn metric<'a>(report: &'a Assessment, label: &str) -> &'a str {
    &report
        .metrics
        .iter()
        .find(|m| m.label == label)
        .unwrap()
        .value
}

fn winners(input: &Input) -> Vec<&str> {
    let end = input.validate().unwrap();
    replay::simulate(input, end)
        .into_iter()
        .filter(|j| j.status(end) == Status::Covered)
        .map(|j| j.check.id.as_str())
        .collect()
}

#[test]
fn all_examples_have_expected_decisions_and_real_witnesses() {
    let mut slugs = BTreeSet::new();
    for &(slug, _) in EXAMPLES {
        assert!(slugs.insert(slug));
        let input = example(slug).unwrap();
        let wire = serde_json::json!({"input": &input});
        let result = evaluate(&input).unwrap();
        let expected = match slug {
            "reserved-interaction" | "one-retry" => Decision::Clear,
            "shared-cap" | "earlier-miss" => Decision::Block,
            _ => Decision::Hold,
        };
        assert_eq!(result.decision, expected, "{slug}");
        let mut ids = BTreeSet::new();
        for finding in result.findings {
            assert!(ids.insert(finding.id));
            assert!(!finding.witnesses.is_empty());
            for pointer in finding.witnesses {
                assert!(wire.pointer(&pointer).is_some(), "{slug} {pointer}");
            }
        }
    }
    assert!(example("other").is_err());
}

#[test]
fn absent_rare_signal_and_future_arrival_cannot_lose_protection() {
    let mut input = example("future-release").unwrap();
    let busy = &mut input.checks[1];
    busy.release = 0;
    busy.criticality = u8::MAX;
    input.demand.as_mut().unwrap().counts[0].observed = u32::MAX;
    let report = evaluate(&input).unwrap();
    assert_eq!(winners(&input), ["rare"]);
    assert!(
        finding(&report, "check-rare")
            .1
            .contains("no observed count")
    );
    assert!(
        finding(&report, "check-busy")
            .1
            .contains("worker pool at 11")
    );
    assert_eq!(metric(&report, "Attempts replayed"), "1");
    // Refusing the overlap charges no partial work. A short job still fits.
    input.checks[1].attempts[0].duration = 1;
    assert_eq!(winners(&input), ["busy", "rare"]);
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Clear);
    input.demand = None;
    assert_eq!(winners(&input), ["busy", "rare"]);
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Hold);
    input.checks.pop();
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Clear);
}

#[test]
fn all_displaced_services_keep_their_original_times_and_misses() {
    let mut input = example("shared-cap").unwrap();
    input.checks[2].missed = vec![
        Miss {
            id: "second".into(),
            due: 6,
        },
        Miss {
            id: "first".into(),
            due: 2,
        },
    ];
    let report = evaluate(&input).unwrap();
    assert_eq!(metric(&report, "Displaced checks"), "2");
    assert_eq!(metric(&report, "Earlier missed checks"), "2");
    for (id, service, time) in [
        ("check-rare", "controller", "5"),
        ("check-batch", "invoices", "3"),
    ] {
        let (title, detail, decision) = finding(&report, id);
        assert_eq!(decision, Decision::Block);
        assert!(title.contains(service) && title.contains("displaced"));
        assert!(detail.contains(&format!("Original last verification {time}.")));
        assert!(detail.contains("tenant cap at 10"));
    }
    assert!(
        finding(&report, "history-batch")
            .1
            .contains("first due 2, second due 6")
    );
    let later = evaluate(&example("earlier-miss").unwrap()).unwrap();
    assert_eq!(finding(&later, "check-rare").2, Decision::Clear);
    assert_eq!(finding(&later, "history-rare").2, Decision::Block);
    assert_eq!(later.decision, Decision::Block);
}

#[test]
fn retries_pay_full_capacity_and_cannot_create_extra_coverage() {
    let mut input = example("one-retry").unwrap();
    let report = evaluate(&input).unwrap();
    assert_eq!(metric(&report, "Mandatory covered"), "1 of 1");
    assert_eq!(metric(&report, "Attempts replayed"), "2");
    assert_eq!(metric(&report, "Retries replayed"), "1");
    let detail = finding(&report, "check-rare").1;
    assert!(detail.contains("[10, 11)") && detail.contains("[11, 12)"));
    input.policy.retry_gap = 1;
    let late = evaluate(&input).unwrap();
    assert_eq!(late.decision, Decision::Block);
    assert_eq!(metric(&late, "Mandatory covered"), "0 of 1");
    assert_eq!(metric(&late, "Attempts replayed"), "1");
    assert_eq!(metric(&late, "Retries replayed"), "0");
    input.policy.retry_gap = 0;
    input.checks[0].attempts[1].outcome = Outcome::Unknown;
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Hold);
    input.checks[0].attempts[1].outcome = Outcome::Fail;
    let failed = evaluate(&input).unwrap();
    assert_eq!(failed.decision, Decision::Block);
    assert_eq!(metric(&failed, "Failed checks"), "1");
    assert_eq!(metric(&failed, "Displaced checks"), "0");
}

#[test]
fn reservations_protect_workers_and_memory_but_respect_shared_caps() {
    let mut input = example("reserved-interaction").unwrap();
    assert_eq!(winners(&input), ["rare", "read"]);
    input.checks[0].memory = 7;
    assert_eq!(winners(&input), ["read"]);
    assert!(
        finding(&evaluate(&input).unwrap(), "check-rare")
            .1
            .contains("memory pool")
    );
    input.checks[0].memory = 3;
    input.policy.workers = 1;
    assert_eq!(winners(&input), ["read"]);
    input.policy.workers = 2;
    input.policy.sites[0].slots = 1;
    assert_eq!(winners(&input), ["rare"]);
    assert!(
        finding(&evaluate(&input).unwrap(), "check-read")
            .1
            .contains("site cap")
    );
    input.policy.sites[0].slots = 2;
    input.policy.tenants[0].slots = 0;
    assert!(winners(&input).is_empty());
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Block);
    input.policy.tenants.clear();
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Hold);
    input.policy.sites[0].slots = 0;
    let known_refusal = evaluate(&input).unwrap();
    assert_eq!(known_refusal.decision, Decision::Block);
    let detail = finding(&known_refusal, "check-read").1;
    assert!(detail.contains("site cap") && detail.contains("Missing evidence includes tenant cap"));
}

#[test]
fn priority_orders_deadline_then_criticality_scope_age_and_stable_id() {
    let mut input = example("shared-cap").unwrap();
    assert_eq!(winners(&input), ["a"]);
    input.checks[0].release = 9;
    assert_eq!(winners(&input), ["rare"]);
    input.checks[2].uncovered = u16::MAX;
    assert_eq!(winners(&input), ["batch"]);
    input.checks[1].criticality = u8::MAX;
    assert_eq!(winners(&input), ["a"]);
    input.checks[1].deadline = Some(13);
    input.checks[2].deadline = Some(13);
    input.checks[0].deadline = Some(14);
    input.checks[0].margin = 2;
    assert_eq!(winners(&input), ["rare"]);
}

#[test]
fn optional_signal_is_scoped_and_quality_gated_then_age_can_override_it() {
    let mut input = example("censored-demand").unwrap();
    assert_eq!(winners(&input), ["quiet"]);
    let report = evaluate(&input).unwrap();
    assert!(
        finding(&report, "demand")
            .1
            .contains("Drops 3. Censored true.")
    );
    assert!(finding(&report, "check-quiet").1.contains("0 observed"));
    input.demand.as_mut().unwrap().drops = Some(0);
    assert_eq!(winners(&input), ["quiet"]);
    input.demand.as_mut().unwrap().censored = Some(false);
    assert_eq!(winners(&input), ["busy"]);
    input.checks[0].release = 6;
    assert_eq!(winners(&input), ["quiet"]);
    input.checks[0].release = 10;
    input.demand.as_mut().unwrap().counts[0].site = "inland".into();
    assert_eq!(winners(&input), ["quiet"]);
    input.demand.as_mut().unwrap().counts[0].site = "pier".into();
    input.demand.as_mut().unwrap().probability_ppm = None;
    assert_eq!(winners(&input), ["quiet"]);
    input.demand.as_mut().unwrap().method = Method::Unsupported;
    assert_eq!(
        finding(&evaluate(&input).unwrap(), "demand").2,
        Decision::Hold
    );
}

#[test]
fn reordering_only_moves_source_pointers() {
    let mut input = example("shared-cap").unwrap();
    input.checks[0].missed = vec![
        Miss {
            id: "z".into(),
            due: 5,
        },
        Miss {
            id: "a".into(),
            due: 5,
        },
    ];
    input.policy.tenants.push(Cap {
        id: "east".into(),
        slots: 0,
    });
    input.policy.sites.push(Cap {
        id: "other".into(),
        slots: 0,
    });
    input.demand.as_mut().unwrap().counts.push(Count {
        tenant: "east".into(),
        site: "other".into(),
        service: "controller".into(),
        observed: u32::MAX,
    });
    let mut before = evaluate(&input).unwrap();
    input.checks[0].missed.reverse();
    input.checks.reverse();
    input.policy.tenants.reverse();
    input.policy.sites.reverse();
    input.demand.as_mut().unwrap().counts.reverse();
    let mut after = evaluate(&input).unwrap();
    for (left, right) in before.findings.iter_mut().zip(after.findings.iter_mut()) {
        if right.id == "check-rare" || right.id == "history-rare" {
            assert_eq!(left.witnesses[0], "/input/checks/0");
            assert_eq!(right.witnesses[0], "/input/checks/2");
        }
        left.witnesses.clear();
        right.witnesses.clear();
    }
    assert_eq!(before, after);
}

#[test]
fn missing_evidence_remains_distinct_from_an_established_loss() {
    let mut input = example("reserved-interaction").unwrap();
    input.checks[0].deadline = None;
    input.checks[0].last_verified = None;
    input.checks[0].attempts.clear();
    let partial = evaluate(&input).unwrap();
    assert_eq!(partial.decision, Decision::Hold);
    assert_eq!(metric(&partial, "Unresolved checks"), "1");
    let note = finding(&partial, "check-rare").1;
    assert!(note.contains("deadline, attempts, last verification"));
    input.checks[1].deadline = Some(1);
    input.checks[1].margin = u16::MAX;
    let mixed = evaluate(&input).unwrap();
    assert_eq!(mixed.decision, Decision::Block);
    assert_eq!(finding(&mixed, "check-rare").2, Decision::Hold);
    assert!(finding(&mixed, "check-read").1.contains("before tick zero"));
    input.checks.clear();
    let empty = evaluate(&input).unwrap();
    assert_eq!(empty.decision, Decision::Hold);
    assert_eq!(finding(&empty, "population").2, Decision::Hold);
}

#[test]
fn contradictory_or_malformed_records_are_rejected() {
    let sample = example("one-retry").unwrap();
    let mut invalid = sample.clone();
    invalid.checks[0].attempts[0].outcome = Outcome::Pass;
    assert!(evaluate(&invalid).is_err());
    invalid.checks[0].attempts[0].outcome = Outcome::Unknown;
    assert!(evaluate(&invalid).is_err());
    invalid.checks[0].attempts[0].outcome = Outcome::Fail;
    invalid.checks[0].attempts[1].duration = 0;
    assert!(evaluate(&invalid).is_err());
    let changes: &[fn(&mut Input)] = &[
        |i: &mut Input| i.checks.push(i.checks[0].clone()),
        |i: &mut Input| i.policy.sites.push(i.policy.sites[0].clone()),
        |i: &mut Input| i.policy.interactive_workers = 0,
        |i: &mut Input| i.policy.interactive_memory = 9,
        |i: &mut Input| i.policy.ticks = 257,
        |i: &mut Input| i.checks[0].id = "a/b".into(),
        |i: &mut Input| i.checks[0].last_verified = Some(11),
        |i: &mut Input| i.checks[0].band = Band::Optional,
        |i: &mut Input| {
            i.checks[0].missed = vec![
                Miss {
                    id: "x".into(),
                    due: 3
                };
                2
            ]
        },
        |i: &mut Input| i.demand.as_mut().unwrap().method = Method::Census,
        |i: &mut Input| i.demand.as_mut().unwrap().until = 11,
        |i: &mut Input| i.demand.as_mut().unwrap().probability_ppm = Some(0),
        |i: &mut Input| {
            let counts = &mut i.demand.as_mut().unwrap().counts;
            counts.push(counts[0].clone());
        },
    ];
    for change in changes {
        let mut invalid = sample.clone();
        change(&mut invalid);
        assert!(evaluate(&invalid).is_err());
    }
    let mut wire = serde_json::to_value(sample).unwrap();
    wire["checks"][0]["assumed_result"] = serde_json::json!(true);
    assert!(serde_json::from_value::<Input>(wire).is_err());
}

#[test]
fn near_maximum_tick_cannot_wrap_a_deadline_or_retry() {
    let mut input = example("one-retry").unwrap();
    input.policy.start = u32::MAX - 2;
    input.checks[0].release = input.policy.start;
    input.checks[0].deadline = Some(u32::MAX);
    input.checks[0].margin = 0;
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Clear);
    input.policy.retry_gap = u16::MAX;
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Block);
    input.policy.start += 1;
    assert!(evaluate(&input).is_err());
}

#[test]
fn bounds_hold_at_maximal_population_and_capacity() {
    let mut input = example("one-retry").unwrap();
    input.policy.workers = 64;
    input.policy.memory = u16::MAX;
    input.policy.interactive_memory = 1;
    input.policy.ticks = 256;
    input.policy.tenants[0].slots = 64;
    input.policy.sites[0].slots = 64;
    let mut template = input.checks[0].clone();
    template.memory = u16::MAX - 1;
    template.deadline = Some(266);
    template.margin = 0;
    input.checks = (0..MAX_CHECKS)
        .map(|n| {
            let mut c = template.clone();
            c.id = format!("check-{n:03}");
            c
        })
        .collect();
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Decision::Clear);
    assert_eq!(metric(&report, "Attempts replayed"), "256");
    assert_eq!(metric(&report, "Retries replayed"), "128");
    assert_eq!(metric(&report, "Mandatory covered"), "128 of 128");
    input.checks.push(template);
    assert!(evaluate(&input).is_err());
}

#[test]
fn crossing_protected_interval_holds_capacity_without_partial_credit() {
    let mut input = example("future-release").unwrap();
    input.policy.ticks = 1;
    input.checks[0].release = 10;
    input.checks[0].attempts[0].duration = 2;
    input.checks[1].attempts[0].duration = 1;
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Decision::Hold);
    assert_eq!(metric(&report, "Reservations at replay end"), "1");
    assert_eq!(metric(&report, "Attempts replayed"), "0");
    assert_eq!(metric(&report, "Mandatory covered"), "0 of 1");
    assert_eq!(metric(&report, "Optional covered"), "0 of 1");
    assert_eq!(metric(&report, "Displaced checks"), "0");
    let (_, rare, decision) = finding(&report, "check-rare");
    assert_eq!(decision, Decision::Hold);
    assert!(rare.contains("Capacity held in [10, 11)") && rare.contains("ending at 12"));
    assert!(
        finding(&report, "check-busy")
            .1
            .contains("worker pool at 10")
    );
    // The optional job could still finish at 12, but cannot finish by 11.
    input.checks[1].deadline = Some(11);
    let displaced = evaluate(&input).unwrap();
    assert_eq!(metric(&displaced, "Displaced checks"), "1");
    assert!(finding(&displaced, "check-busy").0.contains("displaced"));
    input.policy.ticks = 2;
    assert_eq!(winners(&input), ["rare"]);
}

#[test]
fn occupied_prefix_can_rule_out_every_safe_start_beyond_the_window() {
    let mut input = example("shared-cap").unwrap();
    input.checks.truncate(2);
    input.checks[0].deadline = Some(13);
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Decision::Block);
    assert_eq!(metric(&report, "Displaced checks"), "1");
    assert_eq!(metric(&report, "Unresolved checks"), "0");
    assert_eq!(metric(&report, "Attempts replayed"), "1");
    let (_, rare, decision) = finding(&report, "check-rare");
    assert_eq!(decision, Decision::Block);
    assert!(rare.contains("tenant cap at 10"));
    assert!(rare.contains("starting no earlier than 12"));
    assert!(rare.contains("cannot finish before tick 14"));
    assert!(rare.contains("Original last verification 5."));
    // A finish exactly at 14 is still possible, but outside the observed window.
    input.checks[0].deadline = Some(14);
    let possible = evaluate(&input).unwrap();
    assert_eq!(possible.decision, Decision::Hold);
    assert_eq!(metric(&possible, "Displaced checks"), "0");
    assert_eq!(metric(&possible, "Unresolved checks"), "1");
    input.policy.ticks = 4;
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Clear);
}

#[test]
fn crossing_reservations_use_scoped_caps_and_only_the_required_resources() {
    let mut input = example("future-release").unwrap();
    input.policy.ticks = 1;
    input.policy.workers = 3;
    input.checks[0].release = 10;
    input.checks[0].attempts[0].duration = 2;
    input.checks[1].attempts[0].duration = 1;
    assert_eq!(winners(&input), ["busy"]);
    for resource in ["tenant cap", "site cap", "memory pool"] {
        let mut scarce = input.clone();
        match resource {
            "tenant cap" => scarce.policy.tenants[0].slots = 1,
            "site cap" => scarce.policy.sites[0].slots = 1,
            _ => scarce.policy.memory = 6,
        }
        let report = evaluate(&scarce).unwrap();
        assert_eq!(metric(&report, "Attempts replayed"), "0");
        assert!(finding(&report, "check-busy").1.contains(resource));
    }
}

#[test]
fn crossing_retry_is_neither_a_second_attempt_nor_extra_coverage() {
    let mut input = example("one-retry").unwrap();
    input.checks[0].attempts[1].duration = 2;
    input.checks[0].deadline = Some(14);
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Decision::Hold);
    assert_eq!(metric(&report, "Attempts replayed"), "1");
    assert_eq!(metric(&report, "Retries replayed"), "0");
    assert_eq!(metric(&report, "Mandatory covered"), "0 of 1");
    let detail = finding(&report, "check-rare").1;
    assert!(detail.contains("gave fail") && detail.contains("Capacity held in [11, 12)"));
    input.policy.ticks = 3;
    let completed = evaluate(&input).unwrap();
    assert_eq!(completed.decision, Decision::Clear);
    assert_eq!(metric(&completed, "Retries replayed"), "1");
    assert_eq!(metric(&completed, "Mandatory covered"), "1 of 1");
    input.policy.ticks = 1;
    input.policy.retry_gap = 1;
    input.checks[0].attempts[0].duration = 2;
    let impossible = evaluate(&input).unwrap();
    assert_eq!(impossible.decision, Decision::Block);
    assert_eq!(metric(&impossible, "Reservations at replay end"), "0");
}

#[test]
fn a_fixed_exclusion_proves_only_the_starts_inside_the_window_lost() {
    let mut input = example("short-window").unwrap();
    input.policy.tenants[0].slots = 0;
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Block);
    input.checks[0].deadline = Some(13);
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Hold);
    input.policy.tenants[0].slots = 1;
    input.policy.start = u32::MAX - u32::from(u16::MAX);
    input.checks[0].attempts[0].duration = u16::MAX;
    input.checks[0].deadline = Some(u32::MAX);
    let bounded = evaluate(&input).unwrap();
    assert_eq!(metric(&bounded, "Reservations at replay end"), "1");
    assert_eq!(metric(&bounded, "Attempts replayed"), "0");
    assert!(
        finding(&bounded, "check-rare")
            .1
            .contains("ending at 4294967295")
    );
}

#[test]
fn single_occupied_tenant_prefix_matches_the_closed_form_finish_bound() {
    let mut input = example("shared-cap").unwrap();
    input.checks.truncate(2);
    for occupied in 1u16..=4 {
        input.policy.ticks = occupied;
        let end = input.policy.start + u32::from(occupied);
        input.checks[1].attempts[0].duration = occupied;
        input.checks[1].deadline = Some(end);
        for duration in 1u16..=4 {
            input.checks[0].attempts[0].duration = duration;
            for slack in 0..=duration + 1 {
                input.checks[0].deadline = Some(end + u32::from(slack));
                let report = evaluate(&input).unwrap();
                let expected = if slack < duration {
                    Decision::Block
                } else {
                    Decision::Hold
                };
                assert_eq!(report.decision, expected, "{occupied} {duration} {slack}");
            }
        }
    }
}

#[test]
fn eight_attempts_can_finish_at_u32_max_with_maximum_legal_ids() {
    let mut x = example("one-retry").unwrap();
    x.demand = None;
    x.policy.start = u32::MAX - 15;
    x.policy.ticks = 15;
    x.policy.retry_gap = 1;
    x.checks.truncate(1);
    let first = &mut x.checks[0];
    first.id = "A".repeat(48);
    first.service = "V".repeat(48);
    first.release = x.policy.start;
    first.deadline = Some(u32::MAX);
    first.margin = 0;
    first.band = Band::Mandatory;
    first.last_verified = Some(x.policy.start - 4);
    first.attempts = vec![
        Attempt {
            duration: 1,
            outcome: Outcome::Fail
        };
        8
    ];
    first.attempts[7].outcome = Outcome::Pass;
    let r = evaluate(&x).unwrap();
    assert_eq!(r.decision, Decision::Clear);
    let f = r
        .findings
        .iter()
        .find(|f| f.id.starts_with("check-"))
        .unwrap();
    for t in [u32::MAX - 15, u32::MAX - 14, u32::MAX - 1, u32::MAX] {
        assert!(f.detail.contains(&t.to_string()), "{t}");
    }
    x.checks[0].service.push('Z');
    assert!(evaluate(&x).is_err());
    x.checks[0].service = "svc_".to_owned() + &"Z".repeat(48);
    assert!(evaluate(&x).is_err());
}

#[test]
fn displayed_coverage_never_turns_an_empty_interactive_band_into_a_success() {
    let absent = evaluate(&example("rare-under-load").unwrap()).unwrap();
    assert_eq!(absent.decision, Decision::Hold);
    assert!(absent.summary.contains("Interactive · none declared"));
    assert!(absent.summary.contains("Optional · 0 of 1 covered"));
    let busy = evaluate(&example("reserved-interaction").unwrap()).unwrap();
    assert_eq!(busy.decision, Decision::Clear);
    assert!(busy.summary.contains("Interactive · 1 of 1 covered"));
}

fn unlisted_site() -> Input {
    let mut input = example("shared-cap").unwrap();
    input.checks.truncate(2);
    input.checks[0].site = "inland".into();
    input
}

#[test]
fn known_tenant_prefix_proves_loss_for_every_missing_site_limit() {
    let mut input = unlisted_site();
    for (deadline, expected) in [
        (12, Decision::Block),
        (13, Decision::Block),
        (14, Decision::Hold),
    ] {
        input.checks[0].deadline = Some(deadline);
        let report = evaluate(&input).unwrap();
        assert_eq!(report.decision, expected);
        assert_eq!(winners(&input), ["a"]);
        assert_eq!(metric(&report, "Attempts replayed"), "1");
        assert_eq!(metric(&report, "Reservations at replay end"), "0");
        assert_eq!(
            metric(&report, "Displaced checks"),
            if deadline < 14 { "1" } else { "0" }
        );
        let (_, detail, decision) = finding(&report, "check-rare");
        assert_eq!(decision, expected);
        assert!(detail.contains("tenant cap at 10"));
        assert!(detail.contains("starting no earlier than 12"));
        assert!(detail.contains("cannot finish before tick 14"));
        assert!(detail.contains("No attempt was replayed"));
        assert!(detail.contains("Missing evidence includes site cap"));
        assert!(finding(&report, "check-a").1.contains("[10, 12)"));
        for slots in 0..=64 {
            let mut specified = input.clone();
            specified.policy.sites.push(Cap {
                id: "inland".into(),
                slots,
            });
            let full = evaluate(&specified).unwrap();
            assert_eq!(finding(&full, "check-rare").2, expected);
            assert_eq!(winners(&specified), ["a"]);
        }
    }
    input.policy.ticks = 4;
    assert_eq!(winners(&input), ["a"]);
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Hold);
    input.policy.sites.push(Cap {
        id: "inland".into(),
        slots: 1,
    });
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Clear);
}

#[test]
fn known_limits_apply_independently_of_unlisted_resources() {
    for resource in ["site cap", "memory pool", "worker pool", "tenant cap"] {
        let mut input = unlisted_site();
        input.checks[0].deadline = Some(14);
        input.checks[0].margin = 1;
        input.checks[0].last_verified = None;
        input.checks[0].attempts[0].outcome = Outcome::Unknown;
        input.policy.tenants[0].slots = 2;
        match resource {
            "site cap" => {
                input.checks[0].tenant = "east".into();
                input.checks[0].site = "pier".into();
                input.policy.sites[0].slots = 1;
            }
            "memory pool" => input.policy.memory = 7,
            "worker pool" => {
                input.policy.workers = 2;
                input.checks[0].tenant = "east".into();
            }
            _ => {
                // Protected lanes share caps despite using separate pools.
                input.policy.tenants[0].slots = 1;
                input.checks[1].band = Band::Interactive;
                input.checks[1].uncovered = 0;
                input.checks[1].memory = 2;
            }
        }
        let report = evaluate(&input).unwrap();
        let (_, detail, decision) = finding(&report, "check-rare");
        assert_eq!(decision, Decision::Block);
        assert!(detail.contains(&format!("{resource} at 10")));
        assert!(detail.contains("last verification unknown"));
        assert!(!detail.contains("gave unknown outcome"));
        input.checks[0].deadline = None;
        let unknown = evaluate(&input).unwrap();
        assert_eq!(finding(&unknown, "check-rare").2, Decision::Hold);
    }
}

#[test]
fn a_missing_cap_cannot_create_a_winner_or_a_definite_loss_on_a_priority_flip() {
    let mut input = unlisted_site();
    input.checks[0].criticality = 2;
    for _ in 0..2 {
        let report = evaluate(&input).unwrap();
        assert_eq!(report.decision, Decision::Hold);
        assert_eq!(metric(&report, "Attempts replayed"), "0");
        assert_eq!(metric(&report, "Displaced checks"), "0");
        assert_eq!(metric(&report, "Unresolved checks"), "2");
        assert!(finding(&report, "check-a").1.contains("competing interval"));
        assert!(winners(&input).is_empty());
        input.checks.reverse();
    }
    input.policy.sites.push(Cap {
        id: "inland".into(),
        slots: 0,
    });
    assert_eq!(winners(&input), ["a"]);
    input.policy.sites[1].slots = 1;
    assert_eq!(winners(&input), ["rare"]);
}

#[test]
fn an_uncertain_worker_can_change_which_tenant_holds_a_shared_cap() {
    let mut input = unlisted_site();
    input.policy.workers = 2;
    input.policy.tenants.push(Cap {
        id: "east".into(),
        slots: 1,
    });
    input.checks[0].band = Band::Interactive;
    input.checks[0].memory = 2;
    input.checks[0].uncovered = 0;
    let mut first = input.checks[1].clone();
    first.id = "0".into();
    first.tenant = "east".into();
    first.site = "inland".into();
    input.checks.push(first);
    // If the first check runs, it denies a's worker and frees the west cap.
    let ambiguous = evaluate(&input).unwrap();
    assert_eq!(ambiguous.decision, Decision::Hold);
    assert_eq!(metric(&ambiguous, "Unresolved checks"), "3");
    assert!(winners(&input).is_empty());
    input.policy.sites.push(Cap {
        id: "inland".into(),
        slots: 0,
    });
    assert_eq!(winners(&input), ["a"]);
    input.policy.sites[1].slots = 2;
    assert_eq!(winners(&input), ["0", "rare"]);
}

#[test]
fn a_guaranteed_interval_can_rule_out_an_uncredited_retry() {
    let mut input = unlisted_site();
    input.policy.ticks = 4;
    input.policy.retry_gap = 1;
    input.checks[0].attempts = example("one-retry").unwrap().checks.remove(0).attempts;
    input.checks[0].deadline = Some(14);
    input.checks[1].release = 12;
    input.checks[1].deadline = Some(14);
    input.checks[1].criticality = 2;
    let report = evaluate(&input).unwrap();
    let (_, detail, decision) = finding(&report, "check-rare");
    assert_eq!(decision, Decision::Block);
    assert!(detail.contains("No attempt was replayed"));
    assert!(detail.contains("tenant cap at 12"));
    assert!(detail.contains("cannot finish before tick 15"));
    assert_eq!(metric(&report, "Attempts replayed"), "1");
    assert_eq!(metric(&report, "Retries replayed"), "0");
    assert_eq!(metric(&report, "Failed checks"), "0");
    input.checks[0].deadline = Some(15);
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Hold);
}

#[test]
fn a_certain_failure_survives_an_uncertain_retry_without_exhausting_it() {
    let mut input = unlisted_site();
    input.checks[1].attempts = example("one-retry").unwrap().checks.remove(0).attempts;
    input.checks[0].release = 11;
    input.checks[0].attempts[0].duration = 1;
    input.checks[0].criticality = 2;
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Decision::Hold);
    assert_eq!(metric(&report, "Attempts replayed"), "1");
    assert_eq!(metric(&report, "Retries replayed"), "0");
    assert_eq!(metric(&report, "Failed checks"), "0");
    assert!(finding(&report, "check-a").1.contains("gave fail"));
}

#[test]
fn only_the_observed_prefix_of_a_certain_reservation_proves_contention() {
    let mut input = unlisted_site();
    input.policy.ticks = 1;
    let report = evaluate(&input).unwrap();
    assert_eq!(finding(&report, "check-rare").2, Decision::Block);
    assert_eq!(metric(&report, "Attempts replayed"), "0");
    assert_eq!(metric(&report, "Reservations at replay end"), "1");
    let detail = finding(&report, "check-rare").1;
    assert!(detail.contains("starting no earlier than 11"));
    assert!(detail.contains("cannot finish before tick 13"));
    input.checks[0].deadline = Some(13);
    assert_eq!(evaluate(&input).unwrap().decision, Decision::Hold);
}

#[test]
fn uncertain_protection_can_affect_optional_work_but_never_the_reverse() {
    let mut input = unlisted_site();
    input.policy.ticks = 1;
    let other = &mut input.checks[1];
    other.band = Band::Optional;
    other.uncovered = 0;
    other.criticality = u8::MAX;
    other.release = 0;
    other.deadline = Some(11);
    other.attempts[0].duration = 1;
    let report = evaluate(&input).unwrap();
    assert_eq!(report.decision, Decision::Hold);
    assert_eq!(metric(&report, "Reservations at replay end"), "0");
    assert_eq!(metric(&report, "Attempts replayed"), "0");
    assert_eq!(metric(&report, "Displaced checks"), "0");
    assert!(finding(&report, "check-a").1.contains("competing interval"));
    assert!(!finding(&report, "check-rare").1.contains("tenant cap at"));
    input.policy.tenants[0].slots = 2;
    assert_eq!(winners(&input), ["a"]);
    // Neither a different lane nor a disjoint start needs to wait.
    input.policy.tenants[0].slots = 1;
    input.policy.ticks = 4;
    input.checks[1].release = 12;
    input.checks[1].deadline = Some(14);
    assert_eq!(winners(&input), ["a"]);
}

#[test]
fn potential_load_is_bounded_even_if_all_checks_share_an_unlisted_cap() {
    let mut input = unlisted_site();
    input.policy.memory = u16::MAX;
    input.policy.interactive_memory = 1;
    let mut template = input.checks.remove(0);
    template.memory = u16::MAX - 1;
    template.attempts[0].duration = 1;
    input.checks = (0..MAX_CHECKS)
        .map(|n| {
            let mut check = template.clone();
            check.id = format!("check-{n:03}");
            check
        })
        .collect();
    let result = evaluate(&input).unwrap();
    assert_eq!(result.decision, Decision::Hold);
    assert_eq!(metric(&result, "Unresolved checks"), "128");
    assert_eq!(metric(&result, "Attempts replayed"), "0");
}

#[test]
fn empty_attempts_use_the_positive_duration_floor_without_minting_a_run() {
    let mut input = unlisted_site();
    input.checks[0].attempts.clear();
    for (deadline, expected, displaced) in [(12, Decision::Block, "1"), (13, Decision::Hold, "0")] {
        input.checks[0].deadline = Some(deadline);
        let report = evaluate(&input).unwrap();
        let (_, detail, decision) = finding(&report, "check-rare");
        assert_eq!(decision, expected);
        assert_eq!(report.decision, expected);
        assert!(detail.contains("No attempt was replayed"));
        assert!(detail.contains("at least one tick starting no earlier than 12"));
        assert!(detail.contains("cannot finish before tick 13"));
        assert!(detail.contains("tenant cap at 10"));
        assert!(detail.contains("Missing evidence includes site cap, attempts"));
        assert_eq!(winners(&input), ["a"]);
        assert_eq!(metric(&report, "Displaced checks"), displaced);
        assert_eq!(metric(&report, "Attempts replayed"), "1");
        assert_eq!(metric(&report, "Failed checks"), "0");
        assert_eq!(metric(&report, "Reservations at replay end"), "0");
        let rare = report
            .findings
            .iter()
            .find(|f| f.id == "check-rare")
            .unwrap();
        assert!(rare.witnesses.iter().any(|w| w == "/input/checks"));
    }
}

#[test]
fn an_open_minimum_at_higher_priority_is_not_erased_or_charged() {
    let mut input = unlisted_site();
    input.checks[0].attempts.clear();
    input.checks[0].criticality = 2;
    for _ in 0..2 {
        let report = evaluate(&input).unwrap();
        let (_, detail, decision) = finding(&report, "check-rare");
        assert_eq!(decision, Decision::Hold);
        assert!(detail.contains("starting no earlier than 10"));
        assert!(!detail.contains("tenant cap at"));
        assert_eq!(metric(&report, "Displaced checks"), "0");
        assert_eq!(metric(&report, "Attempts replayed"), "1");
        let (_, winner, decision) = finding(&report, "check-a");
        assert_eq!(decision, Decision::Clear);
        assert!(winner.contains("[10, 12)"));
        input.checks.reverse();
    }
}

#[test]
fn an_empty_sequence_rechecks_priority_after_each_confirmed_denial() {
    let mut input = unlisted_site();
    input.checks[0].attempts.clear();
    input.checks[1].deadline = Some(11);
    input.checks[1].attempts[0].duration = 1;
    let mut later = input.checks[1].clone();
    later.id = "z".into();
    later.release = 11;
    later.deadline = Some(12);
    input.checks.push(later);
    let open = evaluate(&input).unwrap();
    assert_eq!(open.decision, Decision::Hold);
    assert!(
        finding(&open, "check-rare")
            .1
            .contains("starting no earlier than 11")
    );
    assert_eq!(winners(&input), ["a", "z"]);
    input.checks[2].criticality = 2;
    let blocked = evaluate(&input).unwrap();
    assert_eq!(finding(&blocked, "check-rare").2, Decision::Block);
    assert_eq!(winners(&input), ["a", "z"]);
}

#[test]
fn minimum_probes_respect_cutoffs_uncertainty_and_protected_order() {
    let mut input = unlisted_site();
    input.checks[0].attempts.clear();
    input.policy.ticks = 1;
    let short = evaluate(&input).unwrap();
    assert_eq!(short.decision, Decision::Hold);
    assert_eq!(metric(&short, "Reservations at replay end"), "1");
    assert!(
        finding(&short, "check-rare")
            .1
            .contains("cannot finish before tick 12")
    );
    input.policy.ticks = 2;
    input.checks[1].site = "other".into();
    let uncertain = evaluate(&input).unwrap();
    assert_eq!(uncertain.decision, Decision::Hold);
    assert_eq!(metric(&uncertain, "Displaced checks"), "0");
    assert_eq!(metric(&uncertain, "Attempts replayed"), "0");
    input.checks[1].site = "pier".into();
    input.checks[1].band = Band::Optional;
    input.checks[1].uncovered = 0;
    let optional = evaluate(&input).unwrap();
    assert_eq!(finding(&optional, "check-rare").2, Decision::Hold);
    assert_eq!(winners(&input), ["a"]);
    input.checks[1].band = Band::Mandatory;
    input.checks[0].band = Band::Optional;
    input.checks[0].uncovered = 0;
    let displaced = evaluate(&input).unwrap();
    assert_eq!(displaced.decision, Decision::Hold);
    assert_eq!(metric(&displaced, "Displaced checks"), "1");
    assert_eq!(winners(&input), ["a"]);
}

#[test]
fn the_minimum_after_the_last_tick_cannot_wrap() {
    let mut input = unlisted_site();
    input.policy.start = u32::MAX - 2;
    input.checks[0].attempts.clear();
    for check in &mut input.checks {
        check.release = input.policy.start;
        check.deadline = Some(u32::MAX);
    }
    let report = evaluate(&input).unwrap();
    let (_, detail, decision) = finding(&report, "check-rare");
    assert_eq!(decision, Decision::Block);
    assert!(detail.contains("cannot finish before tick 4294967296"));
    assert_eq!(metric(&report, "Attempts replayed"), "1");
}

#[test]
fn malformed_identifiers_name_the_exact_field_and_keep_values_private() {
    let mut x = example("shared-cap").unwrap();
    for n in [49, 52] {
        let long = "C".repeat(n);
        x.checks[1].service.clone_from(&long);
        let message = evaluate(&x).unwrap_err().to_string();
        assert!(
            message.contains("/input/checks/1/service") && message.contains(&format!("{n} bytes"))
        );
        assert!(message.contains("1 to 48") && !message.contains(&long));
    }
    x.checks[1].service = "X".repeat(48);
    assert!(evaluate(&x).is_ok());
    x.demand.as_mut().unwrap().counts[0].site = "X".repeat(49);
    assert!(
        evaluate(&x)
            .unwrap_err()
            .to_string()
            .contains("/input/demand/counts/0/site")
    );
}

#[test]
fn a_retry_gap_can_miss_the_deadline_without_any_displacement() {
    let mut input = example("one-retry").unwrap();
    input.policy.retry_gap = 1;
    let report = evaluate(&input).unwrap();
    let (title, detail, decision) = finding(&report, "check-rare");
    assert_eq!(decision, Decision::Block);
    assert!(title.contains("safe deadline even with immediate capacity"));
    assert!(!title.contains("displaced"));
    assert!(detail.contains("safe finish 12"));
    assert!(detail.contains("[10, 11)") && detail.contains("gave fail"));
    assert!(detail.contains("starting no earlier than 12"));
    assert!(detail.contains("timing alone rules out a finish before tick 13"));
    assert!(detail.contains("retry gap of 1 tick"));
    assert!(!detail.contains("Replay limits included"));
    assert_eq!(metric(&report, "Attempts replayed"), "1");
    assert_eq!(metric(&report, "Retries replayed"), "0");
    assert_eq!(metric(&report, "Failed checks"), "0");
    assert_eq!(metric(&report, "Missed deadlines"), "1");
    assert_eq!(metric(&report, "Misses from timing"), "1");
    assert_eq!(metric(&report, "Misses from fixed limits"), "0");
    assert_eq!(metric(&report, "Displaced checks"), "0");
    assert!(report.summary.contains("1 from timing alone"));
    assert!(report.summary.contains("0 displaced"));
}

#[test]
fn release_and_duration_alone_can_prove_a_miss_in_either_band() {
    let mut input = example("short-window").unwrap();
    input.policy.ticks = 2;
    input.checks[0].release = 11;
    for (band, expected) in [
        (Band::Mandatory, Decision::Block),
        (Band::Optional, Decision::Hold),
    ] {
        input.checks[0].band = band;
        input.checks[0].uncovered = 0;
        let report = evaluate(&input).unwrap();
        let (title, detail, decision) = finding(&report, "check-rare");
        assert_eq!(decision, expected);
        assert!(!title.contains("displaced"));
        assert!(detail.contains("immediate capacity from tick 11"));
        assert!(detail.contains("before tick 13"));
        assert_eq!(metric(&report, "Attempts replayed"), "0");
        assert_eq!(metric(&report, "Misses from timing"), "1");
        assert_eq!(metric(&report, "Displaced checks"), "0");
    }
}

#[test]
fn a_real_denial_does_not_explain_an_already_infeasible_sequence() {
    let mut input = unlisted_site();
    input.checks[0].attempts = example("one-retry").unwrap().checks.remove(0).attempts;
    input.policy.retry_gap = 1;
    let impossible = evaluate(&input).unwrap();
    let (title, detail, decision) = finding(&impossible, "check-rare");
    assert_eq!(decision, Decision::Block);
    assert!(!title.contains("displaced"));
    assert!(detail.contains("tenant cap at 10"));
    assert!(detail.contains("timing alone rules out a finish before tick 13"));
    assert_eq!(metric(&impossible, "Displaced checks"), "0");
    // With no retry gap the full sequence could have finished exactly at 12.
    input.policy.retry_gap = 0;
    let displaced = evaluate(&input).unwrap();
    assert!(finding(&displaced, "check-rare").0.contains("displaced"));
    assert_eq!(metric(&displaced, "Misses from timing"), "0");
    assert_eq!(metric(&displaced, "Displaced checks"), "1");
}

#[test]
fn a_fixed_refusal_is_distinct_from_both_competition_and_an_incomplete_window() {
    let mut input = example("short-window").unwrap();
    input.policy.tenants[0].slots = 0;
    input.policy.sites.clear();
    let report = evaluate(&input).unwrap();
    let (title, detail, decision) = finding(&report, "check-rare");
    assert_eq!(decision, Decision::Block);
    assert!(title.contains("excluded by fixed limits"));
    assert!(detail.contains("tenant cap") && detail.contains("Missing evidence includes site cap"));
    assert_eq!(metric(&report, "Misses from fixed limits"), "1");
    assert_eq!(metric(&report, "Displaced checks"), "0");
    input.checks[0].deadline = Some(13);
    let open = evaluate(&input).unwrap();
    assert_eq!(open.decision, Decision::Hold);
    assert_eq!(metric(&open, "Missed deadlines"), "0");
    assert_eq!(metric(&open, "Misses from fixed limits"), "0");
    input.checks[0].deadline = Some(11);
    let late = evaluate(&input).unwrap();
    assert_eq!(metric(&late, "Misses from timing"), "1");
    assert_eq!(metric(&late, "Misses from fixed limits"), "0");
    assert!(finding(&late, "check-rare").1.contains("tenant cap"));
}

#[test]
fn current_deadline_misses_are_disjoint_from_history_and_exhausted_attempts() {
    let mut input = example("shared-cap").unwrap();
    input.checks[0].missed.push(Miss {
        id: "earlier".into(),
        due: 5,
    });
    input.checks[2].release = 11;
    let mut excluded = input.checks[1].clone();
    excluded.id = "excluded".into();
    excluded.memory = 11;
    input.checks.push(excluded);
    let mut failed = input.checks[1].clone();
    failed.id = "failed".into();
    failed.tenant = "east".into();
    failed.attempts[0].outcome = Outcome::Fail;
    input.policy.tenants.push(Cap {
        id: "east".into(),
        slots: 1,
    });
    input.checks.push(failed);
    let report = evaluate(&input).unwrap();
    assert_eq!(metric(&report, "Mandatory covered"), "1 of 5");
    assert_eq!(metric(&report, "Missed deadlines"), "3");
    assert_eq!(metric(&report, "Misses from timing"), "1");
    assert_eq!(metric(&report, "Misses from fixed limits"), "1");
    assert_eq!(metric(&report, "Displaced checks"), "1");
    assert_eq!(metric(&report, "Failed checks"), "1");
    assert_eq!(metric(&report, "Unresolved checks"), "0");
    assert_eq!(metric(&report, "Earlier missed checks"), "1");
    assert!(finding(&report, "check-rare").0.contains("displaced"));
    assert!(
        finding(&report, "check-batch")
            .0
            .contains("immediate capacity")
    );
    assert!(
        finding(&report, "check-excluded")
            .0
            .contains("fixed limits")
    );
    assert!(finding(&report, "check-failed").0.contains("exhausted"));
    assert!(report.summary.contains("Current deadline misses total 3"));
}

#[test]
fn unrestricted_finish_uses_wide_ticks_and_never_wraps_the_retry_gap() {
    let mut input = example("one-retry").unwrap();
    input.policy.start = u32::MAX - 2;
    input.policy.retry_gap = u16::MAX;
    input.checks[0].release = input.policy.start;
    input.checks[0].deadline = Some(u32::MAX);
    input.checks[0].margin = 0;
    let report = evaluate(&input).unwrap();
    let (_, detail, decision) = finding(&report, "check-rare");
    let expected = u64::from(u32::MAX) + u64::from(u16::MAX);
    assert_eq!(decision, Decision::Block);
    assert!(detail.contains(&format!(
        "timing alone rules out a finish before tick {expected}"
    )));
    assert_eq!(metric(&report, "Misses from timing"), "1");
    assert_eq!(metric(&report, "Displaced checks"), "0");
}

#[test]
fn every_identifier_refusal_names_its_exact_path_and_utf8_size_privately() {
    let mut input = example("shared-cap").unwrap();
    let extra = Cap {
        id: "second".into(),
        slots: 1,
    };
    input.policy.tenants.push(extra.clone());
    input.policy.sites.push(extra);
    input.checks[1].missed = vec![
        Miss {
            id: "p".into(),
            due: 3,
        },
        Miss {
            id: "q".into(),
            due: 4,
        },
    ];
    let mut count = input.demand.as_ref().unwrap().counts[0].clone();
    count.tenant = "second".into();
    input.demand.as_mut().unwrap().counts.push(count);
    let original = serde_json::json!({ "input": input });
    let long = "Z".repeat(49);
    let valid = "Ab.-_0".repeat(8);
    for path in [
        "/input/policy/tenants/1/id",
        "/input/policy/sites/1/id",
        "/input/checks/1/id",
        "/input/checks/1/tenant",
        "/input/checks/1/site",
        "/input/checks/1/service",
        "/input/checks/1/missed/1/id",
        "/input/demand/point",
        "/input/demand/counts/1/tenant",
        "/input/demand/counts/1/site",
        "/input/demand/counts/1/service",
    ] {
        let changed = |value: &str| -> Input {
            let mut wire = original.clone();
            *wire.pointer_mut(path).unwrap() = serde_json::json!(value);
            serde_json::from_value(wire["input"].take()).unwrap()
        };
        for invalid in ["", "hidden/value", "privé", long.as_str()] {
            let message = evaluate(&changed(invalid)).unwrap_err().to_string();
            assert!(message.starts_with(&format!("{path} contains {} bytes.", invalid.len())));
            assert!(message.contains("1 to 48") && message.len() <= 300);
            assert!(invalid.is_empty() || !message.contains(invalid));
        }
        assert!(evaluate(&changed(&valid)).is_ok(), "{path}");
    }
}
