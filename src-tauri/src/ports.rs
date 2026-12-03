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
}

pub fn is_free(port: u16) -> bool {
    TcpListener::bind(("0.0.0.0", port)).is_ok() && TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Parses `netstat -ano` output and returns the PID listening on `port`.
pub fn parse_netstat(out: &str, port: u16) -> Option<u32> {
    let suffix = format!(":{port}");
    out.lines().find_map(|l| {
        let cols: Vec<&str> = l.split_whitespace().collect();
        if cols.len() >= 5 && cols[0] == "TCP" && cols[1].ends_with(&suffix) && cols[3] == "LISTENING" {
            cols[4].parse().ok()
        } else {
            None
        }
    })
}

fn quiet(cmd: &mut Command) -> &mut Command {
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

pub fn inspect(port: u16) -> PortInfo {
    if is_free(port) {
        return PortInfo { port, free: true, pid: None, process: None };
    }
    let out = quiet(Command::new("netstat").args(["-ano", "-p", "TCP"])).output().ok();
    let pid = out.and_then(|o| parse_netstat(&String::from_utf8_lossy(&o.stdout), port));
    PortInfo { port, free: false, pid, process: pid.and_then(process_name) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netstat_parse() {
        let out = "  Proto  Local Address  Foreign Address  State  PID\n  TCP    0.0.0.0:3306   0.0.0.0:0  LISTENING  4242\n  TCP    0.0.0.0:33060  0.0.0.0:0  LISTENING  7\n";
        assert_eq!(parse_netstat(out, 3306), Some(4242));
        assert_eq!(parse_netstat(out, 80), None);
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
