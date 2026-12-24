use super::*;

impl Panel {
    pub(super) fn actions(&mut self, ui: &mut Ui) {
        let open = if let Page::Study(v) = &self.page {
            Some(Arc::clone(v))
        } else {
            None
        };
        ui.horizontal_wrapped(|ui| {
            if action(ui, "Open input…", false).clicked()
                && let Some(file) = picker().add_filter("Study", &["json"]).pick_file()
            {
                self.run(ui.ctx(), false, move |stop| {
                    let r = Session::load(&file, None, stop)?;
                    Ok(Finished::study(Opened::new(r, basename(&file), None)?))
                });
            }
            if action(ui, "Open history…", true).clicked()
                && let Some(folder) = picker().pick_folder()
            {
                self.open_history(ui.ctx(), folder);
            }
            ui.label(small("Revision"));
            crate::accessibility::named(
                ui.add(DragValue::new(&mut self.version).range(0..=128)),
                "Revision",
            )
            .on_hover_text("Open history and Compare use this revision. Zero selects the latest.");
            ui.label(small("0 = latest"));
            if let Some(page) = open {
                if action(ui, "Save new…", false).clicked()
                    && let Some(file) = picker().set_file_name("study-history").save_file()
                {
                    let session = page.session.clone();
                    let zone = page.zone_request.clone();
                    self.run(ui.ctx(), true, move |stop| {
                        let saved = tools::publish(&session, &file, None, stop, |_| Ok(()))?;
                        Ok(Finished::study(Opened::new(
                            saved,
                            "Saved study".into(),
                            zone.as_deref(),
                        )?))
                    });
                }
                if action(ui, "Export result…", false).clicked()
                    && let Some(file) = picker()
                        .add_filter("Result", &["json"])
                        .set_file_name("study-report.json")
                        .save_file()
                {
                    let item = Arc::clone(&page);
                    self.run(ui.ctx(), true, move |_| {
                        item.session.export(&file, item.zone_request.as_deref())?;
                        Ok(Finished::Note(format!(
                            "Result exported as {}.",
                            basename(&file)
                        )))
                    });
                }
                ui.menu_button("Source", |ui| {
                    if ui.button("Save input JSON…").clicked() {
                        ui.close();
                        if let Some(file) = picker()
                            .add_filter("Study", &["json"])
                            .set_file_name("study.json")
                            .save_file()
                        {
                            let session = page.session.clone();
                            self.run(ui.ctx(), true, move |_| {
                                session.emit(&file)?;
                                Ok(Finished::Note(format!(
                                    "Study input written to {}.",
                                    basename(&file)
                                )))
                            });
                        }
                    }
                    if page.session.study() == Study::Assets
                        && ui.button("Save workbook…").clicked()
                    {
                        ui.close();
                        if let Some(file) = picker()
                            .add_filter("Workbook", &["xlsx"])
                            .set_file_name("Assets.xlsx")
                            .save_file()
                        {
                            let session = page.session.clone();
                            self.run(ui.ctx(), true, move |_| {
                                session.emit_workbook(&file)?;
                                Ok(Finished::Note(format!(
                                    "Source workbook written to {}.",
                                    basename(&file)
                                )))
                            });
                        }
                    }
                });
            }
        });
    }
    pub(super) fn open_history(&mut self, ctx: &Context, folder: PathBuf) {
        let version = (self.version > 0).then_some(self.version);
        self.run(ctx, false, move |stop| {
            let r = tools::reopen(&folder, version, stop)?;
            Ok(Finished::study(Opened::new(r, "Saved study".into(), None)?))
        });
    }

    pub(super) fn study_actions(&mut self, ui: &mut Ui, page: &Arc<Opened>) {
        let r = &page.session;
        ui.horizontal_wrapped(|ui|{
            if r.stored().is_none() && let Some(base)=page.prior.clone()
                && action(ui,&format!("Append to {}…",basename(&base.folder)),false)
                    .on_hover_text("Adds a revision only if the previously opened version is still current. Earlier versions stay intact.")
                    .clicked(){
                let item=Arc::clone(page);
                self.run(ui.ctx(),true,move |stop|{
                    let prior=tools::reopen(&base.folder,Some(base.position.number),stop)?;
                    let delta=if item.session.study()==Study::Rollout{Some(tools::compare(&prior,&item.session)?)}else{None};
                    let saved=tools::publish(&item.session,&base.folder,Some(&base.position.seal),stop,|_|Ok(()))?;
                    let mut new=Opened::new(saved,"Saved study".into(),item.zone_request.as_deref())?;
                    new.comparison=delta;
                    Ok(Finished::study(new))
                });
            }
            match r.study(){
                Study::Rollout=>{
                    if action(ui,"Restore on inventory…",false).on_hover_text("Apply this selection to a replacement inventory JSON. No saved files change.").clicked()
                        && let Some(file)=picker().add_filter("Inventory study",&["json"]).pick_file(){
                        let item=Arc::clone(page);
                        self.run(ui.ctx(),false,move |stop|{
                            let next=Session::load(&file,None,stop)?;
                            let mut opened=item.replace(item.session.replace_inventory(&next,stop)?)?;
                            opened.name="Restored selection".into();
                            Ok(Finished::study(opened))
                        });
                    }
                    if action(ui,"Compare…",false).on_hover_text("Choose a reference history. The displayed study stays on the right.").clicked()
                        && let Some(folder)=picker().pick_folder(){
                        self.compare(ui.ctx(),page,&folder,(self.version!=0).then_some(self.version));
                    }
                    if let Some(saved)=r.stored() && saved.position.number>1 && action(ui,"Compare previous",false).clicked(){
                        self.compare(ui.ctx(),page,&saved.folder,Some(saved.position.number-1));
                    }
                }
                Study::Assets=>{
                    if action(ui,"Open asset pair…",false).on_hover_text("Choose the inventory JSON, then the Assets workbook.").clicked()
                        && let Some(file)=picker().add_filter("Inventory JSON",&["json"]).pick_file()
                        && let Some(sheet)=picker().add_filter("Assets workbook",&["xlsx"]).pick_file(){
                        self.run(ui.ctx(),false,move|stop|{
                            let r=Session::load(&file,Some(&sheet),stop)?;
                            Ok(Finished::study(Opened::new(r,basename(&sheet),None)?))
                        });
                    }
                    if action(ui,"Change workbook…",false).clicked()
                        && let Some(sheet)=picker().add_filter("Assets workbook",&["xlsx"]).pick_file(){
                        let item=Arc::clone(page);
                        self.run(ui.ctx(),false,move|stop|{
                            let mut next=item.replace(item.session.with_workbook(&sheet,stop)?)?;
                            next.name=basename(&sheet);
                            Ok(Finished::study(next))
                        });
                    }
                    ui.label(small("Read-only comparison. Use an Assets sheet with name, site and asset_id."));
                }
                Study::Validity=>{
                    ui.label(small(if cfg!(target_os = "linux") { "Portable UTC only · named Windows zones unavailable" } else { "Windows rules" }));
                    for (label,zone) in [("Computer",None),("UTC",Some("UTC")),("Eastern",Some("Eastern Standard Time")),("Pacific",Some("Pacific Standard Time"))]{
                        if cfg!(target_os = "linux") && zone != Some("UTC") { continue; }
                        let selected=cfg!(target_os = "linux") || page.zone_request.as_deref()==zone;
                        if tab(ui,label,selected).clicked(){
                            let mut next=page.as_ref().clone();
                            self.run(ui.ctx(),false,move |_|{
                                let Analysis::Validity(v)=&next.session.output().analysis else{anyhow::bail!("select a time window")};
                                next.zone=Some(tools::display_time(v,zone)?);
                                next.zone_request=zone.map(str::to_owned);
                                Ok(Finished::study(next))
                            });
                        }
                    }
                }
                Study::Schedule=>{ui.label(small("Virtual UTC clock · local jobs only. Arrival order never transfers ownership of a running slot."));}
                Study::Forwarding=>{ui.label(small("Model only · The route, policy and supporting adjacency are separate observations."));}
            }
        });
    }
    pub(super) fn compare(
        &mut self,
        ctx: &Context,
        right: &Arc<Opened>,
        folder: &Path,
        version: Option<usize>,
    ) {
        let path = folder.to_owned();
        let mut next = right.as_ref().clone();
        self.run(ctx, false, move |stop| {
            let prior = tools::reopen(&path, version, stop)?;
            next.comparison = Some(tools::compare(&prior, &next.session)?);
            Ok(Finished::study(next))
        });
    }
    pub(super) fn coverage_page(&mut self, ui: &mut Ui) {
        ui.label(headline("Approval coverage", 26.));
        ui.label(body("Access tick 100 controls reopening. Each review keeps its own evidence clock. Older approvals can verify their original scope without covering newer site declarations."));
        ui.horizontal_wrapped(|ui| {
            if action(ui, "Left review…", false).clicked()
                && let Some(folder) = picker().pick_folder()
            {
                self.left = Some(folder);
                self.replace_page(Page::Coverage(None));
            }
            if let Some(p) = &self.left {
                ui.label(mono(basename(p)))
                    .on_hover_text(p.display().to_string());
            }
            if action(ui, "Right review…", false).clicked()
                && let Some(folder) = picker().pick_folder()
            {
                self.right = Some(folder);
                self.replace_page(Page::Coverage(None));
            }
            if let Some(p) = &self.right {
                ui.label(mono(basename(p)))
                    .on_hover_text(p.display().to_string());
            }
            if self.left.is_some() && self.right.is_some() {
                if action(ui, "Swap", false).clicked() {
                    std::mem::swap(&mut self.left, &mut self.right);
                    self.replace_page(Page::Coverage(None));
                }
                if action(ui, "Compare", true).clicked() {
                    self.coverage(
                        ui.ctx(),
                        self.left.clone().unwrap(),
                        self.right.clone().unwrap(),
                    );
                }
            }
        });
        if let Page::Coverage(Some(r)) = &self.page {
            records::coverage(ui, r);
        } else {
            ui.label(small("For new practice reviews, return to Compare, choose Change review and use the site coverage examples. Save each review to its own folder."));
        }
    }
    pub(super) fn coverage(&mut self, ctx: &Context, left: PathBuf, right: PathBuf) {
        self.left = Some(left.clone());
        self.right = Some(right.clone());
        self.run(ctx, false, move |stop| {
            let a = compare::Review::reopen(&left, 100, stop)?;
            let b = compare::Review::reopen(&right, 100, stop)?;
            Ok(Finished::Apply(Page::Coverage(Some(Box::new(
                tools::compare_coverage(&a, &b)?,
            )))))
        });
    }
    pub(super) fn trust_page(&mut self, ui: &mut Ui) {
        ui.label(headline("Signer recognition", 26.));
        ui.label(body("Verify the bundled limited training handover once. Compare recognizing its package signer with recognizing no signer. Both views use the same evidence."));
        ui.label(small("The existing offline verification updates its local training journal in the selected folder. No system trust setting changes."));
        if action(ui, "Choose training profile and verify…", true).clicked()
            && let Some(folder) = picker().pick_folder()
        {
            self.trust(ui.ctx(), folder);
        }
        if let Page::Trust(Some(r)) = &self.page {
            records::trust(ui, r);
        }
    }
    pub(super) fn trust(&mut self, ctx: &Context, profile: PathBuf) {
        self.run(ctx, true, move |stop| {
            let exe = std::env::current_exe()?;
            let folder = exe
                .parent()
                .context("missing exercise directory")?
                .join("examples/t1/x10-limited");
            #[cfg(target_os = "linux")]
            let profile = twin_runtime::input::private_directory(&profile)?;
            let req = replay::Request {
                bundle: &folder.join("bundle"),
                authority: &folder.join("authority"),
                profile: &profile,
                scope: Audience::Limited,
                form: Form::Derived,
                workers: 1,
            };
            let comparison = trust::compare(req, stop)?;
            ensure!(
                comparison.recognized.training_only,
                "expected a training handover"
            );
            Ok(Finished::Apply(Page::Trust(Some(Box::new(comparison)))))
        });
    }
}
