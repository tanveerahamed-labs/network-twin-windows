//! Inert text view, intentionally separate from the technical inspection.
use super::*;
pub(super) struct Plain {
    pub data: Arc<twin_runtime::text_capture::Capture>,
    pub row: u32,
}
impl App {
    pub(super) fn plain_view(&mut self, ctx: &Context) {
        let Some(page) = self.plain.as_mut() else {
            return;
        };
        let mut close = false;
        let mut save = None;
        let info = page.data.receipt();
        TopBottomPanel::top("text_header")
            .frame(Frame::new().fill(NAVY).inner_margin(21))
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    emblem(ui);
                    ui.label(headline("Unbound text", 20.).color(WHITE));
                    badge(ui, "No network facts", AMBER, WARM);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add_enabled_ui(self.work.is_none(), |ui| {
                            if action(ui, "Back to inspection", true).clicked() {
                                close = true;
                            }
                            if action(ui, "Archive a copy…", false).clicked() {
                                save = picker().set_file_name("Text-evidence").save_file();
                            }
                        });
                    });
                });
            });
        SidePanel::right("text_pointer")
            .exact_width(335.)
            .resizable(false)
            .frame(Frame::new().fill(WHITE).inner_margin(18))
            .show(ctx, |ui| {
                ui.label(caption("ORIGINAL LOCATION"));
                let span = &info.lines[page.row as usize - 1];
                ui.label(headline(format!("Line {}", page.row), 20.));
                ui.label(mono(format!("Bytes [{}, {})", span.start, span.end)));
                ui.add_space(8.);
                crate::accessibility::region(
                    ScrollArea::vertical().id_salt("text_cell").show(ui, |ui| {
                        ui.add(
                            Label::new(mono(page.data.line(page.row).unwrap_or_default()))
                                .wrap()
                                .selectable(true),
                        );
                        ui.separator();
                        ui.label(caption("SOURCE · SHA-256"));
                        ui.add(Label::new(mono(&info.sha256)).wrap().selectable(true));
                    }),
                    ui,
                    "Text selection",
                );
            });
        CentralPanel::default().frame(Frame::new().fill(PAPER).inner_margin(22)).show(ctx,|ui|{
       ui.label(headline("Plain-text preview",25.));
       ui.label(body(format!("{} lines  ·  {} bytes  ·  UTF-8",info.lines.len(),info.bytes)));
       ui.label(small("This file has no assigned role. Archiving preserves its bytes and line locations separately from Orders."));
       if let Some((status,bad))=&self.status{ui.label(body(status).color(if *bad{RED}else{BRAND}));}
       if self.work.is_some(){ui.spinner();}
       ui.add_space(12.);
       crate::accessibility::region(ScrollArea::vertical().id_salt(("plain_rows",&info.sha256)).show_rows(ui,26.,info.lines.len(),|ui,range|{
         for i in range{
            let n=i as u32+1;
            let value=page.data.line(n).unwrap_or_default().replace('\t',"  ");
            let width=((ui.available_width()-88.)/9.).clamp(10.,120.)as usize;
            if ui.selectable_label(page.row==n,mono(format!("{n:>6}   {}",ellipsis(&value,width)))).clicked(){page.row=n;}
         }
       }),ui,"Source lines");
    });
        if close {
            self.plain = None;
            self.status = None;
            return;
        }
        if let Some(path) = save {
            let data = page.data.clone();
            self.queue(Job::Archive(data, path), ctx);
        }
    }
}
