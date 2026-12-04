//! Downloads official binary zips into `<home>/bin/<kind>/<version>`.
//! The catalog is plain JSON (catalog/catalog.json) so URLs can be updated
//! without code changes; users can also add a custom URL.

use crate::config::Settings;
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub kind: String,
    pub version: String,
    pub url: String,
    #[serde(default)]
    pub note: Option<String>,
    /// Not part of "Install stack" (big, only for people who need it).
    #[serde(default)]
    pub optional: bool,
}

pub fn catalog() -> Vec<Entry> {
    serde_json::from_str(include_str!("../catalog/catalog.json")).unwrap_or_default()
}

/// Strip a single top-level folder (e.g. `mysql-8.4.3-winx64/`) but keep `Apache24/`
/// (discovery resolves that one).
fn common_root(names: &[PathBuf]) -> Option<PathBuf> {
    let first = names.iter().find_map(|n| n.components().next())?;
    let root = PathBuf::from(first.as_os_str());
    let all = names.iter().all(|n| n.starts_with(&root) && (n.components().count() > 1 || n == &root));
    if all && root.to_string_lossy() != "Apache24" { Some(root) } else { None }
}

/// Parts of vendor zips a local dev stack never uses (pgAdmin, StackBuilder,
/// docs, debug symbols): skipping them saves hundreds of MB.
fn skip(rel: &Path) -> bool {
    let first = rel.components().next().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).unwrap_or_default();
    matches!(first.as_str(), "pgadmin 4" | "stackbuilder" | "doc" | "symbols")
        || rel.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdb"))
}

pub fn extract(zip_path: &Path, dest: &Path) -> anyhow::Result<()> {
    let f = std::fs::File::open(zip_path)?;
    let mut z = zip::ZipArchive::new(f)?;
    let names: Vec<PathBuf> = (0..z.len()).filter_map(|i| z.by_index(i).ok()?.enclosed_name()).collect();
    let strip = common_root(&names);
    for i in 0..z.len() {
        let mut e = z.by_index(i)?;
        let Some(name) = e.enclosed_name() else { continue };
        let rel = match &strip { Some(r) => name.strip_prefix(r).unwrap_or(&name).to_path_buf(), None => name };
        if skip(&rel) { continue; }
        if rel.as_os_str().is_empty() || rel.components().any(|c| matches!(c, Component::ParentDir)) {
            continue;
        }
        let out = dest.join(&rel);
        if e.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            std::fs::create_dir_all(out.parent().unwrap())?;
            let mut w = std::fs::File::create(&out)?;
            std::io::copy(&mut e, &mut w)?;
        }
    }
    Ok(())
}

pub fn client() -> anyhow::Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) WagonR/0.1")
        .timeout(None)
        .build()?)
}

/// First (recommended) catalog entry of every kind that has no install yet.
pub fn missing_defaults(s: &Settings) -> Vec<Entry> {
    let have = crate::discovery::scan(s);
    let mut out: Vec<Entry> = vec![];
    for e in catalog() {
        let installed = have.iter().any(|i| i.kind.id() == e.kind);
        if !e.optional && !installed && !out.iter().any(|o| o.kind == e.kind) {
            out.push(e);
        }
    }
    out
}

/// Stream a URL to a file; `progress(done, total)` as bytes arrive.
pub fn fetch(url: &str, to: &Path, progress: impl Fn(u64, u64)) -> anyhow::Result<()> {
    let mut resp = client()?.get(url).send()?.error_for_status().with_context(|| format!("GET {url}"))?;
    let total = resp.content_length().unwrap_or(0);
    let part = to.with_extension("part");
    let mut file = std::fs::File::create(&part)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = resp.read(&mut buf)?;
        if n == 0 { break; }
        file.write_all(&buf[..n])?;
        done += n as u64;
        progress(done, total);
    }
    drop(file);
    if total > 0 && done != total { anyhow::bail!("download of {url} stopped at {done} of {total} bytes"); }
    std::fs::rename(&part, to)?;
    Ok(())
}

/// Blocking download + extract. `progress(done, total)` is called as bytes arrive.
pub fn install(s: &Settings, e: &Entry, progress: impl Fn(u64, u64)) -> anyhow::Result<PathBuf> {
    anyhow::ensure!(crate::discovery::Kind::parse(&e.kind).is_some(), "unknown kind {}", e.kind);
    anyhow::ensure!(!e.version.contains(['/', '\\']) && !e.version.contains(".."), "bad version");
    let dest = s.bin().join(&e.kind).join(&e.version);
    anyhow::ensure!(!dest.exists(), "{} already exists", dest.display());
    let tmp = s.tmp().join(format!("{}-{}.zip", e.kind, e.version));
    let client = client()?;
    let mut resp = client.get(&e.url).send()?.error_for_status().with_context(|| format!("GET {}", e.url))?;
    let total = resp.content_length().unwrap_or(0);
    let mut file = std::fs::File::create(&tmp)?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = resp.read(&mut buf)?;
        if n == 0 { break; }
        file.write_all(&buf[..n])?;
        done += n as u64;
        progress(done, total);
    }
    drop(file);
    let staging = s.tmp().join(format!("extract-{}-{}", e.kind, e.version));
    let _ = std::fs::remove_dir_all(&staging);
    extract(&tmp, &staging)?;
    std::fs::create_dir_all(dest.parent().unwrap())?;
    std::fs::rename(&staging, &dest)?;
    let _ = std::fs::remove_file(&tmp);
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_parses() {
        let c = catalog();
        assert!(c.iter().any(|e| e.kind == "php"));
        assert!(c.iter().all(|e| crate::discovery::Kind::parse(&e.kind).is_some()));
    }

    #[test]
    fn extract_strips_root() {
        let t = tempfile::tempdir().unwrap();
        let zp = t.path().join("a.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        w.start_file("mysql-9/bin/mysqld.exe", o).unwrap();
        w.write_all(b"x").unwrap();
        w.finish().unwrap();
        extract(&zp, &t.path().join("out")).unwrap();
        assert!(t.path().join("out/bin/mysqld.exe").is_file());
    }
}
