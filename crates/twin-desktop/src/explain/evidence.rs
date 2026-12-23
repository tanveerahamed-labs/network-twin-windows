//! Read the applied reports only. Exercise names and record IDs carry no verdict.
use super::*;
use history::{Attempt::R, Event as HistoricalEvent, State as StageState};
use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

fn linked_attempts(connection: &service::ConnectionUse) -> usize {
    // Attempt labels alone are only unique inside a request.
    connection
        .bindings
        .iter()
        .filter_map(|b| b.attempt.as_ref())
        .collect::<BTreeSet<_>>()
        .len()
}

fn reuse_counts(s: &service::Report) -> (usize, usize) {
    let multiple_exchanges = s
        .backend_connections
        .iter()
        .filter(|c| c.exchanges.len() > 1)
        .count();
    let multiple_attempts = s
        .backend_connections
        .iter()
        .filter(|c| linked_attempts(c) > 1)
        .count();
    (multiple_exchanges, multiple_attempts)
}

pub(super) fn upstream(ui: &mut Ui, s: &service::Report) {
    let (exchanges, reused) = reuse_counts(s);
    ui.label(headline(
        format!(
            "Requests {}   ·   Distinct upstream connections {}",
            s.requests.len(),
            s.backend_connections.len()
        ),
        16.,
    ));
    ui.label(body(format!(
        "Connections with multiple exchange IDs {exchanges}   ·   With multiple linked attempts {reused}"
    )));
    ui.label(small("Each connection counts once, even with no linked attempt. Reuse across attempts requires at least two distinct attempts on the same connection. An exchange alone cannot identify the request."));
    if !s.unassigned_exchanges.is_empty() {
        ui.add(
            Label::new(
                small(format!(
                    "Unassigned exchange IDs   {}",
                    s.unassigned_exchanges.join(", ")
                ))
                .color(AMBER),
            )
            .wrap(),
        );
    }
    egui::CollapsingHeader::new("Connection identities and linked attempts")
        .id_salt("s2-upstream-connections")
        .show(ui, |ui| {
            ui.label(body("The key combines connection ID, generation, member, incarnation, principal and translated tuple. Older IDs already identify a generation. A conflicting peer for the same ID and generation leaves the exchange unassigned."));
            ui.label(small("For example, two linked attempts on U in one generation count as one reused connection. One attempt in each of two generations of U counts as two connections."));
            for c in &s.backend_connections {
                let p = &c.peer;
                ui.separator();
                ui.add(Label::new(headline(format!(
                    "{}   ·   Generation {}   ·   Linked attempts {}",
                    p.connection, p.generation.as_deref().unwrap_or("in ID"), linked_attempts(c)
                ), 15.)).wrap());
                ui.add(Label::new(small(format!(
                    "Member {}   ·   Incarnation {}   ·   Principal {}   ·   Tuple {}",
                    p.identity.member, p.identity.incarnation, p.identity.principal, p.translated_tuple
                ))).wrap());
                for b in &c.bindings {
                    let link = b.attempt.as_ref().map_or_else(
                        || "No linked attempt".to_owned(),
                        |a| format!("Request {}   ·   Attempt {}", a.request, a.attempt)
                    );
                    let stream = b.stream.as_deref().map_or(String::new(), |id| format!("   ·   Stream {id}"));
                    ui.add(Label::new(body(format!("Exchange {}{stream}   ·   {link}", b.exchange))).wrap());
                }
                ui.add(Label::new(small(format!("Evidence   {}", c.witnesses.join(", ")))).wrap());
            }
        });
}

fn timing_window(h: &history::Report) -> String {
    let t = &h.r.commit_timeliness;
    let deadline = t.deadline.map_or_else(
        || "Commit deadline unresolved".to_string(),
        |by| format!("Commit by {} (inclusive)", clock(by)),
    );
    let response = h.r.deadline_breach.deadline.map_or_else(
        || "Response deadline unresolved".to_owned(),
        |by| format!("Response by {}", clock(by)),
    );
    format!(
        "UTC   ·   Arrival {}   ·   {response}   ·   {deadline}   ·   Knowledge cutoff {}",
        t.start.map_or_else(|| "unresolved".to_owned(), clock),
        clock(h.cutoff)
    )
}

fn timing_reason(h: &history::Report) -> String {
    let t = &h.r.commit_timeliness;
    let commit = &h.r.commit;
    // Failure's finish is the end of closed coverage, never an effect time.
    // Only an observed commitment can supply the time of a late match.
    let late = commit
        .start
        .filter(|at| commit.state == StageState::Observed && t.deadline.is_some_and(|by| *at > by));
    match t.state {
        StageState::Observed => match t.finish {
            Some(at) => format!("A journal report places a commit for R’s intended account at {}, within the window. The event time decides timeliness, even if the report became known later.", clock(at)),
            None => "A commit for R’s intended account met the deadline. Its event time is unavailable.".into(),
        },
        StageState::Failed => match late {
            Some(at) => format!("The journal covers the full window with no matching commit. A matching commit is recorded later at {}.", clock(at)),
            None => "The journal covers the full window with no matching commit. A missed deadline alone cannot establish a later commit.".into(),
        },
        StageState::Conflict if h.conflicts.iter().any(|c| c.predicate == "r.commit_timeliness") =>
            "Reports place the same effect on opposite sides of the deadline. Timeliness remains disputed.".into(),
        StageState::Conflict => "Reports name different accounts for the same effect. Resolve the account before judging timeliness.".into(),
        StageState::Unknown if t.start.is_none() => "The arrival time and intended account are not both established. Resolve the original order first.".into(),
        StageState::Unknown if t.deadline.is_none() => "There is no single valid commit deadline for R. A response deadline cannot supply it.".into(),
        StageState::Unknown => match late {
            Some(at) => format!("A matching commit is recorded late at {}. The journal does not cover the whole window, so an earlier on-time commit remains possible.", clock(at)),
            None if h.r.account.state == StageState::Failed => "The recorded effect used another account. The journal remains open for a matching commit by the deadline.".into(),
            None => "No matching commit is established. Without journal coverage from arrival through the deadline, a missed deadline is unproven.".into(),
        },
    }
}

fn timing_evidence(h: &history::Report) -> Vec<String> {
    let ids: BTreeSet<_> = h.r.commit_timeliness.witnesses.iter().collect();
    h.witnesses
        .iter()
        .filter(|r| ids.contains(&r.id))
        .filter_map(|r| {
            let fact = match &r.event {
                HistoricalEvent::Terms {
                    attempt: R,
                    commit_by,
                    ..
                } => commit_by.map_or_else(
                    || "No commit deadline in these terms".into(),
                    |by| format!("Commit deadline {}", clock(by)),
                ),
                HistoricalEvent::Arrival {
                    attempt: R,
                    account,
                    ..
                } => format!("Arrival for {account}"),
                HistoricalEvent::Effect {
                    attempt: R,
                    effect,
                    account,
                } => format!("Effect {effect} on {account}"),
                HistoricalEvent::JournalClosed {
                    attempt: R,
                    from,
                    through,
                } => format!(
                    "Journal closed from {} through {}",
                    clock(*from),
                    clock(*through)
                ),
                _ => return None,
            };
            Some(format!(
                "{}   ·   {fact}   ·   Event {}   ·   Known {}",
                r.id,
                clock(r.at),
                clock(r.known_at)
            ))
        })
        .collect()
}

fn timing_label(h: &history::Report) -> &'static str {
    let t = &h.r.commit_timeliness;
    match t.state {
        StageState::Observed => "On time",
        StageState::Failed => "Deadline missed",
        StageState::Conflict => "Disputed",
        StageState::Unknown if t.deadline.is_none() => "Commit deadline unresolved",
        StageState::Unknown => "Timeliness unproven",
    }
}
pub(super) fn commit_timing(ui: &mut Ui, h: &history::Report) {
    let state = h.r.commit_timeliness.state;
    let color = match state {
        StageState::Observed => BRAND,
        StageState::Failed | StageState::Conflict => RED,
        StageState::Unknown => AMBER,
    };
    ui.separator();
    ui.label(headline(format!("Commit timeliness   ·   {}", timing_label(h)), 16.).color(color));
    ui.label(body(timing_window(h)));
    ui.label(body(timing_reason(h)));
    ui.label(small(
        "Exactly one commit and delivery to the client each require separate evidence.",
    ));
    let evidence = timing_evidence(h);
    if !evidence.is_empty() {
        egui::CollapsingHeader::new(format!("Timing evidence in UTC ({})", evidence.len()))
            .id_salt("s2-commit-timing")
            .default_open(evidence.len() <= 5)
            .show(ui, |ui| {
                for line in evidence {
                    ui.add(Label::new(small(line)).wrap().selectable(true));
                }
            });
    }
    ui.separator();
}
