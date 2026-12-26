//! Complete JSON profiles. Split large inputs on UTF-8 boundaries so an
//! ordinary edit does not lay out an entire megabyte on every paint.
use super::*;
use twin_scale::MAX_INPUT;

const PART: usize = 16 * 1024;

fn field_id() -> Id {
    Id::new("s5-draft-body")
}

pub(super) fn forget(ctx: &Context) {
    let id = field_id();
    // Reset the undo buffer as well as the visible string. In particular,
    // Ctrl+Z in a later document must never restore a previous draft.
    egui::text_edit::TextEditState::default().store(ctx, id);
    ctx.memory_mut(|m| m.surrender_focus(id));
}

fn parts(mut text: &str) -> Vec<String> {
    let mut output = Vec::new();
    while text.len() > PART {
        let mut end = PART;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if let Some(line) = text[..end].rfind('\n')
            && line >= PART / 2
        {
            end = line + 1;
        }
        output.push(text[..end].to_owned());
        text = &text[end..];
    }
    output.push(text.to_owned());
    output
}

pub(super) struct Original {
    pub case: Arc<Case>,
    pub prior: Option<Arc<Case>>,
}

pub(super) struct Draft {
    pub original: Original,
    chunks: Vec<String>,
    active: usize,
    focus: bool,
    reset_scroll: bool,
    paste_rejected: bool,
}

impl Draft {
    pub(super) fn new(case: Arc<Case>, prior: Option<Arc<Case>>) -> Self {
        Self {
            chunks: parts(&case.input),
            original: Original { case, prior },
            active: 0,
            focus: true,
            reset_scroll: true,
            paste_rejected: false,
        }
    }

    pub(super) fn bytes(&self) -> String {
        self.chunks.concat()
    }

    fn size(&self) -> usize {
        self.chunks.iter().map(String::len).sum()
    }

    fn edit_budget(&self) -> usize {
        MAX_INPUT.saturating_sub(self.size() - self.chunks[self.active].len())
    }

    pub(super) fn can_review(&self) -> bool {
        !self.paste_rejected && (1..=MAX_INPUT).contains(&self.size())
    }

    fn change_part(&mut self, ctx: &Context, index: usize) {
        forget(ctx);
        self.active = index;
        self.focus = true;
        self.reset_scroll = true;
    }

    // Report an actual edit or an explicit reset so a stale review error can clear.
    pub(super) fn show(&mut self, ui: &mut Ui, event: &mut Option<Action>) -> bool {
        let mut changed = false;
        // A paste larger than the space left even after replacing the
        // entire active part cannot fit. Refuse the whole event before
        // egui lays it out. The authoritative review still checks bytes.
        if ui.memory(|m| m.has_focus(field_id())) {
            let available = self.edit_budget();
            ui.input_mut(|input| {
                input.events.retain(|event| {
                    let refused = matches!(event, Event::Paste(text) if text.len() > available);
                    self.paste_rejected |= refused;
                    !refused
                });
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(headline("Edit profile", 23.));
            badge(ui, "Unreviewed draft", AMBER, WARM);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(self.can_review(), |ui| {
                    if action(ui, "Review changes", true)
                        .on_hover_text("Evaluate all parts together in memory    Ctrl+Enter")
                        .clicked()
                    {
                        *event = Some(Action::Apply);
                    }
                });
                if action(ui, "Cancel edit", false)
                    .on_hover_text("Discard this draft and return to the last review")
                    .clicked()
                {
                    *event = Some(Action::Cancel);
                }
                if action(ui, "Reset text", false)
                    .on_hover_text("Restore the whole original profile and keep editing")
                    .clicked()
                {
                    self.chunks = parts(&self.original.case.input);
                    changed = true;
                    self.paste_rejected = false;
                    self.change_part(ui.ctx(), 0);
                }
            });
        });
        ui.label(body("Edit synthetic values only. Review changes reads this draft in memory. Save input writes a new file after review."));
        if self.paste_rejected {
            ui.label(
                headline(
                    "Paste too large. No text was inserted. Edit or reset the draft to continue.",
                    14.,
                )
                .color(RED),
            );
        } else if !self.can_review() {
            ui.label(
                headline(
                    "Use 1 to 1,048,576 UTF-8 bytes. Shorten oversized text or reset the draft.",
                    14.,
                )
                .color(RED),
            );
        }
        card().inner_margin(13).show(ui, |ui| {
            fill(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(caption("INPUT JSON"));
                ui.label(mono(format!("{} bytes", self.size())));
                if self.chunks.len() > 1 {
                    ui.separator();
                    let count = self.chunks.len();
                    if crate::accessibility::named(ui.add_enabled(self.active > 0, Button::new("Previous part")), "Previous part").clicked() {
                        self.change_part(ui.ctx(), self.active - 1);
                    }
                    ui.label(body(format!("Part {} of {count}", self.active + 1)));
                    if crate::accessibility::named(ui.add_enabled(self.active + 1 < count, Button::new("Next part")), "Next part").clicked() {
                        self.change_part(ui.ctx(), self.active + 1);
                    }
                }
            });
            if self.chunks.len() > 1 {
                ui.label(small("Large profile. Parts join exactly as shown with no extra line breaks. Select all and undo apply to this part only."));
            }
            ui.separator();
            let mut area = ScrollArea::vertical()
                .id_salt("s5-draft-scroll")
                .auto_shrink([false, false]);
            if std::mem::take(&mut self.reset_scroll) {
                area = area.vertical_scroll_offset(0.);
            }
crate::accessibility::region(
            area.show(ui, |ui| {
                let id = field_id();
                let width = (ui.available_width() - 12.).max(100.);
                let cap = self.edit_budget() + 1;
                let edit = ui.add(
                    TextEdit::multiline(&mut self.chunks[self.active])
                        .id(id)
                        .font(FontId::monospace(14.))
                        .lock_focus(false)
                        .frame(false)
                        .desired_width(width)
                        .desired_rows(12)
                        // An oversized paste cannot silently become a valid
                        // prefix. Leave it beyond the byte budget.
                        .char_limit(cap)
                        .hint_text("Paste a complete synthetic S5 JSON input"),
                );
crate::accessibility::edit(&edit, "Editable Scale profile");
                if edit.changed() {
                    changed = true;
                    self.paste_rejected = false;
                }
                if std::mem::take(&mut self.focus) {
                    edit.request_focus();
                }
}), ui, "Scale profile editor");
        });
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paging_is_lossless_even_mid_scalar_or_near_crlf() {
        let texts = [
            format!("{}é界{}", "x".repeat(PART - 1), "z".repeat(PART)),
            format!("{}\r\n{}", "x".repeat(PART - 3), "\r\n".repeat(PART)),
            "í".repeat(MAX_INPUT / 2),
        ];
        for text in texts {
            let split = parts(&text);
            assert!(split.iter().all(|part| part.len() <= PART));
            assert_eq!(split.concat(), text);
        }
    }
}
