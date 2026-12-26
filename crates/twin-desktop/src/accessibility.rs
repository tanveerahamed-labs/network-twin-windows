//! Keyboard navigation and Windows accessibility metadata for the live view.
//! Navigation never submits an operation. Enter on the focused control still
//! goes through that control's ordinary enabled state and click handler.
use eframe::egui::*;
use std::sync::Arc;

#[derive(Clone, Default)]
struct Finder {
    open: bool,
    initial: bool,
    query: String,
    pending: Option<(Id, String)>,
    prior: Option<Id>,
    items: Vec<(Id, String)>,
}

fn finder() -> Id {
    Id::new("nt-keyboard-jump")
}

fn reserve_shortcuts(ctx: &Context) {
    let open = ctx.data(|d| d.get_temp::<Finder>(finder()).is_some_and(|s| s.open));
    let toggle = ctx.input_mut(|i| {
        i.consume_key(Modifiers::NONE, Key::F6)
            || i.consume_key(Modifiers::COMMAND, Key::K)
            || (open && i.consume_key(Modifiers::NONE, Key::Escape))
    });
    if toggle && !Popup::is_any_open(ctx) {
        let focus = ctx.memory(|m| m.focused());
        ctx.data_mut(|d| {
            let state = d.get_temp_mut_or_default::<Finder>(finder());
            state.open = !state.open;
            state.initial = state.open;
            state.query.clear();
            state.pending = None;
            if state.open {
                state.prior = focus;
            }
        });
        ctx.request_repaint();
    }
    // Keep the underlying workspace's load, save, routing and selection
    // shortcuts from firing while the finder has the keyboard.
    if open || toggle {
        ctx.input_mut(|input| {
            input.events.retain(|event| {
                if let Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    ..
                } = event
                {
                    let route = matches!(
                        key,
                        Key::O
                            | Key::E
                            | Key::M
                            | Key::L
                            | Key::Enter
                            | Key::S
                            | Key::F
                            | Key::P
                            | Key::I
                            | Key::Num1
                            | Key::Num2
                            | Key::Num3
                            | Key::Num4
                            | Key::Num5
                            | Key::Num6
                            | Key::Num7
                            | Key::Num8
                            | Key::Num9
                    );
                    return *key != Key::F3 && !(modifiers.command && route);
                }
                true
            })
        });
    }
}

pub(crate) fn install(ctx: &Context) {
    ctx.on_begin_pass(
        "Network Twin keyboard navigation",
        Arc::new(reserve_shortcuts),
    );
    ctx.on_end_pass(
        "Network Twin focus indicator",
        Arc::new(|ctx| {
            draw_finder(ctx);
            let Some(id) = ctx.memory(|m| m.focused()) else {
                return;
            };
            let Some(response) = ctx.read_response(id) else {
                return;
            };
            let rect = response.interact_rect.intersect(ctx.screen_rect());
            if !response.enabled()
                || !response.has_focus()
                || !rect.is_finite()
                || rect.width() < 8.
                || rect.height() < 8.
            {
                return;
            }
            let painter = ctx.layer_painter(response.layer_id);
            // A dark and a light edge remain distinguishable on both app themes.
            painter.rect_stroke(
                rect,
                3,
                Stroke::new(2.0_f32, Color32::WHITE),
                StrokeKind::Inside,
            );
            painter.rect_stroke(
                rect.shrink(2.),
                2,
                Stroke::new(2.0_f32, Color32::BLACK),
                StrokeKind::Inside,
            );
        }),
    );
}

pub(crate) fn launcher(ui: &mut Ui) {
    let caption = RichText::new("F6   Find a control")
        .color(crate::paint::LIGHT)
        .size(12.);
    let launch = ui.add(Button::new(caption).fill(crate::paint::DEEP));
    if launch.clicked() {
        ui.ctx().data_mut(|d| {
            let s = d.get_temp_mut_or_default::<Finder>(finder());
            s.open = true;
            s.initial = true;
            s.query.clear();
            s.pending = None;
            s.prior = Some(launch.id);
        });
        ui.ctx().request_repaint();
    }
}

pub(crate) fn record(response: &Response, label: &str) {
    if !response.enabled() || label.trim().is_empty() {
        return;
    }
    let focus = response.ctx.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Finder>(finder());
        if state.open {
            state.items.push((response.id, label.to_owned()));
        }
        if state
            .pending
            .as_ref()
            .is_some_and(|(id, title)| *id == response.id && title == label)
        {
            state.pending = None;
            true
        } else {
            false
        }
    });
    if focus {
        response.request_focus();
    }
    if (focus || response.gained_focus()) && response.interact_rect != response.rect {
        response.scroll_to_me(Some(Align::Center));
    }
}

pub(crate) fn named(response: Response, label: &str) -> Response {
    edit(&response, label);
    response
}

pub(crate) fn edit(response: &Response, label: &str) {
    response
        .ctx
        .accesskit_node_builder(response.id, |node| node.set_label(label));
    record(response, label);
}

pub(crate) fn choice(response: &Response, label: &str, selected: bool) {
    if selected {
        response.ctx.accesskit_node_builder(response.id, |node| {
            node.set_selected(true);
            node.set_description("Current selection");
        });
    }
    record(response, label);
}

fn draw_finder(ctx: &Context) {
    let mut state = ctx.data_mut(|d| d.remove_temp::<Finder>(finder()).unwrap_or_default());
    // A stale request must never select a later control that reuses the ID.
    state.pending = None;
    if state.open {
        let mut picked = None;
        let mut cancel = false;
        let view = Modal::new(finder().with("modal")).show(ctx, |ui| {
            ui.set_width((ctx.screen_rect().width() - 44.).clamp(180., 420.));
            ui.heading("Find a control");
            ui.label("Enter moves focus. Press Enter again to activate. Escape returns.");
            let search = ui.add(
                TextEdit::singleline(&mut state.query)
                    .hint_text("Search this view")
                    .char_limit(128)
                    .desired_width(f32::INFINITY),
            );
            search
                .ctx
                .accesskit_node_builder(search.id, |node| node.set_label("Find a control"));
            if std::mem::take(&mut state.initial) {
                search.request_focus();
            }
            let query = state.query.trim().to_lowercase();
            let accept = (search.has_focus() || search.lost_focus())
                && ui.input(|i| i.key_pressed(Key::Enter));
            let mut count = 0;
            let matches = ScrollArea::vertical()
                .max_height((ctx.screen_rect().height() * 0.5).max(48.))
                .show(ui, |ui| {
                    for (id, label) in &state.items {
                        if !query.is_empty() && !label.to_lowercase().contains(&query) {
                            continue;
                        }
                        let r = ui.push_id(id, |ui| ui.button(label.as_str())).inner;
                        if r.gained_focus() {
                            r.scroll_to_me(Some(Align::Center));
                        }
                        if (count == 0 && accept) || r.clicked() {
                            picked = Some((*id, label.clone()));
                        }
                        count += 1;
                    }
                    if count == 0 {
                        ui.label("No matching controls in this view.");
                    }
                });
            region(matches, ui, "Matching controls");
            cancel = ui.button("Cancel").clicked();
        });
        if picked.is_some() || cancel || view.should_close() {
            state.open = false;
            state.query.clear();
            if picked.is_some() {
                state.pending = picked;
                state.prior = None;
            }
            ctx.request_repaint();
        }
    }
    // egui still blocks background widgets during the closing pass. Waiting
    // until they have been painted avoids surrendering focus during creation.
    if !state.open
        && let Some(prior) = state.prior.take()
        && let Some(target) = ctx.read_response(prior)
        && target.enabled()
        && target.sense.is_focusable()
    {
        target.request_focus();
        ctx.request_repaint();
    }
    state.items.clear();
    ctx.data_mut(|d| d.insert_temp(finder(), state));
}

/// egui 0.32 creates a drag region and separate scrollbar interactions for a
/// scrolling viewport. Name only the interactions the viewport actually owns.
pub(crate) fn region<T>(
    mut out: eframe::egui::containers::scroll_area::ScrollAreaOutput<T>,
    ui: &Ui,
    label: &str,
) -> eframe::egui::containers::scroll_area::ScrollAreaOutput<T> {
    let ctx = ui.ctx();
    let viewport = out.inner_rect.size();
    let extent = (out.content_size - viewport).max(Vec2::ZERO);
    let axis = usize::from(extent.y > 0.0);
    let ids = [
        (out.id.with("area"), axis, true),
        (out.id.with(0_usize), 0, false),
        (out.id.with(1_usize), 1, false),
    ];
    for (id, dim, content) in ids {
        if extent[dim] <= 0.0 || !extent[dim].is_finite() {
            continue;
        }
        let Some(r) = ctx.read_response(id) else {
            continue;
        };
        if !r.enabled() || !r.sense.senses_drag() {
            continue;
        }
        let name = if content {
            label.to_owned()
        } else {
            let direction = if dim == 0 { "horizontal" } else { "vertical" };
            format!("{label} {direction} scroll bar")
        };
        let before = out.state.offset[dim];
        if r.has_focus() {
            let step = (viewport[dim] * 0.85).max(1.0);
            let next = ctx.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::Home) {
                    Some(0.0)
                } else if i.consume_key(Modifiers::NONE, Key::End) {
                    Some(extent[dim])
                } else if i.consume_key(Modifiers::NONE, Key::PageUp) {
                    Some(before - step)
                } else if i.consume_key(Modifiers::NONE, Key::PageDown) {
                    Some(before + step)
                } else {
                    None
                }
            });
            if let Some(target) = next {
                out.state.offset[dim] = target.clamp(0.0, extent[dim]);
                out.state.store(ctx, out.id);
                ctx.request_repaint();
            }
        }
        let position = out.state.offset[dim].clamp(0.0, extent[dim]);
        ctx.accesskit_node_builder(id, |node| {
            node.set_label(name.as_str());
            node.set_description("Page Up, Page Down, Home and End move this view");
            if content {
                node.set_role(accesskit::Role::ScrollView);
                if dim == 1 {
                    node.set_scroll_y_min(0.0);
                    node.set_scroll_y_max(extent.y.into());
                    node.set_scroll_y(position.into());
                } else {
                    node.set_scroll_x_min(0.0);
                    node.set_scroll_x_max(extent.x.into());
                    node.set_scroll_x(position.into());
                }
            } else {
                node.set_role(accesskit::Role::ScrollBar);
                node.set_orientation(if dim == 0 {
                    accesskit::Orientation::Horizontal
                } else {
                    accesskit::Orientation::Vertical
                });
                node.set_min_numeric_value(0.);
                node.set_max_numeric_value(extent[dim].into());
                node.set_numeric_value(position.into());
            }
        });
        record(&r, &name);
    }
    out
}

/// A complete chord can arrive before the next frame. Match modifiers on the
/// key-down event so Ctrl+Shift+O cannot fall through to Ctrl+O, or be lost
/// when the modifier has already been released by paint time.
pub(crate) fn shortcut(ctx: &Context, expected: Modifiers, key: Key) -> bool {
    ctx.input_mut(|input| {
        let before = input.events.len();
        input.events.retain(|event| {
            !matches!(event,
                Event::Key{key:pressed_key,pressed:true,modifiers,..}
                if *pressed_key==key && modifiers.matches_exact(expected)
            )
        });
        input.events.len() != before
    })
}

pub(crate) fn move_request(ui: &Ui) -> Option<bool> {
    if !ui.is_enabled() {
        return None;
    }
    ui.input_mut(|input| {
        if input.consume_key(Modifiers::SHIFT, Key::F3) {
            Some(true)
        } else if input.consume_key(Modifiers::NONE, Key::F3) {
            Some(false)
        } else {
            None
        }
    })
}

/// Make the row's interact ID depend on the revision and source key rather
/// than its rank in a filtered range. Selection stays in the application model.
pub(crate) fn table_row(ui: &mut Ui, key: Id, label: &str, selected: bool) -> Response {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width().max(40.), 29.), Sense::hover());
    let response = ui.interact(rect, ui.make_persistent_id(key), Sense::click());
    if ui.is_rect_visible(rect) {
        let paint = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
        if selected || response.hovered() {
            paint.rect_filled(rect, 4, crate::paint::ICE);
        }
        let text = if selected {
            format!("✓ {label}")
        } else {
            label.to_owned()
        };
        paint.text(
            rect.left_center() + vec2(6., 0.),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(13.),
            crate::paint::INK,
        );
    }
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), label));
    choice(&response, label, selected);
    response
        .on_hover_text(label)
        .on_hover_cursor(CursorIcon::PointingHand)
}

/// Keep a cursor in the filtered set, never use the display index as a record ID.
pub(crate) fn adjacent(len: usize, selected: Option<usize>, previous: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match (previous, selected.filter(|i| *i < len)) {
        (true, None | Some(0)) => Some(len - 1),
        (true, Some(i)) => Some(i - 1),
        (false, Some(i)) if i + 1 < len => Some(i + 1),
        (false, _) => Some(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filtered_navigation_wraps_without_reusing_stale_positions() {
        for len in [0, 1, 2, 17, 1_000_000] {
            for p in [
                None,
                Some(0),
                Some(1),
                Some(16),
                Some(999_999),
                Some(usize::MAX),
            ] {
                for previous in [true, false] {
                    let next = adjacent(len, p, previous);
                    assert_eq!(next.is_none(), len == 0);
                    if let Some(index) = next {
                        assert!(index < len);
                        if p.is_some_and(|v| v < len) {
                            assert_eq!(adjacent(len, next, !previous), p);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn application_fields_keep_names_when_values_change() {
        let ctx = Context::default();
        crate::paint::configure(&ctx);
        ctx.enable_accesskit();
        for value in [
            "",
            "Orders فريق التشغيل 2001:0db8:1234:5678:0001:0002:0003:0004",
        ] {
            let mut text = value.to_owned();
            let output = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let response = ui.text_edit_singleline(&mut text);
                    edit(&response, "Find source ID or value");
                    let pick = ComboBox::from_id_salt("pick")
                        .selected_text("X01")
                        .show_ui(ui, |_| {});
                    edit(&pick.response, "Public exercise");
                });
            });
            let nodes = output.platform_output.accesskit_update.unwrap().nodes;
            for (label, role) in [
                ("Find source ID or value", accesskit::Role::TextInput),
                ("Public exercise", accesskit::Role::ComboBox),
            ] {
                assert!(
                    nodes
                        .iter()
                        .any(|(_, node)| node.role() == role && node.label() == Some(label))
                );
            }
            assert_eq!(text, value);
        }
    }

    #[test]
    fn virtual_rows_recover_endpoints_without_drawing_a_million_widgets() {
        const COUNT: usize = 1_000_000;
        for scale in [1.0, 1.5, 2.0] {
            let ctx = Context::default();
            crate::paint::configure(&ctx);
            ctx.set_zoom_factor(scale);
            for index in [0, COUNT / 2, COUNT - 1, 0] {
                let mut seen = 0..0;
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900., 600.))),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        let step = 29. + ui.spacing().item_spacing.y;
                        ScrollArea::vertical()
                            .max_height(255.)
                            .vertical_scroll_offset((index as f32 * step - 96.).max(0.))
                            .show_rows(ui, 29., COUNT, |ui, range| {
                                seen = range.clone();
                                for i in range {
                                    let label = format!("Row {} · 2001:db8::{i:x}", i + 1);
                                    let _ = crate::paint::tab(ui, &label, i == index);
                                }
                            });
                    });
                });
                assert!(
                    seen.contains(&index),
                    "{index} missing from {seen:?} at {scale}"
                );
                assert!(seen.len() < 64);
            }
        }
    }

    #[test]
    fn command_focus_cannot_activate_or_transfer_to_a_replacement() {
        let ctx = Context::default();
        crate::paint::configure(&ctx);
        let mut id = None;
        let mut focused = false;
        let mut fired = false;
        for (label, request, expected) in [
            ("Original", None, false),
            ("Replacement", Some("Original"), false),
            ("Original", None, false),
            ("Original", Some("Original"), true),
        ] {
            if let Some(title) = request {
                ctx.data_mut(|data| {
                    data.get_temp_mut_or_default::<Finder>(finder()).pending =
                        Some((id.unwrap(), title.to_owned()));
                });
            }
            let _ = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let response = ui.button(label);
                    id = Some(response.id);
                    record(&response, label);
                    focused = response.has_focus();
                    fired |= response.clicked();
                });
            });
            assert_eq!(focused, expected);
            assert!(!fired);
        }
    }

    fn keypress(key: Key, modifiers: Modifiers) -> Vec<Event> {
        [true, false]
            .into_iter()
            .map(|pressed| Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            })
            .collect()
    }

    #[test]
    fn mixed_script_keyboard_edits_preserve_the_full_logical_value() {
        let ctx = Context::default();
        crate::paint::configure(&ctx);
        ctx.enable_accesskit();
        let mut text = String::new();
        let first = "Orders فريق التشغيل ";
        let address = "2001:0db8:1234:5678:0001:0002:0003:0004";
        let whole = format!("{first}{address}");
        let cases = [
            (vec![], String::new()),
            (vec![Event::Text(first.into())], first.to_owned()),
            (vec![Event::Text(address.into())], whole.clone()),
            (
                keypress(Key::Backspace, Modifiers::NONE),
                whole[..whole.len() - 1].to_owned(),
            ),
            (vec![Event::Text("4".into())], whole.clone()),
            (keypress(Key::Home, Modifiers::NONE), whole.clone()),
            (vec![Event::Text("رد ".into())], format!("رد {whole}")),
            (keypress(Key::End, Modifiers::NONE), format!("رد {whole}")),
            (vec![Event::Text(" OK".into())], format!("رد {whole} OK")),
        ];
        for (idx, (events, expected)) in cases.into_iter().enumerate() {
            let result = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        let input = ui.add(
                            TextEdit::singleline(&mut text)
                                .char_limit(256)
                                .desired_width(150.),
                        );
                        edit(&input, "Reviewer");
                        if idx == 0 {
                            input.request_focus();
                        }
                        assert!(input.has_focus());
                    });
                },
            );
            assert_eq!(text, expected, "edit {idx}");
            let update = result.platform_output.accesskit_update.unwrap();
            assert!(update.nodes.iter().any(|(id, n)| *id == update.focus
                && n.label() == Some("Reviewer")
                && n.role() == accesskit::Role::TextInput));
        }
    }

    #[test]
    fn finder_does_not_leak_shortcuts_to_the_underlying_screen() {
        let ctx = Context::default();
        crate::paint::configure(&ctx);
        ctx.data_mut(|data| data.get_temp_mut_or_default::<Finder>(finder()).open = true);
        let mut events = Vec::new();
        for key in [
            Key::S,
            Key::O,
            Key::F,
            Key::I,
            Key::P,
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::E,
            Key::M,
            Key::Enter,
        ] {
            events.extend(keypress(key, Modifiers::COMMAND));
        }
        events.extend(keypress(Key::L, Modifiers::COMMAND | Modifiers::SHIFT));
        events.extend(keypress(Key::Num4, Modifiers::COMMAND | Modifiers::SHIFT));
        events.extend(keypress(Key::F3, Modifiers::SHIFT));
        events.extend(keypress(Key::F3, Modifiers::NONE));
        events.push(Event::Text("xx".into()));
        let _ = ctx.run(
            RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                assert!(ctx.input(|i| {
                    i.events
                        .iter()
                        .all(|e| !matches!(e, Event::Key { pressed: true, .. }))
                }));
                assert!(ctx.input(|i| {
                    i.events
                        .iter()
                        .any(|e| matches!(e,Event::Text(v) if v=="xx"))
                }));
            },
        );
    }

    #[test]
    fn focused_scroll_bar_reaches_both_ends_and_remains_named() {
        let ctx = Context::default();
        crate::paint::configure(&ctx);
        ctx.enable_accesskit();
        let mut position = 0.;
        let mut limit = 0.;
        for frame in 0..8 {
            let events = match frame {
                3 => keypress(Key::PageDown, Modifiers::NONE),
                4 => keypress(Key::End, Modifiers::NONE),
                5 => keypress(Key::PageUp, Modifiers::NONE),
                6 => keypress(Key::Home, Modifiers::NONE),
                _ => vec![],
            };
            let result = ctx.run(
                RawInput {
                    time: Some(frame as f64),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        let out = ScrollArea::vertical()
                            .max_height(180.)
                            .id_salt("test-rows")
                            .show(ui, |ui| {
                                ui.set_min_size(vec2(100., 1800.));
                            });
                        if frame == 2 {
                            ctx.memory_mut(|m| m.request_focus(out.id.with(1_usize)));
                        }
                        let out = region(out, ui, "Source rows");
                        position = out.state.offset.y;
                        limit = out.content_size.y - out.inner_rect.height();
                    });
                },
            );
            if frame >= 2 {
                let update = result.platform_output.accesskit_update.unwrap();
                let (_, bar) = update
                    .nodes
                    .iter()
                    .find(|(id, n)| *id == update.focus && n.role() == accesskit::Role::ScrollBar)
                    .expect("focused vertical bar");
                assert_eq!(bar.label(), Some("Source rows vertical scroll bar"));
                assert_eq!(bar.numeric_value(), Some(position.into()));
                assert_eq!(bar.max_numeric_value(), Some(limit.into()));
                assert!(limit > 1000.);
                match frame {
                    3 | 5 => assert!(position > 0. && position < limit),
                    4 => assert_eq!(position, limit),
                    _ => assert_eq!(position, 0.),
                }
            }
        }
    }

    #[test]
    fn table_focus_follows_the_same_identity_after_filtering() {
        let ctx = Context::default();
        crate::paint::configure(&ctx);
        ctx.enable_accesskit();
        let mut seen = None;
        let mut fired = Vec::new();
        for (frame, (revision, rows)) in [
            ("a", vec!["A1", "B1", "C1"]),
            ("a", vec!["B1", "D1"]),
            ("a", vec!["D1", "B1"]),
            ("b", vec!["D1", "B1"]),
        ]
        .into_iter()
        .enumerate()
        {
            let events = if frame >= 2 {
                keypress(Key::Enter, Modifiers::NONE)
            } else {
                vec![]
            };
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        for &name in &rows {
                            let id = Id::new(("map-member", revision, name));
                            let r = table_row(ui, id, name, false);
                            if name == "B1" && frame == 0 {
                                r.request_focus();
                                seen = Some(r.id);
                            }
                            if name == "B1" {
                                assert_eq!(seen == Some(r.id), revision == "a");
                                assert_eq!(r.has_focus(), revision == "a");
                            } else {
                                assert!(!r.has_focus());
                            }
                            if r.clicked() {
                                fired.push((revision, name));
                            }
                        }
                    });
                },
            );
        }
        assert_eq!(fired, vec![("a", "B1")]);
    }

    #[test]
    fn shortcut_uses_modifiers_on_the_event_and_consumes_it_once() {
        let ctx = Context::default();
        let chord = Modifiers::COMMAND | Modifiers::SHIFT;
        let _ = ctx.run(
            RawInput {
                events: keypress(Key::O, chord),
                modifiers: Modifiers::NONE,
                ..Default::default()
            },
            |ctx| {
                assert!(!shortcut(ctx, Modifiers::NONE, Key::O));
                assert!(!shortcut(ctx, Modifiers::COMMAND, Key::O));
                assert!(shortcut(ctx, chord, Key::O));
                assert!(!shortcut(ctx, chord, Key::O));
            },
        );
    }
}
