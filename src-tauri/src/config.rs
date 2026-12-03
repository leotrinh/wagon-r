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
}

impl Default for Ports {
    fn default() -> Self {
        Ports { http: 80, nginx: 8080, mysql: 3306, php_fcgi: 9071, https: 443, nginx_https: 8443, redis: 6379, mailpit_smtp: 1025, mailpit_ui: 8025 }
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
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            home: PathBuf::new(),
            www: None,
            extra_bin_roots: vec![],
            tld: "test".into(),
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
        }
    }
}

pub fn default_php_ini() -> std::collections::BTreeMap<String, String> {
    [("memory_limit", "512M"), ("upload_max_filesize", "256M"), ("post_max_size", "256M"), ("max_execution_time", "120"),
     ("max_input_vars", "5000"), ("display_errors", "On"), ("date.timezone", "UTC"), ("short_open_tag", "Off")]
        .iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

pub fn default_home() -> PathBuf {
    if let Ok(h) = std::env::var("WAGONR_HOME") {
        return PathBuf::from(h);
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        if portable_dir(&dir) { return dir; }
    }
    legacy_home()
}

/// The pre-0.1.1 home (and the home when installed in a system folder).
pub fn legacy_home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("WagonR")
}

/// Data lives next to the app (like a portable stack) when the user installed it in
/// a folder of their own, e.g. D:\DevSpaces\WagonR. Not for the default per-user
/// install (%LOCALAPPDATA%), Program Files or a cargo build folder.
pub fn portable_dir(dir: &Path) -> bool {
    let d = dir.to_string_lossy().to_lowercase().replace('/', "\\");
    if d.contains("\\target\\") { return false; }
    for var in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "windir"] {
        if let Ok(v) = std::env::var(var) {
            let v = v.to_lowercase();
            if !v.is_empty() && d.starts_with(&v) { return false; }
        }
    }
    // must be writable
    let probe = dir.join(".wagonr-write-test");
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

impl Settings {
    pub fn file(home: &Path) -> PathBuf {
        home.join("wagon-r.json")
    }

    pub fn load(home: &Path) -> anyhow::Result<Settings> {
        let f = Self::file(home);
        let mut s: Settings = if f.exists() {
            serde_json::from_str(&std::fs::read_to_string(&f)?)?
        } else {
            Settings::default()
        };
        s.home = home.to_path_buf();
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
