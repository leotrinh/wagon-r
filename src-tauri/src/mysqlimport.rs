//! Import databases from another MySQL server (Laragon, XAMPP, a remote box…) into
//! Wagon R's MySQL with a live dump: `mysqldump | mysql`, using Wagon R's own client
//! tools. The source is only read over a client connection: its files, config and
//! data folder are never opened for writing, and its server is never started or stopped.

use crate::config::Settings;
use crate::discovery::{self, Kind};
use crate::services::{port_of, quiet};
use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    pub host: String,
    pub port: u16,
    pub user: String,
    #[serde(default)]
    pub password: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Found {
    /// e.g. "Laragon (D:\laragon)".
    pub label: String,
    pub root: String,
    pub version: Option<String>,
    pub port: u16,
    /// Its MySQL data folder (from my.ini datadir), for a folder copy.
    pub datadir: Option<String>,
    /// Something listens on the port (the source server looks started).
    pub running: bool,
}

pub const SYSTEM_DBS: &[&str] = &["information_schema", "mysql", "performance_schema", "sys"];

/// Reads `<root>\usr\laragon.ini` [mysql] Version and that version's my.ini port. Read-only.
pub fn laragon_info(root: &Path) -> Option<Found> {
    if !root.join("laragon.exe").exists() { return None; }
    let ini = std::fs::read_to_string(root.join("usr").join("laragon.ini")).unwrap_or_default();
    let mut in_mysql = false;
    let mut version = None;
    for l in ini.lines() {
        let l = l.trim();
        if l.starts_with('[') { in_mysql = l.eq_ignore_ascii_case("[mysql]"); continue; }
        if in_mysql {
            if let Some(v) = l.strip_prefix("Version=") { version = Some(v.trim().to_string()); }
        }
    }
    let my_ini = version.as_ref()
        .and_then(|v| std::fs::read_to_string(root.join("bin").join("mysql").join(v).join("my.ini")).ok())
        .unwrap_or_default();
    let port = parse_port(&my_ini).unwrap_or(3306);
    let datadir = parse_datadir(&my_ini).map(PathBuf::from)
        .or_else(|| version.as_ref().map(|v| root.join("data").join(format!("mysql-{}", v.trim_start_matches("mysql-").split('.').next().unwrap_or("8")))))
        .filter(|d| d.join("mysql").is_dir())
        .map(|d| d.display().to_string());
    Some(Found {
        label: format!("Laragon ({})", root.display()),
        root: root.display().to_string(),
        version,
        port,
        datadir,
        running: crate::ports::inspect(port).pid.is_some(),
    })
}

/// First `port=` under [mysqld] (or anywhere when there is no section).
pub fn parse_port(my_ini: &str) -> Option<u16> {
    let mut sec = String::new();
    let mut any = None;
    for l in my_ini.lines() {
        let l = l.trim();
        if l.starts_with('[') { sec = l.to_lowercase(); continue; }
        let Some(v) = l.strip_prefix("port") else { continue };
        let Some(v) = v.trim_start().strip_prefix('=') else { continue };
        let Ok(p) = v.trim().trim_matches('"').parse::<u16>() else { continue };
        if sec == "[mysqld]" { return Some(p); }
        any.get_or_insert(p);
    }
    any
}

/// `datadir=` under [mysqld], with forward slashes turned into backslashes.
pub fn parse_datadir(my_ini: &str) -> Option<String> {
    let mut sec = String::new();
    for l in my_ini.lines() {
        let l = l.trim();
        if l.starts_with('[') { sec = l.to_lowercase(); continue; }
        if sec != "[mysqld]" { continue; }
        let Some(v) = l.strip_prefix("datadir") else { continue };
        let Some(v) = v.trim_start().strip_prefix('=') else { continue };
        let v = v.trim().trim_matches('"').replace('/', "\\");
        if !v.is_empty() { return Some(v); }
    }
    None
}

/// Laragon installs: a running laragon.exe, X:\laragon, and X:\*\ one level deep.
pub fn detect() -> Vec<Found> {
    let mut roots: Vec<PathBuf> = vec![];
    if let Ok(o) = quiet(Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command",
        "Get-Process laragon -ErrorAction SilentlyContinue | ForEach-Object { Split-Path $_.Path }"])).output() {
        for l in String::from_utf8_lossy(&o.stdout).lines() { if !l.trim().is_empty() { roots.push(PathBuf::from(l.trim())); } }
    }
    for d in b'C'..=b'Z' {
        let drive = PathBuf::from(format!("{}:\\", d as char));
        if !drive.exists() { continue; }
        roots.push(drive.join("laragon"));
        if let Ok(rd) = std::fs::read_dir(&drive) {
            for e in rd.flatten().take(400) {
                let p = e.path();
                if !p.is_dir() { continue; }
                roots.push(p.clone());
                if let Ok(sub) = std::fs::read_dir(&p) {
                    for s in sub.flatten().take(200) { if s.path().is_dir() { roots.push(s.path()); } }
                }
            }
        }
    }
    let mut out: Vec<Found> = vec![];
    for r in roots {
        if let Some(f) = laragon_info(&r) {
            if !out.iter().any(|x| x.root.eq_ignore_ascii_case(&f.root)) { out.push(f); }
        }
    }
    out
}

fn client(s: &Settings, exe: &str) -> anyhow::Result<PathBuf> {
    let i = discovery::selected(s, Kind::Mysql).context("MySQL is not installed in Wagon R")?;
    Ok(i.path.join("bin").join(exe))
}

fn conn(cmd: &mut Command, src: &Source) {
    cmd.arg(format!("-h{}", src.host)).arg(format!("-P{}", src.port)).arg(format!("-u{}", src.user))
        .arg("--protocol=TCP").arg("--default-character-set=utf8mb4");
    // password through the environment, never on the command line
    cmd.env("MYSQL_PWD", &src.password);
}

fn target(s: &Settings) -> Source {
    Source { host: "127.0.0.1".into(), port: port_of(s, Kind::Mysql), user: "root".into(), password: String::new() }
}

fn check_not_self(s: &Settings, src: &Source) -> anyhow::Result<()> {
    let local = matches!(src.host.as_str(), "127.0.0.1" | "localhost" | "::1");
    if local && src.port == port_of(s, Kind::Mysql) { bail!("that is Wagon R's own MySQL (port {}); pick the other server's port", src.port); }
    Ok(())
}

/// Databases on the source server, without the system ones.
pub fn list(s: &Settings, src: &Source) -> anyhow::Result<Vec<String>> {
    check_not_self(s, src)?;
    let mut cmd = Command::new(client(s, "mysql.exe")?);
    conn(&mut cmd, src);
    let out = quiet(cmd.args(["-N", "-B", "-e", "SHOW DATABASES"])).output()?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if err.contains("2003") || err.contains("Can't connect") {
            bail!("No MySQL answers on {}:{}. Start that MySQL in its own app (Wagon R never starts or stops it), then try again.", src.host, src.port);
        }
        bail!("{err}");
    }
    Ok(String::from_utf8_lossy(&out.stdout).lines().map(|l| l.trim().to_string())
        .filter(|d| !d.is_empty() && !SYSTEM_DBS.contains(&d.as_str())).collect())
}

fn db_exists(s: &Settings, db: &str) -> anyhow::Result<bool> {
    let mut cmd = Command::new(client(s, "mysql.exe")?);
    conn(&mut cmd, &target(s));
    let out = quiet(cmd.args(["-N", "-B", "-e", &format!("SHOW DATABASES LIKE '{}'", db.replace('\'', "''").replace('_', "\\_"))])).output()?;
    if !out.status.success() { bail!("Wagon R's MySQL is not running: start it first ({})", String::from_utf8_lossy(&out.stderr).trim()); }
    Ok(!String::from_utf8_lossy(&out.stdout).trim().is_empty())
}

fn valid_db(db: &str) -> bool { !db.is_empty() && db.len() <= 64 && !db.contains('`') && !db.contains('\0') }

#[derive(Debug, Clone, Serialize)]
pub struct Outcome { pub db: String, pub ok: bool, pub message: String }

/// Copies each database: `mysqldump` (consistent snapshot, read-only on the source)
/// piped into Wagon R's `mysql`. Existing target databases are skipped unless `replace`.
pub fn import(s: &Settings, src: &Source, dbs: &[String], replace: bool, log: impl Fn(&str)) -> anyhow::Result<Vec<Outcome>> {
    check_not_self(s, src)?;
    let dump = client(s, "mysqldump.exe")?;
    let mysql = client(s, "mysql.exe")?;
    let tgt = target(s);
    let mut res = vec![];
    for db in dbs {
        if !valid_db(db) { res.push(Outcome { db: db.clone(), ok: false, message: "invalid name".into() }); continue; }
        if db_exists(s, db)? && !replace {
            res.push(Outcome { db: db.clone(), ok: false, message: "already exists in Wagon R (skipped)".into() });
            continue;
        }
        log(&format!("Copying {db}…"));
        let mut m = Command::new(&mysql);
        conn(&mut m, &tgt);
        let q = format!("DROP DATABASE IF EXISTS `{db}`; CREATE DATABASE `{db}` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;");
        let o = quiet(m.args(["-e", &q])).output()?;
        if !o.status.success() { res.push(Outcome { db: db.clone(), ok: false, message: String::from_utf8_lossy(&o.stderr).trim().into() }); continue; }

        let mut d = Command::new(&dump);
        conn(&mut d, src);
        d.args(["--single-transaction", "--quick", "--routines", "--triggers", "--events", "--hex-blob",
                "--no-tablespaces", "--set-gtid-purged=OFF", "--skip-lock-tables", db])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut dc = quiet(&mut d).spawn()?;
        let mut l = Command::new(&mysql);
        conn(&mut l, &tgt);
        l.arg(db).stdin(Stdio::from(dc.stdout.take().unwrap())).stdout(Stdio::null()).stderr(Stdio::piped());
        let lc = quiet(&mut l).spawn()?;
        let lo = lc.wait_with_output()?;
        let dout = dc.wait_with_output()?;
        let derr = String::from_utf8_lossy(&dout.stderr).lines().filter(|x| !x.contains("Using a password")).collect::<Vec<_>>().join(" ");
        let lerr = String::from_utf8_lossy(&lo.stderr).lines().filter(|x| !x.contains("Using a password")).collect::<Vec<_>>().join(" ");
        if dout.status.success() && lo.status.success() {
            let tables = count_tables(s, db).unwrap_or(0);
            res.push(Outcome { db: db.clone(), ok: true, message: format!("{tables} tables") });
        } else {
            res.push(Outcome { db: db.clone(), ok: false, message: format!("{derr} {lerr}").trim().to_string() });
        }
    }
    Ok(res)
}

pub fn count_tables(s: &Settings, db: &str) -> anyhow::Result<usize> {
    let mut cmd = Command::new(client(s, "mysql.exe")?);
    conn(&mut cmd, &target(s));
    let out = quiet(cmd.args(["-N", "-B", "-e", &format!("SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='{}'", db.replace('\'', "''"))])).output()?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn port_parse() {
        assert_eq!(parse_port("[client]\nport=3307\n[mysqld]\ndatadir=x\nport = 3308\n"), Some(3308));
        assert_eq!(parse_port("port=3310\n"), Some(3310));
        assert_eq!(parse_port("[mysqld]\nbasedir=x\n"), None);
        assert_eq!(parse_datadir("[mysqld]\ndatadir= \"D:/L/data/mysql-8\"\n").as_deref(), Some(r"D:\L\data\mysql-8"));
    }
    #[test]
    fn db_names() {
        assert!(valid_db("conarum_support_dev"));
        assert!(!valid_db("a`b"));
    }
}
