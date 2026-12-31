//! Sites tab: local sites list, per-site PHP server, Cloudflare quick-tunnel sharing and per-site PATH.

use super::*;

impl NinhoApp {
    /// Settings of one site (made on first use, with a free port for its own PHP server).
    pub(super) fn site_cfg(&mut self, folder: &str) -> settings::SiteCfg {
        if let Some(c) = self.s.sites.iter().find(|c| c.folder == folder)
            && c.port != 0
        {
            return c.clone();
        }
        let used: Vec<u16> = self.s.sites.iter().map(|c| c.port).collect();
        let port = (8100..9000).find(|p| !used.contains(p) && !self.s.services.iter().any(|c| c.port == *p) && !services::port_open(*p)).unwrap_or(8100);
        let cfg = settings::SiteCfg { folder: folder.into(), php: String::new(), port };
        self.s.sites.retain(|c| c.folder != folder);
        self.s.sites.push(cfg.clone());
        self.save();
        cfg
    }

    /// Sites tab: every folder of the sites folder, what it is, its addresses and its own PHP server.
    pub(super) fn sites_view(&mut self, ui: &mut egui::Ui) {
        let list = sites::list(&self.s);
        let apache_on = self.shared.state("apache") == State::Running;
        let php_versions = services::versions(&self.s.root, services::def("php"));
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.t("sites")).size(16.0).strong().color(fg()));
            ui.label(RichText::new(format!("{} · {}", list.len(), self.s.doc_root)).size(12.0).color(muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(button(self.t("reload"), Tone::Neutral, CONTROL_SM)).clicked() {
                    self.reload();
                }
                if ui.add(button(format!("+ {}", self.t("quick_app")), Tone::Neutral, CONTROL_SM)).clicked() {
                    self.np_name.clear();
                    self.np_err = None;
                    self.show_project = true;
                }
            });
        });
        ui.label(RichText::new(if apache_on { self.t("sites_hint_on") } else { self.t("sites_hint_off") }).size(12.0).color(muted()));
        ui.add_space(6.0);
        if list.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(fill(self.t("no_sites"), &[("doc_root", &self.s.doc_root)])).color(muted()));
            ui.add_space(4.0);
            if ui.add(button(self.t("create_project"), Tone::Primary, CONTROL)).clicked() {
                self.np_name.clear();
                self.np_err = None;
                self.show_project = true;
            }
            return;
        }
        let mut action: Option<(String, &'static str)> = None;
        let mut set_php: Option<(String, String)> = None;
        let views = self.project_views(&list);
        let cfgs: Vec<settings::SiteCfg> = list.iter().map(|x| self.site_cfg_eff(&x.folder)).collect();
        egui::ScrollArea::both().id_salt("sites").auto_shrink([false, false]).show(ui, |ui| {
            // One line per cell: long addresses and paths never wrap letter by letter.
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            egui::Grid::new("sitesgrid").num_columns(3).striped(true).spacing([14.0, 6.0]).min_row_height(40.0).show(ui, |ui| {
                for h in ["site", "php_server", "actions"] {
                    ui.label(RichText::new(self.t(h)).strong().size(12.0).color(muted()));
                }
                ui.end_row();
                for (idx, site) in list.iter().enumerate() {
                    let dir = Path::new(&self.s.doc_root).join(&site.folder);
                    let kind = sites::kind(&dir);
                    let cfg = cfgs[idx].clone();
                    let serving = self.shared.children.lock().unwrap().contains_key(&format!("site:{}", site.folder)) && services::port_open(cfg.port);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&site.folder).strong().size(14.0).color(fg()));
                            if !kind.is_empty() {
                                ui.label(RichText::new(format!(" {kind} ")).size(12.0).color(on_brand()).background_color(brand()));
                            }
                            self.project_tag(ui, &views[idx]);
                        });
                        let url = sites::url(&self.s, site);
                        if ui.add_enabled(apache_on, egui::Link::new(RichText::new(&url).size(12.5))).clicked() {
                            open(&url);
                        }
                        if serving {
                            let local = format!("http://127.0.0.1:{}", cfg.port);
                            if ui.link(RichText::new(&local).size(12.0)).clicked() {
                                open(&local);
                            }
                        }
                        self.project_notes(ui, &site.folder, &views[idx], &mut action);
                    });
                    ui.horizontal(|ui| {
                        // A Node.js project has no PHP version to pick.
                        if kind != "Node.js" {
                            let shown = if cfg.php.is_empty() { services::version_label(&self.s, "php").map(|v| short_ver(&v)).unwrap_or_else(|| "—".into()) } else { short_ver(&cfg.php) };
                            // A project file that names a PHP version decides it.
                            let pinned = matches!(views[idx].php, crate::project::PhpStatus::Pinned(_));
                            let combo = ui.add_enabled_ui(!pinned, |ui| egui::ComboBox::from_id_salt(format!("php-{}", site.folder)).width(84.0).selected_text(format!("PHP {shown}")).show_ui(ui, |ui| {
                                if ui.selectable_label(cfg.php.is_empty(), self.t("same_as_module")).clicked() {
                                    set_php = Some((site.folder.clone(), String::new()));
                                }
                                for v in php_versions.iter().rev() {
                                    if ui.selectable_label(cfg.php == *v, short_ver(v)).clicked() {
                                        set_php = Some((site.folder.clone(), v.clone()));
                                    }
                                }
                            }));
                            if pinned {
                                combo.response.on_disabled_hover_text(self.t("proj_pinned"));
                            }
                        }
                        let b = if serving { button(self.t("unserve"), Tone::Neutral, CONTROL_SM) } else { button(self.t("serve"), Tone::Primary, CONTROL_SM) }.min_size(vec2(132.0, CONTROL_SM));
                        let serve_label = format!("{} {}", if serving { self.t("unserve") } else { self.t("serve") }, site.folder);
                        if named(ui.add_enabled(!php_versions.is_empty(), b).on_hover_text(format!("{} {}", self.t("serve_hint"), cfg.port)), serve_label).clicked() {
                            action = Some((site.folder.clone(), if serving { "unserve" } else { "serve" }));
                        }
                    });
                    ui.horizontal(|ui| {
                        if named(ui.add(button(self.t("open_site"), Tone::Neutral, CONTROL_SM)), format!("{} {}", self.t("open_site"), site.folder)).clicked() {
                            action = Some((site.folder.clone(), "open"));
                        }
                        let sharing = self.tunnels.contains_key(&site.folder);
                        let label = if sharing { self.t("unshare") } else { self.t("share") };
                        if named(ui.add_enabled(!self.share_busy.load(Ordering::SeqCst), button(label, Tone::Neutral, CONTROL_SM)).on_hover_text(self.t("share_hint")), format!("{label} {}", site.folder)).clicked() {
                            action = Some((site.folder.clone(), if sharing { "unshare" } else { "share" }));
                        }
                        // Less used actions in a menu, so the row fits.
                        let (more_btn, _) = egui::containers::menu::MenuButton::from_button(button(format!("{} >", self.t("more")), Tone::Neutral, CONTROL_SM)).ui(ui, |ui| {
                            for (key, what) in [("folder", "folder"), ("terminal", "terminal"), ("code", "code"), ("proj_save", "projsave")] {
                                if ui.button(self.t(key)).clicked() {
                                    action = Some((site.folder.clone(), what));
                                    ui.close();
                                }
                            }
                            ui.separator();
                            // Node.js version of this project (.nvmrc), like nvm.
                            let site_dir = Path::new(&self.s.doc_root).join(&site.folder);
                            let current = nodever::wanted(&site_dir).unwrap_or_default();
                            ui.menu_button(format!("{} {}", self.t("node_version"), if current.is_empty() { "—".into() } else { current.clone() }), |ui| {
                                for v in nodever::installed(&self.s) {
                                    if ui.radio(current == v, &v).clicked() {
                                        match nodever::set_for_project(&site_dir, &v) {
                                            Ok(()) => self.shared.say(format!("{}: Node.js {v} (.nvmrc)", site.folder)),
                                            Err(e) => self.shared.say(format!("{}: .nvmrc ({e})", site.folder)),
                                        }
                                        ui.close();
                                    }
                                }
                                ui.separator();
                                if ui.button(self.t("node_more")).clicked() {
                                    self.open_node_win();
                                    ui.close();
                                }
                            });
                        });
                        named(more_btn, format!("{} {}", self.t("more"), site.folder));
                    });
                    // Public link of a shared site, on its own row under the site.
                    let tunnel = self.tunnels.get_mut(&site.folder).map(|t| (t.url(), t.alive(), t.last_lines().last().cloned().unwrap_or_default()));
                    if let Some((url, alive, last)) = tunnel {
                        ui.end_row();
                        ui.label("");
                        ui.horizontal(|ui| {
                            match (&url, alive) {
                                (Some(u), true) => {
                                    ui.label(RichText::new(self.t("public_link")).size(12.0).color(muted()));
                                    if ui.link(RichText::new(u).size(12.5)).clicked() {
                                        open(u);
                                    }
                                    if ui.add(button(self.t("copy"), Tone::Neutral, CONTROL_SM)).clicked() {
                                        ui.ctx().copy_text(u.clone());
                                    }
                                    // QR code to open the link on a phone.
                                    if let Some(code) = qr::encode(u) {
                                        egui::containers::menu::MenuButton::from_button(button(self.t("qr"), Tone::Neutral, CONTROL_SM)).ui(ui, |ui| {
                                            let (r, qr_resp) = ui.allocate_exact_size(vec2(220.0, 220.0), Sense::hover());
                                            qr_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, format!("{} {u}", self.t("qr"))));
                                            qr::paint(&code, ui.painter(), r);
                                            ui.label(RichText::new(self.t("qr_hint")).size(12.0).color(muted()));
                                        });
                                    }
                                }
                                (None, true) => {
                                    ui.label(RichText::new(self.t("share_waiting")).size(12.0).color(amber()));
                                }
                                (_, false) => {
                                    ui.label(RichText::new(format!("{} {last}", self.t("share_failed"))).size(12.0).color(bad()));
                                }
                            }
                        });
                        ui.label("");
                    }
                    ui.end_row();
                }
            });
        });
        if let Some((folder, v)) = set_php {
            if let Some(c) = self.s.sites.iter_mut().find(|c| c.folder == folder) {
                c.php = v;
            }
            self.save();
            self.shared.say(format!("{folder}: {} {}", self.t("site_php_set"), self.t("restart_site")));
        }
        if let Some((folder, what)) = action {
            let dir = Path::new(&self.s.doc_root).join(&folder);
            let cfg = self.site_cfg_eff(&folder);
            match what {
                "serve" => {
                    self.serve_site(&folder, &cfg);
                    self.start_project_servers(&folder);
                }
                "projsave" => self.save_project_file(&folder),
                "projdb" => self.create_project_db(&folder),
                "phpget" => {
                    self.show_updates = true;
                    self.check_updates();
                }
                "unserve" => {
                    if let Some(mut ch) = self.shared.children.lock().unwrap().remove(&format!("site:{folder}")) {
                        let _ = ch.kill();
                        let _ = ch.wait();
                    }
                    self.shared.say(format!("{folder}: {}", self.t("site_stopped")));
                }
                "open" => {
                    let serving = self.shared.children.lock().unwrap().contains_key(&format!("site:{folder}"));
                    if serving {
                        open(&format!("http://127.0.0.1:{}", cfg.port));
                    } else if self.shared.state("apache") == State::Running {
                        open(&sites::url(&self.s, &sites::Site { host: sites::hostname(&self.s.hostname_format, &folder), folder: folder.clone() }));
                    } else {
                        self.serve_site(&folder, &cfg);
                        std::thread::sleep(std::time::Duration::from_millis(500));
                        open(&format!("http://127.0.0.1:{}", cfg.port));
                    }
                }
                "share" => self.share_site(&folder, &cfg),
                "unshare" => {
                    if let Some(mut t) = self.tunnels.remove(&folder) {
                        t.stop();
                    }
                    self.shared.say(format!("{folder}: {}", self.t("unshared")));
                }
                "folder" => open(&dir.to_string_lossy()),
                "terminal" => platform::terminal(&dir.display().to_string(), &self.site_path(&cfg)),
                _ => {
                    if !platform::code(&dir, &self.site_path(&cfg)) {
                        self.shared.say(self.t("no_code"));
                    }
                }
            }
        }
    }

    /// Share a site on the internet through a Cloudflare quick tunnel (no account): its own PHP server when it runs,
    /// else Apache with the site's .test name as host. cloudflared is downloaded on first use.
    fn share_site(&mut self, folder: &str, cfg: &settings::SiteCfg) {
        let own = self.shared.children.lock().unwrap().contains_key(&format!("site:{folder}"));
        let (port, host) = if own {
            (cfg.port, None)
        } else if self.shared.state("apache") == State::Running {
            (self.s.svc("apache").port, Some(sites::hostname(&self.s.hostname_format, folder)))
        } else {
            self.serve_site(folder, cfg);
            (cfg.port, None)
        };
        if share::installed(&self.s).is_none() {
            // Download it on a thread, then start the tunnel on the next click.
            let (s, shared, busy) = (self.s.clone(), self.shared.clone(), self.share_busy.clone());
            busy.store(true, Ordering::SeqCst);
            shared.say(self.t("share_installing"));
            std::thread::spawn(move || {
                match share::install(&s, &shared) {
                    Ok(_) => shared.say(format!("cloudflared: {}", tr(s.language, "log_cf_installed_share"))),
                    Err(e) => shared.say(format!("cloudflared: {} {e}", tr(s.language, "log_cf_install_failed"))),
                }
                busy.store(false, Ordering::SeqCst);
            });
            return;
        }
        match share::start(&self.s, port, host.as_deref()) {
            Ok(t) => {
                self.tunnels.insert(folder.to_string(), t);
                self.shared.say(format!("{folder}: {}", self.t("share_started")));
            }
            Err(e) => self.shared.say(format!("{folder}: {e}")),
        }
    }

    /// PATH for one site: its own PHP version and its Node.js version (.nvmrc) first, then the usual tools.
    fn site_path(&self, cfg: &settings::SiteCfg) -> String {
        let mut first = Vec::new();
        if !cfg.php.is_empty() {
            first.push(Path::new(&self.s.root).join("bin").join("php").join(&cfg.php).display().to_string());
        }
        let dir = Path::new(&self.s.doc_root).join(&cfg.folder);
        if let Some(node) = nodever::wanted(&dir).and_then(|w| nodever::resolve(&self.s, &w)).and_then(|v| nodever::dir_of(&self.s, &v)) {
            first.push(node.display().to_string());
        }
        first.push(services::tool_path(&self.s));
        first.join(";")
    }


    /// Serve one site with its own PHP server (its PHP version, its port), like a per-site PHP in Herd.
    fn serve_site(&mut self, folder: &str, cfg: &settings::SiteCfg) {
        let php_dir = if cfg.php.is_empty() { services::version_dir(&self.s, "php") } else { Some(Path::new(&self.s.root).join("bin").join("php").join(&cfg.php)) };
        let Some(php_dir) = php_dir.filter(|d| d.join(platform::exe("php")).is_file()) else {
            self.shared.say(self.t("need_php_site"));
            return;
        };
        if services::port_open(cfg.port) {
            self.shared.say(format!("{folder}: {} {}", self.t("port"), cfg.port));
            return;
        }
        let root = sites::web_root(&Path::new(&self.s.doc_root).join(folder));
        let mut cmd = std::process::Command::new(php_dir.join(platform::exe("php")));
        cmd.args(["-S", &format!("127.0.0.1:{}", cfg.port), "-t"]).arg(&root).current_dir(&root);
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        services::hide_window(&mut cmd);
        match cmd.spawn() {
            Ok(ch) => {
                self.shared.children.lock().unwrap().insert(format!("site:{folder}"), ch);
                self.shared.say(format!("{folder}: {} http://127.0.0.1:{} (PHP {})", self.t("site_serving"), cfg.port, short_ver(&php_dir.file_name().unwrap_or_default().to_string_lossy())));
            }
            Err(e) => self.shared.say(format!("{folder}: {} {e}", self.t("log_php_start_failed"))),
        }
    }

}
