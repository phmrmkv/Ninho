//! Main window shell: top header bar, right sidebar, central tab dispatcher and folder picker helpers.

use super::*;

impl NinhoApp {
    pub(super) fn header(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("top")
            .exact_size(64.0)
            .frame(egui::Frame::NONE.fill(surface()).inner_margin(Margin::symmetric(16, 0)).stroke(Stroke::new(1.0, line())))
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    if let Some(tex) = &self.logo {
                        ui.add(egui::Image::new(egui::load::SizedTexture::new(tex.id(), vec2(42.0, 42.0))).alt_text("Ninho"));
                    }
                    ui.add_space(6.0);
                    ui.vertical(|ui| {
                        // Title and tagline close together, the pair centered in the bar.
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Ninho").size(21.0).strong().color(fg()));
                            ui.label(RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).size(12.5).color(muted()));
                        });
                        ui.label(RichText::new(self.t("control_panel")).size(12.0).color(muted()));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let enabled = self.enabled_ids();
                        let on = enabled.iter().filter(|k| self.shared.state(k) == State::Running).count();
                        let (col, bg) = if on == 0 { (muted(), surface2()) } else if on == enabled.len() { (ok(), ok_soft()) } else { (amber(), amber_soft()) };
                        ui.label(RichText::new(format!("  {on} / {} {}  ", enabled.len(), self.t("modules_on"))).size(13.0).strong().color(col).background_color(bg));
                        ui.add_space(12.0);
                        let newer = self.update.lock().unwrap().as_ref().map(|r| r.version.clone());
                        if let Some(v) = newer {
                            if ui.add(button(format!("{} {v}", self.t("update_available")), Tone::Primary, CONTROL_SM)).clicked() {
                                self.update_win = true;
                            }
                            ui.add_space(8.0);
                        }
                        // Theme: one button, a sun in the light theme and a moon in the dark one; a click switches (saved in ninho.json).
                        if self.theme_button(ui) {
                            self.s.theme = if dark() { "light" } else { "dark" }.into();
                            self.save();
                        }
                    });
                });
            });
    }

    /// Sun (light theme) or moon (dark theme), crossfading and turning when the theme changes. True when clicked.
    fn theme_button(&self, ui: &mut egui::Ui) -> bool {
        let size = vec2(CONTROL, CONTROL_SM);
        let (r, painter) = ui.allocate_painter(size, egui::Sense::click());
        let to = if dark() { self.t("theme_to_light") } else { self.t("theme_to_dark") };
        let r = named(r, to).on_hover_text(to);
        let rect = r.rect;
        let hot = r.hovered() || r.has_focus();
        let bg = if hot { surface2() } else { surface() };
        painter.rect(rect, CornerRadius::same(RADIUS), bg, Stroke::new(1.0, if hot { brand() } else { line() }), egui::StrokeKind::Inside);
        let t = ui.ctx().animate_bool_with_time(egui::Id::unique("theme-icon"), dark(), 0.35);
        let c = rect.center();
        let col = if hot { brand() } else { fg() };
        // Sun: a disc and 8 rays that shrink and turn away as the moon comes in.
        if t < 1.0 {
            let a = 1.0 - t;
            let sun = col.gamma_multiply(a);
            painter.circle_filled(c, 4.2 * (0.6 + 0.4 * a), sun);
            for i in 0..8 {
                let ang = i as f32 * std::f32::consts::FRAC_PI_4 + t * 1.2;
                let d = vec2(ang.cos(), ang.sin());
                painter.line_segment([c + d * 6.6, c + d * (6.6 + 2.6 * a)], Stroke::new(1.6, sun));
            }
        }
        // Moon: a disc with a bite taken by a disc of the button's own color.
        if t > 0.0 {
            let moon = col.gamma_multiply(t);
            let rad = 6.4 * (0.7 + 0.3 * t);
            painter.circle_filled(c, rad, moon);
            painter.circle_filled(c + vec2(3.4, -2.6) * (0.6 + 0.4 * t), rad * 0.82, bg);
        }
        r.clicked()
    }

    /// "Choose folder…" next to a folder field: Windows' folder dialog on a thread; the answer is put in the field named by
    /// \`tag\` (see apply_folder_pick).
    pub(super) fn folder_button(&self, ui: &mut egui::Ui, tag: &str, start: &str) {
        self.folder_button_with(ui, tag, start, "choose_folder");
    }

    pub(super) fn folder_button_with(&self, ui: &mut egui::Ui, tag: &str, start: &str, key: &str) {
        let busy = self.picking.load(Ordering::SeqCst);
        if ui.add_enabled(!busy, button(self.t(key), Tone::Neutral, CONTROL_SM)).clicked() {
            pick_folder(self.folder_pick.clone(), self.picking.clone(), tag, start, ui.ctx().clone());
        }
    }

    /// The folder the dialog returned goes where it was asked for.
    pub(super) fn apply_folder_pick(&mut self) {
        let Some((tag, p)) = self.folder_pick.lock().unwrap().take() else { return };
        let mut path = p.to_string_lossy().to_string();
        if path.len() > 3 {
            path = path.trim_end_matches(['\\', '/']).to_string();
        }
        match tag.as_str() {
            "wl_root" => self.wl_root = path,
            "root" => self.draft.root = path,
            "doc_root" => self.draft.doc_root = path,
            "nn_dir" => self.nn_dir = path,
            "imp" => match crate::importer::find_in(Path::new(&self.s.root), &p) {
                Some(f) => {
                    if !self.imp_found.iter().any(|x| x.root == f.root) {
                        self.imp_found.push(f);
                    }
                }
                None => self.shared.say(format!("{}: {}", p.display(), self.t("import_none_here"))),
            },
            _ => {}
        }
    }

    /// "site", "sites" (and the third form Polish, Russian and Ukrainian need) for a count.
    fn sites_word(&self, n: usize) -> &'static str {
        let code = self.s.language.code();
        let slavic = matches!(code, "pl" | "ru" | "uk");
        let (m10, m100) = (n % 10, n % 100);
        let key = if n == 1 || (slavic && code != "pl" && m10 == 1 && m100 != 11) {
            "sites_count_one"
        } else if slavic && !((2..=4).contains(&m10) && !(12..=14).contains(&m100)) {
            "sites_count_many"
        } else {
            "sites_count"
        };
        self.t(key)
    }

    fn side_btn<'a>(&self, ui: &egui::Ui, text: &str) -> egui::Button<'a> {
        button(text, Tone::Neutral, CONTROL).min_size(vec2(ui.available_width(), CONTROL))
    }

    fn side_button(&self, ui: &mut egui::Ui, key: &str) -> bool {
        let b = self.side_btn(ui, self.t(key));
        ui.add(b).clicked()
    }

    /// The tool buttons on the right, like a classic control panel.
    pub(super) fn sidebar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("tools")
            .exact_size(196.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(bg()).inner_margin(Margin::same(12)).stroke(Stroke::new(1.0, line())))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                let running = self.any_running();
                let label = if running { self.t("stop_all") } else { self.t("start_all") };
                let big = button(label, if running { Tone::Danger } else { Tone::Primary }, CONTROL_LG).min_size(vec2(ui.available_width(), CONTROL_LG));
                if ui.add(big).clicked() {
                    if running { self.stop_all() } else { self.start_all() }
                }
                ui.add_space(4.0);
                // Views: Modules / Sites / Ports (the current one is highlighted).
                for (i, key) in [(0u8, "modules"), (2u8, "sites"), (1u8, "ports")] {
                    let on = self.tab == i;
                    let b = button(self.t(key), if on { Tone::Nav } else { Tone::Neutral }, CONTROL).min_size(vec2(ui.available_width(), CONTROL));
                    if toggle_named(ui.add(b), self.t(key), on).clicked() {
                        self.go_tab(i);
                    }
                }
                // The views above, the actions below.
                ui.add_space(2.0);
                ui.separator();
                ui.add_space(2.0);
                if self.side_button(ui, "updates") {
                    self.show_updates = true;
                    self.check_updates();
                }
                if self.side_button(ui, "terminal") {
                    self.terminal();
                }
                if self.side_button(ui, "root") {
                    open(&self.s.doc_root);
                }
                ui.add_space(4.0);
                egui::containers::menu::MenuButton::from_button(self.side_btn(ui, &format!("{} >", self.t("more")))).ui(ui, |ui| {
                    ui.set_min_width(260.0);
                    // Databases.
                    if ui.button(self.t("create_db")).clicked() {
                        self.db_name.clear();
                        self.db_err = None;
                        self.db_target = "mysql".into();
                        self.show_db = true;
                        ui.close();
                    }
                    if ui.button(self.t("db_tools")).clicked() {
                        self.open_db_tools("mysql");
                        ui.close();
                    }
                    if ui.button(self.t("import_title")).clicked() {
                        self.open_import();
                        ui.close();
                    }
                    if ui.button(self.t("home_open")).clicked() {
                        open(&crate::home::url(&self.s));
                        ui.close();
                    }
                    ui.separator();
                    // Tools.
                    if ui.button(self.t("new_server")).clicked() {
                        self.open_new();
                        ui.close();
                    }
                    if ui.button(self.t("health")).clicked() {
                        self.run_health();
                        ui.close();
                    }
                    if ui.button(self.t("hosts_file")).clicked() {
                        if let Some(cmd) = platform::edit_hosts() {
                            self.shared.say(format!("{} {cmd}", self.t("log_hosts_run")));
                        }
                        ui.close();
                    }
                    if ui.button(self.t("open_log")).clicked() {
                        open(&Path::new(&self.s.root).join("tmp").to_string_lossy());
                        ui.close();
                    }
                    ui.separator();
                    // Ninho itself.
                    if ui.button(self.t("check_update")).clicked() {
                        let ctx = ui.ctx().clone();
                        *self.upd_msg.lock().unwrap() = Some(self.t("update_checking").to_string());
                        self.check_update(&ctx, true);
                        ui.close();
                    }
                });
                ui.add_space(4.0);
                if self.side_button(ui, "preferences") {
                    self.open_prefs();
                }
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    if self.side_button(ui, "exit") {
                        self.quitting = true;
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    let n = sites::list(&self.s).len();
                    ui.label(RichText::new(format!("{n} {} · {}", self.sites_word(n), self.s.doc_root)).size(12.0).color(muted()));
                });
            });
    }


    pub(super) fn center(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(surface()).inner_margin(Margin::symmetric(16, 12)))
            .show(ui, |ui| {
                if self.tab == 1 {
                    ui.label(RichText::new(self.t("ports")).size(16.0).strong().color(fg()));
                    ui.add_space(4.0);
                    self.ports_view(ui);
                    return;
                }
                if self.tab == 2 {
                    self.sites_view(ui);
                    return;
                }
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.t("modules")).size(16.0).strong().color(fg()));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.link(RichText::new(format!("+ {}", self.t("new_server"))).size(12.5).color(brand())).clicked() {
                            self.open_new();
                        }
                        let hidden = self.s.services.iter().filter(|c| !c.enabled).count();
                        if hidden > 0 && ui.link(RichText::new(format!("+ {hidden} {}", self.t("hidden_modules"))).size(12.0).color(muted())).clicked() {
                            self.open_prefs();
                            self.prefs_tab = 1;
                        }
                    });
                });
                ui.add_space(6.0);
                self.modules_table(ui);
                ui.add_space(8.0);
                self.foreign_hints(ui);
                self.tools_line(ui);
            });
    }

}
