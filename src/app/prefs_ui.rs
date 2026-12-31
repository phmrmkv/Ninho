//! Preferences window (General settings and Services/Ports configuration).

use super::*;

impl NinhoApp {
    pub(super) fn open_prefs(&mut self) {
        self.draft = self.s.clone();
        self.port_text = self.draft.services.iter().map(|c| c.port.to_string()).collect();
        self.prefs_err = None;
        self.show_prefs = true;
    }

    fn save_prefs(&mut self) {
        let mut d = self.draft.clone();
        for (c, t) in d.services.iter_mut().zip(&self.port_text) {
            match t.trim().parse::<u32>() {
                Ok(p) if port_ok(p) => c.port = p as u16,
                _ => {
                    self.prefs_err = Some(format!("{} — {}: {t}", tr(d.language, "bad_port"), c.title()));
                    return;
                }
            }
        }
        // Two active servers can not share a port.
        for (i, a) in d.services.iter().enumerate() {
            if let Some(b) = d.services[i + 1..].iter().find(|b| a.enabled && b.enabled && b.port == a.port) {
                self.prefs_err = Some(format!("{} {}: {} / {}", tr(d.language, "same_port"), a.port, a.title(), b.title()));
                return;
            }
        }
        if let Err(k) = hostname_format_check(&d.hostname_format) {
            self.prefs_err = Some(tr(d.language, k).to_string());
            return;
        }
        if d.run_at_startup != self.s.run_at_startup {
            settings::set_run_at_startup(d.run_at_startup);
        }
        self.s = d;
        self.save();
        self.shared.say(self.t("saved"));
        let s = self.s.clone();
        std::thread::spawn(move || crate::home::write(&s));
        self.show_prefs = false;
    }


    pub(super) fn prefs_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_prefs;
        let lang = self.draft.language;
        let mut save = false;
        let mut cancel = false;
        let mut to_updates = false;
        // The tabs scroll when the window is short; Save and Cancel stay below, always visible.
        let scroll_h = (ctx.content_rect().height() - 220.0).max(160.0);
        egui::Window::new(tr(lang, "preferences"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    for (i, key) in [(0u8, "general"), (1u8, "services_ports")] {
                        let on = self.prefs_tab == i;
                        if toggle_named(ui.add(button(tr(lang, key), if on { Tone::Nav } else { Tone::Neutral }, CONTROL_SM)), tr(lang, key), on).clicked() {
                            self.prefs_tab = i;
                        }
                    }
                });
                ui.separator();
                if self.prefs_tab == 0 {
                    egui::ScrollArea::vertical().id_salt("prefs-general").max_height(scroll_h).auto_shrink([false, true]).show(ui, |ui| {
                        egui::Grid::new("general").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                            ui.label(tr(lang, "language"));
                            egui::ComboBox::from_id_salt("lang").selected_text(self.draft.language.label()).show_ui(ui, |ui| {
                                for l in Lang::all() {
                                    ui.selectable_value(&mut self.draft.language, l, l.label());
                                }
                            });
                            ui.end_row();
                            ui.label(tr(lang, "install_root"));
                            ui.horizontal(|ui| {
                                ui.add_sized([260.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.draft.root));
                                self.folder_button(ui, "root", &self.draft.root.clone());
                            });
                            ui.end_row();
                            ui.label(tr(lang, "doc_root"));
                            ui.horizontal(|ui| {
                                ui.add_sized([260.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.draft.doc_root));
                                self.folder_button(ui, "doc_root", &self.draft.doc_root.clone());
                            });
                            ui.end_row();
                            ui.label(tr(lang, "hostname"));
                            ui.add_sized([160.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.draft.hostname_format));
                            ui.end_row();
                            ui.label(tr(lang, "theme"));
                            ui.horizontal(|ui| {
                                for (value, key) in [("light", "theme_light"), ("dark", "theme_dark"), ("system", "theme_system")] {
                                    let on = self.draft.theme == value;
                                    if toggle_named(ui.add(button(tr(lang, key), if on { Tone::Nav } else { Tone::Neutral }, CONTROL_SM)), tr(lang, key), on).clicked() {
                                        self.draft.theme = value.into();
                                    }
                                }
                            });
                            ui.end_row();
                        });
                        ui.label(RichText::new(tr(lang, "hostname_hint")).size(12.0).color(muted()));
                        ui.add_space(6.0);
                        ui.checkbox(&mut self.draft.auto_vhosts, tr(lang, "auto_vhosts"));
                        ui.label(RichText::new(tr(lang, "hosts_note")).size(12.0).color(muted()));
                        ui.checkbox(&mut self.draft.start_all_on_launch, tr(lang, "start_all_auto"));
                        ui.checkbox(&mut self.draft.run_at_startup, tr(lang, "run_at_startup"));
                        ui.checkbox(&mut self.draft.close_to_tray, tr(lang, "close_to_tray"));
                        ui.checkbox(&mut self.draft.start_hidden, tr(lang, "start_hidden"));
                        ui.checkbox(&mut self.draft.check_updates, tr(lang, "check_updates"));
                        ui.checkbox(&mut self.draft.home_page, tr(lang, "home_page_pref"));
                        ui.separator();
                        // Portable or installed: one exe either way.
                        if !crate::selfinstall::AVAILABLE {
                            ui.label(RichText::new(tr(lang, "install_app_unavailable")).size(12.5).color(muted()));
                        } else if crate::selfinstall::is_installed_copy() {
                            ui.label(RichText::new(format!("{} {}", tr(lang, "installed_at"), crate::selfinstall::install_dir().display())).size(12.5).color(muted()));
                            ui.label(RichText::new(tr(lang, "uninstall_hint")).size(12.0).color(muted()));
                        } else {
                            ui.label(RichText::new(tr(lang, "portable_now")).size(12.5).color(muted()));
                            let label = if crate::selfinstall::installed() { tr(lang, "update_install") } else { tr(lang, "install_app") };
                            if ui.add(button(label, Tone::Neutral, CONTROL)).on_hover_text(tr(lang, "install_app_hint")).clicked() {
                                match crate::selfinstall::install(env!("CARGO_PKG_VERSION")) {
                                    Ok(exe) => self.shared.say(format!("{} {}", tr(lang, "install_app_done"), exe.display())),
                                    Err(e) => self.shared.say(format!("{} {e}", tr(lang, "install_app_failed"))),
                                }
                            }
                        }
                    });
                } else {
                    ui.label(RichText::new(tr(lang, "services_hint")).size(12.5).color(muted()));
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().id_salt("prefs-services").max_height(scroll_h).auto_shrink([false, true]).show(ui, |ui| {
                        egui::Grid::new("svc").num_columns(4).spacing([14.0, 8.0]).show(ui, |ui| {
                            ui.label(RichText::new(tr(lang, "in_modules")).strong()).on_hover_text(tr(lang, "in_modules_hint"));
                            ui.label(RichText::new(tr(lang, "server")).strong());
                            ui.label(RichText::new(tr(lang, "port")).strong());
                            ui.label(RichText::new(tr(lang, "version")).strong());
                            ui.end_row();
                            let root = self.draft.root.clone();
                            for i in 0..self.draft.services.len() {
                                let cfg = &mut self.draft.services[i];
                                let d = services::def(&cfg.key);
                                let title = cfg.title();
                                let tip = format!("{} {title}", tr(lang, "in_modules_hint"));
                                named(ui.checkbox(&mut cfg.enabled, ""), title.clone()).on_hover_text(tip);
                                ui.label(title.clone());
                                named(ui.add_sized([76.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.port_text[i]).font(egui::TextStyle::Monospace)), format!("{} {title}", tr(lang, "port")));
                                let vs = services::versions(&root, d);
                                if vs.is_empty() {
                                    // Nothing installed: a way to get it, not an empty list.
                                    if ui.add(button(tr(lang, "download"), Tone::Neutral, CONTROL_SM)).on_hover_text(tr(lang, "not_installed")).clicked() {
                                        to_updates = true;
                                    }
                                } else {
                                    let current = if cfg.version.is_empty() { vs.last().cloned().unwrap_or_default() } else { cfg.version.clone() };
                                    egui::ComboBox::from_id_salt(format!("v-{}", cfg.id)).width(200.0).selected_text(short_ver(&current)).show_ui(ui, |ui| {
                                        for v in vs.iter().rev() {
                                            ui.selectable_value(&mut cfg.version, v.clone(), short_ver(v)).on_hover_text(v);
                                        }
                                    });
                                }
                                ui.end_row();
                            }
                        });
                    });
                }
                if let Some(e) = &self.prefs_err {
                    ui.add_space(4.0);
                    ui.colored_label(bad(), e);
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add(button(tr(lang, "save"), Tone::Primary, CONTROL)).clicked() {
                        save = true;
                    }
                    if ui.add(button(tr(lang, "cancel"), Tone::Neutral, CONTROL)).clicked() {
                        cancel = true;
                    }
                });
            });
        self.show_prefs = open && !cancel;
        if to_updates {
            self.show_updates = true;
            self.check_updates();
        }
        if save {
            self.save_prefs();
        }
    }

}
