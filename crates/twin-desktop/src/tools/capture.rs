//! Isolated application-owned capture harness. Compiled only for local QA.
//! Both the PNG and the displayed state are written once to a new test folder.
use super::*;
use eframe::egui::{Event, ViewportCommand};
use image::ImageEncoder;
use std::fs::File;

const TEST_ROOT: &str = r"C:\NetworkTwin\Private\S3\R6";
pub(super) struct Probe {
    action: String,
    folder: PathBuf,
    frame: u32,
    followup: bool,
}
fn path(name: &str, default: &str) -> PathBuf {
    let p = std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap().join(default));
    let allowed = Path::new(TEST_ROOT).canonicalize().unwrap();
    assert!(
        p.is_absolute()
            && p.starts_with(TEST_ROOT)
            && p.canonicalize().unwrap().starts_with(&allowed)
    );
    p
}
impl Panel {
    pub(super) fn initialize_probe(&mut self, ctx: &Context) -> bool {
        let Ok(label) = std::env::var("S3_TOOL_VIEW") else {
            return false;
        };
        let folder = std::env::current_dir().unwrap();
        assert_eq!(
            folder.parent().unwrap(),
            Path::new(TEST_ROOT).join("validation")
        );
        let (task, variant) = label.split_once('.').unwrap();
        self.probe = Some(Probe {
            action: task.into(),
            folder,
            frame: 0,
            followup: true,
        });
        match task {
            "open" | "restore" | "compare" => {
                self.version = variant.parse().unwrap();
                self.open_history(ctx, path("S3_QA_BOOK", "review"));
            }
            "coverage" => self.coverage(
                ctx,
                path("S3_QA_LEFT", "left"),
                path("S3_QA_RIGHT", "right"),
            ),
            "trust" => self.trust(ctx, std::env::current_dir().unwrap().join("profile")),
            "input" => {
                let input = path("S3_QA_INPUT", "source.json");
                let sheet = if variant == "assets" {
                    Some(path("S3_QA_SHEET", "assets.xlsx"))
                } else {
                    None
                };
                self.run(ctx, false, move |stop| {
                    let s = Session::load(&input, sheet.as_deref(), stop)?;
                    Ok(Finished::study(Opened::new(s, "Local study".into(), None)?))
                });
            }
            _ => {
                let s = Study::parse(task).unwrap();
                let name = s.cases().iter().copied().find(|x| *x == variant).unwrap();
                self.example(ctx, s, name);
            }
        }
        true
    }
    pub(super) fn capture(&mut self, ctx: &Context) {
        if self.probe.is_none() || self.pending.is_some() {
            return;
        }
        assert!(self.error.is_none(), "failed view {:?}", self.error);
        if let Page::Study(r) = &self.page
            && self.probe.as_ref().unwrap().followup
        {
            let page = Arc::clone(r);
            let probe = self.probe.as_mut().unwrap();
            probe.followup = false;
            match probe.action.as_str() {
                "compare" => {
                    let saved = page.session.stored().unwrap();
                    assert!(saved.position.number > 1);
                    self.compare(ctx, &page, &saved.folder, Some(saved.position.number - 1));
                    return;
                }
                "restore" => {
                    let source = path("S3_QA_REPLACEMENT", "replacement.json");
                    self.run(ctx, false, move |stop| {
                        let replacement = Session::load(&source, None, stop)?;
                        let next = page.session.replace_inventory(&replacement, stop)?;
                        let mut result = page.replace(next)?;
                        result.name = "Restored selection".into();
                        Ok(Finished::study(result))
                    });
                    return;
                }
                _ => {}
            }
        }
        let probe = self.probe.as_mut().unwrap();
        probe.frame += 1;
        if probe.frame == 6 {
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
        }
        if let Some(screen) = ctx.input(|i| {
            i.events.iter().find_map(|e| {
                if let Event::Screenshot { image, .. } = e {
                    Some(image.clone())
                } else {
                    None
                }
            })
        }) {
            let snapshot = match &self.page {
                Page::Study(p) => {
                    let view = p.session.view(p.zone_request.as_deref()).unwrap();
                    serde_json::json!({"view":view,"comparison":p.comparison,"name":p.name})
                }
                Page::Coverage(Some(v)) => serde_json::json!({"coverage":v}),
                Page::Trust(Some(v)) => serde_json::json!({"trust":v}),
                _ => panic!("capture with no result"),
            };
            let bytes = screen
                .pixels
                .iter()
                .flat_map(|p| p.to_array())
                .collect::<Vec<_>>();
            image::codecs::png::PngEncoder::new(
                File::create_new(probe.folder.join("screen.png")).unwrap(),
            )
            .write_image(
                &bytes,
                screen.width() as u32,
                screen.height() as u32,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
            serde_json::to_writer(
                File::create_new(probe.folder.join("display.json")).unwrap(),
                &snapshot,
            )
            .unwrap();
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if probe.frame > 220 {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_millis(32));
    }
}
