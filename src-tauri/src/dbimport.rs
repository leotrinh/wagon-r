//! Import an existing MySQL data folder (from any other local stack) by COPYING it
//! into Wagon R's data dir. The source is only read, never opened for writing.

use crate::config::Settings;
use crate::discovery::{self, Kind};
use anyhow::{bail, Context};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub source: PathBuf,
    pub databases: Vec<String>,
    pub size_mb: u64,
    /// MySQL version that wrote the folder, read from mysql_upgrade_info / ibdata (best effort).
    pub server_version: Option<String>,
    /// Wagon R MySQL install that will run it.
    pub use_version: Option<String>,
    pub target: Option<PathBuf>,
}

fn size(p: &Path) -> u64 {
    std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| {
        let m = e.metadata().ok();
        if m.as_ref().is_some_and(|m| m.is_dir()) { size(&e.path()) } else { m.map(|m| m.len()).unwrap_or(0) }
    }).sum()
}

/// MySQL encodes special chars in folder names: `a@002eb` = `a.b`.
pub fn decode_name(n: &str) -> String {
    let mut out = String::new();
    let mut rest = n;
    while let Some(i) = rest.find('@') {
        out += &rest[..i];
        let code = rest.get(i + 1..i + 5).and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32);
        match code { Some(c) => { out.push(c); rest = &rest[i + 5..]; } None => { out.push('@'); rest = &rest[i + 1..]; } }
    }
    out + rest
}

const SYSTEM: &[&str] = &["mysql", "performance_schema", "sys", "#innodb_redo", "#innodb_temp"];

fn server_version(src: &Path) -> Option<String> {
    // MySQL 8.0 writes the version into mysql_upgrade_info (pre 8.0.16) or the error log; the
    // most reliable cheap hint is the redo log format: 8.0.30+ uses #innodb_redo.
    if let Ok(v) = std::fs::read_to_string(src.join("mysql_upgrade_info")) {
        return Some(v.trim_matches(char::from(0)).trim().to_string());
    }
    if src.join("#innodb_redo").is_dir() { Some("8.0.30+".into()) } else { None }
}

pub fn inspect(s: &Settings, src: &Path) -> anyhow::Result<Plan> {
    if !src.join("mysql").is_dir() || !src.join("ibdata1").is_file() {
        bail!("{} is not a MySQL data folder (no mysql/ or ibdata1)", src.display());
    }
    let mut dbs: Vec<String> = std::fs::read_dir(src)?.flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !SYSTEM.contains(&n.as_str()))
        .map(|n| decode_name(&n))
        .collect();
    dbs.sort();
    let inst = discovery::selected(s, Kind::Mysql);
    Ok(Plan {
        source: src.to_path_buf(),
        databases: dbs,
        size_mb: size(src) / (1 << 20),
        server_version: server_version(src),
        target: inst.as_ref().map(|i| crate::services::mysql_datadir(s, i)),
        use_version: inst.map(|i| i.version),
    })
}

/// Fails if another mysqld holds the folder (copying a live InnoDB folder gives a broken copy).
#[cfg(windows)]
fn ensure_not_in_use(src: &Path) -> anyhow::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    // Read-only open that refuses to share: fails while mysqld has ibdata1 open. Nothing is written.
    std::fs::OpenOptions::new().read(true).share_mode(0).open(src.join("ibdata1"))
        .map(|_| ())
        .map_err(|_| anyhow::anyhow!("the folder is in use by a running MySQL; stop that MySQL first"))
}
#[cfg(not(windows))]
fn ensure_not_in_use(_: &Path) -> anyhow::Result<()> { Ok(()) }

pub fn copy_dir(from: &Path, to: &Path, done: &mut u64, progress: &dyn Fn(u64)) -> anyhow::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        let p = e.path();
        let name = e.file_name();
        let n = name.to_string_lossy();
        if n.ends_with(".pid") || n.ends_with(".sock") { continue; }
        if p.is_dir() {
            copy_dir(&p, &to.join(&name), done, progress)?;
        } else {
            *done += std::fs::copy(&p, to.join(&name)).with_context(|| format!("copy {}", p.display()))?;
            progress(*done);
        }
    }
    Ok(())
}

/// Copies `src` into Wagon R's MySQL data dir. An existing Wagon R data dir is kept
/// as `<dir>.bak-<unix time>`. MySQL must be stopped in Wagon R.
pub fn import(s: &Settings, src: &Path, progress: &dyn Fn(u64)) -> anyhow::Result<PathBuf> {
    let plan = inspect(s, src)?;
    let target = plan.target.context("install MySQL in Wagon R first")?;
    let src_c = src.canonicalize()?;
    if target.exists() && target.canonicalize()? == src_c { bail!("source and target are the same folder"); }
    ensure_not_in_use(src)?;
    if target.exists() {
        let ts = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
        let bak = PathBuf::from(format!("{}.bak-{ts}", target.display()));
        std::fs::rename(&target, &bak).context("could not move the current Wagon R data aside (is Wagon R MySQL running?)")?;
    }
    let staging = PathBuf::from(format!("{}.importing", target.display()));
    let _ = std::fs::remove_dir_all(&staging);
    let mut done = 0;
    copy_dir(src, &staging, &mut done, progress)?;
    std::fs::rename(&staging, &target)?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes() {
        assert_eq!(decode_name("apps@002eproconarum@002ecom"), "apps.proconarum.com");
        assert_eq!(decode_name("e@002dcoffee"), "e-coffee");
        assert_eq!(decode_name("plain"), "plain");
    }

    #[test]
    fn imports_copy_and_leaves_source() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        for d in ["mysql", "shop", "a@002eb"] { std::fs::create_dir_all(src.join(d)).unwrap(); }
        std::fs::write(src.join("ibdata1"), b"x").unwrap();
        std::fs::write(src.join("shop/t.ibd"), b"data").unwrap();
        std::fs::write(src.join("host.pid"), b"1").unwrap();
        let s = Settings::load(&t.path().join("home")).unwrap();
        std::fs::create_dir_all(s.bin().join("mysql/mysql-8.0.40/bin")).unwrap();
        std::fs::write(s.bin().join("mysql/mysql-8.0.40/bin/mysqld.exe"), b"").unwrap();
        let p = inspect(&s, &src).unwrap();
        assert_eq!(p.databases, vec!["a.b", "shop"]);
        let before = std::fs::metadata(src.join("shop/t.ibd")).unwrap().modified().unwrap();
        let tgt = import(&s, &src, &|_| {}).unwrap();
        assert!(tgt.ends_with("mysql-8.0"));
        assert_eq!(std::fs::read(tgt.join("shop/t.ibd")).unwrap(), b"data");
        assert!(!tgt.join("host.pid").exists());
        assert!(src.join("host.pid").exists());
        assert_eq!(std::fs::metadata(src.join("shop/t.ibd")).unwrap().modified().unwrap(), before);
        // Second import keeps a backup of the first.
        import(&s, &src, &|_| {}).unwrap();
        assert!(std::fs::read_dir(s.data()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains(".bak-")));
    }
}
