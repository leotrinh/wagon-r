//! Language runtimes (Node.js, Python): several versions side by side under
//! `<home>/bin/<lang>/<version>`, one active version exposed through small
//! `.cmd` shims in `<home>/bin/shims` (which the user may add to PATH).
//! Only official builds: nodejs.org/dist zips and the python.org NuGet package.
use crate::config::Settings;
use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Active {
    pub node: Option<String>,
    pub python: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct Available { pub version: String, pub label: String }

#[derive(Serialize, Clone, Debug)]
pub struct LangState {
    pub lang: String,
    pub installed: Vec<String>,
    pub active: Option<String>,
    /// What `where <exe>` finds first on the current PATH (another install wins over the shims).
    pub path_hit: Option<String>,
}

#[derive(Serialize, Clone, Debug)]
pub struct State { pub shims: String, pub on_path: bool, pub langs: Vec<LangState> }

pub const LANGS: [&str; 2] = ["node", "python"];

fn check(lang: &str, version: &str) -> anyhow::Result<()> {
    if !LANGS.contains(&lang) { bail!("unknown runtime {lang}"); }
    if version.is_empty() || !version.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') { bail!("bad version {version}"); }
    Ok(())
}

pub fn dir(s: &Settings, lang: &str) -> PathBuf { s.bin().join(lang) }
pub fn shims(s: &Settings) -> PathBuf { s.bin().join("shims") }

pub fn installed(s: &Settings, lang: &str) -> Vec<String> {
    let exe = if lang == "node" { "node.exe" } else { "python.exe" };
    let mut v: Vec<String> = std::fs::read_dir(dir(s, lang)).into_iter().flatten().flatten()
        .filter(|e| e.path().join(exe).is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort_by(|a, b| crate::discovery::version_key(b).cmp(&crate::discovery::version_key(a)));
    v
}

fn version_of(v: &str) -> Vec<u32> { crate::discovery::version_key(v) }

/// Newest release of each line: Node = every LTS major + the current major;
/// Python = the newest stable patch of each 3.x minor. Newest first.
pub fn available(lang: &str) -> anyhow::Result<Vec<Available>> {
    let c = crate::downloader::client()?;
    if lang == "node" {
        let b = c.get("https://nodejs.org/dist/index.json").send()?.error_for_status()?.bytes()?;
        let all: Vec<serde_json::Value> = serde_json::from_slice(&b)?;
        let mut out: Vec<Available> = vec![];
        let mut seen = std::collections::HashSet::new();
        for r in &all {
            let v = r["version"].as_str().unwrap_or("").trim_start_matches('v').to_string();
            if v.contains('-') || !r["files"].as_array().is_some_and(|f| f.iter().any(|x| x == "win-x64-zip")) { continue; }
            let major = version_of(&v).first().copied().unwrap_or(0);
            let lts = r["lts"].as_str();
            if seen.contains(&major) { continue; }
            if lts.is_none() && !out.is_empty() { continue; } // only the newest "current" line
            seen.insert(major);
            out.push(Available { label: lts.map(|l| format!("LTS {l}")).unwrap_or_else(|| "Current".into()), version: v });
            if out.len() >= 6 { break; }
        }
        Ok(out)
    } else if lang == "python" {
        let b = c.get("https://api.nuget.org/v3-flatcontainer/python/index.json").send()?.error_for_status()?.bytes()?;
        let j: serde_json::Value = serde_json::from_slice(&b)?;
        let mut vs: Vec<String> = j["versions"].as_array().into_iter().flatten().filter_map(|v| v.as_str())
            .filter(|v| v.chars().all(|c| c.is_ascii_digit() || c == '.')).map(String::from).collect();
        vs.sort_by(|a, b| version_of(b).cmp(&version_of(a)));
        let mut out: Vec<Available> = vec![];
        for v in vs {
            let k = version_of(&v);
            if k.len() < 2 || k[0] != 3 || k[1] < 9 { continue; }
            if out.iter().any(|o| version_of(&o.version)[..2] == k[..2]) { continue; }
            out.push(Available { label: format!("Python {}.{}", k[0], k[1]), version: v });
            if out.len() >= 6 { break; }
        }
        Ok(out)
    } else { bail!("unknown runtime {lang}") }
}

pub fn url(lang: &str, version: &str) -> String {
    if lang == "node" { format!("https://nodejs.org/dist/v{version}/node-v{version}-win-x64.zip") }
    else { format!("https://api.nuget.org/v3-flatcontainer/python/{version}/python.{version}.nupkg") }
}

/// Download + unpack one version. Python comes from the NuGet package (its `tools/`
/// folder is a full CPython with ensurepip); pip is bootstrapped right after.
pub fn install(s: &Settings, lang: &str, version: &str, progress: impl Fn(u64, u64)) -> anyhow::Result<PathBuf> {
    check(lang, version)?;
    let dest = dir(s, lang).join(version);
    if dest.exists() { bail!("{lang} {version} is already installed"); }
    std::fs::create_dir_all(s.tmp())?;
    let tmp = s.tmp().join(format!("{lang}-{version}.zip"));
    crate::downloader::fetch(&url(lang, version), &tmp, progress)?;
    let staging = s.tmp().join(format!("rt-{lang}-{version}"));
    let _ = std::fs::remove_dir_all(&staging);
    crate::downloader::extract(&tmp, &staging)?;
    let _ = std::fs::remove_file(&tmp);
    let root = if lang == "python" { staging.join("tools") } else { staging.clone() };
    if !root.join(if lang == "node" { "node.exe" } else { "python.exe" }).is_file() {
        bail!("unexpected archive layout for {lang} {version}");
    }
    std::fs::create_dir_all(dir(s, lang))?;
    std::fs::rename(&root, &dest).with_context(|| format!("move to {}", dest.display()))?;
    let _ = std::fs::remove_dir_all(&staging);
    if lang == "python" {
        let out = crate::services::quiet(std::process::Command::new(dest.join("python.exe")).args(["-m", "ensurepip", "--upgrade", "--default-pip"])).output()?;
        if !out.status.success() { bail!("pip setup failed: {}", String::from_utf8_lossy(&out.stderr).trim()); }
    }
    Ok(dest)
}

pub fn remove(s: &Settings, lang: &str, version: &str) -> anyhow::Result<()> {
    check(lang, version)?;
    let d = dir(s, lang).join(version);
    if !d.is_dir() { bail!("not installed"); }
    std::fs::remove_dir_all(&d)?;
    Ok(())
}

/// The `.cmd` files for the active versions (missing ones are removed).
pub fn write_shims(s: &Settings) -> anyhow::Result<()> {
    let sd = shims(s);
    std::fs::create_dir_all(&sd)?;
    let mut want: Vec<(String, String)> = vec![];
    if let Some(v) = s.runtimes.node.as_ref().filter(|v| dir(s, "node").join(v).join("node.exe").is_file()) {
        let d = dir(s, "node").join(v);
        want.push(("node".into(), format!("\"{}\" %*", d.join("node.exe").display())));
        for t in ["npm", "npx", "corepack"] {
            if d.join(format!("{t}.cmd")).is_file() { want.push((t.into(), format!("call \"{}\" %*", d.join(format!("{t}.cmd")).display()))); }
        }
    }
    if let Some(v) = s.runtimes.python.as_ref().filter(|v| dir(s, "python").join(v).join("python.exe").is_file()) {
        let py = dir(s, "python").join(v).join("python.exe");
        want.push(("python".into(), format!("\"{}\" %*", py.display())));
        want.push(("python3".into(), format!("\"{}\" %*", py.display())));
        want.push(("pip".into(), format!("\"{}\" -m pip %*", py.display())));
        want.push(("pip3".into(), format!("\"{}\" -m pip %*", py.display())));
    }
    // docker from Windows terminals → the CLI in the WSL distro of the Docker engine (opt-in)
    if let Some(d) = s.docker_endpoint.strip_prefix("wsl:").filter(|_| s.docker_shim) {
        let cli = crate::docker::cli_dir(s);
        if cli.join("docker").is_file() && crate::docker::Endpoint::parse(&s.docker_endpoint).is_some() {
            let l = crate::docker::wsl_path(&cli);
            let base = format!("wsl.exe -d {d} -u root --cd \"%CD%\" -e env \"DOCKER_CONFIG={l}\" \"{l}/docker\"");
            want.push(("docker".into(), format!("{base} %*")));
            want.push(("docker-compose".into(), format!("{base} compose %*")));
        }
    }
    for e in std::fs::read_dir(&sd)?.flatten() {
        let n = e.file_name().to_string_lossy().trim_end_matches(".cmd").to_string();
        if e.path().extension().is_some_and(|x| x == "cmd") && !want.iter().any(|(w, _)| *w == n) { let _ = std::fs::remove_file(e.path()); }
    }
    for (n, body) in want {
        std::fs::write(sd.join(format!("{n}.cmd")), format!("@echo off\r\nREM Wagon R shim, rewritten when you switch versions\r\n{body}\r\n"))?;
    }
    Ok(())
}

fn user_path() -> String {
    let out = crate::services::quiet(std::process::Command::new("reg").args(["query", r"HKCU\Environment", "/v", "Path"])).output();
    let txt = out.map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    txt.lines().find_map(|l| { let l = l.trim(); if !l.to_lowercase().starts_with("path ") { return None; } l.splitn(3, "    ").nth(2).map(|x| x.trim().to_string()) }).unwrap_or_default()
}

pub fn on_path(s: &Settings) -> bool {
    let want = shims(s).display().to_string().to_lowercase();
    user_path().split(';').any(|p| p.trim().trim_end_matches('\\').to_lowercase() == want)
}

/// Put the shims folder FIRST in the user PATH (new terminals pick it up).
pub fn add_to_path(s: &Settings) -> anyhow::Result<()> {
    if on_path(s) { return Ok(()); }
    let sd = shims(s).display().to_string().replace('\'', "''");
    let ps = format!("$p=[Environment]::GetEnvironmentVariable('Path','User'); if(-not $p){{$p=''}}; [Environment]::SetEnvironmentVariable('Path', ('{sd};' + $p).TrimEnd(';'), 'User')");
    let out = crate::services::quiet(std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-Command", &ps])).output()?;
    if !out.status.success() { bail!("could not update PATH: {}", String::from_utf8_lossy(&out.stderr).trim()); }
    Ok(())
}

fn path_hit(exe: &str, shims_dir: &Path) -> Option<String> {
    let out = crate::services::quiet(std::process::Command::new("where").arg(exe)).output().ok()?;
    let first = String::from_utf8_lossy(&out.stdout).lines().next()?.trim().to_string();
    if first.is_empty() || Path::new(&first).parent() == Some(shims_dir) { None } else { Some(first) }
}

pub fn state(s: &Settings) -> State {
    let sd = shims(s);
    State {
        shims: sd.display().to_string(),
        on_path: on_path(s),
        langs: LANGS.iter().map(|l| LangState {
            lang: l.to_string(),
            installed: installed(s, l),
            active: if *l == "node" { s.runtimes.node.clone() } else { s.runtimes.python.clone() },
            path_hit: path_hit(if *l == "node" { "node" } else { "python" }, &sd),
        }).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn urls() {
        assert_eq!(url("node", "22.12.0"), "https://nodejs.org/dist/v22.12.0/node-v22.12.0-win-x64.zip");
        assert!(url("python", "3.13.9").ends_with("/python/3.13.9/python.3.13.9.nupkg"));
        assert!(check("node", "../x").is_err() && check("ruby", "1").is_err());
    }
    #[test]
    fn shims_follow_active() {
        let t = tempfile::tempdir().unwrap();
        let mut s = Settings::load(t.path()).unwrap();
        let d = dir(&s, "node").join("22.1.0");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("node.exe"), "").unwrap();
        std::fs::write(d.join("npm.cmd"), "").unwrap();
        s.runtimes.node = Some("22.1.0".into());
        write_shims(&s).unwrap();
        assert!(shims(&s).join("npm.cmd").is_file());
        assert!(std::fs::read_to_string(shims(&s).join("node.cmd")).unwrap().contains("22.1.0"));
        s.runtimes.node = None;
        write_shims(&s).unwrap();
        assert!(!shims(&s).join("node.cmd").exists());
    }
}

/// What `where <exe>` finds first (None = the shim, or nothing).
pub fn path_hit_pub(s: &Settings, exe: &str) -> Option<String> { path_hit(exe, &shims(s)) }
