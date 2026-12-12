//! Docker workspace: a small Docker Engine API client, so containers can be managed
//! without Docker Desktop. It speaks HTTP/1.1 itself (one request per connection,
//! `Connection: close`) over one of three transports:
//! - a Windows named pipe (`npipe:docker_engine`, `npipe:kiri`, Docker Desktop's pipe),
//! - TCP (`tcp://127.0.0.1:2375`),
//! - a WSL distro running dockerd (`wsl:Ubuntu`): each request goes through
//!   `wsl.exe -u root -e python3` bridged to /var/run/docker.sock.
//! No compose binary is needed for list/start/stop: compose projects are read from labels.

use serde::Serialize;
use serde_json::Value;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const MAX_BODY: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Endpoint {
    Pipe(String),
    Tcp(String),
    Wsl(String),
}

impl Endpoint {
    /// `npipe:name`, `npipe:////./pipe/name`, `\\.\pipe\name`, `tcp://host:port`, `wsl:Distro`.
    pub fn parse(s: &str) -> Option<Endpoint> {
        let s = s.trim();
        let ok_name = |n: &str| !n.is_empty() && n.len() <= 120 && n.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
        if let Some(r) = s.strip_prefix("npipe:") {
            let n = r.trim_start_matches('/').trim_start_matches("./pipe/").trim_start_matches(".\\pipe\\");
            let n = n.rsplit(['/', '\\']).next().unwrap_or("");
            return ok_name(n).then(|| Endpoint::Pipe(n.into()));
        }
        if let Some(n) = s.strip_prefix(r"\\.\pipe\") {
            return ok_name(n).then(|| Endpoint::Pipe(n.into()));
        }
        if let Some(r) = s.strip_prefix("tcp://") {
            let r = r.trim_end_matches('/');
            let (h, p) = r.rsplit_once(':')?;
            let port: u16 = p.parse().ok()?;
            let host_ok = !h.is_empty() && h.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
            return (host_ok && port > 0).then(|| Endpoint::Tcp(format!("{h}:{port}")));
        }
        if let Some(d) = s.strip_prefix("wsl:") {
            return ok_name(d).then(|| Endpoint::Wsl(d.into()));
        }
        None
    }

    pub fn label(&self) -> String {
        match self {
            Endpoint::Pipe(n) => format!("npipe:{n}"),
            Endpoint::Tcp(a) => format!("tcp://{a}"),
            Endpoint::Wsl(d) => format!("wsl:{d}"),
        }
    }
}

// ---------------------------------------------------------------- HTTP

#[derive(Debug)]
pub struct Resp {
    pub status: u16,
    pub body: Vec<u8>,
}

impl Resp {
    pub fn json(&self) -> anyhow::Result<Value> {
        if self.body.is_empty() { return Ok(Value::Null); }
        Ok(serde_json::from_slice(&self.body)?)
    }
    pub fn ok(self) -> anyhow::Result<Resp> {
        if (200..300).contains(&self.status) || self.status == 304 { return Ok(self); }
        let msg = serde_json::from_slice::<Value>(&self.body).ok()
            .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(String::from))
            .unwrap_or_else(|| String::from_utf8_lossy(&self.body).trim().chars().take(300).collect());
        anyhow::bail!("Docker {}: {}", self.status, msg)
    }
}

fn find(h: &[u8], pat: &[u8]) -> Option<usize> {
    h.windows(pat.len()).position(|w| w == pat)
}

/// Decodes a chunked body. `Ok(None)` = more bytes needed.
fn dechunk(mut b: &[u8]) -> anyhow::Result<Option<Vec<u8>>> {
    let mut out = vec![];
    loop {
        let Some(e) = find(b, b"\r\n") else { return Ok(None) };
        let line = std::str::from_utf8(&b[..e])?;
        let size = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16)
            .map_err(|_| anyhow::anyhow!("bad chunk size {line:?}"))?;
        b = &b[e + 2..];
        if size == 0 { return Ok(Some(out)); }
        if b.len() < size + 2 { return Ok(None); }
        out.extend_from_slice(&b[..size]);
        if out.len() > MAX_BODY { anyhow::bail!("response too large"); }
        b = &b[size + 2..];
    }
}

/// Parses a raw HTTP response. `Ok(None)` = incomplete (keep reading) unless `eof`.
pub fn parse_response(buf: &[u8], eof: bool) -> anyhow::Result<Option<Resp>> {
    let Some(he) = find(buf, b"\r\n\r\n") else {
        if eof { anyhow::bail!("the engine closed the connection without an answer"); }
        return Ok(None);
    };
    let head = String::from_utf8_lossy(&buf[..he]).to_string();
    let mut lines = head.split("\r\n");
    let status: u16 = lines.next().and_then(|l| l.split_whitespace().nth(1)).and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow::anyhow!("not an HTTP answer"))?;
    let mut len = None;
    let mut chunked = false;
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            let k = k.trim().to_ascii_lowercase();
            if k == "content-length" { len = v.trim().parse::<usize>().ok(); }
            if k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked") { chunked = true; }
        }
    }
    let body = &buf[he + 4..];
    if status == 204 || status == 304 || (100..200).contains(&status) {
        return Ok(Some(Resp { status, body: vec![] }));
    }
    if chunked {
        return match dechunk(body)? {
            Some(b) => Ok(Some(Resp { status, body: b })),
            None if eof => anyhow::bail!("the engine closed the connection mid-answer"),
            None => Ok(None),
        };
    }
    if let Some(n) = len {
        if body.len() >= n { return Ok(Some(Resp { status, body: body[..n].to_vec() })); }
        if eof { anyhow::bail!("the engine closed the connection mid-answer"); }
        return Ok(None);
    }
    if eof { Ok(Some(Resp { status, body: body.to_vec() })) } else { Ok(None) }
}

fn read_answer(r: &mut dyn Read) -> anyhow::Result<Resp> {
    let mut buf = Vec::with_capacity(8192);
    let mut chunk = [0u8; 65536];
    loop {
        let n = match r.read(&mut chunk) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => 0,
            Err(e) => return Err(e.into()),
        };
        if n == 0 {
            return parse_response(&buf, true)?.ok_or_else(|| anyhow::anyhow!("empty answer"));
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_BODY + 65536 { anyhow::bail!("response too large"); }
        if let Some(r) = parse_response(&buf, false)? { return Ok(r); }
    }
}

const BRIDGE: &str = "import socket,sys;s=socket.socket(socket.AF_UNIX);s.connect('/var/run/docker.sock');s.sendall(sys.stdin.buffer.read());[(sys.stdout.buffer.write(b),sys.stdout.buffer.flush()) for b in iter(lambda:s.recv(65536),b'')]";

fn hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

fn roundtrip_blocking(ep: &Endpoint, req: &[u8], timeout: Duration) -> anyhow::Result<Resp> {
    match ep {
        Endpoint::Tcp(a) => {
            use std::net::ToSocketAddrs;
            let addr = a.to_socket_addrs()?.next().ok_or_else(|| anyhow::anyhow!("bad address {a}"))?;
            let mut s = std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(1500))?;
            s.set_read_timeout(Some(timeout))?;
            s.write_all(req)?;
            read_answer(&mut s)
        }
        Endpoint::Pipe(n) => {
            let path = format!(r"\\.\pipe\{n}");
            let mut tries = 0;
            let mut f = loop {
                match std::fs::OpenOptions::new().read(true).write(true).open(&path) {
                    Ok(f) => break f,
                    // ERROR_PIPE_BUSY: every instance is in use, try again shortly.
                    Err(e) if e.raw_os_error() == Some(231) && tries < 20 => { tries += 1; std::thread::sleep(Duration::from_millis(100)); }
                    Err(e) => return Err(anyhow::anyhow!("pipe {n}: {e}")),
                }
            };
            f.write_all(req)?;
            read_answer(&mut f)
        }
        Endpoint::Wsl(d) => {
            let mut c = Command::new("wsl.exe");
            c.args(["-d", d, "-u", "root", "-e", "python3", "-u", "-c", BRIDGE])
                .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            let mut child = hidden(&mut c).spawn().map_err(|e| anyhow::anyhow!("wsl.exe: {e}"))?;
            {
                let mut i = child.stdin.take().unwrap();
                i.write_all(req)?;
            } // stdin closed: the bridge sends and starts relaying
            let mut out = child.stdout.take().unwrap();
            let r = read_answer(&mut out);
            let _ = child.kill();
            let o = child.wait_with_output().ok();
            match r {
                Ok(r) => Ok(r),
                Err(e) => {
                    let err = o.map(|o| String::from_utf8_lossy(&o.stderr).to_string()).unwrap_or_default();
                    if err.contains("No such file") || err.contains("ConnectionRefused") || err.contains("FileNotFoundError") {
                        anyhow::bail!("dockerd is not running in {d}");
                    }
                    if err.contains("python3") && err.contains("not found") { anyhow::bail!("python3 is missing in {d}"); }
                    let tail: String = err.lines().last().unwrap_or("").chars().take(200).collect();
                    anyhow::bail!("{e}{}", if tail.is_empty() { String::new() } else { format!(" ({tail})") })
                }
            }
        }
    }
}

/// One request with a hard deadline: a hung engine never hangs the app.
pub fn request(ep: &Endpoint, method: &str, path: &str, body: Option<&Value>, timeout: Duration) -> anyhow::Result<Resp> {
    let data = body.map(|b| b.to_string().into_bytes());
    request_raw(ep, method, path, data.as_deref().map(|d| ("application/json", d)), timeout)
}

pub fn request_raw(ep: &Endpoint, method: &str, path: &str, body: Option<(&str, &[u8])>, timeout: Duration) -> anyhow::Result<Resp> {
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: docker\r\nUser-Agent: wagon-r\r\nConnection: close\r\n");
    if let Some((ct, _)) = body { head += &format!("Content-Type: {ct}\r\n"); }
    if body.is_some() || method == "POST" || method == "PUT" { head += &format!("Content-Length: {}\r\n", body.map(|b| b.1.len()).unwrap_or(0)); }
    head += "\r\n";
    let mut req = head.into_bytes();
    if let Some((_, d)) = body { req.extend_from_slice(d); }
    let (tx, rx) = mpsc::channel();
    let ep2 = ep.clone();
    std::thread::spawn(move || { let _ = tx.send(roundtrip_blocking(&ep2, &req, timeout)); });
    match rx.recv_timeout(timeout + Duration::from_secs(1)) {
        Ok(r) => r,
        Err(_) => anyhow::bail!("the engine did not answer within {}s", timeout.as_secs()),
    }
}

fn get(ep: &Endpoint, path: &str) -> anyhow::Result<Value> {
    request(ep, "GET", path, None, Duration::from_secs(8))?.ok()?.json()
}

// ---------------------------------------------------------------- helpers

pub fn pct(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Container ids/names, image ids (sha256:…), volume and network names.
pub fn valid_ref(s: &str) -> bool {
    !s.is_empty() && s.len() <= 200 && !s.starts_with(['-', '.']) && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c))
}

fn need(s: &str) -> anyhow::Result<()> {
    if valid_ref(s) { Ok(()) } else { anyhow::bail!("invalid name {s:?}") }
}

/// Splits Docker's log stream into lines. Without a TTY every frame has an 8-byte
/// header (stream, 0, 0, 0, size u32 BE); with a TTY the body is plain text.
pub fn demux(body: &[u8]) -> Vec<(bool, String)> {
    let framed = body.len() >= 8 && body[0] <= 2 && body[1..4] == [0, 0, 0];
    let mut out: Vec<(bool, String)> = vec![];
    let mut push = |err: bool, bytes: &[u8]| {
        for l in String::from_utf8_lossy(bytes).split_inclusive('\n') {
            out.push((err, l.trim_end_matches(['\n', '\r']).to_string()));
        }
    };
    if !framed { push(false, body); return out; }
    let mut i = 0;
    while i + 8 <= body.len() {
        let err = body[i] == 2;
        let n = u32::from_be_bytes([body[i + 4], body[i + 5], body[i + 6], body[i + 7]]) as usize;
        let end = (i + 8 + n).min(body.len());
        push(err, &body[i + 8..end]);
        i = end;
    }
    out
}

// ---------------------------------------------------------------- model

#[derive(Debug, Clone, Serialize, Default)]
pub struct Engine {
    pub endpoint: String,
    pub version: String,
    pub api: String,
    pub os: String,
    pub kernel: String,
    pub cpus: u64,
    pub mem: u64,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Ctr {
    pub id: String,
    pub name: String,
    pub image: String,
    pub state: String,
    pub status: String,
    pub project: String,
    pub service: String,
    pub ports: Vec<String>,
    /// First published TCP port on the host, for "open in browser".
    pub web_port: Option<u16>,
    pub created: i64,
    pub volumes: Vec<String>,
    /// com.docker.compose.project.working_dir / config_files (for up/down/pull of the project)
    pub workdir: String,
    pub config_files: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Img {
    pub id: String,
    pub tags: Vec<String>,
    pub size: u64,
    pub created: i64,
    pub used_by: usize,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Vol {
    pub name: String,
    pub driver: String,
    pub project: String,
    pub used_by: Vec<String>,
    pub created: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Net {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub scope: String,
    pub project: String,
    pub builtin: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Overview {
    pub engine: Engine,
    pub containers: Vec<Ctr>,
    pub images: Vec<Img>,
    pub volumes: Vec<Vol>,
    pub networks: Vec<Net>,
}

fn s(v: &Value, k: &str) -> String { v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string() }
fn label(v: &Value, k: &str) -> String { v.get("Labels").and_then(|l| l.get(k)).and_then(|x| x.as_str()).unwrap_or("").to_string() }

pub fn parse_containers(v: &Value) -> Vec<Ctr> {
    let mut out: Vec<Ctr> = v.as_array().into_iter().flatten().map(|c| {
        let mut ports: Vec<String> = vec![];
        let mut web_port = None;
        for p in c.get("Ports").and_then(|p| p.as_array()).into_iter().flatten() {
            let priv_ = p.get("PrivatePort").and_then(|x| x.as_u64()).unwrap_or(0);
            let typ = p.get("Type").and_then(|x| x.as_str()).unwrap_or("tcp");
            match p.get("PublicPort").and_then(|x| x.as_u64()) {
                Some(pub_) => {
                    let txt = format!("{pub_}→{priv_}{}", if typ == "tcp" { String::new() } else { format!("/{typ}") });
                    if !ports.contains(&txt) { ports.push(txt); }
                    if typ == "tcp" && web_port.is_none() { web_port = Some(pub_ as u16); }
                }
                None => { let t = format!("{priv_}/{typ}"); if !ports.contains(&t) { ports.push(t); } }
            }
        }
        let name = c.get("Names").and_then(|n| n.as_array()).and_then(|n| n.first()).and_then(|n| n.as_str()).unwrap_or("").trim_start_matches('/').to_string();
        let volumes = c.get("Mounts").and_then(|m| m.as_array()).into_iter().flatten()
            .filter(|m| m.get("Type").and_then(|t| t.as_str()) == Some("volume")).map(|m| s(m, "Name")).collect();
        Ctr {
            id: s(c, "Id"), name, image: s(c, "Image"), state: s(c, "State"), status: s(c, "Status"),
            project: label(c, "com.docker.compose.project"), service: label(c, "com.docker.compose.service"),
            ports, web_port, created: c.get("Created").and_then(|x| x.as_i64()).unwrap_or(0), volumes,
            workdir: label(c, "com.docker.compose.project.working_dir"), config_files: label(c, "com.docker.compose.project.config_files"),
        }
    }).collect();
    out.sort_by(|a, b| (a.project.is_empty(), &a.project, &a.service, &a.name).cmp(&(b.project.is_empty(), &b.project, &b.service, &b.name)));
    out
}

pub fn parse_images(v: &Value, ctrs: &[Ctr]) -> Vec<Img> {
    let mut out: Vec<Img> = v.as_array().into_iter().flatten().map(|i| {
        let tags: Vec<String> = i.get("RepoTags").and_then(|t| t.as_array()).into_iter().flatten()
            .filter_map(|t| t.as_str()).filter(|t| *t != "<none>:<none>").map(String::from).collect();
        let id = s(i, "Id");
        let used_by = ctrs.iter().filter(|c| tags.iter().any(|t| *t == c.image || t.strip_suffix(":latest") == Some(c.image.as_str())) || c.image == id).count();
        Img { size: i.get("Size").and_then(|x| x.as_u64()).unwrap_or(0), created: i.get("Created").and_then(|x| x.as_i64()).unwrap_or(0), id, tags, used_by }
    }).collect();
    out.sort_by(|a, b| b.created.cmp(&a.created));
    out
}

pub fn parse_volumes(v: &Value, ctrs: &[Ctr]) -> Vec<Vol> {
    let mut out: Vec<Vol> = v.get("Volumes").and_then(|x| x.as_array()).into_iter().flatten().map(|x| {
        let name = s(x, "Name");
        Vol {
            used_by: ctrs.iter().filter(|c| c.volumes.contains(&name)).map(|c| c.name.clone()).collect(),
            driver: s(x, "Driver"), project: label(x, "com.docker.compose.project"), created: s(x, "CreatedAt"), name,
        }
    }).collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

pub fn parse_networks(v: &Value) -> Vec<Net> {
    let mut out: Vec<Net> = v.as_array().into_iter().flatten().map(|n| {
        let name = s(n, "Name");
        Net { builtin: ["bridge", "host", "none"].contains(&name.as_str()), id: s(n, "Id"), driver: s(n, "Driver"), scope: s(n, "Scope"), project: label(n, "com.docker.compose.project"), name }
    }).collect();
    out.sort_by(|a, b| (!a.builtin, &a.name).cmp(&(!b.builtin, &b.name)));
    out
}

// ---------------------------------------------------------------- API

pub fn ping(ep: &Endpoint, timeout: Duration) -> bool {
    request(ep, "GET", "/_ping", None, timeout).map(|r| r.status == 200).unwrap_or(false)
}

/// Engine to use: the saved one, or the first that answers (never wakes a WSL distro).
pub fn resolve(saved: &str) -> anyhow::Result<Endpoint> {
    let saved = saved.trim();
    if !saved.is_empty() && saved != "auto" {
        return Endpoint::parse(saved).ok_or_else(|| anyhow::anyhow!("invalid Docker endpoint {saved:?}"));
    }
    for c in ["npipe:docker_engine", "npipe:kiri", "npipe:dockerDesktopLinuxEngine", "tcp://127.0.0.1:2375"] {
        let ep = Endpoint::parse(c).unwrap();
        let fast = match &ep { Endpoint::Pipe(n) => std::path::Path::new(&format!(r"\\.\pipe\{n}")).exists(), _ => true };
        if fast && ping(&ep, Duration::from_millis(1500)) { return Ok(ep); }
    }
    // A distro that is already running with dockerd (never starts a stopped one).
    for d in auto_wsl_candidates(&wsl_distros()) {
        let ep = Endpoint::Wsl(d);
        if ping(&ep, Duration::from_secs(3)) { return Ok(ep); }
    }
    anyhow::bail!("no-engine")
}

/// Running WSL distros worth probing in automatic mode (Docker Desktop's own distros excluded).
pub fn auto_wsl_candidates(list: &[Distro]) -> Vec<String> {
    list.iter()
        .filter(|d| d.running && d.version == 2 && !d.name.to_ascii_lowercase().starts_with("docker-desktop"))
        .map(|d| d.name.clone())
        .collect()
}

pub fn engine(ep: &Endpoint) -> anyhow::Result<Engine> {
    let v = get(ep, "/version")?;
    let i = get(ep, "/info").unwrap_or(Value::Null);
    Ok(Engine {
        endpoint: ep.label(), version: s(&v, "Version"), api: s(&v, "ApiVersion"),
        os: s(&i, "OperatingSystem"), kernel: s(&v, "KernelVersion"),
        cpus: i.get("NCPU").and_then(|x| x.as_u64()).unwrap_or(0), mem: i.get("MemTotal").and_then(|x| x.as_u64()).unwrap_or(0),
        name: s(&i, "Name"),
    })
}

pub fn overview(ep: &Endpoint) -> anyhow::Result<Overview> {
    let engine = engine(ep)?;
    let containers = parse_containers(&get(ep, "/containers/json?all=1")?);
    let images = parse_images(&get(ep, "/images/json")?, &containers);
    let volumes = parse_volumes(&get(ep, "/volumes")?, &containers);
    let networks = parse_networks(&get(ep, "/networks")?);
    Ok(Overview { engine, containers, images, volumes, networks })
}

pub fn container_action(ep: &Endpoint, id: &str, action: &str) -> anyhow::Result<()> {
    need(id)?;
    let (m, p) = match action {
        "start" | "stop" | "restart" | "pause" | "unpause" | "kill" => ("POST", format!("/containers/{id}/{action}")),
        // Volumes are kept: only the container goes.
        "remove" => ("DELETE", format!("/containers/{id}?force=true")),
        _ => anyhow::bail!("unknown action {action}"),
    };
    request(ep, m, &p, None, Duration::from_secs(40))?.ok()?;
    Ok(())
}

/// Start/stop/restart/remove every container of a compose project (by label).
pub fn project_action(ep: &Endpoint, project: &str, action: &str) -> anyhow::Result<usize> {
    if project.is_empty() || project.len() > 120 { anyhow::bail!("invalid project"); }
    let filter = serde_json::json!({ "label": [format!("com.docker.compose.project={project}")] }).to_string();
    let list = parse_containers(&get(ep, &format!("/containers/json?all=1&filters={}", pct(&filter)))?);
    let mut n = 0;
    let mut errs = vec![];
    for c in &list {
        let skip = match action { "start" => c.state == "running", "stop" => c.state != "running" && c.state != "paused", _ => false };
        if skip { continue; }
        match container_action(ep, &c.id, action) { Ok(()) => n += 1, Err(e) => errs.push(format!("{}: {e}", c.name)) }
    }
    if !errs.is_empty() { anyhow::bail!("{}", errs.join("; ")); }
    Ok(n)
}

#[derive(Debug, Clone, Serialize)]
pub struct LogLine { pub err: bool, pub text: String }

pub fn logs(ep: &Endpoint, id: &str, tail: u32) -> anyhow::Result<Vec<LogLine>> {
    need(id)?;
    let r = request(ep, "GET", &format!("/containers/{id}/logs?stdout=1&stderr=1&timestamps=1&tail={}", tail.clamp(10, 5000)), None, Duration::from_secs(15))?.ok()?;
    Ok(demux(&r.body).into_iter().filter(|(_, t)| !t.is_empty()).map(|(err, text)| LogLine { err, text }).collect())
}

pub fn inspect(ep: &Endpoint, id: &str) -> anyhow::Result<Value> {
    need(id)?;
    get(ep, &format!("/containers/{id}/json"))
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Stats { pub cpu: f64, pub mem: u64, pub mem_limit: u64, pub net_rx: u64, pub net_tx: u64, pub blk_read: u64, pub blk_write: u64, pub pids: u64 }

pub fn parse_stats(v: &Value) -> Stats {
    let n = |p: &str| v.pointer(p).and_then(|x| x.as_u64()).unwrap_or(0);
    let cpu_d = n("/cpu_stats/cpu_usage/total_usage") as f64 - n("/precpu_stats/cpu_usage/total_usage") as f64;
    let sys_d = n("/cpu_stats/system_cpu_usage") as f64 - n("/precpu_stats/system_cpu_usage") as f64;
    let ncpu = v.pointer("/cpu_stats/online_cpus").and_then(|x| x.as_u64()).filter(|x| *x > 0)
        .or_else(|| v.pointer("/cpu_stats/cpu_usage/percpu_usage").and_then(|x| x.as_array()).map(|a| a.len() as u64)).unwrap_or(1);
    let cpu = if cpu_d > 0.0 && sys_d > 0.0 { cpu_d / sys_d * ncpu as f64 * 100.0 } else { 0.0 };
    // Same as `docker stats`: page cache is not counted as used memory.
    let cache = v.pointer("/memory_stats/stats/inactive_file").or_else(|| v.pointer("/memory_stats/stats/cache")).and_then(|x| x.as_u64()).unwrap_or(0);
    let (mut rx, mut tx) = (0, 0);
    if let Some(m) = v.get("networks").and_then(|x| x.as_object()) {
        for i in m.values() { rx += i.get("rx_bytes").and_then(|x| x.as_u64()).unwrap_or(0); tx += i.get("tx_bytes").and_then(|x| x.as_u64()).unwrap_or(0); }
    }
    let (mut br, mut bw) = (0, 0);
    for e in v.pointer("/blkio_stats/io_service_bytes_recursive").and_then(|x| x.as_array()).into_iter().flatten() {
        let val = e.get("value").and_then(|x| x.as_u64()).unwrap_or(0);
        match e.get("op").and_then(|x| x.as_str()).unwrap_or("").to_ascii_lowercase().as_str() { "read" => br += val, "write" => bw += val, _ => {} }
    }
    Stats { cpu: (cpu * 10.0).round() / 10.0, mem: n("/memory_stats/usage").saturating_sub(cache), mem_limit: n("/memory_stats/limit"), net_rx: rx, net_tx: tx, blk_read: br, blk_write: bw, pids: n("/pids_stats/current") }
}

pub fn stats(ep: &Endpoint, id: &str) -> anyhow::Result<Stats> {
    need(id)?;
    Ok(parse_stats(&request(ep, "GET", &format!("/containers/{id}/stats?stream=false"), None, Duration::from_secs(12))?.ok()?.json()?))
}

pub fn remove(ep: &Endpoint, what: &str, name: &str) -> anyhow::Result<()> {
    need(name)?;
    let p = match what { "image" => format!("/images/{name}"), "volume" => format!("/volumes/{name}"), "network" => format!("/networks/{name}"), _ => anyhow::bail!("unknown kind {what}") };
    request(ep, "DELETE", &p, None, Duration::from_secs(60))?.ok()?;
    Ok(())
}

/// Removes stopped containers / dangling images / unused volumes / unused networks.
pub fn prune(ep: &Endpoint, what: &str) -> anyhow::Result<u64> {
    let p = match what {
        "containers" => "/containers/prune",
        "images" => "/images/prune",
        "volumes" => "/volumes/prune",
        "networks" => "/networks/prune",
        _ => anyhow::bail!("unknown kind {what}"),
    };
    let v = request(ep, "POST", p, None, Duration::from_secs(300))?.ok()?.json()?;
    Ok(v.get("SpaceReclaimed").and_then(|x| x.as_u64()).unwrap_or(0))
}

// ---------------------------------------------------------------- pull / run

/// Image reference as typed by a person: nginx, nginx:alpine, ghcr.io/org/app:1.2, repo@sha256:…
pub fn valid_image(s: &str) -> bool {
    !s.is_empty() && s.len() <= 255 && !s.starts_with(['-', '.', '/', ':'])
        && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@".contains(c))
}

/// Splits "repo:tag" (a ':' after the last '/' is the tag; a digest stays in the name).
pub fn split_image(s: &str) -> (String, String) {
    if s.contains('@') { return (s.to_string(), String::new()); }
    let slash = s.rfind('/').map(|i| i + 1).unwrap_or(0);
    match s[slash..].rfind(':') {
        Some(i) => (s[..slash + i].to_string(), s[slash + i + 1..].to_string()),
        None => (s.to_string(), "latest".to_string()),
    }
}

/// The pull answer is a stream of JSON objects; an error can arrive as one of them with status 200.
pub fn pull_result(body: &[u8]) -> anyhow::Result<String> {
    let mut last = String::new();
    let txt = String::from_utf8_lossy(body);
    let de = serde_json::Deserializer::from_str(&txt).into_iter::<Value>();
    for v in de.flatten() {
        if let Some(e) = v.get("error").and_then(|x| x.as_str()) { anyhow::bail!("{e}"); }
        if let Some(st) = v.get("status").and_then(|x| x.as_str()) { last = st.to_string(); }
    }
    Ok(last)
}

pub fn pull(ep: &Endpoint, image: &str) -> anyhow::Result<String> {
    if !valid_image(image) { anyhow::bail!("invalid image name {image:?}"); }
    let (repo, tag) = split_image(image);
    let mut p = format!("/images/create?fromImage={}", pct(&repo));
    if !tag.is_empty() { p += &format!("&tag={}", pct(&tag)); }
    let r = request(ep, "POST", &p, None, Duration::from_secs(1800))?.ok()?;
    pull_result(&r.body)
}

#[derive(Debug, Clone, serde::Deserialize, Default)]
pub struct PortMap { pub host: u16, pub container: u16, #[serde(default)] pub udp: bool }
#[derive(Debug, Clone, serde::Deserialize, Default)]
pub struct Mount { pub source: String, pub target: String }
#[derive(Debug, Clone, serde::Deserialize, Default)]
pub struct RunSpec {
    pub image: String,
    #[serde(default)] pub name: String,
    #[serde(default)] pub ports: Vec<PortMap>,
    /// KEY=VALUE
    #[serde(default)] pub env: Vec<String>,
    #[serde(default)] pub mounts: Vec<Mount>,
    /// no | unless-stopped | always | on-failure
    #[serde(default)] pub restart: String,
    /// Optional command, split on spaces.
    #[serde(default)] pub command: String,
}

/// A Windows path for a bind mount, as the engine sees it (WSL engine: /mnt/c/…).
pub fn host_path(ep: &Endpoint, p: &str) -> String {
    let b = p.as_bytes();
    let win = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    match ep {
        Endpoint::Wsl(_) if win => format!("/mnt/{}/{}", (b[0] as char).to_ascii_lowercase(), p[3..].replace('\\', "/").trim_end_matches('/')),
        _ => p.to_string(),
    }
}

/// Splits a command line like a shell would for simple cases: spaces, "double" and 'single' quotes.
pub fn split_cmd(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut q, mut any) = (vec![], String::new(), None::<char>, false);
    for c in s.chars() {
        match (q, c) {
            (None, '"' | '\'') => { q = Some(c); any = true; }
            (Some(x), c) if c == x => q = None,
            (None, c) if c.is_whitespace() => { if any { out.push(std::mem::take(&mut cur)); any = false; } }
            (_, c) => { cur.push(c); any = true; }
        }
    }
    if any { out.push(cur); }
    out
}

fn is_win_path(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

pub fn run_body(ep: &Endpoint, s: &RunSpec) -> anyhow::Result<Value> {
    if !valid_image(&s.image) { anyhow::bail!("invalid image name {:?}", s.image); }
    let mut exposed = serde_json::Map::new();
    let mut bindings = serde_json::Map::new();
    for p in &s.ports {
        if p.container == 0 { continue; }
        let k = format!("{}/{}", p.container, if p.udp { "udp" } else { "tcp" });
        exposed.insert(k.clone(), serde_json::json!({}));
        if p.host > 0 { bindings.insert(k, serde_json::json!([{ "HostPort": p.host.to_string() }])); }
    }
    let mut binds = vec![];
    for m in &s.mounts {
        let (src, dst) = (m.source.trim(), m.target.trim());
        let (dst, ro) = match dst.strip_suffix(":ro") { Some(d) => (d, true), None => (dst.strip_suffix(":rw").unwrap_or(dst), false) };
        if src.is_empty() || !dst.starts_with('/') { anyhow::bail!("mount needs a source and an absolute target (/data)"); }
        if src.starts_with("\\\\") || src.starts_with("//") { anyhow::bail!("network folders ({src}) cannot be mounted"); }
        // dockerd would silently create a missing folder as an empty root-owned directory
        if is_win_path(src) && !std::path::Path::new(src).is_dir() { anyhow::bail!("folder {src} does not exist"); }
        if !is_win_path(src) && !src.starts_with('/') && !valid_ref(src) { anyhow::bail!("{src:?} is neither a folder nor a volume name"); }
        binds.push(format!("{}:{dst}{}", host_path(ep, src), if ro { ":ro" } else { "" }));
    }
    for e in &s.env { if !e.contains('=') || e.starts_with('=') { anyhow::bail!("environment line {e:?} is not KEY=VALUE"); } }
    let restart = match s.restart.as_str() { "" | "no" => "no", "unless-stopped" => "unless-stopped", "always" => "always", "on-failure" => "on-failure", x => anyhow::bail!("unknown restart policy {x}") };
    let mut body = serde_json::json!({
        "Image": s.image,
        "Env": s.env,
        "ExposedPorts": exposed,
        "Labels": { "com.wagonr.created": "1" },
        "HostConfig": { "PortBindings": bindings, "Binds": binds, "RestartPolicy": { "Name": restart } },
    });
    let cmd = split_cmd(&s.command);
    if !cmd.is_empty() { body["Cmd"] = serde_json::json!(cmd); }
    Ok(body)
}

/// Creates and starts a container; pulls the image first when the engine does not have it.
pub fn run(ep: &Endpoint, s: &RunSpec) -> anyhow::Result<String> {
    let body = run_body(ep, s)?;
    // A container may bind a port Windows already uses; localhost would then still reach the Windows program.
    for p in s.ports.iter().filter(|p| p.host > 0 && !p.udp) {
        if std::net::TcpListener::bind(("127.0.0.1", p.host)).is_err() {
            anyhow::bail!("port {} is already used on this PC: pick another host port", p.host);
        }
    }
    let name = s.name.trim();
    if !name.is_empty() && (!valid_ref(name) || name.contains(':')) { anyhow::bail!("invalid container name {name:?}"); }
    let path = if name.is_empty() { "/containers/create".to_string() } else { format!("/containers/create?name={}", pct(name)) };
    let mut r = request(ep, "POST", &path, Some(&body), Duration::from_secs(60))?;
    if r.status == 404 && String::from_utf8_lossy(&r.body).contains("No such image") {
        pull(ep, &s.image)?;
        r = request(ep, "POST", &path, Some(&body), Duration::from_secs(60))?;
    }
    let v = r.ok()?.json()?;
    let id = v.get("Id").and_then(|x| x.as_str()).unwrap_or("").to_string();
    if let Err(e) = container_action(ep, &id, "start") {
        anyhow::bail!("created but could not start: {e:#}");
    }
    Ok(id)
}

// ---------------------------------------------------------------- docker CLI + compose (for the WSL engine)
// Official static Linux binaries, kept under <home>/bin/docker-cli and run from /mnt/<drive>
// inside the distro: nothing is installed into the distro itself.

pub fn cli_dir(s: &crate::config::Settings) -> std::path::PathBuf { s.home.join("bin").join("docker-cli") }

/// D:\x\y → /mnt/d/x/y
pub fn wsl_path(p: &std::path::Path) -> String { host_path(&Endpoint::Wsl(String::new()), &p.display().to_string()) }

#[derive(Debug, Clone, Serialize, Default)]
pub struct CliState { pub docker: Option<String>, pub compose: Option<String>, pub buildx: Option<String>, pub dir: String }

pub fn cli_state(s: &crate::config::Settings) -> CliState {
    let d = cli_dir(s);
    let read = |f: &str| std::fs::read_to_string(d.join(f)).ok().map(|x| x.trim().to_string()).filter(|x| !x.is_empty());
    CliState {
        docker: d.join("docker").is_file().then(|| read("docker.version").unwrap_or_default()),
        compose: d.join("cli-plugins").join("docker-compose").is_file().then(|| read("compose.version").unwrap_or_default()),
        buildx: d.join("cli-plugins").join("docker-buildx").is_file().then(|| read("buildx.version").unwrap_or_default()),
        dir: d.display().to_string(),
    }
}

fn http() -> anyhow::Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder().user_agent("wagon-r").timeout(Duration::from_secs(900)).build()?)
}

/// Highest docker-X.Y.Z.tgz in Docker's static index.
pub fn latest_static(index_html: &str) -> Option<String> {
    let mut best: Option<((u32, u32, u32), String)> = None;
    let mut rest = index_html;
    while let Some(i) = rest.find("docker-") {
        rest = &rest[i + 7..];
        let end = rest.find(".tgz").unwrap_or(0);
        let v = &rest[..end];
        let p: Vec<u32> = v.split('.').filter_map(|x| x.parse().ok()).collect();
        if end > 0 && p.len() == 3 && v.split('.').count() == 3 {
            let k = (p[0], p[1], p[2]);
            if best.as_ref().map_or(true, |b| k > b.0) { best = Some((k, v.to_string())); }
        }
    }
    best.map(|b| b.1)
}

fn sha256_file(p: &std::path::Path) -> anyhow::Result<String> {
    let mut c = Command::new("powershell");
    c.args(["-NoProfile", "-Command", &format!("(Get-FileHash -Algorithm SHA256 -LiteralPath '{}').Hash", p.display())]);
    let o = hidden(&mut c).output()?;
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_ascii_lowercase())
}

/// Downloads docker (CLI) and the compose plugin. Returns "docker X, compose vY".
pub fn install_cli(s: &crate::config::Settings, force: bool) -> anyhow::Result<String> {
    let c = http()?;
    let dir = cli_dir(s);
    let tmp = dir.join(".tmp");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(tmp.join("x"))?;
    std::fs::create_dir_all(dir.join("cli-plugins"))?;
    let have = if force { CliState::default() } else { cli_state(s) };
    let mut done = vec![];
    if let Some(v) = have.docker.clone().filter(|v| !v.is_empty()) { done.push(format!("docker {v}")); } else {
    // docker CLI from the static tarball (only docker/docker is kept)
    let idx = c.get("https://download.docker.com/linux/static/stable/x86_64/").send()?.error_for_status()?.text()?;
    let v = latest_static(&idx).ok_or_else(|| anyhow::anyhow!("no docker version found on download.docker.com"))?;
    let tgz = tmp.join("docker.tgz");
    let mut r = c.get(format!("https://download.docker.com/linux/static/stable/x86_64/docker-{v}.tgz")).send()?.error_for_status()?;
    std::io::copy(&mut r, &mut std::fs::File::create(&tgz)?)?;
    let mut t = Command::new("tar");
    t.arg("-xzf").arg(&tgz).arg("-C").arg(tmp.join("x")).arg("docker/docker");
    let o = hidden(&mut t).output()?;
    if !o.status.success() { anyhow::bail!("tar: {}", String::from_utf8_lossy(&o.stderr)); }
    std::fs::copy(tmp.join("x").join("docker").join("docker"), dir.join("docker"))?;
    std::fs::write(dir.join("docker.version"), &v)?;
    done.push(format!("docker {v}"));
    }
    if let Some(v) = have.compose.clone().filter(|v| !v.is_empty()) { done.push(format!("compose {v}")); } else {
    // compose plugin from GitHub releases, checked against its .sha256
    let rel: Value = serde_json::from_str(&c.get("https://api.github.com/repos/docker/compose/releases/latest").send()?.error_for_status()?.text()?)?;
    let tag = rel.get("tag_name").and_then(|x| x.as_str()).ok_or_else(|| anyhow::anyhow!("no compose release"))?.to_string();
    let base = format!("https://github.com/docker/compose/releases/download/{tag}/docker-compose-linux-x86_64");
    let want = c.get(format!("{base}.sha256")).send()?.error_for_status()?.text()?.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    let bin = tmp.join("docker-compose");
    let mut r = c.get(&base).send()?.error_for_status()?;
    std::io::copy(&mut r, &mut std::fs::File::create(&bin)?)?;
    let got = sha256_file(&bin)?;
    if want.len() != 64 || got != want { anyhow::bail!("compose download checksum mismatch ({got} vs {want})"); }
    std::fs::copy(&bin, dir.join("cli-plugins").join("docker-compose"))?;
    std::fs::write(dir.join("compose.version"), &tag)?;
    done.push(format!("compose {tag}"));
    }
    if let Some(v) = have.buildx.clone().filter(|v| !v.is_empty()) { done.push(format!("buildx {v}")); } else {
        // buildx plugin (compose build needs it), checked against the release's checksums.txt
        let rel: Value = serde_json::from_str(&c.get("https://api.github.com/repos/docker/buildx/releases/latest").send()?.error_for_status()?.text()?)?;
        let tag = rel.get("tag_name").and_then(|x| x.as_str()).ok_or_else(|| anyhow::anyhow!("no buildx release"))?.to_string();
        let asset = format!("buildx-{tag}.linux-amd64");
        let sums = c.get(format!("https://github.com/docker/buildx/releases/download/{tag}/checksums.txt")).send()?.error_for_status()?.text()?;
        let want = checksum_for(&sums, &asset).ok_or_else(|| anyhow::anyhow!("no checksum for {asset}"))?;
        let bin = tmp.join("docker-buildx");
        let mut r = c.get(format!("https://github.com/docker/buildx/releases/download/{tag}/{asset}")).send()?.error_for_status()?;
        std::io::copy(&mut r, &mut std::fs::File::create(&bin)?)?;
        let got = sha256_file(&bin)?;
        if got != want { anyhow::bail!("buildx download checksum mismatch ({got} vs {want})"); }
        std::fs::copy(&bin, dir.join("cli-plugins").join("docker-buildx"))?;
        std::fs::write(dir.join("buildx.version"), &tag)?;
        done.push(format!("buildx {tag}"));
    }
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(done.join(", "))
}

/// The sha256 of `name` in a checksums.txt ("<hash>  *name" or "<hash>  name").
pub fn checksum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let h = it.next()?;
        let n = it.next()?.trim_start_matches('*');
        (n == name && h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit())).then(|| h.to_ascii_lowercase())
    })
}

pub const COMPOSE_FILES: &[&str] = &["compose.yaml", "compose.yml", "docker-compose.yml", "docker-compose.yaml"];

/// Folder for compose inside the distro: a Windows path becomes /mnt/<drive>/…
fn linux_dir(dir: &str) -> anyhow::Result<String> {
    let d = dir.trim().trim_end_matches(['\\', '/']);
    if is_win_path(&format!("{d}\\")) || is_win_path(d) {
        if !std::path::Path::new(&format!("{d}\\")).is_dir() { anyhow::bail!("folder {d} does not exist"); }
        return Ok(host_path(&Endpoint::Wsl(String::new()), d));
    }
    if d.starts_with('/') && !d.contains("..") { return Ok(d.to_string()); }
    anyhow::bail!("use a full folder path, e.g. D:\\projects\\shop")
}

fn safe_arg(a: &str) -> bool { !a.is_empty() && a.len() < 300 && !a.contains(['\0', '\n', '\r', '`', '$', ';', '|', '&']) }

/// Runs `docker compose <action>` for a project inside the WSL distro of the engine.
/// `files` = comma separated (as in the compose label) or empty to let compose find it.
pub fn compose(s: &crate::config::Settings, ep: &Endpoint, dir: &str, files: &str, project: &str, action: &str) -> anyhow::Result<String> {
    let Endpoint::Wsl(distro) = ep else { anyhow::bail!("compose runs with a WSL engine (Engine page): this engine is {}", ep.label()) };
    let st = cli_state(s);
    if st.docker.is_none() || st.compose.is_none() { anyhow::bail!("compose-missing"); }
    let args: &[&str] = match action {
        "up" => &["up", "-d", "--remove-orphans"],
        "down" => &["down", "--remove-orphans"],
        "pull" => &["pull"],
        "restart" => &["restart"],
        "stop" => &["stop"],
        "start" => &["start"],
        "build" => {
            if cli_state(s).buildx.is_none() { anyhow::bail!("compose-missing: building an image needs the buildx plugin"); }
            &["up", "-d", "--build", "--remove-orphans"]
        }
        _ => anyhow::bail!("unknown compose action {action}"),
    };
    let ldir = linux_dir(dir)?;
    let cli = wsl_path(&cli_dir(s));
    let mut c = Command::new("wsl.exe");
    c.args(["-d", distro, "-u", "root", "-e", "env", &format!("DOCKER_CONFIG={cli}"), "COMPOSE_ANSI=never", &format!("{cli}/docker"), "compose", "--project-directory", &ldir]);
    for f in files.split(',').map(str::trim).filter(|f| !f.is_empty()) {
        // a bare file name (compose.yaml) is relative to the project folder, not to wsl.exe's cwd
        let lf = if is_win_path(f) { host_path(&Endpoint::Wsl(String::new()), f) } else if f.starts_with('/') { f.to_string() } else { format!("{ldir}/{f}") };
        if !safe_arg(&lf) { anyhow::bail!("invalid compose file {f:?}"); }
        c.args(["-f", &lf]);
    }
    let p = project.trim();
    if !p.is_empty() {
        if !p.chars().all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || "-_".contains(ch)) { anyhow::bail!("project names use lowercase letters, digits, - and _"); }
        c.args(["-p", p]);
    }
    if !safe_arg(&ldir) { anyhow::bail!("invalid folder"); }
    c.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = hidden(&mut c).spawn()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || { let _ = tx.send(child.wait_with_output()); });
    let o = rx.recv_timeout(Duration::from_secs(1800)).map_err(|_| anyhow::anyhow!("compose did not finish within 30 min"))??;
    let out = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    // layer-by-layer pull progress is noise in a dialog: keep the lines that say what happened
    let clean: String = strip_ansi(&out).lines()
        .filter(|l| !["Downloading", "Extracting", "Waiting", "Verifying Checksum", "Download complete", "Pulling fs layer", "Already exists", "Pull complete"].iter().any(|w| l.contains(w)))
        .collect::<Vec<_>>().join("\n");
    if !o.status.success() {
        // `up` of a service with `build:` needs buildx too: ask for the install instead of a raw error
        if clean.contains("requires buildx") { anyhow::bail!("compose-missing: building an image needs the buildx plugin"); }
        anyhow::bail!("{}", clean.trim());
    }
    Ok(clean.trim().to_string())
}

pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            if it.peek() == Some(&'[') { it.next(); while let Some(&n) = it.peek() { it.next(); if n.is_ascii_alphabetic() { break; } } }
            continue;
        }
        if c != '\r' { out.push(c); }
    }
    out
}

/// Which compose file a folder has (Windows path), if any.
pub fn find_compose_file(dir: &str) -> Option<String> {
    COMPOSE_FILES.iter().find(|f| std::path::Path::new(dir).join(f).is_file()).map(|f| f.to_string())
}

// ---------------------------------------------------------------- exec / shell / files

#[derive(Debug, Clone, Serialize)]
pub struct ExecOut { pub exit: i64, pub lines: Vec<LogLine> }

/// Runs a command in a running container (no TTY) and returns its output and exit code.
pub fn exec(ep: &Endpoint, id: &str, cmd: &[&str], timeout: Duration) -> anyhow::Result<ExecOut> {
    need(id)?;
    let c = request(ep, "POST", &format!("/containers/{id}/exec"), Some(&serde_json::json!({ "AttachStdout": true, "AttachStderr": true, "Tty": false, "Cmd": cmd })), Duration::from_secs(15))?.ok()?.json()?;
    let eid = c.get("Id").and_then(|x| x.as_str()).ok_or_else(|| anyhow::anyhow!("no exec id"))?.to_string();
    need(&eid)?;
    let r = request(ep, "POST", &format!("/exec/{eid}/start"), Some(&serde_json::json!({ "Detach": false, "Tty": false })), timeout)?.ok()?;
    let exit = get(ep, &format!("/exec/{eid}/json")).ok().and_then(|v| v.get("ExitCode").and_then(|x| x.as_i64())).unwrap_or(-1);
    Ok(ExecOut { exit, lines: demux(&r.body).into_iter().map(|(err, text)| LogLine { err, text }).collect() })
}

pub fn run_command(ep: &Endpoint, id: &str, line: &str) -> anyhow::Result<ExecOut> {
    if line.trim().is_empty() || line.len() > 4000 { anyhow::bail!("empty or too long command"); }
    exec(ep, id, &["sh", "-c", line], Duration::from_secs(120)).map_err(|e| {
        if format!("{e:#}").contains("executable file not found") { anyhow::anyhow!("this container has no shell (sh)") } else { e }
    })
}

/// Opens an interactive shell for the container in Windows Terminal (or cmd).
pub fn open_shell(s: &crate::config::Settings, ep: &Endpoint, id: &str) -> anyhow::Result<()> {
    need(id)?;
    let inner = "command -v bash >/dev/null && exec bash || exec sh";
    let mut args: Vec<String> = match ep {
        Endpoint::Wsl(d) => {
            let cli = wsl_path(&cli_dir(s));
            if !cli_dir(s).join("docker").is_file() { anyhow::bail!("compose-missing"); }
            ["wsl.exe", "-d", d, "-u", "root", "-e", "env", &format!("DOCKER_CONFIG={cli}"), &format!("{cli}/docker")].iter().map(|x| x.to_string()).collect()
        }
        _ => vec!["docker".into(), "-H".into(), match ep { Endpoint::Pipe(n) => format!("npipe:////./pipe/{n}"), Endpoint::Tcp(a) => format!("tcp://{a}"), _ => unreachable!() }],
    };
    args.extend(["exec", "-it", id, "sh", "-c", inner].iter().map(|x| x.to_string()));
    let short: String = id.chars().take(12).collect();
    let wt = Command::new("wt").args(["new-tab", "--title", &format!("docker {short}")]).args(&args).spawn();
    if wt.is_ok() { return Ok(()); }
    let line = args.iter().map(|a| if a.contains(' ') { format!("\"{a}\"") } else { a.clone() }).collect::<Vec<_>>().join(" ");
    Command::new("cmd").args(["/C", "start", "", "cmd", "/K"]).raw_arg_compat(&line).spawn()?;
    Ok(())
}

trait RawArg { fn raw_arg_compat(&mut self, s: &str) -> &mut Self; }
impl RawArg for Command {
    fn raw_arg_compat(&mut self, s: &str) -> &mut Self {
        #[cfg(windows)] { use std::os::windows::process::CommandExt; self.raw_arg(s) }
        #[cfg(not(windows))] { self.arg(s) }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FileEntry { pub name: String, pub kind: String, pub size: u64, pub mtime: i64 }

/// Container paths: absolute, no NUL/newline.
fn need_path(p: &str) -> anyhow::Result<()> {
    if !p.starts_with('/') || p.contains(['\0', '\n', '\r']) || p.len() > 1000 { anyhow::bail!("invalid path {p:?}"); }
    Ok(())
}

/// Parses `stat -c '%F|%s|%Y|%n'` lines.
pub fn parse_listing(lines: &[LogLine]) -> Vec<FileEntry> {
    let mut v: Vec<FileEntry> = lines.iter().filter(|l| !l.err).filter_map(|l| {
        let mut it = l.text.splitn(4, '|');
        let (t, sz, mt, path) = (it.next()?, it.next()?, it.next()?, it.next()?);
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        let kind = if t.contains("directory") { "dir" } else if t.contains("link") { "link" } else if t.contains("regular") { "file" } else { "other" };
        Some(FileEntry { name, kind: kind.into(), size: sz.parse().unwrap_or(0), mtime: mt.parse().unwrap_or(0) })
    }).filter(|e| !e.name.is_empty()).collect();
    v.sort_by(|a, b| (a.kind != "dir", a.name.to_lowercase()).cmp(&(b.kind != "dir", b.name.to_lowercase())));
    v
}

pub fn list_dir(ep: &Endpoint, id: &str, path: &str) -> anyhow::Result<Vec<FileEntry>> {
    need_path(path)?;
    let o = exec(ep, id, &["sh", "-c", "find \"$1\" -mindepth 1 -maxdepth 1 -exec stat -c '%F|%s|%Y|%n' {} +", "sh", path], Duration::from_secs(30))
        .map_err(|e| if format!("{e:#}").contains("executable file not found") { anyhow::anyhow!("this container has no shell, files cannot be listed") } else { e })?;
    if o.exit != 0 && o.lines.iter().all(|l| l.err) {
        anyhow::bail!("{}", o.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ").trim().to_string());
    }
    Ok(parse_listing(&o.lines))
}

pub const VIEW_MAX: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct FileText { pub text: String, pub truncated: bool, pub binary: bool }

pub fn read_file(ep: &Endpoint, id: &str, path: &str) -> anyhow::Result<FileText> {
    need_path(path)?;
    let tar = archive(ep, id, path)?;
    let (_, data) = tar_first_file(&tar).ok_or_else(|| anyhow::anyhow!("{path} is not a regular file"))?;
    let truncated = data.len() > VIEW_MAX;
    let d = &data[..data.len().min(VIEW_MAX)];
    let binary = d.iter().take(8000).any(|b| *b == 0);
    Ok(FileText { text: if binary { String::new() } else { String::from_utf8_lossy(d).to_string() }, truncated, binary })
}

/// The archive of a path; a symbolic link is followed once (readlink -f) so /etc/os-release works.
fn archive(ep: &Endpoint, id: &str, path: &str) -> anyhow::Result<Vec<u8>> {
    let t = archive_raw(ep, id, path)?;
    if tar_first_file(&t).is_none() && t.len() >= 512 && t[156] == b'2' {
        if let Ok(o) = exec(ep, id, &["readlink", "-f", path], Duration::from_secs(15)) {
            if let Some(real) = o.lines.iter().find(|l| !l.err).map(|l| l.text.trim().to_string()).filter(|r| r.starts_with('/') && r != path) {
                return archive_raw(ep, id, &real);
            }
        }
    }
    Ok(t)
}

fn archive_raw(ep: &Endpoint, id: &str, path: &str) -> anyhow::Result<Vec<u8>> {
    need(id)?;
    let p: String = path.split('/').map(pct).collect::<Vec<_>>().join("/");
    Ok(request(ep, "GET", &format!("/containers/{id}/archive?path={p}"), None, Duration::from_secs(120))?.ok()?.body)
}

/// Saves one file of the container into the Downloads folder; returns where.
pub fn download_file(ep: &Endpoint, id: &str, path: &str) -> anyhow::Result<String> {
    need_path(path)?;
    let tar = archive(ep, id, path)?;
    let (name, data) = tar_first_file(&tar).ok_or_else(|| anyhow::anyhow!("{path} is not a regular file"))?;
    let base = std::path::Path::new(&name).file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let dir = dirs::download_dir().unwrap_or_else(std::env::temp_dir);
    let mut dest = dir.join(&base);
    let mut n = 1;
    while dest.exists() {
        let (stem, ext) = match base.rsplit_once('.') { Some((a, b)) if !a.is_empty() => (a.to_string(), format!(".{b}")), _ => (base.clone(), String::new()) };
        dest = dir.join(format!("{stem} ({n}){ext}"));
        n += 1;
    }
    std::fs::write(&dest, data)?;
    Ok(dest.display().to_string())
}

/// Puts one file into a folder of the container.
pub fn upload_file(ep: &Endpoint, id: &str, dir: &str, name: &str, data: &[u8]) -> anyhow::Result<()> {
    need(id)?;
    need_path(dir)?;
    if name.is_empty() || name.contains(['/', '\\', '\0']) || name == "." || name == ".." { anyhow::bail!("invalid file name"); }
    if data.len() > 25 * 1024 * 1024 { anyhow::bail!("file too large (25 MB max)"); }
    let tar = tar_single(name, data, std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0))?;
    let p: String = dir.split('/').map(pct).collect::<Vec<_>>().join("/");
    request_raw(ep, "PUT", &format!("/containers/{id}/archive?path={p}"), Some(("application/x-tar", &tar)), Duration::from_secs(120))?.ok()?;
    Ok(())
}

fn octal(field: &[u8]) -> u64 {
    let s: String = field.iter().take_while(|b| **b != 0).map(|b| *b as char).collect();
    u64::from_str_radix(s.trim(), 8).unwrap_or(0)
}

/// First regular file of a tar (ustar/GNU/pax headers skipped).
pub fn tar_first_file(t: &[u8]) -> Option<(String, Vec<u8>)> {
    let mut i = 0;
    let mut long_name: Option<String> = None;
    while i + 512 <= t.len() {
        let h = &t[i..i + 512];
        if h.iter().all(|b| *b == 0) { return None; }
        let size = octal(&h[124..136]) as usize;
        let typ = h[156];
        let data_start = i + 512;
        let data_end = (data_start + size).min(t.len());
        let mut name: String = String::from_utf8_lossy(&h[0..100]).trim_end_matches('\0').to_string();
        if &h[257..262] == b"ustar" {
            let prefix = String::from_utf8_lossy(&h[345..500]).trim_end_matches('\0').to_string();
            if !prefix.is_empty() { name = format!("{prefix}/{name}"); }
        }
        match typ {
            b'L' => { long_name = Some(String::from_utf8_lossy(&t[data_start..data_end]).trim_end_matches('\0').to_string()); }
            b'0' | 0 => return Some((long_name.take().unwrap_or(name), t[data_start..data_end].to_vec())),
            // pax extended headers come before the entry itself
            b'x' | b'g' => {}
            // the path itself is a folder, a link or a device: not a file
            _ => return None,
        }
        i = data_start + size.div_ceil(512) * 512;
    }
    None
}

/// A tar holding one file (ustar, mode 0644).
pub fn tar_single(name: &str, data: &[u8], mtime: u64) -> anyhow::Result<Vec<u8>> {
    if name.len() > 99 { anyhow::bail!("file name too long"); }
    let mut h = [0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    let put = |h: &mut [u8; 512], at: usize, len: usize, v: u64| { let s = format!("{:0w$o}\0", v, w = len - 1); h[at..at + len].copy_from_slice(s.as_bytes()); };
    put(&mut h, 100, 8, 0o644);
    put(&mut h, 108, 8, 0);
    put(&mut h, 116, 8, 0);
    put(&mut h, 124, 12, data.len() as u64);
    put(&mut h, 136, 12, mtime);
    h[148..156].copy_from_slice(b"        ");
    h[156] = b'0';
    h[257..263].copy_from_slice(b"ustar\0");
    h[263..265].copy_from_slice(b"00");
    let sum: u32 = h.iter().map(|b| *b as u32).sum();
    let cs = format!("{:06o}\0 ", sum);
    h[148..156].copy_from_slice(cs.as_bytes());
    let mut out = h.to_vec();
    out.extend_from_slice(data);
    out.resize(out.len().div_ceil(512) * 512, 0);
    out.extend_from_slice(&[0u8; 1024]);
    Ok(out)
}

// ---------------------------------------------------------------- projects (compose folders) + overview numbers

#[derive(Debug, Clone, Serialize, serde::Deserialize, Default, PartialEq)]
pub struct ProjectReg { pub name: String, pub dir: String }

#[derive(Debug, Clone, Serialize, Default)]
pub struct ProjectInfo {
    pub name: String,
    /// Windows path when known (C:\…), else the engine's path.
    pub dir: String,
    pub files: String,
    /// running | partial | stopped | empty
    pub status: String,
    pub running: usize,
    pub total: usize,
    pub unhealthy: usize,
    pub created: i64,
    pub registered: bool,
    pub compose_file: Option<String>,
}

pub fn valid_project(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty() && b.len() <= 63 && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// /mnt/d/x/y → D:\x\y (paths compose saw inside WSL)
pub fn mnt_to_win(p: &str) -> String {
    let b = p.as_bytes();
    if p.starts_with("/mnt/") && b.len() >= 6 && b[5].is_ascii_alphabetic() && (b.len() == 6 || b[6] == b'/') {
        let rest = if b.len() > 7 { p[7..].replace('/', "\\") } else { String::new() };
        return format!("{}:\\{rest}", (b[5] as char).to_ascii_uppercase());
    }
    p.to_string()
}

/// Registered projects plus the ones found on containers (compose labels).
pub fn projects(reg: &[ProjectReg], ctrs: &[Ctr]) -> Vec<ProjectInfo> {
    let mut map: std::collections::BTreeMap<String, ProjectInfo> = Default::default();
    for c in ctrs.iter().filter(|c| !c.project.is_empty()) {
        let p = map.entry(c.project.clone()).or_insert_with(|| ProjectInfo { name: c.project.clone(), dir: mnt_to_win(&c.workdir), files: c.config_files.clone(), created: c.created, ..Default::default() });
        p.total += 1;
        if c.state == "running" { p.running += 1; }
        if c.status.contains("unhealthy") { p.unhealthy += 1; }
        if c.created > 0 && (p.created == 0 || c.created < p.created) { p.created = c.created; }
    }
    for r in reg {
        let p = map.entry(r.name.clone()).or_insert_with(|| ProjectInfo { name: r.name.clone(), ..Default::default() });
        p.dir = r.dir.clone();
        p.registered = true;
    }
    let mut out: Vec<ProjectInfo> = map.into_values().map(|mut p| {
        p.status = match (p.running, p.total) { (_, 0) => "empty", (0, _) => "stopped", (r, t) if r == t => "running", _ => "partial" }.into();
        if is_win_path(&format!("{}\\", p.dir.trim_end_matches('\\'))) {
            p.compose_file = find_compose_file(&p.dir);
            if p.created == 0 {
                p.created = std::fs::metadata(&p.dir).and_then(|m| m.created()).ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            }
        }
        p
    }).collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn win_dir(dir: &str) -> anyhow::Result<std::path::PathBuf> {
    let d = dir.trim().trim_end_matches(['\\', '/']);
    if !is_win_path(&format!("{d}\\")) || d.split(['\\', '/']).any(|x| x == "..") { anyhow::bail!("use a full folder path, e.g. D:\\docker\\shop"); }
    Ok(std::path::PathBuf::from(format!("{d}\\")))
}

pub const PROJECT_FILES: &[&str] = &["compose.yaml", "compose.yml", "docker-compose.yml", "docker-compose.yaml", "Dockerfile", ".env"];

/// Creates (or adopts) a compose project folder. Never overwrites a file that exists.
pub fn project_create(root: &std::path::Path, name: &str, dir: &str, mode: &str, compose: &str, dockerfile: &str) -> anyhow::Result<ProjectReg> {
    if !valid_project(name) { anyhow::bail!("project names use lowercase letters, digits, - and _ (start with a letter or digit)"); }
    let d = if dir.trim().is_empty() { root.join(name) } else { win_dir(dir)? };
    match mode {
        "existing" => {
            if !d.is_dir() { anyhow::bail!("folder {} does not exist", d.display()); }
            if find_compose_file(&d.display().to_string()).is_none() { anyhow::bail!("no compose.yaml / docker-compose.yml in {}", d.display()); }
        }
        "new" => {
            if compose.trim().is_empty() { anyhow::bail!("the compose file is empty"); }
            if d.is_dir() && find_compose_file(&d.display().to_string()).is_some() { anyhow::bail!("{} already has a compose file: use \"existing folder\"", d.display()); }
            if !dockerfile.trim().is_empty() && d.join("Dockerfile").exists() { anyhow::bail!("{} already has a Dockerfile", d.display()); }
            std::fs::create_dir_all(&d)?;
            std::fs::write(d.join("compose.yaml"), compose.replace("\r\n", "\n"))?;
            if !dockerfile.trim().is_empty() { std::fs::write(d.join("Dockerfile"), dockerfile.replace("\r\n", "\n"))?; }
        }
        _ => anyhow::bail!("unknown mode {mode}"),
    }
    Ok(ProjectReg { name: name.into(), dir: d.display().to_string().trim_end_matches('\\').to_string() })
}

fn project_path(dir: &str, file: &str) -> anyhow::Result<std::path::PathBuf> {
    if !PROJECT_FILES.contains(&file) { anyhow::bail!("only {} can be edited here", PROJECT_FILES.join(", ")); }
    Ok(win_dir(dir)?.join(file))
}

pub fn project_file_get(dir: &str, file: &str) -> anyhow::Result<Option<String>> {
    let p = project_path(dir, file)?;
    if !p.exists() { return Ok(None); }
    let meta = std::fs::metadata(&p)?;
    if meta.len() > 1024 * 1024 { anyhow::bail!("{file} is larger than 1 MB"); }
    Ok(Some(std::fs::read_to_string(&p)?))
}

pub fn project_file_set(dir: &str, file: &str, text: &str) -> anyhow::Result<()> {
    let p = project_path(dir, file)?;
    if !p.parent().is_some_and(|x| x.is_dir()) { anyhow::bail!("folder {dir} does not exist"); }
    std::fs::write(&p, text.replace("\r\n", "\n"))?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct DiskUse { pub images: u64, pub containers: u64, pub volumes: u64, pub build_cache: u64 }

pub fn parse_df(v: &Value) -> DiskUse {
    let sum = |arr: &str, f: &dyn Fn(&Value) -> Option<i64>| v.get(arr).and_then(|x| x.as_array()).map(|a| a.iter().filter_map(f).filter(|n| *n > 0).sum::<i64>() as u64).unwrap_or(0);
    DiskUse {
        images: v.get("LayersSize").and_then(|x| x.as_u64()).unwrap_or(0),
        containers: sum("Containers", &|c| c.get("SizeRw").and_then(|x| x.as_i64())),
        volumes: sum("Volumes", &|c| c.pointer("/UsageData/Size").and_then(|x| x.as_i64())),
        build_cache: sum("BuildCache", &|c| c.get("Size").and_then(|x| x.as_i64())),
    }
}

pub fn system_df(ep: &Endpoint) -> anyhow::Result<DiskUse> {
    Ok(parse_df(&request(ep, "GET", "/system/df", None, Duration::from_secs(30))?.ok()?.json()?))
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct VmStats { pub mem_total: u64, pub mem_avail: u64, pub cpu: f64, pub disk_total: u64, pub disk_used: u64 }

/// Parses: meminfo lines, two "cpu ..." lines of /proc/stat, one df -B1 line.
pub fn parse_vm(txt: &str) -> VmStats {
    let mut v = VmStats::default();
    let mut cpus: Vec<Vec<u64>> = vec![];
    for l in txt.lines() {
        let f: Vec<&str> = l.split_whitespace().collect();
        match f.first().copied() {
            Some("MemTotal:") => v.mem_total = f.get(1).and_then(|x| x.parse::<u64>().ok()).unwrap_or(0) * 1024,
            Some("MemAvailable:") => v.mem_avail = f.get(1).and_then(|x| x.parse::<u64>().ok()).unwrap_or(0) * 1024,
            Some("cpu") => cpus.push(f[1..].iter().filter_map(|x| x.parse().ok()).collect()),
            Some(fs) if fs.starts_with('/') && f.len() >= 6 => {
                v.disk_total = f[1].parse().unwrap_or(0);
                v.disk_used = f[2].parse().unwrap_or(0);
            }
            _ => {}
        }
    }
    if cpus.len() >= 2 && cpus[0].len() >= 4 && cpus[1].len() >= 4 {
        let idle = |c: &Vec<u64>| c[3] + c.get(4).copied().unwrap_or(0);
        let total = |c: &Vec<u64>| c.iter().take(8).sum::<u64>();
        let (dt, di) = (total(&cpus[1]).saturating_sub(total(&cpus[0])), idle(&cpus[1]).saturating_sub(idle(&cpus[0])));
        if dt > 0 { v.cpu = (((dt - di.min(dt)) as f64 / dt as f64) * 1000.0).round() / 10.0; }
    }
    v
}

/// RAM / CPU / disk of the WSL distro that runs dockerd.
pub fn wsl_stats(distro: &str) -> anyhow::Result<VmStats> {
    let o = wsl_sh(distro, "head -3 /proc/meminfo; head -1 /proc/stat; sleep 0.5; head -1 /proc/stat; df -B1 /var/lib/docker 2>/dev/null | tail -1", 20)?;
    Ok(parse_vm(&o))
}

// ---------------------------------------------------------------- WSL engine

#[derive(Debug, Clone, Serialize, Default)]
pub struct Distro { pub name: String, pub running: bool, pub version: u8 }

#[cfg(test)]
mod auto_tests {
    use super::*;
    #[test]
    fn auto_candidates_only_running_wsl2_not_docker_desktop() {
        let d = |n: &str, r: bool, v: u8| Distro { name: n.into(), running: r, version: v };
        let l = [d("Ubuntu", true, 2), d("Debian", false, 2), d("docker-desktop", true, 2), d("Old", true, 1)];
        assert_eq!(auto_wsl_candidates(&l), vec!["Ubuntu".to_string()]);
    }
}

fn wide(b: &[u8]) -> String {
    if b.len() >= 2 && b.iter().skip(1).step_by(2).take(8).all(|x| *x == 0) {
        let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&u)
    } else {
        String::from_utf8_lossy(b).to_string()
    }
}

/// Parses `wsl -l -v` (UTF-16 on Windows). Does not start any distro.
pub fn parse_wsl_list(txt: &str) -> Vec<Distro> {
    txt.lines().skip(1).filter_map(|l| {
        let l = l.trim_start_matches('*').trim().replace('\u{feff}', "");
        let parts: Vec<&str> = l.split_whitespace().collect();
        if parts.len() < 3 { return None; }
        let version: u8 = parts[parts.len() - 1].parse().ok()?;
        let state = parts[parts.len() - 2];
        let name = parts[..parts.len() - 2].join(" ");
        Some(Distro { running: state.eq_ignore_ascii_case("Running"), version, name })
    }).filter(|d| !d.name.starts_with("docker-desktop")).collect()
}

pub fn wsl_distros() -> Vec<Distro> {
    let mut c = Command::new("wsl.exe");
    c.args(["-l", "-v"]);
    hidden(&mut c).output().map(|o| parse_wsl_list(&wide(&o.stdout))).unwrap_or_default()
}

fn wsl_sh(distro: &str, script: &str, secs: u64) -> anyhow::Result<String> {
    if Endpoint::parse(&format!("wsl:{distro}")).is_none() { anyhow::bail!("invalid distro"); }
    let mut c = Command::new("wsl.exe");
    c.args(["-d", distro, "-u", "root", "-e", "sh", "-c", script]).stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = hidden(&mut c).spawn()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || { let _ = tx.send(child.wait_with_output()); });
    let o = rx.recv_timeout(Duration::from_secs(secs)).map_err(|_| anyhow::anyhow!("WSL did not answer within {secs}s"))??;
    let out = format!("{}{}", wide(&o.stdout), wide(&o.stderr));
    if !o.status.success() { anyhow::bail!("{}", out.trim()); }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct WslCheck { pub distro: String, pub dockerd: bool, pub python3: bool, pub systemd: bool, pub running: bool }

/// Starts the distro (that is the point of the click) and reports what it has.
pub fn wsl_check(distro: &str) -> anyhow::Result<WslCheck> {
    let o = wsl_sh(distro, "command -v dockerd >/dev/null && echo DOCKERD; command -v python3 >/dev/null && echo PY; [ \"$(ps -p 1 -o comm= 2>/dev/null)\" = systemd ] && echo SYSTEMD; [ -S /var/run/docker.sock ] && echo SOCK", 60)?;
    Ok(WslCheck { distro: distro.into(), dockerd: o.contains("DOCKERD"), python3: o.contains("PY"), systemd: o.contains("SYSTEMD"), running: o.contains("SOCK") && ping(&Endpoint::Wsl(distro.into()), Duration::from_secs(5)) })
}

pub fn wsl_engine(distro: &str, start: bool) -> anyhow::Result<()> {
    let script = if start {
        "if [ \"$(ps -p 1 -o comm=)\" = systemd ]; then systemctl start docker; else service docker start; fi"
    } else {
        "if [ \"$(ps -p 1 -o comm=)\" = systemd ]; then systemctl stop docker docker.socket; else service docker stop; fi"
    };
    wsl_sh(distro, script, 90)?;
    if start {
        let ep = Endpoint::Wsl(distro.into());
        for _ in 0..20 { if ping(&ep, Duration::from_secs(3)) { return Ok(()); } std::thread::sleep(Duration::from_millis(500)); }
        anyhow::bail!("dockerd did not come up in {distro}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn serve(parts: Vec<Vec<u8>>) -> Endpoint {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0u8; 4096];
            let _ = s.read(&mut b);
            for p in parts { s.write_all(&p).unwrap(); s.flush().unwrap(); std::thread::sleep(Duration::from_millis(20)); }
        });
        Endpoint::Tcp(format!("127.0.0.1:{port}"))
    }

    #[test]
    fn endpoints() {
        assert_eq!(Endpoint::parse("npipe:////./pipe/docker_engine"), Some(Endpoint::Pipe("docker_engine".into())));
        assert_eq!(Endpoint::parse(r"\\.\pipe\kiri"), Some(Endpoint::Pipe("kiri".into())));
        assert_eq!(Endpoint::parse("tcp://127.0.0.1:2375"), Some(Endpoint::Tcp("127.0.0.1:2375".into())));
        assert_eq!(Endpoint::parse("wsl:Ubuntu-22.04"), Some(Endpoint::Wsl("Ubuntu-22.04".into())));
        assert_eq!(Endpoint::parse("wsl:Ubuntu; rm -rf /"), None);
        assert_eq!(Endpoint::parse("tcp://x:notaport"), None);
    }

    #[test]
    fn chunked_fragmented_over_tcp() {
        let ep = serve(vec![
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Type: application/json\r\n\r\n".to_vec(),
            b"5\r\n[{\"Id\r\n".to_vec(),
            b"9\r\n\":\"abc\"}]\r\n0\r\n\r\n".to_vec(),
        ]);
        let v = request(&ep, "GET", "/containers/json", None, Duration::from_secs(3)).unwrap().json().unwrap();
        assert_eq!(v[0]["Id"], "abc");
    }

    #[test]
    fn content_length_and_204_and_error() {
        let ep = serve(vec![b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nOK".to_vec()]);
        assert_eq!(request(&ep, "GET", "/_ping", None, Duration::from_secs(3)).unwrap().body, b"OK");
        let ep = serve(vec![b"HTTP/1.1 204 No Content\r\n\r\n".to_vec()]);
        assert_eq!(request(&ep, "POST", "/containers/x/start", None, Duration::from_secs(3)).unwrap().status, 204);
        let ep = serve(vec![b"HTTP/1.1 409 Conflict\r\nContent-Length: 27\r\n\r\n{\"message\":\"image in use\"}\n".to_vec()]);
        let e = request(&ep, "DELETE", "/images/x", None, Duration::from_secs(3)).unwrap().ok().unwrap_err().to_string();
        assert!(e.contains("409") && e.contains("image in use"), "{e}");
    }

    #[test]
    fn hung_engine_times_out() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || { let _keep = l.accept(); std::thread::sleep(Duration::from_secs(10)); });
        let t = std::time::Instant::now();
        assert!(request(&Endpoint::Tcp(format!("127.0.0.1:{port}")), "GET", "/_ping", None, Duration::from_secs(1)).is_err());
        assert!(t.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn log_frames() {
        let mut b = vec![1, 0, 0, 0, 0, 0, 0, 6];
        b.extend_from_slice(b"hello\n");
        b.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0, 9]);
        b.extend_from_slice(b"oops\nbad\n");
        let l = demux(&b);
        assert_eq!(l, vec![(false, "hello".into()), (true, "oops".into()), (true, "bad".into())]);
        assert_eq!(demux(b"tty line\r\nsecond\n"), vec![(false, "tty line".into()), (false, "second".into())]);
    }

    #[test]
    fn compose_grouping_and_usage() {
        let v: Value = serde_json::from_str(r#"[
          {"Id":"1","Names":["/shop-api-1"],"Image":"node:22-alpine","State":"running","Status":"Up 2 hours",
           "Labels":{"com.docker.compose.project":"shop","com.docker.compose.service":"api"},
           "Ports":[{"PrivatePort":3000,"PublicPort":3000,"Type":"tcp"},{"PrivatePort":3000,"PublicPort":3000,"Type":"tcp","IP":"::"}],
           "Mounts":[{"Type":"volume","Name":"shop_data"}],"Created":10},
          {"Id":"2","Names":["/lonely"],"Image":"redis:7","State":"exited","Status":"Exited (0)","Labels":{},"Ports":[{"PrivatePort":6379,"Type":"tcp"}],"Created":5},
          {"Id":"3","Names":["/blog-db-1"],"Image":"mysql:8.4","State":"running","Status":"Up","Labels":{"com.docker.compose.project":"blog","com.docker.compose.service":"db"},"Ports":[],"Created":7}
        ]"#).unwrap();
        let c = parse_containers(&v);
        assert_eq!(c.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["blog-db-1", "shop-api-1", "lonely"]);
        assert_eq!(c[1].ports, vec!["3000→3000"]);
        assert_eq!(c[1].web_port, Some(3000));
        assert_eq!(c[2].ports, vec!["6379/tcp"]);
        let imgs = parse_images(&serde_json::json!([{"Id":"sha256:a","RepoTags":["node:22-alpine"],"Size":5,"Created":1},{"Id":"sha256:b","RepoTags":["<none>:<none>"],"Size":1,"Created":2}]), &c);
        assert_eq!(imgs[1].used_by, 1);
        assert!(imgs[0].tags.is_empty());
        let vols = parse_volumes(&serde_json::json!({"Volumes":[{"Name":"shop_data","Driver":"local"},{"Name":"old","Driver":"local"}]}), &c);
        assert_eq!(vols[1].used_by, vec!["shop-api-1"]);
        assert!(vols[0].used_by.is_empty());
    }

    #[test]
    fn stats_math() {
        let v = serde_json::json!({
          "cpu_stats":{"cpu_usage":{"total_usage":2000},"system_cpu_usage":20000,"online_cpus":4},
          "precpu_stats":{"cpu_usage":{"total_usage":1000},"system_cpu_usage":10000},
          "memory_stats":{"usage":1000,"limit":4000,"stats":{"inactive_file":200}},
          "networks":{"eth0":{"rx_bytes":5,"tx_bytes":7}},
          "blkio_stats":{"io_service_bytes_recursive":[{"op":"read","value":3},{"op":"Write","value":4}]},
          "pids_stats":{"current":9}});
        let s = parse_stats(&v);
        assert_eq!((s.cpu, s.mem, s.net_rx, s.blk_write, s.pids), (40.0, 800, 5, 4, 9));
    }

    #[test]
    fn wsl_list_utf16() {
        let txt = "  NAME              STATE           VERSION\r\n* Ubuntu            Stopped         2\r\n  docker-desktop    Stopped         2\r\n  Debian            Running         2\r\n";
        let u: Vec<u8> = txt.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        let d = parse_wsl_list(&wide(&u));
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].name.as_str(), d[0].running, d[1].name.as_str(), d[1].running), ("Ubuntu", false, "Debian", true));
    }

    #[test]
    fn refs_and_pct() {
        assert!(valid_ref("sha256:abc") && valid_ref("shop_data") && !valid_ref("../x") && !valid_ref("a/b") && !valid_ref("-rf"));
        assert_eq!(pct("{\"a\":[\"x=y\"]}"), "%7B%22a%22%3A%5B%22x%3Dy%22%5D%7D");
    }

    #[test]
    fn pull_and_run_helpers() {
        assert_eq!(split_image("nginx"), ("nginx".into(), "latest".into()));
        assert_eq!(split_image("nginx:alpine"), ("nginx".into(), "alpine".into()));
        assert_eq!(split_image("localhost:5000/app"), ("localhost:5000/app".into(), "latest".into()));
        assert_eq!(split_image("ghcr.io/o/app:1.2"), ("ghcr.io/o/app".into(), "1.2".into()));
        assert!(valid_image("mysql:8.4") && !valid_image("-x") && !valid_image("a b") && !valid_image("x;rm"));
        assert_eq!(pull_result(b"{\"status\":\"Pulling\"}\r\n{\"status\":\"Status: Downloaded newer image for nginx:alpine\"}").unwrap(), "Status: Downloaded newer image for nginx:alpine");
        assert!(pull_result(b"{\"status\":\"Pulling\"}{\"errorDetail\":{\"message\":\"nope\"},\"error\":\"manifest unknown\"}").unwrap_err().to_string().contains("manifest unknown"));
        let wsl = Endpoint::Wsl("Ubuntu".into());
        assert_eq!(host_path(&wsl, r"D:\DevSpaces\site\"), "/mnt/d/DevSpaces/site");
        assert_eq!(host_path(&wsl, "myvolume"), "myvolume");
        assert_eq!(host_path(&Endpoint::Pipe("docker_engine".into()), r"C:\x"), r"C:\x");
        let spec = RunSpec { image: "nginx:alpine".into(), ports: vec![PortMap { host: 8080, container: 80, udp: false }], env: vec!["A=1".into()],
            mounts: vec![Mount { source: std::env::temp_dir().display().to_string(), target: "/usr/share/nginx/html".into() }], restart: "unless-stopped".into(), command: "nginx -g daemon off;".into(), ..Default::default() };
        let b = run_body(&wsl, &spec).unwrap();
        assert_eq!(b["HostConfig"]["PortBindings"]["80/tcp"][0]["HostPort"], "8080");
        assert!(b["HostConfig"]["Binds"][0].as_str().unwrap().starts_with("/mnt/c/") && b["HostConfig"]["Binds"][0].as_str().unwrap().ends_with(":/usr/share/nginx/html"));
        assert_eq!(b["Cmd"][3], "off;");
        assert_eq!(split_cmd(r#"sh -c "echo hi there" 'a b'"#), vec!["sh", "-c", "echo hi there", "a b"]);
        assert_eq!(split_cmd("  "), Vec::<String>::new());
        let tmp = std::env::temp_dir();
        let ro = RunSpec { image: "x".into(), mounts: vec![Mount { source: tmp.display().to_string(), target: "/w:ro".into() }], ..Default::default() };
        assert!(run_body(&wsl, &ro).unwrap()["HostConfig"]["Binds"][0].as_str().unwrap().ends_with(":/w:ro"));
        let missing = RunSpec { image: "x".into(), mounts: vec![Mount { source: r"Z:\no\such\dir".into(), target: "/w".into() }], ..Default::default() };
        assert!(run_body(&wsl, &missing).unwrap_err().to_string().contains("does not exist"));
        let unc = RunSpec { image: "x".into(), mounts: vec![Mount { source: r"\\srv\share".into(), target: "/w".into() }], ..Default::default() };
        assert!(run_body(&wsl, &unc).is_err());
        assert!(run_body(&wsl, &RunSpec { image: "x".into(), env: vec!["NOEQ".into()], ..Default::default() }).is_err());
    }

    #[test]
    fn cli_helpers() {
        assert_eq!(latest_static("<a href=\"docker-27.5.1.tgz\">x</a> <a href=\"docker-29.10.2.tgz\"> <a href=\"docker-rootless-extras-29.10.2.tgz\"> docker-29.9.0.tgz"), Some("29.10.2".into()));
        assert_eq!(wsl_path(std::path::Path::new(r"D:\DevSpaces\WagonR\bin\docker-cli")), "/mnt/d/DevSpaces/WagonR/bin/docker-cli");
        assert_eq!(strip_ansi("\u{1b}[32mOK\u{1b}[0m done\r\n"), "OK done\n");
        assert!(linux_dir("relative/dir").is_err());
        assert_eq!(linux_dir("/home/leo/app").unwrap(), "/home/leo/app");
        assert!(linux_dir(&std::env::temp_dir().display().to_string()).unwrap().starts_with("/mnt/"));
        assert!(!safe_arg("a;rm -rf /") && safe_arg("/mnt/c/x/compose.yaml"));
    }

    #[test]
    fn checksums_txt() {
        let h = "a".repeat(64);
        let sums = format!("{h}  *buildx-v0.39.1.linux-amd64\n{}  buildx-v0.39.1.linux-arm64\n", "b".repeat(64));
        assert_eq!(checksum_for(&sums, "buildx-v0.39.1.linux-amd64"), Some(h));
        assert_eq!(checksum_for(&sums, "buildx-v0.39.1.darwin"), None);
    }

    #[test]
    fn tar_and_listing() {
        let t = tar_single("hello.txt", b"hi there\n", 1700000000).unwrap();
        assert_eq!(t.len() % 512, 0);
        assert_eq!(tar_first_file(&t), Some(("hello.txt".to_string(), b"hi there\n".to_vec())));
        // checksum is what tar readers verify
        let sum: u32 = t[..512].iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { *b as u32 }).sum();
        assert_eq!(octal(&t[148..156]) as u32, sum);
        assert!(tar_single(&"x".repeat(120), b"", 0).is_err());
        let mut dir = tar_single("d", b"", 0).unwrap();
        dir[156] = b'5';
        assert_eq!(tar_first_file(&dir), None);
        let l = |t: &str| LogLine { err: false, text: t.into() };
        let e = parse_listing(&[l("regular file|12|1700000000|/etc/hostname"), l("directory|4096|1700000001|/etc/nginx"), l("symbolic link|9|1|/etc/mtab"), LogLine { err: true, text: "find: x: Permission denied".into() }]);
        assert_eq!(e.iter().map(|x| (x.name.as_str(), x.kind.as_str())).collect::<Vec<_>>(), vec![("nginx", "dir"), ("hostname", "file"), ("mtab", "link")]);
        assert!(need_path("etc").is_err() && need_path("/etc\nx").is_err() && need_path("/etc/nginx").is_ok());
    }

    #[test]
    fn projects_and_numbers() {
        assert!(valid_project("leo-n8n") && valid_project("a1_b") && !valid_project("Leo") && !valid_project("-x") && !valid_project(""));
        assert_eq!(mnt_to_win("/mnt/d/docker/shop"), r"D:\docker\shop");
        assert_eq!(mnt_to_win("/home/leo/app"), "/home/leo/app");
        let c = |p: &str, st: &str, status: &str, created: i64| Ctr { project: p.into(), state: st.into(), status: status.into(), created, workdir: format!("/mnt/c/x/{p}"), ..Default::default() };
        let ctrs = vec![c("shop", "running", "Up", 5), c("shop", "exited", "Exited (0)", 3), c("blog", "running", "Up (unhealthy)", 9), c("", "running", "Up", 1)];
        let reg = vec![ProjectReg { name: "notes".into(), dir: r"Z:\nope\notes".into() }, ProjectReg { name: "blog".into(), dir: r"D:\docker\blog".into() }];
        let p = projects(&reg, &ctrs);
        let s = |n: &str| p.iter().find(|x| x.name == n).unwrap().clone();
        assert_eq!(p.len(), 3);
        assert_eq!((s("shop").status.as_str(), s("shop").running, s("shop").total, s("shop").created), ("partial", 1, 2, 3));
        assert_eq!(s("shop").dir, r"C:\x\shop");
        assert_eq!((s("blog").status.as_str(), s("blog").unhealthy, s("blog").registered, s("blog").dir.as_str()), ("running", 1, true, r"D:\docker\blog"));
        assert_eq!(s("notes").status, "empty");
        let tmp = tempfile::tempdir().unwrap();
        let rootp = tmp.path();
        let r = project_create(rootp, "demo", "", "new", "services: {}\n", "FROM alpine\n").unwrap();
        assert!(rootp.join("demo").join("compose.yaml").is_file() && rootp.join("demo").join("Dockerfile").is_file());
        assert!(project_create(rootp, "demo", "", "new", "x", "").unwrap_err().to_string().contains("already has a compose file"));
        assert!(project_create(rootp, "demo", &r.dir, "existing", "", "").is_ok());
        assert!(project_create(rootp, "Bad", "", "new", "x", "").is_err());
        assert!(project_file_get(&r.dir, "../secret").is_err());
        project_file_set(&r.dir, ".env", "A=1\r\n").unwrap();
        assert_eq!(project_file_get(&r.dir, ".env").unwrap().unwrap(), "A=1\n");
        let df = parse_df(&serde_json::json!({"LayersSize": 100, "Containers": [{"SizeRw": 5}, {"SizeRw": -1}], "Volumes": [{"UsageData": {"Size": 7}}, {"UsageData": {"Size": -1}}], "BuildCache": [{"Size": 3}]}));
        assert_eq!((df.images, df.containers, df.volumes, df.build_cache), (100, 5, 7, 3));
        let vm = parse_vm("MemTotal:       1000 kB\nMemFree: 1 kB\nMemAvailable:    400 kB\ncpu  100 0 100 800 0 0 0 0 0 0\ncpu  150 0 150 850 0 0 0 0 0 0\n/dev/sdc 1000 250 750 25% /\n");
        assert_eq!((vm.mem_total, vm.mem_avail, vm.cpu, vm.disk_total, vm.disk_used), (1024000, 409600, 66.7, 1000, 250));
    }

    /// Needs a running engine: cargo test --lib docker::tests::live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live() {
        let ep = std::env::var("WAGONR_DOCKER").ok().and_then(|s| Endpoint::parse(&s)).unwrap_or_else(|| resolve("").unwrap());
        let o = overview(&ep).unwrap();
        println!("{} {} containers={} images={} volumes={} networks={}", o.engine.endpoint, o.engine.version, o.containers.len(), o.images.len(), o.volumes.len(), o.networks.len());
    }
}
