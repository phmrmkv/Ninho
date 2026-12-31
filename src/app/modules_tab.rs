//! Modules tab: server status table, per-module Config menu, port-conflict hints, CLI tools line, HTTPS and Admin actions.

use super::*;

impl NinhoApp {
    pub(super) fn modules_table(&mut self, ui: &mut egui::Ui) {
        let ids: Vec<String> = self.s.services.iter().filter(|c| c.enabled).map(|c| c.id.clone()).collect();
        if ids.is_empty() {
            ui.add_space(12.0);
            ui.label(RichText::new(self.t("no_modules")).color(muted()));
            ui.add_space(4.0);
            if ui.add(button(self.t("choose_servers"), Tone::Primary, CONTROL)).clicked() {
                self.open_prefs();
                self.prefs_tab = 1;
            }
            return;
        }
        let mut action: Option<(String, &'static str)> = None;
        egui::ScrollArea::both().id_salt("mods").auto_shrink([false, true]).max_height((ui.available_height() - 60.0).max(120.0)).show(ui, |ui| {
            egui::Grid::new("mods").num_columns(4).striped(true).spacing([14.0, 6.0]).min_row_height(40.0).show(ui, |ui| {
                for h in ["module", "pids", "ports_col", "actions"] {
                    ui.label(RichText::new(self.t(h)).strong().size(12.0).color(muted()));
                }
                ui.end_row();
                for id in &ids {
                    let c = self.s.svc(id).clone();
                    let st = self.shared.state(id);
                    let version = services::version_label(&self.s, id);
                    let installing = self.shared.installing.lock().unwrap().get(id).cloned();
                    // Module: icon, name and version, on green while it runs (red when another program holds its port).
                    let bg = match st {
                        State::Running => ok_soft(),
                        State::Foreign => bad_soft(),
                        State::Busy => amber_soft(),
                        State::Stopped => Color32::TRANSPARENT,
                    };
                    let row = egui::Frame::NONE.fill(bg).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(6, 4)).show(ui, |ui| {
                        ui.set_min_width(220.0);
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                            icons::draw(ui.painter(), r, &c.key);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.label(RichText::new(c.title()).strong().size(14.0).color(fg()));
                                let sub = match (&installing, &version) {
                                    (Some(m), _) => format!("{} {m}", self.t("installing")),
                                    (None, Some(v)) if st == State::Stopped => format!("{} · {}", short_ver(v), self.t("stopped")),
                                    (None, Some(v)) => short_ver(v),
                                    (None, None) => self.t("not_installed").into(),
                                };
                                ui.label(RichText::new(sub).size(12.0).color(muted()));
                            });
                        });
                    });
                    let state_txt = match st {
                        State::Running => self.t("running"),
                        State::Stopped => self.t("stopped"),
                        State::Busy => self.t("working"),
                        State::Foreign => self.t("port_in_use"),
                    };
                    let row_label = format!("{}, {}, {state_txt}", c.title(), version.as_deref().map(short_ver).unwrap_or_else(|| self.t("not_installed").into()));
                    row.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, row_label.clone()));
                    let pids = services::pids(&self.shared, &self.s, id);
                    ui.label(RichText::new(if pids.is_empty() { "—".to_string() } else { pids.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ") }).monospace().size(12.0).color(fg()));
                    let mut ports_txt = c.port.to_string();
                    if c.key == "mailpit" {
                        ports_txt = format!("{ports_txt}, {}", services::mailpit_web_port(&c));
                    }
                    ui.label(RichText::new(ports_txt).monospace().size(12.0).color(if st == State::Foreign { bad() } else { fg() }));
                    ui.horizontal(|ui| {
                        let small = |t: &str, tone: Tone| button(t, tone, CONTROL_SM).min_size(vec2(84.0, CONTROL_SM));
                        if version.is_none() {
                            let label = if installing.is_some() { self.t("working") } else if install::page(&c.key).is_some() { self.t("download") } else { self.t("install") };
                            if named(ui.add_enabled(installing.is_none(), small(label, Tone::Primary)), format!("{label} {}", c.title())).clicked() {
                                action = Some((id.clone(), "install"));
                            }
                        } else {
                            let (label, tone) = match st {
                                State::Running => (self.t("stop"), Tone::Neutral),
                                State::Busy => (self.t("working"), Tone::Neutral),
                                State::Foreign => (self.t("see_ports"), Tone::Neutral),
                                State::Stopped => (self.t("start"), Tone::Primary),
                            };
                            if named(ui.add_enabled(st != State::Busy, small(label, tone)).on_hover_text(format!("{label} {}", c.title())), format!("{label} {}", c.title())).clicked() {
                                action = Some((id.clone(), if st == State::Foreign { "ports" } else { "toggle" }));
                            }
                        }
                        let can_admin = st == State::Running && matches!(c.key.as_str(), "apache" | "nginx" | "caddy" | "mysql" | "mariadb" | "postgres" | "mongodb" | "php" | "mailpit" | "redis");
                        let adm = ui.add_enabled(can_admin, small(self.t("admin"), Tone::Neutral)).on_hover_text(self.t("admin_hint"));
                        let adm = if st == State::Running { adm } else { adm.on_disabled_hover_text(self.t("admin_off_hint")) };
                        if named(adm, format!("{} {}", self.t("admin"), c.title())).clicked() {
                            action = Some((id.clone(), "admin"));
                        }
                        let (cfg_btn, _) = egui::containers::menu::MenuButton::from_button(small(self.t("config"), Tone::Neutral)).ui(ui, |ui| self.config_menu(ui, id));
                        named(cfg_btn, format!("{} {}", self.t("config"), c.title()));
                        let log = services::log_file(&self.s, id);
                        if named(ui.add_enabled(log.is_some(), small(self.t("logs"), Tone::Neutral)).on_disabled_hover_text(self.t("no_log_yet")), format!("{} {}", self.t("logs"), c.title())).clicked()
                            && let Some(f) = log
                        {
                            self.log_win = LogWin { open: true, title: c.title(), file: f, ..Default::default() };
                        }
                    });
                    ui.end_row();
                }
            });
        });
        match action {
            Some((id, "install")) => self.install(&id),
            Some((id, "toggle")) => self.toggle(id),
            Some((_, "ports")) => self.tab = 1,
            Some((id, "admin")) => self.admin(&id),
            _ => {}
        }
    }

    /// Config menu of one module: version, its settings file, PHP extensions, port, folder.
    fn config_menu(&mut self, ui: &mut egui::Ui, id: &str) {
        ui.set_min_width(240.0);
        let c = self.s.svc(id).clone();
        let d = services::def(&c.key);
        let vs = services::versions(&self.s.root, d);
        ui.menu_button(self.t("version"), |ui| {
            let mut pick: Option<String> = None;
            if ui.radio(c.version.is_empty(), self.t("newest")).clicked() {
                pick = Some(String::new());
            }
            for v in vs.iter().rev() {
                if ui.radio(c.version == *v, v).clicked() {
                    pick = Some(v.clone());
                }
            }
            if vs.is_empty() {
                ui.label(RichText::new(self.t("not_installed")).color(muted()));
            }
            if let Some(v) = pick {
                if let Some(cfg) = self.s.services.iter_mut().find(|x| x.id == id) {
                    cfg.version = v;
                }
                self.save();
                self.shared.say(format!("{}: {} {}", c.title(), self.t("version_set"), services::version_label(&self.s, id).unwrap_or_default()));
                ui.close();
            }
        });
        if let Some(f) = services::config_file(&self.s, id) {
            let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if ui.button(format!("{} {name}", self.t("open"))).clicked() {
                open_text(&f);
                ui.close();
            }
        }
        if c.key == "apache" {
            let mut on = self.s.https;
            if ui.checkbox(&mut on, self.t("https_sites")).on_hover_text(self.t("https_hint")).changed() {
                self.set_https(on);
                ui.close();
            }
        }
        if c.key == "php" {
            if let Some(v) = services::version_dir(&self.s, id) {
                let (have, on) = xdebug::status(&v);
                if !have {
                    if ui.button(self.t("xdebug_get")).clicked() {
                        let (shared, dir, lang) = (self.shared.clone(), v.clone(), self.s.language);
                        std::thread::spawn(move || match xdebug::install(&dir, &shared, lang) {
                            Ok(ver) => shared.say(format!("Xdebug {ver}: {}", tr(lang, "log_xdebug_installed"))),
                            Err(e) => shared.say(format!("Xdebug: {e}")),
                        });
                        ui.close();
                    }
                } else {
                    let mut x = on;
                    if ui.checkbox(&mut x, "Xdebug").on_hover_text(self.t("xdebug_hint")).changed() {
                        match xdebug::set(&v, x) {
                            Ok(()) => self.shared.say(format!("Xdebug {} {}", if x { self.t("ext_on") } else { self.t("ext_off") }, self.t("restart_php"))),
                            Err(e) => self.shared.say(format!("Xdebug: {e}")),
                        }
                    }
                }
            }
            if let Some(v) = services::version_dir(&self.s, id) {
                let ini = v.join("php.ini");
                ui.menu_button(self.t("extensions"), |ui| {
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for (ext, on) in phpini::list(&ini) {
                            let mut checked = on;
                            if ui.checkbox(&mut checked, &ext).changed() {
                                match phpini::set(&ini, &ext, checked) {
                                    Ok(()) => self.shared.say(format!("PHP: {ext} {} {}", if checked { self.t("ext_on") } else { self.t("ext_off") }, self.t("restart_php"))),
                                    Err(e) => self.shared.say(format!("PHP: {} {e}", self.t("log_phpini_change_failed"))),
                                }
                            }
                        }
                    });
                });
            }
        }
        if c.key == "mysql" && ui.button(self.t("db_tools")).clicked() {
            self.open_db_tools(id);
            ui.close();
        }
        if matches!(c.key.as_str(), "mysql" | "mariadb") {
            if ui.button(self.t("pw_menu")).clicked() {
                self.open_pw(id);
                ui.close();
            }
            if crate::mysqlpw::has_stored(&self.s, id) && ui.button(self.t("pw_forget")).on_hover_text(self.t("pw_forget_hint")).clicked() {
                self.forget_pw(id);
                ui.close();
            }
        }
        if ui.button(self.t("change_port")).clicked() {
            self.open_prefs();
            self.prefs_tab = 1;
            ui.close();
        }
        if let Some(v) = services::version_dir(&self.s, id)
            && ui.button(self.t("explore")).clicked()
        {
            open(&v.to_string_lossy());
            ui.close();
        }
        if c.is_extra() && self.shared.state(id) != State::Running {
            ui.separator();
            if ui.button(self.t("remove")).on_hover_text(self.t("data_kept")).clicked() {
                self.remove_server(id);
                ui.close();
            }
        }
    }

    /// Warnings for modules whose port another program holds, with a one-click fix.
    pub(super) fn foreign_hints(&mut self, ui: &mut egui::Ui) {
        let mut change: Option<(String, u16)> = None;
        for c in self.s.services.clone().iter().filter(|c| c.enabled) {
            if self.shared.state(&c.id) != State::Foreign {
                continue;
            }
            let foreign = self.shared.foreign.lock().unwrap().get(&c.id).cloned().unwrap_or_default();
            let program = foreign.split(" (PID").next().unwrap_or("").to_string();
            let pid = foreign.split("PID ").nth(1).and_then(|p| p.trim_end_matches(')').parse::<u32>().ok()).unwrap_or(0);
            let suggestion = self.suggest_port(c);
            let why = if ports::is_system(&program, pid) {
                format!("{}: {} {} {}", c.title(), self.t("taken_windows_1"), c.port, self.t("taken_windows_2"))
            } else {
                format!("{}: {} {} {} {program}.", c.title(), self.t("taken_other_1"), c.port, self.t("taken_other_2"))
            };
            egui::Frame::NONE.fill(amber_soft()).stroke(Stroke::new(1.0, line())).corner_radius(CornerRadius::same(6)).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{why} {} {suggestion} {}", self.t("taken_fix_1"), self.t("taken_fix_2"))).size(12.0).color(fg()));
                    let b = button(format!("{} {suggestion}", self.t("use_port")), Tone::Primary, CONTROL_SM);
                    if ui.add(b).clicked() {
                        change = Some((c.id.clone(), suggestion));
                    }
                });
            });
            ui.add_space(4.0);
        }
        if let Some((id, p)) = change {
            self.set_port(&id, p);
        }
    }

    /// The command line tools the Terminal button puts on the PATH.
    pub(super) fn tools_line(&mut self, ui: &mut egui::Ui) {
        let mut parts = Vec::new();
        for (tool, name, dir) in install::TOOLS.iter().filter(|t| matches!(t.0, "php" | "nodejs" | "mysql")) {
            if let Some(v) = install::installed(&self.s.root, dir).last() {
                let _ = tool;
                parts.push(format!("{name} {}", short_ver(v)));
            }
        }
        if !parts.is_empty() {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                icons::draw(ui.painter(), r, "nodejs");
                ui.label(RichText::new(format!("{}: {}", self.t("in_terminal"), parts.join(" · "))).size(12.0).color(muted()));
            });
        }
    }


    /// HTTPS for the .test sites: local authority trusted by Windows (user store, Windows asks), a certificate per
    /// site, Apache on 443. Turning it off keeps the certificates for next time.
    fn set_https(&mut self, on: bool) {
        self.s.https = on;
        self.save();
        let (shared, s) = (self.shared.clone(), self.s.clone());
        let lang = s.language;
        std::thread::spawn(move || {
            if on {
                let Some(openssl) = services::version_dir(&s, "apache").map(|v| v.join("bin").join(platform::exe("openssl"))).filter(|p| p.is_file()) else {
                    shared.say(format!("HTTPS: {}", tr(lang, "log_https_need_apache")));
                    return;
                };
                if let Err(e) = certs::ensure_ca(&s, &openssl) {
                    shared.say(format!("HTTPS: {e}"));
                    return;
                }
                if !certs::ca_trusted(&s) {
                    shared.say(format!("HTTPS: {}", tr(lang, "log_https_trust_ask")));
                    match certs::trust_ca(&s) {
                        Ok(()) => shared.say(format!("HTTPS: {}", tr(lang, "log_https_trusted"))),
                        Err(e) => shared.say(format!("HTTPS: {e}")),
                    }
                }
            }
            sites::refresh(&shared, &s, true);
            if shared.state("apache") == State::Running {
                services::stop(&shared, &s, "apache");
                services::start(&shared, &s, "apache");
            }
            shared.say(if on { tr(lang, "log_https_on") } else { tr(lang, "log_https_off") });
        });
    }


    /// Admin of a running module: its page, its database tool, or its command line.
    fn admin(&mut self, id: &str) {
        let c = self.s.svc(id).clone();
        match c.key.as_str() {
            "apache" | "nginx" | "caddy" | "php" => open(&if c.port == 80 { "http://localhost".to_string() } else { format!("http://localhost:{}", c.port) }),
            "mailpit" => open(&format!("http://localhost:{}", services::mailpit_web_port(&c))),
            "redis" => {
                if let Some(v) = services::version_dir(&self.s, id) {
                    let cli = v.join(platform::exe("redis-cli"));
                    platform::terminal_run("Redis", &format!("{} -p {}", platform::quote(&cli.display().to_string()), c.port), None, None);
                }
            }
            "mysql" | "mariadb" => self.mysql_admin(&c),
            "mongodb" => match crate::mongo::mongosh_exe(&self.s.root) {
                Some(sh) => {
                    let _ = std::process::Command::new("cmd").args(["/c", "start", "MongoDB", "cmd", "/k"]).arg(format!("\"{}\" --host 127.0.0.1 --port {}", sh.display(), c.port)).spawn();
                }
                None => self.shared.say(format!("MongoDB: {}", self.t("log_no_mongosh"))),
            },
            "postgres" => {
                if let Some(v) = services::version_dir(&self.s, id) {
                    let psql = v.join("bin").join(platform::exe("psql"));
                    platform::terminal_run("PostgreSQL", &format!("{} -h 127.0.0.1 -p {} -U postgres", platform::quote(&psql.display().to_string()), c.port), None, None);
                }
            }
            _ => {}
        }
    }

    /// MySQL admin: HeidiSQL when present; else Adminer (one PHP file, from adminer.org) served by the installed PHP.
    fn mysql_admin(&mut self, c: &ServiceCfg) {
        let heidi = Path::new(&self.s.root).join("bin").join("heidisql").join("heidisql.exe");
        if heidi.is_file() {
            let _ = std::process::Command::new(heidi).spawn();
            return;
        }
        let Some(php) = services::version_dir(&self.s, "php") else {
            self.shared.say(self.t("need_php"));
            return;
        };
        let (shared, root, mysql_port, lang) = (self.shared.clone(), self.s.root.clone(), c.port, self.s.language);
        std::thread::spawn(move || {
            let dir = Path::new(&root).join("bin").join("adminer");
            let file = dir.join("index.php");
            if !file.is_file() {
                let _ = std::fs::create_dir_all(&dir);
                shared.say(format!("Adminer: {} https://www.adminer.org/latest-mysql-en.php", tr(lang, "log_downloading")));
                let curl = if cfg!(windows) { PathBuf::from(r"C:\Windows\System32\curl.exe") } else { platform::curl() };
                let ok = std::process::Command::new(curl)
                    .args(["-L", "-f", "-s", "-o"])
                    .arg(&file)
                    .arg("https://www.adminer.org/latest-mysql-en.php")
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if !ok {
                    shared.say(format!("Adminer: {}", tr(lang, "log_could_not_download")));
                    return;
                }
            }
            // One Adminer for all the MySQL servers, on its own port, started once.
            let port = 8099u16;
            if !services::port_open(port) {
                let mut cmd = std::process::Command::new(php.join(platform::exe("php")));
                cmd.args(["-S", &format!("127.0.0.1:{port}"), "-t"]).arg(&dir);
                cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
                services::hide_window(&mut cmd);
                match cmd.spawn() {
                    Ok(ch) => {
                        shared.children.lock().unwrap().insert("adminer".into(), ch);
                        std::thread::sleep(std::time::Duration::from_millis(600));
                    }
                    Err(e) => {
                        shared.say(format!("Adminer: {} {e}", tr(lang, "log_php_start_failed")));
                        return;
                    }
                }
            }
            open(&format!("http://127.0.0.1:{port}/?server=127.0.0.1:{mysql_port}&username=root"));
        });
    }


}
