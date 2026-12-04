//! Live resource use: RAM and CPU of each running service (its whole process
//! tree, e.g. Apache parent + child, php-cgi workers) and of the machine.
//! Plain Win32 calls, no extra crates.
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

#[derive(Serialize, Clone, Debug, Default)]
pub struct ProcUse {
    pub key: String,
    /// Working set in bytes, summed over the process tree.
    pub mem: u64,
    /// Percent of the whole machine (all cores = 100).
    pub cpu: f32,
    pub procs: u32,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Metrics {
    pub total: u64,
    pub avail: u64,
    pub load: u32,
    pub services: Vec<ProcUse>,
}

#[cfg(windows)]
mod win {
    #![allow(non_snake_case)]
    use std::ffi::c_void;
    pub type H = *mut c_void;
    #[repr(C)]
    pub struct PE32 { pub dwSize: u32, pub cntUsage: u32, pub pid: u32, pub heap: usize, pub module: u32, pub threads: u32, pub ppid: u32, pub prio: i32, pub flags: u32, pub exe: [u16; 260] }
    #[repr(C)] #[derive(Default)]
    pub struct PMC { pub cb: u32, pub faults: u32, pub peak_ws: usize, pub ws: usize, pub a: usize, pub b: usize, pub c: usize, pub d: usize, pub pf: usize, pub peak_pf: usize }
    #[repr(C)] #[derive(Default)]
    pub struct MSX { pub len: u32, pub load: u32, pub total: u64, pub avail: u64, pub a: u64, pub b: u64, pub c: u64, pub d: u64, pub e: u64 }
    #[repr(C)] #[derive(Default, Clone, Copy)]
    pub struct FT { pub lo: u32, pub hi: u32 }
    impl FT { pub fn v(self) -> u64 { ((self.hi as u64) << 32) | self.lo as u64 } }
    #[link(name = "kernel32")]
    extern "system" {
        pub fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> H;
        pub fn Process32FirstW(h: H, e: *mut PE32) -> i32;
        pub fn Process32NextW(h: H, e: *mut PE32) -> i32;
        pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> H;
        pub fn CloseHandle(h: H) -> i32;
        pub fn K32GetProcessMemoryInfo(h: H, c: *mut PMC, cb: u32) -> i32;
        pub fn GetProcessTimes(h: H, a: *mut FT, b: *mut FT, k: *mut FT, u: *mut FT) -> i32;
        pub fn GlobalMemoryStatusEx(m: *mut MSX) -> i32;
    }
}

/// (pid, parent pid) of every process.
#[cfg(windows)]
fn table() -> Vec<(u32, u32)> {
    use win::*;
    let mut out = vec![];
    unsafe {
        let h = CreateToolhelp32Snapshot(0x2, 0);
        if h.is_null() || h as isize == -1 { return out; }
        let mut e: PE32 = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PE32>() as u32;
        let mut ok = Process32FirstW(h, &mut e);
        while ok != 0 {
            out.push((e.pid, e.ppid));
            ok = Process32NextW(h, &mut e);
        }
        CloseHandle(h);
    }
    out
}

/// The pid and all its descendants.
pub fn tree(root: u32, table: &[(u32, u32)]) -> Vec<u32> {
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        let p = out[i];
        for &(c, pp) in table { if pp == p && c != p && c != 0 && !out.contains(&c) { out.push(c); } }
        i += 1;
    }
    out
}

/// (working set bytes, cpu time in 100ns units)
#[cfg(windows)]
fn usage(pid: u32) -> Option<(u64, u64)> {
    use win::*;
    unsafe {
        let h = OpenProcess(0x1000 | 0x0010, 0, pid);
        let h = if h.is_null() { OpenProcess(0x1000, 0, pid) } else { h };
        if h.is_null() { return None; }
        let mut m = PMC { cb: std::mem::size_of::<PMC>() as u32, ..Default::default() };
        let mem = if K32GetProcessMemoryInfo(h, &mut m, m.cb) != 0 { m.ws as u64 } else { 0 };
        let (mut a, mut b, mut k, mut u) = (FT::default(), FT::default(), FT::default(), FT::default());
        let cpu = if GetProcessTimes(h, &mut a, &mut b, &mut k, &mut u) != 0 { k.v() + u.v() } else { 0 };
        CloseHandle(h);
        Some((mem, cpu))
    }
}

fn last() -> &'static Mutex<HashMap<String, (Instant, u64)>> {
    static L: OnceLock<Mutex<HashMap<String, (Instant, u64)>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Sample the given services (key, root pid).
#[cfg(windows)]
pub fn sample(roots: &[(String, Vec<u32>)]) -> Metrics {
    use win::*;
    let mut m = MSX { len: std::mem::size_of::<MSX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m); }
    let t = table();
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) as f64;
    let mut prev = last().lock().unwrap();
    let now = Instant::now();
    let services = roots.iter().map(|(key, rs)| {
        let mut pids: Vec<u32> = vec![];
        for r in rs { for p in tree(*r, &t) { if !pids.contains(&p) { pids.push(p); } } }
        let (mut mem, mut cpu, mut n) = (0u64, 0u64, 0u32);
        for p in pids { if let Some((a, b)) = usage(p) { mem += a; cpu += b; n += 1; } }
        let pct = match prev.get(key) {
            Some((at, c)) if cpu >= *c => {
                let secs = now.duration_since(*at).as_secs_f64();
                if secs > 0.05 { (((cpu - c) as f64 / 1e7) / secs / cores * 100.0).min(100.0) as f32 } else { 0.0 }
            }
            _ => 0.0,
        };
        prev.insert(key.clone(), (now, cpu));
        ProcUse { key: key.clone(), mem, cpu: pct, procs: n }
    }).collect();
    Metrics { total: m.total, avail: m.avail, load: m.load, services }
}

#[cfg(not(windows))]
pub fn sample(_roots: &[(String, Vec<u32>)]) -> Metrics { Metrics::default() }

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[test]
    fn samples_self() {
        let m = sample(&[("me".into(), vec![std::process::id()])]);
        assert!(m.total > 0 && m.avail > 0 && m.avail <= m.total);
        assert!(m.services[0].procs >= 1); // other tests may have children running
        assert!(m.services[0].mem > 1_000_000, "{:?}", m.services[0]);
    }
    #[test]
    fn walks_tree() {
        let t = [(1, 0), (2, 1), (3, 2), (4, 9)];
        assert_eq!(tree(1, &t), vec![1, 2, 3]);
    }
}
