//! Self-contained Docker services panel and "Run Docker service" dialog for the Ports tab.
//!
//! Designed to plug into `src/app` with ~5 lines and zero coupling to private `NinhoApp` fields:
//! - `DockerPanelState` holds the background-refreshed Docker availability, container list,
//!   and modal dialog state (`DockerRunDialog` + remove confirmation).
//! - `draw_docker_services_section(...)` renders the Docker services section inside the Ports tab.
//! - `draw_docker_windows(...)` renders the modal "Run Docker service" and "Remove container" windows.
//!
//! All Docker CLI operations (`docker info`, `docker ps -a`, `docker run`, `start`, `stop`, `rm`)
//! execute on background threads so the UI never freezes even when Docker is missing or stopped.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, Align, Color32, CornerRadius, FontId, Layout, Margin, RichText, Stroke, vec2};

use crate::docker::{
    self, Availability, Container, PRESETS, RunSpec, ValidationError, VolumeMount,
};
use crate::i18n::{Lang, tr};
use crate::platform;
use crate::services::Shared;

// ---------- Theme tokens matching Ninho's design system (light / dark) ----------
const CONTROL_SM: f32 = 32.0;
const CONTROL: f32 = 36.0;
const RADIUS: u8 = 8;

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

#[derive(Clone, Copy)]
struct Palette {
    surface: Color32,
    surface2: Color32,
    fg: Color32,
    muted: Color32,
    line: Color32,
    accent: Color32,
    on_accent: Color32,
    ok: Color32,
    ok_soft: Color32,
    amber: Color32,
    bad: Color32,
    bad_fill: Color32,
    on_bad: Color32,
}

fn palette(dark: bool) -> Palette {
    let pick = |l: u32, d: u32| hex(if dark { d } else { l });
    Palette {
        surface: pick(0xffffff, 0x1a2227),
        surface2: pick(0xf3f6f8, 0x232d33),
        fg: pick(0x1c2a33, 0xe6eef1),
        muted: pick(0x4f5f69, 0x9fb0b8),
        line: pick(0xd9e1e6, 0x34424a),
        accent: pick(0x2fb3bd, 0x3cc7d1),
        on_accent: hex(0x062226),
        ok: pick(0x0c7a63, 0x5fdcbf),
        ok_soft: pick(0xd5f3eb, 0x14403a),
        amber: pick(0x8a5a00, 0xf2b544),
        bad: pick(0xb3322a, 0xff9087),
        bad_fill: pick(0xb3322a, 0xff9087),
        on_bad: pick(0xffffff, 0x3a0f0a),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Primary,
    Neutral,
    Danger,
}

fn button<'a>(p: Palette, text: impl Into<String>, tone: Tone, height: f32) -> egui::Button<'a> {
    let (fill, text_col, stroke) = match tone {
        Tone::Primary => (p.accent, p.on_accent, p.accent),
        Tone::Neutral => (p.surface, p.fg, p.line),
        Tone::Danger => (p.bad_fill, p.on_bad, p.bad_fill),
    };
    let size = if height <= CONTROL_SM { 13.0 } else { 14.0 };
    let mut rt = RichText::new(text.into()).size(size).color(text_col);
    if tone != Tone::Neutral {
        rt = rt.strong();
    }
    egui::Button::new(rt)
        .fill(fill)
        .stroke(Stroke::new(1.0, stroke))
        .corner_radius(CornerRadius::same(RADIUS))
        .min_size(vec2(0.0, height))
}

/// Screen reader label for repeated row buttons (AccessKit), matching `app.rs::named`.
fn named(r: egui::Response, label: impl Into<String>) -> egui::Response {
    let label = label.into();
    let on = r.enabled();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, label.clone()));
    r
}

/// Uses `locales/*.json` when the key exists; otherwise falls back cleanly to Portuguese (Brazil) or English.
fn dt(lang: Lang, key: &str, en: &'static str, pt_br: &'static str) -> &'static str {
    let v = tr(lang, key);
    if v != "?" {
        return v;
    }
    if lang.code() == "pt-BR" { pt_br } else { en }
}

fn format_validation_error(lang: Lang, err: &ValidationError) -> String {
    let pt = lang.code() == "pt-BR";
    match err {
        ValidationError::EmptyImage => {
            dt(lang, "docker_err_empty_image", "Enter a Docker image.", "Informe uma imagem Docker.").into()
        }
        ValidationError::InvalidImage(v) => {
            if pt {
                format!("Imagem Docker inválida: {v}")
            } else {
                format!("Invalid Docker image: {v}")
            }
        }
        ValidationError::EmptyContainerName => dt(
            lang,
            "docker_err_empty_name",
            "Enter a container name.",
            "Informe o nome do container.",
        )
        .into(),
        ValidationError::InvalidContainerName(v) => {
            if pt {
                format!("Nome de container inválido '{v}': comece com letra ou número e use apenas letras, números, '.', '_' ou '-'.")
            } else {
                format!("Invalid container name '{v}': start with a letter or digit and use only letters, digits, '.', '_' or '-'.")
            }
        }
        ValidationError::InvalidContainerRef(v) => {
            if pt {
                format!("Container inválido: {v}")
            } else {
                format!("Invalid container ID or name: {v}")
            }
        }
        ValidationError::InvalidPortMapping(v) => {
            if pt {
                format!("Mapeamento de porta inválido '{v}': use host:container (ex.: 5432:5432) ou uma porta.")
            } else {
                format!("Invalid port mapping '{v}': use host:container (e.g. 5432:5432) or a single port.")
            }
        }
        ValidationError::ZeroPort { host, container } => {
            if pt {
                format!("As portas devem ficar entre 1 e 65535 (recebido {host}:{container}).")
            } else {
                format!("Port numbers must be between 1 and 65535 (got {host}:{container}).")
            }
        }
        ValidationError::DuplicateHostPort(port) => {
            if pt {
                format!("A porta {port} do host está repetida.")
            } else {
                format!("Host port {port} is listed more than once.")
            }
        }
        ValidationError::InvalidEnvLine(line) => {
            if pt {
                format!("Variável inválida '{line}': use CHAVE=VALOR.")
            } else {
                format!("Invalid environment line '{line}': use KEY=VALUE.")
            }
        }
        ValidationError::InvalidEnvKey(k) => {
            if pt {
                format!("Nome de variável inválido '{k}': comece com letra ou '_' e use apenas letras, números ou '_'.")
            } else {
                format!("Invalid environment variable name '{k}': start with a letter or '_' and use only letters, digits or '_'.")
            }
        }
        ValidationError::InvalidEnvValue(k) => {
            if pt {
                format!("Valor inválido para '{k}': quebras de linha não são permitidas.")
            } else {
                format!("Invalid value for '{k}': newlines are not allowed.")
            }
        }
        ValidationError::InvalidVolumeHost(p) => {
            if pt {
                format!("Pasta do computador inválida para volume: {p}")
            } else {
                format!("Invalid host folder for volume: {p}")
            }
        }
        ValidationError::InvalidVolumeContainer(p) => {
            if pt {
                format!("Caminho no container inválido '{p}': deve começar com '/'.")
            } else {
                format!("Invalid container volume path '{p}': must start with '/'.")
            }
        }
        ValidationError::InvalidExtraArg(a) => {
            if pt {
                format!("Argumento extra inválido: {a}")
            } else {
                format!("Invalid extra argument: {a}")
            }
        }
    }
}

/// State of the "Run Docker service" modal dialog.
pub struct DockerRunDialog {
    pub open: bool,
    /// `Some(index)` = preset from `docker::PRESETS`; `None` = custom image.
    pub preset_index: Option<usize>,
    pub image: String,
    pub container_name: String,
    pub ports_text: String,
    pub bind_localhost_only: bool,
    pub volume_host: String,
    pub volume_container: String,
    pub env_text: String,
    pub extra_args_text: String,
    pub restart_unless_stopped: bool,
    pub busy: bool,
    pub error: Option<String>,
    /// Result returned by the background `docker run` thread.
    result_slot: Arc<Mutex<Option<Result<String, String>>>>,
    /// Result returned by the background folder picker thread.
    folder_pick: Arc<Mutex<Option<String>>>,
    picking_folder: Arc<AtomicBool>,
}

impl Default for DockerRunDialog {
    fn default() -> Self {
        let mut d = Self {
            open: false,
            preset_index: Some(0),
            image: String::new(),
            container_name: String::new(),
            ports_text: String::new(),
            bind_localhost_only: true,
            volume_host: String::new(),
            volume_container: String::new(),
            env_text: String::new(),
            extra_args_text: String::new(),
            restart_unless_stopped: false,
            busy: false,
            error: None,
            result_slot: Arc::new(Mutex::new(None)),
            folder_pick: Arc::new(Mutex::new(None)),
            picking_folder: Arc::new(AtomicBool::new(false)),
        };
        d.apply_preset(0);
        d
    }
}

impl DockerRunDialog {
    /// Populates all fields from `docker::PRESETS[idx]`.
    pub fn apply_preset(&mut self, idx: usize) {
        let Some(p) = PRESETS.get(idx) else { return };
        let spec = p.to_spec();
        self.preset_index = Some(idx);
        self.image = spec.image;
        self.container_name = spec.container_name;
        self.ports_text = docker::format_port_mappings(&spec.ports);
        self.bind_localhost_only = spec.bind_localhost_only;
        self.volume_host.clear();
        self.volume_container = p.volume_container_path.unwrap_or("").to_string();
        self.env_text = docker::format_env_lines(&spec.env);
        self.extra_args_text = spec.extra_args.join(" ");
        self.restart_unless_stopped = spec.restart_unless_stopped;
        self.error = None;
    }

    /// Switches to custom image mode with clean editable defaults.
    pub fn apply_custom(&mut self) {
        self.preset_index = None;
        self.image.clear();
        self.container_name = docker::CONTAINER_PREFIX.to_string();
        self.ports_text.clear();
        self.bind_localhost_only = true;
        self.volume_host.clear();
        self.volume_container.clear();
        self.env_text.clear();
        self.extra_args_text.clear();
        self.restart_unless_stopped = false;
        self.error = None;
    }

    /// Opens the dialog pre-filled with a preset (or custom if `None`).
    pub fn open_with(&mut self, preset_idx: Option<usize>) {
        match preset_idx {
            Some(i) => self.apply_preset(i),
            None => self.apply_custom(),
        }
        self.error = None;
        self.open = true;
    }

    /// Parses and builds a `RunSpec` from the current form values.
    pub fn to_spec(&self) -> Result<RunSpec, ValidationError> {
        let ports = docker::parse_port_mappings(&self.ports_text)?;
        let env = docker::parse_env_lines(&self.env_text)?;
        let host_trimmed = self.volume_host.trim();
        let cont_trimmed = self.volume_container.trim();
        let volume = if host_trimmed.is_empty() && cont_trimmed.is_empty() {
            None
        } else if host_trimmed.is_empty() {
            // Preset fills a suggested container path; ignore volume until user supplies a host folder.
            None
        } else {
            Some(VolumeMount {
                host_path: host_trimmed.to_string(),
                container_path: cont_trimmed.to_string(),
            })
        };
        let extra_args: Vec<String> = self
            .extra_args_text
            .split_whitespace()
            .map(String::from)
            .collect();
        let spec = RunSpec {
            image: self.image.trim().to_string(),
            container_name: self.container_name.trim().to_string(),
            ports,
            bind_localhost_only: self.bind_localhost_only,
            volume,
            env,
            extra_args,
            restart_unless_stopped: self.restart_unless_stopped,
        };
        // Run full validation via build_run_args so callers get the exact same guarantees.
        docker::build_run_args(&spec)?;
        Ok(spec)
    }
}

struct RefreshSnapshot {
    availability: Availability,
    containers: Vec<Container>,
}

/// Complete self-contained state for Docker services inside the Ports tab.
#[derive(Default)]
pub struct DockerPanelState {
    pub availability: Option<Availability>,
    pub containers: Vec<Container>,
    pub show_all_containers: bool,
    pub run_dialog: DockerRunDialog,
    pub confirm_remove: Option<Container>,
    /// Container ID currently undergoing a start/stop/remove action.
    busy_container: Arc<Mutex<Option<String>>>,
    refreshing: Arc<AtomicBool>,
    refresh_slot: Arc<Mutex<Option<RefreshSnapshot>>>,
    /// Pending notification when a container action completes (triggers a refresh).
    action_done: Arc<AtomicBool>,
    initialized: bool,
}

impl DockerPanelState {
    pub fn new() -> Self {
        Self::default()
    }

    /// True when either the "Run Docker service" or "Remove container" window is open.
    pub fn has_open_window(&self) -> bool {
        self.run_dialog.open || self.confirm_remove.is_some()
    }

    /// Closes the topmost Docker modal window (for Esc key handling).
    pub fn close_top_window(&mut self) {
        if self.confirm_remove.is_some() {
            self.confirm_remove = None;
        } else if self.run_dialog.open && !self.run_dialog.busy {
            self.run_dialog.open = false;
        }
    }

    /// Opens the "Run Docker service" dialog directly.
    pub fn open_run_dialog(&mut self) {
        self.run_dialog.open_with(Some(0));
    }

    /// Polls any completed background refresh/action results without blocking.
    fn poll_background(&mut self, ctx: &egui::Context) {
        if let Some(snap) = self.refresh_slot.lock().unwrap().take() {
            self.availability = Some(snap.availability);
            self.containers = snap.containers;
        }
        if self.action_done.swap(false, Ordering::Relaxed) {
            self.refresh(ctx);
        }
    }

    /// Triggers a non-blocking background refresh of Docker availability and containers.
    pub fn refresh(&mut self, ctx: &egui::Context) {
        if self.refreshing.swap(true, Ordering::Relaxed) {
            return;
        }
        let flag = self.refreshing.clone();
        let slot = self.refresh_slot.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let availability = docker::availability();
            let containers = if availability.is_available() {
                docker::list_all().unwrap_or_default()
            } else {
                Vec::new()
            };
            *slot.lock().unwrap() = Some(RefreshSnapshot {
                availability,
                containers,
            });
            flag.store(false, Ordering::Relaxed);
            repaint.request_repaint();
        });
    }
}

/// Renders the Docker services section inside the Ports tab.
/// Never blocks the UI: probes Docker lazily on a background thread.
pub fn draw_docker_services_section(
    ui: &mut egui::Ui,
    state: &mut DockerPanelState,
    shared: &Arc<Shared>,
    lang: Lang,
) {
    let ctx = ui.ctx().clone();
    state.poll_background(&ctx);
    if !state.initialized {
        state.initialized = true;
        state.refresh(&ctx);
    }

    let p = palette(ui.visuals().dark_mode);
    let is_refreshing = state.refreshing.load(Ordering::Relaxed);

    ui.add_space(10.0);
    ui.separator();
    ui.add_space(6.0);

    // Section header row
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(dt(lang, "docker_services_title", "Docker services", "Serviços Docker"))
                .size(14.5)
                .strong()
                .color(p.fg),
        );
        match &state.availability {
            None => {
                ui.label(
                    RichText::new(dt(lang, "checking", "checking...", "verificando..."))
                        .size(12.0)
                        .color(p.muted),
                );
            }
            Some(Availability::Available { version }) => {
                if !version.is_empty() {
                    ui.label(
                        RichText::new(format!("v{version}"))
                            .size(12.0)
                            .color(p.ok),
                    );
                }
            }
            Some(Availability::DaemonStopped { detail }) => {
                let lbl = ui.label(
                    RichText::new(dt(
                        lang,
                        "docker_daemon_stopped",
                        "Docker is installed, but not running.",
                        "Docker instalado, mas o serviço não está rodando.",
                    ))
                    .size(12.0)
                    .color(p.amber),
                );
                if !detail.is_empty() {
                    lbl.on_hover_text(detail);
                }
            }
            Some(Availability::NotInstalled) => {
                ui.label(
                    RichText::new(dt(
                        lang,
                        "docker_not_installed",
                        "Docker not detected on PATH.",
                        "Docker não encontrado no PATH.",
                    ))
                    .size(12.0)
                    .color(p.muted),
                );
            }
            Some(Availability::Timeout) => {
                ui.label(
                    RichText::new(dt(
                        lang,
                        "docker_timeout",
                        "Docker did not answer in time.",
                        "Docker não respondeu a tempo.",
                    ))
                    .size(12.0)
                    .color(p.amber),
                );
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let refresh_lbl = tr(lang, "refresh");
            let refresh_lbl = if refresh_lbl == "?" { "Refresh" } else { refresh_lbl };
            if named(
                ui.add_enabled(!is_refreshing, button(p, refresh_lbl, Tone::Neutral, CONTROL_SM)),
                format!("{refresh_lbl} Docker"),
            )
            .clicked()
            {
                state.refresh(&ctx);
                shared.refresh_docker(true);
            }

            let available = matches!(state.availability, Some(Availability::Available { .. }));
            if available {
                let run_lbl = dt(
                    lang,
                    "docker_run_service",
                    "+ Run Docker service",
                    "+ Rodar serviço Docker",
                );
                if named(
                    ui.add(button(p, run_lbl, Tone::Primary, CONTROL_SM)),
                    run_lbl,
                )
                .clicked()
                {
                    state.open_run_dialog();
                }
            }
        });
    });

    if !matches!(state.availability, Some(Availability::Available { .. })) {
        return;
    }

    ui.add_space(6.0);

    // Quick preset buttons so common services can be launched in 1 click (+ customize in dialog).
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(dt(lang, "docker_presets_label", "Quick presets:", "Modelos prontos:"))
                .size(12.0)
                .color(p.muted),
        );
        for (idx, preset) in PRESETS.iter().enumerate() {
            let desc = if lang.code() == "pt-BR" {
                preset.description_pt
            } else {
                preset.description_en
            };
            let btn = button(p, preset.name, Tone::Neutral, 26.0);
            if named(ui.add(btn).on_hover_text(format!("{} — {desc}", preset.image)), format!("{} {}", dt(lang, "docker_run_btn", "Run", "Rodar"), preset.name)).clicked() {
                state.run_dialog.open_with(Some(idx));
            }
        }
        let custom_lbl = dt(lang, "docker_custom_image", "Custom image...", "Imagem customizada...");
        if named(ui.add(button(p, custom_lbl, Tone::Neutral, 26.0)), custom_lbl).clicked() {
            state.run_dialog.open_with(None);
        }
    });

    // Container list (Ninho-prefixed containers by default, with toggle to show all Docker containers).
    let ninho_count = state.containers.iter().filter(|c| c.is_ninho()).count();
    let other_count = state.containers.len().saturating_sub(ninho_count);
    if other_count > 0 {
        ui.add_space(4.0);
        let toggle_lbl = if lang.code() == "pt-BR" {
            format!("Mostrar outros containers ({other_count})")
        } else {
            format!("Show other containers ({other_count})")
        };
        ui.checkbox(&mut state.show_all_containers, toggle_lbl);
    }

    let visible: Vec<Container> = state
        .containers
        .iter()
        .filter(|c| state.show_all_containers || c.is_ninho())
        .cloned()
        .collect();

    if visible.is_empty() {
        ui.add_space(4.0);
        ui.label(
            RichText::new(dt(
                lang,
                "docker_no_containers",
                "No Ninho Docker containers yet. Pick a preset or click \"+ Run Docker service\".",
                "Nenhum container Docker do Ninho ainda. Escolha um modelo acima ou clique em \"+ Rodar serviço Docker\".",
            ))
            .size(12.0)
            .color(p.muted),
        );
        return;
    }

    ui.add_space(4.0);
    let busy_id = state.busy_container.lock().unwrap().clone();
    let mut start_target: Option<Container> = None;
    let mut stop_target: Option<Container> = None;

    egui::Grid::new("docker_services_grid")
        .num_columns(5)
        .striped(true)
        .spacing([12.0, 4.0])
        .min_row_height(CONTROL_SM + 4.0)
        .show(ui, |ui| {
            for (key, en, pt) in [
                ("name", "Name", "Nome"),
                ("docker_col_image", "Image", "Imagem"),
                ("ports_col", "Port(s)", "Porta(s)"),
                ("docker_col_status", "Status", "Estado"),
                ("", "", ""),
            ] {
                let txt = if key.is_empty() { "" } else { dt(lang, key, en, pt) };
                ui.label(RichText::new(txt).strong().size(12.0).color(p.muted));
            }
            ui.end_row();

            for c in &visible {
                let running = c.is_running();
                let is_busy = busy_id.as_deref() == Some(c.id.as_str());

                // Container name with subtle status tint
                let badge_bg = if running { p.ok_soft } else { Color32::TRANSPARENT };
                egui::Frame::NONE
                    .fill(badge_bg)
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.label(RichText::new(&c.name).strong().size(13.0).color(p.fg));
                    });

                ui.label(RichText::new(&c.image).size(12.0).color(p.muted));

                let ports_str = {
                    let tcp = c.tcp_host_ports();
                    if tcp.is_empty() {
                        "—".to_string()
                    } else {
                        tcp.iter().map(u16::to_string).collect::<Vec<_>>().join(", ")
                    }
                };
                ui.label(RichText::new(ports_str).monospace().size(12.0).color(p.fg));

                let status_text = if is_busy {
                    dt(lang, "working", "working...", "trabalhando...").to_string()
                } else if !c.status.is_empty() {
                    c.status.clone()
                } else if running {
                    dt(lang, "running", "running", "rodando").to_string()
                } else {
                    dt(lang, "stopped", "stopped", "parado").to_string()
                };
                let status_col = if is_busy {
                    p.amber
                } else if running {
                    p.ok
                } else {
                    p.muted
                };
                ui.label(RichText::new(status_text).size(12.0).color(status_col));

                ui.horizontal(|ui| {
                    if running {
                        if let Some(web_port) = c.web_port() {
                            let open_lbl = dt(lang, "open", "Open", "Abrir");
                            if named(
                                ui.add(button(p, open_lbl, Tone::Neutral, CONTROL_SM)),
                                format!("{open_lbl} {} ({web_port})", c.name),
                            )
                            .clicked()
                            {
                                platform::open(&format!("http://localhost:{web_port}"));
                            }
                        }
                        let stop_lbl = dt(lang, "stop", "Stop", "Parar");
                        if named(
                            ui.add_enabled(!is_busy, button(p, stop_lbl, Tone::Neutral, CONTROL_SM)),
                            format!("{stop_lbl} {}", c.name),
                        )
                        .clicked()
                        {
                            stop_target = Some(c.clone());
                        }
                    } else {
                        let start_lbl = dt(lang, "start", "Start", "Iniciar");
                        if named(
                            ui.add_enabled(!is_busy, button(p, start_lbl, Tone::Primary, CONTROL_SM)),
                            format!("{start_lbl} {}", c.name),
                        )
                        .clicked()
                        {
                            start_target = Some(c.clone());
                        }
                        let rm_lbl = dt(lang, "docker_remove", "Remove", "Remover");
                        if named(
                            ui.add_enabled(!is_busy, button(p, rm_lbl, Tone::Danger, CONTROL_SM)),
                            format!("{rm_lbl} {}", c.name),
                        )
                        .clicked()
                        {
                            state.confirm_remove = Some(c.clone());
                        }
                    }
                });
                ui.end_row();
            }
        });

    if let Some(c) = start_target {
        spawn_container_action(state, shared, &ctx, lang, c, ContainerAction::Start);
    }
    if let Some(c) = stop_target {
        spawn_container_action(state, shared, &ctx, lang, c, ContainerAction::Stop);
    }
}

#[derive(Clone, Copy)]
enum ContainerAction {
    Start,
    Stop,
    Remove,
}

fn spawn_container_action(
    state: &mut DockerPanelState,
    shared: &Arc<Shared>,
    ctx: &egui::Context,
    lang: Lang,
    c: Container,
    action: ContainerAction,
) {
    *state.busy_container.lock().unwrap() = Some(c.id.clone());
    let busy = state.busy_container.clone();
    let done = state.action_done.clone();
    let shared = shared.clone();
    let repaint = ctx.clone();
    std::thread::spawn(move || {
        match action {
            ContainerAction::Start => match docker::start(&c.id) {
                Ok(()) => shared.say(format!(
                    "{} {} ({})",
                    dt(lang, "docker_log_started", "Container started:", "Container iniciado:"),
                    c.name,
                    c.image
                )),
                Err(e) => shared.say(format!(
                    "{} {}: {e}",
                    dt(lang, "docker_log_start_failed", "Could not start container", "Não foi possível iniciar o container"),
                    c.name
                )),
            },
            ContainerAction::Stop => match docker::stop(&c.id) {
                Ok(()) => shared.say(format!(
                    "{} {} ({})",
                    dt(lang, "log_container_stopped", "Container stopped:", "Container parado:"),
                    c.name,
                    c.image
                )),
                Err(e) => shared.say(format!(
                    "{} {}: {e}",
                    dt(lang, "log_container_stop_failed", "Could not stop container", "Não foi possível parar o container"),
                    c.name
                )),
            },
            ContainerAction::Remove => match docker::remove(&c.id, false) {
                Ok(()) => shared.say(format!(
                    "{} {} ({})",
                    dt(lang, "docker_log_removed", "Container removed:", "Container removido:"),
                    c.name,
                    c.image
                )),
                Err(e) => shared.say(format!(
                    "{} {}: {e}",
                    dt(lang, "docker_log_remove_failed", "Could not remove container", "Não foi possível remover o container"),
                    c.name
                )),
            },
        }
        *busy.lock().unwrap() = None;
        done.store(true, Ordering::Relaxed);
        shared.refresh_docker(true);
        shared.refresh();
        repaint.request_repaint();
    });
}

/// Renders the modal windows for Docker services ("Run Docker service" and "Remove container").
/// Call this alongside the other modal windows inside `NinhoApp::update`.
pub fn draw_docker_windows(
    ctx: &egui::Context,
    state: &mut DockerPanelState,
    shared: &Arc<Shared>,
    lang: Lang,
) {
    draw_run_dialog(ctx, state, shared, lang);
    draw_remove_confirm_window(ctx, state, shared, lang);
}

fn draw_run_dialog(
    ctx: &egui::Context,
    state: &mut DockerPanelState,
    shared: &Arc<Shared>,
    lang: Lang,
) {
    // Poll folder picker result
    let picked_dir = state.run_dialog.folder_pick.lock().unwrap().take();
    if let Some(dir) = picked_dir {
        state.run_dialog.volume_host = dir;
    }

    // Poll background `docker run` completion
    let run_result = state.run_dialog.result_slot.lock().unwrap().take();
    if let Some(res) = run_result {
        state.run_dialog.busy = false;
        match res {
            Ok(_id) => {
                shared.say(format!(
                    "{} {} ({})",
                    dt(lang, "docker_log_started", "Container started:", "Container iniciado:"),
                    state.run_dialog.container_name,
                    state.run_dialog.image
                ));
                state.run_dialog.open = false;
                state.run_dialog.error = None;
                state.refresh(ctx);
                shared.refresh_docker(true);
                shared.refresh();
                return;
            }
            Err(e) => {
                state.run_dialog.error = Some(e);
            }
        }
    }

    if !state.run_dialog.open {
        return;
    }

    let mut open = state.run_dialog.open;
    let mut run_clicked = false;
    let mut cancel_clicked = false;

    let title = dt(lang, "docker_run_title", "Run Docker service", "Rodar serviço Docker");
    egui::Window::new(title)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(520.0)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            let p = palette(ui.visuals().dark_mode);
            let busy = state.run_dialog.busy;
            ui.add_enabled_ui(!busy, |ui| {
                // Preset selector
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(dt(lang, "docker_preset", "Preset", "Modelo"))
                            .strong()
                            .color(p.fg),
                    );
                    let selected_label = match state.run_dialog.preset_index {
                        Some(i) => PRESETS.get(i).map(|x| x.name).unwrap_or("Custom"),
                        None => dt(lang, "docker_custom", "Custom image", "Imagem customizada"),
                    };
                    egui::ComboBox::from_id_salt("docker_preset_combo")
                        .selected_text(selected_label)
                        .width(240.0)
                        .show_ui(ui, |ui| {
                            for (idx, preset) in PRESETS.iter().enumerate() {
                                if ui
                                    .selectable_label(state.run_dialog.preset_index == Some(idx), preset.name)
                                    .clicked()
                                {
                                    state.run_dialog.apply_preset(idx);
                                }
                            }
                            ui.separator();
                            let custom_lbl = dt(lang, "docker_custom", "Custom image", "Imagem customizada");
                            if ui
                                .selectable_label(state.run_dialog.preset_index.is_none(), custom_lbl)
                                .clicked()
                            {
                                state.run_dialog.apply_custom();
                            }
                        });
                });

                if let Some(preset) = state.run_dialog.preset_index.and_then(|i| PRESETS.get(i)) {
                    let desc = if lang.code() == "pt-BR" {
                        preset.description_pt
                    } else {
                        preset.description_en
                    };
                    ui.label(RichText::new(desc).size(12.0).color(p.muted));
                }

                ui.add_space(6.0);

                egui::Grid::new("docker_run_form")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        ui.label(dt(lang, "docker_col_image", "Image", "Imagem"));
                        let img_resp = ui.add_sized(
                            [330.0, CONTROL_SM],
                            egui::TextEdit::singleline(&mut state.run_dialog.image)
                                .hint_text("postgres:17-alpine"),
                        );
                        if img_resp.changed() && state.run_dialog.preset_index.is_none() {
                            let cur = state.run_dialog.container_name.trim();
                            if cur.is_empty() || cur == docker::CONTAINER_PREFIX {
                                state.run_dialog.container_name =
                                    docker::suggest_container_name(&state.run_dialog.image);
                            }
                        }
                        ui.end_row();

                        ui.label(dt(lang, "docker_container_name", "Container name", "Nome do container"));
                        ui.add_sized(
                            [330.0, CONTROL_SM],
                            egui::TextEdit::singleline(&mut state.run_dialog.container_name)
                                .hint_text("ninho-service"),
                        );
                        ui.end_row();

                        ui.label(dt(lang, "docker_ports_label", "Ports (host:container)", "Portas (host:container)"));
                        ui.add_sized(
                            [330.0, CONTROL_SM],
                            egui::TextEdit::singleline(&mut state.run_dialog.ports_text)
                                .hint_text("5432:5432, 8080:80"),
                        );
                        ui.end_row();

                        ui.label("");
                        ui.checkbox(
                            &mut state.run_dialog.bind_localhost_only,
                            dt(
                                lang,
                                "docker_localhost_only",
                                "Only this PC (127.0.0.1)",
                                "Apenas este PC (127.0.0.1)",
                            ),
                        );
                        ui.end_row();

                        ui.label(dt(lang, "docker_volume_host", "Volume folder (optional)", "Pasta de volume (opcional)"));
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [230.0, CONTROL_SM],
                                egui::TextEdit::singleline(&mut state.run_dialog.volume_host)
                                    .hint_text(dt(lang, "docker_optional", "optional", "opcional")),
                            );
                            let picking = state.run_dialog.picking_folder.load(Ordering::Relaxed);
                            let choose_lbl = dt(lang, "choose_folder", "Choose folder…", "Escolher pasta…");
                            if named(
                                ui.add_enabled(!picking, button(p, choose_lbl, Tone::Neutral, CONTROL_SM)),
                                choose_lbl,
                            )
                            .clicked()
                            {
                                let start = state.run_dialog.volume_host.clone();
                                let slot = state.run_dialog.folder_pick.clone();
                                let flag = state.run_dialog.picking_folder.clone();
                                let repaint = ctx.clone();
                                flag.store(true, Ordering::Relaxed);
                                std::thread::spawn(move || {
                                    if let Some(dir) = platform::pick_folder(&start) {
                                        *slot.lock().unwrap() = Some(dir);
                                    }
                                    flag.store(false, Ordering::Relaxed);
                                    repaint.request_repaint();
                                });
                            }
                        });
                        ui.end_row();

                        ui.label(dt(lang, "docker_volume_container", "Container path", "Caminho no container"));
                        ui.add_sized(
                            [330.0, CONTROL_SM],
                            egui::TextEdit::singleline(&mut state.run_dialog.volume_container)
                                .hint_text("/data"),
                        );
                        ui.end_row();

                        ui.label(dt(lang, "docker_env_label", "Environment (KEY=VALUE)", "Variáveis (CHAVE=VALOR)"));
                        ui.add_sized(
                            [330.0, 68.0],
                            egui::TextEdit::multiline(&mut state.run_dialog.env_text)
                                .font(FontId::monospace(12.0))
                                .hint_text("KEY=value"),
                        );
                        ui.end_row();

                        ui.label(dt(lang, "docker_extra_args", "Extra args (optional)", "Argumentos extras (opcional)"));
                        ui.add_sized(
                            [330.0, CONTROL_SM],
                            egui::TextEdit::singleline(&mut state.run_dialog.extra_args_text)
                                .font(FontId::monospace(12.0)),
                        );
                        ui.end_row();

                        ui.label("");
                        ui.checkbox(
                            &mut state.run_dialog.restart_unless_stopped,
                            dt(
                                lang,
                                "docker_restart_policy",
                                "Restart automatically unless stopped",
                                "Reiniciar automaticamente até ser parado",
                            ),
                        );
                        ui.end_row();
                    });
            });

            // Live command preview & inline validation
            ui.add_space(6.0);
            let spec_result = state.run_dialog.to_spec();
            match &spec_result {
                Ok(spec) => {
                    if let Ok(args) = docker::build_run_args(spec) {
                        let preview = docker::format_command_preview(&args);
                        egui::Frame::NONE
                            .fill(p.surface2)
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                ui.set_max_width(490.0);
                                ui.label(
                                    RichText::new(preview)
                                        .font(FontId::monospace(11.5))
                                        .color(p.muted),
                                );
                            });
                    }
                }
                Err(v_err) => {
                    ui.colored_label(p.bad, format_validation_error(lang, v_err));
                }
            }

            if let Some(err) = &state.run_dialog.error {
                ui.add_space(4.0);
                ui.colored_label(p.bad, err);
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let can_run = !state.run_dialog.busy && spec_result.is_ok();
                let run_lbl = dt(lang, "docker_run_go", "Start container", "Iniciar container");
                if named(
                    ui.add_enabled(can_run, button(p, run_lbl, Tone::Primary, CONTROL)),
                    run_lbl,
                )
                .clicked()
                {
                    run_clicked = true;
                }
                let cancel_lbl = dt(lang, "cancel", "Cancel", "Cancelar");
                if named(
                    ui.add_enabled(!state.run_dialog.busy, button(p, cancel_lbl, Tone::Neutral, CONTROL)),
                    cancel_lbl,
                )
                .clicked()
                {
                    cancel_clicked = true;
                }
                if state.run_dialog.busy {
                    ui.spinner();
                    ui.label(
                        RichText::new(dt(
                            lang,
                            "docker_pulling_starting",
                            "Starting container (pulling image if needed)...",
                            "Iniciando container (baixando imagem se necessário)...",
                        ))
                        .size(12.0)
                        .color(p.muted),
                    );
                }
            });
        });

    state.run_dialog.open = (open && !cancel_clicked) || state.run_dialog.busy;

    if run_clicked {
        match state.run_dialog.to_spec() {
            Ok(spec) => {
                state.run_dialog.busy = true;
                state.run_dialog.error = None;
                let slot = state.run_dialog.result_slot.clone();
                let repaint = ctx.clone();
                std::thread::spawn(move || {
                    let res = docker::run(&spec);
                    *slot.lock().unwrap() = Some(res);
                    repaint.request_repaint();
                });
            }
            Err(e) => {
                state.run_dialog.error = Some(format_validation_error(lang, &e));
            }
        }
    }
}

fn draw_remove_confirm_window(
    ctx: &egui::Context,
    state: &mut DockerPanelState,
    shared: &Arc<Shared>,
    lang: Lang,
) {
    let Some(c) = state.confirm_remove.clone() else {
        return;
    };
    let mut keep = true;
    let title = dt(lang, "docker_remove_title", "Remove container", "Remover container");
    egui::Window::new(title)
        .collapsible(false)
        .resizable(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .show(ctx, |ui| {
            let p = palette(ui.visuals().dark_mode);
            let msg = if lang.code() == "pt-BR" {
                format!(
                    "Remover o container Docker {} ({})? Arquivos fora de um volume montado serão apagados.",
                    c.name, c.image
                )
            } else {
                format!(
                    "Remove the Docker container {} ({})? Files outside a mounted volume will be lost.",
                    c.name, c.image
                )
            };
            ui.label(msg);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let rm_lbl = dt(lang, "docker_remove", "Remove", "Remover");
                if named(ui.add(button(p, rm_lbl, Tone::Danger, CONTROL)), format!("{rm_lbl} {}", c.name)).clicked() {
                    spawn_container_action(state, shared, ctx, lang, c.clone(), ContainerAction::Remove);
                    keep = false;
                }
                let cancel_lbl = dt(lang, "cancel", "Cancel", "Cancelar");
                if ui.add(button(p, cancel_lbl, Tone::Neutral, CONTROL)).clicked() {
                    keep = false;
                }
            });
        });
    if !keep {
        state.confirm_remove = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialog_defaults_to_valid_preset_and_custom_validation() {
        let mut dlg = DockerRunDialog::default();
        assert_eq!(dlg.preset_index, Some(0));
        let spec = dlg.to_spec().expect("default preset should produce valid spec");
        assert_eq!(spec.container_name, "ninho-postgres");
        assert!(spec.volume.is_none());

        // Adding a host folder activates the preset's container volume path.
        dlg.volume_host = r"C:\Ninho\data\pg".into();
        let with_vol = dlg.to_spec().expect("volume should validate");
        assert_eq!(
            with_vol.volume,
            Some(VolumeMount {
                host_path: r"C:\Ninho\data\pg".into(),
                container_path: "/var/lib/postgresql/data".into(),
            })
        );

        // Switching to MinIO fills extra args and two ports.
        let minio_idx = PRESETS.iter().position(|p| p.key == "minio").unwrap();
        dlg.apply_preset(minio_idx);
        let minio_spec = dlg.to_spec().expect("minio preset should validate");
        assert_eq!(minio_spec.ports.len(), 2);
        assert_eq!(minio_spec.extra_args, vec!["server", "/data", "--console-address", ":9001"]);

        // Custom mode starts with empty image (must fail validation until filled).
        dlg.apply_custom();
        assert!(dlg.to_spec().is_err());
        dlg.image = "nginx:alpine".into();
        dlg.container_name = "ninho-nginx".into();
        dlg.ports_text = "8080:80".into();
        let custom = dlg.to_spec().expect("filled custom dialog should validate");
        assert_eq!(custom.image, "nginx:alpine");
        assert_eq!(custom.ports.len(), 1);
    }

    #[test]
    fn panel_window_stack_closing() {
        let mut st = DockerPanelState::new();
        assert!(!st.has_open_window());
        st.open_run_dialog();
        assert!(st.has_open_window());
        st.confirm_remove = Some(Container {
            id: "abc123456789".into(),
            name: "ninho-redis".into(),
            image: "redis:7-alpine".into(),
            ports: Vec::new(),
            state: "exited".into(),
            status: "Exited (0)".into(),
        });
        // First close removes confirmation, keeping run dialog open.
        st.close_top_window();
        assert!(st.confirm_remove.is_none());
        assert!(st.run_dialog.open);
        // Second close shuts the run dialog.
        st.close_top_window();
        assert!(!st.has_open_window());
    }

    #[test]
    fn i18n_fallback_never_returns_question_mark() {
        let pt = Lang::from_code("pt-BR");
        let en = Lang::from_code("en");
        assert_eq!(dt(pt, "docker_services_title", "Docker services", "Serviços Docker"), "Serviços Docker");
        assert_eq!(dt(en, "docker_services_title", "Docker services", "Serviços Docker"), "Docker services");
        // Existing key from locales/*.json is resolved from locale tables.
        assert_ne!(dt(pt, "refresh", "Refresh", "Atualizar"), "?");
        assert_eq!(dt(en, "refresh", "Refresh", "Atualizar"), "Refresh");
    }
}

