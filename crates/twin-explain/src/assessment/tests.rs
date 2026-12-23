use super::*;
use crate::case::{self, Document, Study};
use Verdict::{Block, Clear, Hold};
use serde_json::json;
use std::sync::atomic::AtomicBool;

fn forecast(study: Study, name: &str, custom: bool) -> Output {
    let mut doc = Document::example(study, name).unwrap();
    if custom {
        let case::Evidence::Flow(input) = &mut doc.evidence else {
            panic!()
        };
        input.card.tenant = "local-demo".into();
        input.card.interface = "member.rx".into();
    }
    case::evaluate(&doc, Default::default(), &AtomicBool::new(false)).unwrap()
}

fn template(name: &str) -> (Output, Evidence) {
    let output = forecast(Study::Flow, name, false);
    let evidence = scoped_blank(&output).unwrap();
    (output, evidence)
}

fn event(e: &Evidence, subject: Subject, site: Site, phase: Phase, kind: Kind) -> Observation {
    let mut r = e
        .records
        .iter()
        .find(|r| {
            r.intended == subject
                && r.phase == Some(phase)
                && r.scope.as_ref().is_some_and(|s| s.site == site)
        })
        .unwrap()
        .clone();
    r.kind = kind;
    r.actual = Some(subject);
    r.linked = true;
    r.authoritative = true;
    let s = r.scope.as_mut().unwrap();
    s.observer = "sensor-1".into();
    s.coverage = Coverage::Event;
    s.lossy = Some(false);
    r
}

fn check(report: &Report, subject: Subject) -> &Check {
    report.checks.iter().find(|c| c.subject == subject).unwrap()
}

fn claim(check: &Check, predicate: Predicate, phase: Phase) -> &Claim {
    check
        .claims
        .iter()
        .find(|c| c.predicate == predicate && c.phase == phase)
        .unwrap()
}

fn reverse_replay(output: &Output, e: &Evidence) -> Report {
    let first = examine(output, e).unwrap();
    let mut reversed = e.clone();
    reversed.records.reverse();
    reversed.direct.reverse();
    let again = examine(output, &reversed).unwrap();
    assert_eq!(
        serde_json::to_vec(&first).unwrap(),
        serde_json::to_vec(&again).unwrap()
    );
    first
}

#[test]
fn default_card_retains_legacy_contract_and_detailed_binding() {
    let output = forecast(Study::Flow, "narrow", false);
    let mut e = blank(&output).unwrap();
    assert_eq!(e.records.len(), 5);
    assert!(
        e.records
            .iter()
            .all(|r| r.scope.is_none() && !r.linked && !r.authoritative && r.actual.is_none())
    );
    assert_eq!(examine(&output, &e).unwrap().agreement, Hold);
    for r in &mut e.records {
        r.linked = true;
        r.authoritative = true;
        r.actual = Some(r.intended);
        let (kind, location) = match r.intended {
            Subject::A | Subject::B => (Kind::Delivered, "warehouse.client"),
            Subject::Guest => (Kind::NamedDeny, "G"),
            Subject::X => (Kind::Discard, "only-return"),
        };
        r.kind = kind;
        r.location = location.into();
    }
    assert_eq!(reverse_replay(&output, &e).agreement, Clear);
    let full = scoped_blank(&output).unwrap();
    assert!(
        full.records
            .iter()
            .all(|r| r.scope.is_some() && r.kind == Kind::Missing)
    );
    let mut mixed = e.clone();
    mixed.records[4].location = "B.db-facing".into();
    mixed.records[4].kind = Kind::Delivered;
    let result = reverse_replay(&output, &mixed);
    assert_eq!(result.agreement, Block);
    assert_eq!(check(&result, Subject::X).observed, Block);
    e.records[1].trial = e.records[0].trial.clone();
    e.records.pop();
    let result = reverse_replay(&output, &e);
    for subject in [Subject::A, Subject::B, Subject::X] {
        assert_eq!(check(&result, subject).observed, Hold);
    }
    assert_eq!(check(&result, Subject::Guest).agreement, Clear);
}

#[test]
fn custom_card_uses_distinct_branch_terminal_interface_and_named_control_evidence() {
    let output = forecast(Study::Flow, "narrow", true);
    let mut e = blank(&output).unwrap();
    assert!(
        e.records
            .iter()
            .all(|r| r.scope.as_ref().unwrap().tenant == "local-demo"
                && r.kind == Kind::Missing
                && r.actual.is_none())
    );
    let mut guest = event(
        &e,
        Subject::Guest,
        Site::Ingress,
        Phase::Syn,
        Kind::NamedDeny,
    );
    guest.scope.as_mut().unwrap().rule = Some("G".into());
    let mut rows = vec![guest];
    for s in [Subject::A, Subject::B] {
        rows.push(event(
            &e,
            s,
            Site::Dispatch,
            Phase::Request,
            Kind::Dispatched,
        ));
        rows.push(event(&e, s, Site::Client, Phase::Response, Kind::Delivered));
    }
    for p in [Phase::SynAck, Phase::Response] {
        let arrival = event(&e, Subject::B, Site::Interface, p, Kind::Delivered);
        assert_eq!(arrival.location, "member.rx");
        rows.push(arrival);
        rows.push(event(&e, Subject::X, Site::ReturnFilter, p, Kind::Discard));
    }
    e.records = rows;
    let report = reverse_replay(&output, &e);
    assert_eq!(report.agreement, Clear);
    let b = check(&report, Subject::B);
    assert_eq!(
        claim(b, Predicate::Dispatch, Phase::Request).observed,
        Clear
    );
    assert_eq!(
        claim(b, Predicate::ClientReceipt, Phase::Response).observed,
        Clear
    );
    assert_eq!(
        claim(b, Predicate::InterfaceReceipt, Phase::Response).observed,
        Clear
    );
    assert_eq!(
        claim(b, Predicate::RequestReceipt, Phase::Request).observed,
        Hold
    );
    assert_eq!(
        claim(b, Predicate::MemberReceipt, Phase::Response).observed,
        Hold
    );
    for r in &mut e.records {
        r.scope = None;
    }
    assert_eq!(reverse_replay(&output, &e).agreement, Hold);
}

#[test]
fn allow_and_lossy_silence_cannot_prove_receipt_or_discard() {
    let (output, mut e) = template("narrow");
    let allow = event(
        &e,
        Subject::B,
        Site::ReturnFilter,
        Phase::Response,
        Kind::Allow,
    );
    let mut silence = event(
        &e,
        Subject::B,
        Site::Interface,
        Phase::Response,
        Kind::Missing,
    );
    let scope = silence.scope.as_mut().unwrap();
    scope.coverage = Coverage::Partial;
    scope.lossy = Some(true);
    e.records = vec![allow, silence];
    let report = reverse_replay(&output, &e);
    let b = check(&report, Subject::B);
    assert_eq!(b.observed, Hold);
    assert_eq!(claim(b, Predicate::Permit, Phase::Response).observed, Clear);
    assert_eq!(b.exclusions[0].reason, Exclusion::LossyCapture);
    for p in [
        Predicate::InterfaceReceipt,
        Predicate::MemberReceipt,
        Predicate::ClientReceipt,
        Predicate::Discard,
    ] {
        let c = claim(b, p, Phase::Response);
        assert_eq!(c.observed, Hold);
        assert!(c.witnesses.is_empty());
    }
    assert_eq!(
        claim(b, Predicate::ListenerReceipt, Phase::Request).observed,
        Hold
    );
}

#[test]
fn application_receipt_is_independent_of_handshake_and_filter() {
    for profile in ["baseline", "early-data"] {
        let (output, mut e) = template(profile);
        let mut observed_request = event(
            &e,
            Subject::B,
            Site::Database,
            Phase::Request,
            Kind::Delivered,
        );
        e.records = vec![event(
            &e,
            Subject::B,
            Site::ReturnFilter,
            Phase::SynAck,
            Kind::Discard,
        )];
        let report = examine(&output, &e).unwrap();
        let b = check(&report, Subject::B);
        assert_eq!(
            claim(b, Predicate::RequestReceipt, Phase::Request).observed,
            Hold
        );
        assert_eq!(claim(b, Predicate::Discard, Phase::SynAck).observed, Clear);
        // An independent trial can witness receipt even when the initial
        // trial did not complete its handshake.
        observed_request.trial = "independent-request".into();
        e.records.push(observed_request);
        let report = reverse_replay(&output, &e);
        let request = claim(
            check(&report, Subject::B),
            Predicate::RequestReceipt,
            Phase::Request,
        );
        assert_eq!(request.observed, Clear);
        assert_eq!(request.witnesses.len(), 1);
    }
}

#[test]
fn conflict_is_local_to_one_phase_and_trial_and_families_are_not_votes() {
    let (output, mut e) = template("narrow");
    let syn = event(
        &e,
        Subject::X,
        Site::ReturnFilter,
        Phase::SynAck,
        Kind::Discard,
    );
    let data = event(
        &e,
        Subject::X,
        Site::ReturnFilter,
        Phase::Response,
        Kind::Discard,
    );
    let mut conflict = event(
        &e,
        Subject::X,
        Site::Interface,
        Phase::Response,
        Kind::Delivered,
    );
    let mut copy = data.clone();
    copy.id = "other-copy".into();
    e.records = vec![syn.clone(), data, copy, conflict.clone()];
    let report = reverse_replay(&output, &e);
    let x = check(&report, Subject::X);
    assert_eq!(x.observed, Hold);
    assert_eq!(
        claim(x, Predicate::NonDelivery, Phase::SynAck).observed,
        Clear
    );
    let sample = &claim(x, Predicate::NonDelivery, Phase::Response).samples[0];
    assert!(sample.conflict);
    assert_eq!(claim(x, Predicate::Discard, Phase::Response).observed, Hold);
    assert_eq!(x.agreement, Hold);
    assert_eq!(sample.families.len(), 1);
    assert_eq!(sample.support.len(), 2);
    assert_eq!(sample.opposition.len(), 1);
    conflict.trial = "trial-2".into();
    e.records[3] = conflict;
    let report = reverse_replay(&output, &e);
    let x = check(&report, Subject::X);
    assert_eq!(x.agreement, Block);
    let phase = claim(x, Predicate::NonDelivery, Phase::Response);
    assert!(phase.samples.iter().all(|s| !s.conflict));
    assert_eq!(phase.samples.len(), 2);
}

#[test]
fn an_independent_failed_trial_does_not_hide_a_disagreement_on_another() {
    let (output, mut e) = template("baseline");
    let drop = event(
        &e,
        Subject::B,
        Site::ReturnFilter,
        Phase::SynAck,
        Kind::Discard,
    );
    let mut arrival = event(
        &e,
        Subject::B,
        Site::Client,
        Phase::Response,
        Kind::Delivered,
    );
    arrival.trial = "different".into();
    e.records = vec![drop, arrival];
    let report = reverse_replay(&output, &e);
    let b = check(&report, Subject::B);
    assert_eq!(b.predicted, Block);
    assert_eq!(b.agreement, Block);
    assert!(
        claim(b, Predicate::Completion, Phase::Response)
            .samples
            .iter()
            .all(|s| !s.conflict)
    );
}

#[test]
fn event_scope_cannot_be_replaced_with_an_adjacent_boundary() {
    let (output, mut e) = template("broad");
    let good = event(
        &e,
        Subject::X,
        Site::Interface,
        Phase::SynAck,
        Kind::Delivered,
    );
    let cases: &[fn(&mut Observation)] = &[
        |r| r.model_revision = None,
        |r| r.at -= 1,
        |r| r.origin = "model".into(),
        |r| r.linked = false,
        |r| r.actual = Some(Subject::B),
        |r| r.authoritative = false,
        |r| r.realm = "Z".into(),
        |r| r.phase = Some(Phase::Ack),
        |r| r.location = "other".into(),
        |r| r.scope.as_mut().unwrap().tenant = "elsewhere".into(),
        |r| r.scope.as_mut().unwrap().port_direction = PortDirection::Egress,
        |r| r.scope.as_mut().unwrap().actor = "other".into(),
        |r| r.scope.as_mut().unwrap().target = "other".into(),
        |r| r.scope.as_mut().unwrap().direction = Direction::Forward,
        |r| r.scope.as_mut().unwrap().leg = Leg::Database,
        |r| r.scope.as_mut().unwrap().header.dport += 1,
        |r| r.scope.as_mut().unwrap().coverage = Coverage::Unknown,
    ];
    for (i, alter) in cases.iter().enumerate() {
        let mut bad = good.clone();
        alter(&mut bad);
        e.records = vec![bad];
        let report = examine(&output, &e).unwrap();
        let x = check(&report, Subject::X);
        assert!(x.witnesses.is_empty(), "edit {i}");
        assert_eq!(x.exclusions.len(), 1);
    }
    e.records = vec![good.clone()];
    e.records[0].known_at = e.cutoff + 1;
    let report = examine(&output, &e).unwrap();
    assert!(check(&report, Subject::X).records.is_empty());
}

#[test]
fn immutable_forecast_and_strict_admission() {
    let (mut output, mut e) = template("narrow");
    let mut raw = serde_json::to_value(&e).unwrap();
    raw["records"][0]["scope"]["header"]["expected"] = json!("clear");
    assert!(crate::receive(&serde_json::to_vec(&raw).unwrap(), true).is_err());
    e.records.truncate(1);
    let one = e.records[0].clone();
    e.records.push(one.clone());
    assert!(examine(&output, &e).is_err());
    e.records.pop();
    e.records[0].known_at = one.at - 1;
    assert!(examine(&output, &e).is_err());
    e.records[0] = one;
    e.records[0].scope.as_mut().unwrap().forecast = "0".repeat(64);
    assert!(examine(&output, &e).is_err());
    e.records.clear();
    output.complete = false;
    assert!(blank(&output).is_err());
    assert!(examine(&output, &e).is_err());
    output.complete = true;
    if let Answer::Flow(m) = &mut output.analysis {
        m.at -= 1;
    }
    assert!(examine(&output, &e).is_err());
}

fn pair() -> (Output, Evidence) {
    direct_trial("baseline", 2)
}
fn direct_trial(name: &str, expected: usize) -> (Output, Evidence) {
    let output = forecast(Study::Direct, name, false);
    let mut e = blank(&output).unwrap();
    assert_eq!(e.direct.len(), expected);
    assert!(e.records.is_empty());
    assert_eq!(examine(&output, &e).unwrap().agreement, Hold);
    for r in &mut e.direct {
        assert!(r.actual.is_none() && r.actual_object.is_none() && !r.authoritative && !r.linked);
        r.actual = Some(r.intended.clone());
        r.actual_object = Some(r.intended_object.clone());
        r.linked = true;
        r.authoritative = true;
        r.coverage = Coverage::Event;
        r.lossy = Some(false);
        r.kind = Kind::Delivered;
        r.family = r.id.clone();
    }
    (output, e)
}

#[test]
fn direct_receipts_require_one_generation_and_trial() {
    let (output, mut e) = pair();
    let good = reverse_replay(&output, &e);
    assert_eq!(good.agreement, Clear);
    assert_eq!(good.direct[0].direction, Direction::Forward);
    assert_eq!(good.direct[1].direction, Direction::Reverse);
    let reverse = e.direct[1].clone();
    let cases: &[fn(&mut DirectObservation)] = &[
        |r| r.generation += 1,
        |r| r.session = "unknown".into(),
        |r| r.at -= 1,
        |r| r.realm = "unknown".into(),
        |r| r.actual_object = None,
        |r| r.authoritative = false,
        |r| r.header.dport ^= 1,
        |r| r.model_revision = "other".into(),
        |r| r.phase = Phase::Ack,
        |r| r.location = "unknown".into(),
        |r| r.coverage = Coverage::Partial,
        |r| r.kind = Kind::Allow,
    ];
    for (i, alter) in cases.iter().enumerate() {
        e.direct[1] = reverse.clone();
        alter(&mut e.direct[1]);
        let report = reverse_replay(&output, &e);
        assert_eq!(report.direct[0].agreement, Clear, "edit {i}");
        assert_eq!(report.direct[1].observed, Hold, "edit {i}");
        assert_eq!(report.agreement, Hold, "edit {i}");
    }
    e.direct[1] = reverse;
    e.direct[1].trial = "other".into();
    let report = reverse_replay(&output, &e);
    assert!(report.direct.iter().all(|c| c.agreement == Clear));
    assert_eq!(report.agreement, Hold);
}

#[test]
fn direct_tuple_arrival_does_not_establish_a_different_incarnation() {
    let (output, mut e) = pair();
    let mut replacement = e.direct[0].clone();
    replacement.id = "replacement-report".into();
    replacement.actual = Some("other-incarnation".into());
    e.direct.push(replacement);
    let report = reverse_replay(&output, &e);
    let f = &report.direct[0];
    assert_eq!(f.traversal, Clear);
    assert_eq!(f.identity, Hold);
    assert!(f.samples[0].conflict);
    assert_eq!(report.direct[1].agreement, Clear);
    e.direct.remove(0);
    let report = reverse_replay(&output, &e);
    let f = &report.direct[0];
    assert_eq!(f.traversal, Clear);
    assert_eq!(f.identity, Block);
    assert_eq!(f.terminal_agreement, Block);
    assert_eq!(report.agreement, Block);
}
#[test]
fn a_handshake_does_not_witness_later_application_phases() {
    let (output, mut e) = direct_trial("exchange", 5);
    let report = reverse_replay(&output, &e);
    assert_eq!(report.agreement, Clear);
    assert!(
        report
            .direct
            .iter()
            .all(|c| c.witnesses.len() == 1 && c.exclusions.is_empty())
    );
    e.direct.truncate(2);
    let report = reverse_replay(&output, &e);
    assert_eq!(report.agreement, Hold);
    assert!(report.direct[..2].iter().all(|c| c.agreement == Clear));
    assert!(
        report.direct[2..]
            .iter()
            .all(|c| c.observed == Hold && c.witnesses.is_empty())
    );
}

#[test]
fn a_failed_sample_does_not_decide_an_unknown_retry() {
    let (output, mut e) = template("retry-uncertain");
    let sample = event(
        &e,
        Subject::B,
        Site::ReturnFilter,
        Phase::SynAck,
        Kind::Discard,
    );
    let mut unrelated = sample.clone();
    unrelated.id = "later-generation".into();
    unrelated.scope.as_mut().unwrap().generation = Some(55);
    e.records = vec![sample, unrelated];
    let report = reverse_replay(&output, &e);
    let b = check(&report, Subject::B);
    assert_eq!(b.observed, Hold);
    assert_eq!(claim(b, Predicate::Discard, Phase::SynAck).observed, Clear);
    assert_eq!(b.exclusions[0].reason, Exclusion::WrongGeneration);
}

#[test]
fn contradictory_terminal_reports_preserve_other_trials_and_listener_receipt() {
    let (output, mut e) = template("baseline");
    e.records = vec![
        event(
            &e,
            Subject::B,
            Site::ReturnFilter,
            Phase::SynAck,
            Kind::Discard,
        ),
        event(
            &e,
            Subject::B,
            Site::Client,
            Phase::Response,
            Kind::Delivered,
        ),
        event(
            &e,
            Subject::B,
            Site::Listener,
            Phase::Request,
            Kind::Delivered,
        ),
        event(
            &e,
            Subject::A,
            Site::Client,
            Phase::Response,
            Kind::Delivered,
        ),
    ];
    let report = reverse_replay(&output, &e);
    let b = check(&report, Subject::B);
    assert_eq!(b.observed, Hold);
    assert_eq!(b.agreement, Hold);
    assert_eq!(
        claim(b, Predicate::ListenerReceipt, Phase::Request).observed,
        Clear
    );
    assert_eq!(
        claim(b, Predicate::ClientReceipt, Phase::Response).observed,
        Hold
    );
    assert_eq!(check(&report, Subject::A).agreement, Clear);
}
#[test]
fn named_requirement_cannot_borrow_another_permits_identity() {
    let (output, mut e) = template("named-winner");
    let allowed = event(
        &e,
        Subject::B,
        Site::ReturnFilter,
        Phase::SynAck,
        Kind::Allow,
    );
    let receipt = event(
        &e,
        Subject::B,
        Site::Client,
        Phase::Response,
        Kind::Delivered,
    );
    e.records = vec![allowed, receipt];
    let report = reverse_replay(&output, &e);
    let b = check(&report, Subject::B);
    assert_eq!(b.observed, Clear);
    assert_eq!(b.enforcement[0].observed, Hold);
    assert_eq!(b.agreement, Hold);
    e.records[0].scope.as_mut().unwrap().rule = Some("different-rule".into());
    let report = reverse_replay(&output, &e);
    let b = check(&report, Subject::B);
    assert_eq!(b.observed, Clear);
    assert_eq!(b.enforcement[0].observed, Block);
    assert_eq!(b.agreement, Block);
}

#[test]
fn fresh_single_path_cannot_both_deny_and_deliver_the_same_packet() {
    for kind in [Kind::Deny, Kind::NamedDeny, Kind::Discard] {
        let (output, mut e) = template("baseline");
        let mut stop = event(&e, Subject::B, Site::ReturnFilter, Phase::SynAck, kind);
        if kind == Kind::NamedDeny {
            stop.scope.as_mut().unwrap().rule = Some("H-D".into());
        }
        e.records = vec![
            stop,
            event(&e, Subject::B, Site::Member, Phase::SynAck, Kind::Delivered),
            event(
                &e,
                Subject::B,
                Site::Listener,
                Phase::Request,
                Kind::Delivered,
            ),
        ];
        let report = reverse_replay(&output, &e);
        let b = check(&report, Subject::B);
        let denied = if kind == Kind::Discard {
            Predicate::Discard
        } else {
            Predicate::Permit
        };
        for p in [denied, Predicate::MemberReceipt] {
            let c = claim(b, p, Phase::SynAck);
            assert_eq!(c.observed, Hold, "{kind:?} {p:?}");
            assert!(c.samples[0].conflict);
            assert_eq!(c.samples[0].incompatible.len(), 2);
            assert!(c.samples[0].rule_agreement.is_none_or(|v| v == Hold));
        }
        assert_eq!(
            claim(b, Predicate::ListenerReceipt, Phase::Request).observed,
            Clear
        );
        assert_eq!(b.agreement, Hold);
    }
}

#[test]
fn a_stopped_handshake_cannot_confirm_a_later_fresh_phase() {
    let (output, mut e) = template("baseline");
    let rows = e.clone();
    for (site, phase, kind, dependent) in [
        (
            Site::Database,
            Phase::Request,
            Kind::Delivered,
            Predicate::RequestReceipt,
        ),
        (
            Site::ReturnFilter,
            Phase::Response,
            Kind::Discard,
            Predicate::Discard,
        ),
        (
            Site::ReturnFilter,
            Phase::Response,
            Kind::Allow,
            Predicate::Permit,
        ),
        (
            Site::Backend,
            Phase::Response,
            Kind::Delivered,
            Predicate::BackendReceipt,
        ),
    ] {
        e.records = vec![
            event(
                &rows,
                Subject::B,
                Site::ReturnFilter,
                Phase::SynAck,
                Kind::Discard,
            ),
            event(&rows, Subject::B, site, phase, kind),
            event(
                &rows,
                Subject::B,
                Site::Dispatch,
                Phase::Request,
                Kind::Dispatched,
            ),
        ];
        let report = reverse_replay(&output, &e);
        let b = check(&report, Subject::B);
        assert_eq!(b.observed, Hold, "{site:?} {kind:?}");
        assert_eq!(b.agreement, Hold);
        assert_eq!(claim(b, Predicate::Discard, Phase::SynAck).observed, Hold);
        assert_eq!(claim(b, dependent, phase).observed, Hold);
        assert_eq!(
            claim(b, Predicate::Dispatch, Phase::Request).observed,
            Clear
        );
    }
}

#[test]
fn wrong_execution_cannot_poison_another_branch_trial() {
    let (output, mut e) = template("narrow");
    let a = event(
        &e,
        Subject::A,
        Site::Client,
        Phase::Response,
        Kind::Delivered,
    );
    let mut b = event(&e, Subject::B, Site::Member, Phase::SynAck, Kind::Delivered);
    b.trial = a.trial.clone();
    type Mutation = fn(&mut Scope);
    let cases: &[(Mutation, Exclusion)] = &[
        (
            |s| s.session = Some("unrelated".into()),
            Exclusion::WrongSession,
        ),
        (|s| s.generation = Some(77), Exclusion::WrongGeneration),
        (|s| s.header.sport += 1, Exclusion::WrongHeader),
        (|s| s.actor = "unrelated".into(), Exclusion::WrongActor),
        (
            |s| s.port_direction = PortDirection::Egress,
            Exclusion::WrongDirection,
        ),
    ];
    for (mutate, reason) in cases {
        let mut foreign = b.clone();
        mutate(foreign.scope.as_mut().unwrap());
        e.records = vec![foreign, a.clone()];
        let report = reverse_replay(&output, &e);
        assert_eq!(check(&report, Subject::A).agreement, Clear, "{reason:?}");
        assert_eq!(check(&report, Subject::B).exclusions[0].reason, *reason);
    }
    e.records = vec![a, b];
    let report = reverse_replay(&output, &e);
    assert_eq!(check(&report, Subject::A).agreement, Hold);
    assert_eq!(check(&report, Subject::B).agreement, Hold);
}

#[test]
fn ingress_denial_conflicts_with_dependent_dispatch_and_receipt() {
    for subject in [Subject::A, Subject::B] {
        let (output, mut e) = template("narrow");
        e.records = vec![
            event(&e, subject, Site::Ingress, Phase::Request, Kind::Deny),
            event(&e, subject, Site::Ingress, Phase::Syn, Kind::Allow),
            event(&e, subject, Site::Listener, Phase::Request, Kind::Delivered),
            event(
                &e,
                subject,
                Site::Dispatch,
                Phase::Request,
                Kind::Dispatched,
            ),
        ];
        let report = reverse_replay(&output, &e);
        let c = check(&report, subject);
        for p in [
            Predicate::Permit,
            Predicate::ListenerReceipt,
            Predicate::Dispatch,
        ] {
            assert!(claim(c, p, Phase::Request).samples[0].conflict);
        }
        assert_eq!(claim(c, Predicate::Permit, Phase::Syn).observed, Clear);
    }
}

#[test]
fn early_request_is_not_an_impossible_later_receipt() {
    let (output, mut e) = template("early-data");
    e.records = vec![
        event(
            &e,
            Subject::B,
            Site::ReturnFilter,
            Phase::SynAck,
            Kind::Discard,
        ),
        event(
            &e,
            Subject::B,
            Site::Database,
            Phase::Request,
            Kind::Delivered,
        ),
    ];
    let report = reverse_replay(&output, &e);
    let b = check(&report, Subject::B);
    assert_eq!(
        claim(b, Predicate::RequestReceipt, Phase::Request).observed,
        Clear
    );
    assert_eq!(claim(b, Predicate::Discard, Phase::SynAck).observed, Clear);
    assert_eq!(b.observed, Block);
}

#[test]
fn a_sampled_loss_does_not_resolve_an_alternate_or_retry() {
    for alternate in [true, false] {
        let mut doc = Document::example(Study::Flow, "retry-uncertain").unwrap();
        let case::Evidence::Flow(input) = &mut doc.evidence else {
            panic!()
        };
        if alternate {
            let t = input.card.b.transport.as_mut().unwrap();
            t.retry = flow::Presence::Absent;
            t.alternate_path = flow::Presence::Known;
        }
        let output = case::evaluate(&doc, Default::default(), &AtomicBool::new(false)).unwrap();
        let mut e = scoped_blank(&output).unwrap();
        let drop = event(
            &e,
            Subject::B,
            Site::ReturnFilter,
            Phase::SynAck,
            Kind::Discard,
        );
        let receipt = event(&e, Subject::B, Site::Member, Phase::SynAck, Kind::Delivered);
        e.records = vec![drop];
        let report = examine(&output, &e).unwrap();
        let b = check(&report, Subject::B);
        assert_eq!(
            claim(b, Predicate::MemberReceipt, Phase::SynAck).observed,
            Hold
        );
        assert_eq!(b.observed, Hold);
        e.records.push(receipt);
        let report = reverse_replay(&output, &e);
        let b = check(&report, Subject::B);
        assert_eq!(claim(b, Predicate::Discard, Phase::SynAck).observed, Clear);
        assert_eq!(
            claim(b, Predicate::MemberReceipt, Phase::SynAck).observed,
            Clear
        );
        assert_eq!(b.observed, Hold);
    }
}

#[test]
fn one_fragment_loss_does_not_establish_failed_reassembly() {
    for profile in ["recovered-b", "lost-b", "large-b", "unknown-recovery"] {
        let (output, mut e) = template(profile);
        let response = event(
            &e,
            Subject::B,
            Site::ReturnFilter,
            Phase::Response,
            Kind::Discard,
        );
        let later = event(
            &e,
            Subject::B,
            Site::Client,
            Phase::Response,
            Kind::Delivered,
        );
        let handshake = event(
            &e,
            Subject::B,
            Site::ReturnFilter,
            Phase::SynAck,
            Kind::Discard,
        );
        e.records = vec![response];
        let report = examine(&output, &e).unwrap();
        let b = check(&report, Subject::B);
        assert_eq!(
            claim(b, Predicate::Discard, Phase::Response).observed,
            Clear
        );
        assert_eq!(
            claim(b, Predicate::MemberReceipt, Phase::Response).observed,
            Hold
        );
        assert_eq!(b.observed, Hold);
        e.records.push(later);
        let report = reverse_replay(&output, &e);
        let b = check(&report, Subject::B);
        assert_eq!(
            claim(b, Predicate::Discard, Phase::Response).observed,
            Clear
        );
        assert_eq!(b.observed, Clear);
        e.records = vec![handshake];
        let report = examine(&output, &e).unwrap();
        assert_eq!(check(&report, Subject::B).observed, Block);
    }
}

#[test]
fn observer_cannot_reuse_an_original_forecast_source() {
    let (output, mut direct) = pair();
    let Answer::Direct(model) = &output.analysis else {
        panic!()
    };
    let source = &model
        .records
        .forward
        .terminal
        .endpoint
        .as_ref()
        .unwrap()
        .evidence
        .source;
    let original = direct.direct[0].clone();
    for field in 0..3 {
        direct.direct[0] = original.clone();
        let r = &mut direct.direct[0];
        match field {
            0 => r.id.clone_from(source),
            1 => r.observer.clone_from(source),
            _ => r.family.clone_from(source),
        }
        let report = reverse_replay(&output, &direct);
        assert_eq!(report.direct[0].observed, Hold);
        assert_eq!(
            report.direct[0].exclusions[0].reason,
            Exclusion::NotIndependent
        );
        assert_eq!(report.direct[1].observed, Clear);
    }
    let (output, mut e) = template("recovered-b");
    let Answer::Flow(m) = &output.analysis else {
        panic!()
    };
    let mut response = event(
        &e,
        Subject::B,
        Site::Client,
        Phase::Response,
        Kind::Delivered,
    );
    response
        .id
        .clone_from(&m.card.b.response.as_ref().unwrap().witness);
    e.records = vec![response];
    let report = reverse_replay(&output, &e);
    let check = check(&report, Subject::B);
    assert_eq!(check.observed, Hold);
    assert_eq!(check.exclusions[0].reason, Exclusion::NotIndependent);
}

#[test]
fn past_guest_control_and_same_trial_deny_cannot_corroborate_each_other() {
    let (output, mut e) = template("narrow");
    let mut past = blank(&output)
        .unwrap()
        .records
        .into_iter()
        .find(|r| r.intended == Subject::Guest)
        .unwrap();
    past.actual = Some(Subject::Guest);
    past.linked = true;
    past.authoritative = true;
    past.kind = Kind::Delivered;
    past.location = "past-G".into();
    let denial = event(&e, Subject::Guest, Site::Ingress, Phase::Syn, Kind::Deny);
    e.records = vec![past, denial];
    let report = reverse_replay(&output, &e);
    let g = check(&report, Subject::Guest);
    assert_eq!(g.agreement, Hold);
    assert_eq!(g.observed, Hold);
    assert_eq!(
        claim(g, Predicate::NamedDeny, Phase::Syn).samples[0]
            .incompatible
            .len(),
        2
    );
}

#[test]
fn wrong_actual_branch_is_never_an_intended_receipt() {
    let (output, mut e) = template("narrow");
    let mut wrong = event(
        &e,
        Subject::A,
        Site::Client,
        Phase::Response,
        Kind::Delivered,
    );
    wrong.intended = Subject::B;
    let mut b = event(
        &e,
        Subject::B,
        Site::Client,
        Phase::Response,
        Kind::Delivered,
    );
    b.trial = wrong.trial.clone();
    e.records = vec![wrong];
    let report = examine(&output, &e).unwrap();
    assert_eq!(check(&report, Subject::A).observed, Hold);
    assert_eq!(
        check(&report, Subject::B).exclusions[0].reason,
        Exclusion::WrongSubject
    );
    assert_eq!(check(&report, Subject::B).observed, Hold);
    e.records.push(b);
    let report = reverse_replay(&output, &e);
    let disputed = check(&report, Subject::B);
    assert_eq!(disputed.observed, Hold);
    assert!(
        disputed
            .exclusions
            .iter()
            .any(|x| x.reason == Exclusion::AmbiguousTrial)
    );
    e.records[0].scope.as_mut().unwrap().generation = Some(55);
    let report = reverse_replay(&output, &e);
    assert_eq!(check(&report, Subject::B).observed, Clear);
}
