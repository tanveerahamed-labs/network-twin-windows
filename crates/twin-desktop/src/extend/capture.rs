//! Optional internal QA of the ordinary interactive view. No build without
//! "capture" has a screenshot route or reads the S4 capture variables.
use super::*;
use image::ImageEncoder;
use std::{fs, path::Path, time::Duration};

pub(super) struct Capture {
    example: Option<(&'static str, &'static str)>,
    frames: u16,
}

impl Capture {
    pub(super) fn from_env() -> Option<Self> {
        let kind = std::env::var_os("S4_VIEW")?;
        let slug = std::env::var_os("S4_SAMPLE");
        let example = nav::STUDIES
            .into_iter()
            .find(|study| Some(*study) == kind.to_str())
            .and_then(|study| {
                examples(study)
                    .iter()
                    .find(|entry| slug.as_ref().is_none_or(|s| Some(entry.0) == s.to_str()))
                    .map(|entry| (study, entry.0))
            });
        Some(Self { example, frames: 0 })
    }

    pub(super) fn request(&self) -> Request {
        self.example.map_or_else(
            || first_example(nav::STUDIES[0]),
            |(kind, slug)| Request::Example(kind, slug),
        )
    }

    pub(super) fn frame(&mut self, ctx: &Context, current: Option<&Applied>) {
        let (Some((kind, slug)), Some(item)) = (self.example, current) else {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        };
        if item.review.report().kind != kind
            || item.origin != Origin::Example(slug)
            || self.frames >= 180
        {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        self.frames += 1;
        if self.frames == 4 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        } else if self.frames > 4
            && let Some(screen) = ctx.input(|input| {
                input.events.iter().find_map(|event| match event {
                    Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            })
        {
            // The PNG is the receipt. A missing file signals failure to the
            // harness. Never replace an earlier capture or expose the path.
            if write_png(kind, &screen).is_err() {
                eprintln!("S4 desktop capture was not saved");
            }
            self.frames = 180;
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(32));
    }
}

fn write_png(kind: &str, screen: &ColorImage) -> anyhow::Result<()> {
    let base = Path::new(r"C:\NetworkTwin\Private\S4\G1\validation");
    let cwd = std::env::current_dir()?;
    anyhow::ensure!(
        cwd.parent() == Some(base) && nav::STUDIES.contains(&kind),
        "QA destination refused"
    );
    let actual = cwd.canonicalize()?;
    let root = base.canonicalize()?;
    anyhow::ensure!(
        root == Path::new(r"\\?\C:\NetworkTwin\Private\S4\G1\validation")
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
    let mut file = fs::File::create_new(actual.join(format!("s4-{kind}.png")))?;
    file.write_all(&png)?;
    file.sync_all()?;
    Ok(())
}
