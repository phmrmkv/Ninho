//! Local HTTPS for the .test sites: one private certificate authority made by Ninho, trusted by the OS trust store
//! (current user's Trusted Root on Windows, system trust store via `update-ca-certificates`/`update-ca-trust` on Linux,
//! System Keychain on macOS), and one certificate per site signed by it. Uses the openssl.exe that Apache Lounge ships
//! in <apache>\bin on Windows (or the system openssl on Unix), so nothing extra is installed.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::services::hide_window;
use crate::settings::Settings;

const CA_NAME: &str = "Ninho Local CA";
const CA_KEY: &str = "ninho-ca.key";
const CA_CRT: &str = "ninho-ca.crt";
const CA_SERIAL: &str = "ninho-ca.srl";
const CNF: &str = "ninho-openssl.cnf";
/// Re-issue a site certificate when it ends within this many seconds (30 days).
const RENEW_SECS: u64 = 30 * 24 * 3600;

/// Folder with the CA and site certificates: <root>\etc\ssl.
pub fn dir(s: &Settings) -> PathBuf {
    Path::new(&s.root).join("etc").join("ssl")
}

fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// A host goes into file names and into a config file, so only plain hostname characters are accepted.
fn host_ok(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 100
        && !host.starts_with(['.', '-'])
        && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_')
}

/// Our own minimal openssl config. The shipped openssl.cnf varies between builds (and may add extensions of its own
/// that clash with ours), so the same file is used everywhere via OPENSSL_CONF.
fn cnf_text() -> String {
    format!(
        "[req]\r\ndistinguished_name = dn\r\nx509_extensions = v3_ca\r\nprompt = no\r\n\r\n[dn]\r\nCN = {CA_NAME}\r\n\r\n[v3_ca]\r\nbasicConstraints = critical,CA:TRUE\r\nkeyUsage = critical,keyCertSign,cRLSign\r\nsubjectKeyIdentifier = hash\r\n"
    )
}

fn ensure_cnf(s: &Settings) -> Result<PathBuf, String> {
    let d = dir(s);
    std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    let f = d.join(CNF);
    let text = cnf_text();
    if std::fs::read_to_string(&f).ok().as_deref() != Some(text.as_str()) {
        std::fs::write(&f, text).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    Ok(f)
}

/// Run openssl with our config; Ok(stdout) on exit code 0, else Err(stderr).
fn run(openssl: &Path, cnf: &Path, args: &[&OsStr]) -> Result<String, String> {
    let mut c = Command::new(openssl);
    c.args(args).env("OPENSSL_CONF", cnf);
    // Next to its own folder so it finds nothing odd in the current directory.
    if let Some(p) = openssl.parent() {
        c.current_dir(p);
    }
    hide_window(&mut c);
    let out = c.output().map_err(|e| format!("{}: {e}", openssl.display()))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(format!("openssl: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

fn o(s: &str) -> &OsStr {
    OsStr::new(s)
}

/// Create Ninho's local certificate authority once (ninho-ca.key, ninho-ca.crt, 10 years, CN "Ninho Local CA").
pub fn ensure_ca(s: &Settings, openssl: &Path) -> Result<PathBuf, String> {
    let cnf = ensure_cnf(s)?;
    let d = dir(s);
    let (key, crt) = (d.join(CA_KEY), d.join(CA_CRT));
    // Both files or neither: a lone half is useless, and a new key means every site certificate is re-issued.
    if key.is_file() && crt.is_file() {
        return Ok(crt);
    }
    run(openssl, &cnf, &[o("genrsa"), o("-out"), key.as_os_str(), o("2048")])?;
    let made = run(
        openssl,
        &cnf,
        &[
            o("req"), o("-x509"), o("-new"), o("-nodes"), o("-sha256"), o("-days"), o("3650"),
            o("-key"), key.as_os_str(), o("-subj"), o(&format!("/CN={CA_NAME}")), o("-out"), crt.as_os_str(),
        ],
    );
    if let Err(e) = made {
        let _ = std::fs::remove_file(&crt);
        let _ = std::fs::remove_file(&key);
        return Err(e);
    }
    Ok(crt)
}

/// SHA-1 of the CA as Windows shows it, read with certutil (its label is translated, but always has "(sha1)").
#[cfg(windows)]
fn ca_thumbprint(crt: &Path) -> Option<String> {
    let mut c = Command::new("certutil");
    c.arg("-dump").arg(crt);
    hide_window(&mut c);
    let out = c.output().ok()?;
    parse_thumbprint(&String::from_utf8_lossy(&out.stdout))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn parse_thumbprint(dump: &str) -> Option<String> {
    let line = dump.lines().find(|l| l.to_ascii_lowercase().contains("(sha1)"))?;
    let hex: String = line.split_once(':')?.1.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    (hex.len() == 40).then(|| hex.to_ascii_uppercase())
}

/// Pure, cross-platform command builders, escaping and validation for Linux/macOS elevation
/// (system CA trust and `/etc/hosts` updates). Kept outside `#[cfg(unix)]` so the full test suite
/// verifies every Linux/macOS flow, injection guard and cancellation path on Windows too.
#[allow(dead_code)]
pub(crate) mod unix_ops {
    use super::CA_CRT;

    pub const DEBIAN_ANCHOR_DIR: &str = "/usr/local/share/ca-certificates";
    pub const FEDORA_ANCHOR_DIR: &str = "/etc/pki/ca-trust/source/anchors";
    pub const ARCH_ANCHOR_DIR: &str = "/etc/ca-certificates/trust-source/anchors";
    pub const MACOS_SYSTEM_KEYCHAIN: &str = "/Library/Keychains/System.keychain";

    /// A word for POSIX `sh`: in single quotes, with any single quote closed, escaped and reopened.
    pub fn sh_quote(s: &str) -> String {
        format!("'{}'", s.replace('\'', "'\\''"))
    }

    /// Escapes a string for embedding inside an AppleScript double-quoted string literal (`"..."`).
    pub fn applescript_escape(s: &str) -> String {
        let mut out = String::with_capacity(s.len() + 8);
        for ch in s.chars() {
            match ch {
                '\\' => out.push_str("\\\\"),
                '"' => out.push_str("\\\""),
                '\r' => out.push_str("\\r"),
                '\n' => out.push_str("\\n"),
                '\t' => out.push_str("\\t"),
                '\0' => {}
                c => out.push(c),
            }
        }
        out
    }

    /// Rejects empty paths and any NUL or control characters before passing a path to elevated commands.
    pub fn validate_unix_path(path: &str) -> Result<&str, String> {
        if path.is_empty() {
            return Err("Path cannot be empty".into());
        }
        if path.chars().any(|c| c == '\0' || c.is_control()) {
            return Err("Path contains forbidden control characters".into());
        }
        Ok(path)
    }

    /// Validates a certificate path passed to `install` or macOS `security`: non-empty, no control
    /// characters, and must not start with `-` (cannot be interpreted as a CLI flag).
    pub fn validate_cert_path(path: &str) -> Result<&str, String> {
        let p = validate_unix_path(path)?;
        if p.starts_with('-') {
            return Err("Certificate path cannot start with '-'".into());
        }
        Ok(p)
    }

    /// Validates a target hosts path (e.g. `/etc/hosts`): absolute path, no control characters,
    /// and no `..` traversal segments.
    pub fn validate_hosts_target(hosts: &str) -> Result<&str, String> {
        let h = validate_unix_path(hosts)?;
        if !h.starts_with('/') {
            return Err("Hosts path must be absolute".into());
        }
        if h.split('/').any(|seg| seg == "..") {
            return Err("Hosts path cannot contain '..' segments".into());
        }
        Ok(h)
    }

    /// Builds `do shell script "<escaped>" with administrator privileges` after rejecting control chars.
    pub fn applescript_admin_shell(shell_cmd: &str) -> Result<String, String> {
        if shell_cmd.is_empty() || shell_cmd.chars().any(|c| c == '\0' || c.is_control()) {
            return Err("Command is empty or contains forbidden control characters".into());
        }
        Ok(format!(
            "do shell script \"{}\" with administrator privileges",
            applescript_escape(shell_cmd)
        ))
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ElevationTool {
        Pkexec,
        Osascript,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum ElevationOutcome {
        Succeeded,
        Cancelled,
        Unavailable,
        Failed(String),
    }

    /// Classifies the exit status and stderr of `pkexec` or `osascript` so cancellation, missing
    /// graphical agents, and real errors produce clean, actionable fallbacks.
    pub fn classify_elevation_output(
        tool: ElevationTool,
        exit_code: Option<i32>,
        stderr: &str,
    ) -> ElevationOutcome {
        if exit_code == Some(0) {
            return ElevationOutcome::Succeeded;
        }
        let trimmed = stderr.trim();
        let lower = trimmed.to_ascii_lowercase();
        match tool {
            ElevationTool::Pkexec => {
                if exit_code == Some(126)
                    || lower.contains("dismissed")
                    || lower.contains("request dismissed")
                    || lower.contains("canceled")
                    || lower.contains("cancelled")
                {
                    ElevationOutcome::Cancelled
                } else if exit_code == Some(127)
                    || lower.contains("no authentication agent")
                    || lower.contains("cannot open display")
                    || lower.contains("not found")
                {
                    ElevationOutcome::Unavailable
                } else {
                    ElevationOutcome::Failed(trimmed.to_string())
                }
            }
            ElevationTool::Osascript => {
                if lower.contains("user canceled")
                    || lower.contains("user cancelled")
                    || lower.contains("(-128)")
                {
                    ElevationOutcome::Cancelled
                } else if lower.contains("no user interaction allowed")
                    || lower.contains("(-1713)")
                {
                    ElevationOutcome::Unavailable
                } else {
                    ElevationOutcome::Failed(trimmed.to_string())
                }
            }
        }
    }

    /// Supported Linux system CA trust mechanisms.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum LinuxCaStore {
        /// Debian / Ubuntu / Alpine: `/usr/local/share/ca-certificates/ninho-ca.crt` + `update-ca-certificates`.
        Debian {
            anchor_dir: String,
            update_cmd: String,
        },
        /// Fedora / RHEL (`/etc/pki/ca-trust/source/anchors`) or Arch (`/etc/ca-certificates/trust-source/anchors`)
        /// + `update-ca-trust extract`.
        TrustExtract {
            anchor_dir: String,
            update_cmd: String,
        },
    }

    impl LinuxCaStore {
        pub fn anchor_dir(&self) -> &str {
            match self {
                Self::Debian { anchor_dir, .. } | Self::TrustExtract { anchor_dir, .. } => anchor_dir,
            }
        }

        pub fn update_cmd(&self) -> &str {
            match self {
                Self::Debian { update_cmd, .. } | Self::TrustExtract { update_cmd, .. } => update_cmd,
            }
        }

        pub fn target_cert_path(&self) -> String {
            format!("{}/{CA_CRT}", self.anchor_dir().trim_end_matches('/'))
        }

        /// Shell script executed as root via `pkexec sh -c <script>` (single password prompt).
        pub fn pkexec_shell_command(&self, cert_path: &str) -> Result<String, String> {
            let cert = validate_cert_path(cert_path)?;
            let anchor = validate_unix_path(self.anchor_dir())?;
            let update = validate_unix_path(self.update_cmd())?;
            let target = self.target_cert_path();
            match self {
                Self::Debian { .. } => Ok(format!(
                    "mkdir -p {} && install -m 644 -- {} {} && {}",
                    sh_quote(anchor),
                    sh_quote(cert),
                    sh_quote(&target),
                    sh_quote(update),
                )),
                Self::TrustExtract { .. } => Ok(format!(
                    "mkdir -p {} && install -m 644 -- {} {} && {} extract",
                    sh_quote(anchor),
                    sh_quote(cert),
                    sh_quote(&target),
                    sh_quote(update),
                )),
            }
        }

        /// Arguments passed directly to `pkexec` (`pkexec sh -c <script>`).
        pub fn pkexec_args(&self, cert_path: &str) -> Result<Vec<String>, String> {
            Ok(vec!["sh".into(), "-c".into(), self.pkexec_shell_command(cert_path)?])
        }

        /// Copy-pasteable `sudo` command shown if `pkexec` is unavailable or cancelled.
        pub fn sudo_fallback_command(&self, cert_path: &str) -> Result<String, String> {
            let cert = validate_cert_path(cert_path)?;
            let target = self.target_cert_path();
            match self {
                Self::Debian { .. } => Ok(format!(
                    "sudo install -m 644 -- {} {} && sudo update-ca-certificates",
                    sh_quote(cert),
                    sh_quote(&target),
                )),
                Self::TrustExtract { .. } => Ok(format!(
                    "sudo install -m 644 -- {} {} && sudo update-ca-trust extract",
                    sh_quote(cert),
                    sh_quote(&target),
                )),
            }
        }
    }

    /// Detects the active Linux CA trust flow using injectable binary/directory probes.
    pub fn detect_linux_ca_store<F, D>(find_bin: F, dir_exists: D) -> Option<LinuxCaStore>
    where
        F: Fn(&str) -> Option<String>,
        D: Fn(&str) -> bool,
    {
        if let Some(cmd) = find_bin("update-ca-certificates")
            && dir_exists(DEBIAN_ANCHOR_DIR)
        {
            return Some(LinuxCaStore::Debian {
                anchor_dir: DEBIAN_ANCHOR_DIR.into(),
                update_cmd: cmd,
            });
        }
        if let Some(cmd) = find_bin("update-ca-trust") {
            if dir_exists(FEDORA_ANCHOR_DIR) {
                return Some(LinuxCaStore::TrustExtract {
                    anchor_dir: FEDORA_ANCHOR_DIR.into(),
                    update_cmd: cmd,
                });
            }
            if dir_exists(ARCH_ANCHOR_DIR) {
                return Some(LinuxCaStore::TrustExtract {
                    anchor_dir: ARCH_ANCHOR_DIR.into(),
                    update_cmd: cmd,
                });
            }
            if dir_exists("/etc/pki/ca-trust") {
                return Some(LinuxCaStore::TrustExtract {
                    anchor_dir: FEDORA_ANCHOR_DIR.into(),
                    update_cmd: cmd,
                });
            }
            if dir_exists("/etc/ca-certificates/trust-source") {
                return Some(LinuxCaStore::TrustExtract {
                    anchor_dir: ARCH_ANCHOR_DIR.into(),
                    update_cmd: cmd,
                });
            }
        }
        if let Some(cmd) = find_bin("update-ca-certificates") {
            return Some(LinuxCaStore::Debian {
                anchor_dir: DEBIAN_ANCHOR_DIR.into(),
                update_cmd: cmd,
            });
        }
        None
    }

    /// Compares two PEM certificates ignoring CRLF/LF and outer whitespace differences.
    pub fn pem_matches(a: &[u8], b: &[u8]) -> bool {
        let norm = |bytes: &[u8]| -> String {
            String::from_utf8_lossy(bytes).replace("\r\n", "\n").trim().to_string()
        };
        let (na, nb) = (norm(a), norm(b));
        !na.is_empty() && na.contains("BEGIN CERTIFICATE") && na == nb
    }

    /// macOS shell command to trust `cert_path` in the System Keychain.
    pub fn macos_trust_ca_shell_command(cert_path: &str) -> Result<String, String> {
        let cert = validate_cert_path(cert_path)?;
        Ok(format!(
            "security add-trusted-cert -d -r trustRoot -k {MACOS_SYSTEM_KEYCHAIN} {}",
            sh_quote(cert)
        ))
    }

    /// macOS AppleScript snippet to trust `cert_path` with native administrator prompt.
    pub fn macos_trust_ca_applescript(cert_path: &str) -> Result<String, String> {
        let sh = macos_trust_ca_shell_command(cert_path)?;
        applescript_admin_shell(&sh)
    }

    /// macOS manual `sudo` fallback command for trusting `cert_path`.
    pub fn macos_trust_ca_sudo_fallback(cert_path: &str) -> Result<String, String> {
        Ok(format!("sudo {}", macos_trust_ca_shell_command(cert_path)?))
    }

    /// Formats a clear user-facing error with the manual `sudo` fallback for `trust_ca`.
    pub fn format_trust_ca_failure(outcome: &ElevationOutcome, sudo_cmd: &str) -> String {
        match outcome {
            ElevationOutcome::Cancelled => {
                format!("Authorization cancelled. To trust the CA manually, run: {sudo_cmd}")
            }
            ElevationOutcome::Unavailable => {
                format!("Graphical authorization is not available. Run in a terminal: {sudo_cmd}")
            }
            ElevationOutcome::Failed(detail) if !detail.is_empty() => {
                format!("Could not trust the CA ({detail}). Run in a terminal: {sudo_cmd}")
            }
            ElevationOutcome::Failed(_) => {
                format!("Could not trust the CA. Run in a terminal: {sudo_cmd}")
            }
            ElevationOutcome::Succeeded => {
                format!("The certificate was not added to the trust store. Run in a terminal: {sudo_cmd}")
            }
        }
    }

    /// Linux `pkexec` argv for installing a staged temp file into `/etc/hosts` with mode 0644
    /// (invokes `install` directly with no shell).
    pub fn linux_pkexec_hosts_args(
        install_bin: &str,
        staged_tmp: &str,
        hosts: &str,
    ) -> Result<Vec<String>, String> {
        let bin = validate_unix_path(install_bin)?;
        let src = validate_unix_path(staged_tmp)?;
        let dst = validate_hosts_target(hosts)?;
        Ok(vec![
            bin.into(),
            "-m".into(),
            "644".into(),
            "--".into(),
            src.into(),
            dst.into(),
        ])
    }

    /// macOS shell command to install a staged temp file into `/etc/hosts` with mode 0644.
    pub fn macos_hosts_shell_command(staged_tmp: &str, hosts: &str) -> Result<String, String> {
        let src = validate_unix_path(staged_tmp)?;
        let dst = validate_hosts_target(hosts)?;
        Ok(format!("install -m 644 -- {} {}", sh_quote(src), sh_quote(dst)))
    }

    /// macOS AppleScript snippet to install a staged temp file into `/etc/hosts` as administrator.
    pub fn macos_hosts_applescript(staged_tmp: &str, hosts: &str) -> Result<String, String> {
        let sh = macos_hosts_shell_command(staged_tmp, hosts)?;
        applescript_admin_shell(&sh)
    }

    /// Manual `sudo` fallback command for updating `/etc/hosts`.
    pub fn hosts_sudo_fallback_command(tmp_file: &str, hosts: &str) -> Result<String, String> {
        let src = validate_unix_path(tmp_file)?;
        let dst = validate_hosts_target(hosts)?;
        if dst == "/etc/hosts" {
            Ok(format!("sudo cp {} /etc/hosts", sh_quote(src)))
        } else {
            Ok(format!("sudo cp {} {}", sh_quote(src), sh_quote(dst)))
        }
    }

    /// Converts an elevation outcome into the `Result<bool, String>` contract expected by `sites.rs`:
    /// `Ok(true)` when updated, or `Err(sudo_cmd)` so the activity log shows the copy-pasteable `sudo` fallback.
    pub fn interpret_hosts_elevation(
        outcome: &ElevationOutcome,
        tmp_file: &str,
        hosts: &str,
    ) -> Result<bool, String> {
        match outcome {
            ElevationOutcome::Succeeded => Ok(true),
            ElevationOutcome::Cancelled
            | ElevationOutcome::Unavailable
            | ElevationOutcome::Failed(_) => Err(hosts_sudo_fallback_command(tmp_file, hosts)?),
        }
    }
}

/// Is the CA in the current user's Trusted Root store?
#[cfg(windows)]
pub fn ca_trusted(s: &Settings) -> bool {
    let crt = dir(s).join(CA_CRT);
    if !crt.is_file() {
        return false;
    }
    // By thumbprint when possible, so an older CA with the same name does not count.
    let what = ca_thumbprint(&crt).unwrap_or_else(|| CA_NAME.to_string());
    let mut c = Command::new("certutil");
    c.args(["-user", "-store", "Root", &what]);
    hide_window(&mut c);
    match c.output() {
        Ok(o) => o.status.success() && String::from_utf8_lossy(&o.stdout).to_ascii_lowercase().contains(&CA_NAME.to_ascii_lowercase()),
        Err(_) => false,
    }
}

/// Add the CA to the CURRENT USER's Trusted Root store. Windows shows its own confirmation dialog and this waits for
/// the answer. Only the user store, never the machine store, and nothing runs elevated.
#[cfg(windows)]
pub fn trust_ca(s: &Settings) -> Result<(), String> {
    let crt = dir(s).join(CA_CRT);
    if !crt.is_file() {
        return Err(format!("{}: not created yet", crt.display()));
    }
    let mut c = Command::new("certutil");
    c.args(["-user", "-addstore", "Root"]).arg(&crt);
    // Not hidden-window sensitive: the confirmation dialog is shown by Windows itself.
    hide_window(&mut c);
    let out = c.output().map_err(|e| format!("certutil: {e}"))?;
    if ca_trusted(s) {
        Ok(())
    } else {
        let msg = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Err(if msg.is_empty() { "The certificate was not added (confirmation refused?)".into() } else { msg })
    }
}

/// Finds a system administration binary on PATH or in standard Unix sbin/bin directories
/// (on Debian/Ubuntu, `/usr/sbin` is often omitted from non-root `$PATH`).
#[cfg(unix)]
fn find_system_bin(name: &str) -> Option<String> {
    if let Some(p) = crate::platform::find_on_path(name) {
        return Some(p.to_string_lossy().into_owned());
    }
    for dir in ["/usr/sbin", "/sbin", "/usr/bin", "/bin"] {
        let candidate = Path::new(dir).join(name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

/// Is Ninho's CA trusted by the system trust store (macOS System Keychain or Linux CA anchors)?
#[cfg(unix)]
pub fn ca_trusted(s: &Settings) -> bool {
    let crt = dir(s).join(CA_CRT);
    if !crt.is_file() {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        let cert_lossy = crt.to_string_lossy();
        let Ok(cert_path) = unix_ops::validate_cert_path(&cert_lossy) else {
            return false;
        };
        Command::new("security")
            .args(["verify-cert", "-c", cert_path, "-L"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|st| st.success())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let Ok(local_pem) = std::fs::read(&crt) else {
            return false;
        };
        let store = unix_ops::detect_linux_ca_store(find_system_bin, |d| Path::new(d).is_dir());
        let candidates: Vec<PathBuf> = match store {
            Some(st) => vec![PathBuf::from(st.target_cert_path())],
            None => vec![
                PathBuf::from(format!("{}/{CA_CRT}", unix_ops::DEBIAN_ANCHOR_DIR)),
                PathBuf::from(format!("{}/{CA_CRT}", unix_ops::FEDORA_ANCHOR_DIR)),
                PathBuf::from(format!("{}/{CA_CRT}", unix_ops::ARCH_ANCHOR_DIR)),
            ],
        };
        candidates.into_iter().any(|p| {
            std::fs::read(&p).is_ok_and(|installed| unix_ops::pem_matches(&local_pem, &installed))
        })
    }
}

/// Adds Ninho's local CA to the Linux or macOS system trust store using graphical elevation
/// (`pkexec` on Linux, `osascript` admin prompt on macOS) with a clear `sudo` fallback.
#[cfg(unix)]
pub fn trust_ca(s: &Settings) -> Result<(), String> {
    let crt = dir(s).join(CA_CRT);
    if !crt.is_file() {
        return Err(format!("{}: not created yet", crt.display()));
    }
    let cert_lossy = crt.to_string_lossy();
    let cert_path = unix_ops::validate_cert_path(&cert_lossy)?;

    #[cfg(target_os = "macos")]
    {
        let script = unix_ops::macos_trust_ca_applescript(cert_path)?;
        let sudo_cmd = unix_ops::macos_trust_ca_sudo_fallback(cert_path)?;
        let Some(osascript) = find_system_bin("osascript") else {
            return Err(unix_ops::format_trust_ca_failure(
                &unix_ops::ElevationOutcome::Unavailable,
                &sudo_cmd,
            ));
        };
        let out = match Command::new(osascript)
            .args(["-e", &script])
            .stdin(std::process::Stdio::null())
            .output()
        {
            Ok(o) => o,
            Err(_) => {
                return Err(unix_ops::format_trust_ca_failure(
                    &unix_ops::ElevationOutcome::Unavailable,
                    &sudo_cmd,
                ));
            }
        };
        let stderr = String::from_utf8_lossy(&out.stderr);
        let outcome = unix_ops::classify_elevation_output(
            unix_ops::ElevationTool::Osascript,
            out.status.code(),
            &stderr,
        );
        if outcome == unix_ops::ElevationOutcome::Succeeded {
            Ok(())
        } else {
            Err(unix_ops::format_trust_ca_failure(&outcome, &sudo_cmd))
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let Some(store) = unix_ops::detect_linux_ca_store(find_system_bin, |d| Path::new(d).is_dir()) else {
            return Err(format!(
                "No supported Linux CA trust tool found (update-ca-certificates or update-ca-trust). Install {} into your distribution's trust store manually.",
                crt.display()
            ));
        };
        let args = store.pkexec_args(cert_path)?;
        let sudo_cmd = store.sudo_fallback_command(cert_path)?;
        let Some(pkexec) = find_system_bin("pkexec") else {
            return Err(unix_ops::format_trust_ca_failure(
                &unix_ops::ElevationOutcome::Unavailable,
                &sudo_cmd,
            ));
        };
        let out = match Command::new(pkexec)
            .args(&args)
            .stdin(std::process::Stdio::null())
            .output()
        {
            Ok(o) => o,
            Err(_) => {
                return Err(unix_ops::format_trust_ca_failure(
                    &unix_ops::ElevationOutcome::Unavailable,
                    &sudo_cmd,
                ));
            }
        };
        let stderr = String::from_utf8_lossy(&out.stderr);
        let outcome = unix_ops::classify_elevation_output(
            unix_ops::ElevationTool::Pkexec,
            out.status.code(),
            &stderr,
        );
        if outcome == unix_ops::ElevationOutcome::Succeeded && ca_trusted(s) {
            Ok(())
        } else {
            Err(unix_ops::format_trust_ca_failure(&outcome, &sudo_cmd))
        }
    }
}

/// Extension file of a site certificate: the names the browser checks (SAN) and what the key may be used for.
fn ext_text(host: &str) -> String {
    format!(
        "authorityKeyIdentifier = keyid,issuer\r\nbasicConstraints = CA:FALSE\r\nkeyUsage = digitalSignature,keyEncipherment\r\nextendedKeyUsage = serverAuth\r\nsubjectAltName = @alt\r\n\r\n[alt]\r\nDNS.1 = {host}\r\nDNS.2 = *.{host}\r\nDNS.3 = localhost\r\nIP.1 = 127.0.0.1\r\n"
    )
}

fn modified(p: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Certificate for one site host (and *.host, localhost, 127.0.0.1), signed by the CA, 825 days. Re-issued only when
/// missing, older than the CA, or ending in less than 30 days.
pub fn ensure_site_cert(s: &Settings, openssl: &Path, host: &str) -> Result<(PathBuf, PathBuf), String> {
    if !host_ok(host) {
        return Err(format!("Invalid host name: {host}"));
    }
    let ca_crt = ensure_ca(s, openssl)?;
    let d = dir(s);
    let ca_key = d.join(CA_KEY);
    let (crt, key) = (d.join(format!("{host}.crt")), d.join(format!("{host}.key")));
    if crt.is_file() && key.is_file() {
        let newer_than_ca = match (modified(&crt), modified(&ca_crt)) {
            (Some(c), Some(a)) => c >= a,
            _ => true,
        };
        // -checkend exits 0 when the certificate is still valid after that many seconds.
        let cnf = ensure_cnf(s)?;
        let valid = run(openssl, &cnf, &[o("x509"), o("-checkend"), o(&RENEW_SECS.to_string()), o("-noout"), o("-in"), crt.as_os_str()]).is_ok();
        if newer_than_ca && valid {
            return Ok((crt, key));
        }
    }
    let cnf = ensure_cnf(s)?;
    let (csr, ext, serial) = (d.join(format!("{host}.csr")), d.join(format!("{host}.ext")), d.join(CA_SERIAL));
    std::fs::write(&ext, ext_text(host)).map_err(|e| format!("{}: {e}", ext.display()))?;
    let made = (|| {
        run(openssl, &cnf, &[o("genrsa"), o("-out"), key.as_os_str(), o("2048")])?;
        run(openssl, &cnf, &[o("req"), o("-new"), o("-key"), key.as_os_str(), o("-subj"), o(&format!("/CN={host}")), o("-out"), csr.as_os_str()])?;
        run(
            openssl,
            &cnf,
            &[
                o("x509"), o("-req"), o("-in"), csr.as_os_str(), o("-CA"), ca_crt.as_os_str(), o("-CAkey"), ca_key.as_os_str(),
                o("-CAserial"), serial.as_os_str(), o("-CAcreateserial"), o("-days"), o("825"), o("-sha256"),
                o("-extfile"), ext.as_os_str(), o("-out"), crt.as_os_str(),
            ],
        )
    })();
    // Scratch files go either way.
    let _ = std::fs::remove_file(&csr);
    let _ = std::fs::remove_file(&ext);
    if let Err(e) = made {
        let _ = std::fs::remove_file(&crt);
        return Err(e);
    }
    Ok((crt, key))
}

/// Apache vhost text for HTTPS on `port` (443) for a site dir and host, pointing at its cert/key (forward slashes).
pub fn apache_ssl_vhost(site_dir: &str, host: &str, port: u16, crt: &Path, key: &Path) -> String {
    let (crt, key) = (slash(crt), slash(key));
    format!(
        "<VirtualHost *:{port}> \r\n    DocumentRoot \"{site_dir}\"\r\n    ServerName {host}\r\n    ServerAlias *.{host}\r\n    SSLEngine on\r\n    SSLCertificateFile \"{crt}\"\r\n    SSLCertificateKeyFile \"{key}\"\r\n    <Directory \"{site_dir}\">\r\n        AllowOverride All\r\n        Require all granted\r\n    </Directory>\r\n</VirtualHost>\r\n"
    )
}

/// Lines Apache needs once for SSL: LoadModule ssl_module, socache_shmcb_module, `Listen <port>`, SSLSessionCache.
pub fn apache_ssl_lines(port: u16) -> Vec<String> {
    vec![
        "LoadModule ssl_module modules/mod_ssl.so".into(),
        "LoadModule socache_shmcb_module modules/mod_socache_shmcb.so".into(),
        format!("Listen {port}"),
        "SSLSessionCache \"shmcb:logs/ssl_scache(512000)\"".into(),
        "SSLSessionCacheTimeout 300".into(),
    ]
}

/// "notAfter=Nov 13 12:00:00 2028 GMT" → "2028-11-13". The raw text is returned when it has another shape.
fn parse_enddate(out: &str) -> String {
    let raw = out.trim().strip_prefix("notAfter=").unwrap_or(out.trim());
    let p: Vec<&str> = raw.split_whitespace().collect();
    // Month, day, time, year (the day can be padded with a double space, which split_whitespace absorbs).
    if p.len() >= 4 {
        const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        if let (Some(m), Ok(d), Ok(y)) = (M.iter().position(|m| *m == p[0]), p[1].parse::<u32>(), p[3].parse::<u32>()) {
            return format!("{y:04}-{:02}-{d:02}", m + 1);
        }
    }
    raw.to_string()
}

/// Certificates in dir(s) with host and expiry date, for a list in the UI.
pub fn list(s: &Settings, openssl: &Path) -> Vec<(String, String)> {
    let Ok(cnf) = ensure_cnf(s) else { return Vec::new() };
    let mut out: Vec<(String, String)> = std::fs::read_dir(dir(s))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("crt")))
                .filter(|p| p.file_name().is_some_and(|n| !n.eq_ignore_ascii_case(CA_CRT)))
                .filter_map(|p| {
                    let host = p.file_stem()?.to_string_lossy().into_owned();
                    let end = run(openssl, &cnf, &[o("x509"), o("-enddate"), o("-noout"), o("-in"), p.as_os_str()]).ok()?;
                    Some((host, parse_enddate(&end)))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vhost_has_ssl_and_forward_slashes() {
        let t = apache_ssl_vhost("C:/laragon/www/app", "app.test", 443, Path::new(r"C:\l\etc\ssl\app.test.crt"), Path::new(r"C:\l\etc\ssl\app.test.key"));
        assert!(t.starts_with("<VirtualHost *:443>"));
        assert!(t.contains("ServerName app.test\r\n"));
        assert!(t.contains("ServerAlias *.app.test"));
        assert!(t.contains("SSLEngine on"));
        assert!(t.contains("SSLCertificateFile \"C:/l/etc/ssl/app.test.crt\""));
        assert!(t.contains("SSLCertificateKeyFile \"C:/l/etc/ssl/app.test.key\""));
        assert!(!t.contains("etc\\ssl"));
        assert!(t.trim_end().ends_with("</VirtualHost>"));
    }

    #[test]
    fn ssl_lines_cover_modules_and_port() {
        let l = apache_ssl_lines(8443);
        assert!(l.iter().any(|x| x.starts_with("LoadModule ssl_module")));
        assert!(l.iter().any(|x| x.starts_with("LoadModule socache_shmcb_module")));
        assert!(l.contains(&"Listen 8443".to_string()));
        assert!(l.iter().any(|x| x.starts_with("SSLSessionCache ")));
    }

    #[test]
    fn ext_has_san_for_host_wildcard_localhost_ip() {
        let t = ext_text("shop.test");
        assert!(t.contains("subjectAltName = @alt"));
        assert!(t.contains("DNS.1 = shop.test"));
        assert!(t.contains("DNS.2 = *.shop.test"));
        assert!(t.contains("DNS.3 = localhost"));
        assert!(t.contains("IP.1 = 127.0.0.1"));
        assert!(t.contains("CA:FALSE"));
    }

    #[test]
    fn enddate_is_parsed() {
        assert_eq!(parse_enddate("notAfter=Nov 13 12:00:00 2028 GMT\r\n"), "2028-11-13");
        assert_eq!(parse_enddate("notAfter=Feb  3 01:02:03 2027 GMT"), "2027-02-03");
        assert_eq!(parse_enddate("weird"), "weird");
    }

    #[test]
    fn thumbprint_is_parsed_in_any_language() {
        let en = "Cert Hash(sha1): 0a 1b 2c 3d 4e 5f 60 71 82 93 a4 b5 c6 d7 e8 f9 01 12 23 34\r\n";
        let pt = "Hash do Certificado(sha1): 0a1b2c3d4e5f60718293a4b5c6d7e8f901122334\r\n";
        assert_eq!(parse_thumbprint(en).as_deref(), Some("0A1B2C3D4E5F60718293A4B5C6D7E8F901122334"));
        assert_eq!(parse_thumbprint(pt).as_deref(), Some("0A1B2C3D4E5F60718293A4B5C6D7E8F901122334"));
        assert_eq!(parse_thumbprint("nothing"), None);
    }

    #[test]
    fn host_names_are_checked() {
        assert!(host_ok("my-app.test"));
        assert!(!host_ok(""));
        assert!(!host_ok("a b.test"));
        assert!(!host_ok("a\r\nb"));
        assert!(!host_ok(".test"));
    }

    #[test]
    fn linux_debian_ca_store_detection_and_commands() {
        use unix_ops::*;
        let store = detect_linux_ca_store(
            |bin| (bin == "update-ca-certificates").then(|| "/usr/sbin/update-ca-certificates".into()),
            |dir| dir == DEBIAN_ANCHOR_DIR || dir == "/etc/ssl/certs",
        )
        .expect("debian store");
        assert_eq!(
            store,
            LinuxCaStore::Debian {
                anchor_dir: DEBIAN_ANCHOR_DIR.into(),
                update_cmd: "/usr/sbin/update-ca-certificates".into(),
            }
        );
        assert_eq!(store.target_cert_path(), "/usr/local/share/ca-certificates/ninho-ca.crt");

        let args = store.pkexec_args("/home/paulo/Ninho/etc/ssl/ninho-ca.crt").unwrap();
        assert_eq!(args[0], "sh");
        assert_eq!(args[1], "-c");
        assert_eq!(
            args[2],
            "mkdir -p '/usr/local/share/ca-certificates' && install -m 644 -- '/home/paulo/Ninho/etc/ssl/ninho-ca.crt' '/usr/local/share/ca-certificates/ninho-ca.crt' && '/usr/sbin/update-ca-certificates'"
        );

        let sudo = store.sudo_fallback_command("/home/paulo/Ninho/etc/ssl/ninho-ca.crt").unwrap();
        assert_eq!(
            sudo,
            "sudo install -m 644 -- '/home/paulo/Ninho/etc/ssl/ninho-ca.crt' '/usr/local/share/ca-certificates/ninho-ca.crt' && sudo update-ca-certificates"
        );
    }

    #[test]
    fn linux_fedora_and_arch_ca_store_detection_and_commands() {
        use unix_ops::*;
        // Fedora / RHEL
        let fedora = detect_linux_ca_store(
            |bin| (bin == "update-ca-trust").then(|| "/usr/bin/update-ca-trust".into()),
            |dir| dir == FEDORA_ANCHOR_DIR,
        )
        .expect("fedora store");
        assert_eq!(fedora.target_cert_path(), "/etc/pki/ca-trust/source/anchors/ninho-ca.crt");
        let fedora_args = fedora.pkexec_args("/home/dev/Ninho/etc/ssl/ninho-ca.crt").unwrap();
        assert!(fedora_args[2].contains("install -m 644 -- '/home/dev/Ninho/etc/ssl/ninho-ca.crt' '/etc/pki/ca-trust/source/anchors/ninho-ca.crt'"));
        assert!(fedora_args[2].ends_with("'/usr/bin/update-ca-trust' extract"));
        assert_eq!(
            fedora.sudo_fallback_command("/home/dev/Ninho/etc/ssl/ninho-ca.crt").unwrap(),
            "sudo install -m 644 -- '/home/dev/Ninho/etc/ssl/ninho-ca.crt' '/etc/pki/ca-trust/source/anchors/ninho-ca.crt' && sudo update-ca-trust extract"
        );

        // Arch / Manjaro
        let arch = detect_linux_ca_store(
            |bin| (bin == "update-ca-trust").then(|| "/usr/bin/update-ca-trust".into()),
            |dir| dir == ARCH_ANCHOR_DIR,
        )
        .expect("arch store");
        assert_eq!(arch.target_cert_path(), "/etc/ca-certificates/trust-source/anchors/ninho-ca.crt");
        assert!(arch.sudo_fallback_command("/opt/ninho/ninho-ca.crt").unwrap().contains("/etc/ca-certificates/trust-source/anchors/ninho-ca.crt"));

        // Unsupported distro (no tool present)
        assert!(detect_linux_ca_store(|_| None, |_| false).is_none());

        // Parent trust dir exists even before anchors subdir is created.
        let fedora_parent = detect_linux_ca_store(
            |bin| (bin == "update-ca-trust").then(|| "/usr/bin/update-ca-trust".into()),
            |dir| dir == "/etc/pki/ca-trust",
        )
        .expect("fedora parent");
        assert_eq!(fedora_parent.anchor_dir(), FEDORA_ANCHOR_DIR);

        let arch_parent = detect_linux_ca_store(
            |bin| (bin == "update-ca-trust").then(|| "/usr/bin/update-ca-trust".into()),
            |dir| dir == "/etc/ca-certificates/trust-source",
        )
        .expect("arch parent");
        assert_eq!(arch_parent.anchor_dir(), ARCH_ANCHOR_DIR);

        // Minimal Debian container with update-ca-certificates binary before anchor dir exists.
        let debian_min = detect_linux_ca_store(
            |bin| (bin == "update-ca-certificates").then(|| "update-ca-certificates".into()),
            |_| false,
        )
        .expect("debian minimal");
        assert_eq!(debian_min.anchor_dir(), DEBIAN_ANCHOR_DIR);
    }

    #[test]
    fn macos_ca_trust_and_injection_escaping() {
        use unix_ops::*;
        let tricky = r#"/Users/o'brien/My "Sites"/$HOME/`id`/a\b;rm -rf /ninho-ca.crt"#;
        let sh = macos_trust_ca_shell_command(tricky).unwrap();
        assert!(sh.starts_with("security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain '"));
        assert!(sh.contains(r"'/Users/o'\''brien/My "));
        assert!(sh.ends_with('\''));

        let script = macos_trust_ca_applescript(tricky).unwrap();
        assert!(script.starts_with("do shell script \""));
        assert!(script.ends_with("\" with administrator privileges"));
        // Double quotes and backslashes inside the AppleScript literal must be escaped.
        assert!(script.contains(r#"\"Sites\""#));
        assert!(script.contains(r"o'\\''brien"));
        assert!(script.contains(r"a\\b"));
        // Must stay single-line and never allow closing the AppleScript string prematurely.
        assert!(!script.contains('\n'));
        assert!(!script.contains('\r'));

        let sudo = macos_trust_ca_sudo_fallback(tricky).unwrap();
        assert!(sudo.starts_with("sudo security add-trusted-cert -d -r trustRoot -k /Library/Keychains/System.keychain "));

        // Rejects dangerous / invalid paths.
        assert!(macos_trust_ca_applescript("").is_err());
        assert!(macos_trust_ca_applescript("-flag.crt").is_err());
        assert!(macos_trust_ca_applescript("/tmp/bad\nline.crt").is_err());
        assert!(macos_trust_ca_applescript("/tmp/bad\0nul.crt").is_err());
    }

    #[test]
    fn hosts_elevation_commands_and_validation() {
        use unix_ops::*;
        // Linux pkexec argv passes install directly without a shell.
        let args = linux_pkexec_hosts_args(
            "/usr/bin/install",
            "/home/o'brien/My Sites/tmp/.ninho-hosts-1.tmp",
            "/etc/hosts",
        )
        .unwrap();
        assert_eq!(
            args,
            vec![
                "/usr/bin/install",
                "-m",
                "644",
                "--",
                "/home/o'brien/My Sites/tmp/.ninho-hosts-1.tmp",
                "/etc/hosts",
            ]
        );

        // macOS osascript quotes both source and destination safely.
        let tricky_tmp = r#"/Users/o'brien/Ninho "Dev"/$(whoami)/hosts.ninho.tmp"#;
        let script = macos_hosts_applescript(tricky_tmp, "/etc/hosts").unwrap();
        assert!(script.starts_with("do shell script \"install -m 644 -- "));
        assert!(script.ends_with("'/etc/hosts'\" with administrator privileges"));
        assert!(script.contains(r#"\"Dev\""#));
        assert!(script.contains(r"o'\\''brien"));

        // Hosts target validation rejects relative paths, traversal and control chars.
        assert!(validate_hosts_target("etc/hosts").is_err());
        assert!(validate_hosts_target("/etc/../etc/hosts").is_err());
        assert!(validate_hosts_target("/etc/hosts\n").is_err());
        assert!(validate_hosts_target("/etc/hosts\0").is_err());
        assert!(linux_pkexec_hosts_args("/usr/bin/install", "/tmp/a\nb", "/etc/hosts").is_err());

        // Fallback sudo command preserves clean `/etc/hosts` and quotes tricky paths.
        assert_eq!(
            hosts_sudo_fallback_command("/home/paulo/Ninho/tmp/hosts.ninho.tmp", "/etc/hosts").unwrap(),
            "sudo cp '/home/paulo/Ninho/tmp/hosts.ninho.tmp' /etc/hosts"
        );
        assert_eq!(
            hosts_sudo_fallback_command("/home/o'brien/hosts.tmp", "/etc/hosts").unwrap(),
            "sudo cp '/home/o'\\''brien/hosts.tmp' /etc/hosts"
        );
    }

    #[test]
    fn elevation_cancellation_and_fallback_classification() {
        use unix_ops::*;
        // Linux pkexec: exit 126 = dismissed/cancelled, exit 127 = unavailable.
        assert_eq!(
            classify_elevation_output(ElevationTool::Pkexec, Some(0), ""),
            ElevationOutcome::Succeeded
        );
        assert_eq!(
            classify_elevation_output(ElevationTool::Pkexec, Some(126), "Error executing command as another user: Request dismissed"),
            ElevationOutcome::Cancelled
        );
        assert_eq!(
            classify_elevation_output(ElevationTool::Pkexec, Some(127), "No authentication agent found"),
            ElevationOutcome::Unavailable
        );
        assert_eq!(
            classify_elevation_output(ElevationTool::Pkexec, Some(1), "install: cannot stat"),
            ElevationOutcome::Failed("install: cannot stat".into())
        );

        // macOS osascript: (-128) / User canceled.
        assert_eq!(
            classify_elevation_output(ElevationTool::Osascript, Some(1), "execution error: User canceled. (-128)"),
            ElevationOutcome::Cancelled
        );
        assert_eq!(
            classify_elevation_output(ElevationTool::Osascript, Some(1), "execution error: No user interaction allowed. (-1713)"),
            ElevationOutcome::Unavailable
        );

        // Hosts elevation fallback behavior on success vs cancellation vs unavailable.
        assert_eq!(
            interpret_hosts_elevation(&ElevationOutcome::Succeeded, "/tmp/h.tmp", "/etc/hosts"),
            Ok(true)
        );
        assert_eq!(
            interpret_hosts_elevation(&ElevationOutcome::Cancelled, "/tmp/h.tmp", "/etc/hosts"),
            Err("sudo cp '/tmp/h.tmp' /etc/hosts".into())
        );
        assert_eq!(
            interpret_hosts_elevation(&ElevationOutcome::Unavailable, "/tmp/h.tmp", "/etc/hosts"),
            Err("sudo cp '/tmp/h.tmp' /etc/hosts".into())
        );

        // CA trust failure messages always include the manual sudo fallback.
        let sudo = "sudo update-ca-certificates";
        assert!(format_trust_ca_failure(&ElevationOutcome::Cancelled, sudo).contains("cancelled"));
        assert!(format_trust_ca_failure(&ElevationOutcome::Cancelled, sudo).contains(sudo));
        assert!(format_trust_ca_failure(&ElevationOutcome::Unavailable, sudo).contains(sudo));
        assert!(format_trust_ca_failure(&ElevationOutcome::Failed("boom".into()), sudo).contains("boom"));
    }

    #[test]
    fn pem_comparison_handles_line_endings_and_rejects_non_certs() {
        use unix_ops::pem_matches;
        let a = b"-----BEGIN CERTIFICATE-----\r\nMIIB\r\n-----END CERTIFICATE-----\r\n";
        let b = b"-----BEGIN CERTIFICATE-----\nMIIB\n-----END CERTIFICATE-----\n";
        let c = b"-----BEGIN CERTIFICATE-----\nOTHER\n-----END CERTIFICATE-----\n";
        assert!(pem_matches(a, b));
        assert!(!pem_matches(a, c));
        assert!(!pem_matches(b"", b""));
        assert!(!pem_matches(b"not a cert", b"not a cert"));
    }

    #[test]
    fn applescript_escape_and_admin_shell_guard_special_chars() {
        use unix_ops::{applescript_admin_shell, applescript_escape};
        assert_eq!(applescript_escape(r#"a"b\c"#), r#"a\"b\\c"#);
        assert_eq!(applescript_escape("line1\nline2\r\t\0"), r"line1\nline2\r\t");
        assert!(applescript_admin_shell("").is_err());
        assert!(applescript_admin_shell("echo hi\nrm -rf /").is_err());
        assert!(applescript_admin_shell("echo hi\0").is_err());
        assert_eq!(
            applescript_admin_shell(r#"echo "ok""#).unwrap(),
            r#"do shell script "echo \"ok\"" with administrator privileges"#
        );
    }
}

/// Real openssl run, only on a PC that has Apache's openssl in C:\laragon (cargo test -- --ignored).
#[cfg(test)]
mod live {
    use super::*;

    #[test]
    #[ignore]
    fn makes_ca_and_site_cert() {
        let Some(openssl) = std::fs::read_dir(r"C:\laragon\bin\apache").ok().and_then(|rd| {
            rd.filter_map(|e| e.ok()).map(|e| e.path().join("bin").join("openssl.exe")).find(|p| p.is_file())
        }) else {
            return;
        };
        let root = std::env::temp_dir().join("ninho-certs-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let mut s = Settings::default();
        s.root = root.to_string_lossy().into_owned();
        let ca = ensure_ca(&s, &openssl).expect("CA");
        assert!(ca.is_file());
        let (crt, key) = ensure_site_cert(&s, &openssl, "blog.test").expect("site cert");
        assert!(crt.is_file() && key.is_file());
        let listed = list(&s, &openssl);
        assert!(listed.iter().any(|(h, end)| h == "blog.test" && end.len() == 10), "{listed:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod live_apache {
    use super::*;

    /// Apache accepts the SSL lines and an HTTPS vhost made by this module (httpd -t), without starting it.
    #[test]
    #[ignore]
    fn apache_accepts_ssl_config() {
        let Some(apache) = std::fs::read_dir(r"C:\laragon\bin\apache").ok().and_then(|rd| {
            rd.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| p.join("bin").join("openssl.exe").is_file())
        }) else {
            return;
        };
        let openssl = apache.join("bin").join("openssl.exe");
        let root = std::env::temp_dir().join("ninho-ssl-apache-test");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("www").join("blog")).unwrap();
        let mut s = Settings::default();
        s.root = root.to_string_lossy().into_owned();
        ensure_ca(&s, &openssl).unwrap();
        let (crt, key) = ensure_site_cert(&s, &openssl, "blog.test").unwrap();
        let site = root.join("www").join("blog").to_string_lossy().replace('\\', "/");
        let mut conf = apache_ssl_lines(4443).join("\r\n");
        conf.push_str("\r\n");
        conf.push_str(&apache_ssl_vhost(&site, "blog.test", 4443, &crt, &key));
        let file = root.join("ssl-test.conf");
        std::fs::write(&file, conf).unwrap();
        let out = std::process::Command::new(apache.join("bin").join("httpd.exe"))
            .current_dir(&apache)
            .stdin(std::process::Stdio::null())
            .args(["-t", "-c"])
            .arg(format!("Include \"{}\"", file.to_string_lossy().replace('\\', "/")))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout);
        let _ = std::fs::remove_dir_all(&root);
        assert!(text.contains("Syntax OK"), "{text}");
    }
}
