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
        return PortInfo { port, free: true, pid: None, process: None, path: None, reserved: None };
    }
    let out = quiet(Command::new("netstat").arg("-ano")).output().ok();
    let pid = out.and_then(|o| parse_netstat(&String::from_utf8_lossy(&o.stdout), port));
    let reserved = if pid.is_none() { excluded_range(port) } else { None };
    PortInfo { port, free: false, pid, process: pid.and_then(process_name), path: pid.and_then(process_path), reserved }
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
            path: (!path.is_empty()).then_some(path), reserved: None }
    }).collect()
}
