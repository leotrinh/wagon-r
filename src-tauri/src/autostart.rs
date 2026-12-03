//! Launch at Windows sign-in via the per-user Run key (no admin needed).

use crate::services::quiet;
use std::process::Command;

const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "WagonR";

pub fn enabled() -> bool {
    quiet(Command::new("reg").args(["query", KEY, "/v", NAME])).output().map(|o| o.status.success()).unwrap_or(false)
}

pub fn set(on: bool) -> anyhow::Result<()> {
    let out = if on {
        let exe = std::env::current_exe()?;
        let val = format!("\"{}\" --minimized", exe.display());
        quiet(Command::new("reg").args(["add", KEY, "/v", NAME, "/t", "REG_SZ", "/d", &val, "/f"])).output()?
    } else {
        if !enabled() { return Ok(()); }
        quiet(Command::new("reg").args(["delete", KEY, "/v", NAME, "/f"])).output()?
    };
    anyhow::ensure!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr).trim());
    Ok(())
}
