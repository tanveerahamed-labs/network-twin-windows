//! QA-only framebuffer capture. Available only in the nonshipping instrumented desktop.
use crate::scale::Workspace;
use eframe::egui::{ColorImage, Context, Event, ViewportCommand};
use image::ImageEncoder;
use std::{fs, path::Path, time::Duration};
pub(super) struct Capture {
    kind: Option<&'static str>,
    frames: u16,
}
impl Capture {
    pub(super) fn select(ctx: &Context, view: &mut Workspace) -> Option<Self> {
        let name = std::env::var("S5_VIEW").ok()?;
        let slug = std::env::var("S5_SAMPLE").ok();
        let kind = if name == "inspect" {
            slug.filter(|key| view.inspect_stored(ctx, key))
                .map(|_| "inspect")
        } else if name == "room" {
            if let Some(key) = slug {
                view.select_stored(&key).then_some("room")
            } else {
                view.select_room();
                Some("room")
            }
        } else {
            twin_scale::KINDS
                .iter()
                .copied()
                .find(|&k| k == name)
                .and_then(|k| {
                    let id = twin_scale::examples(k)
                        .iter()
                        .find(|e| slug.as_ref().is_none_or(|q| q == e.0))?
                        .0;
                    view.select_example(ctx, k, id);
                    Some(k)
                })
        };
        Some(Self { kind, frames: 0 })
    }
    pub(super) fn frame(&mut self, ctx: &Context, view: &Workspace) {
        let Some(kind) = self.kind else {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        };
        if kind == "inspect" {
            match view.inspection_ready() {
                Some(true) => (),
                Some(false) => {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                    return;
                }
                None => {
                    ctx.request_repaint_after(Duration::from_millis(32));
                    return;
                }
            }
        }
        if view.ready() {
            self.frames += 1;
            if self.frames == 6 {
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            } else if self.frames > 6
                && let Some(frame) = ctx.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        Event::Screenshot { image, .. } => Some(image.clone()),
                        _ => None,
                    })
                })
            {
                if write_png(kind, &frame).is_err() {
                    eprintln!("S5 capture was not saved");
                }
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            if self.frames > 180 {
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
        }
        ctx.request_repaint_after(Duration::from_millis(32));
    }
}
fn write_png(kind: &str, screen: &ColorImage) -> anyhow::Result<()> {
    let base = Path::new(r"C:\NetworkTwin\Private\S5\validation");
    let cwd = std::env::current_dir()?;
    anyhow::ensure!(
        cwd.parent() == Some(base)
            && (matches!(kind, "room" | "inspect") || twin_scale::KINDS.contains(&kind)),
        "QA destination refused"
    );
    let actual = cwd.canonicalize()?;
    let root = base.canonicalize()?;
    anyhow::ensure!(
        root == Path::new(r"\\?\C:\NetworkTwin\Private\S5\validation")
            && actual.parent() == Some(root.as_path())
            && actual.file_name() == cwd.file_name(),
        "QA destination changed"
    );
    let pixels = screen
        .pixels
        .iter()
        .flat_map(|p| p.to_array())
        .collect::<Vec<_>>();
    let mut png = vec![];
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        &pixels,
        screen.width() as u32,
        screen.height() as u32,
        image::ExtendedColorType::Rgba8,
    )?;
    use std::io::Write;
    let mut file = fs::File::create_new(actual.join(format!("s5-{kind}.png")))?;
    file.write_all(&png)?;
    file.sync_all()?;
    Ok(())
}
