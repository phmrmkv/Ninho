//! Download & update windows: Ninho self-update, official tool downloads/updates and Node.js version manager.

use super::*;

impl NinhoApp {
    /// Ask GitHub for a newer Ninho in the background. `say`: also report "up to date" or the error (menu check).
    pub(super) fn check_update(&self, ctx: &egui::Context, say: bool) {
        let (slot, shared, ctx, lang, msg, open) = (self.update.clone(), self.shared.clone(), ctx.clone(), self.s.language, self.upd_msg.clone(), self.upd_open.clone());
        std::thread::spawn(move || {
            match crate::selfupdate::check() {
                Ok(Some(r)) => {
                    shared.say(format!("{} {}", tr(lang, "update_available"), r.version));
                    *slot.lock().unwrap() = Some(r);
                    if say {
                        // Asked from the menu: go straight to the update window.
                        *msg.lock().unwrap() = None;
                        open.store(true, Ordering::SeqCst);
                    }
                }
                Ok(None) => {
                    if say {
                        let text = format!("{} ({})", tr(lang, "up_to_date_ninho"), env!("CARGO_PKG_VERSION"));
                        shared.say(text.clone());
                        *msg.lock().unwrap() = Some(text);
                    }
                }
                Err(e) => {
                    if say {
                        let text = format!("{} {e}", tr(lang, "update_failed"));
                        shared.say(text.clone());
                        *msg.lock().unwrap() = Some(text);
                    }
                }
            }
            ctx.request_repaint();
        });
    }

    /// The new version's notes, then download (with progress), check, swap and restart.
    pub(super) fn update_window(&mut self, ctx: &egui::Context) {
        let Some(r) = self.update.lock().unwrap().clone() else {
            self.update_win = false;
            return;
        };
        let state = self.update_state.lock().unwrap().clone();
        let mut open = self.update_win;
        let mut start = false;
        egui::Window::new(format!("Ninho {}", r.version)).open(&mut open).collapsible(false).resizable(true).default_size(vec2(560.0, 380.0)).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
            ui.label(RichText::new(format!("{} {} → {}", self.t("update_from_to"), env!("CARGO_PKG_VERSION"), r.version)).color(fg()));
            egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                ui.label(RichText::new(&r.notes).size(12.5).color(muted()));
            });
            if ui.link(RichText::new(&r.page).size(12.5)).clicked() {
                open_url(&r.page);
            }
            ui.add_space(6.0);
            if state.is_empty() {
                if ui.add(button(self.t("update_now"), Tone::Primary, CONTROL)).clicked() {
                    start = true;
                }
            } else {
                let mb = self.update_bytes.load(Ordering::Relaxed) as f64 / 1_048_576.0;
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new(format!("{state} · {mb:.1} MB")).color(amber()));
                });
            }
        });
        self.update_win = open;
        if start {
            *self.update_state.lock().unwrap() = self.t("downloading").to_string();
            let (bytes, state, shared, ctx, lang, restart_to) = (self.update_bytes.clone(), self.update_state.clone(), self.shared.clone(), ctx.clone(), self.s.language, self.restart_to.clone());
            std::thread::spawn(move || {
                let progress = |n: u64| {
                    bytes.store(n, Ordering::Relaxed);
                    ctx.request_repaint();
                };
                match crate::selfupdate::download_and_swap(&r, &progress) {
                    Ok(exe) => {
                        *state.lock().unwrap() = tr(lang, "restarting").to_string();
                        // The UI thread stops the servers, starts the new copy and closes (see update()).
                        *restart_to.lock().unwrap() = Some(exe);
                    }
                    Err(e) => {
                        shared.say(format!("{} {e}", tr(lang, "update_failed")));
                        state.lock().unwrap().clear();
                    }
                }
                ctx.request_repaint();
            });
        }
    }


    pub(super) fn open_node_win(&mut self) {
        self.node_win = true;
        let slot = self.node_list.clone();
        *slot.lock().unwrap() = None;
        std::thread::spawn(move || {
            let r = nodever::available();
            *slot.lock().unwrap() = Some(r);
        });
    }

    /// Node.js versions from nodejs.org (newest of each LTS line and the Current), installed side by side.
    pub(super) fn node_window(&mut self, ctx: &egui::Context) {
        let mut open = self.node_win;
        let list = self.node_list.lock().unwrap().clone();
        let have = nodever::installed(&self.s);
        egui::Window::new(self.t("node_more")).open(&mut open).collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
            ui.label(RichText::new(self.t("node_hint")).size(12.0).color(muted()));
            ui.label(RichText::new(self.t("lts_hint")).size(12.0).color(muted()));
            ui.add_space(6.0);
            match list {
                None => {
                    ui.label(RichText::new(self.t("checking")).color(muted()));
                }
                Some(Err(e)) => {
                    ui.colored_label(bad(), e);
                }
                Some(Ok(vs)) => {
                    egui::Grid::new("nodevers").num_columns(3).striped(true).spacing([14.0, 8.0]).min_row_height(CONTROL_SM).show(ui, |ui| {
                        for (v, lts, cur) in vs.into_iter().filter(|(v, _, _)| !nodever::is_prerelease(v)) {
                            ui.label(RichText::new(format!("Node.js {v}")).strong().color(fg()));
                            let tag = if !lts.is_empty() { format!("LTS {lts}") } else if cur { "Current".into() } else { String::new() };
                            ui.label(RichText::new(tag).size(12.0).color(muted()));
                            let busy = self.shared.installing.lock().unwrap().get(&format!("node-{v}")).cloned();
                            if have.contains(&v) {
                                ui.label(RichText::new(self.t("node_installed")).size(12.5).color(ok()));
                            } else if let Some(m) = busy {
                                ui.label(RichText::new(format!("{} {m}", self.t("installing"))).size(12.5).color(amber()));
                            } else if ui.add(button(self.t("install"), Tone::Primary, CONTROL_SM).min_size(vec2(92.0, CONTROL_SM))).clicked() {
                                let (s, shared, v2) = (self.s.clone(), self.shared.clone(), v.clone());
                                std::thread::spawn(move || {
                                    match nodever::install(&s, &shared, &v2) {
                                        Ok(p) => shared.say(format!("Node.js {v2}: {}", p.display())),
                                        Err(e) => shared.say(format!("Node.js {v2}: {e}")),
                                    }
                                    shared.refresh();
                                });
                            }
                            ui.end_row();
                        }
                    });
                }
            }
        });
        self.node_win = open;
    }


    /// Every tool, the versions already here and the newest stable one on its official site, with a download button.
    pub(super) fn updates_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_updates;
        egui::Window::new(self.t("updates"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(560.0)
            .pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.label(RichText::new(self.t("updates_hint")).size(12.0).color(muted()));
                // Linux and macOS (preview): where the servers come from, and why Apache is on 8080.
                if cfg!(unix) {
                    ui.label(RichText::new(self.t("unix_updates_note")).size(12.0).color(amber()));
                }
                ui.add_space(6.0);
                egui::Grid::new("upd").num_columns(4).striped(true).spacing([14.0, 8.0]).show(ui, |ui| {
                    for h in ["tool", "installed", "latest", ""] {
                        ui.label(RichText::new(if h.is_empty() { "" } else { self.t(h) }).strong().size(12.5).color(muted()));
                    }
                    ui.end_row();
                    for (tool, name, dir) in install::TOOLS {
                        let have = install::installed(&self.s.root, dir);
                        let latest = self.shared.latest.lock().unwrap().get(*tool).cloned();
                        let busy = self.shared.installing.lock().unwrap().get(&format!("upd-{tool}")).cloned();
                        ui.label(RichText::new(*name).strong().color(fg()));
                        ui.label(RichText::new(if have.is_empty() { self.t("not_installed").to_string() } else { have.join("\n") }).size(12.0).color(muted()));
                        match &latest {
                            None => ui.label(RichText::new(self.t("checking")).size(12.5).color(muted())),
                            Some(Ok(v)) => ui.label(RichText::new(short_ver(v)).strong().color(brand())),
                            // Linux and macOS: not installed on this computer; the hover has the command that installs it.
                            Some(Err(e)) if cfg!(unix) => ui.label(RichText::new(self.t("unix_missing")).size(12.5).color(amber())).on_hover_text(e),
                            Some(Err(e)) => ui.label(RichText::new(self.t("offline")).size(12.5).color(bad())).on_hover_text(e),
                        };
                        let up_to_date = matches!(&latest, Some(Ok(v)) if install::is_up_to_date(&have, v));
                        if let Some(m) = busy {
                            ui.label(RichText::new(format!("{} {m}", self.t("installing"))).size(12.5).color(amber()));
                        } else if up_to_date {
                            ui.label(RichText::new(self.t("up_to_date")).size(12.5).color(ok()));
                        } else {
                            let b = button(self.t("download_install"), Tone::Primary, CONTROL_SM).min_size(vec2(92.0, CONTROL_SM));
                            if ui.add_enabled(matches!(latest, Some(Ok(_))), b).clicked() {
                                self.install_tool(tool, &format!("upd-{tool}"));
                            }
                        }
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
                ui.label(RichText::new(self.t("mysql_lts_hint")).size(12.0).color(muted()));
                ui.label(RichText::new(format!("{}: {}", if cfg!(windows) { "Nginx, Memcached" } else { "Nginx" }, self.t("by_hand"))).size(12.0).color(muted()));
                ui.add_space(4.0);
                if ui.add(button(self.t("check_new_versions"), Tone::Neutral, CONTROL_SM)).clicked() {
                    self.check_updates();
                }
            });
        self.show_updates = open;
    }

}
