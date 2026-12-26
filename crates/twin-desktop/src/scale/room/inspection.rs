//! Read one bounded page for the exact checkpoint displayed by this room.
//! Only the service can authorize a root, resolve evidence or issue a cursor.
use super::{Snapshot, clicked, copyable};
use crate::paint::*;
use eframe::egui::{Context, Ui};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::Duration;
use twin_scale::service;
use twin_scale::successor::{
    Action, Claim, Focus, Gap, Observation, Page, Partition, Probe, Request, Root,
};

#[derive(Default)]
pub(super) struct Inspection {
    // None means hidden. The selection never contains a continuation.
    selection: Option<Request>,
    view: View,
    // Dropping a receiver discards even a late reply. Keep one worker slot
    // until that read exits, including across collapse, refresh and navigation.
    worker: Option<JoinHandle<()>>,
}

#[derive(Default)]
enum View {
    #[default]
    Idle,
    Reading(Binding, Receiver<Result<Page, ()>>),
    Answer(Box<Answer>),
    Unavailable,
}

struct Answer {
    binding: Binding,
    page: Page,
}

struct Binding {
    name: String,
    revision: String,
    selection: Request,
    offset: usize,
    prior: Option<(String, u16)>,
}

impl Binding {
    fn matches(&self, s: &Snapshot, selection: Option<&Request>) -> bool {
        self.name == s.name && self.revision == s.revision && selection == Some(&self.selection)
    }

    fn accepts(&self, page: &Page) -> bool {
        let q = &self.selection;
        let end = self.offset + page.results.len();
        let total = usize::from(page.total);
        page.root == q.root
            && page.partition == q.partition
            && page.focus == q.focus
            && page.probe == q.probe
            && !page.root_id.is_empty()
            && end <= total
            && (total == 0 || !page.results.is_empty())
            && (end < total) == page.continuation.is_some()
            && self
                .prior
                .as_ref()
                .is_none_or(|(id, count)| *id == page.root_id && *count == page.total)
            && page.results.iter().all(|w| {
                w.current.root == page.root
                    && w.current.root_id == page.root_id
                    && w.current.source.partition == page.partition
                    && w.previous.as_ref().is_none_or(|old| {
                        q.probe == Probe::History
                            && q.root == Root::New
                            && old.root == Root::Old
                            && old.source.partition == page.partition
                    })
            })
    }
}

fn first() -> Request {
    Request {
        root: Root::Old,
        partition: Partition::Orders,
        focus: Focus::Changed,
        probe: Probe::Evidence,
        continuation: None,
    }
}

impl Inspection {
    pub(super) fn hide(&mut self) {
        self.selection = None;
        self.view = View::Idle;
    }

    fn select(&mut self, query: Request) {
        if self.selection.as_ref() != Some(&query) {
            self.hide();
            if query.continuation.is_none() {
                self.selection = Some(query);
            }
        }
    }

    pub(super) fn toggle(&mut self, ui: &mut Ui) {
        if self.selection.is_some() {
            if clicked(ui, "Hide inspection", false, true) {
                self.hide();
            }
        } else if clicked(ui, "Inspect service", false, true) {
            self.select(first());
        }
    }

    #[cfg(feature = "capture")]
    pub(super) fn capture(&mut self, ctx: &Context, s: &Snapshot, query: Request) -> bool {
        self.select(query);
        self.start(ctx, s, false)
    }

    #[cfg(feature = "capture")]
    pub(super) fn ready(&self, s: &Snapshot) -> Option<bool> {
        let selection = self.selection.as_ref();
        match &self.view {
            View::Reading(binding, _) if binding.matches(s, selection) => None,
            View::Answer(a) => Some(a.binding.matches(s, selection)),
            _ => Some(false),
        }
    }

    fn prepare(&self, s: &Snapshot, next: bool) -> Option<(Binding, Request)> {
        if s.flow == "manual" {
            return None;
        }
        let mut query = self.selection.clone()?;
        let mut binding = Binding {
            name: s.name.clone(),
            revision: s.revision.clone(),
            selection: query.clone(),
            offset: 0,
            prior: None,
        };
        if next {
            let View::Answer(a) = &self.view else {
                return None;
            };
            if !a.binding.matches(s, self.selection.as_ref()) {
                return None;
            }
            query.continuation = Some(a.page.continuation.clone()?);
            binding.offset = a.binding.offset + a.page.results.len();
            binding.prior = Some((a.page.root_id.clone(), a.page.total));
        }
        Some((binding, query))
    }

    fn busy(&self) -> bool {
        matches!(self.view, View::Reading(..))
            || self
                .worker
                .as_ref()
                .is_some_and(|handle| !handle.is_finished())
    }

    fn start(&mut self, ctx: &Context, s: &Snapshot, next: bool) -> bool {
        if self.busy() {
            return false;
        }
        let Some((binding, query)) = self.prepare(s, next) else {
            self.view = View::Idle;
            return false;
        };
        let (tx, rx) = mpsc::sync_channel(1);
        let wake = ctx.clone();
        let name = binding.name.clone();
        let revision = binding.revision.clone();
        self.view = View::Reading(binding, rx);
        let spawned = std::thread::Builder::new()
            .name("S5-local-inspection".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let result = service::inspect_at(&name, &revision, &query).map_err(|_| ());
                let _ = tx.send(result);
                wake.request_repaint();
            });
        ctx.request_repaint();
        self.worker = spawned.ok();
        if self.worker.is_none() {
            self.view = View::Unavailable;
            return false;
        }
        true
    }

    fn poll(&mut self, ctx: &Context, s: &Snapshot) {
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
        let selection = self.selection.as_ref();
        match &self.view {
            View::Reading(b, _) if !b.matches(s, selection) => self.view = View::Idle,
            View::Answer(a) if !a.binding.matches(s, selection) => self.view = View::Idle,
            _ => {}
        }
        let View::Reading(_, rx) = &self.view else {
            return;
        };
        let reply = match rx.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(()),
        };
        let View::Reading(binding, _) = std::mem::take(&mut self.view) else {
            return;
        };
        self.view = match reply {
            Ok(page) if binding.accepts(&page) => View::Answer(Box::new(Answer { binding, page })),
            _ => View::Unavailable,
        };
    }

    pub(super) fn show(&mut self, ui: &mut Ui, s: &Snapshot) {
        let Some(mut query) = self.selection.clone() else {
            return;
        };
        self.poll(ui.ctx(), s);
        card().show(ui, |ui| {
            fill(ui);
            ui.spacing_mut().item_spacing.y = 6.;
            ui.horizontal_wrapped(|ui| {
                ui.label(headline("Inspect service", 18.));
                badge(ui, "Snapshot only", BRAND, ICE);
                ui.label(small(format!(
                    "Opened revision {}    ·    Visible root {}",
                    ellipsis(&s.revision, 13), s.visible
                )));
            });
            controls(ui, &mut query);
            self.select(query);
            let available = !self.busy();
            let has_page = matches!(self.view, View::Answer(_));
            let has_next = matches!(&self.view, View::Answer(a) if a.page.continuation.is_some());
            ui.horizontal_wrapped(|ui| {
                let label = if has_page { "Restart query" } else { "Run query" };
                if clicked(ui, label, !has_next, available) {
                    self.start(ui.ctx(), s, false);
                }
                if has_next && clicked(ui, "Next page", true, available) {
                    self.start(ui.ctx(), s, true);
                }
                if let View::Answer(a) = &self.view {
                    let from = a.binding.offset;
                    let to = from + a.page.results.len();
                    if to > from {
                        ui.label(small(format!("Showing {}–{} of {}", from + 1, to, a.page.total)));
                    }
                }
            });
            match &self.view {
                View::Idle if !available => {
                    ui.label(small("Finishing the previous read. Its result has been discarded."));
                }
                View::Idle => {
                    ui.label(small("Read synthetic evidence at this revision. History on New can include Old. Heavy supports paging."));
                }
                View::Reading(..) => {
                    ui.horizontal_wrapped(|ui| {
                        ui.spinner();
                        ui.label(body("Checking access and reading the selected revision…"));
                    });
                }
                View::Unavailable => {
                    ui.label(body("No result confirmed. Access, root visibility or the revision may have changed. Refresh the session and check the selection.").color(AMBER));
                }
                View::Answer(a) => answer(ui, &a.page),
            }
        });
    }
}

fn choices<T: Copy + PartialEq>(ui: &mut Ui, label: &str, value: &mut T, options: &[(T, &str)]) {
    ui.label(caption(label));
    for &(item, name) in options {
        let response = ui.selectable_value(value, item, name);
        crate::accessibility::choice(&response, name, *value == item);
        if response.gained_focus() {
            response.scroll_to_me(None);
        }
    }
}

fn controls(ui: &mut Ui, q: &mut Request) {
    ui.horizontal_wrapped(|ui| {
        choices(
            ui,
            "ROOT",
            &mut q.root,
            &[(Root::Old, "Old"), (Root::New, "New")],
        );
        ui.add_space(14.);
        choices(
            ui,
            "SERVICE",
            &mut q.partition,
            &[
                (Partition::Orders, "Orders"),
                (Partition::Billing, "Billing"),
            ],
        );
    });
    ui.horizontal_wrapped(|ui| {
        choices(
            ui,
            "FOCUS",
            &mut q.focus,
            &[
                (Focus::Added, "Added"),
                (Focus::Withdrawn, "Withdrawn"),
                (Focus::Changed, "Changed"),
                (Focus::Unchanged, "Unchanged"),
                (Focus::Gap, "Gap"),
                (Focus::Heavy, "Heavy"),
            ],
        );
    });
    ui.horizontal_wrapped(|ui| {
        choices(
            ui,
            "PROBE",
            &mut q.probe,
            &[
                (Probe::Membership, "Membership"),
                (Probe::Evidence, "Evidence"),
                (Probe::History, "History"),
            ],
        );
    });
}

fn answer(ui: &mut Ui, page: &Page) {
    if page.results.is_empty() {
        ui.label(body(
            "No subjects returned. This alone cannot establish absence.",
        ));
    }
    for result in &page.results {
        ui.separator();
        ui.label(headline(format!("Subject {}", result.subject), 15.));
        if let Some(old) = &result.previous {
            if ui.available_width() >= 660. {
                ui.columns(2, |cols| {
                    observation(&mut cols[0], old);
                    observation(&mut cols[1], &result.current);
                });
            } else {
                observation(ui, old);
                ui.add_space(4.);
                observation(ui, &result.current);
            }
        } else {
            observation(ui, &result.current);
            if page.probe == Probe::History {
                ui.label(small("No earlier observation was returned."));
            }
        }
    }
}

fn description(o: &Observation) -> &'static str {
    match (o.present, o.row) {
        (false, None) if o.closed => "Absent in closed scope",
        (true, Some(row)) if row.gap == Gap::UnsupportedPolicy => "Present · Evidence gap",
        (true, Some(row)) => match row.claim {
            Claim::RuleAllows => "Present · Rule allows",
            Claim::RuleDenies => "Present · Rule denies",
            Claim::Unknown => "Present · Rule unknown",
        },
        _ => "Membership unconfirmed",
    }
}

fn observation(ui: &mut Ui, o: &Observation) {
    let root = match o.root {
        Root::Old => "Old",
        Root::New => "New",
    };
    ui.horizontal_wrapped(|ui| {
        badge(ui, root, BRAND, ICE);
        ui.label(headline(description(o), 14.));
    });
    if let Some(row) = o.row {
        let class = if row.heavy { "   ·   Heavy" } else { "" };
        ui.label(body(format!(
            "Route #{}   ·   Policy #{}{class}",
            row.proof.route, row.proof.policy
        )));
        if row.gap == Gap::UnsupportedPolicy {
            ui.label(body("Unsupported policy. Its effect is unknown.").color(AMBER));
        }
    }
    if let Some(evidence) = o.evidence {
        let action = match evidence.policy.action {
            Action::Permit => "permit",
            Action::Deny => "deny",
            Action::OutsideModel => "outside model",
        };
        ui.label(body(format!(
            "Source route #{} for subject {} refers to policy #{} ({action}).",
            evidence.route.id, evidence.route.subject, evidence.policy.id
        )));
    }
    copyable(
        ui,
        mono(format!(
            "Root {}   ·   Source {}",
            ellipsis(&o.root_id, 13),
            ellipsis(&o.source.sha256, 13)
        )),
    );
}

#[cfg(test)]
mod tests {
    use super::super::{Event, Room, Stage, tests::snapshot};
    use super::*;
    use eframe::egui::{CentralPanel, Pos2, RawInput, Rect, Shape, vec2};
    use twin_scale::successor;

    // Build pages from the pure fixture reader, never from a stored session.
    fn page(query: &Request) -> Page {
        successor::query(&successor::example("clean").unwrap(), query).unwrap()
    }

    fn reply(
        panel: &mut Inspection,
        s: &Snapshot,
        next: bool,
    ) -> (Request, mpsc::SyncSender<Result<Page, ()>>) {
        let (binding, query) = panel.prepare(s, next).unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        panel.view = View::Reading(binding, rx);
        (query, tx)
    }

    fn read(panel: &mut Inspection, s: &Snapshot, next: bool) {
        let (q, tx) = reply(panel, s, next);
        tx.send(Ok(page(&q))).unwrap();
        panel.poll(&Context::default(), s);
        assert!(matches!(panel.view, View::Answer(_)));
    }

    #[test]
    fn no_result_or_cursor_survives_closing_editing_or_leaving_room() {
        let ctx = Context::default();
        let mut room = Room::default();
        let s = snapshot(&room.form.name);
        room.stage = Stage::Loaded(Box::new(s.clone()));
        let heavy = Request {
            focus: Focus::Heavy,
            ..first()
        };
        room.inspection.select(heavy.clone());
        read(&mut room.inspection, &s, false);
        assert!(room.inspection.prepare(&s, true).is_some());
        for different in [
            Request {
                root: Root::New,
                ..heavy.clone()
            },
            Request {
                partition: Partition::Billing,
                ..heavy.clone()
            },
            Request {
                focus: Focus::Gap,
                ..heavy.clone()
            },
            Request {
                probe: Probe::History,
                ..heavy.clone()
            },
        ] {
            room.inspection.select(different);
            assert!(matches!(room.inspection.view, View::Idle));
            assert!(room.inspection.prepare(&s, true).is_none());
            room.inspection.select(heavy.clone());
            read(&mut room.inspection, &s, false);
        }
        let (q, tx) = reply(&mut room.inspection, &s, true);
        room.hide_inspection();
        assert!(tx.send(Ok(page(&q))).is_err());
        assert!(room.inspection.prepare(&s, false).is_none());
        room.inspection.select(heavy);
        read(&mut room.inspection, &s, false);
        room.dispatch(&ctx, Event::Switch);
        assert!(matches!(room.inspection.view, View::Idle));
        assert!(room.inspection.selection.is_none());
    }

    #[test]
    fn late_or_mismatched_answers_and_failed_reads_never_restore_old_results() {
        let ctx = Context::default();
        let mut panel = Inspection::default();
        let s = snapshot("first-room");
        panel.select(first());
        for changed in [
            snapshot("second-room"),
            Snapshot {
                revision: "f1".repeat(32),
                ..s.clone()
            },
        ] {
            read(&mut panel, &s, false);
            panel.poll(&ctx, &changed);
            assert!(matches!(panel.view, View::Idle));
            let (q, tx) = reply(&mut panel, &s, false);
            tx.send(Ok(page(&q))).unwrap();
            panel.poll(&ctx, &changed);
            assert!(matches!(panel.view, View::Idle));
        }
        let (q, tx) = reply(&mut panel, &s, false);
        tx.send(Ok(page(&Request {
            partition: Partition::Billing,
            ..q
        })))
        .unwrap();
        panel.poll(&ctx, &s);
        assert!(matches!(panel.view, View::Unavailable));
        read(&mut panel, &s, false);
        let (_, tx) = reply(&mut panel, &s, false);
        tx.send(Err(())).unwrap();
        panel.poll(&ctx, &s);
        assert!(matches!(panel.view, View::Unavailable));
        let (_, tx) = reply(&mut panel, &s, false);
        drop(tx);
        panel.poll(&ctx, &s);
        assert!(matches!(panel.view, View::Unavailable));
    }

    #[test]
    fn pagination_advances_only_the_same_opened_revision_and_restarts_at_first_page() {
        let mut panel = Inspection::default();
        let s = snapshot("review");
        panel.select(Request {
            focus: Focus::Heavy,
            ..first()
        });
        read(&mut panel, &s, false);
        let first_page = panel.prepare(&s, true).unwrap();
        assert_eq!(first_page.0.offset, 2);
        assert!(first_page.1.continuation.is_some());
        let mut advanced = s.clone();
        advanced.revision = "2a".repeat(32);
        assert!(panel.prepare(&advanced, true).is_none());
        read(&mut panel, &s, true);
        assert_eq!(panel.prepare(&s, true).unwrap().0.offset, 4);
        read(&mut panel, &s, true);
        assert!(panel.prepare(&s, true).is_none());
        let (binding, restarted) = panel.prepare(&s, false).unwrap();
        assert_eq!(binding.offset, 0);
        assert!(restarted.continuation.is_none());
    }

    fn text(shape: &Shape, out: &mut String) {
        match shape {
            Shape::Text(t) => out.push_str(t.galley.text()),
            Shape::Vec(children) => {
                for child in children {
                    text(child, out);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn manual_sessions_show_request_counts_and_cli_help_without_tutorial_controls() {
        use super::super::Verb;
        use crate::scale::tests::visible;
        let ctx = Context::default();
        configure(&ctx);
        let mut room = Room::default();
        let tutorial = snapshot(&room.form.name);
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(790., 650.));
        let render = |room: &mut Room| {
            ctx.run(
                RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        let right = ui.max_rect().right();
                        assert!(room.ui(ui).is_none());
                        assert!(ui.min_rect().right() <= right + 1.);
                    });
                },
            )
        };
        for count in [0, 1] {
            let mut manual = Snapshot {
                flow: "manual".into(),
                cursor: count,
                total: 0,
                ..tutorial.clone()
            };
            manual.steps.truncate(count);
            room.inspection.select(first());
            let (_, tx) = reply(&mut room.inspection, &tutorial, false);
            assert!(room.inspection.prepare(&manual, false).is_none());
            room.stage = Stage::Loaded(Box::new(manual));
            let output = render(&mut room);
            assert!(room.inspection.selection.is_none());
            assert!(tx.send(Err(())).is_err());
            assert!(room.prepare(Verb::Advance).is_none());
            assert!(room.prepare(Verb::Refresh).is_some());
            for label in [
                "Manual session",
                &format!("Recorded changes    {count}"),
                r".\twin.exe scale room submit --help",
                r".\twin.exe scale room query --help",
                "Refresh",
                "Change session",
            ] {
                assert!(visible(&output, label, bounds).is_some(), "{label}");
            }
            let mut printed = String::new();
            for shape in &output.shapes {
                text(&shape.shape, &mut printed);
            }
            for label in [
                "of 0 steps",
                "END OF SCENARIO",
                "NEXT ATTEMPT",
                "Advance one step",
                "Inspect service",
                "Hide inspection",
                "Run query",
            ] {
                assert!(!printed.contains(label), "{label}");
            }
        }
        for ended in [false, true] {
            let mut s = tutorial.clone();
            if ended {
                s.cursor = s.total;
            }
            room.stage = Stage::Loaded(Box::new(s));
            let output = render(&mut room);
            assert!(visible(&output, "Inspect service", bounds).is_some());
            assert_eq!(
                visible(&output, "Advance one step", bounds).is_some(),
                !ended
            );
            assert_eq!(visible(&output, "END OF SCENARIO", bounds).is_some(), ended);
        }
    }

    #[test]
    fn compact_render_distinguishes_absence_gap_history_and_never_paints_a_cursor() {
        let ctx = Context::default();
        configure(&ctx);
        let s = snapshot("inspection");
        let mut panel = Inspection::default();
        for (query, expected) in [
            (
                Request {
                    focus: Focus::Added,
                    ..first()
                },
                "Absent in closed scope",
            ),
            (
                Request {
                    focus: Focus::Gap,
                    ..first()
                },
                "Present · Evidence gap",
            ),
            (
                Request {
                    root: Root::New,
                    probe: Probe::History,
                    ..first()
                },
                "Present · Rule denies",
            ),
            (
                Request {
                    focus: Focus::Heavy,
                    ..first()
                },
                "Next page",
            ),
        ] {
            let token = page(&query).continuation;
            let history = query.probe == Probe::History;
            panel.select(query);
            read(&mut panel, &s, false);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(790., 690.))),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let edge = ui.max_rect().right();
                    panel.show(ui, &s);
                    assert!(ui.min_rect().right() <= edge + 1.);
                });
            });
            let mut printed = String::new();
            for shape in &output.shapes {
                text(&shape.shape, &mut printed);
            }
            assert!(printed.contains(expected), "{expected}");
            if history {
                assert!(printed.contains("Present · Rule allows"));
            }
            if let Some(token) = token {
                assert!(!printed.contains(&token));
            }
        }
    }
}
