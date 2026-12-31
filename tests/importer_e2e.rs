//! Realistic end-to-end integration tests for `src/importer.rs` (XAMPP, WampServer, Laragon)
//! running completely inside isolated temporary directories.

#![allow(dead_code)]

mod services {
    use std::net::{SocketAddr, TcpStream};
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::Duration;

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

    pub fn port_open(port: u16) -> bool {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        TcpStream::connect_timeout(&addr, Duration::from_millis(100)).is_ok()
    }

    pub fn version_dir(s: &crate::settings::Settings, id: &str) -> Option<PathBuf> {
        let _ = id;
        s.mysql_version_dir.clone()
    }
}

mod settings {
    use std::path::PathBuf;

    pub struct ServiceCfg {
        pub port: u16,
    }

    pub struct Settings {
        pub mysql_port: u16,
        pub mysql_version_dir: Option<PathBuf>,
        svc: ServiceCfg,
    }

    impl Settings {
        pub fn for_test(port: u16, mysql_version_dir: Option<PathBuf>) -> Self {
            Self { mysql_port: port, mysql_version_dir, svc: ServiceCfg { port } }
        }

        pub fn svc(&self, id: &str) -> &ServiceCfg {
            assert_eq!(id, "mysql");
            &self.svc
        }
    }
}

mod mysqlpw {
    use std::process::Command;

    pub fn set_env(cmd: &mut Command, _s: &crate::settings::Settings, _id: &str, typed: &str) {
        if !typed.is_empty() {
            cmd.env("MYSQL_PWD", typed);
        }
    }
}

#[path = "../src/importer.rs"]
mod importer;

use std::cell::RefCell;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(1);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("ninho-e2e-importer-{label}-{}-{id}", std::process::id()));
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
        fn clear_ro(p: &Path) {
            if let Ok(m) = fs::symlink_metadata(p) {
                if m.permissions().readonly() {
                    let mut perms = m.permissions();
                    perms.set_readonly(false);
                    let _ = fs::set_permissions(p, perms);
                }
                if m.file_type().is_dir()
                    && let Ok(rd) = fs::read_dir(p)
                {
                    for e in rd.flatten() {
                        clear_ro(&e.path());
                    }
                }
            }
        }
        clear_ro(&self.0);
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_file(p: &Path, content: &[u8]) {
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(p, content).unwrap();
}

fn fake_mysql_bin(bin: &Path) {
    for exe in ["mysqld.exe", "mysqldump.exe", "mysql.exe", "mysqladmin.exe"] {
        write_file(&bin.join(exe), b"MZ\x90\x00fake-binary");
    }
}

fn fake_mariadb_bin(bin: &Path) {
    for exe in ["mariadbd.exe", "mariadb-dump.exe", "mariadb.exe", "mariadb-admin.exe"] {
        write_file(&bin.join(exe), b"MZ\x90\x00fake-mariadb");
    }
}

#[cfg(windows)]
#[test]
fn xampp_realistic_tree_and_site_migration() {
    let tmp = TempDir::new("xampp");
    let ninho = tmp.path().join("Ninho");
    let ninho_sites = ninho.join("www");
    let xampp = tmp.path().join("xampp");

    // Apache and PHP config files typical of a real XAMPP installation.
    write_file(
        &xampp.join(r"apache\conf\httpd.conf"),
        b"ServerRoot \"C:/xampp/apache\"\nListen 80\nDocumentRoot \"C:/xampp/htdocs\"\n",
    );
    write_file(
        &xampp.join(r"apache\conf\extra\httpd-vhosts.conf"),
        b"<VirtualHost *:80>\n  DocumentRoot \"C:/xampp/htdocs/loja-virtual/public\"\n</VirtualHost>\n",
    );
    write_file(&xampp.join(r"php\php.ini"), b"[PHP]\nmemory_limit = 512M\nextension=pdo_mysql\n");

    // XAMPP built-in htdocs pages/folders that must be ignored.
    for dir in ["dashboard", "img", "webalizer", "xampp", ".git", ".vscode"] {
        write_file(&xampp.join("htdocs").join(dir).join("placeholder.txt"), b"builtin");
    }
    for file in ["index.php", "favicon.ico", "applications.html", "bitnami.css", "loose-file.php"] {
        write_file(&xampp.join("htdocs").join(file), b"loose");
    }

    // Multiple realistic user sites including accents, spaces, nested dirs and read-only git objects.
    write_file(&xampp.join(r"htdocs\loja-virtual\public\index.php"), b"<?php echo 'loja';");
    write_file(&xampp.join(r"htdocs\loja-virtual\.env"), b"DB_DATABASE=loja_db\n");
    write_file(&xampp.join(r"htdocs\Portal São Paulo\relatório final.php"), b"<?php echo 'sp';");
    write_file(&xampp.join(r"htdocs\Portal São Paulo\imagens\logo ação.png"), b"\x89PNG\r\n\x1a\n");
    let ro_git_obj = xampp.join(r"htdocs\blog-wordpress\.git\objects\ab\cdef1234");
    write_file(&ro_git_obj, b"git-object-blob");
    let mut ro_perms = fs::metadata(&ro_git_obj).unwrap().permissions();
    ro_perms.set_readonly(true);
    fs::set_permissions(&ro_git_obj, ro_perms).unwrap();

    // MySQL binaries + BOM my.ini + data files + pid/err/lock files.
    fake_mysql_bin(&xampp.join(r"mysql\bin"));
    let custom_data = xampp.join(r"mysql\data");
    write_file(
        &xampp.join(r"mysql\bin\my.ini"),
        format!(
            "\u{feff}[mysqld] # XAMPP MySQL\ndatadir = \"{}\"\n",
            custom_data.display().to_string().replace('\\', "/")
        )
        .as_bytes(),
    );
    write_file(&custom_data.join("ibdata1"), b"innodb-system-tablespace");
    write_file(&custom_data.join(r"loja_db\orders.ibd"), b"orders-table");
    write_file(&custom_data.join(r"portal_db\users.ibd"), b"users-table");
    write_file(&custom_data.join("mysqld.pid"), b"12345");
    write_file(&custom_data.join("mysql_error.err"), b"error log");
    write_file(&custom_data.join("aria_log.lock"), b"lock");

    // Detection via find_in.
    let found = importer::find_in(&ninho, &xampp).expect("must detect XAMPP tree");
    assert_eq!(found.kind, importer::Kind::Xampp);
    assert_eq!(found.sites, vec!["blog-wordpress", "loja-virtual", "Portal São Paulo"]);
    assert_eq!(found.mysql_bin.as_deref(), Some(xampp.join(r"mysql\bin").as_path()));
    assert_eq!(importer::norm(found.data_dir.as_ref().unwrap()), importer::norm(&custom_data));

    // Pre-existing site in Ninho must NEVER be overwritten.
    write_file(&ninho_sites.join(r"loja-virtual\KEEP-ME.txt"), b"ninho-original");

    let logs = RefCell::new(Vec::new());
    let (copied, skipped) = importer::copy_sites(&found, &ninho_sites, &[], &|m| logs.borrow_mut().push(m.to_string())).unwrap();
    assert_eq!(copied, vec!["blog-wordpress", "Portal São Paulo"]);
    assert_eq!(skipped, vec!["loja-virtual"]);

    // Verify copied content with accents/spaces and read-only files.
    assert_eq!(fs::read(ninho_sites.join(r"Portal São Paulo\relatório final.php")).unwrap(), b"<?php echo 'sp';");
    assert_eq!(fs::read(ninho_sites.join(r"Portal São Paulo\imagens\logo ação.png")).unwrap(), b"\x89PNG\r\n\x1a\n");
    assert!(ninho_sites.join(r"blog-wordpress\.git\objects\ab\cdef1234").is_file());
    // Existing site preserved untouched; source XAMPP still intact.
    assert!(ninho_sites.join(r"loja-virtual\KEEP-ME.txt").is_file());
    assert!(!ninho_sites.join(r"loja-virtual\public\index.php").exists());
    assert!(xampp.join(r"htdocs\Portal São Paulo\relatório final.php").is_file());

    // Data copy excludes .pid, .err and .lock files while keeping InnoDB tablespaces.
    let copied_data = tmp.path().join("scratch-data");
    importer::copy_data(&custom_data, &copied_data).unwrap();
    assert!(copied_data.join("ibdata1").is_file());
    assert!(copied_data.join(r"loja_db\orders.ibd").is_file());
    assert!(copied_data.join(r"portal_db\users.ibd").is_file());
    assert!(!copied_data.join("mysqld.pid").exists());
    assert!(!copied_data.join("mysql_error.err").exists());
    assert!(!copied_data.join("aria_log.lock").exists());

    // Verify in_use detects locked ibdata1 on Windows.
    assert!(!importer::in_use(&custom_data));
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _lock = fs::OpenOptions::new().read(true).share_mode(0).open(custom_data.join("ibdata1")).unwrap();
        assert!(importer::in_use(&custom_data));
    }
    assert!(!importer::in_use(&custom_data));

    // XAMPP stale my.ini datadir falls back to mysql\data.
    write_file(&xampp.join(r"mysql\bin\my.ini"), b"[mysqld]\ndatadir=\"Z:/nonexistent/path/data\"\n");
    let found_fallback = importer::find_in(&ninho, &xampp).unwrap();
    assert_eq!(importer::norm(found_fallback.data_dir.as_ref().unwrap()), importer::norm(&custom_data));
}

#[cfg(windows)]
#[test]
fn wampserver_realistic_tree_spaces_quotes_and_wampmanager_conf() {
    let tmp = TempDir::new("wamp");
    let ninho = tmp.path().join("Ninho");
    let wamp = tmp.path().join("Meus Servidores").join("Wamp Server 64");

    // Authentic wampmanager.conf + wampmanager.exe.
    write_file(
        &wamp.join("wampmanager.conf"),
        b"[main]\nlanguage = \"portuguese\"\n[mysql]\nmysqlVersion = \"8.0.31\"\n[mariadb]\nmariadbVersion = \"11.4.2\"\n",
    );
    write_file(&wamp.join("wampmanager.exe"), b"MZ\x90\x00wamp");

    // Built-in WAMP files/folders that must be filtered out.
    for dir in ["wampthemes", "wamplangues", "wamp_tools", ".idea"] {
        write_file(&wamp.join("www").join(dir).join("a.txt"), b"wamp");
    }
    for file in ["index.php", "add_vhost.php", "favicon.ico"] {
        write_file(&wamp.join("www").join(file), b"wamp");
    }

    // Multiple sites with spaces, accents and punctuation.
    write_file(&wamp.join(r"www\CRM Jurídico\index.php"), b"<?php echo 'crm';");
    write_file(&wamp.join(r"www\api-pagamentos\v1\routes.php"), b"<?php // routes");
    write_file(&wamp.join(r"www\cliente ação #1\index.html"), b"<h1>ok</h1>");

    // Two DB engines: older MySQL 8.0.31 and newer MariaDB 11.4.2.
    fake_mysql_bin(&wamp.join(r"bin\mysql\mysql8.0.31\bin"));
    let maria_dir = wamp.join(r"bin\mariadb\mariadb11.4.2");
    fake_mariadb_bin(&maria_dir.join("bin"));
    write_file(&maria_dir.join(r"data\ibdata1"), b"default-data");

    // Custom datadir with spaces, accents, quotes and inline comment inside real WAMP section [wampmariadb64].
    let custom_data = wamp.join("dados produção #2");
    write_file(&custom_data.join("ibdata1"), b"custom-maria-data");
    write_file(
        &maria_dir.join("my.ini"),
        format!(
            "\u{feff}[client]\ndatadir=\"C:/wrong\"\n[wampmariadb64] ; WampServer 64-bit service\ndatadir = '{}' # ativo\n",
            custom_data.display().to_string().replace('\\', "/")
        )
        .as_bytes(),
    );

    let found = importer::find_in(&ninho, &wamp).expect("must detect WampServer");
    assert_eq!(found.kind, importer::Kind::Wamp);
    assert_eq!(found.sites, vec!["api-pagamentos", "cliente ação #1", "CRM Jurídico"]);
    assert_eq!(found.mysql_bin.as_deref(), Some(maria_dir.join("bin").as_path()));
    assert_eq!(importer::norm(found.data_dir.as_ref().unwrap()), importer::norm(&custom_data));

    // Stale datadir in my.ini must fall back to MariaDB's own `data` directory (regression test).
    write_file(&maria_dir.join("my.ini"), b"[wampmariadb64]\ndatadir=\"D:/moved/missing/data\"\n");
    let found_stale = importer::find_in(&ninho, &wamp).unwrap();
    assert_eq!(importer::norm(found_stale.data_dir.as_ref().unwrap()), importer::norm(&maria_dir.join("data")));

    // Even without wampmanager.conf and wampmanager.exe, WAMP must still be detected via www\wampthemes / bin\mariadb.
    fs::remove_file(wamp.join("wampmanager.conf")).unwrap();
    fs::remove_file(wamp.join("wampmanager.exe")).unwrap();
    let found_no_conf = importer::find_in(&ninho, &wamp).unwrap();
    assert_eq!(found_no_conf.kind, importer::Kind::Wamp);
    assert_eq!(found_no_conf.sites, vec!["api-pagamentos", "cliente ação #1", "CRM Jurídico"]);

    // Selective copy (`only`) with accented/spaced site name and path traversal attempt ignored.
    let dest = ninho.join("sites");
    let only = vec!["CRM Jurídico".to_string(), "..".to_string(), "nao-existe".to_string()];
    let (copied, skipped) = importer::copy_sites(&found_no_conf, &dest, &only, &|_| {}).unwrap();
    assert_eq!(copied, vec!["CRM Jurídico"]);
    assert!(skipped.is_empty());
    assert!(dest.join(r"CRM Jurídico\index.php").is_file());
    assert!(!dest.join("api-pagamentos").exists());
}

#[cfg(windows)]
#[test]
fn laragon_realistic_tree_vhosts_and_mysql_mariadb() {
    let tmp = TempDir::new("laragon");
    let ninho = tmp.path().join("Ninho");
    let laragon = tmp.path().join("laragon");

    // Authentic Laragon vhosts and www sites.
    write_file(
        &laragon.join(r"etc\apache2\sites-enabled\auto.app-financeiro.test.conf"),
        b"<VirtualHost *:80>\n  DocumentRoot \"C:/laragon/www/app-financeiro/public\"\n  ServerName app-financeiro.test\n</VirtualHost>\n",
    );
    write_file(
        &laragon.join(r"etc\apache2\sites-enabled\auto.saas-v2.test.conf"),
        b"<VirtualHost *:80>\n  DocumentRoot \"C:/laragon/www/saas-v2\"\n  ServerName saas-v2.test\n</VirtualHost>\n",
    );
    write_file(&laragon.join(r"www\app-financeiro\public\index.php"), b"<?php echo 'fin';");
    write_file(&laragon.join(r"www\Café & Código\index.php"), b"<?php echo 'cafe';");
    write_file(&laragon.join(r"www\saas-v2\composer.json"), b"{\"name\":\"acme/saas\"}");
    write_file(&laragon.join(r"www\.well-known\acme-challenge\tok"), b"dot-ignored");

    // Laragon MySQL + plain `data\mysql` folder (no version suffix).
    fake_mysql_bin(&laragon.join(r"bin\mysql\mysql-8.0.30-winx64\bin"));
    write_file(&laragon.join(r"data\mysql\ibdata1"), b"laragon-mysql");
    write_file(&laragon.join(r"data\mysql\app_financeiro\db.opt"), b"default-character-set=utf8mb4\n");

    let found = importer::find_in(&ninho, &laragon).expect("must detect Laragon");
    assert_eq!(found.kind, importer::Kind::Laragon);
    assert_eq!(found.sites, vec!["app-financeiro", "Café & Código", "saas-v2"]);
    assert_eq!(found.mysql_bin.as_deref(), Some(laragon.join(r"bin\mysql\mysql-8.0.30-winx64\bin").as_path()));
    assert_eq!(found.data_dir.as_deref(), Some(laragon.join(r"data\mysql").as_path()));

    // Copy all Laragon sites into Ninho.
    let dest = ninho.join("www");
    let (copied, skipped) = importer::copy_sites(&found, &dest, &[], &|_| {}).unwrap();
    assert_eq!(copied, vec!["app-financeiro", "Café & Código", "saas-v2"]);
    assert!(skipped.is_empty());
    assert_eq!(fs::read(dest.join(r"Café & Código\index.php")).unwrap(), b"<?php echo 'cafe';");

    // Laragon with MariaDB engine + data\mariadb-10.11.
    let laragon_maria = tmp.path().join("laragon-mariadb");
    write_file(&laragon_maria.join(r"etc\apache2\sites-enabled\00-default.conf"), b"# vhost");
    write_file(&laragon_maria.join(r"www\erp\index.php"), b"<?php");
    fake_mariadb_bin(&laragon_maria.join(r"bin\mariadb\mariadb-10.11.6-winx64\bin"));
    write_file(&laragon_maria.join(r"data\mariadb-10.11\ibdata1"), b"maria");

    let found_maria = importer::find_in(&ninho, &laragon_maria).expect("must detect Laragon with MariaDB");
    assert_eq!(found_maria.kind, importer::Kind::Laragon);
    assert_eq!(
        found_maria.mysql_bin.as_deref(),
        Some(laragon_maria.join(r"bin\mariadb\mariadb-10.11.6-winx64\bin").as_path())
    );
    assert_eq!(found_maria.data_dir.as_deref(), Some(laragon_maria.join(r"data\mariadb-10.11").as_path()));
}

#[cfg(windows)]
#[test]
fn importer_edge_cases_recursion_permissions_missing_and_db_guards() {
    let tmp = TempDir::new("edges");
    let ninho = tmp.path().join("Ninho");
    let xampp = tmp.path().join("xampp");

    write_file(&xampp.join(r"htdocs\ok-site\index.php"), b"ok");
    write_file(&xampp.join(r"htdocs\disappears\index.php"), b"gone");
    write_file(&xampp.join(r"htdocs\locked-site\a-readonly.txt"), b"ro-first");
    write_file(&xampp.join(r"htdocs\locked-site\z-locked.bin"), b"locked");
    write_file(&xampp.join(r"htdocs\file-collision\index.php"), b"site");

    // Mark a-readonly.txt as read-only so we verify partial-copy cleanup removes read-only files on Windows!
    let ro_src = xampp.join(r"htdocs\locked-site\a-readonly.txt");
    let mut ro = fs::metadata(&ro_src).unwrap().permissions();
    ro.set_readonly(true);
    fs::set_permissions(&ro_src, ro).unwrap();

    let found = importer::find_in(&ninho, &xampp).unwrap();
    assert_eq!(found.sites, vec!["disappears", "file-collision", "locked-site", "ok-site"]);

    // 1. Refuse copying into the same folder OR into a subfolder of `f.www` (prevents infinite recursion!).
    assert!(importer::copy_sites(&found, &found.www, &[], &|_| {}).is_err());
    assert!(importer::copy_sites(&found, &found.www.join("ninho-inside"), &[], &|_| {}).is_err());
    assert!(importer::copy_sites(&found, &found.www.join(r"ok-site\nested"), &[], &|_| {}).is_err());

    // 2. Destination already has a file (not dir) with same name as a site -> skipped, file untouched.
    let dest = ninho.join("www");
    write_file(&dest.join("file-collision"), b"existing-file");

    // 3. Remove `disappears` after `find_in` to simulate a vanished folder.
    fs::remove_dir_all(xampp.join(r"htdocs\disappears")).unwrap();

    // 4. Lock `locked-site\z-locked.bin` exclusively so `fs::copy` fails partway through after copying `a-readonly.txt`.
    let (copied, skipped) = {
        use std::os::windows::fs::OpenOptionsExt;
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(xampp.join(r"htdocs\locked-site\z-locked.bin"))
            .unwrap();
        importer::copy_sites(&found, &dest, &[], &|_| {}).unwrap()
    };

    assert_eq!(copied, vec!["ok-site"]);
    assert_eq!(skipped, vec!["disappears", "file-collision", "locked-site"]);
    assert!(dest.join(r"ok-site\index.php").is_file());
    // Vanished and failed-halfway sites must leave ZERO leftover directories behind!
    assert!(!dest.join("disappears").exists());
    assert!(!dest.join("locked-site").exists(), "half-copied read-only folder must be cleaned up completely");
    assert_eq!(fs::read(dest.join("file-collision")).unwrap(), b"existing-file");

    // 5. Database guard checks: no mysql_bin -> clear error.
    let err_no_db = importer::dump_databases(&found, &ninho, 3306, "", &|_| {}).unwrap_err();
    assert!(err_no_db.contains("no MySQL/MariaDB"), "got: {err_no_db}");

    // 6. Database guard: missing data_dir -> clear error (using a free ninho_port that doesn't match any open port).
    let xampp_no_data = tmp.path().join("xampp-nodata");
    write_file(&xampp_no_data.join(r"htdocs\s\index.php"), b"x");
    fake_mysql_bin(&xampp_no_data.join(r"mysql\bin"));
    let f_nodata = importer::find_in(&ninho, &xampp_no_data).unwrap();
    assert!(f_nodata.mysql_bin.is_some() && f_nodata.data_dir.is_none());

    // 7. Database guard: locked ibdata1 refuses temporary server start.
    let xampp_locked_db = tmp.path().join("xampp-locked-db");
    write_file(&xampp_locked_db.join(r"htdocs\s\index.php"), b"x");
    fake_mysql_bin(&xampp_locked_db.join(r"mysql\bin"));
    write_file(&xampp_locked_db.join(r"mysql\data\ibdata1"), b"innodb");
    let f_locked_db = importer::find_in(&ninho, &xampp_locked_db).unwrap();
    {
        use std::os::windows::fs::OpenOptionsExt;
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(xampp_locked_db.join(r"mysql\data\ibdata1"))
            .unwrap();
        let err = importer::dump_databases(&f_locked_db, &ninho, 3306, "", &|_| {}).unwrap_err();
        assert!(
            err.contains("locked") || err.contains("still running") || importer::needs_password(&err),
            "unexpected error: {err}"
        );
    }

    // 8. load_dump rejects non-.sql files and stopped MySQL.
    let free_l = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let closed_port = free_l.local_addr().unwrap().port();
    drop(free_l);
    let s = settings::Settings::for_test(closed_port, None);
    assert!(importer::load_dump(&s, &tmp.path().join("backup.zip"), "").unwrap_err().contains(".sql"));
    assert!(importer::load_dump(&s, &tmp.path().join("backup.sql"), "").unwrap_err().contains("not running"));

    // 9. UNC path normalization consistency.
    assert_eq!(importer::norm(Path::new(r"\\?\UNC\Srv\Share\Data\")), r"\\srv\share\data");
    assert_eq!(importer::norm(Path::new(r"\\Srv\Share\Data/")), r"\\srv\share\data");
    assert_eq!(importer::norm(Path::new(r"\\?\C:\Xampp\Htdocs\")), r"c:\xampp\htdocs");
}
