//! Local HTTPS with mkcert. Wagon R keeps its own CA in `<home>/etc/ssl/ca`
//! (CAROOT), so it never touches another tool's CA.

use crate::config::Settings;
use crate::services::quiet;
use crate::vhost;
use anyhow::{bail, Context};
use serde::Serialize;
use std::path::PathBuf;
use std::process::Command;

pub const MKCERT_URL: &str = "https://github.com/FiloSottile/mkcert/releases/download/v1.4.4/mkcert-v1.4.4-windows-amd64.exe";

#[derive(Debug, Clone, Serialize)]
pub struct SslStatus {
    pub mkcert: bool,
    pub ca: bool,
    pub cert: bool,
    pub domains: Vec<String>,
}

pub fn mkcert_exe(s: &Settings) -> PathBuf { s.bin().join("mkcert").join("mkcert.exe") }
pub fn dir(s: &Settings) -> PathBuf { s.etc().join("ssl") }
pub fn cert(s: &Settings) -> PathBuf { dir(s).join("wagon-r.pem") }
pub fn key(s: &Settings) -> PathBuf { dir(s).join("wagon-r-key.pem") }
fn caroot(s: &Settings) -> PathBuf { dir(s).join("ca") }

/// True when SSL is on and a certificate is ready.
pub fn active(s: &Settings) -> bool {
    s.ssl && cert(s).is_file() && key(s).is_file()
}

pub fn domains(s: &Settings) -> Vec<String> {
    let mut d = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    for site in vhost::scan(s) {
        for x in site.all_domains() {
            d.push(format!("*.{x}"));
            d.push(x);
        }
    }
    d
}

pub fn status(s: &Settings) -> SslStatus {
    SslStatus { mkcert: mkcert_exe(s).is_file(), ca: caroot(s).join("rootCA.pem").is_file(), cert: cert(s).is_file(), domains: domains(s) }
}

pub fn download_mkcert(s: &Settings) -> anyhow::Result<()> {
    let exe = mkcert_exe(s);
    if exe.is_file() { return Ok(()); }
    std::fs::create_dir_all(exe.parent().unwrap())?;
    let bytes = crate::downloader::client()?.get(MKCERT_URL).send()?.error_for_status()?.bytes()?;
    let tmp = exe.with_extension("part");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(tmp, exe)?;
    Ok(())
}

fn mkcert(s: &Settings) -> anyhow::Result<Command> {
    let exe = mkcert_exe(s);
    if !exe.is_file() { bail!("mkcert is not installed"); }
    std::fs::create_dir_all(caroot(s))?;
    let mut c = Command::new(exe);
    c.env("CAROOT", caroot(s));
    quiet(&mut c);
    Ok(c)
}

/// Adds Wagon R's CA to the Windows trust store (Windows shows a confirmation).
pub fn trust(s: &Settings) -> anyhow::Result<()> {
    let out = mkcert(s)?.arg("-install").output()?;
    if !out.status.success() { bail!("{}", String::from_utf8_lossy(&out.stderr).trim()); }
    Ok(())
}

/// (Re)issues one certificate covering localhost and every site.
pub fn issue(s: &Settings) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir(s))?;
    let out = mkcert(s)?
        .arg("-cert-file").arg(cert(s))
        .arg("-key-file").arg(key(s))
        .args(domains(s))
        .output()
        .context("run mkcert")?;
    if !out.status.success() { bail!("{}", String::from_utf8_lossy(&out.stderr).trim()); }
    Ok(())
}
