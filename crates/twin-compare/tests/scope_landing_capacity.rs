//! Single-fact controls for report scope, endpoint landing and joint demand.
use anyhow::Result;
use std::sync::atomic::AtomicBool;
use twin_compare::{
    Verdict::{Block, Clear, Hold},
    case::{Direction, Document, Evidence, Output, Study},
    fingerprint,
    handoff::{self, Audience, Delivery},
    ledger::{self, Role, compare_export_scope},
    physical::{self, AttachmentStatus, Window},
    resources, workbook,
};

fn census(selector: &str) -> Result<ledger::Input> {
    let mut input = ledger::example("baseline")?;
    input.selector = selector.into();
    input.rows.clear();
    input.grants.clear();
    for n in 1..=144 {
        for role in [Role::Inventory, Role::Membership] {
            let id = format!("{role:?}-{n}");
            input.rows.push(ledger::Row {
                id: id.clone(),
                tenant: input.tenant.clone(),
                realm: input.realm.clone(),
                role,
                incarnation: n.to_string(),
                selector: (role == Role::Membership).then(|| selector.into()),
                from: 1,
                until: 100,
                received: 10,
                value: Some(match role {
                    Role::Inventory => format!("Meter {n}"),
                    Role::Membership => "selected".into(),
                }),
                owner: None,
                trace: None,
            });
            input.grants.push(ledger::Grant {
                source: id.clone(),
                role,
                incarnation: n.to_string(),
                local_row: format!("row-{id}"),
                local_subject: format!("unit-{n}"),
                locator: format!("ref-{id}"),
                allow_value: true,
            });
        }
    }
    Ok(input)
}

fn export(input: &ledger::Input) -> Result<Delivery> {
    let mut doc = Document::example(Study::Ledger, "baseline")?;
    doc.evidence = Evidence::Ledger(Box::new(input.clone()));
    let output = Output::evaluate(&doc, &AtomicBool::new(false))?;
    let focus = output.focus(&doc, None, Direction::Forward)?;
    let delivery = Delivery::construct(&doc, &output, &focus, Audience::Limited, 100)?;
    delivery.check()?;
    Ok(delivery)
}

fn projection(delivery: &Delivery) -> &ledger::Projection {
    delivery.report.ledger.as_ref().unwrap()
}

#[test]
fn equal_144_item_exports_do_not_prove_a_common_selector() -> Result<()> {
    let a = census("S")?;
    let b = census("S")?;
    let first = export(&a)?;
    let mut second = export(&b)?;
    let left = (&a, projection(&first));
    assert_eq!(left.1.membership.len(), 144);
    assert_eq!(
        compare_export_scope(left, (&b, projection(&second)))?,
        Clear
    );

    // A new report label changes the report revision only. The case and
    // selector still replay against the original ledger projection.
    second.report.scope_label = "Renamed selection".into();
    assert!(second.check().is_err());
    second.report.revision.clear();
    second.report.revision = fingerprint(&second.report)?;
    second.check()?;
    assert_ne!(first.report.revision, second.report.revision);
    assert_eq!(
        compare_export_scope(left, (&b, projection(&second)))?,
        Clear
    );

    // Re-export T with the same 144 subjects and values. The selection
    // changed consistently at source, so both exports are valid alone.
    let t = census("T")?;
    let drift = export(&t)?;
    let right = projection(&drift);
    assert_eq!(right.membership.len(), 144);
    assert_eq!(left.1.inventory, right.inventory);
    assert_eq!(left.1.membership, right.membership);
    assert_eq!(first.report.scope_label, drift.report.scope_label);
    assert_eq!(compare_export_scope(left, (&t, right))?, Block);
    assert_eq!(compare_export_scope((&t, right), left)?, Block);
    assert!(compare_export_scope(left, (&b, right)).is_err());
    Ok(())
}

#[test]
fn private_scope_and_open_census_survive_equal_public_rows() -> Result<()> {
    let original = census("S")?;
    let report = export(&original)?;
    let left = (&original, projection(&report));
    let mut foreign = original.clone();
    foreign.tenant = "second-tenant".into();
    for row in &mut foreign.rows {
        row.tenant.clone_from(&foreign.tenant);
    }
    let other = export(&foreign)?;
    assert_eq!(left.1, projection(&other));
    assert_eq!(
        compare_export_scope(left, (&foreign, projection(&other)))?,
        Block
    );
    let mut open = original.clone();
    open.complete = false;
    assert_eq!(
        compare_export_scope(left, (&open, projection(&export(&open)?)))?,
        Hold
    );
    Ok(())
}

fn landing(source: &ledger::Input) -> Result<physical::Input> {
    let asset = source.rows.iter().find(|r| r.id == "Inventory-52").unwrap();
    let report = ledger::evaluate(source)?;
    assert_eq!(report.decision, Clear);
    let view = ledger::project(&report, &source.audience)?;
    let row = view
        .inventory
        .iter()
        .find(|r| r.subject == "unit-52")
        .unwrap();
    assert_eq!(row.value, asset.value);
    // Use the private incarnation for the plan and origin reading. The
    // independent landing receipt carries its own ID, never the display name.
    let mut plan = physical::example("baseline")?;
    plan.moves[1].expected = vec![asset.incarnation.clone()];
    *plan
        .exclusive
        .iter_mut()
        .find(|s| s.as_str() == "meter-v3")
        .unwrap() = asset.incarnation.clone();
    for o in &mut plan.observations {
        match o.id.as_str() {
            "obs-2-Before-0" => o.endpoint.clone_from(&asset.incarnation),
            "obs-50-After-0" => o.endpoint = "52".into(),
            _ => {}
        }
    }
    Ok(plan)
}

#[test]
fn landing_requires_asset_52_even_at_the_same_socket_and_count() -> Result<()> {
    let source = census("S")?;
    let plan = landing(&source)?;
    let baseline = physical::evaluate(&plan)?;
    let expected = &baseline.moves[1].after.new;
    assert_eq!(baseline.decision, Clear);
    assert_eq!(expected.socket, "port-050");
    assert_eq!(expected.expected, ["52"]);
    assert_eq!(expected.observed, ["52"]);
    assert!(
        baseline
            .observed_moves
            .iter()
            .any(|m| m.endpoint == "52" && m.to.port.socket == expected.socket)
    );

    let mut renamed = source.clone();
    renamed
        .rows
        .iter_mut()
        .find(|r| r.id == "Inventory-52")
        .unwrap()
        .value = Some("Main meter".into());
    assert_ne!(
        ledger::evaluate(&source)?.projection,
        ledger::evaluate(&renamed)?.projection
    );
    let mut same = landing(&renamed)?;
    assert_eq!(physical::evaluate(&same)?, baseline);
    same.sockets[49].label.as_mut().unwrap().value = "Meter room".into();
    assert_eq!(physical::evaluate(&same)?.moves, baseline.moves);

    let mut swapped = plan.clone();
    swapped
        .observations
        .iter_mut()
        .find(|o| o.id == "obs-50-After-0")
        .unwrap()
        .endpoint = "53".into();
    let report = physical::evaluate(&swapped)?;
    let actual = &report.moves[1].after.new;
    assert_eq!(actual.socket, expected.socket);
    assert_eq!(actual.observed.len(), expected.observed.len());
    assert_eq!(actual.expected, ["52"]);
    assert_eq!(actual.observed, ["53"]);
    assert_eq!(actual.missing, ["52"]);
    assert_eq!(actual.unexpected, ["53"]);
    assert_eq!((actual.decision, report.decision), (Block, Block));
    assert_eq!(report.moves[0], baseline.moves[0]);
    assert!(!report.observed_moves.iter().any(|m| m.endpoint == "52"));
    let at = report.moves[1].after.at;
    assert!(!report.attachments.iter().any(|r| {
        r.evidence.endpoint == "52"
            && r.status == AttachmentStatus::Verified
            && r.evidence
                .confirmed
                .is_some_and(|w| w.start <= at && at < w.end)
    }));

    // Even a matching ID cannot establish location without the socket binding.
    let mut unverified = plan;
    unverified.sockets[49].member_verified = None;
    let unknown = physical::evaluate(&unverified)?;
    assert_eq!(unknown.moves[1].after.new.decision, Hold);
    assert!(
        unknown
            .attachments
            .iter()
            .any(|r| r.evidence.observation == "obs-50-After-0"
                && r.status == AttachmentStatus::UnverifiedBinding)
    );
    assert!(!unknown.observed_moves.iter().any(|m| m.endpoint == "52"));
    Ok(())
}

fn two_loads() -> Result<physical::Input> {
    // This example has no planned moves and one independent reservation.
    let mut input = physical::example("observed-move")?;
    input.replacements.clear();
    input.profiles[0].watts = Some(60);
    let first = &mut input.commitments[0];
    first.valid = Window { start: 1, end: 4 };
    first.demand.watts = Some(60);
    let socket = &input.sockets[51];
    let second = physical::Claim {
        id: "audit".into(),
        port: physical::Binding {
            socket: socket.id.clone(),
            location: socket.location.clone(),
        },
        service: "audit".into(),
        owner: "audit-owner".into(),
        valid: Window { start: 4, end: 6 },
        demand: first.demand.clone(),
    };
    input.commitments.push(second);
    Ok(input)
}

#[test]
fn only_the_overlap_of_two_sixty_watt_reservations_exceeds_one_hundred() -> Result<()> {
    let mut input = two_loads()?;
    let adjacent = physical::evaluate(&input)?;
    assert_eq!(adjacent.decision, Clear);
    assert_eq!(adjacent.power.len(), 1);
    let windows = &adjacent.power[0].windows;
    assert_eq!(windows.len(), 2);
    for (window, claim) in windows.iter().zip(&input.commitments) {
        assert_eq!(window.valid, claim.valid);
        assert_eq!(window.capacity_w, Some(100));
        assert_eq!(window.known_demand_w, 60);
        assert_eq!(window.deficit_w, Some(0));
        assert_eq!(window.decision, Clear);
    }

    input.commitments[1].valid.start = 3;
    let overload = physical::evaluate(&input)?;
    assert_eq!(overload.decision, Block);
    let peak = &overload.power[0].windows;
    assert_eq!(peak.len(), 3);
    assert_eq!(peak[0].valid, Window { start: 1, end: 3 });
    assert_eq!(peak[1].valid, Window { start: 3, end: 4 });
    assert_eq!(peak[2].valid, Window { start: 4, end: 6 });
    assert_eq!(peak[1].reservations, ["other-other-service", "other-audit"]);
    assert_eq!(peak[1].known_demand_w, 120);
    assert_eq!(peak[1].capacity_w, Some(100));
    assert_eq!(peak[1].deficit_w, Some(20));
    assert_eq!(peak[1].decision, Block);
    for side in [&peak[0], &peak[2]] {
        assert_eq!(side.known_demand_w, 60);
        assert_eq!(side.deficit_w, Some(0));
        assert_eq!(side.decision, Clear);
    }
    assert!(
        overload
            .reservations
            .iter()
            .all(|r| r.conflicting.is_empty() && r.watt_deficit == Some(0) && r.decision == Block)
    );
    Ok(())
}

#[test]
fn reordering_workbook_rows_flags_the_edit_but_preserves_the_capacity_finding() -> Result<()> {
    for (start, expected) in [(4, Clear), (3, Block)] {
        let mut input = two_loads()?;
        input.commitments[1].valid.start = start;
        let report = physical::evaluate(&input)?;
        assert_eq!(report.decision, expected);
        let book = handoff::sheet(&input, &report, false, &[])?;
        let review = book
            .sockets
            .columns
            .iter()
            .position(|s| s == "review")
            .unwrap();
        let rows = &book.sockets.rows;
        assert_eq!(rows.len(), 144);
        assert_eq!(rows[50][0], "port-051");
        assert_eq!(rows[51][0], "port-052");
        for row in &rows[50..52] {
            assert_eq!(row[review], expected.label());
        }
        let mut edit = book.clone();
        edit.sockets.rows.swap(50, 51);
        let reopened = workbook::read(&workbook::write(&edit)?)?;
        let diff = handoff::reconcile(&book, &reopened);
        assert!(!diff.matches && diff.changed_cells > 0);
        assert!(diff.proposal_only && !diff.transferred_authority);
        assert!(diff.missing_sockets.is_empty());
        assert_eq!((diff.unexpected_sockets, diff.duplicate_keys), (0, 0));
        assert_eq!(reopened.sockets.rows[50], rows[51]);
        assert_eq!(reopened.sockets.rows[51], rows[50]);
        assert_eq!(reopened.observations, book.observations);

        // The report-only file never drives evaluation. Also replay the
        // source claims in the opposite order to catch order-based charging.
        input.commitments.reverse();
        let replay = physical::evaluate(&input)?;
        assert_eq!(replay.decision, expected);
        assert_eq!(handoff::sheet(&input, &replay, false, &[])?, book);
    }
    Ok(())
}

#[test]
fn independent_jobs_share_one_slot_only_when_their_windows_are_disjoint() -> Result<()> {
    use resources::{BindingIssue, Charge, Dimension::BackendSlots, Limit, Window};
    let mut input = resources::example("baseline")?;
    input.as_of = 1;
    input.reservations.dedup();
    assert_eq!(input.reservations.len(), 2);
    for supply in &mut input.resources[..2] {
        supply.limits = vec![Limit {
            dimension: BackendSlots,
            total: 1,
            reserve: 0,
        }];
    }
    for claim in &mut input.reservations {
        claim.charges = vec![Charge {
            dimension: BackendSlots,
            amount: 1,
        }];
    }
    input.reservations[0].window = Window { start: 1, end: 4 };
    input.reservations[1].window = Window { start: 3, end: 6 };
    input.reservations[1].resource = "unit-b".into();
    let separate = resources::evaluate(&input)?;
    assert_eq!(separate.decision, Clear);
    assert_eq!(separate.capacity[0].intervals[0].demand_lower, 1);
    assert_eq!(separate.capacity[1].intervals[0].demand_lower, 1);

    input.reservations[1].resource = "unit-a".into();
    let shared = resources::evaluate(&input)?;
    assert_eq!(shared.decision, Block);
    let peak = &shared.capacity[0].intervals[1];
    assert_eq!(peak.window, Window { start: 3, end: 4 });
    assert_eq!(peak.reservations, ["claim-a", "claim-b"]);
    assert_eq!(
        (peak.available, peak.demand_lower, peak.deficit_lower),
        (1, 2, 1)
    );
    assert!(
        shared
            .reservations
            .iter()
            .all(|r| r.issues == [BindingIssue::Overload])
    );

    input.reservations[1].window.start = 4;
    let serial = resources::evaluate(&input)?;
    assert_eq!(serial.decision, Clear);
    input.reservations.reverse();
    assert_eq!(resources::evaluate(&input)?, serial);
    input.resources[0].generation += 1;
    let stale = resources::evaluate(&input)?;
    assert_eq!(stale.decision, Hold);
    assert_eq!(stale.capacity[0].stale, ["claim-a", "claim-b"]);
    assert!(stale.capacity[0].intervals.is_empty());
    assert!(
        stale
            .reservations
            .iter()
            .all(|r| r.issues == [BindingIssue::StaleGeneration])
    );
    Ok(())
}
