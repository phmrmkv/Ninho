//! Docker containers and image-based services in the Ports tab.
//!
//! When `docker` is on the PATH and its daemon answers:
//! - `docker ps` tells which container publishes which port, so the Ports list can say
//!   `"Docker: web (nginx:alpine)"` instead of Windows's relay program and offer to stop it.
//! - Users can also launch and manage local development services from curated Docker presets
//!   (PostgreSQL, Redis, Meilisearch, MinIO, Mailpit, MongoDB, RabbitMQ) or any custom image,
//!   using containers prefixed with `ninho-`.
//!
//! Without Docker (no program, stopped daemon, or a hung answer) queries time out quickly and
//! never block the UI.

// Service-runner helpers are consumed by `src/app/docker_ui.rs` once wired into `src/app`.
#![allow(dead_code)]

use std::collections::HashSet;
use std::fmt;
use std::io::ErrorKind;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use crate::ports;
use crate::services::hide_window;

/// Prefix used for containers created by Ninho.
pub const CONTAINER_PREFIX: &str = "ninho-";

/// Docker label applied to every container created by Ninho.
pub const MANAGED_LABEL: &str = "managed-by=ninho";

/// Availability of the local Docker CLI and daemon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Availability {
    /// Docker CLI is installed and the daemon answered with its server version.
    Available { version: String },
    /// Docker CLI is present, but the daemon is not running or denied access.
    DaemonStopped { detail: String },
    /// `docker` executable was not found on PATH.
    NotInstalled,
    /// Docker took too long to answer.
    Timeout,
}

impl Availability {
    pub fn is_available(&self) -> bool {
        matches!(self, Availability::Available { .. })
    }
}

/// One published port of a container: host side -> container side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub host_ip: String,
    pub host_port: u16,
    pub container_port: u16,
    pub proto: String,
}

/// A Docker container returned by `docker ps` / `docker ps -a`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub ports: Vec<Published>,
    pub state: String,
    pub status: String,
}

impl Container {
    /// `"Docker: web (nginx:alpine)"`.
    pub fn label(&self) -> String {
        format!("Docker: {} ({})", self.name, self.image)
    }

    /// True when the container is currently running.
    pub fn is_running(&self) -> bool {
        if !self.state.is_empty() {
            return self.state.eq_ignore_ascii_case("running");
        }
        self.status.to_ascii_lowercase().starts_with("up")
    }

    /// True when this container follows Ninho's `ninho-` naming convention.
    pub fn is_ninho(&self) -> bool {
        self.name.starts_with(CONTAINER_PREFIX)
    }

    /// Distinct published TCP host ports, sorted ascending.
    pub fn tcp_host_ports(&self) -> Vec<u16> {
        let mut set: Vec<u16> = self
            .ports
            .iter()
            .filter(|p| p.proto == "tcp")
            .map(|p| p.host_port)
            .collect();
        set.sort_unstable();
        set.dedup();
        set
    }

    /// Best host port to open in a browser (for containers with a web UI), if any.
    pub fn web_port(&self) -> Option<u16> {
        // First, match known preset web UI container ports.
        for p in PRESETS {
            if let Some(cport) = p.web_port {
                let image_repo = p.image.split(':').next().unwrap_or(p.image);
                if (self.image.starts_with(image_repo) || self.name == p.container_name)
                    && let Some(pub_port) = self
                        .ports
                        .iter()
                        .find(|m| m.proto == "tcp" && m.container_port == cport)
                {
                    return Some(pub_port.host_port);
                }
            }
        }
        // Fallback: common HTTP/admin container ports.
        const WEB_PORTS: &[u16] = &[80, 443, 8080, 8000, 8025, 9001, 15672, 7700, 3000, 5173];
        self.ports
            .iter()
            .find(|m| m.proto == "tcp" && WEB_PORTS.contains(&m.container_port))
            .map(|m| m.host_port)
    }
}

/// Host -> container port mapping for `docker run -p`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortMapping {
    pub host: u16,
    pub container: u16,
}

/// One environment variable for `docker run -e KEY=VALUE`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvVar {
    pub key: String,
    pub value: String,
}

/// Optional bind mount for `docker run -v host:container`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VolumeMount {
    pub host_path: String,
    pub container_path: String,
}

/// Specification for launching a container with `docker run -d`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunSpec {
    pub image: String,
    pub container_name: String,
    pub ports: Vec<PortMapping>,
    /// When true, publishes on `127.0.0.1:host:container` so dev services stay local to this PC.
    pub bind_localhost_only: bool,
    pub volume: Option<VolumeMount>,
    pub env: Vec<EnvVar>,
    pub extra_args: Vec<String>,
    pub restart_unless_stopped: bool,
}

/// One curated local-development service preset backed by an official Docker image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preset {
    pub key: &'static str,
    pub name: &'static str,
    pub description_en: &'static str,
    pub description_pt: &'static str,
    pub image: &'static str,
    pub container_name: &'static str,
    /// `(suggested_host_port, container_port)` pairs.
    pub ports: &'static [(u16, u16)],
    pub env: &'static [(&'static str, &'static str)],
    /// Default data directory inside the container when the user opts to mount a host folder.
    pub volume_container_path: Option<&'static str>,
    /// Optional command arguments appended after the image name.
    pub extra_args: &'static [&'static str],
    /// Container port that serves a web UI/dashboard, if any.
    pub web_port: Option<u16>,
}

impl Preset {
    /// Builds a ready-to-run `RunSpec` from this preset (with localhost-only binding enabled).
    pub fn to_spec(self) -> RunSpec {
        RunSpec {
            image: self.image.to_string(),
            container_name: self.container_name.to_string(),
            ports: self
                .ports
                .iter()
                .map(|&(host, container)| PortMapping { host, container })
                .collect(),
            bind_localhost_only: true,
            volume: None,
            env: self
                .env
                .iter()
                .map(|&(k, v)| EnvVar {
                    key: k.to_string(),
                    value: v.to_string(),
                })
                .collect(),
            extra_args: self.extra_args.iter().map(|s| (*s).to_string()).collect(),
            restart_unless_stopped: false,
        }
    }
}

/// Curated local development presets using official Docker images.
pub const PRESETS: &[Preset] = &[
    Preset {
        key: "postgres",
        name: "PostgreSQL",
        description_en: "Relational database (user: postgres, pass: ninho, db: ninho)",
        description_pt: "Banco relacional (usuário: postgres, senha: ninho, banco: ninho)",
        image: "postgres:17-alpine",
        container_name: "ninho-postgres",
        ports: &[(5432, 5432)],
        env: &[
            ("POSTGRES_USER", "postgres"),
            ("POSTGRES_PASSWORD", "ninho"),
            ("POSTGRES_DB", "ninho"),
        ],
        volume_container_path: Some("/var/lib/postgresql/data"),
        extra_args: &[],
        web_port: None,
    },
    Preset {
        key: "redis",
        name: "Redis",
        description_en: "In-memory cache, queues and pub/sub",
        description_pt: "Cache em memória, filas e pub/sub",
        image: "redis:7-alpine",
        container_name: "ninho-redis",
        ports: &[(6379, 6379)],
        env: &[],
        volume_container_path: Some("/data"),
        extra_args: &[],
        web_port: None,
    },
    Preset {
        key: "meilisearch",
        name: "Meilisearch",
        description_en: "Fast full-text search engine with web preview (port 7700)",
        description_pt: "Motor de busca full-text rápido com painel web (porta 7700)",
        image: "getmeili/meilisearch:latest",
        container_name: "ninho-meilisearch",
        ports: &[(7700, 7700)],
        env: &[
            ("MEILI_ENV", "development"),
            ("MEILI_MASTER_KEY", "ninho-dev-master-key"),
        ],
        volume_container_path: Some("/meili_data"),
        extra_args: &[],
        web_port: Some(7700),
    },
    Preset {
        key: "minio",
        name: "MinIO (S3)",
        description_en: "S3-compatible object storage (API 9000, console 9001; user: ninho)",
        description_pt: "Armazenamento S3 local (API 9000, console 9001; usuário: ninho)",
        image: "minio/minio:latest",
        container_name: "ninho-minio",
        ports: &[(9000, 9000), (9001, 9001)],
        env: &[
            ("MINIO_ROOT_USER", "ninho"),
            ("MINIO_ROOT_PASSWORD", "ninho1234"),
        ],
        volume_container_path: Some("/data"),
        extra_args: &["server", "/data", "--console-address", ":9001"],
        web_port: Some(9001),
    },
    Preset {
        key: "mailpit",
        name: "Mailpit",
        description_en: "Local SMTP catcher and web inbox (SMTP 1025, UI 8025)",
        description_pt: "Servidor SMTP local e caixa web (SMTP 1025, painel 8025)",
        image: "axllent/mailpit:latest",
        container_name: "ninho-mailpit",
        ports: &[(1025, 1025), (8025, 8025)],
        env: &[],
        volume_container_path: None,
        extra_args: &[],
        web_port: Some(8025),
    },
    Preset {
        key: "mongodb",
        name: "MongoDB",
        description_en: "Document database (user: ninho, pass: ninho)",
        description_pt: "Banco de documentos (usuário: ninho, senha: ninho)",
        image: "mongo:8",
        container_name: "ninho-mongodb",
        ports: &[(27017, 27017)],
        env: &[
            ("MONGO_INITDB_ROOT_USERNAME", "ninho"),
            ("MONGO_INITDB_ROOT_PASSWORD", "ninho"),
        ],
        volume_container_path: Some("/data/db"),
        extra_args: &[],
        web_port: None,
    },
    Preset {
        key: "rabbitmq",
        name: "RabbitMQ",
        description_en: "Message broker with management UI (AMQP 5672, UI 15672)",
        description_pt: "Mensageria com painel web (AMQP 5672, painel 15672)",
        image: "rabbitmq:4-management-alpine",
        container_name: "ninho-rabbitmq",
        ports: &[(5672, 5672), (15672, 15672)],
        env: &[
            ("RABBITMQ_DEFAULT_USER", "ninho"),
            ("RABBITMQ_DEFAULT_PASS", "ninho"),
        ],
        volume_container_path: Some("/var/lib/rabbitmq"),
        extra_args: &[],
        web_port: Some(15672),
    },
];

/// Look up a preset by its key (`"postgres"`, `"redis"`, etc.).
pub fn preset(key: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.key == key)
}

/// Validation failure when checking Docker container names, images, ports, volumes, or env vars.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValidationError {
    EmptyImage,
    InvalidImage(String),
    EmptyContainerName,
    InvalidContainerName(String),
    InvalidContainerRef(String),
    InvalidPortMapping(String),
    ZeroPort { host: u16, container: u16 },
    DuplicateHostPort(u16),
    InvalidEnvLine(String),
    InvalidEnvKey(String),
    InvalidEnvValue(String),
    InvalidVolumeHost(String),
    InvalidVolumeContainer(String),
    InvalidExtraArg(String),
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ValidationError::EmptyImage => write!(f, "Docker image cannot be empty."),
            ValidationError::InvalidImage(v) => write!(f, "Invalid Docker image: {v}"),
            ValidationError::EmptyContainerName => write!(f, "Container name cannot be empty."),
            ValidationError::InvalidContainerName(v) => write!(
                f,
                "Invalid container name '{v}': start with a letter or digit and use only letters, digits, '.', '_' or '-'."
            ),
            ValidationError::InvalidContainerRef(v) => write!(f, "Invalid container ID or name: {v}"),
            ValidationError::InvalidPortMapping(v) => {
                write!(f, "Invalid port mapping '{v}': use host:container (e.g. 5432:5432) or a single port.")
            }
            ValidationError::ZeroPort { host, container } => {
                write!(f, "Port numbers must be between 1 and 65535 (got {host}:{container}).")
            }
            ValidationError::DuplicateHostPort(p) => write!(f, "Host port {p} is listed more than once."),
            ValidationError::InvalidEnvLine(l) => write!(f, "Invalid environment variable line '{l}': use KEY=VALUE."),
            ValidationError::InvalidEnvKey(k) => write!(
                f,
                "Invalid environment variable name '{k}': start with a letter or '_' and use only letters, digits or '_'."
            ),
            ValidationError::InvalidEnvValue(k) => {
                write!(f, "Invalid environment variable value for '{k}': newlines and NUL bytes are not allowed.")
            }
            ValidationError::InvalidVolumeHost(p) => write!(f, "Invalid host folder path for volume: {p}"),
            ValidationError::InvalidVolumeContainer(p) => {
                write!(f, "Invalid container volume path '{p}': must be an absolute path starting with '/'.")
            }
            ValidationError::InvalidExtraArg(a) => write!(f, "Invalid command argument: {a}"),
        }
    }
}

impl std::error::Error for ValidationError {}

/// Validates a Docker container name (`[a-zA-Z0-9][a-zA-Z0-9_.-]{0,127}`).
/// Rejects leading `-` (prevents CLI flag injection), whitespace, and shell/control characters.
pub fn validate_container_name(name: &str) -> Result<(), ValidationError> {
    if name.is_empty() {
        return Err(ValidationError::EmptyContainerName);
    }
    if name.len() > 128 {
        return Err(ValidationError::InvalidContainerName(name.to_string()));
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(ValidationError::EmptyContainerName);
    };
    if !first.is_ascii_alphanumeric() {
        return Err(ValidationError::InvalidContainerName(name.to_string()));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')) {
        return Err(ValidationError::InvalidContainerName(name.to_string()));
    }
    Ok(())
}

/// Validates a container ID or name passed to `docker start` / `stop` / `rm`.
pub fn validate_container_ref(id_or_name: &str) -> Result<(), ValidationError> {
    validate_container_name(id_or_name).map_err(|_| ValidationError::InvalidContainerRef(id_or_name.to_string()))
}

/// Validates a Docker image reference (`[registry[:port]/]repository[:tag][@sha256:digest]`).
/// Strictly rejects leading `-`, whitespace, path traversal (`..`), empty segments, and control/shell chars.
pub fn validate_image(image: &str) -> Result<(), ValidationError> {
    if image.is_empty() {
        return Err(ValidationError::EmptyImage);
    }
    if image.len() > 255 {
        return Err(ValidationError::InvalidImage(image.to_string()));
    }
    let Some(first) = image.chars().next() else {
        return Err(ValidationError::EmptyImage);
    };
    if !first.is_ascii_alphanumeric() {
        return Err(ValidationError::InvalidImage(image.to_string()));
    }
    if image.ends_with([':', '/', '@']) || image.contains("//") || image.contains("..") {
        return Err(ValidationError::InvalidImage(image.to_string()));
    }
    if !image
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':' | '@'))
    {
        return Err(ValidationError::InvalidImage(image.to_string()));
    }
    let (name_and_tag, digest) = match image.split_once('@') {
        Some((left, right)) => {
            if right.contains('@') {
                return Err(ValidationError::InvalidImage(image.to_string()));
            }
            (left, Some(right))
        }
        None => (image, None),
    };
    if name_and_tag.is_empty() || name_and_tag.ends_with([':', '/']) {
        return Err(ValidationError::InvalidImage(image.to_string()));
    }
    // Check tag portion (after the last `/`, if there is a `:`).
    let last_segment = name_and_tag.rsplit('/').next().unwrap_or("");
    if last_segment.is_empty() {
        return Err(ValidationError::InvalidImage(image.to_string()));
    }
    if let Some((repo_tail, tag)) = last_segment.split_once(':')
        && (repo_tail.is_empty()
            || tag.is_empty()
            || tag.contains(':')
            || tag.starts_with(['.', '-'])
            || tag.len() > 128)
    {
        return Err(ValidationError::InvalidImage(image.to_string()));
    }
    if let Some(d) = digest {
        let Some((algo, hex)) = d.split_once(':') else {
            return Err(ValidationError::InvalidImage(image.to_string()));
        };
        if algo.is_empty()
            || !algo.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '+' || c == '-' || c == '_')
            || hex.len() < 32
            || !hex.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Err(ValidationError::InvalidImage(image.to_string()));
        }
    }
    Ok(())
}

/// Validates a list of port mappings (ports 1..=65535 and no duplicate host ports).
pub fn validate_ports(ports: &[PortMapping]) -> Result<(), ValidationError> {
    let mut seen_host = HashSet::new();
    for p in ports {
        if p.host == 0 || p.container == 0 {
            return Err(ValidationError::ZeroPort {
                host: p.host,
                container: p.container,
            });
        }
        if !seen_host.insert(p.host) {
            return Err(ValidationError::DuplicateHostPort(p.host));
        }
    }
    Ok(())
}

/// Validates one environment variable (`KEY=VALUE`).
pub fn validate_env(env: &EnvVar) -> Result<(), ValidationError> {
    if env.key.is_empty() || env.key.len() > 128 {
        return Err(ValidationError::InvalidEnvKey(env.key.clone()));
    }
    let mut chars = env.key.chars();
    let first = chars.next().unwrap();
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Err(ValidationError::InvalidEnvKey(env.key.clone()));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(ValidationError::InvalidEnvKey(env.key.clone()));
    }
    if env.value.contains(['\0', '\r', '\n']) {
        return Err(ValidationError::InvalidEnvValue(env.key.clone()));
    }
    Ok(())
}

/// Validates an optional bind mount (`host_path:container_path`).
/// Allows a Windows drive prefix (`C:\...`) in `host_path`, while blocking extra `:` that could
/// smuggle extra Docker mount options, control characters, leading `-`, or `..` segments.
pub fn validate_volume(vol: &VolumeMount) -> Result<(), ValidationError> {
    let host = vol.host_path.trim();
    let container = vol.container_path.trim();
    if host.is_empty() || host.starts_with('-') || host.contains(['\0', '\r', '\n']) {
        return Err(ValidationError::InvalidVolumeHost(vol.host_path.clone()));
    }
    if host.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(ValidationError::InvalidVolumeHost(vol.host_path.clone()));
    }
    // Check colons in host path: only a leading Windows drive letter (e.g. "C:\...") may have ':'.
    let bytes = host.as_bytes();
    let rest = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        &host[2..]
    } else {
        host
    };
    if rest.contains(':') {
        return Err(ValidationError::InvalidVolumeHost(vol.host_path.clone()));
    }

    if container.is_empty()
        || !container.starts_with('/')
        || container.contains(['\0', '\r', '\n', ':'])
        || container.split('/').any(|seg| seg == "..")
    {
        return Err(ValidationError::InvalidVolumeContainer(vol.container_path.clone()));
    }
    Ok(())
}

/// Validates an extra command argument passed after the image name.
pub fn validate_extra_arg(arg: &str) -> Result<(), ValidationError> {
    if arg.is_empty() || arg.contains(['\0', '\r', '\n']) {
        return Err(ValidationError::InvalidExtraArg(arg.to_string()));
    }
    Ok(())
}

/// Parses comma- or newline-separated port mappings (`"5432:5432, 8080:80"` or `"6379"`).
/// An empty string returns an empty list (useful for worker containers with no published ports).
pub fn parse_port_mappings(text: &str) -> Result<Vec<PortMapping>, ValidationError> {
    let mut out = Vec::new();
    for raw in text.split([',', '\n', ';']) {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        let mapping = match token.split_once(':') {
            Some((h, c)) => {
                if c.contains(':') {
                    return Err(ValidationError::InvalidPortMapping(token.to_string()));
                }
                let host: u16 = h
                    .trim()
                    .parse()
                    .map_err(|_| ValidationError::InvalidPortMapping(token.to_string()))?;
                let container: u16 = c
                    .trim()
                    .parse()
                    .map_err(|_| ValidationError::InvalidPortMapping(token.to_string()))?;
                PortMapping { host, container }
            }
            None => {
                let port: u16 = token
                    .parse()
                    .map_err(|_| ValidationError::InvalidPortMapping(token.to_string()))?;
                PortMapping {
                    host: port,
                    container: port,
                }
            }
        };
        out.push(mapping);
    }
    validate_ports(&out)?;
    Ok(out)
}

/// Formats port mappings for UI text inputs (`"9000:9000, 9001:9001"`).
pub fn format_port_mappings(ports: &[PortMapping]) -> String {
    ports
        .iter()
        .map(|p| format!("{}:{}", p.host, p.container))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Parses multi-line `KEY=VALUE` environment variables (blank lines and `#` comments are skipped).
pub fn parse_env_lines(text: &str) -> Result<Vec<EnvVar>, ValidationError> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(ValidationError::InvalidEnvLine(line.to_string()));
        };
        let env = EnvVar {
            key: k.trim().to_string(),
            value: v.to_string(),
        };
        validate_env(&env)?;
        out.push(env);
    }
    Ok(out)
}

/// Formats environment variables as multi-line `KEY=VALUE` text.
pub fn format_env_lines(env: &[EnvVar]) -> String {
    env.iter()
        .map(|e| format!("{}={}", e.key, e.value))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Suggests a clean `ninho-<slug>` container name from an image name like `"getmeili/meilisearch:latest"`.
pub fn suggest_container_name(image: &str) -> String {
    let without_digest = image.split('@').next().unwrap_or(image);
    let repo = without_digest.rsplit('/').next().unwrap_or(without_digest);
    let base = repo.split(':').next().unwrap_or(repo);
    let mut slug = String::new();
    for c in base.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches(['-', '.', '_']);
    if slug.is_empty() {
        format!("{CONTAINER_PREFIX}service")
    } else if slug.starts_with(CONTAINER_PREFIX) {
        slug.chars().take(128).collect()
    } else {
        format!("{CONTAINER_PREFIX}{slug}").chars().take(128).collect()
    }
}

/// Pure builder for `docker run -d ...` arguments. Validates every field before emitting args.
pub fn build_run_args(spec: &RunSpec) -> Result<Vec<String>, ValidationError> {
    validate_container_name(&spec.container_name)?;
    validate_image(&spec.image)?;
    validate_ports(&spec.ports)?;
    if let Some(vol) = &spec.volume {
        validate_volume(vol)?;
    }
    for e in &spec.env {
        validate_env(e)?;
    }
    for a in &spec.extra_args {
        validate_extra_arg(a)?;
    }

    let mut args = vec![
        "run".to_string(),
        "-d".to_string(),
        "--name".to_string(),
        spec.container_name.clone(),
        "--label".to_string(),
        MANAGED_LABEL.to_string(),
    ];
    if spec.restart_unless_stopped {
        args.push("--restart".to_string());
        args.push("unless-stopped".to_string());
    }
    for p in &spec.ports {
        args.push("-p".to_string());
        if spec.bind_localhost_only {
            args.push(format!("127.0.0.1:{}:{}", p.host, p.container));
        } else {
            args.push(format!("{}:{}", p.host, p.container));
        }
    }
    for e in &spec.env {
        args.push("-e".to_string());
        args.push(format!("{}={}", e.key, e.value));
    }
    if let Some(vol) = &spec.volume {
        args.push("-v".to_string());
        args.push(format!("{}:{}", vol.host_path.trim(), vol.container_path.trim()));
    }
    args.push(spec.image.clone());
    args.extend(spec.extra_args.iter().cloned());
    Ok(args)
}

/// Pure builder for `docker start <id_or_name>`.
pub fn build_start_args(id_or_name: &str) -> Result<Vec<String>, ValidationError> {
    validate_container_ref(id_or_name)?;
    Ok(vec!["start".to_string(), id_or_name.to_string()])
}

/// Pure builder for `docker stop <id_or_name>`.
pub fn build_stop_args(id_or_name: &str) -> Result<Vec<String>, ValidationError> {
    validate_container_ref(id_or_name)?;
    Ok(vec!["stop".to_string(), id_or_name.to_string()])
}

/// Pure builder for `docker rm [-f] <id_or_name>`.
pub fn build_remove_args(id_or_name: &str, force: bool) -> Result<Vec<String>, ValidationError> {
    validate_container_ref(id_or_name)?;
    let mut args = vec!["rm".to_string()];
    if force {
        args.push("-f".to_string());
    }
    args.push(id_or_name.to_string());
    Ok(args)
}

/// Formats `docker <args...>` for display in the UI preview (quotes args with spaces).
pub fn format_command_preview(args: &[String]) -> String {
    let mut parts = Vec::with_capacity(args.len() + 1);
    parts.push("docker".to_string());
    for a in args {
        if a.contains(char::is_whitespace) || a.contains('"') {
            parts.push(format!("\"{}\"", a.replace('"', "\\\"")));
        } else {
            parts.push(a.clone());
        }
    }
    parts.join(" ")
}

/// `"0.0.0.0:8080->80/tcp, :::8080->80/tcp, 5432/tcp"` -> the published ports (the unpublished `"5432/tcp"` is skipped).
/// Ranges (`"0.0.0.0:8000-8002->8000-8002/tcp"`) become one entry per port.
pub fn parse_ports(text: &str) -> Vec<Published> {
    let mut out = Vec::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let Some((left, right)) = part.split_once("->") else { continue };
        let (cports, proto) = right.split_once('/').unwrap_or((right, "tcp"));
        // Left: "0.0.0.0:8080", ":::8080", "[::1]:8080", "127.0.0.1:8000-8002" (an address and a port or a range).
        let Some((ip, hports)) = left.rsplit_once(':') else { continue };
        let (Some(h), Some(c)) = (range(hports), range(cports)) else { continue };
        for (i, hp) in (h.0..=h.1).enumerate() {
            let cp = c.0.saturating_add(i as u16).min(c.1.max(c.0));
            out.push(Published {
                host_ip: ip.trim_matches(['[', ']']).to_string(),
                host_port: hp,
                container_port: cp,
                proto: proto.to_string(),
            });
        }
    }
    out
}

/// `"8080"` -> `(8080, 8080)`; `"8000-8002"` -> `(8000, 8002)`.
fn range(t: &str) -> Option<(u16, u16)> {
    match t.split_once('-') {
        Some((a, b)) => {
            let (a, b) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
            (a <= b).then_some((a, b))
        }
        None => t.trim().parse().ok().map(|p| (p, p)),
    }
}

/// The output of `docker ps --format "{{json .}}"` (or `docker ps -a`): one JSON object per line.
/// Lines that are not JSON are ignored.
pub fn parse_ps(text: &str) -> Vec<Container> {
    text.lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l.trim()).ok())
        .filter_map(|v| {
            let text = |k: &str| v[k].as_str().unwrap_or("").to_string();
            let id = text("ID");
            if id.is_empty() {
                return None;
            }
            // A container can have several names ("a,b"): the first one.
            let name = text("Names").split(',').next().unwrap_or("").to_string();
            Some(Container {
                id,
                name,
                image: text("Image"),
                ports: parse_ports(&text("Ports")),
                state: text("State"),
                status: text("Status"),
            })
        })
        .collect()
}

/// Classifies the result of `docker info --format "{{.ServerVersion}}"` into an `Availability`.
pub fn classify_info_output(success: bool, stdout: &str, stderr: &str) -> Availability {
    if success {
        let version = stdout.trim().lines().next().unwrap_or("").trim().to_string();
        return Availability::Available { version };
    }
    let detail = stderr
        .trim()
        .lines()
        .next()
        .or_else(|| stdout.trim().lines().next())
        .unwrap_or("")
        .trim()
        .to_string();
    Availability::DaemonStopped { detail }
}

enum ExecResult {
    Output(Output),
    NotFound,
    SpawnErr(String),
    TimedOut,
}

fn exec_docker(args: &[String], limit: Duration) -> ExecResult {
    let mut c = Command::new("docker");
    c.args(args);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    hide_window(&mut c);
    let child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) if e.kind() == ErrorKind::NotFound => return ExecResult::NotFound,
        Err(e) => return ExecResult::SpawnErr(e.to_string()),
    };
    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    match rx.recv_timeout(limit) {
        Ok(Ok(o)) => ExecResult::Output(o),
        Ok(Err(e)) => ExecResult::SpawnErr(e.to_string()),
        Err(_) => {
            let _ = ports::kill(pid);
            ExecResult::TimedOut
        }
    }
}

fn command_error(res: ExecResult) -> Result<Output, String> {
    match res {
        ExecResult::Output(o) if o.status.success() => Ok(o),
        ExecResult::Output(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            let out = String::from_utf8_lossy(&o.stdout).trim().to_string();
            Err(if !err.is_empty() {
                err
            } else if !out.is_empty() {
                out
            } else {
                format!("docker exited with status {}", o.status)
            })
        }
        ExecResult::NotFound => Err("docker is not installed or not on PATH".into()),
        ExecResult::SpawnErr(e) => Err(format!("could not run docker: {e}")),
        ExecResult::TimedOut => Err("docker did not answer".into()),
    }
}

/// Checks whether Docker is installed and its daemon is answering (3 seconds at most).
/// Safe to call from a background thread; never blocks the UI thread if called asynchronously.
pub fn availability() -> Availability {
    let args = vec![
        "info".to_string(),
        "--format".to_string(),
        "{{.ServerVersion}}".to_string(),
    ];
    match exec_docker(&args, Duration::from_secs(3)) {
        ExecResult::Output(o) => classify_info_output(
            o.status.success(),
            &String::from_utf8_lossy(&o.stdout),
            &String::from_utf8_lossy(&o.stderr),
        ),
        ExecResult::NotFound => Availability::NotInstalled,
        ExecResult::SpawnErr(detail) => Availability::DaemonStopped { detail },
        ExecResult::TimedOut => Availability::Timeout,
    }
}

/// Running containers; empty when Docker is missing, stopped or slow (4 seconds at most).
pub fn running() -> Vec<Container> {
    let args = vec![
        "ps".to_string(),
        "--format".to_string(),
        "{{json .}}".to_string(),
    ];
    match exec_docker(&args, Duration::from_secs(4)) {
        ExecResult::Output(o) if o.status.success() => parse_ps(&String::from_utf8_lossy(&o.stdout)),
        _ => Vec::new(),
    }
}

/// All containers (running and stopped), via `docker ps -a --format "{{json .}}"` (4 seconds at most).
pub fn list_all() -> Result<Vec<Container>, String> {
    let args = vec![
        "ps".to_string(),
        "-a".to_string(),
        "--format".to_string(),
        "{{json .}}".to_string(),
    ];
    let o = command_error(exec_docker(&args, Duration::from_secs(4)))?;
    Ok(parse_ps(&String::from_utf8_lossy(&o.stdout)))
}

/// Launches a new detached container from `spec`, returning the container ID on success.
/// Uses a generous timeout (180s) because Docker may pull the image on first run.
pub fn run(spec: &RunSpec) -> Result<String, String> {
    let args = build_run_args(spec).map_err(|e| e.to_string())?;
    let o = command_error(exec_docker(&args, Duration::from_secs(180)))?;
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// `docker start <id_or_name>`: starts a stopped container.
pub fn start(id_or_name: &str) -> Result<(), String> {
    let args = build_start_args(id_or_name).map_err(|e| e.to_string())?;
    command_error(exec_docker(&args, Duration::from_secs(30))).map(|_| ())
}

/// `docker stop <id>`; the container is stopped, not deleted.
pub fn stop(id: &str) -> Result<(), String> {
    let args = build_stop_args(id).map_err(|e| e.to_string())?;
    command_error(exec_docker(&args, Duration::from_secs(40))).map(|_| ())
}

/// `docker rm [-f] <id_or_name>`: removes a container.
pub fn remove(id_or_name: &str, force: bool) -> Result<(), String> {
    let args = build_remove_args(id_or_name, force).map_err(|e| e.to_string())?;
    command_error(exec_docker(&args, Duration::from_secs(30))).map(|_| ())
}

/// Programs Windows reports for a published port of Docker (Docker Desktop's backend and WSL's relay).
pub fn is_relay(program: &str) -> bool {
    let p = program.to_ascii_lowercase();
    p.contains("docker") || p == "wslrelay.exe" || p == "vpnkit.exe" || p == "wslhost.exe"
}

/// The container that publishes a host port, if any.
pub fn owner(list: &[Container], port: u16) -> Option<&Container> {
    list.iter()
        .find(|c| c.ports.iter().any(|p| p.host_port == port && p.proto == "tcp"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_mapping_text() {
        let p = parse_ports("0.0.0.0:8080->80/tcp, :::8080->80/tcp");
        assert_eq!(p.len(), 2);
        assert_eq!(
            p[0],
            Published {
                host_ip: "0.0.0.0".into(),
                host_port: 8080,
                container_port: 80,
                proto: "tcp".into()
            }
        );
        assert_eq!(p[1].host_ip, "::");
        assert_eq!(p[1].host_port, 8080);
    }

    #[test]
    fn unpublished_ports_ranges_and_loopback() {
        let p = parse_ports("127.0.0.1:5433->5432/tcp, 6379/tcp, [::1]:9000->9000/udp");
        assert_eq!(p.len(), 2);
        assert_eq!(
            (p[0].host_ip.as_str(), p[0].host_port, p[0].container_port),
            ("127.0.0.1", 5433, 5432)
        );
        assert_eq!((p[1].host_ip.as_str(), p[1].proto.as_str()), ("::1", "udp"));
        let r = parse_ports("0.0.0.0:8000-8002->9000-9002/tcp");
        assert_eq!(
            r.iter().map(|x| (x.host_port, x.container_port)).collect::<Vec<_>>(),
            vec![(8000, 9000), (8001, 9001), (8002, 9002)]
        );
        assert!(parse_ports("").is_empty());
        assert!(parse_ports("garbage->x/tcp").is_empty());
    }

    const PS: &str = concat!(
        r#"{"Command":"\"/docker-entrypoint.…\"","ID":"3f1c2d9a7b10","Image":"nginx:alpine","Names":"web","Ports":"0.0.0.0:8080->80/tcp, :::8080->80/tcp","State":"running","Status":"Up 2 hours"}"#,
        "\n",
        r#"{"ID":"aa11bb22cc33","Image":"postgres:17","Names":"ninho-postgres,legacy-alias","Ports":"127.0.0.1:5433->5432/tcp","State":"running","Status":"Up 5 minutes"}"#,
        "\n",
        r#"{"ID":"dd44ee55ff66","Image":"minio/minio:latest","Names":"ninho-minio","Ports":"127.0.0.1:9000->9000/tcp, 127.0.0.1:9001->9001/tcp","State":"exited","Status":"Exited (0) 3 minutes ago"}"#,
        "\n",
        "not json at all\n",
    );

    #[test]
    fn docker_ps_json() {
        let list = parse_ps(PS);
        assert_eq!(list.len(), 3);
        assert_eq!(list[0].name, "web");
        assert_eq!(list[0].label(), "Docker: web (nginx:alpine)");
        assert!(list[0].is_running());
        assert!(!list[0].is_ninho());
        assert_eq!(list[0].web_port(), Some(8080));

        assert_eq!(list[1].name, "ninho-postgres");
        assert!(list[1].is_running());
        assert!(list[1].is_ninho());
        assert_eq!(list[1].tcp_host_ports(), vec![5433]);

        assert_eq!(list[2].name, "ninho-minio");
        assert!(!list[2].is_running());
        assert!(list[2].is_ninho());
        assert_eq!(list[2].web_port(), Some(9001));

        assert_eq!(owner(&list, 8080).map(|c| c.id.as_str()), Some("3f1c2d9a7b10"));
        assert_eq!(owner(&list, 5433).map(|c| c.name.as_str()), Some("ninho-postgres"));
        assert!(owner(&list, 5432).is_none());
    }

    #[test]
    fn docker_relay_programs() {
        assert!(is_relay("com.docker.backend.exe"));
        assert!(is_relay("wslrelay.exe"));
        assert!(!is_relay("mysqld.exe"));
    }

    #[test]
    fn all_presets_are_valid_and_prefixed() {
        let mut keys = HashSet::new();
        let mut names = HashSet::new();
        assert!(PRESETS.len() >= 7);
        for p in PRESETS {
            assert!(keys.insert(p.key), "duplicate preset key {}", p.key);
            assert!(names.insert(p.container_name), "duplicate container name {}", p.container_name);
            assert!(
                p.container_name.starts_with(CONTAINER_PREFIX),
                "preset {} must use ninho- prefix",
                p.key
            );
            assert!(!p.description_en.is_empty());
            assert!(!p.description_pt.is_empty());
            let spec = p.to_spec();
            let args = build_run_args(&spec).unwrap_or_else(|e| panic!("preset {} invalid: {e}", p.key));
            assert_eq!(args[0], "run");
            assert_eq!(args[1], "-d");
            assert!(args.contains(&p.image.to_string()));
            assert!(args.contains(&p.container_name.to_string()));
        }
        assert_eq!(preset("postgres").map(|p| p.image), Some("postgres:17-alpine"));
        assert!(preset("unknown").is_none());
    }

    #[test]
    fn build_run_args_for_postgres_and_minio_and_custom() {
        let pg = preset("postgres").unwrap().to_spec();
        let args = build_run_args(&pg).unwrap();
        assert_eq!(
            args,
            vec![
                "run",
                "-d",
                "--name",
                "ninho-postgres",
                "--label",
                "managed-by=ninho",
                "-p",
                "127.0.0.1:5432:5432",
                "-e",
                "POSTGRES_USER=postgres",
                "-e",
                "POSTGRES_PASSWORD=ninho",
                "-e",
                "POSTGRES_DB=ninho",
                "postgres:17-alpine",
            ]
        );

        let minio = preset("minio").unwrap().to_spec();
        let m_args = build_run_args(&minio).unwrap();
        assert!(m_args.ends_with(&[
            "minio/minio:latest".to_string(),
            "server".to_string(),
            "/data".to_string(),
            "--console-address".to_string(),
            ":9001".to_string(),
        ]));

        let custom = RunSpec {
            image: "ghcr.io/owner/app-api:v1.2.3".into(),
            container_name: "ninho-custom_api.1".into(),
            ports: vec![PortMapping { host: 8081, container: 8080 }],
            bind_localhost_only: false,
            volume: Some(VolumeMount {
                host_path: r"C:\Ninho\data\custom".into(),
                container_path: "/var/data".into(),
            }),
            env: vec![EnvVar { key: "APP_ENV".into(), value: "local=1".into() }],
            extra_args: vec!["--verbose".into()],
            restart_unless_stopped: true,
        };
        let c_args = build_run_args(&custom).unwrap();
        assert_eq!(
            c_args,
            vec![
                "run",
                "-d",
                "--name",
                "ninho-custom_api.1",
                "--label",
                "managed-by=ninho",
                "--restart",
                "unless-stopped",
                "-p",
                "8081:8080",
                "-e",
                "APP_ENV=local=1",
                "-v",
                r"C:\Ninho\data\custom:/var/data",
                "ghcr.io/owner/app-api:v1.2.3",
                "--verbose",
            ]
        );
    }

    #[test]
    fn rejects_injection_and_invalid_inputs() {
        // Container names: flag injection, spaces, shell metachars, leading dot/dash.
        assert!(matches!(validate_container_name(""), Err(ValidationError::EmptyContainerName)));
        for bad in ["-privileged", "--rm", ".hidden", "_under", "a b", "db;rm -rf /", "db$(id)", "db|cat", "a/b"] {
            assert!(
                validate_container_name(bad).is_err(),
                "should reject container name: {bad}"
            );
        }
        assert!(validate_container_name("ninho-postgres_17.2").is_ok());

        // Images: flag injection, shell metachars, path traversal, bad tag/digest.
        assert!(matches!(validate_image(""), Err(ValidationError::EmptyImage)));
        for bad in [
            "--privileged",
            "-v",
            "nginx alpine",
            "nginx:alpine;whoami",
            "nginx$(id)",
            "repo//img",
            "../evil:latest",
            "nginx:",
            "nginx:-badtag",
            "nginx:.badtag",
            "nginx@sha256:nothex!",
            "nginx@sha256:1234",
            "nginx@bad",
            "repo/img:a:b",
        ] {
            assert!(validate_image(bad).is_err(), "should reject image: {bad}");
        }
        for good in [
            "postgres:17-alpine",
            "localhost:5000/my-org/service_1:v2.0",
            "ghcr.io/getmeili/meilisearch:v1.12",
            "nginx@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        ] {
            assert!(validate_image(good).is_ok(), "should accept image: {good}");
        }

        // Ports: zero and duplicates.
        assert!(matches!(
            validate_ports(&[PortMapping { host: 0, container: 80 }]),
            Err(ValidationError::ZeroPort { host: 0, container: 80 })
        ));
        assert!(matches!(
            validate_ports(&[
                PortMapping { host: 8080, container: 80 },
                PortMapping { host: 8080, container: 81 },
            ]),
            Err(ValidationError::DuplicateHostPort(8080))
        ));

        // Env vars: bad keys, control chars in values.
        assert!(validate_env(&EnvVar { key: "1ABC".into(), value: "x".into() }).is_err());
        assert!(validate_env(&EnvVar { key: "A-B".into(), value: "x".into() }).is_err());
        assert!(validate_env(&EnvVar { key: "A=B".into(), value: "x".into() }).is_err());
        assert!(validate_env(&EnvVar { key: "OK_KEY".into(), value: "line1\nline2".into() }).is_err());
        assert!(validate_env(&EnvVar { key: "OK_KEY".into(), value: "a=b:c".into() }).is_ok());

        // Volumes: option injection via colon, traversal, relative container path, leading dash.
        assert!(validate_volume(&VolumeMount {
            host_path: r"C:\data:ro".into(),
            container_path: "/data".into(),
        })
        .is_err());
        assert!(validate_volume(&VolumeMount {
            host_path: "/tmp/a:ro".into(),
            container_path: "/data".into(),
        })
        .is_err());
        assert!(validate_volume(&VolumeMount {
            host_path: r"C:\data\..\secret".into(),
            container_path: "/data".into(),
        })
        .is_err());
        assert!(validate_volume(&VolumeMount {
            host_path: "-v".into(),
            container_path: "/data".into(),
        })
        .is_err());
        assert!(validate_volume(&VolumeMount {
            host_path: r"C:\Ninho\data".into(),
            container_path: "relative/path".into(),
        })
        .is_err());
        assert!(validate_volume(&VolumeMount {
            host_path: r"C:\Ninho\data".into(),
            container_path: "/var/lib/postgresql/data".into(),
        })
        .is_ok());
        assert!(validate_volume(&VolumeMount {
            host_path: "/home/dev/pgdata".into(),
            container_path: "/var/lib/postgresql/data".into(),
        })
        .is_ok());
    }

    #[test]
    fn lifecycle_arg_builders_reject_flags() {
        assert_eq!(build_start_args("ninho-redis").unwrap(), vec!["start", "ninho-redis"]);
        assert_eq!(build_stop_args("3f1c2d9a7b10").unwrap(), vec!["stop", "3f1c2d9a7b10"]);
        assert_eq!(build_remove_args("ninho-redis", false).unwrap(), vec!["rm", "ninho-redis"]);
        assert_eq!(build_remove_args("ninho-redis", true).unwrap(), vec!["rm", "-f", "ninho-redis"]);

        assert!(build_start_args("--help").is_err());
        assert!(build_stop_args("-t").is_err());
        assert!(build_remove_args("-f", false).is_err());
        assert!(build_remove_args("bad name", true).is_err());
    }

    #[test]
    fn parse_ports_env_and_name_suggestions() {
        let pm = parse_port_mappings("5432:5432, 8080:80\n6379").unwrap();
        assert_eq!(
            pm,
            vec![
                PortMapping { host: 5432, container: 5432 },
                PortMapping { host: 8080, container: 80 },
                PortMapping { host: 6379, container: 6379 },
            ]
        );
        assert_eq!(format_port_mappings(&pm), "5432:5432, 8080:80, 6379:6379");
        assert!(parse_port_mappings("").unwrap().is_empty());
        assert!(parse_port_mappings("80:80:80").is_err());
        assert!(parse_port_mappings("abc").is_err());
        assert!(parse_port_mappings("0:80").is_err());

        let envs = parse_env_lines("# comment\n\nFOO=bar\nCONN=postgres://a:b@h/db?ssl=0\n").unwrap();
        assert_eq!(envs.len(), 2);
        assert_eq!(envs[0], EnvVar { key: "FOO".into(), value: "bar".into() });
        assert_eq!(envs[1].value, "postgres://a:b@h/db?ssl=0");
        assert_eq!(format_env_lines(&envs), "FOO=bar\nCONN=postgres://a:b@h/db?ssl=0");
        assert!(parse_env_lines("NO_EQUALS").is_err());

        assert_eq!(suggest_container_name("postgres:17-alpine"), "ninho-postgres");
        assert_eq!(suggest_container_name("getmeili/meilisearch:latest"), "ninho-meilisearch");
        assert_eq!(suggest_container_name("ninho-custom:1"), "ninho-custom");
        assert_eq!(suggest_container_name("!!!"), "ninho-service");
    }

    #[test]
    fn classify_availability_and_preview() {
        assert_eq!(
            classify_info_output(true, "27.5.1\n", ""),
            Availability::Available { version: "27.5.1".into() }
        );
        assert!(classify_info_output(true, "27.5.1", "").is_available());
        let stopped = classify_info_output(false, "", "Cannot connect to the Docker daemon\nMore details");
        assert!(!stopped.is_available());
        assert_eq!(
            stopped,
            Availability::DaemonStopped {
                detail: "Cannot connect to the Docker daemon".into()
            }
        );

        let preview = format_command_preview(&[
            "run".into(),
            "-d".into(),
            "-v".into(),
            r"C:\My Folder:/data".into(),
            "redis:7-alpine".into(),
        ]);
        assert_eq!(preview, r#"docker run -d -v "C:\My Folder:/data" redis:7-alpine"#);
    }
}
