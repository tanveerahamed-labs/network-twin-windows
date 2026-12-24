//! Only byte slices from a completed Review are displayed here. A field
//! can contain the entire input, so bound text shaping to one UTF-8 page.
use super::*;

const PAGE: usize = 2048;

pub(super) fn evidence(
    ui: &mut Ui,
    report: &Report,
    raw: &[u8],
    finding: &Finding,
    witness: &mut usize,
    page: &mut usize,
) {
    let count = finding.witnesses.len();
    if count == 0 {
        ui.label(body(
            "This finding cites no source fields. The full input is available under Record.",
        ));
        return;
    }
    *witness = (*witness).min(count - 1);
    let before = *witness;
    ui.horizontal(|ui| {
        ui.label(caption("SOURCE"));
        ui.label(small(format!("{} of {count}", *witness + 1)));
        if count > 1 {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                if arrow(ui, true, "Next reference").clicked() {
                    *witness = (*witness + 1) % count;
                }
                if arrow(ui, false, "Previous reference").clicked() {
                    *witness = (*witness + count - 1) % count;
                }
            });
        }
    });
    if count > 1 {
        let selector = ComboBox::from_id_salt(("s4-witness", &finding.id))
            .width(ui.available_width() - 3.)
            .selected_text(mono(&finding.witnesses[*witness]).color(INK))
            .truncate()
            .show_ui(ui, |ui| {
                for (i, pointer) in finding.witnesses.iter().enumerate() {
                    ui.selectable_value(
                        witness,
                        i,
                        mono(format!("{}    {pointer}", i + 1)).color(INK),
                    );
                }
            });
        crate::accessibility::edit(&selector.response, "Evidence witness");
    } else {
        ui.add(
            Label::new(mono(&finding.witnesses[0]).color(INK))
                .wrap()
                .selectable(true),
        );
    }
    if before != *witness {
        *page = 0;
    }
    let pointer = &finding.witnesses[*witness];
    let Some(anchor) = report.anchors.iter().find(|a| &a.pointer == pointer) else {
        ui.label(body("This pointer has no verified byte range.").color(RED));
        return;
    };
    ui.add(
        Label::new(small(format!(
            "Line {}  ·  byte column {}  ·  bytes [{}, {})",
            anchor.line, anchor.column, anchor.start, anchor.end
        )))
        .wrap(),
    )
    .on_hover_text(
        "Line and byte column start at 1. File bytes start at 0 and exclude the end offset.",
    );
    let Some(bytes) = raw.get(anchor.start as usize..anchor.end as usize) else {
        ui.label(body("The reference is outside this input.").color(RED));
        return;
    };
    raw_view(ui, bytes, anchor.start as usize, page);
    ui.label(caption("FIELD SHA-256"));
    ui.add(Label::new(mono(&anchor.sha256)).wrap().selectable(true));
}

pub(super) fn record(ui: &mut Ui, report: &Report, raw: &[u8], page: &mut usize) {
    ui.label(headline("Scope", 16.));
    ui.add(Label::new(body(&report.scope)).wrap().selectable(true));
    ui.label(caption("LOCAL REVIEW"));
    ui.add(
        Label::new(mono(format!(
            "{}  ·  v{}\n{} bytes  ·  {} source ranges",
            report.format,
            report.version,
            report.bytes,
            report.anchors.len()
        )))
        .wrap()
        .selectable(true),
    );
    for (label, digest) in [
        ("INPUT SHA-256", &report.source),
        ("READER SHA-256", &report.reader),
        ("REPORT DIGEST", &report.digest),
    ] {
        ui.label(caption(label));
        ui.add(Label::new(mono(digest)).wrap().selectable(true));
    }
    ui.separator();
    ui.label(headline("Original input", 16.));
    raw_view(ui, raw, 0, page);
}

fn raw_view(ui: &mut Ui, bytes: &[u8], offset: usize, page: &mut usize) {
    let pages = bytes.len().div_ceil(PAGE).max(1);
    *page = (*page).min(pages - 1);
    if pages > 1 {
        ui.horizontal(|ui| {
            ui.add_enabled_ui(*page > 0, |ui| {
                if arrow(ui, false, "Previous byte range").clicked() {
                    *page = page.saturating_sub(1);
                }
            });
            ui.label(small("Page"));
            let mut n = *page + 1;
            if crate::accessibility::named(
                ui.add(DragValue::new(&mut n).range(1..=pages)),
                "Evidence page",
            )
            .changed()
            {
                *page = n.saturating_sub(1).min(pages - 1);
            }
            ui.label(small(format!("of {pages}")));
            ui.add_enabled_ui(*page + 1 < pages, |ui| {
                if arrow(ui, true, "Next byte range").clicked() {
                    *page += 1;
                }
            });
        });
    }
    let Some((start, text)) = page_text(bytes, *page) else {
        ui.label(body("The selected range is unavailable as UTF-8.").color(RED));
        return;
    };
    if pages > 1 {
        ui.label(small(format!(
            "Showing file bytes [{}, {})",
            offset + start,
            offset + start + text.len()
        )));
    }
    Frame::new()
        .fill(PAPER)
        .corner_radius(7)
        .inner_margin(10)
        .show(ui, |ui| {
            fill(ui);
            ui.add(Label::new(mono(text).color(INK)).wrap().selectable(true));
        });
}

// Align both sides independently to the preceding scalar boundary. Following
// pages then concatenate to the exact original bytes, even for multibyte text.
fn page_text(bytes: &[u8], page: usize) -> Option<(usize, &str)> {
    let align = |mut n: usize| {
        while n > 0 && bytes.get(n).is_some_and(|b| b & 0xc0 == 0x80) {
            n -= 1;
        }
        n
    };
    let offset = page.checked_mul(PAGE)?;
    let start = align(offset);
    let end = align(offset.saturating_add(PAGE).min(bytes.len()));
    let data = std::str::from_utf8(bytes.get(start..end)?).ok()?;
    Some((start, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_page_boundaries_never_drop_or_duplicate_evidence() {
        for size in [PAGE - 1, PAGE, PAGE + 1, 2 * PAGE - 1] {
            let original = format!(
                "{}🠒{}µ{}",
                "a".repeat(size),
                "中".repeat(PAGE),
                "β".repeat(PAGE)
            );
            let mut rendered = String::new();
            for i in 0..original.len().div_ceil(PAGE) {
                let (start, data) = page_text(original.as_bytes(), i).unwrap();
                assert_eq!(rendered.len(), start);
                assert!(data.len() <= PAGE + 3);
                rendered.push_str(data);
            }
            assert_eq!(rendered, original);
        }
        assert!(page_text(&[0x80], 0).is_none());
        assert!(page_text(b"ok", usize::MAX).is_none());
    }
}
