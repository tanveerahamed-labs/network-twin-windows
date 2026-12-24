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
        let restore = ctx.data_mut(|d| {
            let state = d.get_temp_mut_or_default::<Finder>(finder());
            state.open = !state.open;
            state.initial = state.open;
            state.query.clear();
            state.pending = None;
            if state.open {
                state.prior = focus;
                None
            } else {
                state.prior.take()
            }
        });
        if let Some(id) = restore {
            ctx.memory_mut(|m| m.request_focus(id));
        }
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
            painter.rect_stroke(rect, 3, Stroke::new(2., Color32::WHITE), StrokeKind::Inside);
            painter.rect_stroke(
                rect.shrink(2.),
                2,
                Stroke::new(2., Color32::BLACK),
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
            ScrollArea::vertical()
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
            cancel = ui.button("Cancel").clicked();
        });
        if picked.is_some() || cancel || view.should_close() {
            state.open = false;
            state.query.clear();
            if picked.is_some() {
                state.pending = picked;
            } else if let Some(id) = state.prior {
                ctx.memory_mut(|m| m.request_focus(id));
            }
            state.prior = None;
            ctx.request_repaint();
        }
    }
    state.items.clear();
    ctx.data_mut(|d| d.insert_temp(finder(), state));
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
}
