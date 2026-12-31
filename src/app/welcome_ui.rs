//! First-run Welcome wizard and XAMPP / WampServer / Laragon importer window.

use super::*;

impl NinhoApp {
    /// First start: pick the language, the Ninho folder (programs, databases, sites) and what to download now.
    pub(super) fn welcome_window(&mut self, ctx: &egui::Context) {
        let mut go = false;
        let mut later = false;
        egui::Window::new(self.t("welcome_title")).collapsible(false).resizable(false).default_width(520.0).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
            ui.label(RichText::new(self.t("welcome_intro")).size(14.0).color(fg()));
            ui.add_space(8.0);
            egui::Grid::new("wl").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
                ui.label(self.t("language"));
                let mut lang = self.s.language;
                egui::ComboBox::from_id_salt("wl-lang").width(240.0).selected_text(lang.label()).show_ui(ui, |ui| {
                    for l in Lang::all() {
                        ui.selectable_value(&mut lang, l, l.label());
                    }
                });
                if lang != self.s.language {
                    self.s.language = lang;
                }
                ui.end_row();
                ui.label(self.t("welcome_folder"));
                ui.horizontal(|ui| {
                    ui.add_sized([240.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.wl_root));
                    self.folder_button(ui, "wl_root", &self.wl_root.clone());
                });
                ui.end_row();
            });
            ui.label(RichText::new(self.t("welcome_folder_hint")).size(12.0).color(muted()));
            ui.add_space(8.0);
            ui.label(RichText::new(self.t("welcome_pick")).strong().color(fg()));
            ui.horizontal_wrapped(|ui| {
                for (tool, on) in self.wl_pick.iter_mut() {
                    let name = install::TOOLS.iter().find(|t| t.0 == *tool).map(|t| t.1).unwrap_or(tool);
                    ui.checkbox(on, name);
                }
            });
            ui.label(RichText::new(self.t("welcome_pick_hint")).size(12.0).color(muted()));
            if !self.imp_found.is_empty() {
                ui.add_space(8.0);
                let names: Vec<String> = self.imp_found.iter().map(|f| format!("{} ({})", f.kind.name(), f.root.display())).collect();
                ui.label(RichText::new(format!("{} {}", self.t("import_found"), names.join(", "))).color(fg()));
                ui.label(RichText::new(self.t("import_after_start")).size(12.0).color(muted()));
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(button(self.t("welcome_go"), Tone::Primary, CONTROL_LG)).clicked() {
                    go = true;
                }
                if ui.add(button(self.t("welcome_later"), Tone::Neutral, CONTROL_LG)).clicked() {
                    later = true;
                }
            });
        });
        if go || later {
            if go {
                let root = self.wl_root.trim().trim_end_matches(['\\', '/']).to_string();
                if !root.is_empty() && root != self.s.root {
                    self.s.doc_root = platform::join(&root, &["www"]);
                    self.s.root = root;
                }
                for sub in ["bin", "data", "www", "tmp", "etc"] {
                    let _ = std::fs::create_dir_all(Path::new(&self.s.root).join(sub));
                }
            }
            self.welcome = false;
            self.save();
            if go && !self.imp_found.is_empty() {
                // Now that the folder is chosen, offer the import against it.
                self.open_import();
            }
            if go {
                // One download after the other, shown on each module's row and in the activity list.
                let tools: Vec<&'static str> = self.wl_pick.iter().filter(|(_, on)| *on).map(|(t, _)| *t).collect();
                let (shared, s) = (self.shared.clone(), self.s.clone());
                std::thread::spawn(move || {
                    for t in tools {
                        install::install(shared.clone(), s.clone(), t.to_string(), t.to_string());
                    }
                });
            }
        }
    }


    pub(super) fn open_import(&mut self) {
        self.imp_found = crate::importer::find(Path::new(&self.s.root));
        self.imp_win = true;
    }

    /// Sites and databases from XAMPP, WampServer or Laragon. The old install is only read, never changed.
    pub(super) fn import_window(&mut self, ctx: &egui::Context) {
        let mut open = self.imp_win;
        let busy = self.imp_busy.load(Ordering::Relaxed);
        let need_pass = self.imp_need_pass.load(Ordering::Relaxed);
        let mut run: Option<(usize, bool)> = None; // (which install, true = databases)
        let mut load_now: Option<PathBuf> = None;
        egui::Window::new(self.t("import_title")).open(&mut open).collapsible(false).resizable(true).default_width(620.0).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
            ui.label(RichText::new(self.t("import_intro")).color(fg()));
            ui.add_space(6.0);
            if self.imp_found.is_empty() {
                ui.label(RichText::new(self.t("import_none")).color(muted()));
                ui.add_space(4.0);
                self.folder_button_with(ui, "imp", "", "look_elsewhere");
            }
            for (i, f) in self.imp_found.iter().enumerate() {
                ui.separator();
                ui.label(RichText::new(format!("{}  ·  {}", f.kind.name(), f.root.display())).strong().color(fg()));
                let sites = if f.sites.is_empty() { "-".to_string() } else { f.sites.join(", ") };
                ui.label(RichText::new(format!("{} ({}): {sites}", self.t("import_sites"), f.sites.len())).size(12.5).color(muted()));
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        if !f.sites.is_empty() && ui.add(button(self.t("import_copy_sites"), Tone::Primary, CONTROL)).clicked() {
                            run = Some((i, false));
                        }
                        if f.mysql_bin.is_some() && f.data_dir.is_some() && ui.add(button(self.t("import_dbs"), Tone::Neutral, CONTROL)).clicked() {
                            run = Some((i, true));
                        }
                    });
                });
            }
            // The passwords are only asked when there is something to import.
            if !self.imp_found.is_empty() {
                if need_pass {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(self.t("import_password"));
                        ui.add(egui::TextEdit::singleline(&mut self.imp_pass).password(true).desired_width(200.0));
                    });
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(self.t("import_ninho_password"));
                    ui.add(egui::TextEdit::singleline(&mut self.db_pw).password(true).desired_width(200.0));
                });
            }
            let pending = self.imp_pending.lock().unwrap().clone();
            if let Some((dump, _, clash)) = pending {
                ui.add_space(6.0);
                ui.label(RichText::new(format!("{} {}", self.t("import_replace"), clash.join(", "))).color(amber()));
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy, button(self.t("import_load_anyway"), Tone::Danger, CONTROL)).clicked() {
                        load_now = Some(dump.clone());
                    }
                    if ui.add_enabled(!busy, button(self.t("cancel"), Tone::Neutral, CONTROL)).clicked() {
                        *self.imp_pending.lock().unwrap() = None;
                    }
                });
            }
            ui.add_space(6.0);
            ui.label(RichText::new(self.t("import_hint")).size(12.0).color(muted()));
            if busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(self.t("import_busy")).color(amber()));
                });
            }
        });
        self.imp_win = open;
        if let Some(dump) = load_now {
            let (shared, s, busy, pending, lang, ctx, npw) = (self.shared.clone(), self.s.clone(), self.imp_busy.clone(), self.imp_pending.clone(), self.s.language, ctx.clone(), self.db_pw.clone());
            busy.store(true, Ordering::Relaxed);
            std::thread::spawn(move || {
                let n = pending.lock().unwrap().as_ref().map(|p| p.1.len()).unwrap_or(0);
                match crate::importer::load_dump(&s, &dump, &npw) {
                    Ok(()) => {
                        shared.say(format!("{} {n}", tr(lang, "import_loaded")));
                        *pending.lock().unwrap() = None;
                    }
                    Err(e) => shared.say(format!("{} {e}", tr(lang, "import_failed"))),
                }
                busy.store(false, Ordering::Relaxed);
                ctx.request_repaint();
            });
            return;
        }
        let Some((i, dbs)) = run else { return };
        let Some(f) = self.imp_found.get(i).cloned() else { return };
        let (shared, s, busy, need, pass, lang, ctx, npw, pending) = (self.shared.clone(), self.s.clone(), self.imp_busy.clone(), self.imp_need_pass.clone(), self.imp_pass.clone(), self.s.language, ctx.clone(), self.db_pw.clone(), self.imp_pending.clone());
        busy.store(true, Ordering::Relaxed);
        std::thread::spawn(move || {
            let say = |m: &str| {
                shared.say(m.to_string());
                ctx.request_repaint();
            };
            if dbs {
                match crate::importer::dump_databases(&f, Path::new(&s.root), s.svc("mysql").port, &pass, &say) {
                    Ok((dump, names)) => {
                        need.store(false, Ordering::Relaxed);
                        say(&format!("{} {} -> {}", tr(lang, "import_dumped"), names.join(", "), dump.display()));
                        // Databases Ninho already has would be replaced: ask first.
                        let have = crate::dbtools::databases(&s, "mysql", &npw).unwrap_or_default();
                        let clash: Vec<String> = names.iter().filter(|n| have.iter().any(|h| h.eq_ignore_ascii_case(n))).cloned().collect();
                        if clash.is_empty() {
                            match crate::importer::load_dump(&s, &dump, &npw) {
                                Ok(()) => say(&format!("{} {}", tr(lang, "import_loaded"), names.len())),
                                Err(e) => say(&format!("{} {e}", tr(lang, "import_failed"))),
                            }
                        } else {
                            *pending.lock().unwrap() = Some((dump, names, clash));
                        }
                    }
                    Err(e) => {
                        if crate::importer::needs_password(&e) {
                            need.store(true, Ordering::Relaxed);
                        }
                        say(&format!("{} {e}", tr(lang, "import_failed")));
                    }
                }
            } else {
                match crate::importer::copy_sites(&f, Path::new(&s.doc_root), &[], &say) {
                    Ok((copied, skipped)) => {
                        say(&format!("{} {}", tr(lang, "import_copied"), if copied.is_empty() { "-".into() } else { copied.join(", ") }));
                        if !skipped.is_empty() {
                            say(&format!("{} {}", tr(lang, "import_skipped"), skipped.join(", ")));
                        }
                    }
                    Err(e) => say(&format!("{} {e}", tr(lang, "import_failed"))),
                }
            }
            busy.store(false, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }

}
