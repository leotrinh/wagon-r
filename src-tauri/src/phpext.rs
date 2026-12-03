//! PHP extensions: list what the selected PHP has, turn them on/off, and find + install
//! extra ones (PECL builds from windows.php.net, Xdebug from xdebug.org, the ionCube
//! loader from ioncube.com) matching the PHP's version, thread safety and compiler.

use crate::config::{fwd, Settings};
use crate::discovery::{self, Install, Kind};
use crate::services::{quiet, PHP_EXTS};
use anyhow::{bail, Context};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Zend extensions are loaded with zend_extension=.
const ZEND: &[&str] = &["opcache", "xdebug", "ioncube"];

/// Extensions offered in "Get more" (any other PECL name can be searched too).
pub const KNOWN: &[(&str, &str)] = &[
    ("ioncube", "ionCube Loader: runs encoded PHP files"),
    ("xdebug", "Step debugger and profiler"),
    ("mongodb", "MongoDB driver"),
    ("redis", "Redis client (phpredis)"),
    ("apcu", "In-memory user cache"),
    ("igbinary", "Fast binary serializer"),
    ("imagick", "ImageMagick image processing"),
    ("sqlsrv", "Microsoft SQL Server driver"),
    ("pdo_sqlsrv", "PDO driver for SQL Server"),
    ("memcache", "Memcached client"),
];

#[derive(Debug, Clone, Serialize)]
pub struct Ext {
    pub name: String,
    pub zend: bool,
    pub enabled: bool,
    /// The DLL is present in this PHP's ext folder.
    pub installed: bool,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PhpMeta {
    /// "8.3"
    pub minor: String,
    pub ts: bool,
    /// "vc15" | "vs16" | "vs17"
    pub vc: String,
}

pub fn ext_dir(i: &Install) -> PathBuf { i.path.join("ext") }

/// Version, thread safety and compiler of a PHP build (read from `php -i`).
pub fn meta(i: &Install) -> anyhow::Result<PhpMeta> {
    let out = quiet(Command::new(i.path.join("php.exe")).args(["-n", "-i"])).output()?;
    parse_meta(&String::from_utf8_lossy(&out.stdout)).context("cannot read PHP build info")
}

pub fn parse_meta(info: &str) -> Option<PhpMeta> {
    let field = |k: &str| info.lines().find(|l| l.starts_with(k)).and_then(|l| l.split("=>").nth(1)).map(|v| v.trim().to_string());
    let ver = field("PHP Version")?;
    let minor = ver.split('.').take(2).collect::<Vec<_>>().join(".");
    let ts = field("Thread Safety").map(|v| v == "enabled").unwrap_or(false);
    let comp = field("Compiler").unwrap_or_default();
    let vc = if comp.contains("2022") || comp.contains("VS17") { "vs17" } else if comp.contains("2019") || comp.contains("VS16") { "vs16" } else if comp.contains("2017") || comp.contains("VC15") { "vc15" } else if minor.starts_with('7') { "vc15" } else { "vs16" };
    Some(PhpMeta { minor, ts, vc: vc.into() })
}

fn ioncube_dll(i: &Install) -> Option<PathBuf> {
    std::fs::read_dir(ext_dir(i)).ok()?.flatten().map(|e| e.path())
        .find(|p| p.file_name().map(|n| n.to_string_lossy().starts_with("ioncube_loader_win_")).unwrap_or(false))
}

pub fn enabled(s: &Settings) -> Vec<String> {
    s.php_ext.clone().unwrap_or_else(|| {
        let mut v: Vec<String> = PHP_EXTS.iter().map(|x| x.to_string()).collect();
        v.push("opcache".into());
        v
    })
}

fn installed(i: &Install, name: &str) -> bool {
    if name == "ioncube" { return ioncube_dll(i).is_some(); }
    ext_dir(i).join(format!("php_{name}.dll")).is_file()
}

/// Everything in the ext folder plus the known extras.
pub fn list(s: &Settings, i: &Install) -> Vec<Ext> {
    let on = enabled(s);
    let mut names: Vec<String> = std::fs::read_dir(ext_dir(i)).map(|rd| rd.flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.strip_prefix("php_").and_then(|x| x.strip_suffix(".dll")).map(|x| x.to_string())
        }).collect()).unwrap_or_default();
    if ioncube_dll(i).is_some() { names.push("ioncube".into()); }
    for (k, _) in KNOWN { if !names.iter().any(|n| n == k) { names.push(k.to_string()); } }
    names.sort();
    names.dedup();
    names.into_iter().map(|n| Ext {
        zend: ZEND.contains(&n.as_str()),
        enabled: on.contains(&n) && installed(i, &n),
        installed: installed(i, &n),
        description: KNOWN.iter().find(|(k, _)| *k == n).map(|(_, d)| d.to_string()),
        name: n,
    }).collect()
}

/// php.ini lines that load the enabled extensions (ionCube must be the first Zend extension).
pub fn ini_lines(s: &Settings, i: &Install) -> String {
    let on = enabled(s);
    let mut c = String::from("\n; ---- Extensions (Wagon R) ----\n");
    if on.iter().any(|n| n == "ioncube") {
        if let Some(p) = ioncube_dll(i) { c += &format!("zend_extension = \"{}\"\n", fwd(&p)); }
    }
    for n in &on {
        if n == "ioncube" || !installed(i, n) { continue; }
        if ZEND.contains(&n.as_str()) { c += &format!("zend_extension = {n}\n"); } else { c += &format!("extension = {n}\n"); }
    }
    if on.iter().any(|n| n == "xdebug") && installed(i, "xdebug") {
        c += "xdebug.mode = debug,develop\nxdebug.start_with_request = trigger\nxdebug.client_port = 9003\n";
    }
    c
}

pub fn set(s: &mut Settings, name: &str, on: bool) {
    let mut v = enabled(s);
    v.retain(|x| x != name);
    if on { v.push(name.to_string()); }
    s.php_ext = Some(v);
}

fn valid(name: &str) -> bool {
    !name.is_empty() && name.len() < 40 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn get(url: &str) -> anyhow::Result<String> {
    Ok(crate::downloader::client()?.get(url).send()?.error_for_status()?.text()?)
}

fn save(url: &str, to: &Path) -> anyhow::Result<()> {
    let mut r = crate::downloader::client()?.get(url).send()?.error_for_status()?;
    let mut f = std::fs::File::create(to)?;
    std::io::copy(&mut r, &mut f)?;
    Ok(())
}

fn hrefs(html: &str) -> Vec<String> {
    let mut out = vec![];
    for q in ["href=\"", "href='"] {
        let end = &q[5..];
        let mut rest = html;
        while let Some(p) = rest.find(q) {
            rest = &rest[p + q.len()..];
            if let Some(e) = rest.find(end) { out.push(rest[..e].to_string()); rest = &rest[e..]; }
        }
    }
    out
}

fn stable(v: &str) -> bool { !v.to_lowercase().chars().any(|c| c.is_ascii_alphabetic()) }

fn vkey(v: &str) -> Vec<u32> { v.split(|c: char| !c.is_ascii_digit()).filter_map(|x| x.parse().ok()).collect() }

/// Downloads for `name` that fit this PHP, best first.
pub fn candidates(name: &str, m: &PhpMeta) -> anyhow::Result<Vec<String>> {
    if !valid(name) { bail!("invalid extension name"); }
    let ts = if m.ts { "ts" } else { "nts" };
    match name {
        "ioncube" => {
            let vc = if m.minor.starts_with('7') { "vc15" } else if m.vc == "vs17" { "vc17" } else { "vc16" };
            let t = if m.ts { "" } else { "nonts_" };
            Ok(vec![format!("https://downloads.ioncube.com/loader_downloads/ioncube_loaders_win_{t}{vc}_x86-64.zip")])
        }
        "xdebug" => {
            let page = get("https://xdebug.org/download/historical")?;
            let want = format!("-{}-{}-{}-x86_64.dll", m.minor, ts, m.vc);
            let mut c: Vec<String> = hrefs(&page).into_iter().filter(|h| h.contains("php_xdebug-") && h.ends_with(&want)).collect();
            c.sort_by_key(|h| { let v = h.split("php_xdebug-").nth(1).unwrap_or("").split('-').next().unwrap_or("").to_string(); (stable(&v), vkey(&v)) });
            c.dedup();
            if c.is_empty() { bail!("no Xdebug build for PHP {} {ts} {}", m.minor, m.vc); }
            Ok(c.into_iter().rev().take(4).map(|h| if h.starts_with("http") { h } else { format!("https://xdebug.org{h}") }).collect())
        }
        _ => {
            let base = format!("https://windows.php.net/downloads/pecl/releases/{name}/");
            let idx = get(&base).with_context(|| format!("{name} is not on PECL for Windows"))?;
            let mut vers: Vec<String> = hrefs(&idx).into_iter()
                .filter_map(|h| h.trim_end_matches('/').rsplit('/').next().map(|x| x.to_string()))
                .filter(|v| v.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false))
                .collect();
            vers.sort_by_key(|v| (stable(v), vkey(v)));
            vers.dedup();
            // Newest build of each x.y series: if the newest needs a newer PHP patch
            // release, an older series usually loads.
            let mut out = vec![];
            let mut seen: Vec<Vec<u32>> = vec![];
            for v in vers.iter().rev().take(40) {
                if out.len() >= 6 { break; }
                let series: Vec<u32> = vkey(v).into_iter().take(2).collect();
                if seen.contains(&series) { continue; }
                let Ok(list) = get(&format!("{base}{v}/")) else { continue };
                let file = format!("php_{name}-{v}-{}-{ts}-{}-x64.zip", m.minor, m.vc);
                if hrefs(&list).iter().any(|h| h.ends_with(&file)) { out.push(format!("{base}{v}/{file}")); seen.push(series); }
            }
            if out.is_empty() { bail!("no {name} build for PHP {} {ts} {} on PECL", m.minor, m.vc) }
            Ok(out)
        }
    }
}

/// Downloads and installs `name` into the PHP's ext folder; extra DLLs go next to php.exe.
/// Tries newer builds first and keeps the first one this PHP can really load.
pub fn install(s: &Settings, i: &Install, name: &str, log: impl Fn(&str)) -> anyhow::Result<String> {
    // "mongo" is the PHP 5 driver; everyone searching it wants mongodb.
    let name = match name { "mongo" => "mongodb", "phpredis" => "redis", "ioncube_loader" => "ioncube", n => n };
    let m = meta(i)?;
    log(&format!("Looking for {name} for PHP {} {} {}…", m.minor, if m.ts { "TS" } else { "NTS" }, m.vc));
    let mut last = String::new();
    for url in candidates(name, &m)? {
        log(&format!("Downloading {}", url.rsplit('/').next().unwrap_or(&url)));
        match fetch_into(s, i, &m, name, &url) {
            Ok(()) => match probe(i, name) {
                Ok(()) => return Ok(url),
                Err(err) => { log(&format!("Does not load, trying an older build ({err})")); last = err.to_string(); remove(i, name); }
            },
            Err(err) => { last = err.to_string(); }
        }
    }
    bail!("no {name} build loads in this PHP: {last}")
}

fn remove(i: &Install, name: &str) {
    if name == "ioncube" { if let Some(p) = ioncube_dll(i) { let _ = std::fs::remove_file(p); } }
    else { let _ = std::fs::remove_file(ext_dir(i).join(format!("php_{name}.dll"))); }
}

/// Name as PHP reports it in get_loaded_extensions(), lowercased.
pub fn loaded_name(name: &str) -> &str { match name { "ioncube" => "ioncube loader", other => other } }

/// Loads only this extension into a bare PHP to check it works.
pub fn probe(i: &Install, name: &str) -> anyhow::Result<()> {
    let ext = ext_dir(i);
    let load = if name == "ioncube" {
        format!("zend_extension={}", fwd(&ioncube_dll(i).context("loader missing")?))
    } else if ZEND.contains(&name) { format!("zend_extension={name}") } else { format!("extension={name}") };
    let mut cmd = Command::new(i.path.join("php.exe"));
    cmd.arg("-n").arg("-d").arg(format!("extension_dir={}", fwd(&ext)));
    // common dependencies some PECL builds need
    for dep in ["openssl", "sockets", "igbinary", "mbstring"] {
        if dep != name && ext.join(format!("php_{dep}.dll")).is_file() { cmd.arg("-d").arg(format!("extension={dep}")); }
    }
    let out = quiet(cmd.arg("-d").arg(load).args(["-d", "display_startup_errors=1", "-r", "echo strtolower(implode(',', array_merge(get_loaded_extensions(), get_loaded_extensions(true))));"])).output()?;
    let txt = String::from_utf8_lossy(&out.stdout).to_string();
    let last = txt.lines().last().unwrap_or("");
    if last.split(',').any(|x| x == loaded_name(name)) { return Ok(()); }
    bail!("{}", txt.lines().filter(|l| !l.trim().is_empty()).next().unwrap_or("not loaded").trim())
}

fn fetch_into(s: &Settings, i: &Install, m: &PhpMeta, name: &str, url: &str) -> anyhow::Result<()> {
    let tmp = s.tmp().join(format!("ext-{name}"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let file = tmp.join(url.rsplit('/').next().unwrap_or("dl"));
    save(url, &file)?;
    let ext = ext_dir(i);
    if url.ends_with(".dll") {
        std::fs::copy(&file, ext.join(format!("php_{name}.dll")))?;
    } else {
        let out = tmp.join("x");
        crate::downloader::extract(&file, &out)?;
        let mut found = false;
        for p in walk(&out) {
            let n = p.file_name().unwrap().to_string_lossy().to_string();
            if !n.to_lowercase().ends_with(".dll") { continue; }
            if name == "ioncube" {
                let want = if m.ts { format!("ioncube_loader_win_{}_ts.dll", m.minor) } else { format!("ioncube_loader_win_{}.dll", m.minor) };
                if n == want { std::fs::copy(&p, ext.join(&n))?; found = true; }
            } else if n == format!("php_{name}.dll") {
                std::fs::copy(&p, ext.join(&n))?;
                found = true;
            } else if !n.starts_with("php_") {
                // runtime dependencies (e.g. ImageMagick CORE_RL_*.dll) must sit next to php.exe
                let _ = std::fs::copy(&p, i.path.join(&n));
            }
        }
        if !found { bail!("archive has no {name} for PHP {}", m.minor); }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}
fn walk(d: &Path) -> Vec<PathBuf> {
    let mut v = vec![];
    if let Ok(rd) = std::fs::read_dir(d) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() { v.extend(walk(&p)); } else { v.push(p); }
        }
    }
    v
}

/// Extensions loaded with the generated php.ini (lowercased), plus any startup warnings.
pub fn loaded_modules(s: &Settings, i: &Install) -> anyhow::Result<(Vec<String>, String)> {
    let ini = crate::services::render_php(s, i)?;
    let out = quiet(Command::new(i.path.join("php.exe")).arg("-c").arg(&ini)
        .args(["-r", "echo \"\\n@@\", strtolower(implode(',', array_merge(get_loaded_extensions(), get_loaded_extensions(true))));"])).output()?;
    let txt = String::from_utf8_lossy(&out.stdout).to_string();
    let (warn, list) = txt.rsplit_once("@@").unwrap_or((&txt, ""));
    Ok((list.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(), warn.trim().to_string()))
}

pub fn selected(s: &Settings) -> anyhow::Result<Install> {
    discovery::selected(s, Kind::Php).context("PHP is not installed")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn meta_from_info() {
        let m = parse_meta("PHP Version => 8.3.13\nCompiler => Visual C++ 2019\nThread Safety => disabled\n").unwrap();
        assert_eq!(m, PhpMeta { minor: "8.3".into(), ts: false, vc: "vs16".into() });
        let m = parse_meta("PHP Version => 7.4.33\nThread Safety => disabled\n").unwrap();
        assert_eq!(m.vc, "vc15");
    }
    #[test]
    fn ioncube_url() {
        let m = PhpMeta { minor: "8.3".into(), ts: false, vc: "vs16".into() };
        assert_eq!(candidates("ioncube", &m).unwrap()[0], "https://downloads.ioncube.com/loader_downloads/ioncube_loaders_win_nonts_vc16_x86-64.zip");
        let m = PhpMeta { minor: "7.4".into(), ts: true, vc: "vc15".into() };
        assert_eq!(candidates("ioncube", &m).unwrap()[0], "https://downloads.ioncube.com/loader_downloads/ioncube_loaders_win_vc15_x86-64.zip");
    }
    #[test]
    fn toggles() {
        let mut s = Settings::default();
        assert!(enabled(&s).contains(&"zip".to_string()));
        set(&mut s, "zip", false);
        set(&mut s, "mongodb", true);
        assert!(!enabled(&s).contains(&"zip".to_string()));
        assert!(enabled(&s).contains(&"mongodb".to_string()));
        assert!(!valid("../x") && valid("pdo_sqlsrv"));
    }
}
