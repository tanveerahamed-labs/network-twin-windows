use super::*;

fn trace(slug: &str) -> Result<(State, Vec<Change>)> {
    let mut state = State::default();
    let mut changes = Vec::new();
    for q in example(slug)?.requests {
        let before = state.clone();
        let change = state.apply(&q)?;
        state.check()?;
        let mut expected = before.clone();
        if !change.changed && change.grade == Grade::Clear {
            expected.last_clock = q.latest;
        }
        assert_eq!(change.changed, expected != state);
        assert_eq!(state.position, before.position + u64::from(change.changed));
        assert!(state.covered >= before.covered && state.covered <= state.position);
        changes.push(change);
    }
    Ok((state, changes))
}
#[test]
fn closed_approval_one_exact_release_and_no_duplicate() -> Result<()> {
    let (s, r) = trace("lost-ack")?;
    assert_eq!(s.receipt_count(), 2);
    assert_eq!(s.starts(), 1);
    assert!(s.new_visible());
    assert_eq!(s.delivery(), "Receipt confirmed");
    assert!(s.publication.is_some());
    assert_eq!(s.epoch, 2);
    assert_eq!(r.iter().filter(|v| v.code == "prior-receipt").count(), 1);
    assert_eq!(evaluate(&example("lost-ack")?)?.grade, Grade::Clear);
    Ok(())
}
#[test]
fn both_orders_of_cancellation_preserve_the_first_decision() -> Result<()> {
    let (a, _) = trace("publish-first")?;
    assert!(a.cancelled && a.new_visible());
    assert_eq!(a.starts(), 0);
    let (b, r) = trace("cancel-first")?;
    assert!(b.cancelled && !b.new_visible() && b.publication.is_none());
    assert_eq!(b.position, b.covered);
    assert_eq!(r[8].code, "cancelled");
    let (c, r) = trace("claim-first")?;
    assert!(c.claim.is_some() && c.cancelled && c.new_visible());
    assert_eq!(r.last().unwrap().code, "cancelled");
    assert_eq!(c.starts(), 0);
    let (d, r) = trace("in-doubt")?;
    assert_eq!(d.starts(), 1);
    assert_eq!(r.last().unwrap().code, "in-doubt");
    Ok(())
}
#[test]
fn authority_applies_before_disclosure_and_a_lease_is_not_a_second_acceptance() -> Result<()> {
    for (slug, status) in [
        ("wrong-group", "withheld"),
        ("clock-edge", "clock"),
        ("revoked", "withheld"),
        ("late-observer", "fenced"),
        ("no-authority", "suspended"),
        ("late-retry", "prior-receipt"),
        ("pending", "not-visible"),
    ] {
        let (s, r) = trace(slug)?;
        assert_eq!(r.last().unwrap().code, status, "{slug}");
        assert!(!r.last().unwrap().changed);
        assert_eq!(s.starts(), 0);
    }
    for v in (10..=30).chain([100]) {
        let mut s = State::default();
        let mut read = Request::new(Read { root: Root::Old });
        read.earliest = v;
        read.latest = v;
        assert_eq!(
            s.apply(&read)?.code,
            if v < 30 { "visible" } else { "clock" }
        );
    }
    let (a, _) = trace("replacement")?;
    assert!(a.new_visible());
    let (b, r) = trace("stale-worker")?;
    assert!(b.new_visible());
    assert_eq!(b.receipt_count(), 2);
    assert_eq!(r[2].code, "fenced");
    Ok(())
}
#[test]
fn covered_claim_and_release_are_different_and_an_answer_cannot_be_invented() -> Result<()> {
    let mut s = State::default();
    for q in example("lost-ack")?.requests.into_iter().take(10) {
        s.apply(&q)?;
    }
    assert_eq!(
        s.apply(&Request::new(Begin { number: 42 }))?.grade,
        Grade::Hold
    );
    assert_eq!(
        s.apply(&Request::new(Cover { through: 9 }))?.code,
        "coverage-order"
    );
    let t = s.position;
    s.apply(&Request::new(Cover { through: t }))?;
    assert_eq!(
        s.apply(&Request::new(Acknowledge { number: 42 }))?.grade,
        Grade::Hold
    );
    assert_eq!(
        s.apply(&Request::new(Begin { number: 43 }))?.grade,
        Grade::Block
    );
    assert_eq!(
        s.apply(&Request::new(Begin { number: 42 }))?.code,
        "in-flight"
    );
    assert_eq!(s.starts(), 1);
    assert_eq!(
        s.apply(&Request::new(Begin { number: 42 }))?.code,
        "in-doubt"
    );
    Ok(())
}
#[test]
fn lost_ack_is_independent_of_settled_counters() -> Result<()> {
    let (s, r) = trace("handoff")?;
    assert!(s.transfers.drained());
    assert!(!s.transfers.failed());
    assert!(s.cancelled);
    assert_eq!(s.covered, s.position);
    assert!(r.iter().any(|c| c.code == "receipt-accepted"), "{r:?}");
    let (s, r) = trace("retired")?;
    assert_eq!(s.epoch, 2);
    assert_eq!(r[r.len() - 2].code, "available", "{r:?}");
    assert_ne!(r.last().unwrap().code, "available");
    Ok(())
}
#[test]
fn clock_and_foreign_actor_have_no_mutations() -> Result<()> {
    let mut s = State::default();
    let allowed = Request::new(Cancel);
    for actor in [
        Actor::Worker,
        Actor::Guest,
        Actor::Custodian,
        Actor::Analyst,
        Actor::Approver,
    ] {
        let mut q = allowed.clone();
        q.actor = actor;
        assert_eq!(s.apply(&q)?.code, "withheld");
    }
    let mut q = allowed.clone();
    q.scope = Scope::Foreign;
    assert_eq!(s.apply(&q)?.code, "withheld");
    assert_eq!(s, State::default());
    assert!(s.apply(&allowed)?.changed);
    let mut late = Request::new(Cover { through: 1 });
    late.latest = 29;
    s.apply(&late)?;
    assert_eq!(s.apply(&allowed)?.code, "clock");
    Ok(())
}

#[test]
fn matching_retries_refer_to_the_exact_operation_and_not_its_neighbor() -> Result<()> {
    let (mut s, _) = trace("lost-ack")?;
    for (op, at) in [
        (
            Stage {
                parcel: Parcel::Orders,
                root: Root::New,
            },
            1,
        ),
        (
            Accept {
                parcel: Parcel::Orders,
                root: Root::New,
            },
            2,
        ),
        (Claim { number: 42 }, 10),
        (Begin { number: 42 }, 12),
        // The new observer covers position 14 at 15, before the ack.
        (Acknowledge { number: 42 }, 16),
    ] {
        let mut q = Request::new(op);
        q.epoch = s.epoch;
        let result = s.apply(&q)?;
        assert!(!result.changed);
        assert!(
            result.detail.contains(&format!("position {at}.")),
            "{result:?}"
        );
    }
    assert_eq!(s.starts(), 1);
    Ok(())
}
#[test]
fn clock_continuity_includes_successful_reads() -> Result<()> {
    let mut s = State::default();
    let mut q = Request::new(Read { root: Root::Old });
    q.earliest = 29;
    q.latest = 29;
    assert_eq!(s.apply(&q)?.grade, Grade::Clear);
    assert_eq!(
        s.apply(&Request::new(Stage {
            parcel: Parcel::Orders,
            root: Root::New
        }))?
        .code,
        "clock"
    );
    assert_eq!(s.position, 0);
    Ok(())
}
#[test]
fn replacement_keeps_consumed_work_and_accepts_only_remaining_items() -> Result<()> {
    let mut s = State::default();
    let mut committed = None;
    for op in [
        Stage {
            parcel: Parcel::Orders,
            root: Root::New,
        },
        Accept {
            parcel: Parcel::Orders,
            root: Root::New,
        },
        Stage {
            parcel: Parcel::Billing,
            root: Root::New,
        },
    ] {
        assert!(s.apply(&Request::new(op))?.changed);
    }
    for op in [
        Cover { through: 3 },
        Reassign,
        Stage {
            parcel: Parcel::Billing,
            root: Root::New,
        },
        Accept {
            parcel: Parcel::Billing,
            root: Root::New,
        },
        Cover { through: 7 },
    ] {
        let mut q = Request::new(op);
        q.earliest = 20;
        q.latest = 20;
        q.generation = s.generation;
        assert!(s.apply(&q)?.changed);
        if let Some(at) = committed {
            assert_eq!(s.accepted[0], Some(at))
        }
        committed = s.accepted[0];
    }
    assert_eq!(committed, Some(2));
    assert_eq!(s.receipt_count(), 2);
    Ok(())
}
#[test]
fn stale_generation_and_temporarily_unavailable_authority_cannot_duplicate_any_effect() -> Result<()>
{
    let (s, answers) = trace("covered-retry")?;
    assert_eq!(answers[7].code, "fenced");
    assert_eq!(answers[8].code, "suspended");
    assert_eq!(answers[9].code, "prior-receipt");
    assert!(s.new_visible());
    assert_eq!(s.starts(), 1);
    assert_eq!(s.delivery(), "Receipt confirmed");
    Ok(())
}

#[test]
fn an_operator_never_certifies_its_fence() -> Result<()> {
    let mut s = State::default();
    for q in example("lost-ack")?.requests.iter().take(7) {
        s.apply(q)?;
    }
    let pending = s.apply(&Request::new(Takeover))?;
    assert_eq!((pending.grade, pending.changed), (Grade::Hold, true));
    assert_eq!(
        (s.epoch, s.position, s.covered, s.approval),
        (2, 8, 7, None)
    );
    let mut cover = Request::new(Cover { through: 8 });
    assert_eq!(s.apply(&cover)?.code, "fenced");
    let mut approve = Request::new(Approve { root: Root::New });
    approve.epoch = 2;
    assert_eq!(s.apply(&approve)?.code, "reconcile-first");
    cover.epoch = 2;
    assert_eq!(s.apply(&cover)?.code, "covered");
    assert_eq!((s.position, s.covered), (9, 9));
    let mut publish = Request::new(Publish { parent: Root::Old });
    publish.epoch = 2;
    assert!(!s.apply(&publish)?.changed);
    assert!(s.apply(&approve)?.changed);
    cover.action = Cover { through: 10 };
    assert!(s.apply(&cover)?.changed);
    assert!(s.apply(&publish)?.changed);
    cover.action = Cover { through: 12 };
    assert!(s.apply(&cover)?.changed);
    assert!(s.new_visible());
    assert_eq!((s.position, s.covered, s.publication), (13, 13, Some(12)));
    Ok(())
}

#[test]
fn reconciliation_can_record_one_prior_covered_departure_without_certifying_takeover() -> Result<()>
{
    let mut s = State::default();
    for q in example("lost-ack")?.requests.iter().take(14) {
        s.apply(q)?;
    }
    assert_eq!((s.epoch, s.position, s.covered), (2, 14, 13));
    let mut ack = Request::new(Acknowledge { number: 42 });
    assert_eq!(s.apply(&ack)?.code, "fenced");
    ack.epoch = 2;
    let mut wrong = ack.clone();
    wrong.action = Acknowledge { number: 41 };
    assert_eq!(s.apply(&wrong)?.code, "different-delivery");
    assert_eq!(s.apply(&ack)?.code, "acknowledged");
    assert_eq!(s.apply(&ack)?.code, "receipt-pending");
    assert_eq!((s.starts(), s.position, s.covered), (1, 15, 13));
    ack.action = Cover { through: 15 };
    assert_eq!(s.apply(&ack)?.code, "withheld");
    assert_eq!(s.covered, 13);
    ack.actor = Actor::Observer;
    assert!(s.apply(&ack)?.changed);
    assert_eq!((s.starts(), s.position, s.covered), (1, 16, 16));
    Ok(())
}

#[test]
fn reassigning_unfinished_work_leaves_the_publication_obligation_open() -> Result<()> {
    let mut cover = Request::new(Cover { through: 2 });
    cover.generation = 2;
    let test = Input {
        requests: vec![
            Request::new(Stage {
                parcel: Parcel::Orders,
                root: Root::New,
            }),
            Request::new(Reassign),
            cover,
        ],
    };
    let study = evaluate(&test)?;
    assert_eq!(study.grade, Grade::Hold);
    assert!(
        study
            .findings
            .last()
            .unwrap()
            .detail
            .contains("Unfinished publication true")
    );
    Ok(())
}

#[test]
fn worker_expiry_cannot_create_or_accept_credit_but_prior_receipts_are_still_readable() -> Result<()>
{
    let late = |mut q: Request| {
        q.earliest = 20;
        q.latest = 20;
        q
    };
    let handoff = example("handoff")?.requests;
    let mut room = State::default();
    let stage = Request::new(Stage {
        parcel: Parcel::Orders,
        root: Root::New,
    });
    assert!(room.apply(&stage)?.changed);
    assert!(room.apply(&handoff[0])?.changed);
    assert!(room.apply(&Request::new(Cover { through: 2 }))?.changed);
    let mut other = State::default();
    assert_eq!(other.apply(&late(handoff[0].clone()))?.code, "lease-ended");
    assert!(other.transfers.drained());
    assert_eq!(room.apply(&late(stage))?.code, "prior-receipt");
    assert_eq!(
        room.apply(&late(handoff[0].clone()))?.code,
        "receipt-reserved"
    );
    assert_eq!(room.apply(&late(handoff[1].clone()))?.code, "lease-ended");
    assert_eq!(room.position, 3);
    Ok(())
}

#[test]
fn sealed_work_resolves_a_covered_winner_and_never_admits_fresh_reservations() -> Result<()> {
    let mut room = State::default();
    let seq = example("handoff")?.requests;
    for q in example("lost-ack")?.requests.iter().take(4) {
        assert!(room.apply(q)?.changed);
    }
    for q in [
        &seq[0],
        &seq[1],
        &Request::new(Cover { through: 6 }),
        &seq[5],
        &Request::new(Cover { through: 8 }),
        &Request::new(Approve { root: Root::New }),
    ] {
        assert!(room.apply(q)?.changed);
    }
    let prior = room.apply(&seq[0])?;
    assert_eq!(prior.code, "receipt-accepted");
    assert_eq!(prior.grade, Grade::Clear);
    let mut fresh = seq[0].clone();
    if let Transfer {
        request: transfer::Action::Reserve { id, .. },
    } = &mut fresh.action
    {
        *id = "fresh".to_owned();
    }
    assert_eq!(room.apply(&fresh)?.code, "sealed");
    assert_eq!(room.position, 10);
    Ok(())
}

#[test]
fn an_expired_transfer_can_get_a_settlement_lease_after_cancellation() -> Result<()> {
    let mut room = State::default();
    let seq = example("handoff")?.requests;
    for q in &seq[..4] {
        assert!(room.apply(q)?.changed);
    }
    let mut finish = seq[5].clone();
    finish.earliest = 20;
    finish.latest = 20;
    assert_eq!(room.apply(&finish)?.code, "lease-ended");
    let mut renewal = Request::new(Reassign);
    renewal.earliest = 20;
    renewal.latest = 20;
    assert!(room.apply(&renewal)?.changed);
    finish.generation = 2;
    assert!(room.apply(&finish)?.changed);
    assert!(room.cancelled && room.transfers.drained());
    let mut fresh = Request::new(Stage {
        parcel: Parcel::Orders,
        root: Root::New,
    });
    fresh.generation = 2;
    fresh.earliest = 20;
    fresh.latest = 20;
    assert_eq!(room.apply(&fresh)?.code, "cancelled");
    Ok(())
}

fn stamped(room: &mut State, action: Operation) -> Result<Change> {
    let mut q = Request::new(action);
    q.epoch = room.epoch;
    q.generation = room.generation;
    q.grant = room.grant;
    room.apply(&q)
}
fn pad_covered(room: &mut State, position: u64) -> Result<()> {
    while room.position < position {
        assert!(stamped(room, Takeover)?.changed);
        let through = room.position;
        assert!(stamped(room, Cover { through })?.changed);
    }
    assert_eq!((room.position, room.covered), (position, position));
    Ok(())
}
#[test]
fn journal_space_is_reserved_for_departures_pairs_pins_and_their_observers() -> Result<()> {
    let claim = |at| -> Result<State> {
        let mut s = State::default();
        for q in example("lost-ack")?.requests.iter().take(11) {
            s.apply(q)?;
        }
        pad_covered(&mut s, at)?;
        Ok(s)
    };
    let mut late = claim(509)?;
    assert_eq!(
        stamped(&mut late, Begin { number: 42 })?.code,
        "settlement-space"
    );
    assert_eq!(late.starts(), 0);
    for op in [Cancel, Cover { through: 510 }] {
        assert!(stamped(&mut late, op)?.changed);
    }
    let mut ok = claim(507)?;
    for op in [
        Begin { number: 42 },
        Cover { through: 508 },
        Acknowledge { number: 42 },
        Cover { through: 510 },
    ] {
        assert!(stamped(&mut ok, op)?.changed);
    }
    assert_eq!(ok.delivery(), "Receipt confirmed");
    let handoff = example("handoff")?.requests;
    let mut tickets = State::default();
    pad_covered(&mut tickets, 508)?;
    assert_eq!(
        stamped(&mut tickets, handoff[0].action.clone())?.code,
        "settlement-space"
    );
    assert!(tickets.transfers.drained());
    let mut ready = State::default();
    pad_covered(&mut ready, 502)?;
    for op in [
        handoff[0].action.clone(),
        handoff[1].action.clone(),
        Cover { through: 504 },
        handoff[5].action.clone(),
        Cover { through: 506 },
    ] {
        assert!(stamped(&mut ready, op)?.changed);
    }
    assert!(ready.transfers.drained());
    let case = retention::Case::Primary;
    let pin = Retention {
        request: retention::Action::Pin { case, pin: 3 },
    };
    let mut pins = State::default();
    pad_covered(&mut pins, 510)?;
    assert_eq!(stamped(&mut pins, pin.clone())?.code, "settlement-space");
    assert!(!pins.retention.pending());
    let mut pins = State::default();
    pad_covered(&mut pins, 508)?;
    for op in [
        pin,
        Cover { through: 509 },
        Retention {
            request: retention::Action::Unpin { case, pin: 3 },
        },
        Cover { through: 511 },
    ] {
        assert!(stamped(&mut pins, op)?.changed);
    }
    assert_eq!(pins.covered, 512);
    assert!(!pins.retention.pending());
    Ok(())
}
