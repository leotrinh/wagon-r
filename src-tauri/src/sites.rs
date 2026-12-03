//! Quick create: a new site folder in www/ from a template (blank PHP, static HTML,
//! WordPress, Laravel), optionally with its own MySQL database.

use crate::config::Settings;
use crate::discovery::{self, Kind};
use crate::services::{port_of, quiet};
use anyhow::{bail, Context};
use serde::Deserialize;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Deserialize)]
pub struct NewSite {
    /// Folder name, also the sub-domain (`<name>.<tld>`).
    pub name: String,
    /// "php" | "html" | "wordpress" | "laravel"
    pub stack: String,
    /// Create a database named after the site.
    pub database: bool,
}

pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 63 && !n.starts_with('-') && !n.ends_with('-')
        && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

pub fn db_name(site: &str) -> String { site.replace('-', "_") }

/// Returns the domain of the new site.
pub fn create(s: &Settings, req: &NewSite, log: impl Fn(&str)) -> anyhow::Result<String> {
    let name = req.name.trim().to_lowercase();
    if !valid_name(&name) { bail!("Use lowercase letters, digits and dashes for the site name"); }
    let dir = s.www().join(&name);
    if dir.exists() { bail!("{} already exists", dir.display()); }
    let domain = format!("{name}.{}", s.tld);
    let db = db_name(&name);
    if req.database {
        log("Creating database…");
        create_db(s, &db)?;
    }
    let res = match req.stack.as_str() {
        "html" => { std::fs::create_dir_all(&dir)?; std::fs::write(dir.join("index.html"), html_page(&domain))?; Ok(()) }
        "php" => { std::fs::create_dir_all(&dir)?; std::fs::write(dir.join("index.php"), php_page(&domain))?; Ok(()) }
        "wordpress" => wordpress(s, &dir, req.database.then_some(db.as_str()), &log),
        "laravel" => laravel(s, &dir, &log),
        other => Err(anyhow::anyhow!("Unknown stack {other}")),
    };
    if let Err(err) = res {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(err);
    }
    Ok(domain)
}

fn html_page(domain: &str) -> String {
    format!("<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>{domain}</title></head>\n<body><h1>{domain}</h1><p>Served by Wagon R.</p></body></html>\n")
}

fn php_page(domain: &str) -> String {
    format!("<?php\n// {domain} - created by Wagon R\n?>\n<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>{domain}</title></head>\n<body><h1>{domain}</h1><p>PHP <?= PHP_VERSION ?> is running.</p></body></html>\n")
}

fn create_db(s: &Settings, db: &str) -> anyhow::Result<()> {
    let i = discovery::selected(s, Kind::Mysql).context("MySQL is not installed")?;
    let out = quiet(Command::new(i.path.join("bin/mysql.exe"))
        .args(["-h127.0.0.1", "-uroot", &format!("-P{}", port_of(s, Kind::Mysql))])
        .args(["-e", &format!("CREATE DATABASE IF NOT EXISTS `{db}` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci")]))
        .output()?;
    if !out.status.success() {
        bail!("Could not create database (is MySQL running?): {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

fn download(url: &str, to: &Path) -> anyhow::Result<()> {
    let mut r = crate::downloader::client()?.get(url).send()?.error_for_status()?;
    let mut f = std::fs::File::create(to)?;
    std::io::copy(&mut r, &mut f)?;
    Ok(())
}

fn wordpress(s: &Settings, dir: &Path, db: Option<&str>, log: &impl Fn(&str)) -> anyhow::Result<()> {
    log("Downloading WordPress…");
    std::fs::create_dir_all(s.tmp())?;
    let zip = s.tmp().join("wordpress-latest.zip");
    download("https://wordpress.org/latest.zip", &zip)?;
    log("Extracting…");
    crate::downloader::extract(&zip, dir)?;
    let _ = std::fs::remove_file(&zip);
    if let Some(db) = db {
        let sample = std::fs::read_to_string(dir.join("wp-config-sample.php"))?;
        let cfg = sample
            .replace("database_name_here", db)
            .replace("username_here", "root")
            .replace("password_here", "")
            .replace("'localhost'", &format!("'127.0.0.1:{}'", port_of(s, Kind::Mysql)));
        std::fs::write(dir.join("wp-config.php"), cfg)?;
    }
    Ok(())
}

fn laravel(s: &Settings, dir: &Path, log: &impl Fn(&str)) -> anyhow::Result<()> {
    let php = discovery::selected(s, Kind::Php).context("PHP is not installed")?.path.join("php.exe");
    let composer = s.bin().join("composer").join("composer.phar");
    if !composer.exists() {
        log("Downloading Composer…");
        std::fs::create_dir_all(composer.parent().unwrap())?;
        download("https://getcomposer.org/download/latest-stable/composer.phar", &composer)?;
    }
    log("composer create-project laravel/laravel (this takes a minute)…");
    let cli_dir = php_cli_ini(s, &php)?;
    let mut cmd = Command::new(&php);
    let out = quiet(cmd.env("PHPRC", &cli_dir).arg(&composer)
        .args(["create-project", "laravel/laravel", "--prefer-dist", "--no-interaction", "--no-progress"])
        .arg(dir)
        .env("COMPOSER_HOME", s.bin().join("composer").join("home")))
        .output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = err.lines().rev().take(6).collect();
        bail!("composer failed: {}", tail.into_iter().rev().collect::<Vec<_>>().join(" | "));
    }
    Ok(())
}

/// Databases on the running MySQL (empty when MySQL is down).
pub fn list_dbs(s: &Settings) -> Vec<String> {
    let Some(i) = discovery::selected(s, Kind::Mysql) else { return vec![] };
    let Ok(out) = quiet(Command::new(i.path.join("bin/mysql.exe"))
        .args(["-h127.0.0.1", "-uroot", &format!("-P{}", port_of(s, Kind::Mysql)), "-N", "-e", "SHOW DATABASES"]))
        .output() else { return vec![] };
    if !out.status.success() { return vec![]; }
    String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

const ADMINER_URL: &str = "https://github.com/vrana/adminer/releases/download/v4.8.1/adminer-4.8.1-mysql-en.php";
static ADMINER: std::sync::Mutex<Option<(std::process::Child, u16)>> = std::sync::Mutex::new(None);

/// Local DB manager: Adminer (Apache-2.0) served by PHP's built-in server on 127.0.0.1.
/// The wrapper signs in as root with the stack's empty password (local only).
/// Returns the URL that opens `db` (or the server overview).
pub fn db_manager(s: &Settings, db: Option<&str>) -> anyhow::Result<String> {
    let dir = s.bin().join("adminer");
    std::fs::create_dir_all(&dir)?;
    let core = dir.join("adminer.php");
    if !core.exists() { download(ADMINER_URL, &core)?; }
    let mport = port_of(s, Kind::Mysql);
    std::fs::write(dir.join("index.php"), format!(r#"<?php
// Wagon R: local-only Adminer wrapper (root, empty password).
function adminer_object() {{
    class WagonAdminer extends Adminer {{
        function name() {{ return 'Wagon R DB'; }}
        function credentials() {{ return array('127.0.0.1:{mport}', 'root', ''); }}
        function login($login, $password) {{ return true; }}
        function database() {{ return isset($_GET['db']) ? $_GET['db'] : null; }}
    }}
    return new WagonAdminer;
}}
// First visit: sign in automatically (Adminer keeps the session afterwards).
if (!isset($_GET['username']) && empty($_POST)) {{
    $_POST['auth'] = array('driver' => 'server', 'server' => '127.0.0.1:{mport}', 'username' => 'root', 'password' => '', 'db' => isset($_GET['db']) ? $_GET['db'] : '', 'permanent' => 1);
}}
include __DIR__ . '/adminer.php';
"#))?;
    let mut g = ADMINER.lock().unwrap();
    let alive = match g.as_mut() { Some((c, _)) => c.try_wait().ok().flatten().is_none(), None => false };
    if !alive {
        let php = discovery::selected(s, Kind::Php).context("PHP is not installed")?.path.join("php.exe");
        let port = (8765..8800).find(|p| crate::ports::is_free(*p)).context("no free port for the DB manager")?;
        let cli = php_cli_ini(s, &php)?;
        let child = quiet(Command::new(&php).env("PHPRC", &cli).args(["-S", &format!("127.0.0.1:{port}"), "-t"]).arg(&dir)
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()))
            .spawn()?;
        *g = Some((child, port));
        std::thread::sleep(std::time::Duration::from_millis(400));
    }
    let port = g.as_ref().unwrap().1;
    let mut url = format!("http://127.0.0.1:{port}/");
    if let Some(db) = db { url.push_str(&format!("?db={db}")); }
    Ok(url)
}

pub fn stop_db_manager() {
    if let Some((mut c, _)) = ADMINER.lock().unwrap().take() { let _ = c.kill(); }
}

/// CLI php.ini with the extensions Composer, Laravel and Adminer need.
fn php_cli_ini(s: &Settings, php: &Path) -> anyhow::Result<std::path::PathBuf> {
    let ext = php.parent().unwrap().join("ext");
    let mut ini = format!("extension_dir=\"{}\"\nmemory_limit=-1\n", crate::config::fwd(&ext));
    for x in ["openssl", "curl", "zip", "fileinfo", "mbstring", "pdo_sqlite", "sqlite3", "mysqli", "pdo_mysql", "intl"] {
        if ext.join(format!("php_{x}.dll")).exists() { ini.push_str(&format!("extension={x}\n")); }
    }
    let cli_dir = s.bin().join("composer").join("cli");
    std::fs::create_dir_all(&cli_dir)?;
    std::fs::write(cli_dir.join("php.ini"), ini)?;
    Ok(cli_dir)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert!(valid_name("my-blog2"));
        assert!(!valid_name("My Blog"));
        assert!(!valid_name("-x"));
        assert!(!valid_name("a_b"));
        assert_eq!(db_name("my-blog"), "my_blog");
    }
    #[test]
    fn create_php_and_html() {
        let home = std::env::temp_dir().join(format!("wagonr-sites-{}", std::process::id()));
        let s = Settings { home: home.clone(), ..Default::default() };
        std::fs::create_dir_all(s.www()).unwrap();
        let d = create(&s, &NewSite { name: "demo".into(), stack: "php".into(), database: false }, |_| {}).unwrap();
        assert_eq!(d, format!("demo.{}", s.tld));
        assert!(s.www().join("demo/index.php").exists());
        create(&s, &NewSite { name: "page".into(), stack: "html".into(), database: false }, |_| {}).unwrap();
        assert!(s.www().join("page/index.html").exists());
        assert!(create(&s, &NewSite { name: "demo".into(), stack: "php".into(), database: false }, |_| {}).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }
}
