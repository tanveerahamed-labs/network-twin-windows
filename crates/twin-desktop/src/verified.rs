//! Separate, ephemeral display for independent T1 transfers. No Draft,
//! bookmark, ordinary evidence, cached answer or export flows into this view.
use super::*;
use std::path::Path;
use std::sync::mpsc::TryRecvError;
use twin_runtime::replay::{self, Checked, Review};

const READY: &str = "Select an exercise or choose a bundle and a separate authority folder.";
const HELD: &str =
    "Verification held. Check the selected profile, permissions and validity window.";
struct Pending {
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<anyhow::Result<Review>>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[derive(Clone, Copy)]
enum Choose {
    Account,
    Bundle,
    Authority,
}
pub(super) struct Viewer {
    choose: Option<(Choose, bool)>,
    active: bool,
    limited_only: bool,
    reader: Audience,
    form: Form,
    profile: Option<PathBuf>,
    bundle: Option<PathBuf>,
    authority: Option<PathBuf>,
    pending: Option<Pending>,
    review: Option<Review>,
    message: &'static str,
    evidence: Option<(Role, u32)>,
}
pub(super) fn base_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_owned))
        .unwrap_or_default()
}
#[cfg(windows)]
pub(super) fn profile() -> PathBuf {
    #[cfg(feature = "capture")]
    if std::env::var_os("S1_CAPTURE_CASE").is_some() {
        return std::env::current_dir().expect("QA working folder");
    }
    PathBuf::from(r"C:\NetworkTwin\Private\S1\R2\training-ledger")
}
pub(super) fn checked_profile(path: Option<&Path>) -> anyhow::Result<PathBuf> {
    let path = path.ok_or_else(|| anyhow::anyhow!("select a private training profile"))?;
    #[cfg(target_os = "linux")]
    {
        twin_runtime::input::private_directory(path)
    }
    #[cfg(windows)]
    {
        Ok(path.to_owned())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = path;
        anyhow::bail!("unsupported desktop platform")
    }
}

#[cfg(not(windows))]
pub(super) fn configured_profile() -> Option<PathBuf> {
    let path = std::env::var_os("TWIN_PROFILE")?;
    checked_profile(Some(Path::new(&path))).ok()
}
impl Viewer {
    pub(super) fn new(limited_only: bool) -> Self {
        Self {
            choose: None,
            active: limited_only,
            limited_only,
            reader: Audience::Limited,
            form: Form::Derived,
            #[cfg(windows)]
            profile: Some(profile()),
            #[cfg(not(windows))]
            profile: configured_profile(),
            bundle: None,
            authority: None,
            pending: None,
            review: None,
            message: READY,
            evidence: None,
        }
    }
    pub(super) fn current_profile(&self) -> Option<PathBuf> {
        self.profile.clone()
    }
    pub(super) fn visible(&self) -> bool {
        self.active
    }
    pub(super) fn enter(&mut self) {
        self.active = true;
        self.reset();
    }
    fn reset(&mut self) {
        self.choose = None;
        self.evidence = None;
        self.pending = None;
        self.review = None;
        self.message = READY;
        self.bundle = None;
        self.authority = None;
    }
    fn pick(&mut self, what: Choose, ctx: &Context) {
        self.review = None;
        self.message = READY;
        self.choose = Some((what, false));
        ctx.request_repaint();
    }
    fn select_account(&mut self, path: PathBuf) {
        self.profile = checked_profile(Some(&path)).ok();
        if self.profile.is_none() {
            self.message = "Choose an existing, private profile directory owned by you (0700).";
        }
    }
    fn service_picker(&mut self, ctx: &Context) {
        if let Some((what, presented)) = self.choose.take() {
            // The previous frame may already contain results. Submit a complete
            // clean frame before the modal dialog can suspend the main thread.
            if !presented {
                self.choose = Some((what, true));
                ctx.request_repaint();
                return;
            }
            if let Some(p) = picker().pick_folder() {
                match what {
                    Choose::Account => self.select_account(p),
                    Choose::Authority => self.authority = Some(p),
                    Choose::Bundle => self.bundle = Some(p),
                }
            }
        }
    }
    fn start(&mut self, ctx: &Context) {
        let (Some(bundle), Some(authority)) = (self.bundle.clone(), self.authority.clone()) else {
            return;
        };
        self.review = None;
        self.evidence = None;
        let (tx, rx) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let profile = self.profile.clone();
        let scope = self.reader;
        let form = self.form;
        let paint = ctx.clone();
        std::thread::spawn(move || {
            let result = checked_profile(profile.as_deref()).and_then(|profile| {
                replay::verify(
                    replay::Request {
                        bundle: &bundle,
                        authority: &authority,
                        profile: &profile,
                        scope,
                        form,
                        workers: 4,
                    },
                    &flag,
                )
            });
            let _ = tx.send(result);
            paint.request_repaint();
        });
        self.pending = Some(Pending { stop, rx });
        self.message = "Verifying signatures and reconstructing the permitted evidence…";
    }
    pub(super) fn sample(&mut self, ctx: &Context, name: &str, scope: Audience, form: Form) {
        self.reset();
        self.active = true;
        if self.limited_only && scope != Audience::Limited {
            self.message = HELD;
            return;
        }
        self.reader = scope;
        self.form = form;
        let root = base_dir().join("examples/t1").join(name);
        self.bundle = Some(root.join("bundle"));
        self.authority = Some(root.join("authority"));
        self.start(ctx);
    }
    fn poll(&mut self, ctx: &Context) {
        if let Some(p) = &self.pending {
            match p.rx.try_recv() {
                Ok(_) if p.stop.load(Ordering::Acquire) => {
                    self.reset();
                    self.message = "Verification cancelled. No answer applied.";
                }
                Ok(Ok(value)) => {
                    self.pending = None;
                    self.review = Some(value);
                    self.message = "";
                }
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(50)),
                _ => {
                    self.pending = None;
                    self.review = None;
                    self.message = HELD;
                }
            }
        }
    }
    fn controls(&mut self, ui: &mut Ui) {
        ui.label(caption("LOCAL SAMPLES").color(LIGHT));
        ui.add_space(5.);
        for (name, label, aud, form) in [
            (
                "x10-limited",
                "Limited membership",
                Audience::Limited,
                Form::Derived,
            ),
            (
                "n7001-derived",
                "New member · derived",
                Audience::Full,
                Form::Derived,
            ),
            (
                "n7001-original",
                "New member · original",
                Audience::Full,
                Form::Original,
            ),
            (
                "x01-intake",
                "Answer-free intake",
                Audience::Full,
                Form::Intake,
            ),
            (
                "x05-closed",
                "Confirmed empty",
                Audience::Full,
                Form::Derived,
            ),
            ("x13-open", "Empty file only", Audience::Full, Form::Derived),
        ] {
            if self.limited_only && aud != Audience::Limited {
                continue;
            }
            let selected = self
                .bundle
                .as_ref()
                .is_some_and(|p| p.ends_with(Path::new(name).join("bundle")));
            if nav(ui, label, selected).clicked() {
                self.sample(ui.ctx(), name, aud, form)
            }
        }
        ui.add_space(18.);
        ui.label(caption("PRIVATE LOCAL STATE").color(LIGHT));
        ui.label(small("The clock and withdrawal record stays outside the transfer.").color(LIGHT));
        ui.add_space(6.);
        if nav(ui, "Choose profile folder…", false)
            .on_hover_text(
                self.profile
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "No valid private profile".into()),
            )
            .clicked()
        {
            self.pick(Choose::Account, ui.ctx());
        }
    }
    fn options(&mut self, ui: &mut Ui) {
        card().show(ui, |ui| {
            fill(ui);
            ui.label(caption("VERIFY OTHER TRAINING FILES"));
            if !self.limited_only {
                let was = (self.reader, self.form);
                ui.horizontal_wrapped(|ui| {
                    ui.radio_value(&mut self.reader, Audience::Limited, "Reader2 · limited");
                    ui.radio_value(&mut self.reader, Audience::Full, "Reader1 · full");
                    if self.reader == Audience::Full {
                        ui.separator();
                        for (f, name) in [
                            (Form::Derived, "Derived"),
                            (Form::Original, "Original"),
                            (Form::Intake, "Intake"),
                        ] {
                            ui.radio_value(&mut self.form, f, name);
                        }
                    } else {
                        self.form = Form::Derived;
                    }
                });
                if was != (self.reader, self.form) {
                    self.reset()
                }
            }
            ui.horizontal_wrapped(|ui| {
                if action(
                    ui,
                    if self.bundle.is_some() {
                        "Bundle selected…"
                    } else {
                        "Choose bundle…"
                    },
                    false,
                )
                .clicked()
                {
                    self.pick(Choose::Bundle, ui.ctx());
                }
                if action(
                    ui,
                    if self.authority.is_some() {
                        "Authority selected…"
                    } else {
                        "Choose authority…"
                    },
                    false,
                )
                .clicked()
                {
                    self.pick(Choose::Authority, ui.ctx());
                }
                let ready = self.bundle.is_some() && self.authority.is_some();
                if ui
                    .add_enabled_ui(ready, |ui| action(ui, "Verify", true))
                    .inner
                    .clicked()
                {
                    self.start(ui.ctx());
                }
                if tab(ui, "Clear", false).clicked() {
                    self.reset()
                }
            });
        });
    }
    pub(super) fn show(&mut self, ctx: &Context) {
        self.service_picker(ctx);
        self.poll(ctx);
        SidePanel::left("signed-navigation")
            .resizable(false)
            .exact_width(226.)
            .frame(Frame::new().fill(NAVY).inner_margin(17))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    emblem(ui);
                    ui.label(headline("Network Twin", 17.).color(WHITE));
                });
                ui.add_space(19.);
                if !self.limited_only
                    && self.pending.is_none()
                    && nav(ui, "←  Workspace", false).clicked()
                {
                    self.reset();
                    self.active = false;
                }
                ui.add_space(24.);
                ui.add_enabled_ui(self.pending.is_none(), |ui| self.controls(ui));
                ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                    ui.label(small("Training domain  ·  T1").color(MINT));
                });
            });
        CentralPanel::default().frame(Frame::new().fill(PAPER).inner_margin(Margin::symmetric(22,19))).show(ctx,|ui|{
      crate::accessibility::region(ScrollArea::vertical().id_salt("transfer-review").show(ui,|ui|{
        ui.label(headline("Signed evidence",28.));
        ui.label(body("Synthetic training only. The reader verifies the package, source authority and audience grant separately."));
        ui.add_space(12.);
        if let Some(review)=&self.review{
           match review.disclose(){
            Ok(data)=>{Self::report(ui,&data,&mut self.evidence);ctx.request_repaint_after(Duration::from_millis(400));}
            Err(_)=>{self.review=None;self.message=HELD;}
           }
        }
        if !self.message.is_empty(){
            ui.add_space(9.);
            ui.horizontal_wrapped(|ui|{
              if self.pending.is_some(){ui.spinner();}
              ui.label(body(self.message).color(if self.message==HELD{RED}else{INK}));
              if let Some(p)=&self.pending&&action(ui,"Cancel",false).clicked(){
                p.stop.store(true,Ordering::Release);self.message="Cancellation requested. Waiting for the reader to stop…";
              }
            });
        }
        ui.add_space(13.);
        ui.add_enabled_ui(self.pending.is_none(),|ui|self.options(ui));
      }),ui,"Signed evidence review");
    });
    }
    fn report(ui: &mut Ui, report: &Checked<'_>, evidence: &mut Option<(Role, u32)>) {
        card().show(ui,|ui|{
      fill(ui);
      ui.horizontal_wrapped(|ui|{
        badge(ui,"3 signatures verified",BRAND,ICE);
        badge(ui,report.audience,BRAND,ICE);
        badge(ui,report.purpose,BRAND,ICE);
        ui.label(small(format!("{}  ·  {} units",report.view.title(),report.work.prefix)));
      });
      ui.add_space(4.);
      ui.label(headline(if report.result_matched==Some(true){"Recomputed answer matches the signed result"}else{"Computed locally from an answer-free intake"},19.));
      ui.label(body(if report.purpose=="original"{"Reparsed the supplied CSV objects and matched every role and classification."}else{"The answer comes from the supplied typed roles. Original CSV classification is unverified."}));
      ui.add_space(9.);
      ui.label(small(format!("{} UTC   ·   Knowledge cutoff {} UTC",DATE,clock(report.view.cutoff))));
      for (role,why) in &report.view.omissions{ui.label(small(format!("{} omitted · {}",role.human(),why)).color(AMBER));}
      Grid::new("granted-answers").num_columns(4).min_col_width(78.).spacing([16.,8.]).show(ui,|ui|{
        for f in &report.view.answers{
         ui.label(small(if f.name=="events"{"09:00 UTC"}else{"10:00 UTC"}));ui.label(body(field_label(&f.name)));
         chip(ui,f.state);
         ui.label(headline(ellipsis(&describe(f),54),14.)).on_hover_text(format!("{}\n{} references · {}",f.explanation,f.witnesses.len(),f.witnesses.iter().take(14).cloned().collect::<Vec<_>>().join(", ")));
         ui.end_row();
        }
      });
      if let Some(issue)=&report.view.projection_issue{ui.label(body(format!("Compact replay unavailable · {issue}")).color(RED));}
      if report.view.scope==Audience::Full{ui.label(small("The earlier request has no established serving backend."));}
      for diag in report.view.join_diagnostics.iter().take(3){
        ui.label(body(format!("o1-{} · conflict · {}",diag.ordinal,join_label(diag.key))).color(RED));
      }
    });
        ui.add_space(10.);
        card().show(ui, |ui| {
            fill(ui);
            ui.label(caption("VERIFIED EVIDENCE"));
            ui.add(
                Label::new(mono(report.manifest_sha256))
                    .wrap()
                    .selectable(true),
            );
            ui.label(small(format!(
                "{} permitted roles  ·  {} workers started  ·  {} active at peak",
                report.view.sources.len(),
                report.work.workers_started,
                report.work.peak_active
            )));
            ui.collapsing("Inspect role receipts and stable references", |ui| {
                for (role, o) in &report.view.origin {
                    let sheet = &report.view.sources[role];
                    ui.label(small(format!(
                        "{}  ·  {}  ·  known {} UTC",
                        role.id(),
                        if o.closed {
                            "Closed enumeration"
                        } else {
                            "Open enumeration"
                        },
                        clock(o.known.unwrap_or(report.view.cutoff))
                    )));
                    if let Some((r, ordinal)) = *evidence
                        && r == *role
                        && let Some(row) = record_at(sheet, ordinal)
                    {
                        ui.label(headline(
                            format!("{} · {}", row.id(), time_label(row.time)),
                            16.,
                        ));
                        match &row.fact {
                            Fact::Frontend {
                                event,
                                src,
                                sport,
                                dst,
                                dport,
                                protocol,
                                realm,
                                bound,
                                ..
                            } => {
                                ui.label(body(format!(
                                    "{event} · {realm} · {protocol} · {}:{sport} → {}:{dport} · {}",
                                    std::net::Ipv4Addr::from(*src),
                                    std::net::Ipv4Addr::from(*dst),
                                    if *bound {
                                        "listener declared"
                                    } else {
                                        "unbound"
                                    }
                                )));
                            }
                            Fact::Listener {
                                dns,
                                vip,
                                protocol,
                                port,
                                realm,
                            } => {
                                ui.label(body(format!(
                                    "{dns} · {}:{port} · {protocol} · {realm}",
                                    std::net::Ipv4Addr::from(*vip)
                                )));
                            }
                            _ => {
                                ui.label(body(brief(row)));
                            }
                        }
                        let witnesses = report
                            .view
                            .answers
                            .iter()
                            .filter(|field| field.witnesses.binary_search(&row.id()).is_ok())
                            .map(|field| field_label(&field.name))
                            .collect::<Vec<_>>();
                        ui.label(small(format!(
                            "Contributes to · {}",
                            if witnesses.is_empty() {
                                "No active answer".into()
                            } else {
                                witnesses.join(", ")
                            }
                        )));
                        if report.purpose == "original" {
                            for (index, name) in r.header().split(',').enumerate() {
                                if let Some(span) = report.view.cell_span(r, ordinal, index) {
                                    ui.label(mono(format!(
                                        "{name}   [{}, {})",
                                        span.start, span.end
                                    )));
                                }
                            }
                        } else {
                            ui.label(small(
                                "Stable reference only. No original byte offsets were supplied.",
                            ));
                        }
                    }
                    ui.label(headline(
                        format!("{}  ·  {}  ·  {}", role.human(), o.revision, o.cut),
                        14.,
                    ));
                    ui.label(small(format!(
                        "{} admitted  ·  {} rejected  ·  {} duplicates",
                        sheet.counts.admitted, sheet.counts.rejected, sheet.counts.duplicates
                    )));
                    crate::accessibility::region(
                        ScrollArea::vertical()
                            .id_salt(("stable", report.manifest_sha256, role))
                            .max_height(154.)
                            .auto_shrink([false, true])
                            .show_rows(ui, 24., sheet.rows.len(), |ui, range| {
                                for row in &sheet.rows[range] {
                                    let label = event_conflict(report.view, *role, row.ordinal)
                                        .map_or_else(
                                            || brief(row),
                                            |why| format!("{} · {why}", brief(row)),
                                        );
                                    if ui
                                        .selectable_label(
                                            *evidence == Some((*role, row.ordinal)),
                                            body(format!(
                                                "{}    {}    {}",
                                                row.id(),
                                                ellipsis(&label, 46),
                                                time_label(row.time)
                                            )),
                                        )
                                        .on_hover_text(label)
                                        .clicked()
                                    {
                                        *evidence = Some((*role, row.ordinal));
                                    }
                                }
                            }),
                        ui,
                        "Verified rows",
                    );
                    if !sheet.diagnostics.is_empty() {
                        ui.collapsing(
                            format!("{} diagnostics · {}", role.id(), sheet.diagnostics.len()),
                            |ui| {
                                crate::accessibility::region(
                                    ScrollArea::vertical()
                                        .id_salt(("diags", role))
                                        .max_height(150.)
                                        .show_rows(
                                            ui,
                                            22.,
                                            sheet.diagnostics.len(),
                                            |ui, range| {
                                                for d in &sheet.diagnostics[range] {
                                                    ui.label(
                                                        small(format!(
                                                            "{role}-{}  ·  {}  ·  field {}",
                                                            d.ordinal, d.reason, d.key
                                                        ))
                                                        .color(AMBER),
                                                    );
                                                }
                                            },
                                        ),
                                    ui,
                                    "Evidence diagnostics",
                                );
                            },
                        );
                    }
                }
            });
        });
    }
    #[cfg(feature = "capture")]
    pub(super) fn qa_ready(&self) -> bool {
        self.pending.is_none() && self.review.is_some()
    }
}

#[cfg(target_os = "linux")]
#[test]
fn diagnostic_account_rechecks_each_selection_before_use() {
    use std::{
        fs,
        os::unix::fs::{PermissionsExt, symlink},
    };
    let path = twin_runtime::input::private_temp().join(format!("account-{}", std::process::id()));
    assert!(checked_profile(None).is_err());
    assert!(checked_profile(Some(Path::new(""))).is_err());
    assert!(checked_profile(Some(&path)).is_err());
    fs::create_dir(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let mut viewer = Viewer::new(false);
    viewer.select_account(path.clone());
    assert_eq!(
        checked_profile(viewer.current_profile().as_deref()).unwrap(),
        path
    );
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(checked_profile(viewer.current_profile().as_deref()).is_err());
    viewer.select_account(path.clone());
    assert!(viewer.current_profile().is_none());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let link = path.with_extension("alias");
    symlink(&path, &link).unwrap();
    viewer.select_account(link);
    assert!(viewer.current_profile().is_none());
    assert_eq!(fs::read_dir(path).unwrap().count(), 0);
}
