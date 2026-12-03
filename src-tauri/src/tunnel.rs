//! Cloudflare Tunnel: share a local site on the internet.
//!
//! Two modes:
//! * Quick (no account): `cloudflared tunnel --url ...` per site gives a random
//!   https://<words>.trycloudflare.com address.
//! * Your domain: the tunnel token (from the Cloudflare dashboard) runs one
//!   connector; with an API token Wagon R adds `<site>.<domain>` to the tunnel's
//!   routes and creates the DNS record, so each site gets a stable address.
//!
//! cloudflared is the official binary from github.com/cloudflare/cloudflared.

use crate::config::Settings;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

pub const CLOUDFLARED_URL: &str = "https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-windows-amd64.exe";
const API: &str = "https://api.cloudflare.com/client/v4";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TunnelSettings {
    /// Tunnel token (Zero Trust > Networks > Tunnels > your tunnel > install command).
    pub token: String,
    /// API token with "Cloudflare Tunnel: Edit" and "DNS: Edit".
    pub api_token: String,
    /// Domain in your Cloudflare account, e.g. example.com. Site "blog" becomes blog.example.com.
    pub domain: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Share { pub site: String, pub url: String, pub mode: String }

#[derive(Debug, Clone, Serialize)]
pub struct TunnelStatus {
    pub installed: bool,
    pub connector: bool,
    pub account: Option<String>,
    pub tunnel_id: Option<String>,
    pub shares: Vec<Share>,
}

/// child is None for domain shares: the shared connector serves them.
struct Running { child: Option<Child>, share: Share }

fn state() -> &'static Mutex<HashMap<String, Running>> {
    static S: OnceLock<Mutex<HashMap<String, Running>>> = OnceLock::new();
    S.get_or_init(Default::default)
}
fn connector() -> &'static Mutex<Option<Child>> {
    static C: OnceLock<Mutex<Option<Child>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

pub fn exe(s: &Settings) -> PathBuf { s.bin().join("cloudflared").join("cloudflared.exe") }

pub fn ensure(s: &Settings) -> anyhow::Result<PathBuf> {
    let p = exe(s);
    if p.exists() { return Ok(p); }
    std::fs::create_dir_all(p.parent().unwrap())?;
    let bytes = crate::downloader::client()?.get(CLOUDFLARED_URL).send()?.error_for_status()?.bytes()?;
    anyhow::ensure!(bytes.len() > 1_000_000, "cloudflared download looks wrong ({} bytes)", bytes.len());
    let tmp = p.with_extension("part");
    std::fs::write(&tmp, &bytes)?;
    std::fs::rename(&tmp, &p)?;
    Ok(p)
}

fn b64(s: &str) -> Option<Vec<u8>> {
    let t: Vec<u8> = s.trim().bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    let val = |c: u8| -> Option<u32> { Some(match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' | b'-' => 62, b'/' | b'_' => 63, _ => return None } as u32) };
    let mut out = vec![];
    let (mut acc, mut bits) = (0u32, 0);
    for &c in t.iter().take_while(|&&c| c != b'=') {
        acc = (acc << 6) | val(c)?;
        bits += 6;
        if bits >= 8 { bits -= 8; out.push((acc >> bits) as u8); acc &= (1 << bits) - 1; }
    }
    Some(out)
}

/// The tunnel token is base64 JSON {"a": account id, "t": tunnel id, "s": secret}.
pub fn decode_token(token: &str) -> Option<(String, String)> {
    let v: serde_json::Value = serde_json::from_slice(&b64(token)?).ok()?;
    Some((v["a"].as_str()?.to_string(), v["t"].as_str()?.to_string()))
}

/// Local origin of a site: the running web server, with the site's Host header.
fn origin(s: &Settings) -> String {
    let port = if crate::ports::is_free(s.ports.http) && !crate::ports::is_free(s.ports.nginx) { s.ports.nginx } else { s.ports.http };
    format!("http://localhost:{port}")
}

pub fn status(s: &Settings) -> TunnelStatus {
    let mut st = state().lock().unwrap();
    st.retain(|_, r| r.child.as_mut().map(|c| matches!(c.try_wait(), Ok(None))).unwrap_or(true));
    let mut c = connector().lock().unwrap();
    if let Some(ch) = c.as_mut() { if !matches!(ch.try_wait(), Ok(None)) { *c = None; } }
    let ids = decode_token(&s.tunnel.token);
    TunnelStatus {
        installed: exe(s).exists(),
        connector: c.is_some(),
        account: ids.as_ref().map(|x| x.0.clone()),
        tunnel_id: ids.map(|x| x.1),
        shares: st.values().map(|r| r.share.clone()).collect(),
    }
}

/// Reads cloudflared's output until it prints the trycloudflare address.
fn wait_quick_url(child: &mut Child, log: PathBuf) -> anyhow::Result<String> {
    let err = child.stderr.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(log).ok();
        for line in BufReader::new(err).lines().map_while(Result::ok) {
            if let Some(f) = f.as_mut() { use std::io::Write; let _ = writeln!(f, "{line}"); }
            if let Some(i) = line.find("https://") {
                let u: String = line[i..].chars().take_while(|c| !c.is_whitespace() && *c != '|').collect();
                if u.contains(".trycloudflare.com") { let _ = tx.send(u); }
            }
        }
    });
    rx.recv_timeout(Duration::from_secs(45)).map_err(|_| anyhow::anyhow!("cloudflared did not give an address in 45 s (see logs/cloudflared-*.log)"))
}

pub fn share(s: &Settings, site: &str, domain: &str) -> anyhow::Result<Share> {
    unshare(s, site);
    let bin = ensure(s)?;
    if !s.tunnel.token.is_empty() && !s.tunnel.api_token.is_empty() && !s.tunnel.domain.is_empty() {
        let host = format!("{}.{}", site.to_lowercase(), s.tunnel.domain.trim().trim_matches('.'));
        route(s, &host, domain, true)?;
        start_connector(s)?;
        let sh = Share { site: site.into(), url: format!("https://{host}"), mode: "domain".into() };
        state().lock().unwrap().insert(site.into(), Running { child: None, share: sh.clone() });

        return Ok(sh);
    }
    let mut child = quiet(&mut Command::new(bin))
        .args(["tunnel", "--no-autoupdate", "--url", &origin(s), "--http-host-header", domain])
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped())
        .spawn()?;
    let url = match wait_quick_url(&mut child, s.logs().join(format!("cloudflared-{site}.log"))) {
        Ok(u) => u,
        Err(e) => { let _ = child.kill(); return Err(e); }
    };
    let sh = Share { site: site.into(), url, mode: "quick".into() };
    state().lock().unwrap().insert(site.into(), Running { child: Some(child), share: sh.clone() });
    Ok(sh)
}

pub fn unshare(s: &Settings, site: &str) {
    let r = state().lock().unwrap().remove(site);
    if let Some(mut r) = r {
        if let Some(c) = r.child.as_mut() { let _ = c.kill(); }
        if r.share.mode == "domain" {
            let host = r.share.url.trim_start_matches("https://").to_string();
            let _ = route(s, &host, "", false);
        }
        let empty = state().lock().unwrap().values().all(|r| r.share.mode != "domain");
        if empty { if let Some(mut c) = connector().lock().unwrap().take() { let _ = c.kill(); } }
    }
}

pub fn stop_all() {
    for (_, mut r) in state().lock().unwrap().drain() { if let Some(c) = r.child.as_mut() { let _ = c.kill(); } }
    if let Some(mut c) = connector().lock().unwrap().take() { let _ = c.kill(); }
}

pub fn start_connector(s: &Settings) -> anyhow::Result<()> {
    let mut c = connector().lock().unwrap();
    if let Some(ch) = c.as_mut() { if matches!(ch.try_wait(), Ok(None)) { return Ok(()); } }
    anyhow::ensure!(decode_token(&s.tunnel.token).is_some(), "the tunnel token is not valid");
    let log = std::fs::File::create(s.logs().join("cloudflared.log"))?;
    let ch = quiet(&mut Command::new(ensure(s)?))
        .args(["tunnel", "--no-autoupdate", "run", "--token", s.tunnel.token.trim()])
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(log)
        .spawn()?;
    *c = Some(ch);
    Ok(())
}

// ---------- Cloudflare API (domain mode) ----------

fn api(_s: &Settings) -> anyhow::Result<reqwest::blocking::Client> { crate::downloader::client() }

fn call(s: &Settings, m: reqwest::Method, path: &str, body: Option<serde_json::Value>) -> anyhow::Result<serde_json::Value> {
    let mut r = api(s)?.request(m, format!("{API}{path}")).bearer_auth(s.tunnel.api_token.trim());
    if let Some(b) = body { r = r.header("Content-Type", "application/json").body(serde_json::to_vec(&b)?); }
    let v: serde_json::Value = serde_json::from_slice(&r.send()?.bytes()?)?;
    if v["success"].as_bool() != Some(true) {
        let msg = v["errors"].as_array().and_then(|a| a.first()).and_then(|e| e["message"].as_str()).unwrap_or("Cloudflare API error").to_string();
        anyhow::bail!("Cloudflare: {msg}");
    }
    Ok(v["result"].clone())
}

/// Ingress list with `host` added (or removed), keeping the catch-all last.
pub fn merge_ingress(current: &serde_json::Value, host: &str, service: &str, host_header: &str, add: bool) -> serde_json::Value {
    let mut rules: Vec<serde_json::Value> = current.as_array().cloned().unwrap_or_default()
        .into_iter().filter(|r| r["hostname"].as_str().is_some() && r["hostname"] != host).collect();
    if add {
        rules.push(serde_json::json!({ "hostname": host, "service": service, "originRequest": { "httpHostHeader": host_header } }));
    }
    rules.push(serde_json::json!({ "service": "http_status:404" }));
    serde_json::Value::Array(rules)
}

pub fn route(s: &Settings, host: &str, local_domain: &str, add: bool) -> anyhow::Result<()> {
    let (acct, tid) = decode_token(&s.tunnel.token).ok_or_else(|| anyhow::anyhow!("the tunnel token is not valid"))?;
    let cfg = call(s, reqwest::Method::GET, &format!("/accounts/{acct}/cfd_tunnel/{tid}/configurations"), None)?;
    let ingress = merge_ingress(&cfg["config"]["ingress"], host, &origin(s), local_domain, add);
    call(s, reqwest::Method::PUT, &format!("/accounts/{acct}/cfd_tunnel/{tid}/configurations"),
        Some(serde_json::json!({ "config": { "ingress": ingress } })))?;
    let zone = s.tunnel.domain.trim().trim_matches('.');
    let z = call(s, reqwest::Method::GET, &format!("/zones?name={zone}"), None)?;
    let zid = z.as_array().and_then(|a| a.first()).and_then(|z| z["id"].as_str()).ok_or_else(|| anyhow::anyhow!("domain {zone} is not in this Cloudflare account"))?.to_string();
    let found = call(s, reqwest::Method::GET, &format!("/zones/{zid}/dns_records?name={host}"), None)?;
    let existing = found.as_array().and_then(|a| a.first()).and_then(|r| r["id"].as_str()).map(String::from);
    if add {
        let rec = serde_json::json!({ "type": "CNAME", "name": host, "content": format!("{tid}.cfargotunnel.com"), "proxied": true, "comment": "Wagon R" });
        match existing {
            Some(id) => { call(s, reqwest::Method::PUT, &format!("/zones/{zid}/dns_records/{id}"), Some(rec))?; }
            None => { call(s, reqwest::Method::POST, &format!("/zones/{zid}/dns_records"), Some(rec))?; }
        }
    }
    Ok(())
}

/// Checks the tunnel token (and API token + domain when given) without changing anything.
pub fn verify(s: &Settings) -> anyhow::Result<String> {
    let (acct, tid) = decode_token(&s.tunnel.token).ok_or_else(|| anyhow::anyhow!("the tunnel token is not valid"))?;
    if s.tunnel.api_token.trim().is_empty() { return Ok(format!("Tunnel {tid} (account {acct}). Add an API token and a domain for one address per site.")); }
    let t = call(s, reqwest::Method::GET, &format!("/accounts/{acct}/cfd_tunnel/{tid}"), None)?;
    let zone = s.tunnel.domain.trim().trim_matches('.');
    let z = call(s, reqwest::Method::GET, &format!("/zones?name={zone}"), None)?;
    anyhow::ensure!(z.as_array().map(|a| !a.is_empty()).unwrap_or(false), "domain {zone} is not in this Cloudflare account");
    Ok(format!("Tunnel \"{}\" ok, domain {zone} ok", t["name"].as_str().unwrap_or(&tid)))
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn token_decodes() {
        // {"a":"acc123","t":"tun-456","s":"c2VjcmV0"}
        let tok = "eyJhIjoiYWNjMTIzIiwidCI6InR1bi00NTYiLCJzIjoiYzJWamNtVjAifQ==";
        assert_eq!(decode_token(tok), Some(("acc123".into(), "tun-456".into())));
        assert_eq!(decode_token("nope"), None);
    }
    #[test]
    fn ingress_merge() {
        let cur = serde_json::json!([{ "hostname": "a.x.com", "service": "http://localhost:80" }, { "service": "http_status:404" }]);
        let v = merge_ingress(&cur, "b.x.com", "http://localhost:80", "b.test", true);
        let a = v.as_array().unwrap();
        assert_eq!(a.len(), 3);
        assert_eq!(a[1]["originRequest"]["httpHostHeader"], "b.test");
        assert_eq!(a[2]["service"], "http_status:404");
        let v = merge_ingress(&v, "a.x.com", "", "", false);
        assert_eq!(v.as_array().unwrap().len(), 2);
    }
}
