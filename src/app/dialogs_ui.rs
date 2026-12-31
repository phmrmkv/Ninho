//! Standalone modal dialogs: Add server, Create project (Quick app) and Environment health check.

use super::*;

impl NinhoApp {
    pub(super) fn open_new(&mut self) {
        self.nn_kind = "mysql".into();
        self.nn_label.clear();
        self.nn_err = None;
        self.prefill_new();
        self.show_new = true;
    }

    /// Suggested port and folder for a new server of the chosen kind.
    fn prefill_new(&mut self) {
        let d = services::def(&self.nn_kind);
        self.nn_port = free_port(&self.s, d.default_port + 1).to_string();
        let id = self.s.next_id(&self.nn_kind);
        self.nn_dir = match d.key {
            "mysql" => platform::join(&self.s.root, &["data", &id]),
            "php" => self.s.doc_root.clone(),
            _ => String::new(),
        };
    }

    fn create_server(&mut self) {
        let port = match self.nn_port.trim().parse::<u32>() {
            Ok(p) if port_ok(p) => p as u16,
            _ => {
                self.nn_err = Some(self.t("bad_port").into());
                return;
            }
        };
        if let Some(c) = self.s.services.iter().find(|c| c.port == port) {
            self.nn_err = Some(format!("{} {port}: {}", self.t("same_port"), c.title()));
            return;
        }
        if self.nn_kind == "mysql" && self.nn_dir.trim().is_empty() {
            self.nn_err = Some(self.t("need_folder").into());
            return;
        }
        let id = self.s.next_id(&self.nn_kind);
        let n = id.rsplit('-').next().unwrap_or("2").to_string();
        let label = if self.nn_label.trim().is_empty() { format!("{} {n}", services::def(&self.nn_kind).name) } else { self.nn_label.trim().to_string() };
        let mut c = ServiceCfg::base(&self.nn_kind);
        c.id = id;
        c.label = label.clone();
        c.enabled = true;
        c.port = port;
        c.data_dir = self.nn_dir.trim().to_string();
        self.s.services.push(c);
        self.save();
        self.shared.say(format!("{} {label} ({} {port})", self.t("server_added"), self.t("port")));
        self.show_new = false;
    }

    pub(super) fn remove_server(&mut self, id: &str) {
        let title = self.s.svc(id).title();
        self.s.services.retain(|c| c.id != id);
        self.save();
        self.shared.say(format!("{} {title}. {}", self.t("server_removed"), self.t("data_kept")));
    }

    fn create_project(&mut self) {
        let name = self.np_name.trim().to_string();
        if name.is_empty() {
            self.np_err = Some(self.t("need_name").into());
            return;
        }
        if !name_ok(&name) {
            self.np_err = Some(self.t("bad_name").into());
            return;
        }
        let dir = Path::new(&self.s.doc_root).join(&name);
        if dir.exists() {
            self.np_err = Some(self.t("exists").into());
            return;
        }
        let Some(t) = self.np_list.get(self.np_kind).cloned() else { return };
        let src = self.np_source.trim().to_string();
        let src_opt = if templates::needs_source(&t) { Some(src.as_str()) } else { None };
        if let Err(e) = templates::check(&t, &name, src_opt) {
            self.np_err = Some(e.to_string());
            return;
        }
        let path_env = services::tool_path(&self.s);
        let missing = templates::missing_tools(&t, &path_env);
        if !missing.is_empty() {
            self.np_err = Some(format!("{} {}", self.t("missing_tools"), missing.join(", ")));
            return;
        }
        let (shared, s, db) = (self.shared.clone(), self.s.clone(), self.np_db);
        match templates::command(&t, &name, src_opt) {
            None => {
                if let Err(e) = templates::create_direct(&t, &dir) {
                    self.np_err = Some(format!("{name}: {e}"));
                    return;
                }
                shared.say(format!("{name}: {}", self.t("project_created")));
            }
            Some(script) => {
                let blank_line = if cfg!(windows) { "echo." } else { "echo" };
                let script = format!("{script} && {blank_line} && echo {}", self.t("project_done"));
                platform::terminal_run(&format!("{} - {name}", t.name), &script, Some(Path::new(&s.doc_root)), Some(&path_env));
                shared.say(self.t("after_download"));
            }
        }
        std::thread::spawn(move || {
            if db && shared.state("mysql") == State::Running {
                match services::mysql_exec(&s, "mysql", &format!("CREATE DATABASE IF NOT EXISTS `{name}`"), "") {
                    Ok(()) => shared.say(format!("{name}: {}", tr(s.language, "log_db_created"))),
                    Err(e) => shared.say(format!("{name}: {} {e}", tr(s.language, "log_db_create_failed"))),
                }
            }
            sites::refresh(&shared, &s, true);
        });
        self.show_project = false;
    }


    pub(super) fn run_health(&mut self) {
        self.health_win = true;
        let (slot, s) = (self.health.clone(), self.s.clone());
        *slot.lock().unwrap() = None;
        std::thread::spawn(move || {
            let r = health::check(&s);
            *slot.lock().unwrap() = Some(r);
        });
    }

    /// Findings of the environment check: problems first, each with what to do.
    pub(super) fn health_window(&mut self, ctx: &egui::Context) {
        let mut open = self.health_win;
        let list = self.health.lock().unwrap().clone();
        let mut again = false;
        egui::Window::new(self.t("health")).open(&mut open).collapsible(false).resizable(true).default_size(vec2(640.0, 480.0)).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
            match &list {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new(self.t("checking")).color(muted()));
                    });
                }
                Some(items) => {
                    let (n_ok, n_warn, n_err) = health::counts(items);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("  {n_err} {}  ", self.t("h_errors"))).strong().color(bad()).background_color(bad_soft()));
                        ui.label(RichText::new(format!("  {n_warn} {}  ", self.t("h_warnings"))).strong().color(amber()).background_color(amber_soft()));
                        ui.label(RichText::new(format!("  {n_ok} {}  ", self.t("h_ok"))).strong().color(ok()).background_color(ok_soft()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(button(self.t("check_again"), Tone::Neutral, CONTROL_SM)).clicked() {
                                again = true;
                            }
                        });
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        let mut sorted: Vec<&health::Finding> = items.iter().collect();
                        sorted.sort_by_key(|f| match f.level { health::Level::Error => 0, health::Level::Warn => 1, health::Level::Ok => 2 });
                        for f in sorted {
                            let (mark, col, soft) = match f.level {
                                health::Level::Error => (self.t("h_error"), bad(), bad_soft()),
                                health::Level::Warn => (self.t("h_warning"), amber(), amber_soft()),
                                health::Level::Ok => (self.t("h_ok_tag"), ok(), ok_soft()),
                            };
                            egui::Frame::NONE.fill(surface()).stroke(Stroke::new(1.0, line())).corner_radius(CornerRadius::same(RADIUS)).inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(format!(" {mark} ")).size(12.0).strong().color(col).background_color(soft));
                                    ui.label(RichText::new(&f.title).strong().color(fg()));
                                });
                                if !f.detail.is_empty() {
                                    ui.label(RichText::new(&f.detail).size(12.5).color(muted()));
                                }
                                if let Some(fix) = &f.fix {
                                    ui.label(RichText::new(format!("{} {fix}", self.t("h_fix"))).size(12.5).color(fg()));
                                }
                            });
                            ui.add_space(4.0);
                        }
                    });
                }
            }
        });
        self.health_win = open;
        if again {
            self.run_health();
        }
    }


    pub(super) fn new_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_new;
        let mut go = false;
        let mut cancel = false;
        egui::Window::new(self.t("new_server"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.label(RichText::new(self.t("new_server_hint")).size(12.0).color(muted()));
                ui.add_space(4.0);
                let mut changed = false;
                egui::Grid::new("nn").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    ui.label(self.t("kind"));
                    let current = services::def(&self.nn_kind).name;
                    egui::ComboBox::from_id_salt("nnkind").selected_text(current).show_ui(ui, |ui| {
                        for d in SERVICES.iter().filter(|d| d.multi) {
                            if ui.selectable_value(&mut self.nn_kind, d.key.to_string(), d.name).changed() {
                                changed = true;
                            }
                        }
                    });
                    ui.end_row();
                    ui.label(self.t("name"));
                    ui.add(egui::TextEdit::singleline(&mut self.nn_label).hint_text(format!("{} 2", current)).desired_width(220.0));
                    ui.end_row();
                    ui.label(self.t("port"));
                    ui.add(egui::TextEdit::singleline(&mut self.nn_port).desired_width(80.0));
                    ui.end_row();
                    if self.nn_kind == "mysql" || self.nn_kind == "php" {
                        ui.label(self.t(if self.nn_kind == "mysql" { "data_folder" } else { "site_folder" }));
                        ui.horizontal(|ui| {
                            ui.add_sized([240.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.nn_dir));
                            self.folder_button(ui, "nn_dir", &self.nn_dir.clone());
                        });
                        ui.end_row();
                    }
                });
                if changed {
                    self.prefill_new();
                }
                if self.nn_kind == "mysql" {
                    ui.label(RichText::new(self.t("mysql_new_hint")).size(12.0).color(muted()));
                }
                if let Some(e) = &self.nn_err {
                    ui.colored_label(bad(), e);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(button(self.t("create_server_go"), Tone::Primary, CONTROL)).clicked() {
                        go = true;
                    }
                    if ui.add(button(self.t("cancel"), Tone::Neutral, CONTROL)).clicked() {
                        cancel = true;
                    }
                });
            });
        self.show_new = open && !cancel;
        if go {
            self.create_server();
        }
    }


    pub(super) fn project_window(&mut self, ctx: &egui::Context) {
        if self.np_list.is_empty() {
            self.np_list = templates::all(&self.s);
            self.np_kind = 0;
            self.np_db = self.np_list.first().is_some_and(|t| t.create_db);
        }
        let mut open = self.show_project;
        let mut go = false;
        let mut picked = None;
        egui::Window::new(self.t("quick_app"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                egui::Grid::new("np").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
                    ui.label(self.t("project_name"));
                    let r = ui.add(egui::TextEdit::singleline(&mut self.np_name).desired_width(260.0));
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        go = true;
                    }
                    ui.end_row();
                    ui.label(self.t("project_type"));
                    let current = self.np_list.get(self.np_kind).map(|t| t.name.clone()).unwrap_or_default();
                    egui::ComboBox::from_id_salt("kind").width(260.0).selected_text(current).show_ui(ui, |ui| {
                        for (i, t) in self.np_list.iter().enumerate() {
                            if ui.selectable_label(i == self.np_kind, &t.name).clicked() {
                                picked = Some(i);
                            }
                        }
                    });
                    ui.end_row();
                    if self.np_list.get(self.np_kind).is_some_and(templates::needs_source) {
                        let hint = if self.np_list[self.np_kind].kind == "git" { "https://github.com/…/….git" } else { "https://…/projeto.zip" };
                        ui.label(self.t("project_source"));
                        ui.add(egui::TextEdit::singleline(&mut self.np_source).hint_text(hint).desired_width(260.0));
                        ui.end_row();
                    }
                });
                let label = self.t("auto_db");
                ui.checkbox(&mut self.np_db, label);
                let host = sites::hostname(&self.s.hostname_format, if self.np_name.is_empty() { "…" } else { self.np_name.trim() });
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.t("your_site_at")).color(muted()));
                    ui.label(RichText::new(format!("http://{host}")).color(fg()));
                });
                ui.label(RichText::new(self.t("own_templates")).size(12.0).color(muted()));
                if let Some(e) = &self.np_err {
                    ui.colored_label(bad(), e);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(button(self.t("create_project"), Tone::Primary, CONTROL)).clicked() {
                        go = true;
                    }
                    if ui.add(button(self.t("templates_file"), Tone::Neutral, CONTROL)).clicked() {
                        open_text(&Path::new(&self.s.root).join("etc").join("ninho-templates.json"));
                    }
                });
            });
        if let Some(i) = picked {
            self.np_kind = i;
            self.np_db = self.np_list[i].create_db;
            self.np_err = None;
        }
        self.show_project = open;
        if !open {
            // Read the templates again next time (the person may have edited the file).
            self.np_list.clear();
        }
        if go {
            self.create_project();
        }
    }

}
