use super::*;

fn row<'a>(r: &'a Report, service: &str, event: &str) -> &'a Row {
    r.rows
        .iter()
        .find(|r| r.service == service && r.event == event)
        .unwrap()
}

#[test]
fn published_histories_reopen_and_fit() {
    for &name in CASES {
        let input = example(name).unwrap();
        let text = serde_json::to_vec_pretty(&input).unwrap();
        let reopened: Input = serde_json::from_slice(&text).unwrap();
        assert_eq!(input, reopened);
        let report = evaluate(&reopened).unwrap();
        let report_len = serde_json::to_vec(&report).unwrap().len();
        println!("{name} {} {report_len} {:?}", text.len(), report.decision);
        assert!(text.len() < crate::case::INPUT_LIMIT);
        assert!(report_len < crate::case::RESULT_LIMIT);
        let expected = match name {
            "baseline" | "fresh-approval" => Clear,
            "shared-change" => Block,
            _ => Hold,
        };
        assert_eq!(report.decision, expected, "{name} {:#?}", report.findings);
    }
}

#[test]
fn restoration_preserves_the_completed_service_and_requires_new_votes() {
    let x = example("fresh-approval").unwrap();
    let report = evaluate(&x).unwrap();
    let original = row(&report, "orders", "observed");
    let accepted = original.completion.as_ref().unwrap();
    let Review::Proposal(input) = &x.events[0].services[0].review else {
        panic!()
    };
    let review = change::evaluate(input).unwrap();
    let facts = &x.events[1].services[0].observation.as_ref().unwrap().facts;
    let measured = change::measure(&review, facts).unwrap();
    assert_eq!(accepted.result, fingerprint(&measured).unwrap());
    assert_eq!(accepted.record, review.record);
    assert_eq!(accepted.checkpoints.len(), measured.steps.len());
    for (step, token) in measured.steps.iter().zip(&accepted.checkpoints) {
        let cp = step.checkpoints.last().unwrap();
        assert_eq!(&cp.result, token);
        assert_eq!(&cp.owner_record.as_ref().unwrap().result, token);
    }
    for event in ["changed", "restored", "reviewed"] {
        let kept = row(&report, "orders", event);
        assert!(kept.reusable && kept.affected.is_empty() && kept.decision == Clear);
        assert_eq!(kept.completion, original.completion);
    }
    let early = row(&report, "billing", "approved");
    let changed = row(&report, "billing", "changed");
    let restored = row(&report, "billing", "restored");
    let fresh = row(&report, "billing", "reviewed");
    assert_eq!(early.members, ["Y@v1"]);
    assert_eq!(changed.members, ["Z@v1"]);
    assert_eq!(restored.membership, early.membership);
    assert_ne!(restored.record, early.record);
    assert_ne!(restored.record, changed.record);
    for r in [changed, restored] {
        assert_eq!(
            (r.technical, r.dependencies, r.approval, r.eligibility),
            (Clear, Clear, Hold, Hold)
        );
        assert_eq!(r.stale.len(), 2);
        assert_eq!(r.changed, ["billing-members"]);
        assert!(r.completion.is_none() && !r.reusable && r.approvals.is_empty());
    }
    assert_eq!(fresh.record, restored.record);
    assert_eq!(
        (fresh.approval, fresh.approvals.len(), fresh.stale.len()),
        (Clear, 2, 2)
    );
    let mut prefix = x;
    prefix.events.truncate(2);
    assert_eq!(evaluate(&prefix).unwrap().rows, report.rows[..4]);
}

#[test]
fn disjoint_roots_keep_one_witness_while_the_peer_set_changes() {
    let input = example("disjoint-restored").unwrap();
    let r = evaluate(&input).unwrap();
    let base = row(&r, "billing", "approved");
    let before = row(&r, "orders", "observed").completion.as_ref().unwrap();
    assert_eq!(base.members, ["Fixed@v1", "Y@v1"]);
    for (event, member) in [("changed", "Z@v1"), ("restored", "Y@v1")] {
        let billing = row(&r, "billing", event);
        let orders = row(&r, "orders", event);
        assert_eq!(billing.members, ["Fixed@v1", member]);
        assert_ne!(base.record, billing.record);
        assert_eq!(billing.approval, Hold);
        assert_eq!(billing.stale.len(), 2);
        assert!(
            orders
                .closure
                .iter()
                .all(|a| !billing.closure.iter().any(|b| b.id == a.id))
        );
        assert_eq!(orders.completion.as_ref(), Some(before));
        assert!(orders.reusable && orders.decision == Clear);
    }
}

fn rechain(x: &mut Input) {
    let mut previous = None;
    for e in &mut x.events {
        e.previous = previous;
        previous = Some(fingerprint(&("s3-service-frame/1", &x.services, &x.roots, &e)).unwrap());
    }
}

fn proposal(state: &mut State) -> &mut change::Input {
    let Review::Proposal(p) = &mut state.review else {
        panic!()
    };
    p.as_mut()
}

fn current(state: &mut State) -> &mut change::Current {
    match &mut state.review {
        Review::Proposal(p) => &mut p.current,
        Review::Continue(c) => c,
    }
}

#[test]
fn common_dependency_reaches_only_the_declared_consumers() {
    let input = example("shared-restored").unwrap();
    let r = evaluate(&input).unwrap();
    let before = row(&r, "orders", "observed");
    let changed = row(&r, "orders", "circuit-changed");
    let restored = row(&r, "orders", "circuit-restored");
    assert!(before.reusable && !changed.reusable && !restored.reusable);
    assert_eq!(changed.completion, before.completion);
    assert_eq!(restored.completion, before.completion);
    assert_eq!(changed.changed, ["shared-circuit"]);
    assert_eq!(
        changed.affected,
        ["orders-admission", "orders-guard", "shared-circuit"]
    );
    assert_eq!(changed.dependencies, Block);
    assert_eq!(row(&r, "billing", "circuit-changed").dependencies, Block);
    assert_eq!((restored.dependencies, restored.approval), (Clear, Hold));
    for e in ["circuit-changed", "circuit-restored"] {
        let unaffected = row(&r, "audit", e);
        assert!(unaffected.changed.is_empty() && unaffected.affected.is_empty());
        assert_eq!(unaffected.eligibility, Clear);
    }
    let mut omission = input;
    omission.events.truncate(3);
    current(&mut omission.events[2].services[0]).reads.pop();
    assert!(evaluate(&omission).is_err());
}

#[test]
fn coverage_cannot_be_repaired_retroactively_or_by_another_issuer() {
    let mut gap = example("baseline").unwrap();
    for e in &mut gap.events {
        let reads = &mut current(&mut e.services[0]).reads;
        let old = reads
            .iter_mut()
            .find(|r| r.dependency == "orders-guard")
            .unwrap();
        old.expires = 30;
        if e.at == 100 {
            let mut refresh = old.clone();
            refresh.at = 40;
            refresh.known = 41;
            refresh.expires = 140;
            refresh.evidence = "renewed".into();
            reads.push(refresh);
        }
    }
    rechain(&mut gap);
    let r = evaluate(&gap).unwrap();
    let final_row = row(&r, "orders", "observed");
    assert_eq!((final_row.dependencies, final_row.approval), (Clear, Hold));
    assert!(final_row.completion.is_none());
    assert_eq!(final_row.changed, ["orders-guard"]);
    let now = current(&mut gap.events[1].services[0]);
    now.reads.last_mut().unwrap().issuer = "other".into();
    assert!(evaluate(&gap).is_err());
    let mut late = example("baseline").unwrap();
    for e in &mut late.events {
        let reads = &mut current(&mut e.services[0]).reads;
        reads
            .iter_mut()
            .find(|r| r.dependency == "orders-guard")
            .unwrap()
            .known = 6;
    }
    rechain(&mut late);
    let r = evaluate(&late).unwrap();
    assert_eq!(row(&r, "orders", "approved").approval, Hold);
    assert!(row(&r, "orders", "observed").completion.is_none());
}

#[test]
fn no_hidden_scope_reduction_or_foreign_vote() {
    let seed = example("member-changed").unwrap();
    let mut alias = seed.clone();
    let p = proposal(&mut alias.events[2].services[1]);
    p.plan.context.parent = "arbitrary".into();
    p.current.parent = "arbitrary".into();
    assert!(evaluate(&alias).is_err());
    let mut omitted = seed.clone();
    let p = proposal(&mut omitted.events[2].services[1]);
    p.plan.dependencies.retain(|d| d.id != "shared-circuit");
    assert!(evaluate(&omitted).is_err());
    let mut cycle = seed.clone();
    cycle.roots[0].requires = vec!["orders-guard".into()];
    rechain(&mut cycle);
    assert!(evaluate(&cycle).is_err());
    let mut wrong = seed.clone();
    let foreign = proposal(&mut wrong.events[0].services[0]).decisions[0]
        .record
        .clone();
    let b = proposal(&mut wrong.events[2].services[1]);
    let mut decision = b.decisions[0].clone();
    decision.id = "additional".into();
    decision.at = 104;
    decision.record = foreign;
    b.decisions.push(decision);
    assert!(evaluate(&wrong).is_err());
    let mut drift = seed.clone();
    let b = proposal(&mut drift.events[2].services[1]);
    b.plan.reservations[0].units += 1;
    let r = evaluate(&drift).unwrap();
    let bill = row(&r, "billing", "changed");
    assert!(bill.affected.iter().any(|s| s == "billing-uplink"));
    assert_eq!(bill.dependencies, Hold);
    let mut control = seed;
    let b = proposal(&mut control.events[2].services[1]);
    b.plan.targets[0].render = "edited".into();
    let r = evaluate(&control).unwrap();
    let bill = row(&r, "billing", "changed");
    assert!(bill.affected.iter().any(|s| s == "billing-guard"));
    assert_eq!(bill.dependencies, Hold);
}

#[test]
fn chronology_and_immutable_records_guard_against_substitution() {
    let seed = example("member-restored").unwrap();
    let mut stale = seed.clone();
    let old = proposal(&mut stale.events[0].services[1])
        .plan
        .checks
        .clone();
    proposal(&mut stale.events[3].services[1]).plan.checks = old;
    assert!(evaluate(&stale).is_err());
    let mut omitted = seed.clone();
    let reads = &mut proposal(&mut omitted.events[3].services[1]).current.reads;
    reads.remove(reads.len() - 2);
    assert!(evaluate(&omitted).is_err());
    let mut rewritten = seed.clone();
    proposal(&mut rewritten.events[3].services[1]).decisions[0].until += 1;
    assert!(evaluate(&rewritten).is_err());
    let mut rewritten = seed.clone();
    let mut p = proposal(&mut rewritten.events[0].services[0]).clone();
    p.current = current(&mut rewritten.events[3].services[0]).clone();
    rewritten.events[3].services[0].review = Review::Proposal(Box::new(p));
    assert!(evaluate(&rewritten).is_err());
    let mut duplicate = seed.clone();
    duplicate.events[3].services[0].observation =
        duplicate.events[1].services[0].observation.clone();
    assert!(evaluate(&duplicate).is_err());
    let mut skipped = seed.clone();
    skipped.events.remove(2);
    assert!(evaluate(&skipped).is_err());
    rechain(&mut skipped);
    assert!(evaluate(&skipped).is_err());
    let mut reordered = seed;
    reordered.events.swap(2, 3);
    rechain(&mut reordered);
    assert!(evaluate(&reordered).is_err());
}

#[test]
fn only_verified_timely_measurements_establish_completion() {
    let seed = example("baseline").unwrap();
    let mut early = seed.clone();
    early.events[1].services[0]
        .observation
        .as_mut()
        .unwrap()
        .facts
        .receipts[0]
        .issued_at = 5;
    assert!(evaluate(&early).is_err());
    let mut late = seed.clone();
    late.events[1].services[0]
        .observation
        .as_mut()
        .unwrap()
        .facts
        .receipts[0]
        .received_at = Some(101);
    assert!(evaluate(&late).is_err());
    let mut borrowed = seed.clone();
    borrowed.events[1].services[1].observation = borrowed.events[1].services[0].observation.take();
    assert!(evaluate(&borrowed).is_err());
    let mut tampered = seed.clone();
    let o = tampered.events[1].services[0].observation.as_mut().unwrap();
    let owner = o
        .facts
        .checkpoints
        .iter_mut()
        .find_map(|c| c.acceptance.as_mut())
        .unwrap();
    owner.result = "substitute".into();
    let r = evaluate(&tampered).unwrap();
    assert!(row(&r, "orders", "observed").completion.is_none());
    assert_ne!(r.decision, Clear);
    let mut incomplete = seed;
    incomplete.events[1].services.pop();
    assert!(evaluate(&incomplete).is_err());
}

#[test]
fn new_selector_capture_needs_support_at_the_vote_even_if_the_member_is_unchanged() {
    let mut x = example("member-changed").unwrap();
    let p = proposal(&mut x.events[2].services[1]);
    let change::Check::Cohorts(selector) = &mut p.plan.checks[0] else {
        panic!()
    };
    for c in [&mut selector.a, &mut selector.b] {
        let member = &mut c.inventory.as_mut().unwrap().pages[0].rows[0];
        member.key.id = "Y".into();
        member.witness = format!("member-Y-{}", c.root.utc_seconds);
    }
    let original = p
        .current
        .reads
        .iter()
        .find(|r| r.dependency == "billing-members")
        .unwrap()
        .revision
        .clone();
    p.plan
        .dependencies
        .iter_mut()
        .find(|d| d.id == "billing-members")
        .unwrap()
        .revision
        .clone_from(&original);
    let latest = p.current.reads.last_mut().unwrap();
    latest.revision = original;
    latest.known = 104;
    let record = change::evaluate(p).unwrap().record;
    for mut vote in p.decisions.clone() {
        vote.id.push_str("-new");
        vote.at = 103;
        vote.record.clone_from(&record);
        p.decisions.push(vote);
    }
    let late = evaluate(&x).unwrap();
    let service = row(&late, "billing", "changed");
    assert_eq!((service.dependencies, service.approval), (Clear, Hold));
    current(&mut x.events[2].services[1])
        .reads
        .last_mut()
        .unwrap()
        .known = 102;
    assert_eq!(
        row(&evaluate(&x).unwrap(), "billing", "changed").approval,
        Clear
    );
}
#[test]
fn delayed_shared_read_is_scoped_by_each_consumers_validity_window() {
    let mut x = example("baseline").unwrap();
    x.events[0].at = 15;
    x.events[1].at = 20;
    x.events[1].id = "delivered".into();
    for (index, from) in [(0, 1), (1, 10)] {
        let p = proposal(&mut x.events[0].services[index]);
        p.current.now_from = 15;
        p.current.now_through = 15;
        let shared = p
            .plan
            .dependencies
            .iter_mut()
            .find(|d| d.id == "shared-circuit")
            .unwrap();
        shared.valid_from = from;
        let latest = p
            .current
            .reads
            .iter_mut()
            .find(|r| r.dependency == shared.id)
            .unwrap();
        latest.at = 11;
        latest.known = 11;
        latest.evidence = "current-shared".into();
        let mut delayed = latest.clone();
        delayed.revision = "v0".into();
        delayed.at = 5;
        delayed.known = 16;
        delayed.evidence = "late-shared".into();
        let record = change::evaluate(p).unwrap().record;
        for d in &mut p.decisions {
            d.at = 15;
            d.record.clone_from(&record);
        }
        let mut now = p.current.clone();
        now.now_from = 20;
        now.now_through = 20;
        now.reads.push(delayed);
        let later = &mut x.events[1].services[index];
        later.observation = None;
        later.review = Review::Continue(now);
    }
    rechain(&mut x);
    let r = evaluate(&x).unwrap();
    assert_eq!(row(&r, "orders", "approved").approval, Clear);
    assert_eq!(row(&r, "billing", "approved").approval, Clear);
    let a = row(&r, "orders", "delivered");
    let b = row(&r, "billing", "delivered");
    assert_eq!(a.changed, ["shared-circuit"]);
    assert_eq!(a.approval, Hold);
    assert_eq!(b.approval, Clear);
    assert!(b.affected.is_empty());
}

/// A second fixed, synthetic population has its own controller, workflow,
/// operation labels, evidence and selector identity. This test constructor
/// only derives that named fixture and never processes an imported review.
fn two_observations(failed: bool) -> Input {
    let mut x = example("member-changed").unwrap();
    let billing = proposal(&mut x.events[0].services[1]);
    let report = change::evaluate(billing).unwrap();
    assert_eq!(report.decision, Clear);
    let mut facts = x.events[1].services[0]
        .observation
        .as_ref()
        .unwrap()
        .facts
        .clone();
    let key = cohorts::Subject {
        scope: x.services[1].scope.clone(),
        id: "Y".into(),
        incarnation: "v1".into(),
    };
    let cohort = format!("cohort-{}", &fingerprint(&key).unwrap()[..48]);
    let rename = |s: &mut String| *s = format!("billing-{s}");
    let bind = |s: &mut waves::Scope| {
        s.controller = "billing-controller".into();
        s.workflow = "billing-job".into();
    };
    let subject = |id: &mut String, terminal: &mut String| {
        if id.starts_with("cohort-") {
            id.clone_from(&cohort);
        } else if matches!(id.as_str(), "original" | "retained" | "entrant") {
            *terminal = "billing".into();
        }
    };
    for step in &mut facts.forecast.steps {
        bind(&mut step.scope);
        for s in &mut step.subjects {
            subject(&mut s.id, &mut s.terminal);
        }
    }
    for receipt in &mut facts.receipts {
        bind(&mut receipt.scope);
        rename(&mut receipt.id);
        rename(&mut receipt.operation);
        rename(&mut receipt.evidence);
    }
    for h in &mut facts.histories {
        bind(&mut h.scope);
        rename(&mut h.id);
        for op in &mut h.operations {
            rename(&mut op.id);
        }
    }
    for cp in &mut facts.checkpoints {
        bind(&mut cp.scope);
        rename(&mut cp.id);
        if let Some(operation) = &mut cp.operation {
            rename(operation);
        }
        for c in &mut cp.sample.checks {
            subject(&mut c.subject, &mut c.terminal);
        }
        if failed && cp.phase == waves::Phase::Candidate {
            cp.sample.checks[0].service = Block;
        }
    }
    waves::bind(&mut facts, &report.record).unwrap();
    assert_eq!(facts.forecast, report.observation_plan);
    x.events[1].services[1].observation = Some(Observation {
        reviewed_event: "approved".into(),
        record: report.record,
        facts,
    });
    rechain(&mut x);
    x
}

#[test]
fn a_successor_after_success_or_failure_keeps_the_other_observed_result() {
    for failed in [false, true] {
        let x = two_observations(failed);
        let r = evaluate(&x).unwrap();
        let before = row(&r, "orders", "observed");
        let kept = row(&r, "orders", "changed");
        assert!(before.reusable && kept.reusable);
        assert_eq!(before.completion, kept.completion);
        assert_eq!(before.history, kept.history);
        let b0 = row(&r, "billing", "observed");
        let b1 = row(&r, "billing", "changed");
        assert_eq!(b0.observation, Some(if failed { Block } else { Clear }));
        assert_eq!(b0.completion.is_some(), !failed);
        assert_ne!(before.observation_result, b0.observation_result);
        assert_eq!(b1.history, b0.history);
        assert_eq!(b1.history[0].record, b0.record);
        assert_eq!(
            b1.history[0].result,
            *b0.observation_result.as_ref().unwrap()
        );
        assert_eq!(b1.history[0].verdict, b0.observation.unwrap());
        assert_ne!(b1.record, b0.record);
        assert!(b1.observation.is_none() && b1.completion.is_none() && !b1.reusable);
        assert_eq!(b1.eligibility, Hold);
        assert_eq!(r.decision, Hold);
    }
}

fn at_cut(e: &mut Event, id: &str, at: u64) {
    e.id = id.into();
    e.at = at;
    for state in &mut e.services {
        let now = current(state);
        now.now_from = at;
        now.now_through = at;
    }
}

fn observation(e: &mut Event) -> &mut Observation {
    e.services[0].observation.as_mut().unwrap()
}

fn append_failure(e: &mut Event, at: u64, received: u64) {
    let o = observation(e);
    let mut failed = o
        .facts
        .receipts
        .iter()
        .find(|r| r.step == "pilot")
        .unwrap()
        .clone();
    failed.id = "late-failure".into();
    failed.evidence = "later-failure-evidence".into();
    failed.at = at;
    failed.received_at = Some(received);
    failed.outcome = waves::Outcome::Failed;
    o.facts.receipts.push(failed);
}

fn delayed_series() -> Input {
    let mut x = example("baseline").unwrap();
    at_cut(&mut x.events[0], "approved", 10);
    let mut idle = x.events[1].clone();
    at_cut(&mut idle, "unchanged", 20);
    idle.services[0].observation = None;
    let first = &mut x.events[1];
    at_cut(first, "delivered", 30);
    let f = &mut observation(first).facts;
    f.as_of = 30;
    f.checkpoints.clear();
    f.histories.clear();
    f.receipts.retain(|r| r.step == "pilot");
    let receipt = &mut f.receipts[0];
    receipt.issued_at = 15;
    receipt.at = 16;
    receipt.received_at = Some(25);
    let mut later = first.clone();
    at_cut(&mut later, "adverse", 40);
    observation(&mut later).facts.as_of = 40;
    append_failure(&mut later, 18, 35);
    x.events.insert(1, idle);
    x.events.push(later);
    rechain(&mut x);
    x
}

#[test]
fn delivery_after_an_unchanged_cut_and_later_adversity_preserve_the_prefix() {
    let mut x = delayed_series();
    let r = evaluate(&x).unwrap();
    let first = row(&r, "orders", "delivered");
    let later = row(&r, "orders", "adverse");
    assert_eq!(row(&r, "orders", "unchanged").observation, None);
    assert_eq!((first.observation, first.decision), (Some(Hold), Hold));
    assert!(first.completion.is_none() && !first.reusable);
    assert_eq!((later.observation, later.decision), (Some(Block), Block));
    assert_eq!(later.history[..1], first.history);
    let witness = |m: &Measurement| {
        let receipt = m
            .steps
            .iter()
            .find_map(|step| step.receipt.as_ref())
            .unwrap();
        (
            receipt.issued_at,
            receipt.at,
            receipt.received_at,
            receipt.outcome,
        )
    };
    assert_eq!(
        witness(&later.history[0]),
        (15, 16, 25, waves::Outcome::Completed)
    );
    assert_eq!(
        witness(&later.history[1]),
        (15, 18, 35, waves::Outcome::Failed)
    );
    assert_ne!(later.observation_result, first.observation_result);
    assert_eq!(row(&r, "billing", "adverse").decision, Clear);
    x.events.pop();
    assert_eq!(evaluate(&x).unwrap().rows, r.rows[..6]);
}

#[test]
fn a_new_cut_cannot_replace_a_delivery_or_backfill_known_evidence() {
    let seed = delayed_series();
    for case in 0..8 {
        let mut x = seed.clone();
        let o = observation(&mut x.events[3]);
        match case {
            0 => o.facts.receipts[0].received_at = Some(26),
            1 => o.facts.receipts[0].at += 1,
            2 => {
                o.facts.receipts.remove(0);
            }
            3 => o.reviewed_event = "unchanged".into(),
            4 => o.facts.receipts[1].received_at = Some(30),
            5 => o.facts.receipts[1].received_at = Some(41),
            6 => {
                o.facts.receipts.pop();
            }
            _ => o.facts.sealed = "replacement".into(),
        }
        assert!(evaluate(&x).is_err(), "substitution {case}");
    }
    let mut x = seed;
    observation(&mut x.events[2]).facts.receipts[0].received_at = Some(20);
    x.events.pop();
    assert!(evaluate(&x).is_err());
}

#[test]
fn later_owner_evidence_can_complete_a_pending_result_but_failure_withdraws_reuse() {
    let mut x = example("baseline").unwrap();
    let mut accepted = x.events[1].clone();
    let owner = |e: &mut Event, delivery| {
        let cp = observation(e)
            .facts
            .checkpoints
            .iter_mut()
            .find(|c| c.step == "dependent" && c.phase == waves::Phase::Candidate)
            .unwrap();
        if let Some(t) = delivery {
            cp.acceptance.as_mut().unwrap().received_at = Some(t);
        } else {
            cp.acceptance = None;
        }
    };
    owner(&mut x.events[1], None);
    at_cut(&mut accepted, "owner", 105);
    observation(&mut accepted).facts.as_of = 105;
    owner(&mut accepted, Some(104));
    let mut adverse = accepted.clone();
    at_cut(&mut adverse, "adverse", 110);
    observation(&mut adverse).facts.as_of = 110;
    append_failure(&mut adverse, 16, 108);
    x.events.extend([accepted, adverse]);
    rechain(&mut x);
    let r = evaluate(&x).unwrap();
    let pending = row(&r, "orders", "observed");
    let ready = row(&r, "orders", "owner");
    let failed = row(&r, "orders", "adverse");
    assert_eq!(
        (pending.decision, ready.decision, failed.decision),
        (Hold, Clear, Block)
    );
    assert!(pending.completion.is_none() && ready.reusable && !failed.reusable);
    assert_eq!(ready.completion.as_ref().unwrap().event, "owner");
    assert_eq!(failed.completion, ready.completion);
    assert_eq!(failed.history[..2], ready.history);
    assert_eq!(ready.history[..1], pending.history);
    assert_eq!(
        failed.history[2]
            .steps
            .iter()
            .find(|s| s.step == "pilot")
            .unwrap()
            .receipt
            .as_ref()
            .unwrap()
            .id,
        "late-failure"
    );
    let mut altered = x.clone();
    owner(&mut altered.events[3], Some(103));
    assert!(evaluate(&altered).is_err());
    owner(&mut x.events[3], None);
    assert!(evaluate(&x).is_err());
}

#[test]
fn an_independent_check_failure_is_identifiable_in_service_history() {
    let mut input = example("baseline").unwrap();
    let reported = observation(&mut input.events[1]);
    let before = reported
        .facts
        .checkpoints
        .iter()
        .find(|cp| cp.step == "pilot" && cp.phase == waves::Phase::Before)
        .unwrap();
    let failure = waves::CheckReceipt {
        id: "past-prerequisite-failed".into(),
        step: before.step.clone(),
        scope: before.scope.clone(),
        checkpoint: before.id.clone(),
        phase: before.phase,
        operation: None,
        observer: before.sample.service_observer.clone(),
        at: before.sample.through,
        received_at: Some(52),
        outcome: Block,
        result: String::new(),
    };
    reported.facts.check_receipts.push(failure);
    waves::bind(&mut reported.facts, &reported.record).unwrap();
    let r = evaluate(&input).unwrap();
    let item = row(&r, "orders", "observed");
    assert_eq!(item.decision, Block);
    assert!(!item.reusable);
    let proof = item.history[0]
        .steps
        .iter()
        .find(|s| s.step == "pilot")
        .unwrap();
    assert_eq!(
        (proof.installed, proof.service, proof.accepted),
        (Clear, Clear, Clear)
    );
    let receipt = &proof.failed_workflow_checks[0];
    assert_eq!(receipt.id, "past-prerequisite-failed");
    assert_eq!(receipt.received_at, Some(52));
    assert_eq!(receipt.phase, waves::Phase::Before);
    assert_eq!(receipt.outcome, Block);
}

#[test]
fn failed_named_transaction_preserves_installation_and_owner_evidence() {
    let mut x = example("baseline").unwrap();
    let o = observation(&mut x.events[1]);
    let cp = o
        .facts
        .checkpoints
        .iter_mut()
        .find(|c| c.step == "pilot" && c.phase == waves::Phase::Candidate)
        .unwrap();
    let check = cp
        .sample
        .checks
        .iter_mut()
        .find(|c| c.transaction.is_some())
        .unwrap();
    check.service = Block;
    let operation = check.transaction.clone().unwrap();
    waves::bind(&mut o.facts, &o.record).unwrap();
    let r = evaluate(&x).unwrap();
    let service = row(&r, "orders", "observed");
    let step = service.history[0]
        .steps
        .iter()
        .find(|s| s.step == "pilot")
        .unwrap();
    assert_eq!(
        (step.installed, step.service, step.accepted),
        (Clear, Block, Block)
    );
    assert_eq!(step.owner_verdict, Some(Clear));
    let tx = step.transaction.as_ref().unwrap();
    assert_eq!(
        (tx.operation.as_str(), tx.service),
        (operation.as_str(), Block)
    );
    assert_eq!(service.decision, Block);
}

#[test]
fn a_new_delivery_cannot_extend_or_revive_an_accepted_result() {
    let mut x = example("baseline").unwrap();
    for (id, at) in [("repeat", 103), ("revoked", 106), ("again", 109)] {
        let mut e = x.events.last().unwrap().clone();
        at_cut(&mut e, id, at);
        if id == "revoked" {
            current(&mut e.services[0])
                .revoked
                .push("orders-reviewer-1".into());
        }
        let f = &mut observation(&mut e).facts;
        f.as_of = at;
        let mut copy = f.receipts[0].clone();
        copy.received_at = Some(at - 1);
        f.receipts.push(copy);
        x.events.push(e);
    }
    rechain(&mut x);
    let r = evaluate(&x).unwrap();
    let original = row(&r, "orders", "observed");
    let repeated = row(&r, "orders", "repeat");
    assert!(repeated.reusable && repeated.decision == Clear);
    assert_eq!(repeated.completion, original.completion);
    for id in ["revoked", "again"] {
        let cut = row(&r, "orders", id);
        assert_eq!(
            (cut.approval, cut.observation, cut.decision),
            (Hold, Some(Hold), Hold)
        );
        assert!(!cut.reusable);
        assert_eq!(cut.completion, original.completion);
        assert_eq!(cut.history[0], original.history[0]);
    }
}

#[test]
fn stale_decisions_cannot_revive_or_hide_a_distinct_live_rejection() {
    for veto in [false, true] {
        let mut x = example("baseline").unwrap();
        let initial = proposal(&mut x.events[0].services[0]);
        let mut rejection = initial.decisions[0].clone();
        rejection.id = "old-rejection".into();
        rejection.action = change::Action::Reject;
        initial.decisions.push(rejection.clone());
        let mut fresh = initial.clone();
        let mut restored = x.events[1].clone();
        restored.services[0].observation = None;
        at_cut(&mut restored, "restored", 8);
        let mut drift = restored.clone();
        at_cut(&mut drift, "drift", 7);
        current(&mut drift.services[0]).installed = "different".into();
        let mut renewed = restored.clone();
        at_cut(&mut renewed, "renewed", 9);
        fresh.current = current(&mut renewed.services[0]).clone();
        let start = fresh.decisions.len();
        fresh.decisions.extend_from_within(..2);
        for d in &mut fresh.decisions[start..] {
            d.id.push_str("-fresh");
            d.at = 9;
        }
        if veto {
            rejection.id = "new-rejection".into();
            rejection.at = 9;
            fresh.decisions.push(rejection);
        }
        renewed.services[0].review = Review::Proposal(Box::new(fresh));
        observation(&mut x.events[1]).reviewed_event = "renewed".into();
        x.events.splice(1..1, [drift, restored, renewed]);
        rechain(&mut x);
        let r = evaluate(&x).unwrap();
        let restored = row(&r, "orders", "restored");
        assert_eq!((restored.approval, restored.eligibility), (Hold, Hold));
        assert!(restored.approvals.is_empty() && restored.rejected.is_empty());
        assert_eq!(restored.stale.len(), 3);
        let expected = if veto { Block } else { Clear };
        for id in ["renewed", "observed"] {
            let next = row(&r, "orders", id);
            assert_eq!((next.approval, next.eligibility), (expected, expected));
            assert_eq!(next.stale, restored.stale);
            assert_eq!(
                next.rejected,
                if veto { vec!["new-rejection"] } else { vec![] }
            );
            assert_eq!(next.approvals.len(), 2);
        }
        let observed = row(&r, "orders", "observed");
        assert_eq!(observed.observation, Some(expected));
        assert_eq!(observed.reusable, !veto);
    }
}
