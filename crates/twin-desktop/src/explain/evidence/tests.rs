use super::*;

fn service_case(name: &str) -> service::Report {
    service::evaluate(&service::example(name).unwrap()).unwrap()
}

#[test]
fn one_connection_can_have_two_exchanges_without_two_linked_attempts() {
    let shared = service_case("shared");
    let missing = service_case("missing");
    let single = service_case("cache");
    for r in [&shared, &missing, &single] {
        assert_eq!(r.backend_connections.len(), 1);
    }
    assert_eq!(reuse_counts(&shared), (1, 1));
    assert_eq!(reuse_counts(&missing), (1, 0));
    assert_eq!(missing.unassigned_exchanges, ["X7"]);
    assert_eq!(linked_attempts(&missing.backend_connections[0]), 1);
    assert_eq!(reuse_counts(&single), (0, 0));
    let mut unlinked = service::example("shared").unwrap();
    unlinked
        .events
        .retain(|e| !matches!(e.fact, service::Fact::Bridge { .. }));
    let unlinked = service::evaluate(&unlinked).unwrap();
    assert_eq!(unlinked.backend_connections.len(), 1);
    assert_eq!(linked_attempts(&unlinked.backend_connections[0]), 0);
    assert_eq!(reuse_counts(&unlinked), (1, 0));
}

#[test]
fn generation_and_full_attempt_bindings_survive_repeated_display_names() {
    let generations = service_case("stream-reused");
    let peers = &generations.backend_connections;
    assert_eq!(peers.len(), 2);
    assert_eq!(peers[0].peer.connection, peers[1].peer.connection);
    assert_ne!(peers[0].peer.generation, peers[1].peer.generation);
    assert_eq!(reuse_counts(&generations), (0, 0));

    let mut copies = service_case("copies");
    let c = &mut copies.backend_connections[0];
    assert_eq!(linked_attempts(c), 2);
    for b in &mut c.bindings {
        b.attempt.as_mut().unwrap().attempt = "same-label".into();
    }
    c.bindings.push(c.bindings[0].clone());
    assert_eq!(linked_attempts(c), 2);
    let retry = service_case("retry");
    assert_eq!(linked_attempts(&retry.backend_connections[0]), 3);
    assert_eq!(reuse_counts(&retry), (1, 1));
}

fn journal_case(at: u32, closed: bool) -> history::Input {
    let mut input = history::example("later").unwrap();
    let event = input
        .records
        .iter_mut()
        .find(|r| matches!(r.event, HistoricalEvent::Effect { attempt: R, .. }))
        .unwrap();
    event.at = at;
    event.id = "arbitrary-label".into();
    if closed {
        let mut end = event.clone();
        end.id = "end".into();
        end.at = input.cutoff;
        end.event = HistoricalEvent::JournalClosed {
            attempt: R,
            from: 36600,
            through: 36605,
        };
        input.records.push(end);
    }
    input
}

#[test]
fn an_on_time_effect_can_be_known_later_and_disappears_before_its_cutoff() {
    let mut input = journal_case(36601, false);
    let h = history::evaluate(&input).unwrap();
    assert_eq!(h.r.commit_timeliness.state, StageState::Observed);
    assert!(timing_window(&h).contains("Arrival 10:10:00"));
    assert!(timing_window(&h).contains("Commit by 10:10:05 (inclusive)"));
    assert!(timing_window(&h).contains("Knowledge cutoff 10:15:00"));
    assert!(timing_reason(&h).contains("10:10:01, within the window"));
    let evidence = timing_evidence(&h).join("\n");
    assert!(evidence.contains("arbitrary-label"));
    assert!(evidence.contains("Event 10:10:01   ·   Known 10:15:00"));
    assert!(!evidence.contains("s-effect"));
    assert_eq!(h.r.exactly_once.state, StageState::Unknown);
    input.cutoff -= 1;
    let earlier = history::evaluate(&input).unwrap();
    assert_eq!(earlier.r.commit_timeliness.state, StageState::Unknown);
    assert!(
        !timing_evidence(&earlier)
            .join("\n")
            .contains("arbitrary-label")
    );
    assert!(timing_reason(&earlier).contains("missed deadline is unproven"));
}

#[test]
fn a_late_commit_only_proves_a_missed_deadline_with_closed_coverage() {
    let open = history::evaluate(&journal_case(36606, false)).unwrap();
    assert_eq!(open.r.commit_timeliness.state, StageState::Unknown);
    assert!(timing_reason(&open).contains("late at 10:10:06"));
    assert!(timing_reason(&open).contains("earlier on-time commit remains possible"));

    let mut input = journal_case(36606, true);
    let closed = history::evaluate(&input).unwrap();
    assert_eq!(closed.r.commit_timeliness.state, StageState::Failed);
    assert_eq!(closed.r.commit_timeliness.finish, Some(36605));
    assert!(timing_reason(&closed).contains("later at 10:10:06"));
    assert!(
        timing_evidence(&closed)
            .join("\n")
            .contains("closed from 10:10:00 through 10:10:05")
    );
    input.records.retain(|r| r.id != "arbitrary-label");
    let missing = history::evaluate(&input).unwrap();
    assert_eq!(missing.r.commit_timeliness.state, StageState::Failed);
    assert!(timing_reason(&missing).contains("no matching commit"));
    assert!(!timing_reason(&missing).contains("later at"));
}

#[test]
fn deadline_is_inclusive_and_conflicting_times_do_not_decide_it() {
    let mut input = journal_case(36605, true);
    let edge = history::evaluate(&input).unwrap();
    assert!(timing_reason(&edge).contains("10:10:05, within the window"));
    let mut other = input
        .records
        .iter()
        .find(|r| r.id == "arbitrary-label")
        .unwrap()
        .clone();
    other.id = "also-on-time".into();
    other.at += 1;
    input.records.push(other);
    let disputed = history::evaluate(&input).unwrap();
    assert_eq!(disputed.r.commit_timeliness.state, StageState::Conflict);
    assert!(timing_reason(&disputed).contains("opposite sides"));
    let evidence = timing_evidence(&disputed).join("\n");
    assert!(evidence.contains("Event 10:10:05"));
    assert!(evidence.contains("Event 10:10:06"));
}

#[test]
fn conflicting_accounts_do_not_imply_a_disputed_clock() {
    let mut input = journal_case(36601, true);
    let mut other = input
        .records
        .iter()
        .find(|r| r.id == "arbitrary-label")
        .unwrap()
        .clone();
    other.id = "different-account".into();
    if let HistoricalEvent::Effect { account, .. } = &mut other.event {
        *account = "other".into();
    }
    input.records.push(other);
    let disputed = history::evaluate(&input).unwrap();
    assert_eq!(disputed.r.commit_timeliness.state, StageState::Conflict);
    assert!(timing_reason(&disputed).contains("different accounts"));
    assert!(!timing_reason(&disputed).contains("opposite sides"));
}

#[test]
fn response_deadline_and_wrong_account_cannot_fill_commit_evidence() {
    let mut input = history::example("wrong-account").unwrap();
    let wrong = history::evaluate(&input).unwrap();
    assert!(timing_reason(&wrong).contains("another account"));
    for r in &mut input.records {
        if let HistoricalEvent::Terms { commit_by, .. } = &mut r.event {
            *commit_by = None;
        }
    }
    let no_deadline = history::evaluate(&input).unwrap();
    assert!(timing_window(&no_deadline).contains("Commit deadline unresolved"));
    assert!(timing_reason(&no_deadline).contains("no single valid commit deadline"));
}

#[test]
fn the_headline_answers_commit_time_and_the_preset_names_the_response_deadline() {
    for (at, closed, expected) in [
        (36601, true, "On time"),
        (36605, true, "On time"),
        (36606, true, "Deadline missed"),
        (36606, false, "Timeliness unproven"),
    ] {
        let h = history::evaluate(&journal_case(at, closed)).unwrap();
        assert_eq!(timing_label(&h), expected);
    }
    let mut input = history::example("no-deadline").unwrap();
    let h = history::evaluate(&input).unwrap();
    assert_eq!(h.r.commit_timeliness.deadline, Some(36605));
    assert_eq!(timing_label(&h), "Timeliness unproven");
    assert!(timing_window(&h).contains("Response deadline unresolved"));
    assert!(timing_window(&h).contains("Commit by 10:10:05"));
    assert_eq!(super::super::choice("no-deadline"), "No response deadline");
    for r in &mut input.records {
        if let HistoricalEvent::Terms {
            commit_by,
            response_by,
            ..
        } = &mut r.event
        {
            *response_by = Some(36605);
            *commit_by = None;
        }
    }
    let h = history::evaluate(&input).unwrap();
    assert_eq!(timing_label(&h), "Commit deadline unresolved");
    assert!(timing_window(&h).contains("Response by 10:10:05"));
}
