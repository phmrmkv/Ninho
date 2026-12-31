//! Realistic end-to-end integration tests for `src/selfupdate.rs` simulating 0.6.2 -> 0.7.0 updates
//! against an isolated local HTTP server and temporary sandbox directory.

#![allow(dead_code)]

mod services {
    use std::process::Command;

    pub fn hide_window(cmd: &mut Command) {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        #[cfg(not(windows))]
        let _ = cmd;
    }
}

mod platform {
    use std::path::PathBuf;

    pub fn curl() -> PathBuf {
        #[cfg(windows)]
        {
            let sys = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
            PathBuf::from(sys).join("System32").join("curl.exe")
        }
        #[cfg(not(windows))]
        {
            PathBuf::from("curl")
        }
    }

    pub fn os_name() -> &'static str {
        if cfg!(target_os = "macos") {
            "macOS"
        } else if cfg!(target_os = "linux") {
            "Linux"
        } else {
            "Windows"
        }
    }
}

#[path = "../src/selfupdate.rs"]
mod selfupdate;

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;

static COUNTER: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("ninho-e2e-selfupdate-{label}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Minimal in-process HTTP/1.1 server on 127.0.0.1:0 so `curl` tests the full real download pipeline locally.
struct MockServer {
    base_url: String,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
    addr: std::net::SocketAddr,
}

impl MockServer {
    fn start(routes: HashMap<String, (u16, Vec<u8>)>) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://127.0.0.1:{}", addr.port());
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();

        let handle = thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                        let mut buf = [0u8; 4096];
                        let n = stream.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let path = req
                            .lines()
                            .next()
                            .and_then(|l| l.split_whitespace().nth(1))
                            .unwrap_or("/")
                            .to_string();
                        let (status, body) = routes
                            .get(&path)
                            .cloned()
                            .unwrap_or_else(|| (404, b"Not Found".to_vec()));
                        let reason = match status {
                            200 => "OK",
                            403 => "Forbidden",
                            404 => "Not Found",
                            429 => "Too Many Requests",
                            _ => "Error",
                        };
                        let header = format!(
                            "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(header.as_bytes());
                        let _ = stream.write_all(&body);
                        let _ = stream.flush();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self { base_url, stop, handle: Some(handle), addr }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Build a valid fake executable payload for the current platform with at least 1.1 MiB.
fn fake_binary_payload(marker: &[u8]) -> Vec<u8> {
    let mut data = vec![0x55u8; 1_100_000];
    if cfg!(windows) {
        data[0] = b'M';
        data[1] = b'Z';
        data[2] = 0x90;
        data[3] = 0x00;
    } else if cfg!(target_os = "macos") {
        data[..4].copy_from_slice(&[0xcf, 0xfa, 0xed, 0xfe]);
    } else {
        data[..4].copy_from_slice(b"\x7fELF");
    }
    data[64..64 + marker.len()].copy_from_slice(marker);
    data
}

fn hash_bytes(tmp: &Path, name: &str, bytes: &[u8]) -> String {
    let p = tmp.join(name);
    fs::write(&p, bytes).unwrap();
    let h = selfupdate::sha256_file(&p).unwrap();
    let _ = fs::remove_file(&p);
    h
}

fn current_asset_name() -> &'static str {
    selfupdate::asset_name_for(std::env::consts::OS, std::env::consts::ARCH)
}

#[test]
fn version_comparison_062_to_070_and_semver_edge_cases() {
    assert!(selfupdate::is_newer("0.7.0", "0.6.2"));
    assert!(selfupdate::is_newer("v0.7.0", "0.6.2"));
    assert!(selfupdate::is_newer("V0.7.0", "v0.6.2"));
    assert!(!selfupdate::is_newer("0.6.2", "0.6.2"));
    assert!(!selfupdate::is_newer("0.6.1", "0.6.2"));
    assert!(!selfupdate::is_newer("0.6.2", "0.7.0"));
    assert!(selfupdate::is_newer("0.10.0", "0.9.9"));
    assert!(selfupdate::is_newer("1.0", "0.7.0"));

    // Prerelease and build metadata edge cases (SemVer 2.0.0).
    assert!(selfupdate::is_newer("0.7.0", "0.7.0-rc.1"), "stable must beat prerelease");
    assert!(!selfupdate::is_newer("0.7.0-rc.1", "0.7.0"), "prerelease must NOT beat stable");
    assert!(!selfupdate::is_newer("0.7.0+20261231", "0.7.0"), "build metadata does not bump version");
    assert!(selfupdate::is_newer("0.7.0-rc.2", "0.7.0-rc.1"));
    assert!(selfupdate::is_newer("0.7.0-beta.10", "0.7.0-beta.2"));
    assert!(!selfupdate::is_newer("0.7.0-alpha.1", "0.7.0-beta.1"));
}

#[test]
fn asset_selection_and_magic_bytes_all_platforms() {
    assert_eq!(selfupdate::asset_name_for("windows", "x86_64"), "Ninho-x64.exe");
    assert_eq!(selfupdate::asset_name_for("windows", "x86"), "Ninho-x86.exe");
    assert_eq!(selfupdate::asset_name_for("linux", "x86_64"), "Ninho-linux-x64");
    assert_eq!(selfupdate::asset_name_for("linux", "aarch64"), "Ninho-linux-arm64");
    assert_eq!(selfupdate::asset_name_for("macos", "aarch64"), "Ninho-macos-arm64");
    assert_eq!(selfupdate::asset_name_for("macos", "x86_64"), "Ninho-macos-x64");

    // Magic bytes check across Windows, Linux and macOS.
    assert!(selfupdate::looks_like_program_for("windows", b"MZ\x90\x00"));
    assert!(!selfupdate::looks_like_program_for("windows", b"\x7fELF"));
    assert!(!selfupdate::looks_like_program_for("windows", b"<!DO"));

    assert!(selfupdate::looks_like_program_for("linux", b"\x7fELF"));
    assert!(!selfupdate::looks_like_program_for("linux", b" ELF"));
    assert!(!selfupdate::looks_like_program_for("linux", b"MZ\x90\x00"));

    assert!(selfupdate::looks_like_program_for("macos", &[0xcf, 0xfa, 0xed, 0xfe]));
    assert!(selfupdate::looks_like_program_for("macos", &[0xca, 0xfe, 0xba, 0xbe]));
    assert!(!selfupdate::looks_like_program_for("macos", b"MZ\x90\x00"));
    assert!(!selfupdate::looks_like_program_for("macos", b"\x7fELF"));

    // Parse full multi-platform v0.7.0 release JSON.
    let v = serde_json::json!({
        "tag_name": "v0.7.0",
        "html_url": "https://github.com/phmrmkv/Ninho/releases/tag/v0.7.0",
        "draft": false,
        "prerelease": false,
        "body": "Release 0.7.0 notes",
        "assets": [
            {"name": "Ninho-x64.exe", "browser_download_url": "https://example.invalid/Ninho-x64.exe"},
            {"name": "Ninho-x86.exe", "browser_download_url": "https://example.invalid/Ninho-x86.exe"},
            {"name": "Ninho-linux-x64", "browser_download_url": "https://example.invalid/Ninho-linux-x64"},
            {"name": "Ninho-linux-arm64", "browser_download_url": "https://example.invalid/Ninho-linux-arm64"},
            {"name": "Ninho-macos-arm64", "browser_download_url": "https://example.invalid/Ninho-macos-arm64"},
            {"name": "Ninho-macos-x64", "browser_download_url": "https://example.invalid/Ninho-macos-x64"},
            {"name": "SHA256SUMS.txt", "browser_download_url": "https://example.invalid/SHA256SUMS.txt"}
        ]
    });
    for asset in [
        "Ninho-x64.exe",
        "Ninho-x86.exe",
        "Ninho-linux-x64",
        "Ninho-linux-arm64",
        "Ninho-macos-arm64",
        "Ninho-macos-x64",
    ] {
        let rel = selfupdate::parse_release(&v, asset).unwrap().unwrap();
        assert_eq!(rel.version, "0.7.0");
        assert!(rel.exe_url.ends_with(asset));
        assert!(rel.sums_url.as_deref().unwrap().ends_with("SHA256SUMS.txt"));
    }
}

#[test]
fn sha256sums_valid_bom_binary_prefix_and_corrupted_entries() {
    let valid_hex = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
    let upper_hex = "A1B2C3D4E5F60718293A4B5C6D7E8F90A1B2C3D4E5F60718293A4B5C6D7E8F90";
    let non_hex_64 = "z1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";

    // UTF-8 BOM at the beginning (common on Windows PowerShell) + binary '*' + './' prefix.
    let sums = format!(
        "\u{feff}{upper_hex}  Ninho-x64.exe\r\n\
         {valid_hex} *./Ninho-x86.exe\r\n\
         {valid_hex}  ./Ninho-linux-x64\n\
         {non_hex_64}  Corrupted.exe\n\
         abcd1234  Short.exe\n"
    );
    assert_eq!(selfupdate::sum_for(&sums, "Ninho-x64.exe").as_deref(), Some(valid_hex));
    assert_eq!(selfupdate::sum_for(&sums, "Ninho-x86.exe").as_deref(), Some(valid_hex));
    assert_eq!(selfupdate::sum_for(&sums, "Ninho-linux-x64").as_deref(), Some(valid_hex));
    assert_eq!(selfupdate::sum_for(&sums, "Corrupted.exe"), None, "non-hex 64-char hash must be rejected");
    assert_eq!(selfupdate::sum_for(&sums, "Short.exe"), None);
    assert_eq!(selfupdate::sum_for(&sums, "Missing.exe"), None);
}

#[test]
fn e2e_selfupdate_062_to_070_valid_sha256_atomic_swap_and_cleanup() {
    let tmp = TempDir::new("happy-062-070");
    let asset = current_asset_name();

    let payload_062 = fake_binary_payload(b"NINHO-BUILD-0.6.2");
    let payload_070 = fake_binary_payload(b"NINHO-BUILD-0.7.0");
    let hash_070 = hash_bytes(tmp.path(), "hash-tmp.bin", &payload_070);

    // Prepare mock HTTP server serving GitHub latest release API, SHA256SUMS.txt (with BOM), and 0.7.0 asset.
    let fake_exe = tmp.path().join("Meu-Ninho.exe");
    fs::write(&fake_exe, &payload_062).unwrap();

    // First spin up server with placeholder, or compute routes once we know the port:
    // Use a two-step server: bind port first via helper or construct release pointing to the server URL.
    let mut routes = HashMap::new();
    let sums_body = format!("\u{feff}{}  {}\n", hash_070.to_uppercase(), asset);
    routes.insert("/download/v0.7.0/SHA256SUMS.txt".into(), (200, sums_body.into_bytes()));
    routes.insert(format!("/download/v0.7.0/{asset}?token=signed123"), (200, payload_070.clone()));
    routes.insert("/api/404".into(), (404, b"{\"message\":\"Not Found\"}".to_vec()));
    routes.insert("/api/403".into(), (403, b"{\"message\":\"API rate limit exceeded\"}".to_vec()));
    routes.insert("/api/500".into(), (500, b"Internal Server Error".to_vec()));
    routes.insert("/api/bad-json".into(), (200, b"{not json".to_vec()));
    let asset_server = MockServer::start(routes);

    // Second server for the latest-release API JSON that embeds exact download URLs of asset_server.
    let release_json = serde_json::json!({
        "tag_name": "v0.7.0",
        "html_url": "https://github.com/phmrmkv/Ninho/releases/tag/v0.7.0",
        "draft": false,
        "prerelease": false,
        "body": "## Ninho 0.7.0\n- Faster startup",
        "assets": [
            {"name": asset, "browser_download_url": asset_server.url(&format!("/download/v0.7.0/{asset}?token=signed123"))},
            {"name": "SHA256SUMS.txt", "browser_download_url": asset_server.url("/download/v0.7.0/SHA256SUMS.txt")}
        ]
    });
    let mut api_routes = HashMap::new();
    api_routes.insert("/releases/latest".into(), (200, serde_json::to_vec(&release_json).unwrap()));
    let api_server = MockServer::start(api_routes);

    // 1. Check upgrade 0.6.2 -> 0.7.0 finds v0.7.0.
    let rel = selfupdate::check_from_url(&api_server.url("/releases/latest"), "0.6.2", cfg!(windows), asset)
        .unwrap()
        .expect("0.7.0 must be offered to 0.6.2");
    assert_eq!(rel.version, "0.7.0");
    assert!(rel.notes.contains("Faster startup"));

    // 2. Check already-on-0.7.0 returns Ok(None).
    assert_eq!(
        selfupdate::check_from_url(&api_server.url("/releases/latest"), "0.7.0", cfg!(windows), asset).unwrap(),
        None
    );

    // 3. Check missing asset: Unix preview treats missing asset as Ok(None), Windows reports Err.
    assert_eq!(
        selfupdate::check_from_url(&api_server.url("/releases/latest"), "0.6.2", false, "Ninho-linux-arm64").unwrap(),
        None
    );
    assert!(
        selfupdate::check_from_url(&api_server.url("/releases/latest"), "0.6.2", true, "Ninho-arm64.exe").is_err()
    );

    // 4. API HTTP error handling: 404 => Ok(None), 403/500/bad JSON => Err.
    assert_eq!(selfupdate::check_from_url(&asset_server.url("/api/404"), "0.6.2", true, asset).unwrap(), None);
    assert!(selfupdate::check_from_url(&asset_server.url("/api/403"), "0.6.2", true, asset).unwrap_err().contains("limit"));
    assert!(selfupdate::check_from_url(&asset_server.url("/api/500"), "0.6.2", true, asset).unwrap_err().contains("500"));
    assert!(selfupdate::check_from_url(&asset_server.url("/api/bad-json"), "0.6.2", true, asset).is_err());

    // 5. Download, verify SHA-256, and atomically swap 0.6.2 -> 0.7.0 inside the sandbox.
    let last_progress = AtomicU64::new(0);
    let swapped = selfupdate::download_and_swap_at(&fake_exe, &rel, &|bytes| {
        last_progress.store(bytes, Ordering::Relaxed);
    })
    .unwrap();
    assert_eq!(swapped, fake_exe);
    assert_eq!(last_progress.load(Ordering::Relaxed), payload_070.len() as u64);

    // New binary is now in place with exact SHA-256; old binary is preserved as `.old`; `.new` is gone.
    assert_eq!(selfupdate::sha256_file(&fake_exe).unwrap(), hash_070);
    assert_eq!(fs::read(&fake_exe).unwrap(), payload_070);
    let old_backup = selfupdate::sibling(&fake_exe, ".old");
    let new_staging = selfupdate::sibling(&fake_exe, ".new");
    assert!(old_backup.is_file(), "backup .old must exist after swap");
    assert_eq!(fs::read(&old_backup).unwrap(), payload_062);
    assert!(!new_staging.exists(), "staging .new must not remain after swap");

    // 6. Cleanup on next start deletes `.old` and leaves the 0.7.0 binary intact.
    selfupdate::cleanup_old_at(&fake_exe);
    assert!(!old_backup.exists());
    assert_eq!(selfupdate::sha256_file(&fake_exe).unwrap(), hash_070);
}

#[test]
fn e2e_selfupdate_rejects_tampered_corrupted_missing_sums_and_handles_swap_failures() {
    let tmp = TempDir::new("security-and-failures");
    let asset = current_asset_name();

    let payload_062 = fake_binary_payload(b"NINHO-BUILD-0.6.2-ORIGINAL");
    let payload_070 = fake_binary_payload(b"NINHO-BUILD-0.7.0-VALID");
    let mut tampered_070 = payload_070.clone();
    tampered_070[500_000] ^= 0x01; // flip 1 bit!

    let small_payload = b"MZ\x90\x00too-small".to_vec();
    let mut html_large = vec![b' '; 1_100_000];
    html_large[..15].copy_from_slice(b"<!DOCTYPE html>");

    let hash_valid = hash_bytes(tmp.path(), "h-valid.bin", &payload_070);
    let hash_small = hash_bytes(tmp.path(), "h-small.bin", &small_payload);
    let hash_html = hash_bytes(tmp.path(), "h-html.bin", &html_large);

    let mut routes = HashMap::new();
    routes.insert(format!("/ok/{asset}"), (200, payload_070.clone()));
    routes.insert(format!("/tampered/{asset}"), (200, tampered_070));
    routes.insert(format!("/small/{asset}"), (200, small_payload));
    routes.insert(format!("/html/{asset}"), (200, html_large));
    routes.insert("/sums/valid".into(), (200, format!("{hash_valid}  {asset}\n").into_bytes()));
    routes.insert("/sums/small".into(), (200, format!("{hash_small}  {asset}\n").into_bytes()));
    routes.insert("/sums/html".into(), (200, format!("{hash_html}  {asset}\n").into_bytes()));
    routes.insert("/sums/corrupted".into(), (200, format!("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz  {asset}\n").into_bytes()));
    routes.insert("/sums/missing-entry".into(), (200, format!("{hash_valid}  Other-File.exe\n").into_bytes()));
    routes.insert("/sums/404".into(), (404, b"Not Found".to_vec()));
    let srv = MockServer::start(routes);

    let fake_exe = tmp.path().join("Ninho.exe");
    fs::write(&fake_exe, &payload_062).unwrap();
    let new_path = selfupdate::sibling(&fake_exe, ".new");
    let old_path = selfupdate::sibling(&fake_exe, ".old");

    let mk_rel = |exe_path: &str, sums_path: Option<&str>| selfupdate::Release {
        version: "0.7.0".into(),
        notes: String::new(),
        exe_url: srv.url(exe_path),
        sums_url: sums_path.map(|p| srv.url(p)),
        page: "https://github.com/phmrmkv/Ninho/releases/tag/v0.7.0".into(),
    };

    // 1. Tampered binary (1-bit flip) MUST be rejected by SHA-256 and discarded.
    let err = selfupdate::download_and_swap_at(&fake_exe, &mk_rel(&format!("/tampered/{asset}"), Some("/sums/valid")), &|_| {})
        .unwrap_err();
    assert!(err.contains("SHA-256"), "expected SHA-256 mismatch error, got: {err}");
    assert_eq!(fs::read(&fake_exe).unwrap(), payload_062);
    assert!(!new_path.exists() && !old_path.exists());

    // 2. Missing SHA256SUMS.txt URL MUST be refused before download.
    let err = selfupdate::download_and_swap_at(&fake_exe, &mk_rel(&format!("/ok/{asset}"), None), &|_| {}).unwrap_err();
    assert!(err.contains("SHA256SUMS.txt"), "got: {err}");
    assert_eq!(fs::read(&fake_exe).unwrap(), payload_062);

    // 3. HTTP 404 on SHA256SUMS.txt MUST be refused.
    let err = selfupdate::download_and_swap_at(&fake_exe, &mk_rel(&format!("/ok/{asset}"), Some("/sums/404")), &|_| {})
        .unwrap_err();
    assert!(err.contains("404"), "got: {err}");

    // 4. Corrupted non-hex SHA256SUMS.txt entry MUST be rejected before download.
    let err = selfupdate::download_and_swap_at(&fake_exe, &mk_rel(&format!("/ok/{asset}"), Some("/sums/corrupted")), &|_| {})
        .unwrap_err();
    assert!(err.contains("not listed"), "got: {err}");

    // 5. Missing asset entry in SHA256SUMS.txt MUST be rejected.
    let err = selfupdate::download_and_swap_at(&fake_exe, &mk_rel(&format!("/ok/{asset}"), Some("/sums/missing-entry")), &|_| {})
        .unwrap_err();
    assert!(err.contains("not listed"), "got: {err}");

    // 6. File too small (< 1 MiB) MUST be rejected even when SHA-256 matches.
    let err = selfupdate::download_and_swap_at(&fake_exe, &mk_rel(&format!("/small/{asset}"), Some("/sums/small")), &|_| {})
        .unwrap_err();
    assert!(err.contains("too small"), "got: {err}");
    assert!(!new_path.exists());

    // 7. Non-executable file (HTML >= 1 MiB) MUST be rejected even when SHA-256 matches.
    let err = selfupdate::download_and_swap_at(&fake_exe, &mk_rel(&format!("/html/{asset}"), Some("/sums/html")), &|_| {})
        .unwrap_err();
    assert!(err.contains("not a "), "got: {err}");
    assert!(!new_path.exists());

    // 8. Locked `.old` file from an older running instance prevents swap without touching `Ninho.exe`.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        fs::write(&old_path, b"old-running").unwrap();
        let _lock = fs::OpenOptions::new().read(true).share_mode(0).open(&old_path).unwrap();
        let err = selfupdate::download_and_swap_at(&fake_exe, &mk_rel(&format!("/ok/{asset}"), Some("/sums/valid")), &|_| {})
            .unwrap_err();
        assert!(err.contains("still running"), "got: {err}");
        assert_eq!(fs::read(&fake_exe).unwrap(), payload_062);
        assert!(!new_path.exists());
    }
    let _ = fs::remove_file(&old_path);

    // 9. Rollback guarantee: if putting `.new` in place fails (e.g. `.new` disappeared), `.old` is restored to `exe`.
    let missing_new = tmp.path().join("never-created.new");
    let err = selfupdate::swap_exe(&fake_exe, &missing_new, &old_path, "manual").unwrap_err();
    assert!(err.contains("Could not put the new exe in place"), "got: {err}");
    assert!(fake_exe.is_file(), "rollback must restore original exe");
    assert_eq!(fs::read(&fake_exe).unwrap(), payload_062);
    assert!(!old_path.exists(), "rollback must move .old back to exe");
}
