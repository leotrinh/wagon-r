//! Log listing and tailing.

use crate::config::Settings;
use serde::Serialize;
use std::io::{Read, Seek, SeekFrom};

#[derive(Debug, Clone, Serialize)]
pub struct LogFile {
    pub name: String,
    pub size: u64,
}

pub fn list(s: &Settings) -> Vec<LogFile> {
    let mut v: Vec<LogFile> = std::fs::read_dir(s.logs())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| LogFile { name: e.file_name().to_string_lossy().into_owned(), size: e.metadata().map(|m| m.len()).unwrap_or(0) })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// Last `lines` lines of a log (reads at most the last 256 KiB).
pub fn tail(s: &Settings, name: &str, lines: usize) -> anyhow::Result<Vec<String>> {
    anyhow::ensure!(!name.contains(['/', '\\']) && !name.contains(".."), "bad log name");
    let mut f = std::fs::File::open(s.logs().join(name))?;
    let len = f.metadata()?.len();
    let start = len.saturating_sub(256 * 1024);
    f.seek(SeekFrom::Start(start))?;
    let mut buf = vec![];
    f.read_to_end(&mut buf)?;
    let text = String::from_utf8_lossy(&buf);
    let all: Vec<&str> = text.lines().collect();
    Ok(all[all.len().saturating_sub(lines)..].iter().map(|l| l.to_string()).collect())
}

pub fn clear(s: &Settings, name: &str) -> anyhow::Result<()> {
    anyhow::ensure!(!name.contains(['/', '\\']) && !name.contains(".."), "bad log name");
    std::fs::write(s.logs().join(name), b"")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tails() {
        let t = tempfile::tempdir().unwrap();
        let s = Settings::load(t.path()).unwrap();
        std::fs::write(s.logs().join("a.log"), "1\n2\n3\n4\n").unwrap();
        assert_eq!(tail(&s, "a.log", 2).unwrap(), vec!["3", "4"]);
        assert!(tail(&s, "../x", 2).is_err());
        assert_eq!(list(&s).len(), 1);
    }
}
