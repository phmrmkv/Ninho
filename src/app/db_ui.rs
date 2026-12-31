//! Database management windows: Create database and Databases (backups, snapshots, restore and SQL import).

use super::*;

pub type DbListSlot = Arc<std::sync::Mutex<Option<Result<Vec<String>, String>>>>;

/// State of the Databases window (work runs on threads; results land in the shared slots).
#[derive(Default)]
pub(super) struct DbWin {
    pub open: bool,
    pub target: String,
    pub password: String,
    pub list: DbListSlot,
    pub busy: Arc<std::sync::Mutex<String>>,
    pub import_db: String,
    pub confirm: Option<(PathBuf, String)>,
    /// Search text (shown with more than 10 databases) and how many backups the list shows (0 = the first 10).
    pub search: String,
    pub snap_shown: usize,
}


impl NinhoApp {
    fn create_db(&mut self) {
        let name = self.db_name.trim().to_string();
        if !name_ok(&name) {
            self.db_err = Some(self.t("bad_name").into());
            return;
        }
        let target = self.db_target.clone();
        if self.shared.state(&target) != State::Running {
            self.db_err = Some(format!("{} {}", self.t("start_first"), self.s.svc(&target).title()));
            return;
        }
        match services::mysql_exec(&self.s, &target, &format!("CREATE DATABASE `{name}`"), &self.db_pw) {
            Ok(()) => {
                self.shared.say(format!("{name}: {} ({})", self.t("log_db_created"), self.s.svc(&target).title()));
                self.show_db = false;
            }
            Err(e) => self.db_err = Some(format!("{name}: {} {e}", self.t("log_db_create_failed"))),
        }
    }


    pub(super) fn open_db_tools(&mut self, id: &str) {
        self.db.open = true;
        self.db.target = id.to_string();
        self.db.confirm = None;
        self.db.search.clear();
        self.db.snap_shown = 10;
        self.load_dbs();
    }

    fn load_dbs(&self) {
        let (s, id, pw, slot) = (self.s.clone(), self.db.target.clone(), self.db.password.clone(), self.db.list.clone());
        *slot.lock().unwrap() = None;
        std::thread::spawn(move || {
            let r = dbtools::databases(&s, &id, &pw);
            *slot.lock().unwrap() = Some(r);
        });
    }

    /// Run a database job on a thread, showing it as busy and writing the outcome to the activity list.
    fn db_job(&self, what: String, job: impl FnOnce() -> Result<String, String> + Send + 'static) {
        let (shared, busy) = (self.shared.clone(), self.db.busy.clone());
        *busy.lock().unwrap() = what.clone();
        std::thread::spawn(move || {
            match job() {
                Ok(m) => shared.say(m),
                Err(e) => shared.say(format!("{what}: {e}")),
            }
            busy.lock().unwrap().clear();
        });
    }

    /// Databases of one MySQL server: backup (snapshot), restore and import .sql files.
    pub(super) fn db_tools_window(&mut self, ctx: &egui::Context) {
        let mut shown_win = self.db.open;
        let id = self.db.target.clone();
        let running = self.shared.state(&id) == State::Running;
        let busy = self.db.busy.lock().unwrap().clone();
        // Lists are as tall as whole rows (a button row plus the gap), so no row is ever cut in half.
        let rows_h = |n: usize| n as f32 * CONTROL_SM + (n.saturating_sub(1)) as f32 * 8.0;
        egui::Window::new(self.t("db_tools"))
            .open(&mut shown_win)
            .collapsible(false)
            .resizable(true)
            .default_size(vec2(640.0, 520.0))
            .pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let mysqls: Vec<(String, String)> = self.s.services.iter().filter(|c| c.key == "mysql").map(|c| (c.id.clone(), format!("{} ({})", c.title(), c.port))).collect();
                    let shown = mysqls.iter().find(|(i, _)| *i == id).map(|(_, t)| t.clone()).unwrap_or_default();
                    let mut pick = None;
                    egui::ComboBox::from_id_salt("dbsrv").selected_text(shown).show_ui(ui, |ui| {
                        for (i, t) in &mysqls {
                            if ui.selectable_label(*i == id, t).clicked() {
                                pick = Some(i.clone());
                            }
                        }
                    });
                    ui.label(self.t("db_password"));
                    let hint = self.t("db_password_empty");
                    ui.add_sized([190.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.db.password).password(true).hint_text(hint));
                    if ui.add(button(self.t("refresh"), Tone::Neutral, CONTROL_SM)).clicked() {
                        self.load_dbs();
                    }
                    if let Some(i) = pick {
                        self.db.target = i;
                        self.load_dbs();
                    }
                });
                if !running {
                    ui.colored_label(bad(), format!("{} {}", self.t("start_first"), self.s.svc(&id).title()));
                }
                if !busy.is_empty() {
                    ui.label(RichText::new(format!("{} {busy}", self.t("working"))).color(amber()));
                }
                ui.separator();
                let list = self.db.list.lock().unwrap().clone();
                let total = match &list {
                    Some(Ok(d)) => d.len(),
                    _ => 0,
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.t("databases")).strong().color(fg()));
                    // More than 10 databases: a search field.
                    if total > 10 {
                        let hint = self.t("filter");
                        ui.add_sized([200.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.db.search).hint_text(hint));
                    }
                });
                let query = if total > 10 { self.db.search.trim().to_lowercase() } else { String::new() };
                let vis = if total > 4 { egui::scroll_area::ScrollBarVisibility::AlwaysVisible } else { egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded };
                egui::ScrollArea::vertical().id_salt("dblist").max_height(rows_h(4)).scroll_bar_visibility(vis).show(ui, |ui| match list {
                    None => {
                        ui.label(RichText::new(self.t("checking")).color(muted()));
                    }
                    Some(Err(e)) => {
                        ui.colored_label(bad(), e);
                    }
                    Some(Ok(dbs)) => {
                        if dbs.is_empty() {
                            ui.label(RichText::new(self.t("no_databases")).color(muted()));
                        }
                        for db in dbs.iter().filter(|d| query.is_empty() || d.to_lowercase().contains(&query)) {
                            ui.horizontal(|ui| {
                                ui.set_min_height(CONTROL_SM);
                                ui.label(RichText::new(db).monospace().color(fg()));
                                if ui.add_enabled(busy.is_empty() && running, button(self.t("backup"), Tone::Neutral, CONTROL_SM)).clicked() {
                                    let (s, id2, pw, db2) = (self.s.clone(), id.clone(), self.db.password.clone(), db.clone());
                                    let word = self.t("backup");
                                    self.db_job(format!("{word} {db}"), move || dbtools::backup(&s, &id2, &db2, &pw).map(|f| format!("{word} {db2}: {}", f.display())));
                                }
                            });
                        }
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(self.t("snapshots")).strong().color(fg()));
                    if ui.add(button(self.t("explore"), Tone::Neutral, CONTROL_SM)).clicked() {
                        let dir = Path::new(&self.s.root).join("backups").join(&id);
                        let _ = std::fs::create_dir_all(&dir);
                        open(&dir.to_string_lossy());
                    }
                });
                let snaps = dbtools::snapshots(&self.s, &id);
                let shown_n = self.db.snap_shown.max(10);
                let vis = if snaps.len() > 4 { egui::scroll_area::ScrollBarVisibility::AlwaysVisible } else { egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded };
                egui::ScrollArea::vertical().id_salt("snaps").max_height(rows_h(4)).scroll_bar_visibility(vis).show(ui, |ui| {
                    if snaps.is_empty() {
                        ui.label(RichText::new(self.t("no_snapshots")).color(muted()));
                    }
                    for sn in snaps.iter().take(shown_n) {
                        ui.horizontal(|ui| {
                            ui.set_min_height(CONTROL_SM);
                            ui.label(RichText::new(format!("{}  ·  {}  ·  {:.1} MB", sn.database, sn.when, sn.bytes as f64 / 1_048_576.0)).monospace().size(12.0).color(fg()));
                            if ui.add_enabled(busy.is_empty() && running, button(self.t("restore"), Tone::Neutral, CONTROL_SM)).clicked() {
                                self.db.confirm = Some((sn.file.clone(), sn.database.clone()));
                            }
                        });
                    }
                    if snaps.len() > shown_n && ui.add(button(self.t("show_more"), Tone::Neutral, CONTROL_SM)).clicked() {
                        self.db.snap_shown = shown_n + 10;
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(self.t("import_into"));
                    let hint = self.t("db_name");
                    ui.add_sized([160.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.db.import_db).hint_text(hint));
                    let name_good = name_ok(self.db.import_db.trim());
                    let can = busy.is_empty() && running && name_good;
                    let why = if !name_good { self.t("import_need_db").to_string() } else if !running { format!("{} {}", self.t("start_first"), self.s.svc(&id).title()) } else { String::new() };
                    let b = ui.add_enabled(can, button(self.t("import_sql"), Tone::Neutral, CONTROL_SM));
                    let b = if why.is_empty() { b } else { b.on_disabled_hover_text(why) };
                    if b.clicked()
                        && let Some(file) = pick_sql_file()
                    {
                        let (s, id2, pw, db2) = (self.s.clone(), id.clone(), self.db.password.clone(), self.db.import_db.trim().to_string());
                        let word = self.t("log_import");
                        self.db_job(format!("{word} {db2}"), move || dbtools::import(&s, &id2, &file, &db2, &pw).map(|_| format!("{word} {db2}: {}", file.display())));
                    }
                });
            });
        // Restoring replaces the tables of that database: ask first.
        if let Some((file, db)) = self.db.confirm.clone() {
            let mut keep = true;
            egui::Window::new(self.t("restore")).collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(ctx, |ui| {
                ui.label(format!("{} {db} {} {}?", self.t("restore_q1"), self.t("restore_q2"), file.file_name().unwrap_or_default().to_string_lossy()));
                ui.label(RichText::new(self.t("restore_warn")).size(12.0).color(muted()));
                ui.horizontal(|ui| {
                    if ui.add(button(self.t("restore"), Tone::Danger, CONTROL)).clicked() {
                        let (s, id2, pw) = (self.s.clone(), id.clone(), self.db.password.clone());
                        let (f2, db2) = (file.clone(), db.clone());
                        let (word, ok) = (self.t("restore"), self.t("log_done"));
                        self.db_job(format!("{word} {db}"), move || dbtools::restore(&s, &id2, &f2, &db2, &pw).map(|_| format!("{word} {db2}: {ok}")));
                        keep = false;
                    }
                    if ui.add(button(self.t("cancel"), Tone::Neutral, CONTROL)).clicked() {
                        keep = false;
                    }
                });
            });
            if !keep {
                self.db.confirm = None;
            }
        }
        self.db.open = shown_win;
    }


    pub(super) fn db_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_db;
        let mut go = false;
        let mut cancel = false;
        let mysqls: Vec<(String, String)> = self.s.services.iter().filter(|c| c.key == "mysql").map(|c| (c.id.clone(), format!("{} ({} {})", c.title(), self.t("port"), c.port))).collect();
        egui::Window::new(self.t("create_db"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center())
            .show(ctx, |ui| {
                egui::Grid::new("db").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                    if mysqls.len() > 1 {
                        ui.label(self.t("which_mysql"));
                        let shown = mysqls.iter().find(|(id, _)| *id == self.db_target).map(|(_, t)| t.clone()).unwrap_or_default();
                        egui::ComboBox::from_id_salt("dbt").selected_text(shown).show_ui(ui, |ui| {
                            for (id, t) in &mysqls {
                                ui.selectable_value(&mut self.db_target, id.clone(), t);
                            }
                        });
                        ui.end_row();
                    }
                    ui.label(self.t("db_name"));
                    ui.add_sized([220.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.db_name));
                    ui.end_row();
                    ui.label(self.t("db_password"));
                    let hint = self.t("db_password_empty");
                    ui.add_sized([220.0, CONTROL_SM], egui::TextEdit::singleline(&mut self.db_pw).password(true).hint_text(hint));
                    ui.end_row();
                });
                ui.label(RichText::new(self.t("db_password_hint")).size(12.0).color(muted()));
                if let Some(e) = &self.db_err {
                    ui.colored_label(bad(), e);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(button(self.t("create_db_go"), Tone::Primary, CONTROL)).clicked() {
                        go = true;
                    }
                    if ui.add(button(self.t("cancel"), Tone::Neutral, CONTROL)).clicked() {
                        cancel = true;
                    }
                });
            });
        self.show_db = open && !cancel;
        if go {
            self.create_db();
        }
    }

}
