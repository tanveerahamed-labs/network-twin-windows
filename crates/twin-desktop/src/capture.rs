//! QA-only native exercise driver. Omitted in ordinary builds.
use super::*;
pub(super) struct Capture {
    pub(super) case: Option<u16>,
    pub(super) visible: Option<String>,
    launched: std::time::Instant,
    send_start: Option<std::time::Instant>,
    last: Option<(std::time::Instant, String)>,
    warm: Option<std::fs::File>,
    index: usize,
    frames: u32,
    step: u8,
    expected: String,
}
impl Capture {
    pub(super) fn new() -> Self {
        let case = std::env::var("S1_CAPTURE_CASE")
            .ok()
            .and_then(|v| v.parse().ok());
        Self {
            case,
            launched: std::time::Instant::now(),
            send_start: None,
            visible: None,
            last: None,
            warm: None,
            index: 0,
            frames: 0,
            step: 0,
            expected: String::new(),
        }
    }
}
impl App {
    pub(super) fn during_load(&mut self) {
        if self.capture.case.is_some()
            && self.capture.step == 1
            && self
                .capture
                .send_start
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(3))
            && std::env::var("S1_CAPTURE_VIEW").as_deref() == Ok("cancelworker")
            && let Some(work) = &self.work
        {
            self.capture.send_start = Some(std::time::Instant::now());
            self.capture.step = 2;
            work.cancel.store(true, Ordering::Release);
        }
    }
    pub(super) fn capture_step(&mut self, ctx: &Context) -> Option<Job> {
        self.capture.case?;
        let dir = std::env::current_dir().expect("capture folder");
        assert!(
            dir.starts_with(r"C:\NetworkTwin\Private\S1\validation")
                && dir.parent().is_some_and(
                    |p| p == std::path::Path::new(r"C:\NetworkTwin\Private\S1\validation")
                )
        );
        let view = std::env::var("S1_CAPTURE_VIEW").unwrap_or_default();
        let db = dir.join("qa.sqlite3");
        let out = dir.join("limited");
        let d = self.applied.clone().expect("applied training view");
        if view == "field" {
            return self.field_trial(ctx, &d, dir);
        }
        let step = self.capture.step;
        if step == 0 {
            self.capture.step = 1;
            match view.as_str() {
                "cancelworker" => {
                    self.capture.send_start = Some(std::time::Instant::now());
                    return Some(Job::Folder(
                        PathBuf::from(r"C:\NetworkTwin\Private\S1\R2\review\f25-expected\corpus"),
                        Mode::Card(exercise::F25),
                    ));
                }
                "notes" => {
                    self.page = Page::History;
                    self.notes.actor = "Exercise analyst".into();
                    self.notes.next_owner = "Service team".into();
                    self.notes.question = "Which backend served E1?".into();
                    self.notes.unresolved = "Request trace".into();
                    self.notes.completed = "Membership and workload identity".into();
                }
                "unsavable" => {
                    let input = dir.join("preview");
                    std::fs::create_dir(&input).unwrap();
                    std::fs::write(input.join("d1.csv"), b"incorrect\nrow\n").unwrap();
                    std::fs::write(input.join("l1.csv"), &d.files()[&Role::L1]).unwrap();
                    return Some(Job::Folder(input, Mode::Files));
                }
                "draftnote" => {
                    self.notes.question = "Checked by first operator".into();
                    self.page = Page::History;
                    return Some(Job::Save(d.clone(), db, self.bookmark(&d)));
                }
                "annotation" => {
                    self.notes.actor = "Exercise analyst".into();
                    self.notes.next_owner = "Service team".into();
                    self.notes.question = "Which backend served E1?".into();
                    self.notes.completed = "Checked membership".into();
                    self.page = Page::History;
                    return Some(Job::Save(d.clone(), db, self.bookmark(&d)));
                }
                "replacement" => {
                    self.queue(Job::Example(2), ctx);
                    self.queue(Job::Example(5), ctx);
                    assert_eq!(self.applied.as_ref().unwrap().view().public_case, Some(1));
                    assert!(!self.selection.can_export(&d.view().identity));
                    assert_eq!(self.replacement, Some(5));
                    return None;
                }
                "ledger" => self.show_role(Role::L1, 2),
                "handoff" => self.page = Page::Share,
                "events" => self.inspect_field("events"),
                "successor" => {
                    self.member = Some(d.view().members[1].member.clone());
                    self.focus = Some((Role::L1, 2));
                    self.filter = "B1".into();
                    return Some(Job::Example(2));
                }
                "binding" => {
                    self.inspect_field("bindings");
                    self.member = Some(d.view().members[1].member.clone());
                    self.focus = Some((Role::L1, 2));
                }
                "resume" | "stale" => {
                    self.capture.expected = d.view().identity.clone();
                    assert!(!db.exists());
                    self.inspect_field("bindings");
                    self.member = Some(d.view().members[1].member.clone());
                    self.show_role(Role::W1, 2);
                    self.filter = "WB".into();
                    self.notes.actor = "Exercise analyst".into();
                    self.notes.next_owner = "Service team".into();
                    self.notes.question = "Which backend served E1?".into();
                    self.notes.unresolved = "Request trace".into();
                    self.notes.completed = "Checked membership".into();
                    let mark = self.bookmark(&d);
                    return Some(Job::Save(d, db, mark));
                }
                "failure" => return Some(Job::Folder(dir.join("absent"), Mode::MatchedOnly)),
                "delivery" => return Some(Job::Export(d, out)),
                _ => {}
            }
        }
        match (view.as_str(), step) {
            ("successor", 1) => {
                assert_eq!(d.view().public_case, Some(2));
                assert_eq!(self.member.as_ref(), Some(&d.view().members[1].member));
                assert_eq!(self.focus, Some((Role::L1, 2)));
                assert!(self.filter.is_empty());
                assert!(
                    self.status
                        .as_ref()
                        .is_some_and(|s| s.0.contains("same member"))
                );
            }
            ("stale", 1) => {
                assert_eq!(self.entries.len(), 1);
                self.capture.step = 2;
                return Some(Job::Saved(
                    db,
                    1,
                    Audience::Full,
                    "different listed identity".into(),
                ));
            }
            ("stale", 2) => {
                assert!(
                    self.failed
                        .as_ref()
                        .is_some_and(|m| m.contains("Catalog changed"))
                );
                assert_eq!(d.view().identity, self.capture.expected);
            }
            ("cancelworker", 2) => {
                use std::io::Write;
                let t = self.capture.send_start.unwrap().elapsed();
                assert_eq!(d.view().public_case, Some(1));
                assert!(
                    self.status
                        .as_ref()
                        .is_some_and(|s| s.0.starts_with("Cancelled"))
                );
                let mut f = std::fs::File::create_new(dir.join("cancel-us.txt")).unwrap();
                write!(f, "{}", t.as_micros()).unwrap();
                self.capture.step = 3;
            }
            ("cancelworker", 1) => panic!("no cancellation observed"),
            ("unsavable", 1) => {
                assert!(!d.can_save());
                assert!(!self.can_edit_notes());
                self.page = Page::History;
                self.capture.step = 2;
            }
            ("draftnote", 1) => {
                assert!(self.previous_selection.is_some());
                self.notes.question = "Keep this unsaved question".into();
                self.notes_dirty = true;
                self.capture.step = 2;
                return Some(Job::Saved(db, 1, Audience::Full, d.view().identity.clone()));
            }
            ("draftnote", 2) => {
                assert_eq!(self.notes.question, "Checked by first operator");
                assert_eq!(
                    self.note_drafts[&d.view().identity].question,
                    "Keep this unsaved question"
                );
                self.page = Page::History;
                self.capture.step = 3;
            }
            ("annotation", 1) => {
                let token = self.previous_selection.clone().unwrap();
                self.capture.expected = token;
                let mut stale = self.bookmark(&d);
                stale.previous = None;
                stale.notes = Some(Box::default());
                assert!(
                    perform(
                        Job::Save(d.clone(), db.clone(), stale),
                        &AtomicBool::new(false)
                    )
                    .is_err()
                );
                self.notes.next_owner = "Incident lead".into();
                self.notes.unresolved = "Capture dispatch trace".into();
                self.capture.step = 2;
                return Some(Job::Save(d.clone(), db, self.bookmark(&d)));
            }
            ("annotation", 2) => {
                let mut stale = self.bookmark(&d);
                stale.previous = Some(self.capture.expected.clone());
                stale.notes = Some(Box::default());
                assert!(
                    perform(
                        Job::Save(d.clone(), db.clone(), stale),
                        &AtomicBool::new(false)
                    )
                    .is_err()
                );
                let cat = Catalog::open(&db, Audience::Full, false).unwrap();
                let old = cat.selection_history(1, &d).unwrap();
                assert_eq!(old.len(), 1);
                assert_eq!(old[0].notes.as_ref().unwrap().next_owner, "Service team");
                assert_eq!(
                    cat.bookmark(1, &d)
                        .unwrap()
                        .unwrap()
                        .notes
                        .unwrap()
                        .next_owner,
                    "Incident lead"
                );
                self.capture.step = 3;
            }
            ("replacement", 1) => {
                assert_eq!(d.view().public_case, Some(5));
                assert!(d.view().members.is_empty());
                assert!(self.replacement.is_none());
                assert!(self.selection.can_export(&d.view().identity));
            }
            ("resume", 1) => {
                assert_eq!(self.entries.len(), 1);
                assert!(self.record.is_some());
                self.capture.step = 2;
                return Some(Job::Example(5));
            }
            ("resume", 2) => {
                assert_eq!(d.view().public_case, Some(5));
                assert!(self.record.is_none());
                assert!(self.filter.is_empty());
                self.capture.step = 3;
                return Some(Job::Saved(
                    db,
                    1,
                    Audience::Full,
                    self.capture.expected.clone(),
                ));
            }
            ("resume", 3) => {
                assert_eq!(d.view().public_case, Some(1));
                assert!(self.page == Page::Sources);
                assert_eq!(self.role, Role::W1);
                assert_eq!(self.focus, Some((Role::W1, 2)));
                assert_eq!(self.filter, "WB");
                assert_eq!(self.notes.actor, "Exercise analyst");
                assert_eq!(self.notes.next_owner, "Service team");
                assert_eq!(self.notes.unresolved, "Request trace");
                assert_eq!(self.field, "bindings");
                assert_eq!(self.member.as_ref(), Some(&d.view().members[1].member));
                assert_eq!(self.entries.len(), 1);
            }
            ("failure", 1) => {
                assert_eq!(d.view().public_case, Some(1));
                assert!(self.failed.is_some());
                assert!(self.record.is_none());
            }
            ("delivery", 1) => {
                assert!(self.status.as_ref().is_some_and(|s| !s.1));
                self.capture.step = 2;
                return Some(Job::Compare(out));
            }
            ("delivery", 2) => {
                assert_eq!(self.folder.as_ref(), Some(&out));
                assert!(
                    twin_runtime::input::disjoint(
                        self.folder.as_ref().unwrap(),
                        &out.join("inside.db")
                    )
                    .is_err()
                );
                assert!(
                    twin_runtime::input::disjoint(
                        self.folder.as_ref().unwrap(),
                        &out.join("nested")
                    )
                    .is_err()
                );
                assert_eq!(d.view().scope, Audience::Limited);
                assert_eq!(d.view().units, 7);
                assert_eq!(d.files().len(), 2);
                assert_eq!(d.view().answers.len(), 2);
            }
            _ => {}
        }
        self.capture_image(ctx, dir, false);
        None
    }
    pub(super) fn capture_signed(&mut self, ctx: &Context) {
        if self.capture.case.is_none() {
            return;
        }
        let dir = std::env::current_dir().expect("qa workdir");
        assert_eq!(
            dir.parent(),
            Some(std::path::Path::new(
                r"C:\NetworkTwin\Private\S1\validation"
            ))
        );
        self.capture_image(ctx, dir, false);
    }
    fn field_trial(&mut self, ctx: &Context, d: &Draft, dir: PathBuf) -> Option<Job> {
        use std::io::Write;
        use std::time::Instant;
        let c = &mut self.capture;
        let v = d.view();
        assert_eq!(
            (v.public_case, v.units, v.members.len()),
            (Some(exercise::F25), 65554, 2)
        );
        let events = v.field("events").unwrap();
        assert!(
            events.state == State::Lower
                && events.values.len() == 65535
                && events.witnesses.len() == 65538
        );
        match c.step {
            0 => {
                if self.capture_image(ctx, dir.clone(), true) {
                    let c = &mut self.capture;
                    let now = Instant::now();
                    std::fs::File::create_new(dir.join("visible.txt"))
                        .unwrap()
                        .write_all(c.launched.elapsed().as_micros().to_string().as_bytes())
                        .unwrap();
                    c.send_start = Some(now);
                    c.step = 1;
                    return Some(Job::Issue(
                        d.clone(),
                        dir.join("transfer"),
                        self.viewer.current_profile(),
                    ));
                }
            }
            1 => {
                assert!(
                    self.status
                        .as_ref()
                        .is_some_and(|s| !s.1 && s.0.starts_with("Signed training handoff")),
                    "{:?}",
                    self.status
                );
                let us = c.send_start.unwrap().elapsed().as_micros();
                std::fs::File::create_new(dir.join("handoff.txt"))
                    .unwrap()
                    .write_all(us.to_string().as_bytes())
                    .unwrap();
                c.step = 2;
            }
            2 => {
                if dir.join("receiver.ok").is_file() {
                    c.warm = Some(std::fs::File::create_new(dir.join("warm.tsv")).unwrap());
                    c.step = 3;
                }
                if c.send_start.unwrap().elapsed().as_secs() > 125
                    || dir.join("receiver.failed").is_file()
                {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    return None;
                }
                ctx.request_repaint_after(Duration::from_millis(100));
                return None;
            }
            3 => {
                if let Some((start, entry)) = c.last.take() {
                    writeln!(
                        c.warm.as_mut().unwrap(),
                        "{entry}\t{}",
                        start.elapsed().as_micros()
                    )
                    .unwrap();
                }
                if c.index == 200 {
                    c.warm.take().unwrap().sync_all().unwrap();
                    c.step = 4;
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    return None;
                }
                let begin = Instant::now();
                let i = c.index / 4;
                let class = c.index % 4;
                let key = match (i + class) % 5 {
                    0 | 3 => Member {
                        native: "A".into(),
                        instance: "A1".into(),
                    },
                    1 | 4 => Member {
                        native: "B".into(),
                        instance: "B1".into(),
                    },
                    _ => Member {
                        native: "C".into(),
                        instance: "C1".into(),
                    },
                };
                let (label, selector, value) = match class {
                    0 => (
                        "member",
                        key.instance.clone(),
                        v.lookup_member(&key)
                            .map(|m| m.member.native.clone())
                            .unwrap_or_else(|| "not-listed".into()),
                    ),
                    1 => (
                        "binding",
                        key.instance.clone(),
                        v.lookup_workloads(&key)
                            .map(|w| w.join(","))
                            .unwrap_or_else(|| "not-listed".into()),
                    ),
                    2 => {
                        let offset = if i == 49 {
                            65529
                        } else {
                            (i * 1307 + 11) % 65535
                        };
                        let ids = v.event_page(offset, 8).unwrap();
                        let mut bytes = Vec::new();
                        for event in ids {
                            bytes.extend(event.as_bytes());
                            bytes.push(b'\n')
                        }
                        (
                            "page",
                            offset.to_string(),
                            format!(
                                "{}-{}-{}-{}",
                                ids.len(),
                                &ids[0][..6],
                                &ids.last().unwrap()[..6],
                                digest(&bytes)
                            ),
                        )
                    }
                    _ => {
                        let ordinal = if i == 49 {
                            65535
                        } else {
                            1 + ((i * 2593 + 59) % 65535) as u32
                        };
                        let span = v.cell_span(Role::O1, ordinal, 1).unwrap();
                        let bytes = &d.files()[&Role::O1][span.start as usize..span.end as usize];
                        (
                            "cell",
                            ordinal.to_string(),
                            format!("{}-{}-{}", span.start, span.end, digest(bytes)),
                        )
                    }
                };
                c.visible = Some(format!(
                    "{label}  ·  {selector}  ·  {}",
                    ellipsis(&value, 42)
                ));
                c.last = Some((begin, format!("{}\t{label}\t{selector}\t{value}", c.index)));
                c.index += 1;
            }
            _ => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
        ctx.request_repaint();
        None
    }
    fn capture_image(&mut self, ctx: &Context, dir: PathBuf, field: bool) -> bool {
        self.capture.frames += 1;
        if self.capture.frames == if field { 1 } else { 5 } {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        }
        let screen = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(screen) = screen {
            use image::ImageEncoder;
            let file =
                std::fs::File::create_new(dir.join("screen.png")).expect("fresh capture path");
            let rgba = screen
                .pixels
                .iter()
                .flat_map(|p| p.to_array())
                .collect::<Vec<_>>();
            image::codecs::png::PngEncoder::new(file)
                .write_image(
                    &rgba,
                    screen.width() as u32,
                    screen.height() as u32,
                    image::ExtendedColorType::Rgba8,
                )
                .expect("encode capture");
            if field {
                return true;
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if self.capture.frames > 250 {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_millis(40));
        false
    }
}
