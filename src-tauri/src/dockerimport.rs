//! Import from Docker Desktop: copy named volumes (and their compose labels) into the
//! Docker engine Wagon R uses in a WSL distro. The source is only read; nothing in
//! Docker Desktop is changed except a tiny helper image (busybox), removed with `cleanup`.
//!
//! Data path: Docker Desktop's own docker.exe runs `tar -c` in a helper container and its
//! stdout is piped, as bytes, into `docker run -i … tar -x` inside the distro. No temp files,
//! no size limit. Each copy is checked with a fingerprint (file contents + owner/mode).

use crate::docker::{self, Endpoint};
use serde::Serialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

pub const DD_PIPE: &str = "dockerDesktopLinuxEngine";
const HELPER: &str = "busybox:latest";
/// One line per file: md5 + path; one line per entry: uid:gid:mode + path. Sorted, hashed.
const FINGERPRINT: &str = "cd /v && { find . -type f -exec md5sum {} + ; find . -exec stat -c '%u:%g:%a %n' {} + ; } | LC_ALL=C sort | md5sum | cut -d' ' -f1; find . -type f | wc -l";

fn src() -> Endpoint { Endpoint::Pipe(DD_PIPE.into()) }

fn quiet(cmd: &mut Command) -> &mut Command { crate::services::quiet(cmd) }

/// Docker Desktop's CLI (present while Docker Desktop is installed).
pub fn dd_cli() -> Option<PathBuf> {
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let p = PathBuf::from(pf).join(r"Docker\Docker\resources\bin\docker.exe");
    p.is_file().then_some(p)
}

pub fn dd_exe() -> Option<PathBuf> {
    let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
    let p = PathBuf::from(pf).join(r"Docker\Docker\Docker Desktop.exe");
    p.is_file().then_some(p)
}

pub fn dd_running() -> bool { std::path::Path::new(&format!(r"\\.\pipe\{DD_PIPE}")).exists() }

/// Docker volume names: letters, digits, _ . - (first char alphanumeric).
pub fn valid_volume(n: &str) -> bool {
    let mut c = n.chars();
    matches!(c.next(), Some(f) if f.is_ascii_alphanumeric()) && n.len() <= 255 && c.all(|ch| ch.is_ascii_alphanumeric() || "_.-".contains(ch))
}

pub fn is_anonymous(n: &str) -> bool { n.len() == 64 && n.chars().all(|c| c.is_ascii_hexdigit()) }

#[derive(Debug, Clone, Serialize, Default)]
pub struct Item {
    pub name: String,
    pub project: String,
    pub anonymous: bool,
    pub size: i64,
    pub created: String,
    pub on_target: bool,
    pub target_size: i64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Scan {
    pub installed: bool,
    pub running: bool,
    pub images: usize,
    pub containers: usize,
    pub items: Vec<Item>,
}

fn sizes(df: &Value) -> std::collections::HashMap<String, i64> {
    df["Volumes"].as_array().into_iter().flatten()
        .filter_map(|v| Some((v["Name"].as_str()?.to_string(), v["UsageData"]["Size"].as_i64().unwrap_or(-1))))
        .collect()
}

/// Volumes of the source with sizes, joined with what the target already has.
pub fn merge(src_vols: &Value, src_df: &Value, dst_vols: &Value, dst_df: &Value) -> Vec<Item> {
    let ss = sizes(src_df);
    let ds = sizes(dst_df);
    let have: std::collections::HashSet<String> = dst_vols["Volumes"].as_array().into_iter().flatten()
        .filter_map(|v| v["Name"].as_str().map(String::from)).collect();
    let mut out: Vec<Item> = src_vols["Volumes"].as_array().into_iter().flatten().filter_map(|v| {
        let name = v["Name"].as_str()?.to_string();
        if v["Driver"].as_str().unwrap_or("local") != "local" { return None; }
        Some(Item {
            project: v["Labels"]["com.docker.compose.project"].as_str().unwrap_or("").to_string(),
            anonymous: is_anonymous(&name),
            size: *ss.get(&name).unwrap_or(&-1),
            created: v["CreatedAt"].as_str().unwrap_or("").chars().take(10).collect(),
            on_target: have.contains(&name),
            target_size: *ds.get(&name).unwrap_or(&-1),
            name,
        })
    }).collect();
    out.sort_by(|a, b| (a.anonymous, &a.project, &a.name).cmp(&(b.anonymous, &b.project, &b.name)));
    out
}

pub fn scan(dst: &Endpoint) -> anyhow::Result<Scan> {
    let mut s = Scan { installed: dd_cli().is_some(), running: dd_running(), ..Default::default() };
    if !s.installed || !s.running { return Ok(s); }
    let t = Duration::from_secs(60);
    let src_vols = docker::request(&src(), "GET", "/volumes", None, t)?.ok()?.json()?;
    let src_df = docker::request(&src(), "GET", "/system/df", None, Duration::from_secs(180))?.ok()?.json()?;
    s.images = src_df["Images"].as_array().map_or(0, |a| a.len());
    s.containers = src_df["Containers"].as_array().map_or(0, |a| a.len());
    let dst_vols = docker::request(dst, "GET", "/volumes", None, t)?.ok()?.json()?;
    let dst_df = docker::request(dst, "GET", "/system/df", None, Duration::from_secs(180))?.ok()?.json()?;
    s.items = merge(&src_vols, &src_df, &dst_vols, &dst_df);
    Ok(s)
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Copied {
    pub name: String,
    pub files: u64,
    pub fingerprint: String,
    pub same: bool,
    pub skipped: bool,
    pub note: String,
}

fn ensure_helper(ep: &Endpoint) -> anyhow::Result<()> {
    let r = docker::request(ep, "GET", "/images/busybox:latest/json", None, Duration::from_secs(20))?;
    if r.status == 200 { return Ok(()); }
    docker::pull(ep, HELPER).map(|_| ())
}

/// argv to run the docker CLI against an endpoint: Docker Desktop's docker.exe for the
/// source, the static Linux CLI inside the distro for a WSL target.
fn cli(s: &crate::config::Settings, ep: &Endpoint) -> anyhow::Result<Command> {
    match ep {
        Endpoint::Pipe(n) if n == DD_PIPE => {
            let mut c = Command::new(dd_cli().ok_or_else(|| anyhow::anyhow!("Docker Desktop is not installed"))?);
            c.args(["-H", &format!("npipe:////./pipe/{DD_PIPE}")]);
            Ok(c)
        }
        Endpoint::Wsl(d) => {
            if docker::cli_state(s).docker.is_none() { anyhow::bail!("cli-missing: install Docker CLI + Compose first (Engine page)"); }
            let dir = docker::wsl_path(&docker::cli_dir(s));
            let mut c = Command::new("wsl.exe");
            c.args(["-d", d, "-u", "root", "-e", "env", &format!("DOCKER_CONFIG={dir}"), &format!("{dir}/docker")]);
            Ok(c)
        }
        _ => anyhow::bail!("import goes into a WSL engine (Engine page); this engine is {}", ep.label()),
    }
}

fn fingerprint(s: &crate::config::Settings, ep: &Endpoint, name: &str) -> anyhow::Result<(String, u64)> {
    let mut c = cli(s, ep)?;
    c.args(["run", "--rm", "-v", &format!("{name}:/v:ro"), HELPER, "sh", "-c", FINGERPRINT]);
    let o = quiet(&mut c).stdin(Stdio::null()).output()?;
    if !o.status.success() { anyhow::bail!("fingerprint failed: {}", String::from_utf8_lossy(&o.stderr).trim()); }
    let out = String::from_utf8_lossy(&o.stdout);
    let mut l = out.lines().map(str::trim).filter(|x| !x.is_empty());
    let fp = l.next().unwrap_or("").to_string();
    let files = l.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    if fp.len() != 32 { anyhow::bail!("fingerprint failed: {}", out.trim()); }
    Ok((fp, files))
}

/// "uid:gid\0path\0" for every symlink (paths are passed as arguments, never parsed by a shell).
const LINK_OWNERS: &str = r#"cd /v && find . -type l -exec sh -c 'for f; do stat -c %u:%g "$f" | tr -d "\n"; printf "\0%s\0" "$f"; done' sh {} +"#;

/// Keep only well-formed (owner, path) pairs from LINK_OWNERS output, ready for `xargs -0 -n2 chown -h`.
pub fn link_owner_pairs(raw: &[u8]) -> Vec<u8> {
    let parts: Vec<&[u8]> = raw.split(|b| *b == 0).collect();
    let mut out = Vec::new();
    for p in parts.chunks(2) {
        if p.len() != 2 { break; }
        let (o, f) = (p[0], p[1]);
        let owner_ok = { let t = String::from_utf8_lossy(o); let mut it = t.split(':'); matches!((it.next(), it.next(), it.next()), (Some(u), Some(g), None) if !u.is_empty() && !g.is_empty() && u.chars().all(|c| c.is_ascii_digit()) && g.chars().all(|c| c.is_ascii_digit())) };
        if !owner_ok || !f.starts_with(b"./") { continue; }
        out.extend_from_slice(o); out.push(0); out.extend_from_slice(f); out.push(0);
    }
    out
}

fn fix_link_owners(s: &crate::config::Settings, dst: &Endpoint, name: &str) -> anyhow::Result<()> {
    let mut a = cli(s, &src())?;
    a.args(["run", "--rm", "-v", &format!("{name}:/v:ro"), HELPER, "sh", "-c", LINK_OWNERS]);
    let o = quiet(&mut a).stdin(Stdio::null()).output()?;
    if !o.status.success() { anyhow::bail!("reading link owners failed: {}", String::from_utf8_lossy(&o.stderr).trim()); }
    let pairs = link_owner_pairs(&o.stdout);
    if pairs.is_empty() { return Ok(()); }
    let mut b = cli(s, dst)?;
    b.args(["run", "--rm", "-i", "-v", &format!("{name}:/v"), HELPER, "sh", "-c", "cd /v && xargs -0 -r -n2 chown -h"]);
    let mut w = quiet(&mut b).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
    { use std::io::Write; w.stdin.take().ok_or_else(|| anyhow::anyhow!("no stdin"))?.write_all(&pairs)?; }
    let wo = w.wait_with_output()?;
    if !wo.status.success() { anyhow::bail!("setting link owners failed: {}", String::from_utf8_lossy(&wo.stderr).trim()); }
    Ok(())
}

/// Copy one volume. A volume that already exists on the target is only filled when it is
/// empty; when it holds the same data it is reported as already there; different data is
/// never overwritten.
pub fn copy_volume(s: &crate::config::Settings, dst: &Endpoint, name: &str) -> anyhow::Result<Copied> {
    if !valid_volume(name) { anyhow::bail!("invalid volume name {name:?}"); }
    if !matches!(dst, Endpoint::Wsl(_)) { anyhow::bail!("import goes into a WSL engine (Engine page)"); }
    if !dd_running() { anyhow::bail!("Docker Desktop is not running: start it, then press Scan again"); }
    let t = Duration::from_secs(60);
    let v = docker::request(&src(), "GET", &format!("/volumes/{name}"), None, t)?.ok()?.json()?;
    if v["Driver"].as_str().unwrap_or("local") != "local" { anyhow::bail!("only local volumes can be copied"); }
    ensure_helper(&src())?;
    ensure_helper(dst)?;
    let (src_fp, src_files) = fingerprint(s, &src(), name)?;
    let mut out = Copied { name: name.into(), files: src_files, ..Default::default() };

    let exists = docker::request(dst, "GET", &format!("/volumes/{name}"), None, t)?.status == 200;
    if exists {
        let (fp, files) = fingerprint(s, dst, name)?;
        if fp == src_fp { out.fingerprint = fp; out.same = true; out.skipped = true; out.note = "already there".into(); return Ok(out); }
        if files > 0 { anyhow::bail!("{name} already exists in the target with other data: not overwritten"); }
    } else {
        let body = json!({ "Name": name, "Driver": "local", "Labels": v["Labels"].clone(), "DriverOpts": v["Options"].clone() });
        docker::request(dst, "POST", "/volumes/create", Some(&body), t)?.ok()?;
    }

    // tar out of Docker Desktop, straight into the target: bytes only, no shell in between
    let mut a = cli(s, &src())?;
    a.args(["run", "--rm", "-v", &format!("{name}:/v:ro"), HELPER, "tar", "-cf", "-", "-C", "/v", "."]);
    let mut reader = quiet(&mut a).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let pipe = reader.stdout.take().ok_or_else(|| anyhow::anyhow!("no output from Docker Desktop"))?;
    let mut b = cli(s, dst)?;
    b.args(["run", "--rm", "-i", "-v", &format!("{name}:/v"), HELPER, "tar", "-xpf", "-", "-C", "/v"]);
    let writer = quiet(&mut b).stdin(Stdio::from(pipe)).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
    let wo = writer.wait_with_output()?;
    let ro = reader.wait_with_output()?;
    if !ro.status.success() { anyhow::bail!("reading {name} from Docker Desktop failed: {}", String::from_utf8_lossy(&ro.stderr).trim()); }
    if !wo.status.success() { anyhow::bail!("writing {name} failed: {}", String::from_utf8_lossy(&wo.stderr).trim()); }
    fix_link_owners(s, dst, name)?;

    let (fp, files) = fingerprint(s, dst, name)?;
    out.fingerprint = fp.clone();
    out.same = fp == src_fp && files == src_files;
    if !out.same { out.note = format!("copied, but the check differs ({files} of {src_files} files)"); }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct JobItem { pub name: String, pub ok: bool, pub copied: Option<Copied>, pub error: String }

#[derive(Debug, Clone, Serialize, Default)]
pub struct Job { pub running: bool, pub current: String, pub total: usize, pub results: Vec<JobItem> }

static JOB: std::sync::Mutex<Job> = std::sync::Mutex::new(Job { running: false, current: String::new(), total: 0, results: Vec::new() });

pub fn job() -> Job { JOB.lock().unwrap().clone() }

/// Copy volumes one after another in the background; `job()` reports progress.
pub fn start_job(s: crate::config::Settings, dst: Endpoint, names: Vec<String>) -> anyhow::Result<()> {
    if names.is_empty() { anyhow::bail!("nothing selected"); }
    if let Some(bad) = names.iter().find(|n| !valid_volume(n)) { anyhow::bail!("invalid volume name {bad:?}"); }
    {
        let mut j = JOB.lock().unwrap();
        if j.running { anyhow::bail!("a copy is already running"); }
        *j = Job { running: true, current: String::new(), total: names.len(), results: Vec::new() };
    }
    std::thread::spawn(move || {
        for n in names {
            JOB.lock().unwrap().current = n.clone();
            let item = match copy_volume(&s, &dst, &n) {
                Ok(c) => JobItem { name: n, ok: c.same, copied: Some(c), error: String::new() },
                Err(e) => JobItem { name: n, ok: false, copied: None, error: e.to_string() },
            };
            JOB.lock().unwrap().results.push(item);
        }
        let mut j = JOB.lock().unwrap();
        j.running = false;
        j.current.clear();
    });
    Ok(())
}

/// Start Docker Desktop (its window may open).
pub fn start_dd() -> anyhow::Result<()> {
    let exe = dd_exe().ok_or_else(|| anyhow::anyhow!("Docker Desktop is not installed"))?;
    quiet(&mut Command::new(exe)).spawn()?;
    Ok(())
}

/// Remove the helper image this import pulled into Docker Desktop.
pub fn cleanup() -> anyhow::Result<()> {
    if !dd_running() { return Ok(()); }
    let r = docker::request(&src(), "DELETE", "/images/busybox:latest", None, Duration::from_secs(60))?;
    if r.status == 200 || r.status == 404 { Ok(()) } else { anyhow::bail!("could not remove the helper image (HTTP {})", r.status) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(valid_volume("cvaws_mongodb_data"));
        assert!(valid_volume("kiwitcms-https-proxy_nginx_proxy_vhost.d"));
        assert!(!valid_volume("-x"));
        assert!(!valid_volume("a b"));
        assert!(!valid_volume("a/../b"));
        assert!(is_anonymous(&"ab".repeat(32)));
        assert!(!is_anonymous("cvaws_redis_data"));
    }

    #[test]
    fn link_owners() {
        let raw = b"999:999\0./mysql.sock\0root\0./x\00:0\0../etc\01000:1000\0./a b\nc\0dangling";
        let p = link_owner_pairs(raw);
        assert_eq!(p, b"999:999\0./mysql.sock\01000:1000\0./a b\nc\0".to_vec());
        assert!(link_owner_pairs(b"").is_empty());
    }

    /// Live, headless: copies the scratch volume `wagonr-imp-scratch` from Docker Desktop into
    /// Ubuntu with the real code. Needs WAGONR_TEST_HOME (a home with bin/docker-cli).
    #[test]
    #[ignore]
    fn live_copy_scratch() {
        let mut s = crate::config::Settings::default();
        s.home = std::env::var("WAGONR_TEST_HOME").expect("WAGONR_TEST_HOME").into();
        let c = copy_volume(&s, &Endpoint::Wsl("Ubuntu".into()), "wagonr-imp-scratch").unwrap();
        println!("{c:?}");
        assert!(c.same && !c.skipped, "{c:?}");
        let c2 = copy_volume(&s, &Endpoint::Wsl("Ubuntu".into()), "wagonr-imp-scratch").unwrap();
        assert!(c2.skipped && c2.same, "second run must see the same data: {c2:?}");
    }

    #[test]
    fn merge_volumes() {
        let anon = "0f".repeat(32);
        let sv = json!({"Volumes": [
            {"Name": "cvaws_mongodb_data", "Driver": "local", "CreatedAt": "2025-10-26T10:00:00Z", "Labels": {"com.docker.compose.project": "cvaws"}},
            {"Name": anon, "Driver": "local", "Labels": null},
            {"Name": "nfsvol", "Driver": "nfs", "Labels": {}}
        ]});
        let sdf = json!({"Volumes": [{"Name": "cvaws_mongodb_data", "UsageData": {"Size": 368300000}}]});
        let dv = json!({"Volumes": [{"Name": "cvaws_mongodb_data"}]});
        let ddf = json!({"Volumes": [{"Name": "cvaws_mongodb_data", "UsageData": {"Size": 0}}]});
        let m = merge(&sv, &sdf, &dv, &ddf);
        assert_eq!(m.len(), 2);
        assert_eq!(m[0].name, "cvaws_mongodb_data");
        assert_eq!(m[0].project, "cvaws");
        assert_eq!(m[0].size, 368300000);
        assert_eq!(m[0].created, "2025-10-26");
        assert!(m[0].on_target && m[0].target_size == 0);
        assert!(m[1].anonymous && !m[1].on_target && m[1].size == -1);
    }
}
