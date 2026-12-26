use super::{
    Action,
    Action::{
        Delete, Export, Inspect, Lose, LoseManifest, Pin, Reclaim, Reconcile, Restore, Retire,
        Unpin,
    },
    Case::{Independent, Primary, Source},
    Change, Grade, LocalContext, Result,
    Version::{PrivateV1, SourceV1},
};
use crate::team::{
    self,
    Operation::{Cancel, Cover, Retention},
    Request, State,
};

fn request(request: Action) -> Request {
    Request::new(Retention { request })
}

fn expect(change: &Change, code: &str, grade: Grade, changed: bool) {
    assert_eq!(
        (change.code.as_str(), change.grade, change.changed),
        (code, grade, changed)
    );
}

#[test]
fn each_retry_requires_its_own_covered_receipt() -> Result<()> {
    let mut state = State::default();
    let other = request(Delete { case: Independent });
    let case = Primary;
    for (operation, code) in [
        (Pin { case, pin: 7 }, "pinned"),
        (Pin { case, pin: 8 }, "pinned"),
        (Unpin { case, pin: 7 }, "released"),
        (Export { case, pin: 8 }, "exported"),
        (Delete { case: Primary }, "deleted"),
        (Retire { version: PrivateV1 }, "retirement_recorded"),
        (Reclaim { version: PrivateV1 }, "reclaimed"),
        (Lose { version: SourceV1 }, "loss_recorded"),
        (LoseManifest { case: Source }, "manifest_lost"),
    ] {
        let q = request(operation);
        let mut standalone = state.retention.clone();
        let mut context = LocalContext {
            epoch: state.epoch,
            generation: state.generation,
            position: state.position + 1,
            covered: state.covered,
            cancelled: false,
        };
        expect(&state.apply(&q)?, code, Grade::Hold, true);
        assert_eq!(
            (state.position, state.covered),
            (context.position, context.covered)
        );
        expect(
            &standalone.apply(&operation, &context)?,
            code,
            Grade::Clear,
            true,
        );
        assert_eq!(state.retention, standalone);

        let ordered = state.clone();
        let mut retry = q.clone();
        retry.latest = 19;
        expect(&state.apply(&retry)?, "need_coverage", Grade::Hold, false);
        assert_eq!(state, ordered, "pending lookup advanced the clock or state");
        context.position += 1;
        let local = standalone.apply(&operation, &context)?;
        let prior = if matches!(operation, Export { .. }) {
            expect(&local, "need_coverage", Grade::Hold, false);
            "prior_export"
        } else {
            expect(&local, "already_recorded", Grade::Clear, false);
            "already_recorded"
        };
        assert_eq!(state.retention, standalone);

        let through = state.position;
        assert!(state.apply(&Request::new(Cover { through }))?.changed);
        expect(&state.apply(&q)?, prior, Grade::Clear, false);
        let mut mixed = state.clone();
        expect(&mixed.apply(&other)?, "deleted", Grade::Hold, true);
        let pending = mixed.clone();
        expect(&mixed.apply(&q)?, prior, Grade::Clear, false);
        expect(&mixed.apply(&other)?, "need_coverage", Grade::Hold, false);
        assert_eq!(mixed, pending);
    }
    Ok(())
}

#[test]
fn recovery_effects_wait_for_coverage_and_observations_keep_their_grades() -> Result<()> {
    let mut state = State::default();
    let mut seen = Vec::new();
    for q in team::example("retired")?.requests {
        let change = state.apply(&q)?;
        if let Retention { request } = q.action {
            match request {
                Restore { .. } => expect(&change, "isolated", Grade::Hold, true),
                Reconcile { .. } => expect(&change, "reconciled", Grade::Hold, true),
                Inspect { case: Independent } => expect(&change, "available", Grade::Clear, false),
                Inspect { case: Primary } => expect(&change, "suppressed", Grade::Block, false),
                _ => continue,
            }
            seen.push(change.code);
        }
    }
    assert_eq!(seen, ["isolated", "reconciled", "available", "suppressed"]);
    Ok(())
}

#[test]
fn cancellation_does_not_make_a_cleanup_retry_a_receipt_lookup() -> Result<()> {
    let mut state = State::default();
    let case = Primary;
    let pin = request(Pin { case, pin: 7 });
    let release = request(Unpin { case, pin: 7 });
    expect(&state.apply(&pin)?, "pinned", Grade::Hold, true);
    assert!(state.apply(&Request::new(Cancel))?.changed);
    expect(&state.apply(&release)?, "released", Grade::Hold, true);
    expect(&state.apply(&release)?, "cancelled", Grade::Block, false);
    assert!(state.apply(&Request::new(Cover { through: 3 }))?.changed);
    expect(&state.apply(&release)?, "cancelled", Grade::Block, false);
    Ok(())
}

#[test]
fn later_coverage_clears_the_effect_but_preserves_the_unconfirmed_attempt() -> Result<()> {
    let delete = request(Delete { case: Primary });
    let report = team::evaluate(&team::Input {
        requests: vec![
            delete.clone(),
            delete.clone(),
            Request::new(Cover { through: 1 }),
            delete,
        ],
    })?;
    assert_eq!(report.findings[0].grade, Grade::Clear);
    assert_eq!(report.findings[1].grade, Grade::Hold);
    assert!(report.findings[1].detail.contains("need_coverage"));
    assert_eq!(report.findings[3].grade, Grade::Clear);
    assert!(report.findings[3].detail.contains("already_recorded"));
    assert_eq!(report.findings[4].grade, Grade::Clear);
    assert_eq!(report.grade, Grade::Hold);
    Ok(())
}
