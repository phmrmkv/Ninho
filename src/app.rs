use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Margin, RichText, Sense, Stroke, vec2,
};

use crate::i18n::{Lang, tr};
use crate::certs;
use crate::dbtools;
use crate::docker;
use crate::xdebug;
use crate::health;
use crate::icons;
use crate::install;
use crate::nodever;
use crate::phpini;
use crate::qr;
use crate::ports;
use crate::services::{self, SERVICES, Shared, State};
use crate::settings::{self, ServiceCfg, Settings, hostname_format_check, name_ok, port_ok};
use crate::share;
use crate::sites;
use crate::templates;
use crate::platform;
use crate::tray;

mod chrome;
mod db_ui;
mod dialogs_ui;
mod docker_ui;
mod downloads_ui;
mod logs_ui;
mod modules_tab;
mod ports_tab;
mod prefs_ui;
mod projui;
mod pwui;
mod sites_tab;
mod theme;
mod welcome_ui;

use db_ui::DbWin;
use logs_ui::LogWin;
pub(in crate::app) use theme::*;


type NodeListSlot = Arc<std::sync::Mutex<Option<Result<Vec<(String, String, bool)>, String>>>>;
type ImportPendingSlot = Arc<std::sync::Mutex<Option<(PathBuf, Vec<String>, Vec<String>)>>>;

pub struct Shot {
    pub path: PathBuf,
    pub requested: bool,
    pub done: Arc<AtomicBool>,
}

pub struct NinhoApp {
    s: Settings,
    shared: Arc<Shared>,
    shot: Option<Shot>,
    frames: u32,
    /// 0 = servers, 1 = ports
    tab: u8,
    show_prefs: bool,
    prefs_tab: u8,
    draft: Settings,
    port_text: Vec<String>,
    prefs_err: Option<String>,
    show_project: bool,
    np_name: String,
    np_kind: usize,
    /// Templates shown in "Create project" (read when the window opens) and the URL a ZIP / git template needs.
    np_list: Vec<templates::Template>,
    np_source: String,
    np_db: bool,
    np_err: Option<String>,
    /// "Change root password" window and the project files of the sites.
    pw: crate::mysqlpw::PwWin,
    proj: crate::project::Tracker,
    show_db: bool,
    db_target: String,
    db_name: String,
    db_pw: String,
    db_err: Option<String>,
    show_new: bool,
    nn_kind: String,
    nn_label: String,
    nn_port: String,
    nn_dir: String,
    nn_err: Option<String>,
    confirm_kill: Option<ports::Listener>,
    /// Ports tab: the Docker container the person is about to stop.
    confirm_docker: Option<docker::Container>,
    /// Ports tab: run and manage services from Docker images.
    docker_ui: docker_ui::DockerPanelState,
    port_test: String,
    only_local: bool,
    show_updates: bool,
    logo: Option<egui::TextureHandle>,
    db: DbWin,
    /// Public links of shared sites (folder → running tunnel).
    tunnels: std::collections::HashMap<String, share::Tunnel>,
    share_busy: Arc<AtomicBool>,
    log_win: LogWin,
    /// Visuals already built for the current theme.
    styled: bool,
    /// "Install another Node.js version" window: the list from nodejs.org, filled on a thread.
    node_win: bool,
    /// "Check my environment": findings filled on a thread.
    health_win: bool,
    health: Arc<std::sync::Mutex<Option<Vec<health::Finding>>>>,
    node_list: NodeListSlot,
    tray: Option<tray::Tray>,
    /// Language the tray menu is written in (renamed when the language changes).
    tray_lang: Option<Lang>,
    /// Language whose fonts are loaded.
    fonts_for: Option<Lang>,
    /// Another Ninho was opened: show this window.
    show_req: Arc<AtomicBool>,
    /// A newer Ninho on GitHub (checked once on open), the update window and its download progress in bytes.
    update: Arc<std::sync::Mutex<Option<crate::selfupdate::Release>>>,
    update_win: bool,
    update_bytes: Arc<std::sync::atomic::AtomicU64>,
    update_state: Arc<std::sync::Mutex<String>>,
    /// Import from XAMPP, WampServer or Laragon: what was found, the MySQL root password when one is asked, busy flag.
    imp_win: bool,
    imp_found: Vec<crate::importer::Found>,
    imp_pass: String,
    imp_need_pass: Arc<AtomicBool>,
    imp_busy: Arc<AtomicBool>,
    /// A dump waiting for "load anyway": its file, its databases and the ones Ninho already has (would be replaced).
    imp_pending: ImportPendingSlot,
    /// The update is in place: restart into this exe once the servers are stopped.
    restart_to: Arc<std::sync::Mutex<Option<PathBuf>>>,
    /// Answer of "Check for a new Ninho" shown in a small window (None = closed), and "open the update window".
    upd_msg: Arc<std::sync::Mutex<Option<String>>>,
    upd_open: Arc<AtomicBool>,
    /// When each window, menu or list appeared (for the pop-in animation); `pops_ready` skips the very first frame.
    pops: std::collections::HashMap<egui::LayerId, std::time::Instant>,
    pops_ready: bool,
    /// First start: the welcome window (folder, language, what to download).
    welcome: bool,
    /// True while the user moves with Tab / arrows (the focus ring shows); a click turns it off.
    kbd_nav: bool,
    /// Open windows, the last one opened on top: Escape closes it.
    win_stack: Vec<u8>,
    wl_root: String,
    wl_pick: Vec<(&'static str, bool)>,
    /// "Quit" from the menu or the tray: really close instead of hiding in the tray.
    quitting: bool,
    hidden_note: bool,
    /// Folder chosen in Windows' folder dialog (which field asked, the folder), and whether a dialog is open.
    folder_pick: Arc<std::sync::Mutex<Option<(String, PathBuf)>>>,
    picking: Arc<AtomicBool>,
    /// Ports tab: the filter text, and the port last tested (Some(None) = what was typed is not a port).
    port_filter: String,
    port_tested: Option<Option<u16>>,
}


/// First free port from `from` upwards that no server here uses either.
fn free_port(s: &Settings, from: u16) -> u16 {
    (from..=65535).find(|p| !s.services.iter().any(|c| c.port == *p) && !services::port_open(*p)).unwrap_or(from)
}


impl NinhoApp {
    pub fn new(cc: &eframe::CreationContext<'_>, shot: Option<PathBuf>) -> Self {
        style(&cc.egui_ctx);
        let mut s = Settings::load();
        // NINHO_LANG=ja (any code) shows another language without saving it (used by the screenshot check).
        if let Ok(code) = std::env::var("NINHO_LANG") {
            s.language = Lang::from_code(&code);
        }
        let shared = Shared::new();
        sync_ports(&shared, &s);
        // First look right away, then keep watching in the background.
        shared.refresh();
        services::spawn_watcher(shared.clone(), cc.egui_ctx.clone());
        shared.say(tr(s.language, "welcome"));
        let app = NinhoApp {
            draft: s.clone(),
            port_text: Vec::new(),
            s,
            shared,
            shot: shot.map(|path| Shot { path, requested: false, done: Arc::new(AtomicBool::new(false)) }),
            frames: 0,
            // NINHO_TAB=ports opens on the Ports tab (used by the screenshot check).
            tab: match std::env::var("NINHO_TAB").as_deref() { Ok("ports") => 1, Ok("sites") => 2, _ => 0 },
            show_prefs: false,
            prefs_tab: 0,
            prefs_err: None,
            show_project: false,
            np_name: String::new(),
            np_kind: 0,
            np_list: Vec::new(),
            np_source: String::new(),
            np_db: true,
            np_err: None,
            show_db: false,
            db_target: "mysql".into(),
            db_name: String::new(),
            db_pw: String::new(),
            db_err: None,
            show_new: false,
            nn_kind: "mysql".into(),
            nn_label: String::new(),
            nn_port: String::new(),
            nn_dir: String::new(),
            nn_err: None,
            confirm_kill: None,
            confirm_docker: None,
            docker_ui: docker_ui::DockerPanelState::new(),
            port_test: String::new(),
            only_local: false,
            show_updates: false,
            logo: load_logo(&cc.egui_ctx),
            db: DbWin::default(),
            pw: Default::default(),
            proj: Default::default(),
            tunnels: std::collections::HashMap::new(),
            share_busy: Arc::new(AtomicBool::new(false)),
            log_win: LogWin::default(),
            styled: false,
            node_win: false,
            health_win: false,
            health: Arc::new(std::sync::Mutex::new(None)),
            node_list: Arc::new(std::sync::Mutex::new(None)),
            tray: None,
            tray_lang: None,
            fonts_for: None,
            show_req: Arc::new(AtomicBool::new(false)),
            update: Arc::new(std::sync::Mutex::new(None)),
            update_win: false,
            update_bytes: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            update_state: Arc::new(std::sync::Mutex::new(String::new())),
            imp_win: false,
            imp_found: Vec::new(),
            imp_pass: String::new(),
            imp_need_pass: Arc::new(AtomicBool::new(false)),
            imp_busy: Arc::new(AtomicBool::new(false)),
            imp_pending: Arc::new(std::sync::Mutex::new(None)),
            restart_to: Arc::new(std::sync::Mutex::new(None)),
            upd_msg: Arc::new(std::sync::Mutex::new(None)),
            upd_open: Arc::new(AtomicBool::new(false)),
            pops: std::collections::HashMap::new(),
            pops_ready: false,
            welcome: false,
            kbd_nav: false,
            win_stack: Vec::new(),
            wl_root: String::new(),
            wl_pick: vec![("apache", true), ("php", true), ("mysql", true), ("nodejs", false), ("mailpit", false)],
            quitting: false,
            hidden_note: false,
            folder_pick: Arc::new(std::sync::Mutex::new(None)),
            picking: Arc::new(AtomicBool::new(false)),
            port_filter: String::new(),
            port_tested: None,
        };
        // NINHO_TAB=updates opens the "Download and update" window (used by the screenshot check).
        let mut app = app;
        // NINHO_TAB=log:<id> opens that module's log viewer (used by the screenshot check).
        if let Some(id) = std::env::var("NINHO_TAB").ok().and_then(|t| t.strip_prefix("log:").map(String::from))
            && let Some(f) = app.s.services.iter().any(|c| c.id == id).then(|| services::log_file(&app.s, &id)).flatten()
        {
            app.log_win = LogWin { open: true, title: app.s.svc(&id).title(), file: f, ..Default::default() };
        }
        if std::env::var("NINHO_TAB").as_deref() == Ok("project") {
            app.show_project = true;
        }
        // NINHO_TAB=prefs | prefs-services | db | dbtools | new | node | import opens that window (screenshot check).
        match std::env::var("NINHO_TAB").as_deref() {
            Ok("prefs") => app.open_prefs(),
            Ok("prefs-services") => {
                app.open_prefs();
                app.prefs_tab = 1;
            }
            Ok("db") => app.show_db = true,
            Ok("dbtools") => app.open_db_tools("mysql"),
            Ok("pw") => app.open_pw("mysql"),
            Ok("new") => app.open_new(),
            Ok("node") => app.open_node_win(),
            Ok("import") => app.open_import(),
            _ => {}
        }
        if std::env::var("NINHO_TAB").as_deref() == Ok("health") {
            app.run_health();
        }
        if std::env::var("NINHO_TAB").as_deref() == Ok("updates") {
            app.show_updates = true;
            app.check_updates();
        }
        if app.shot.is_none() {
            crate::single::listen(app.show_req.clone(), cc.egui_ctx.clone());
            if let Ok(ids) = std::env::var("NINHO_START_AFTER_UPDATE") {
                // SAFETY: still single-threaded here; the variable must not leak into servers started later.
                unsafe { std::env::remove_var("NINHO_START_AFTER_UPDATE") };
                for id in ids.split(',').filter(|i| !i.is_empty()) {
                    if app.s.services.iter().any(|c| c.id == id) {
                        services::start(&app.shared, &app.s, id);
                    }
                }
            }
            if app.s.check_updates {
                app.check_update(&cc.egui_ctx, false);
            }
            // Very first start: welcome window (it saves the settings, so it shows once).
            if !Settings::exists() {
                app.welcome = true;
                app.wl_root = app.s.root.clone();
                app.imp_found = crate::importer::find(Path::new(&app.s.root));
            }
        }
        if std::env::var("NINHO_TAB").as_deref() == Ok("welcome") {
            app.welcome = true;
            app.wl_root = app.s.root.clone();
        }
        if app.shot.is_none() {
            let texts = [app.t("tray_show"), app.t("start_all"), app.t("stop_all"), app.t("exit")];
            app.tray = tray::Tray::new(&cc.egui_ctx, texts);
            app.tray_lang = Some(app.s.language);
            if app.s.start_hidden && app.tray.is_some() {
                cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }
        if app.shot.is_none() && app.s.start_all_on_launch {
            app.start_all();
        }
        app
    }

    fn t(&self, key: &str) -> &'static str {
        tr(self.s.language, key)
    }

    fn enabled_ids(&self) -> Vec<String> {
        self.s.services.iter().filter(|c| c.enabled).map(|c| c.id.clone()).collect()
    }

    fn any_running(&self) -> bool {
        self.enabled_ids().iter().any(|k| self.shared.state(k) == State::Running)
    }

    fn start_all(&self) {
        let (shared, s, ids) = (self.shared.clone(), self.s.clone(), self.enabled_ids());
        std::thread::spawn(move || {
            for id in ids {
                if services::version_dir(&s, &id).is_some() {
                    services::start(&shared, &s, &id);
                }
            }
        });
    }

    fn stop_all(&self) {
        let (shared, s, ids) = (self.shared.clone(), self.s.clone(), self.enabled_ids());
        std::thread::spawn(move || {
            for id in ids {
                if shared.state(&id) == State::Running {
                    services::stop(&shared, &s, &id);
                }
            }
        });
    }

    fn toggle(&self, id: String) {
        let (shared, s) = (self.shared.clone(), self.s.clone());
        let running = shared.state(&id) == State::Running;
        std::thread::spawn(move || {
            if running { services::stop(&shared, &s, &id) } else { services::start(&shared, &s, &id) }
        });
    }

    /// "Install" on a server row: the newest stable version of its kind, or the download page.
    fn install(&self, id: &str) {
        let key = self.s.svc(id).key.clone();
        if let Some(p) = install::page(&key) {
            self.shared.say(format!("{}: {} {p}", self.s.svc(id).title(), self.t("download_page")));
            open(p);
            return;
        }
        self.install_tool(&key, id);
    }

    fn install_tool(&self, tool: &str, row: &str) {
        self.shared.installing.lock().unwrap().insert(row.into(), "…".into());
        let (shared, s, tool, row) = (self.shared.clone(), self.s.clone(), tool.to_string(), row.to_string());
        std::thread::spawn(move || install::install(shared, s, tool, row));
    }

    /// Ask every official site for its newest stable version (in the background).
    fn check_updates(&self) {
        let lang = self.s.language;
        for (tool, _, _) in install::TOOLS {
            let (shared, tool) = (self.shared.clone(), tool.to_string());
            shared.latest.lock().unwrap().remove(&tool);
            std::thread::spawn(move || {
                let r = install::latest(lang, &tool).map(|l| l.version);
                shared.latest.lock().unwrap().insert(tool, r);
            });
        }
    }

    fn reload(&self) {
        let (shared, s) = (self.shared.clone(), self.s.clone());
        std::thread::spawn(move || {
            sites::refresh(&shared, &s, true);
            if shared.state("apache") == State::Running {
                services::stop(&shared, &s, "apache");
                services::start(&shared, &s, "apache");
                shared.say(format!("Apache: {}", tr(s.language, "log_apache_reloaded")));
            }
        });
    }

    fn terminal(&self) {
        let cmder = Path::new(&self.s.root).join("bin").join("cmder").join("Cmder.exe");
        if cfg!(windows) && cmder.is_file() {
            let _ = std::process::Command::new(cmder).args(["/START", &self.s.doc_root]).spawn();
        } else {
            platform::terminal(&self.s.doc_root, &services::tool_path(&self.s));
        }
    }

    fn save(&mut self) {
        sync_ports(&self.shared, &self.s);
        if let Err(e) = self.s.save() {
            self.shared.say(format!("{} {e}", self.t("log_prefs_save_failed")));
        }
        let shared = self.shared.clone();
        std::thread::spawn(move || shared.refresh());
    }


    /// Tray: clicks from its menu, close-to-tray, and the status dot.
    fn tray_step(&mut self, ctx: &egui::Context) {
        let asks = self.tray.as_ref().map(|t| t.asks()).unwrap_or_default();
        for a in asks {
            match a {
                tray::Ask::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                tray::Ask::StartAll => self.start_all(),
                tray::Ask::StopAll => self.stop_all(),
                tray::Ask::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        if self.tray.is_some() && self.s.close_to_tray && !self.quitting && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            if !self.hidden_note {
                self.shared.say(self.t("tray_note"));
                self.hidden_note = true;
            }
        }
        if self.tray.is_some() && self.tray_lang != Some(self.s.language) {
            let texts = [self.t("tray_show"), self.t("start_all"), self.t("stop_all"), self.t("exit")];
            if let Some(t) = &self.tray {
                t.set_texts(texts);
            }
            self.tray_lang = Some(self.s.language);
        }
        let enabled = self.enabled_ids();
        let on = enabled.iter().filter(|k| self.shared.state(k) == State::Running).count();
        let dot = if on == 0 { tray::Dot::AllOff } else if on == enabled.len() { tray::Dot::AllOn } else { tray::Dot::SomeOn };
        let tip = format!("Ninho · {on} / {} {}", enabled.len(), self.t("modules_on"));
        if let Some(t) = self.tray.as_mut() {
            t.status(dot, tip);
        }
    }


    /// Everything that opens (windows, menus, lists) grows in from 92 % over a fifth of a second; windows also fade in.
    fn pop_step(&mut self, ctx: &egui::Context) {
        let now = std::time::Instant::now();
        let shown: Vec<(egui::LayerId, egui::Rect)> = ctx.memory(|m| {
            m.areas()
                .visible_layer_ids()
                .into_iter()
                .filter(|l| matches!(l.order, egui::Order::Middle | egui::Order::Foreground))
                .filter_map(|l| m.area_rect(l.id).map(|r| (l, r)))
                .collect()
        });
        self.pops.retain(|l, _| shown.iter().any(|(s, _)| s == l));
        let mut moving = false;
        for (l, r) in shown {
            let ready = self.pops_ready;
            let start = *self.pops.entry(l).or_insert_with(|| if ready { now } else { now - std::time::Duration::from_secs(1) });
            let t: f32 = (now - start).as_secs_f32() / 0.2;
            if t < 1.0 {
                let e: f32 = 1.0 - (1.0 - t).powi(3);
                let s = 0.92 + 0.08 * e;
                let c = r.center().to_vec2();
                ctx.transform_layer_shapes(l, egui::emath::TSTransform::from_translation(c * (1.0 - s)) * egui::emath::TSTransform::from_scaling(s));
                moving = true;
            }
        }
        self.pops_ready = true;
        if moving {
            ctx.request_repaint();
        }
    }


    fn screenshot_step(&mut self, ctx: &egui::Context) {
        let Some(shot) = &mut self.shot else { return };
        self.frames += 1;
        ctx.request_repaint();
        if shot.done.load(Ordering::SeqCst) || self.frames > 900 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        // The update window waits for the official sites to answer before the picture.
        let waiting = (self.show_updates && self.shared.latest.lock().unwrap().len() < install::TOOLS.len() || self.health_win && self.health.lock().unwrap().is_none()) && self.frames < 800;
        if self.frames >= 120 && !shot.requested && !waiting {
            shot.requested = true;
            let (path, done) = (shot.path.clone(), shot.done.clone());
            let repaint = ctx.clone();
            ctx.request_screenshot(move |img| {
                let [w, h] = img.size;
                let bytes: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                if let Some(buf) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    if let Err(e) = buf.save(&path) {
                        eprintln!("could not save screenshot: {e}");
                    }
                }
                done.store(true, Ordering::SeqCst);
                repaint.request_repaint();
            });
        }
    }
}

/// Keyboard use: the focus ring, Escape closes the top window, Ctrl+1/2/3 switch views.
impl NinhoApp {
    fn go_tab(&mut self, tab: u8) {
        self.tab = tab;
        let shared = self.shared.clone();
        std::thread::spawn(move || shared.refresh());
    }

    /// Open windows (not the welcome one) as small ids, 0..=14.
    fn open_windows(&self) -> [bool; 15] {
        [
            self.update_win, self.imp_win, self.show_prefs, self.show_project, self.show_db, self.show_new, self.show_updates,
            self.db.open, self.log_win.open, self.node_win, self.health_win, self.confirm_kill.is_some() || self.confirm_docker.is_some(), self.db.confirm.is_some(), self.pw.open, self.docker_ui.has_open_window(),
        ]
    }

    fn close_window(&mut self, id: u8) {
        match id {
            0 => self.update_win = false,
            1 => self.imp_win = false,
            2 => self.show_prefs = false,
            3 => self.show_project = false,
            4 => self.show_db = false,
            5 => self.show_new = false,
            6 => self.show_updates = false,
            7 => self.db.open = false,
            8 => self.log_win.open = false,
            9 => self.node_win = false,
            10 => self.health_win = false,
            11 => {
                self.confirm_kill = None;
                self.confirm_docker = None;
            }
            12 => self.db.confirm = None,
            13 => self.pw.open = false,
            _ => self.docker_ui.close_top_window(),
        }
    }

    fn keyboard_step(&mut self, ctx: &egui::Context) {
        use egui::{Event, Key, Modifiers};
        // Show the ring after Tab / arrows, hide it after a click (mouse users never see it).
        let (nav, clicked, esc) = ctx.input(|i| {
            let nav = i.events.iter().any(|e| matches!(e, Event::Key { key: Key::Tab | Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight, pressed: true, .. }));
            (nav, i.pointer.any_pressed(), i.key_pressed(Key::Escape))
        });
        if clicked {
            self.kbd_nav = false;
        } else if nav {
            self.kbd_nav = true;
        }
        // Windows stack in the order they opened.
        let open = self.open_windows();
        self.win_stack.retain(|w| open[*w as usize]);
        for (i, on) in open.iter().enumerate() {
            if *on && !self.win_stack.contains(&(i as u8)) {
                self.win_stack.push(i as u8);
            }
        }
        // Escape belongs to a text field or an open menu first.
        if esc && !ctx.egui_wants_keyboard_input() && !egui::Popup::is_any_open(ctx)
            && let Some(top) = self.win_stack.pop()
        {
            self.close_window(top);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Num1)) {
            self.go_tab(0);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Num2)) {
            self.go_tab(2);
        } else if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Num3)) {
            self.go_tab(1);
        }
        // The focus ring: 2 px, on top of everything, around the widget that has the keyboard focus.
        if self.kbd_nav
            && let Some(r) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id))
        {
            let col = if dark() { accent() } else { brand() };
            let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("ninho-focus-ring")));
            painter.rect_stroke(r.rect.expand(2.0), CornerRadius::same(RADIUS + 2), Stroke::new(2.0, col), egui::StrokeKind::Outside);
        }
    }
}


impl eframe::App for NinhoApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let t0 = std::time::Instant::now();
        let ctx = ui.ctx().clone();
        // NINHO_THEME=dark|light forces a theme (used by the screenshot check).
        let forced = std::env::var("NINHO_THEME").ok();
        let want_dark = match forced.as_deref().unwrap_or(self.s.theme.as_str()) {
            "dark" => true,
            "light" => false,
            _ => ctx.system_theme() == Some(egui::Theme::Dark),
        };
        // A language with another writing system needs a font from Windows (CJK, Devanagari).
        if self.fonts_for != Some(self.s.language) {
            crate::i18n::install_fonts(&ctx, self.s.language);
            self.fonts_for = Some(self.s.language);
        }
        if want_dark != dark() || !self.styled {
            DARK.store(want_dark, Ordering::Relaxed);
            style(&ctx);
            self.styled = true;
        }
        self.screenshot_step(&ctx);
        self.apply_folder_pick();
        self.tray_step(&ctx);
        if self.show_req.swap(false, Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if self.welcome {
            self.welcome_window(&ctx);
        }
        if self.upd_open.swap(false, Ordering::SeqCst) {
            self.update_win = true;
        }
        if self.update_win {
            self.update_window(&ctx);
        }
        let note = self.upd_msg.lock().unwrap().clone();
        if let Some(text) = note {
            let mut open = true;
            let mut ok = false;
            egui::Window::new(self.t("update_note_title")).id(egui::Id::unique("upd-note")).open(&mut open).collapsible(false).resizable(false).default_width(380.0).pivot(egui::Align2::CENTER_CENTER).default_pos(ctx.content_rect().center()).show(&ctx, |ui| {
                ui.horizontal(|ui| {
                    if text == self.t("update_checking") {
                        ui.spinner();
                    }
                    ui.label(RichText::new(&text).color(fg()));
                });
                ui.add_space(6.0);
                if ui.add(button(self.t("got_it"), Tone::Primary, CONTROL)).clicked() {
                    ok = true;
                }
            });
            if !open || ok {
                *self.upd_msg.lock().unwrap() = None;
            }
        }
        let restart = self.restart_to.lock().unwrap().take();
        if let Some(exe) = restart {
            let running: Vec<String> = self.shared.children.lock().unwrap().keys().filter(|k| self.s.services.iter().any(|c| &c.id == *k)).cloned().collect();
            match crate::selfupdate::restart(&exe, &running) {
                Ok(()) => {
                    // A normal close: on_exit stops the servers; the new copy waits for this one and starts them again.
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(e) => {
                    self.shared.say(format!("{} {e} ({})", self.t("update_failed"), exe.display()));
                    self.update_state.lock().unwrap().clear();
                }
            }
        }
        if self.imp_win {
            self.import_window(&ctx);
        }
        self.header(ui);
        self.sidebar(ui);
        self.log_panel(ui);
        self.center(ui);
        if self.show_prefs {
            self.prefs_window(&ctx);
        }
        if self.show_project {
            self.project_window(&ctx);
        }
        if self.show_db {
            self.db_window(&ctx);
        }
        if self.pw.open || self.pw.busy {
            self.pw_window(&ctx);
        }
        if self.show_new {
            self.new_window(&ctx);
        }
        if self.show_updates {
            self.updates_window(&ctx);
        }
        if self.db.open {
            self.db_tools_window(&ctx);
        }
        if self.log_win.open {
            self.log_window(&ctx);
        }
        if self.node_win {
            self.node_window(&ctx);
        }
        if self.health_win {
            self.health_window(&ctx);
        }
        self.kill_window(&ctx);
        self.docker_window(&ctx);
        docker_ui::draw_docker_windows(&ctx, &mut self.docker_ui, &self.shared, self.s.language);
        self.keyboard_step(&ctx);
        self.pop_step(&ctx);
        // A server that was just downloaded shows up in Modules right away (it was easy to miss it unticked).
        let fresh: Vec<String> = std::mem::take(&mut *self.shared.just_installed.lock().unwrap());
        let mut turned_on = Vec::new();
        for key in fresh {
            if !self.s.services.iter().any(|c| c.key == key && c.enabled)
                && let Some(c) = self.s.services.iter_mut().find(|c| c.key == key)
            {
                c.enabled = true;
                turned_on.push(c.title());
            }
        }
        if !turned_on.is_empty() {
            self.save();
            self.shared.say(format!("{} {}", self.t("now_in_modules"), turned_on.join(", ")));
        }
        // NINHO_PROFILE=1: time of each frame goes to tmp\ninho-profile.log (ms), to find what makes clicks feel slow.
        if std::env::var_os("NINHO_PROFILE").is_some() {
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            if let Ok(mut h) = std::fs::OpenOptions::new().create(true).append(true).open(Path::new(&self.s.root).join("tmp").join("ninho-profile.log")) {
                let _ = std::io::Write::write_all(&mut h, format!("{ms:.1} tab={} prefs={} welcome={} lang={}\n", self.tab, self.show_prefs, self.welcome, self.s.language.code()).as_bytes());
            }
        }
        // Keep the activity list and states fresh.
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Stop what this app started when Ninho closes.
        let started: Vec<String> = self.shared.children.lock().unwrap().keys().cloned().collect();
        for id in started {
            if self.s.services.iter().any(|c| c.id == id) {
                services::stop(&self.shared, &self.s, &id);
            }
        }
        // The Adminer page server and the sites' own PHP servers.
        let extra: Vec<String> = self.shared.children.lock().unwrap().keys().filter(|k| *k == "adminer" || k.starts_with("site:")).cloned().collect();
        for k in extra {
            if let Some(mut ch) = self.shared.children.lock().unwrap().remove(&k) {
                let _ = ch.kill();
            }
        }
    }
}


fn sync_ports(shared: &Shared, s: &Settings) {
    let mut ports = shared.ports.lock().unwrap();
    ports.clear();
    for c in &s.services {
        ports.insert(c.id.clone(), (c.port, services::image(&c.key)));
    }
}

fn open(target: &str) {
    platform::open(target);
}


/// "mysql-8.4.3-winx64" → "8.4.3", "node-v26.13.1-win-x64" → "26.13.1", "php-8.5.12-1-Win32-vs17-x64" → "8.5.12".
fn short_ver(folder: &str) -> String {
    install::short_ver(folder)
}

/// A text with {placeholders} filled in ("{exe}", "{port}"...).
fn fill(text: &str, pairs: &[(&str, &str)]) -> String {
    let mut s = text.to_string();
    for (k, v) in pairs {
        s = s.replace(&format!("{{{k}}}"), v);
    }
    s
}

/// The system's "choose a folder" dialog, on a thread so the window does not freeze. The folder lands in `slot` with
/// the `tag` of the field that asked for it; `busy` is true while the dialog is open.
fn pick_folder(slot: Arc<std::sync::Mutex<Option<(String, PathBuf)>>>, busy: Arc<AtomicBool>, tag: &str, start: &str, ctx: egui::Context) {
    busy.store(true, Ordering::SeqCst);
    let (tag, start) = (tag.to_string(), start.to_string());
    std::thread::spawn(move || {
        if let Some(p) = platform::pick_folder(&start) {
            *slot.lock().unwrap() = Some((tag, PathBuf::from(p)));
        }
        busy.store(false, Ordering::SeqCst);
        ctx.request_repaint();
    });
}

/// A text file (config, log) in the system's text editor (Notepad on Windows).
fn open_text(file: &Path) {
    platform::open_text(file);
}

/// The system's own "open file" dialog for a .sql file (no extra crate needed).
fn pick_sql_file() -> Option<PathBuf> {
    platform::pick_sql_file()
}

/// A web page in the default browser.
fn open_url(url: &str) {
    if url.starts_with("https://") {
        open(url);
    }
}
