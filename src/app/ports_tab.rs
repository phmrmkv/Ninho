//! Ports tab: listening ports inspector, port suggestions/reassignment, process kill and Docker container stop dialogs.

use super::*;

impl NinhoApp {
    /// A free port for a server whose port is taken: Mailpit's usual alternative 2525, else the next free one.
    pub(super) fn suggest_port(&self, c: &ServiceCfg) -> u16 {
        let usual: &[u16] = match c.key.as_str() {
            "mailpit" => &[2525, 1026, 1027],
            "apache" => &[8080, 8081],
            "mysql" => &[3307, 3308],
            "redis" => &[6380],
            "mongodb" => &[27018],
            "caddy" => &[2016, 8081],
            _ => &[],
        };
        usual
            .iter()
            .copied()
            .find(|p| !self.s.services.iter().any(|o| o.port == *p) && !services::port_open(*p))
            .unwrap_or_else(|| free_port(&self.s, c.port.saturating_add(1)))
    }

    pub(super) fn set_port(&mut self, id: &str, port: u16) {
        if let Some(c) = self.s.services.iter_mut().find(|c| c.id == id) {
            c.port = port;
            let title = c.title();
            // The warning goes away now, not on the next check (or a second click would move the port again).
            self.shared.state.lock().unwrap().insert(id.into(), State::Stopped);
            self.shared.foreign.lock().unwrap().remove(id);
            self.save();
            self.shared.say(format!("{title}: {} {port}.", self.t("port_changed")));
        }
    }

    /// Every port something listens on in this PC, plus the ports of this app's servers that are free.
    pub(super) fn ports_view(&mut self, ui: &mut egui::Ui) {
        let list = self.shared.listeners.lock().unwrap().clone();
        // Docker is only asked while this tab is on screen; no Docker, no containers, nothing changes below.
        self.shared.ports_seen_now();
        let docks = self.shared.containers.lock().unwrap().clone();
        // Port → (server id, server name, its program), to say "Ninho: MySQL" only when that program is really the one listening.
        let mine: std::collections::HashMap<u16, (String, String, String)> = self.s.services.iter().map(|c| (c.port, (c.id.clone(), c.title(), services::image(&c.key)))).collect();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{} {}", list.len(), self.t("ports_in_use"))).strong().color(fg()));
            ui.add_space(8.0);
            let label = self.t("only_local");
            ui.checkbox(&mut self.only_local, label);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(button(self.t("refresh"), Tone::Neutral, CONTROL_SM)).clicked() {
                    let shared = self.shared.clone();
                    std::thread::spawn(move || shared.refresh());
                }
            });
        });
        ui.horizontal(|ui| {
            let hint = self.t("ports_filter");
            ui.add_sized([260.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.port_filter).hint_text(hint));
            ui.add_space(12.0);
            let hint = self.t("test_port");
            let r = ui.add_sized([150.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.port_test).hint_text(hint));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.add(button(self.t("test_go"), Tone::Neutral, CONTROL_SM)).clicked() || enter {
                self.port_tested = Some(self.port_test.trim().parse::<u16>().ok());
            }
            match self.port_tested {
                Some(Some(p)) => {
                    let (txt, col) = match ports::owner(&list, p) {
                        Some(l) => (format!("{p}: {} {} (PID {})", self.t("taken_by"), l.program, l.pid), bad()),
                        None => (format!("{p}: {}", self.t("free")), ok()),
                    };
                    ui.label(RichText::new(txt).size(12.5).color(col));
                }
                Some(None) => {
                    ui.label(RichText::new(self.t("bad_port")).size(12.5).color(bad()));
                }
                None => {}
            }
        });
        ui.add_space(6.0);
        let query = self.port_filter.trim().to_lowercase();
        // One row per listener: what it is, and the server of Ninho that owns it (its stop button is the normal stop).
        let rows: Vec<(&ports::Listener, String, Option<String>, Option<docker::Container>)> = list
            .iter()
            .filter(|l| !self.only_local || l.addrs.iter().all(|a| a.starts_with("127.") || a == "[::1]"))
            .map(|l| {
                // Docker publishes its ports through its own relay program: name the container instead.
                let dock = if docker::is_relay(&l.program) { docker::owner(&docks, l.port).cloned() } else { None };
                match (mine.get(&l.port), dock) {
                    (Some((id, t, img)), None) if l.program.to_ascii_lowercase() == *img => (l, format!("Ninho: {t}"), Some(id.clone()), None),
                    (Some((_, t, _)), None) => (l, format!("{} {t}", self.t("blocks")), None, None),
                    (Some((_, t, _)), Some(d)) => (l, format!("{} · {} {t}", d.label(), self.t("blocks")), None, Some(d)),
                    (None, Some(d)) => (l, d.label(), None, Some(d)),
                    (None, None) if ports::is_system(&l.program, l.pid) => (l, platform::SYSTEM_WORD.to_string(), None, None),
                    (None, None) => (l, ports::hint(l.port).to_string(), None, None),
                }
            })
            .filter(|(l, who, _, _)| query.is_empty() || l.port.to_string().contains(&query) || l.program.to_lowercase().contains(&query) || who.to_lowercase().contains(&query))
            .collect();
        let mut stop_module: Option<String> = None;
        egui::ScrollArea::both().id_salt("ports").auto_shrink([false, false]).max_height((ui.available_height() - 26.0).max(100.0)).show(ui, |ui| {
            egui::Grid::new("portgrid").num_columns(6).striped(true).spacing([14.0, 4.0]).min_row_height(CONTROL_SM + 4.0).show(ui, |ui| {
                for h in ["port", "program", "pid", "who", "reach", ""] {
                    let r = ui.label(RichText::new(if h.is_empty() { "" } else { self.t(h) }).strong().size(12.5).color(muted()));
                    if h == "reach" {
                        r.on_hover_text(self.t("reach_hint"));
                    }
                }
                ui.end_row();
                for (l, who, ninho_id, dock) in &rows {
                    ui.label(RichText::new(l.port.to_string()).strong().color(fg()));
                    ui.label(RichText::new(if l.program.is_empty() { "?" } else { &l.program }).color(fg()));
                    ui.label(RichText::new(l.pid.to_string()).color(muted()));
                    let col = if ninho_id.is_some() { ok() } else if who == "Windows" { muted() } else if who.contains(self.t("blocks")) { amber() } else if dock.is_some() { brand() } else { fg() };
                    ui.label(RichText::new(who).color(col));
                    let local = l.addrs.iter().all(|a| a.starts_with("127.") || a == "[::1]");
                    ui.label(RichText::new(if local { self.t("this_pc") } else { self.t("network") }).size(12.0).color(muted()))
                        .on_hover_text(l.addrs.join("  "));
                    ui.horizontal(|ui| {
                        if ports::hint(l.port) != "Windows" && named(ui.add(button(self.t("open"), Tone::Neutral, CONTROL_SM)), format!("{} {}", self.t("open"), l.port)).clicked() {
                            open(&format!("http://localhost:{}", l.port));
                        }
                        // Windows' own programs can not be stopped from here.
                        if let Some(d) = dock {
                            // A Docker container: docker stop, not a kill of the relay program that serves every container.
                            if named(ui.add(button(self.t("stop_container"), Tone::Danger, CONTROL_SM)), format!("{} {}", self.t("stop_container"), d.name)).clicked() {
                                self.confirm_docker = Some(d.clone());
                            }
                        } else if !ports::is_system(&l.program, l.pid) {
                            if let Some(id) = ninho_id {
                                // A server of Ninho: the normal stop, not a kill.
                                if named(ui.add(button(self.t("stop"), Tone::Neutral, CONTROL_SM)), format!("{} {who}", self.t("stop"))).clicked() {
                                    stop_module = Some(id.clone());
                                }
                            } else if named(ui.add(button(self.t("stop_program"), Tone::Danger, CONTROL_SM)), format!("{} {} {}", self.t("stop_program"), l.program, l.port)).clicked() {
                                self.confirm_kill = Some((*l).clone());
                            }
                        }
                    });
                    ui.end_row();
                }
            });
        });
        if let Some(id) = stop_module {
            let (shared, s) = (self.shared.clone(), self.s.clone());
            std::thread::spawn(move || services::stop(&shared, &s, &id));
        }
        ui.add_space(6.0);
        let free: Vec<String> = self
            .s
            .services
            .iter()
            .filter(|c| c.enabled && ports::owner(&list, c.port).is_none())
            .map(|c| format!("{} ({})", c.port, c.title()))
            .collect();
        if !free.is_empty() {
            ui.label(RichText::new(format!("{}: {}", self.t("ninho_free"), free.join(" · "))).size(12.0).color(muted()));
        }
        ui.add_space(10.0);
        super::docker_ui::draw_docker_services_section(ui, &mut self.docker_ui, &self.shared, self.s.language);
    }


    /// "Stop container": the same kind of confirmation as ending a program; docker stop keeps the container.
    pub(super) fn docker_window(&mut self, ctx: &egui::Context) {
        let Some(d) = self.confirm_docker.clone() else { return };
        let mut keep = true;
        egui::Window::new(self.t("stop_container"))
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                let ports_txt = d.ports.iter().filter(|p| p.proto == "tcp").map(|p| p.host_port.to_string()).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(", ");
                ui.label(fill(self.t("stop_container_text"), &[("name", &d.name), ("image", &d.image), ("ports", &ports_txt)]));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(button(self.t("stop_container"), Tone::Danger, CONTROL)).clicked() {
                        let (shared, lang, d) = (self.shared.clone(), self.s.language, d.clone());
                        std::thread::spawn(move || {
                            match docker::stop(&d.id) {
                                Ok(()) => shared.say(format!("{} {} ({})", tr(lang, "log_container_stopped"), d.name, d.image)),
                                Err(e) => shared.say(format!("{} {}: {e}", tr(lang, "log_container_stop_failed"), d.name)),
                            }
                            shared.refresh_docker(true);
                            shared.refresh();
                        });
                        keep = false;
                    }
                    if ui.add(button(self.t("cancel"), Tone::Neutral, CONTROL)).clicked() {
                        keep = false;
                    }
                });
            });
        if !keep {
            self.confirm_docker = None;
        }
    }

    pub(super) fn kill_window(&mut self, ctx: &egui::Context) {
        let Some(l) = self.confirm_kill.clone() else { return };
        let mut keep = true;
        egui::Window::new(self.t("stop_program"))
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                let exe = if l.program.is_empty() { "?" } else { l.program.as_str() };
                ui.label(fill(self.t("end_text"), &[("exe", exe), ("pid", &l.pid.to_string()), ("port", &l.port.to_string())]));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let b = button(self.t("end_go"), Tone::Danger, CONTROL);
                    if ui.add(b).clicked() {
                        match ports::kill(l.pid) {
                            Ok(()) => self.shared.say(format!("{} {} (PID {})", self.t("stopped_program"), l.program, l.pid)),
                            Err(e) => self.shared.say(format!("{} {}: {e}", self.t("could_not_stop"), l.program)),
                        }
                        let shared = self.shared.clone();
                        std::thread::spawn(move || shared.refresh());
                        keep = false;
                    }
                    if ui.add(button(self.t("cancel"), Tone::Neutral, CONTROL)).clicked() {
                        keep = false;
                    }
                });
            });
        if !keep {
            self.confirm_kill = None;
        }
    }

}
