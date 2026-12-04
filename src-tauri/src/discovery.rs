//! Finds installed binaries under `<home>/bin` and any extra read-only roots.

use crate::config::Settings;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Apache,
    Mysql,
    Php,
    Nginx,
    Redis,
    Mailpit,
    Postgres,
    Mongodb,
}

impl Kind {
    pub const ALL: [Kind; 8] = [Kind::Apache, Kind::Nginx, Kind::Php, Kind::Mysql, Kind::Postgres, Kind::Mongodb, Kind::Redis, Kind::Mailpit];

    pub fn id(self) -> &'static str {
        match self {
            Kind::Apache => "apache",
            Kind::Mysql => "mysql",
            Kind::Php => "php",
            Kind::Nginx => "nginx",
            Kind::Redis => "redis",
            Kind::Mailpit => "mailpit",
            Kind::Postgres => "postgres",
            Kind::Mongodb => "mongodb",
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.id() == s)
    }

    /// Executable relative to the version folder.
    pub fn exe(self) -> &'static str {
        match self {
            Kind::Apache => "bin/httpd.exe",
            Kind::Mysql => "bin/mysqld.exe",
            Kind::Php => "php-cgi.exe",
            Kind::Nginx => "nginx.exe",
            Kind::Redis => "redis-server.exe",
            Kind::Mailpit => "mailpit.exe",
            Kind::Postgres => "bin/postgres.exe",
            Kind::Mongodb => "bin/mongod.exe",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Install {
    pub kind: Kind,
    pub version: String,
    pub path: PathBuf,
    /// "wagon-r" for `<home>/bin`, otherwise the extra root it came from.
    pub source: String,
}

/// Apache Lounge zips unpack to `Apache24/`; accept that nesting too.
fn resolve_dir(kind: Kind, dir: &Path) -> Option<PathBuf> {
    if dir.join(kind.exe()).is_file() {
        return Some(dir.to_path_buf());
    }
    if kind == Kind::Apache && dir.join("Apache24").join(kind.exe()).is_file() {
        return Some(dir.join("Apache24"));
    }
    None
}

pub fn scan_root(root: &Path, source: &str) -> Vec<Install> {
    let mut out = vec![];
    for kind in Kind::ALL {
        let Ok(rd) = std::fs::read_dir(root.join(kind.id())) else { continue };
        for e in rd.flatten() {
            if let Some(path) = resolve_dir(kind, &e.path()) {
                out.push(Install {
                    kind,
                    version: e.file_name().to_string_lossy().into_owned(),
                    path,
                    source: source.to_string(),
                });
            }
        }
    }
    out
}

pub fn scan(s: &Settings) -> Vec<Install> {
    let mut all = scan_root(&s.bin(), "wagon-r");
    for r in &s.extra_bin_roots {
        all.extend(scan_root(r, &r.to_string_lossy()));
    }
    all.sort_by(|a, b| (a.kind.id(), &a.version).cmp(&(b.kind.id(), &b.version)));
    all
}

/// The install selected in settings, or the newest one found.
pub fn selected(s: &Settings, kind: Kind) -> Option<Install> {
    let all: Vec<_> = scan(s).into_iter().filter(|i| i.kind == kind).collect();
    let want = match kind {
        Kind::Apache => &s.versions.apache,
        Kind::Mysql => &s.versions.mysql,
        Kind::Php => &s.versions.php,
        Kind::Nginx => &s.versions.nginx,
        Kind::Redis => &s.versions.redis,
        Kind::Mailpit => &s.versions.mailpit,
        Kind::Postgres => &s.versions.postgres,
        Kind::Mongodb => &s.versions.mongodb,
    };
    if let Some(w) = want {
        if let Some(i) = all.iter().find(|i| &i.version == w) {
            return Some(i.clone());
        }
    }
    all.into_iter().max_by(|a, b| version_key(&a.version).cmp(&version_key(&b.version)))
}

/// Numeric parts of a version folder name, for "newest" ordering.
pub fn version_key(v: &str) -> Vec<u32> {
    v.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()).take(3).filter_map(|p| p.parse().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(p: PathBuf) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"").unwrap();
    }

    #[test]
    fn finds_and_selects() {
        let t = tempfile::tempdir().unwrap();
        let mut s = Settings::load(t.path()).unwrap();
        touch(s.bin().join("php/php-8.2.1/php-cgi.exe"));
        touch(s.bin().join("php/php-8.10.0/php-cgi.exe"));
        touch(s.bin().join("apache/httpd-2.4.62/Apache24/bin/httpd.exe"));
        std::fs::create_dir_all(s.bin().join("php/empty")).unwrap();
        assert_eq!(scan(&s).len(), 3);
        assert_eq!(selected(&s, Kind::Php).unwrap().version, "php-8.10.0");
        s.versions.php = Some("php-8.2.1".into());
        assert_eq!(selected(&s, Kind::Php).unwrap().version, "php-8.2.1");
        assert!(selected(&s, Kind::Apache).unwrap().path.ends_with("Apache24"));
        assert!(selected(&s, Kind::Mysql).is_none());
    }
}
