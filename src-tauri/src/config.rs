//! Settings and on-disk layout of a Wagon R home.
//!
//! Layout (default `%USERPROFILE%\WagonR`, override with `WAGONR_HOME`):
//!   bin/<kind>/<version>/   binaries (downloaded or dropped in)
//!   etc/<kind>/             generated configs (owned by Wagon R)
//!   www/                    document root; every sub-folder becomes <name>.test
//!   data/mysql-<x.y>/       MySQL data dirs, one per major.minor
//!   logs/                   service logs
//!   tmp/                    pid files, downloads

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Ports {
    pub http: u16,
    pub nginx: u16,
    pub mysql: u16,
    pub php_fcgi: u16,
    pub https: u16,
    pub nginx_https: u16,
    pub redis: u16,
    pub mailpit_smtp: u16,
    pub mailpit_ui: u16,
    pub postgres: u16,
    pub mongodb: u16,
}

impl Default for Ports {
    fn default() -> Self {
        Ports { http: 80, nginx: 8080, mysql: 3306, php_fcgi: 9071, https: 443, nginx_https: 8443, redis: 6379, mailpit_smtp: 1025, mailpit_ui: 8025, postgres: 5432, mongodb: 27017 }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Versions {
    pub apache: Option<String>,
    pub mysql: Option<String>,
    pub php: Option<String>,
    pub nginx: Option<String>,
    pub redis: Option<String>,
    pub mailpit: Option<String>,
    pub postgres: Option<String>,
    pub mongodb: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    #[serde(skip)]
    pub home: PathBuf,
    /// Document root. Defaults to `<home>/www`.
    pub www: Option<PathBuf>,
    /// Extra read-only folders laid out as `<root>/<kind>/<version>` that are
    /// scanned for binaries. Wagon R never writes inside them.
    pub extra_bin_roots: Vec<PathBuf>,
    /// Active Node.js / Python versions (shims in <home>/bin/shims).
    pub runtimes: crate::rt::Active,
    /// Extra domains per site name (domain mapping), e.g. blog -> [blog.local, myblog.test].
    pub aliases: std::collections::BTreeMap<String, Vec<String>>,
    /// Add new sites to the hosts file automatically (one admin prompt per change).
    pub auto_hosts: bool,
    pub tld: String,
    pub ports: Ports,
    pub versions: Versions,
    /// Which services "Start All" launches.
    pub start_all: Vec<String>,
    pub theme: String,
    /// UI language: "en" or "vi".
    pub lang: String,
    /// Serve sites over HTTPS with a mkcert certificate.
    pub ssl: bool,
    /// Run Start All when the app launches.
    pub start_all_on_launch: bool,
    /// Close button hides to tray instead of quitting.
    pub close_to_tray: bool,
    /// PHP quick settings written into php.ini (memory_limit, upload_max_filesize, ...).
    pub php_ini: std::collections::BTreeMap<String, String>,
    /// Enabled PHP extensions (file stem without php_), None = Wagon R defaults.
    pub php_ext: Option<Vec<String>>,
    /// Cloudflare Tunnel (share sites on the internet).
    pub tunnel: crate::tunnel::TunnelSettings,
    /// Docker engine for the Docker workspace: "" = find one (pipe/TCP), or
    /// npipe:<name>, tcp://host:port, wsl:<distro>.
    pub docker_endpoint: String,
    /// Workspaces switched on in Settings → Modules & Plugins ("lamp", "docker").
    /// At least one known module stays on; unknown ids are kept (newer versions).
    pub modules: Vec<String>,
    /// Write docker / docker-compose shims (Windows terminals use the WSL engine).
    pub docker_shim: bool,
    /// Compose projects added in the Docker workspace (name + folder).
    pub docker_projects: Vec<crate::docker::ProjectReg>,
}

pub const MODULES: &[&str] = &["lamp", "docker"];

/// Empty or no known module → LAMP only (the default for every existing install).
pub fn normalize_modules(m: &mut Vec<String>) {
    let mut seen = vec![];
    m.retain(|x| { let keep = !x.is_empty() && !seen.contains(x); seen.push(x.clone()); keep });
    if !m.iter().any(|x| MODULES.contains(&x.as_str())) { m.insert(0, "lamp".into()); }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            home: PathBuf::new(),
            www: None,
            extra_bin_roots: vec![],
            runtimes: Default::default(),
            aliases: Default::default(),
            auto_hosts: false,
            tld: "wgt".into(),
            ports: Ports::default(),
            versions: Versions::default(),
            start_all: vec!["apache".into(), "php".into(), "mysql".into()],
            theme: "dark".into(),
            lang: "en".into(),
            ssl: false,
            start_all_on_launch: false,
            close_to_tray: true,
            php_ini: default_php_ini(),
            php_ext: None,
            tunnel: Default::default(),
            docker_endpoint: String::new(),
            modules: vec!["lamp".into()],
            docker_shim: false,
            docker_projects: vec![],
        }
    }
}

pub fn default_php_ini() -> std::collections::BTreeMap<String, String> {
    [("memory_limit", "512M"), ("upload_max_filesize", "256M"), ("post_max_size", "256M"), ("max_execution_time", "120"),
     ("max_input_vars", "5000"), ("display_errors", "On"), ("date.timezone", "UTC"), ("short_open_tag", "Off")]
        .iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// Where Home came from (shown in Settings > General).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeSource {
    /// WAGONR_HOME environment variable.
    Env,
    /// `portable.flag` next to the exe: Home = the exe folder.
    Portable,
    /// The pointer file `%APPDATA%\dev.leotrinh.wagonr\home.json` (the one source of truth).
    Pointer,
    /// Nothing chosen yet: the first run asks the user.
    Unset,
}

/// The single source of truth for Home: `%APPDATA%\dev.leotrinh.wagonr\home.json`.
/// Same for the installed app, a bare exe and a Microsoft Store (MSIX) build
/// (where AppData is redirected per package and the install folder is read-only).
pub fn pointer_file() -> PathBuf {
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("dev.leotrinh.wagonr").join("home.json")
}

pub fn read_pointer() -> Option<PathBuf> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(pointer_file()).ok()?).ok()?;
    let p = PathBuf::from(v["home"].as_str()?);
    p.is_absolute().then_some(p)
}

pub fn write_pointer(home: &Path) -> anyhow::Result<()> {
    let f = pointer_file();
    std::fs::create_dir_all(f.parent().unwrap())?;
    std::fs::write(&f, serde_json::to_vec_pretty(&serde_json::json!({ "home": home.to_string_lossy() }))?)?;
    Ok(())
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf))
}

/// Install folder the NSIS installer recorded (HKCU\Software\Leo\Wagon R, default value).
fn installer_dir() -> Option<PathBuf> {
    let mut cmd = std::process::Command::new("reg");
    cmd.args(["query", r"HKCU\Software\Leo\Wagon R", "/ve"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let line = s.lines().find(|l| l.contains("REG_SZ"))?;
    let p = PathBuf::from(line.split("REG_SZ").nth(1)?.trim());
    p.is_dir().then_some(p)
}

/// Resolves Home. Order: WAGONR_HOME > portable.flag next to the exe > pointer file.
/// Without a pointer, an existing Home is adopted once and written to the pointer
/// (the folder the installer used when it holds Wagon R data, else the pre-0.2 default
/// %USERPROFILE%\WagonR when it holds data). Otherwise Home is Unset and the UI asks;
/// until then a temporary folder is used so nothing is created in the user's folders.
pub fn resolve_home() -> (PathBuf, HomeSource) {
    if let Ok(h) = std::env::var("WAGONR_HOME") {
        return (PathBuf::from(h), HomeSource::Env);
    }
    if let Some(d) = exe_dir() {
        if d.join("portable.flag").exists() { return (d, HomeSource::Portable); }
    }
    if let Some(p) = read_pointer() { return (p, HomeSource::Pointer); }
    let found = installer_dir().filter(|d| Settings::file(d).exists())
        .or_else(|| Some(legacy_home()).filter(|d| Settings::file(d).exists()));
    if let Some(d) = found {
        if write_pointer(&d).is_ok() { return (d, HomeSource::Pointer); }
    }
    (std::env::temp_dir().join("wagonr-first-run"), HomeSource::Unset)
}

/// A local development suffix: letters/digits/dashes, 2-24 chars, not a public TLD
/// that browsers force to HTTPS or that resolves on the internet.
pub fn check_tld(t: &str) -> anyhow::Result<()> {
    anyhow::ensure!((2..=24).contains(&t.len()) && t.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !t.starts_with('-') && !t.ends_with('-'), "use 2-24 letters, digits or dashes, e.g. wgt or test");
    const BLOCK: &[&str] = &["com", "net", "org", "io", "co", "vn", "info", "biz", "me", "dev", "app", "page", "new", "day", "foo", "zip", "mov"];
    anyhow::ensure!(!BLOCK.contains(&t), ".{t} is a public or reserved domain (browsers force HTTPS on .dev/.app): pick e.g. wgt, test, local or localhost");
    Ok(())
}

pub fn default_home() -> PathBuf { resolve_home().0 }

/// A sensible first-run suggestion: the install folder when it is the user's own
/// (e.g. D:\WagonR), else %USERPROFILE%\WagonR.
pub fn suggested_home() -> PathBuf {
    installer_dir().or_else(exe_dir).filter(|d| user_dir(d)).unwrap_or_else(legacy_home)
}

/// The pre-0.2 default Home.
pub fn legacy_home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("WagonR")
}

/// A folder of the user's own (not %LOCALAPPDATA%, Program Files, Windows or a build folder).
pub fn user_dir(dir: &Path) -> bool {
    let d = dir.to_string_lossy().to_lowercase().replace('/', "\\");
    if d.contains("\\target\\") || d.contains("\\windowsapps\\") { return false; }
    for var in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "windir"] {
        if let Ok(v) = std::env::var(var) {
            let v = v.to_lowercase();
            if !v.is_empty() && d.starts_with(&v) { return false; }
        }
    }
    true
}

impl Settings {
    pub fn file(home: &Path) -> PathBuf {
        home.join("wagon-r.json")
    }

    pub fn load(home: &Path) -> anyhow::Result<Settings> {
        let f = Self::file(home);
        let mut s: Settings = if f.exists() {
            serde_json::from_str(std::fs::read_to_string(&f)?.trim_start_matches('\u{feff}'))?
        } else {
            Settings::default()
        };
        s.home = home.to_path_buf();
        normalize_modules(&mut s.modules);
        s.ensure_layout()?;
        Ok(s)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        self.ensure_layout()?;
        std::fs::write(Self::file(&self.home), serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    pub fn ensure_layout(&self) -> anyhow::Result<()> {
        for d in ["bin", "etc", "data", "logs", "tmp"] {
            std::fs::create_dir_all(self.home.join(d))?;
        }
        std::fs::create_dir_all(self.www())?;
        Ok(())
    }

    pub fn www(&self) -> PathBuf {
        self.www.clone().unwrap_or_else(|| self.home.join("www"))
    }
    pub fn bin(&self) -> PathBuf { self.home.join("bin") }
    pub fn etc(&self) -> PathBuf { self.home.join("etc") }
    pub fn logs(&self) -> PathBuf { self.home.join("logs") }
    pub fn data(&self) -> PathBuf { self.home.join("data") }
    pub fn tmp(&self) -> PathBuf { self.home.join("tmp") }
}

/// Forward-slash path for config files (Apache/Nginx/MySQL all accept it on Windows).
pub fn fwd(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_layout() {
        let t = tempfile::tempdir().unwrap();
        let mut s = Settings::load(t.path()).unwrap();
        assert!(t.path().join("www").is_dir());
        s.ports.http = 8088;
        s.versions.php = Some("php-8.3".into());
        s.save().unwrap();
        let s2 = Settings::load(t.path()).unwrap();
        assert_eq!(s2.ports.http, 8088);
        assert_eq!(s2.versions.php.as_deref(), Some("php-8.3"));
    }

    #[test]
    fn fwd_slashes() {
        assert_eq!(fwd(Path::new(r"C:\a\b")), "C:/a/b");
    }
}

#[cfg(test)]
mod home_tests {
    use super::*;
    #[test]
    fn user_dirs() {
        assert!(user_dir(Path::new(r"D:\WagonR")));
        assert!(!user_dir(Path::new(r"D:\src\wagon-r\src-tauri\target\release")));
        assert!(!user_dir(Path::new(r"C:\Program Files\WindowsApps\x")));
        assert!(check_tld("wgt").is_ok() && check_tld("test").is_ok());
        assert!(check_tld("dev").is_err() && check_tld("a").is_err() && check_tld("w.g").is_err());
    }
}

#[cfg(test)]
mod module_tests {
    use super::*;
    #[test]
    fn modules_default_and_normalize() {
        let s: Settings = serde_json::from_str("{\"tld\":\"wgt\"}").unwrap();
        let mut m = s.modules.clone();
        normalize_modules(&mut m);
        assert_eq!(m, vec!["lamp"]);
        let mut e: Vec<String> = vec![];
        normalize_modules(&mut e);
        assert_eq!(e, vec!["lamp"]);
        let mut u = vec!["future".to_string()];
        normalize_modules(&mut u);
        assert_eq!(u, vec!["lamp", "future"]);
        let mut d = vec!["docker".to_string(), "docker".to_string()];
        normalize_modules(&mut d);
        assert_eq!(d, vec!["docker"]);
    }
}
