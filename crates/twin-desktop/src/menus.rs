//! Shared preset menus. All geometry uses egui points, including on scaled displays.
use eframe::egui::{self, *};

fn menu_height(screen: Rect, button: Rect, margin: f32) -> f32 {
    let above = button.top() - screen.top();
    let below = screen.bottom() - button.bottom();
    // egui's ComboBox uses a vertical ScrollArea with a 64 point minimum.
    (above.max(below) - margin - 8.).clamp(64., 280.)
}

/// Remove the popup's key presses before egui synthesizes clicks for the old
/// focus. Keep each press (including repeats) in its original order.
fn menu_keys(ui: &Ui, id: Id, open: bool) -> Vec<Key> {
    let mut keys = Vec::new();
    if !ui.is_enabled() || (!open && !ui.memory(|m| m.has_focus(id))) {
        return keys;
    }
    let mut active = open;
    ui.input_mut(|input| {
        input.events.retain(|event| {
            let Event::Key {
                key, pressed: true, ..
            } = event
            else {
                return true;
            };
            if !active {
                // Let the combo button itself handle the opening press.
                active = matches!(key, Key::Enter | Key::Space);
                return true;
            }
            if matches!(
                key,
                Key::Home
                    | Key::End
                    | Key::ArrowUp
                    | Key::ArrowDown
                    | Key::Enter
                    | Key::Space
                    | Key::Escape
                    | Key::Tab
                    | Key::ArrowLeft
                    | Key::ArrowRight
            ) {
                keys.push(*key);
                false
            } else {
                true
            }
        });
    });
    keys
}

/// Return the activated row. Merely navigating must never start a job.
pub(super) fn choose(
    ui: &mut Ui,
    salt: impl std::hash::Hash,
    width: f32,
    title: impl Into<WidgetText>,
    len: usize,
    selected: Option<usize>,
    label: impl Fn(usize) -> String,
) -> Option<usize> {
    // ComboBox nests a horizontal layout sized to the remaining row. Wrap
    // first, then fit the full title inside a fixed button width.
    let width = width.min(ui.available_width());
    if ui.available_size_before_wrap().x < width {
        ui.end_row();
    }
    let spacing = ui.spacing();
    let title_width =
        width - 2. * spacing.button_padding.x - spacing.icon_spacing - spacing.icon_width;
    let title: WidgetText = title.into();
    let name = format!("Choose an option: {}", title.text());
    let title = title.into_galley(
        ui,
        Some(TextWrapMode::Wrap),
        (title_width - 1.).max(1.),
        TextStyle::Button,
    );
    let id = ui.make_persistent_id(Id::new(&salt));
    if ui.data_mut(|data| data.remove_temp::<bool>(id)).is_some() && ui.is_enabled() {
        ui.memory_mut(|memory| memory.request_focus(id));
    }
    let open = ComboBox::is_open(ui.ctx(), id);
    let keys = menu_keys(ui, id, open);
    // Close before laying out rows so Tab cannot hand focus from the last row
    // or scrollbar to an action behind the menu. A preceding Enter wins.
    let dismissed = matches!(
        keys.iter()
            .find(|key| !matches!(key, Key::Home | Key::End | Key::ArrowUp | Key::ArrowDown)),
        Some(Key::Escape | Key::Tab | Key::ArrowLeft | Key::ArrowRight)
    );
    if open && dismissed {
        Popup::close_id(ui.ctx(), id.with("popup"));
    }
    let screen = ui.ctx().screen_rect();
    let button = ui.ctx().read_response(id).map_or_else(
        || Rect::from_min_size(ui.next_widget_position(), ui.spacing().interact_size),
        |response| response.rect,
    );
    let margin = Frame::popup(ui.style()).total_margin().sum();
    let height = menu_height(screen, button, margin.y);
    let enabled = ui.is_enabled();
    let result = ComboBox::from_id_salt(salt)
        .width(width)
        .height(height)
        .selected_text(title)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .popup_style(
            (|style: &mut Style| style.spacing.scroll = egui::style::ScrollStyle::solid()).into(),
        )
        .show_ui(ui, |ui| {
            if !enabled || len == 0 || dismissed {
                ui.close();
                return None;
            }
            ui.set_width((screen.width() - margin.x - 20.).clamp(1., 252.));
            let rows: Vec<_> = (0..len)
                .map(|i| {
                    let title = label(i);
                    let text = if len > 8 {
                        format!("{:02} / {len}    {title}", i + 1)
                    } else {
                        title
                    };
                    ui.add(Button::selectable(selected == Some(i), text).wrap())
                })
                .collect();
            let focused = rows.iter().position(Response::has_focus);
            let pending = ui.data_mut(|data| data.remove_temp::<usize>(id));
            let mut current = if open {
                pending.or(focused).or(selected)
            } else {
                selected
            }
            .unwrap_or(0)
            .min(len - 1);
            for key in &keys {
                match key {
                    Key::Home => current = 0,
                    Key::End => current = len - 1,
                    Key::ArrowUp => current = current.saturating_sub(1),
                    Key::ArrowDown => current = (current + 1).min(len - 1),
                    Key::Enter | Key::Space => {
                        ui.close();
                        return Some(current);
                    }
                    _ => {}
                }
            }
            // Keyboard activation has been handled above. Retain both direct
            // pointer clicks and activation through accessibility services.
            if let Some(i) = rows
                .iter()
                .position(|row| row.clicked_by(PointerButton::Primary) || (open && row.clicked()))
            {
                ui.close();
                return Some(i);
            }
            if !keys.is_empty() {
                // egui also performs geometric arrow navigation at end of pass.
                // Defer focus by one pass so it cannot jump into a background panel.
                ui.memory_mut(|memory| {
                    if let Some(focus) = memory.focused() {
                        memory.surrender_focus(focus);
                    }
                });
                ui.data_mut(|data| data.insert_temp(id, current));
                ui.ctx().request_repaint();
            } else if !open || pending.is_some() {
                rows[current].request_focus();
            }
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    rows[current].id,
                    EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
            if !open || !keys.is_empty() || rows[current].gained_focus() {
                rows[current].scroll_to_me_animation(
                    Some(Align::Center),
                    egui::style::ScrollAnimation::none(),
                );
            }
            None
        });
    crate::accessibility::edit(&result.response, &name);
    let choice = result.inner.flatten();
    if dismissed
        && keys
            .iter()
            .any(|key| matches!(key, Key::ArrowLeft | Key::ArrowRight))
    {
        // A newly focused row may not have held its focus lock for a full
        // pass. Avoid egui's geometric focus jump at the end of this pass.
        ui.memory_mut(|memory| {
            if let Some(focus) = memory.focused() {
                memory.surrender_focus(focus);
            }
        });
        ui.data_mut(|data| data.insert_temp(id, true));
        ui.ctx().request_repaint();
    } else if choice.is_some() || dismissed {
        result.response.request_focus();
    }
    choice
}

#[cfg(test)]
mod tests {
    use super::*;
    use twin_compare::waves::CASES;

    fn press(input: &mut RawInput, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            input.events.push(Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            });
        }
    }

    #[test]
    fn wrapped_row_reserves_the_same_width_for_short_and_long_titles() {
        for remaining in [0., 10., 20., 129., 130., 180.] {
            let ctx = Context::default();
            for title in [
                "More cases",
                "Same text new generation",
                "Acknowledgement only",
            ] {
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(516., 280.))),
                    ..Default::default()
                };
                let _ = ctx.run(input, |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.spacing_mut().item_spacing = vec2(8., 7.);
                        ui.spacing_mut().button_padding = vec2(11., 6.);
                        ui.spacing_mut().interact_size.y = 29.;
                        ui.horizontal_wrapped(|ui| {
                            let bounds = ui.available_rect_before_wrap();
                            let tab =
                                (bounds.width() - remaining) / 4. - ui.spacing().item_spacing.x;
                            let mut last = Rect::NOTHING;
                            for _ in 0..4 {
                                last = ui.allocate_exact_size(vec2(tab, 29.), Sense::click()).0;
                            }
                            assert!((ui.available_size_before_wrap().x - remaining).abs() < 0.5);
                            let id = ui.make_persistent_id(Id::new("cases"));
                            let _ = choose(ui, "cases", 130., title, 2, None, |i| i.to_string());
                            let rect = ctx.read_response(id).unwrap().rect;
                            assert!((rect.width() - 130.).abs() < 0.5, "{title} {rect:?}");
                            assert!(rect.right() <= bounds.right() + 0.5);
                            if remaining < 130. {
                                assert!(rect.top() > last.bottom());
                                assert!((rect.left() - bounds.left()).abs() < 0.5);
                            } else {
                                assert!(rect.left() > last.right());
                            }
                        });
                    });
                });
            }
        }
    }

    #[test]
    fn same_pass_key_order_and_dismissal_cannot_trigger_a_background_save() {
        let ctx = Context::default();
        let frame = |keys: &[Key], shift: bool| {
            let mut input = RawInput::default();
            for &key in keys {
                let modifiers = if shift && key == Key::Tab {
                    Modifiers::SHIFT
                } else {
                    Modifiers::NONE
                };
                press(&mut input, key, modifiers);
            }
            let mut button = Id::NULL;
            let mut choice = None;
            let _ = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        button = ui.make_persistent_id(Id::new("sample"));
                        choice = choose(
                            ui,
                            "sample",
                            136.,
                            "Late change",
                            CASES.len(),
                            Some(0),
                            |i| CASES[i].to_owned(),
                        )
                        .or(choice);
                        let save = ui.button("Save sample receipts");
                        assert!(!save.clicked() && !save.has_focus(), "{keys:?}");
                    });
                });
            });
            (button, choice)
        };
        let (button, _) = frame(&[], false);
        let open = || {
            ctx.memory_mut(|m| m.request_focus(button));
            assert_eq!(frame(&[Key::Enter], false).1, None);
            assert_eq!(frame(&[], false).1, None);
            assert!(ComboBox::is_open(&ctx, button));
        };
        open();
        assert_eq!(
            frame(&[Key::End, Key::Enter], false).1,
            Some(CASES.len() - 1)
        );
        open();
        assert_eq!(
            frame(&[Key::ArrowDown, Key::ArrowDown, Key::Space], false).1,
            Some(2)
        );
        open();
        assert_eq!(
            frame(&[Key::End, Key::Home, Key::ArrowDown, Key::Enter], false).1,
            Some(1)
        );
        for (key, shift) in [
            (Key::Escape, false),
            (Key::Tab, false),
            (Key::Tab, true),
            (Key::ArrowLeft, false),
            (Key::ArrowRight, false),
        ] {
            open();
            assert_eq!(
                frame(&[if shift { Key::Home } else { Key::End }], false).1,
                None
            );
            for _ in 0..3 {
                assert_eq!(frame(&[], false).1, None);
            }
            assert_eq!(frame(&[key, Key::Enter], shift).1, None);
            assert!(!ComboBox::is_open(&ctx, button));
            assert_eq!(frame(&[], false).1, None);
            assert!(ctx.memory(|m| m.has_focus(button)), "{key:?} shift={shift}");
        }
        // egui 0.32.3's vertical scrollbar is also a focusable widget.
        open();
        for _ in 0..10 {
            frame(&[], false);
        }
        let scrollbar = button
            .with("popup")
            .with(Id::new("child"))
            .with(Id::new("scroll_area"))
            .with(1usize);
        assert!(ctx.read_response(scrollbar).is_some());
        ctx.memory_mut(|m| m.request_focus(scrollbar));
        assert_eq!(frame(&[Key::Tab], false).1, None);
        assert!(!ComboBox::is_open(&ctx, button));
        assert!(ctx.memory(|m| m.has_focus(button)));
        assert_eq!(frame(&[Key::Enter], false).1, None);
        assert!(ComboBox::is_open(&ctx, button));
    }

    #[test]
    fn short_and_scaled_popups_reveal_the_selection_and_allow_keyboard_activation() {
        for (height, gap, scale) in [(260., 99., 2.), (360., 290., 1.5), (690., 36., 1.)] {
            let ctx = Context::default();
            let screen = Rect::from_min_size(Pos2::ZERO, vec2(640., height));
            let frame = |key: Option<Key>| {
                let mut input = RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(scale);
                if let Some(key) = key {
                    press(&mut input, key, Modifiers::NONE);
                }
                let mut button = Id::NULL;
                let mut choice = None;
                let _ = ctx.run(input, |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.spacing_mut().interact_size.y = 29.;
                        ui.spacing_mut().item_spacing.y = 7.;
                        ui.add_space(gap);
                        button = ui.make_persistent_id(Id::new("samples"));
                        choice = choose(
                            ui,
                            "samples",
                            136.,
                            "Generate sample",
                            CASES.len(),
                            Some(CASES.len() - 1),
                            |i| CASES[i].to_owned(),
                        )
                        .or(choice);
                    });
                });
                (button, choice)
            };
            let (button, _) = frame(None);
            ctx.memory_mut(|m| m.request_focus(button));
            for key in [Key::Enter, Key::Home, Key::End, Key::ArrowUp] {
                assert_eq!(frame(Some(key)).1, None);
                for _ in 0..4 {
                    assert_eq!(frame(None).1, None);
                }
                assert!(ComboBox::is_open(&ctx, button));
                let area = ctx.memory(|m| m.area_rect(button.with("popup"))).unwrap();
                assert!(screen.expand(1.).contains_rect(area), "{screen:?} {area:?}");
                let focus = ctx.memory(|m| m.focused()).unwrap();
                assert_ne!(focus, button);
                let row = ctx.read_response(focus).unwrap();
                assert!(area.contains(row.rect.center()));
                assert!(row.interact_rect.contains(row.rect.center()));
            }
            assert_eq!(frame(Some(Key::Enter)).1, Some(CASES.len() - 2));
            assert!(!ComboBox::is_open(&ctx, button));
            assert!(ctx.memory(|m| m.has_focus(button)));
        }
    }
    #[test]
    fn every_row_in_both_long_forecast_menus_can_be_selected_on_a_short_screen() {
        for study in [
            twin_explain::case::Study::Flow,
            twin_explain::case::Study::Compare,
        ] {
            let list = study.cases();
            assert_eq!(list.len(), 46);
            assert_eq!(list.last(), Some(&"retry-uncertain"));
            let ctx = Context::default();
            let frame = |selected, keys: &[Key]| {
                let mut input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(460., 270.))),
                    ..Default::default()
                };
                input
                    .viewports
                    .get_mut(&ViewportId::ROOT)
                    .unwrap()
                    .native_pixels_per_point = Some(1.5);
                for &key in keys {
                    press(&mut input, key, Modifiers::NONE);
                }
                let mut button = Id::NULL;
                let mut picked = None;
                let _ = ctx.run(input, |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.add_space(126.);
                        button = ui.make_persistent_id(Id::new("cases"));
                        picked = choose(
                            ui,
                            "cases",
                            113.,
                            "All 46 cases",
                            list.len(),
                            Some(selected),
                            |i| list[i].to_owned(),
                        )
                        .or(picked);
                    });
                });
                (button, picked)
            };
            let (button, _) = frame(0, &[]);
            for target in 0..list.len() {
                let prior = target.saturating_sub(1);
                ctx.memory_mut(|m| m.request_focus(button));
                assert_eq!(frame(prior, &[Key::Enter]).1, None);
                for _ in 0..3 {
                    frame(prior, &[]);
                }
                let key = if target == 0 {
                    Key::Home
                } else {
                    Key::ArrowDown
                };
                assert_eq!(frame(prior, &[key]).1, None);
                for _ in 0..5 {
                    frame(prior, &[]);
                }
                let focus = ctx.memory(|m| m.focused()).unwrap();
                let row = ctx.read_response(focus).unwrap();
                assert!(
                    row.interact_rect.contains(row.rect.center()),
                    "{} row {}",
                    study.label(),
                    target + 1
                );
                assert_eq!(frame(prior, &[Key::Enter]).1, Some(target));
                assert!(!ComboBox::is_open(&ctx, button));
            }
        }
    }
}
