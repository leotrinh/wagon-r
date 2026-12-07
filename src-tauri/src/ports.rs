//! Port availability and owner lookup.

use serde::Serialize;
use std::net::TcpListener;
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
pub struct PortInfo {
    pub port: u16,
    pub free: bool,
    pub pid: Option<u32>,
    pub process: Option<String>,
    /// Full path of the owner's exe, when Windows lets us read it.
    pub path: Option<String>,
    /// Windows reserved this port (excluded range, e.g. by Hyper-V / WSL / Docker): no process owns it.
    pub reserved: Option<(u16, u16)>,
    /// Only filled by `inspect_deep`: when the owner is PID 4 (http.sys), who registered the URL.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub http: Vec<HttpOwner>,
}

/// One http.sys registration that listens on the port (a request queue).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct HttpOwner {
    /// Named queue (e.g. an IIS app pool "DefaultAppPool"); None when unnamed.
    pub queue: Option<String>,
    pub urls: Vec<String>,
    pub pids: Vec<u32>,
    /// Image path of the attached process, when netsh knows it.
    pub image: Option<String>,
    pub services: Vec<SysService>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct SysService {
    pub name: String,
    pub display: Option<String>,
    pub state: Option<String>,
    pub start_mode: Option<String>,
}

/// Port a registered http.sys URL listens on (`HTTP://+:80/x/`, `https://*:443/`, `http://host/` = 80).
pub fn url_port(url: &str) -> Option<u16> {
    let l = url.to_ascii_lowercase();
    let (rest, def) = if let Some(r) = l.strip_prefix("https://") { (r, 443) } else if let Some(r) = l.strip_prefix("http://") { (r, 80) } else { return None };
    let host = rest.split('/').next()?;
    let host = host.rsplit(']').next().unwrap_or(host); // [::1]:8080
    match host.rsplit_once(':') {
        Some((_, p)) if !p.is_empty() => p.parse().ok(),
        _ => Some(def),
    }
}

/// Parses `netsh http show servicestate view=requestq verbose=no` and keeps the queues with a URL on `port`.
pub fn parse_http_state(out: &str, port: u16) -> Vec<HttpOwner> {
    let mut all: Vec<HttpOwner> = vec![];
    for line in out.lines() {
        let t = line.trim();
        if t.is_empty() { continue; }
        let top = !line.starts_with(' ') && !line.starts_with('\t');
        // A queue block starts with a non-indented "<label>: <name>" line.
        if top && t.contains(':') && !t.starts_with('-') && !t.ends_with(':') {
            let name = t.split_once(':').map(|(_, v)| v.trim().to_string()).unwrap_or_default();
            let unnamed = name.is_empty() || name.to_ascii_lowercase().contains("unnamed") || name.ends_with('.');
            all.push(HttpOwner { queue: (!unnamed).then_some(name), ..Default::default() });
            continue;
        }
        let Some(cur) = all.last_mut() else { continue };
        if url_port(t).is_some() {
            cur.urls.push(t.to_string());
        } else if let Some((label, val)) = t.split_once(':') {
            let label = label.trim().to_ascii_lowercase();
            let val = val.trim();
            if label == "id" {
                // "ID: 19960, image: C:\path.exe"
                let (id, img) = val.split_once(',').unwrap_or((val, ""));
                if let Ok(pid) = id.trim().parse() { cur.pids.push(pid); }
                let img = img.split_once(':').map(|(_, v)| v.trim()).unwrap_or("");
                if !img.is_empty() && img != "<?>" { cur.image = Some(img.to_string()); }
            } else if label == "services" {
                for s in val.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if !cur.services.iter().any(|x| x.name.eq_ignore_ascii_case(s)) {
                        cur.services.push(SysService { name: s.to_string(), ..Default::default() });
                    }
                }
            }
        } else if let Ok(pid) = t.parse::<u32>() {
            cur.pids.push(pid); // older layout: "Process IDs:" followed by bare numbers
        }
    }
    all.retain(|q| q.urls.iter().any(|u| url_port(u) == Some(port)));
    all
}

/// Service names are passed to `sc`/`net`, so only accept plain identifiers.
pub fn valid_service_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 80 && n.chars().all(|c| c.is_ascii_alphanumeric() || "_-.$".contains(c))
}

/// Services that commonly hold port 80/443 through http.sys when netsh names nobody.
const HTTP_SUSPECTS: &[&str] = &["W3SVC", "WAS", "WMSVC", "MsDepSvc", "SQLServerReportingServices", "ReportServer", "PBIRS", "PeerDistSvc"];

/// Fills display name, state and start mode; drops services that do not exist.
fn describe_services(names: &[String]) -> Vec<SysService> {
    let names: Vec<&String> = names.iter().filter(|n| valid_service_name(n)).collect();
    if names.is_empty() { return vec![]; }
    let list = names.iter().map(|n| format!("'{n}'")).collect::<Vec<_>>().join(",");
    let ps = format!("Get-CimInstance Win32_Service | Where-Object {{ @({list}) -contains $_.Name }} | ForEach-Object {{ \"$($_.Name)`t$($_.DisplayName)`t$($_.State)`t$($_.StartMode)\" }}");
    let Ok(o) = quiet(&mut Command::new("powershell")).args(["-NoProfile", "-NonInteractive", "-Command", &ps]).output() else { return vec![] };
    String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| {
        let f: Vec<&str> = l.split('\t').map(str::trim).collect();
        (f.len() == 4 && !f[0].is_empty()).then(|| SysService {
            name: f[0].into(), display: Some(f[1].into()), state: Some(f[2].into()), start_mode: Some(f[3].into()),
        })
    }).collect()
}

/// Who is behind a port held by PID 4 (http.sys): queues, processes and the Windows services.
pub fn http_owners(port: u16) -> Vec<HttpOwner> {
    let out = quiet(&mut Command::new("netsh")).args(["http", "show", "servicestate", "view=requestq", "verbose=no"]).output();
    let mut owners = out.map(|o| parse_http_state(&String::from_utf8_lossy(&o.stdout), port)).unwrap_or_default();
    // Services that run in the attached processes (netsh does not always list them).
    let pids: Vec<String> = owners.iter().flat_map(|o| o.pids.iter().map(|p| p.to_string())).collect();
    let mut by_pid = std::collections::HashMap::<u32, Vec<String>>::new();
    if !pids.is_empty() {
        let ps = format!("Get-CimInstance Win32_Service | Where-Object {{ @({}) -contains $_.ProcessId }} | ForEach-Object {{ \"$($_.ProcessId)`t$($_.Name)\" }}", pids.join(","));
        if let Ok(o) = quiet(&mut Command::new("powershell")).args(["-NoProfile", "-NonInteractive", "-Command", &ps]).output() {
            for l in String::from_utf8_lossy(&o.stdout).lines() {
                if let Some((p, n)) = l.trim().split_once('\t') { if let Ok(p) = p.parse() { by_pid.entry(p).or_default().push(n.trim().to_string()); } }
            }
        }
    }
    for o in owners.iter_mut() {
        let mut names: Vec<String> = o.services.iter().map(|s| s.name.clone()).collect();
        for p in &o.pids { for n in by_pid.get(p).into_iter().flatten() { if !names.iter().any(|x| x.eq_ignore_ascii_case(n)) { names.push(n.clone()); } } }
        // IIS app pools register a named queue with no process while idle: W3SVC/WAS own it.
        if names.is_empty() && o.queue.is_some() { names.extend(["W3SVC".to_string(), "WAS".to_string()]); }
        let described = describe_services(&names);
        o.services = if described.is_empty() { names.into_iter().map(|name| SysService { name, ..Default::default() }).collect() } else { described };
    }
    if owners.is_empty() {
        // Nothing registered visibly (kernel-mode or no rights): report running suspects.
        let running: Vec<SysService> = describe_services(&HTTP_SUSPECTS.iter().map(|s| s.to_string()).collect::<Vec<_>>())
            .into_iter().filter(|s| s.state.as_deref() == Some("Running")).collect();
        if !running.is_empty() { owners.push(HttpOwner { services: running, ..Default::default() }); }
    }
    owners
}

/// `inspect` plus, for PID 4 / System, the http.sys registrations and services behind it.
pub fn inspect_deep(port: u16) -> PortInfo {
    let mut info = inspect(port);
    if info.pid == Some(4) {
        info.process = Some("System".into());
        info.http = http_owners(port);
    }
    info
}

/// Stops a Windows service (with its dependents) and optionally sets it to Manual start. Asks for admin.
pub fn stop_service(name: &str, manual: bool) -> anyhow::Result<()> {
    anyhow::ensure!(valid_service_name(name), "invalid service name");
    let cmd = if manual { format!("net stop {name} /y & sc config {name} start= demand") } else { format!("net stop {name} /y") };
    let st = quiet(&mut Command::new("powershell")).args(["-NoProfile", "-Command",
        &format!("Start-Process cmd -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList '/c {cmd}'")]).status()?;
    anyhow::ensure!(st.success(), "cancelled or not allowed");
    Ok(())
}

pub fn is_free(port: u16) -> bool {
    TcpListener::bind(("0.0.0.0", port)).is_ok() && TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Parses `netstat -ano` output and returns the PID listening on `port`.
pub fn parse_netstat(out: &str, port: u16) -> Option<u32> {
    let suffix = format!(":{port}");
    out.lines().find_map(|l| {
        let cols: Vec<&str> = l.split_whitespace().collect();
        if cols.len() >= 5 && (cols[0] == "TCP" || cols[0] == "TCPv6") && cols[1].ends_with(&suffix) && cols[3] == "LISTENING" {
            cols[4].parse().ok()
        } else {
            None
        }
    })
}

pub fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd
}

pub fn process_name(pid: u32) -> Option<String> {
    let out = quiet(Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])).output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout);
    let first = s.lines().next()?.split(',').next()?.trim_matches('"').to_string();
    if first.is_empty() || first.starts_with("INFO") { None } else { Some(first) }
}

pub fn process_path(pid: u32) -> Option<String> {
    let out = quiet(&mut Command::new("powershell"))
        .args(["-NoProfile", "-NonInteractive", "-Command", &format!("(Get-Process -Id {pid} -ErrorAction SilentlyContinue).Path")])
        .output().ok()?;
    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!p.is_empty()).then_some(p)
}

/// Parses `netsh int ipvX show excludedportrange` output into (start, end) ranges.
pub fn parse_excluded(out: &str) -> Vec<(u16, u16)> {
    out.lines().filter_map(|l| {
        let mut it = l.split_whitespace();
        let a = it.next()?.parse().ok()?;
        let b = it.next()?.parse().ok()?;
        Some((a, b))
    }).collect()
}

pub fn excluded_range(port: u16) -> Option<(u16, u16)> {
    ["ipv4", "ipv6"].iter().find_map(|v| {
        let out = quiet(&mut Command::new("netsh")).args(["int", v, "show", "excludedportrange", "protocol=tcp"]).output().ok()?;
        parse_excluded(&String::from_utf8_lossy(&out.stdout)).into_iter().find(|(a, b)| (*a..=*b).contains(&port))
    })
}

pub fn inspect(port: u16) -> PortInfo {
    if is_free(port) {
        return PortInfo { port, free: true, pid: None, process: None, path: None, reserved: None, http: vec![] };
    }
    let out = quiet(Command::new("netstat").arg("-ano")).output().ok();
    let pid = out.and_then(|o| parse_netstat(&String::from_utf8_lossy(&o.stdout), port));
    let reserved = if pid.is_none() { excluded_range(port) } else { None };
    PortInfo { port, free: false, pid, process: pid.and_then(process_name), path: pid.and_then(process_path), reserved, http: vec![] }
}

/// Ends a process (and its children). PID 0/4 are Windows itself.
pub fn kill(pid: u32) -> anyhow::Result<()> {
    anyhow::ensure!(pid > 4 && pid != std::process::id(), "this process cannot be ended");
    let out = quiet(&mut Command::new("taskkill")).args(["/PID", &pid.to_string(), "/T", "/F"]).output()?;
    anyhow::ensure!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr).trim().to_string() + &String::from_utf8_lossy(&out.stdout).trim().to_string());
    Ok(())
}

/// Frees Windows' reserved ranges by restarting the WinNAT service (asks for admin).
pub fn reset_reserved() -> anyhow::Result<()> {
    let st = quiet(&mut Command::new("powershell")).args(["-NoProfile", "-Command",
        "Start-Process cmd -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList '/c net stop winnat & net start winnat'"]).status()?;
    anyhow::ensure!(st.success(), "cancelled or not allowed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netstat_parse() {
        let out = "  Proto  Local Address  Foreign Address  State  PID\n  TCP    0.0.0.0:3306   0.0.0.0:0  LISTENING  4242\n  TCP    0.0.0.0:33060  0.0.0.0:0  LISTENING  7\n";
        assert_eq!(parse_netstat(out, 3306), Some(4242));
        assert_eq!(parse_netstat(out, 80), None);
        assert_eq!(parse_netstat("  TCP    [::]:3306   [::]:0  LISTENING  99
", 3306), Some(99));
        assert_eq!(parse_netstat("  TCPv6  [::]:8080   [::]:0  LISTENING  98
", 8080), Some(98));
        let r = parse_excluded("Start Port    End Port
----------    --------
      3303        3402
     50000       50059     *
");
        assert_eq!(r, vec![(3303, 3402), (50000, 50059)]);
    }

    #[test]
    fn url_ports() {
        assert_eq!(url_port("HTTP://+:80/Temporary_Listen_Addresses/"), Some(80));
        assert_eq!(url_port("http://*:5357/abc/"), Some(5357));
        assert_eq!(url_port("HTTP://LOCALHOST:50128/"), Some(50128));
        assert_eq!(url_port("https://+:443/"), Some(443));
        assert_eq!(url_port("http://www.site.local/"), Some(80));
        assert_eq!(url_port("http://[::1]:8080/"), Some(8080));
        assert_eq!(url_port("Registered URLs:"), None);
    }

    #[test]
    fn http_state_parse() {
        let out = "Snapshot of HTTP service state (Request Queue View): \n----------------------------------------------------- \n\nRequest queue name: Request queue is unnamed.\n    Version: 2.0\n    State: Active\n    Processes:\n        ID: 19960, image: <?>\n        Services: FDResPub\n        Tagged Service: FDResPub\n    URL groups:\n    URL group ID: FE00000A20000001\n        State: Active\n        Request queue name: Request queue is unnamed.\n            Number of registered URLs: 1\n            Registered URLs:\n                HTTP://*:5357/41343B6D/\n        Server session ID: FF00000A10000001\nRequest queue name: DefaultAppPool\n    Version: 2.0\n    Number of active processes attached: 0\n    Processes:\n    URL groups:\n    URL group ID: FE00000820000001\n            Registered URLs:\n                HTTP://*:80/\nRequest queue name: Request queue is unnamed.\n    Processes:\n        ID: 43080, image: C:\\Apps\\LSB.exe\n    URL groups:\n            Registered URLs:\n                HTTP://LOCALHOST:50128/\n";
        let a = parse_http_state(out, 5357);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].pids, vec![19960]);
        assert_eq!(a[0].image, None);
        assert_eq!(a[0].queue, None);
        assert_eq!(a[0].services.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["FDResPub"]);
        let b = parse_http_state(out, 80);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].queue.as_deref(), Some("DefaultAppPool"));
        assert!(b[0].pids.is_empty());
        let c = parse_http_state(out, 50128);
        assert_eq!(c[0].image.as_deref(), Some("C:\\Apps\\LSB.exe"));
        assert!(parse_http_state(out, 3306).is_empty());
        // older layout with bare pid lines
        let old = "Request queue name: Request queue is unnamed.\n    Process IDs:\n        4508\n    Registered URLs:\n        HTTP://+:80/WSMAN/\n";
        assert_eq!(parse_http_state(old, 80)[0].pids, vec![4508]);
    }

    /// Live: needs a port held by http.sys on this machine (WSD 5357 is common). cargo test -- --ignored live_http_sys --nocapture
    #[test]
    #[ignore]
    fn live_http_sys() {
        let port = std::env::var("WR_HTTP_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(5357);
        let i = inspect_deep(port);
        println!("{i:#?}");
        if i.pid == Some(4) { assert!(!i.http.is_empty()); }
    }

    #[test]
    fn service_names() {
        assert!(valid_service_name("W3SVC"));
        assert!(valid_service_name("MSSQL$SQLEXPRESS"));
        assert!(!valid_service_name("W3SVC & calc"));
        assert!(!valid_service_name("a'b"));
        assert!(!valid_service_name(""));
    }

    #[test]
    fn detects_busy_port() {
        let l = TcpListener::bind("0.0.0.0:0").unwrap();
        let p = l.local_addr().unwrap().port();
        let info = inspect(p);
        assert!(!info.free);
        assert_eq!(info.pid, Some(std::process::id()));
        drop(l);
        assert!(is_free(p));
    }
}

/// All listening TCP ports with owner name + path (one netstat, one tasklist, one PowerShell call).
pub fn listeners() -> Vec<PortInfo> {
    let Ok(out) = quiet(Command::new("netstat").arg("-ano")).output() else { return vec![] };
    let mut seen = std::collections::BTreeMap::<u16, u32>::new();
    for l in String::from_utf8_lossy(&out.stdout).lines() {
        let c: Vec<&str> = l.split_whitespace().collect();
        if c.len() >= 5 && c[0].starts_with("TCP") && c[3] == "LISTENING" {
            if let (Some(p), Ok(pid)) = (c[1].rsplit(':').next().and_then(|p| p.parse::<u16>().ok()), c[4].parse::<u32>()) {
                seen.entry(p).or_insert(pid);
            }
        }
    }
    let pids: std::collections::BTreeSet<u32> = seen.values().copied().collect();
    let mut info = std::collections::HashMap::<u32, (String, String)>::new();
    let list = pids.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(",");
    if !list.is_empty() {
        let ps = format!("Get-Process -Id {list} -ErrorAction SilentlyContinue | ForEach-Object {{ \"$($_.Id)`t$($_.ProcessName)`t$($_.Path)\" }}");
        if let Ok(o) = quiet(&mut Command::new("powershell")).args(["-NoProfile", "-NonInteractive", "-Command", &ps]).output() {
            for l in String::from_utf8_lossy(&o.stdout).lines() {
                let f: Vec<&str> = l.split('\t').collect();
                if f.len() == 3 { if let Ok(id) = f[0].trim().parse() { info.insert(id, (format!("{}.exe", f[1].trim()), f[2].trim().to_string())); } }
            }
        }
    }
    seen.into_iter().map(|(port, pid)| {
        let (name, path) = info.get(&pid).cloned().unwrap_or_default();
        PortInfo { port, free: false, pid: Some(pid),
            process: if pid == 4 { Some("System".into()) } else if name.is_empty() { None } else { Some(name) },
            path: (!path.is_empty()).then_some(path), reserved: None, http: vec![] }
    }).collect()
}
