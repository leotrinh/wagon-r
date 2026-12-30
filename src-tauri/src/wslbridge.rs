//! One long-lived `wsl.exe` per distro for the Docker engine's requests.
//!
//! Why: the Docker pages poll every few seconds, and opening a `wsl.exe` per request
//! made WSL leave orphan `wslhost.exe` processes behind (each holds VMBus channels)
//! until WSL refused new sessions (`Wsl/Service/WSAENOBUFS`) and localhost ports to
//! containers dropped. Now a small Python relay runs in the distro and carries every
//! request over one stdin/stdout pair, each frame tagged with an id:
//!
//! - to the relay:   `H <id> <len>\n<http request>` · `S <id> <len>\n<sh script>` · `X <id> 0\n` (close)
//! - from the relay: `D <id> <len>\n<bytes>` (engine data) · `E <id> 0\n` (engine closed the connection)
//!   · `F <id> <len>\n<error>` · `Q <id> <len>\n<exit code>\n<output>` · `R 0 0\n` (ready)
//!
//! A request that times out while the relay sent nothing at all since it began kills the
//! session (hung); the next request opens a fresh one.
//!
//! Idle sessions: WSL shuts a distro down shortly after its LAST session ends
//! (`instanceIdleTimeout`, 15 s by default), and running containers do not keep it awake.
//! So a session idle for [`IDLE`] is closed only when the engine has no running container
//! (or does not answer); while containers run, the relay stays open as long as Wagon R does.

use crate::docker::{parse_response, Resp, MAX_BODY};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(45);

const RELAY: &str = r#"
import socket,sys,threading,subprocess,os
I=sys.stdin.buffer;O=sys.stdout.buffer;L=threading.Lock();S={}
def w(t,i,b=b''):
    with L:
        O.write(t+b' %d %d\n'%(i,len(b))+b);O.flush()
def http(i,d):
    s=socket.socket(socket.AF_UNIX)
    S[i]=s
    try:
        s.connect('/var/run/docker.sock');s.sendall(d)
        while True:
            b=s.recv(65536)
            if not b:break
            w(b'D',i,b)
        w(b'E',i)
    except Exception as e:
        w(b'F',i,(type(e).__name__+': '+str(e)).encode())
    finally:
        S.pop(i,None)
        try:s.close()
        except Exception:pass
def sh(i,d):
    try:
        p=subprocess.run(['sh','-c',d.decode()],stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=120)
        w(b'Q',i,b'%d\n'%p.returncode+p.stdout)
    except Exception as e:
        w(b'F',i,(type(e).__name__+': '+str(e)).encode())
w(b'R',0)
while True:
    h=I.readline()
    if not h:break
    try:
        t,i,n=h.split();i=int(i);n=int(n)
    except ValueError:
        continue
    d=I.read(n) if n else b''
    if t==b'H':threading.Thread(target=http,args=(i,d),daemon=True).start()
    elif t==b'S':threading.Thread(target=sh,args=(i,d),daemon=True).start()
    elif t==b'X':
        s=S.get(i)
        if s:
            try:s.shutdown(socket.SHUT_RDWR)
            except Exception:pass
os._exit(0)
"#;

pub fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity((data.len() + 2) / 3 * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= c.len() { o.push(T[(n >> (18 - 6 * k)) as usize & 63] as char) } else { o.push('=') }
        }
    }
    o
}

enum Frame { Data(Vec<u8>), End, Fail(String), Sh(i32, String) }

struct Session {
    child: Mutex<Child>,
    stdin: Mutex<Option<ChildStdin>>,
    waiters: Mutex<HashMap<u64, Sender<Frame>>>,
    next: AtomicU64,
    dead: AtomicBool,
    last_rx: Mutex<Instant>,
    last_use: Mutex<Instant>,
    stderr: Mutex<String>,
}

impl Session {
    fn kill(&self) {
        self.dead.store(true, SeqCst);
        self.stdin.lock().unwrap().take();
        if let Ok(mut c) = self.child.lock() { let _ = c.kill(); let _ = c.wait(); }
        self.waiters.lock().unwrap().clear();
    }
    fn send(&self, t: &str, id: u64, body: &[u8]) -> bool {
        let mut g = self.stdin.lock().unwrap();
        let Some(w) = g.as_mut() else { return false };
        w.write_all(format!("{t} {id} {}\n", body.len()).as_bytes()).and_then(|_| w.write_all(body)).and_then(|_| w.flush()).is_ok()
    }
}

fn pool() -> &'static Mutex<HashMap<String, Arc<Session>>> {
    static P: OnceLock<Mutex<HashMap<String, Arc<Session>>>> = OnceLock::new();
    P.get_or_init(|| {
        std::thread::spawn(|| loop {
            std::thread::sleep(Duration::from_secs(5));
            reap();
        });
        Mutex::new(HashMap::new())
    })
}

const RUNNING: &[u8] = b"GET /containers/json?filters=%7B%22status%22%3A%5B%22running%22%5D%7D HTTP/1.1\r\nHost: docker\r\nConnection: close\r\n\r\n";

/// The engine in this distro answers and has at least one running container.
fn has_running(distro: &str) -> bool {
    #[cfg(test)]
    if tests::IGNORE_RUNNING.load(SeqCst) { return false; }
    match http(distro, RUNNING, Duration::from_secs(8)) {
        Ok(r) if r.status == 200 => { let b = String::from_utf8_lossy(&r.body); let b = b.trim(); !b.is_empty() && b != "[]" }
        _ => false,
    }
}

/// Forgets dead sessions; closes idle ones unless their containers need the distro awake.
fn reap() {
    let idle: Vec<(String, Arc<Session>)> = {
        let mut m = pool().lock().unwrap();
        m.retain(|_, s| !s.dead.load(SeqCst));
        m.iter()
            .filter(|(_, s)| s.last_use.lock().unwrap().elapsed() > IDLE && s.waiters.lock().unwrap().is_empty())
            .map(|(d, s)| (d.clone(), s.clone()))
            .collect()
    };
    for (d, s) in idle {
        if has_running(&d) { continue; } // also counts as use: checked again after IDLE
        let mut m = pool().lock().unwrap();
        if m.get(&d).map(|x| Arc::ptr_eq(x, &s)).unwrap_or(false) && s.waiters.lock().unwrap().is_empty() {
            m.remove(&d);
            s.kill();
        }
    }
}

/// How many relay sessions are open (tests and diagnostics).
pub fn open_sessions() -> usize { pool().lock().unwrap().values().filter(|s| !s.dead.load(SeqCst)).count() }

/// A relay for this distro is open right now (so the distro is running).
pub fn alive(distro: &str) -> bool { pool().lock().unwrap().get(distro).map(|s| !s.dead.load(SeqCst)).unwrap_or(false) }

/// Closes the relay of a distro (the next request opens a new one).
pub fn close(distro: &str) {
    if let Some(s) = pool().lock().unwrap().remove(distro) { s.kill(); }
}

fn spawn(distro: &str) -> anyhow::Result<Arc<Session>> {
    let boot = format!("import base64;exec(base64.b64decode('{}'))", b64(RELAY.as_bytes()));
    let mut c = Command::new("wsl.exe");
    c.args(["-d", distro, "-u", "root", "-e", "python3", "-u", "-c", &boot])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = c.spawn().map_err(|e| anyhow::anyhow!("wsl.exe: {e}"))?;
    let (stdin, stdout, mut stderr) = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let now = Instant::now();
    let s = Arc::new(Session {
        child: Mutex::new(child), stdin: Mutex::new(Some(stdin)), waiters: Mutex::new(HashMap::new()),
        next: AtomicU64::new(1), dead: AtomicBool::new(false), last_rx: Mutex::new(now), last_use: Mutex::new(now),
        stderr: Mutex::new(String::new()),
    });
    let r = s.clone();
    std::thread::spawn(move || reader(r, stdout));
    let e = s.clone();
    std::thread::spawn(move || {
        let mut b = [0u8; 4096];
        while let Ok(n) = stderr.read(&mut b) {
            if n == 0 { break; }
            let t: String = String::from_utf8_lossy(&b[..n]).chars().filter(|c| *c != '\0').collect();
            let mut g = e.stderr.lock().unwrap();
            g.push_str(&t);
            if g.len() > 4000 { let cut = g.len() - 4000; let cut = (cut..g.len()).find(|i| g.is_char_boundary(*i)).unwrap_or(0); g.drain(..cut); }
        }
    });
    Ok(s)
}

fn reader(s: Arc<Session>, out: impl Read) {
    let mut r = BufReader::with_capacity(1 << 16, out);
    let mut line = Vec::new();
    loop {
        line.clear();
        match r.read_until(b'\n', &mut line) { Ok(0) | Err(_) => break, _ => {} }
        let h = String::from_utf8_lossy(&line).to_string();
        let mut p = h.split_whitespace();
        let (Some(t), Some(id), Some(n)) = (p.next(), p.next().and_then(|x| x.parse::<u64>().ok()), p.next().and_then(|x| x.parse::<usize>().ok())) else { continue };
        if n > MAX_BODY + (1 << 20) { break; } // not our framing any more
        let mut b = vec![0u8; n];
        if r.read_exact(&mut b).is_err() { break; }
        *s.last_rx.lock().unwrap() = Instant::now();
        let f = match t {
            "D" => Frame::Data(b),
            "E" => Frame::End,
            "F" => Frame::Fail(String::from_utf8_lossy(&b).to_string()),
            "Q" => {
                let t = String::from_utf8_lossy(&b).to_string();
                let (code, out) = t.split_once('\n').unwrap_or((t.as_str(), ""));
                Frame::Sh(code.trim().parse().unwrap_or(-1), out.to_string())
            }
            _ => continue,
        };
        let tx = s.waiters.lock().unwrap().get(&id).cloned();
        if let Some(tx) = tx { let _ = tx.send(f); }
    }
    s.dead.store(true, SeqCst);
    s.waiters.lock().unwrap().clear();
}

fn session(distro: &str) -> anyhow::Result<Arc<Session>> {
    let mut m = pool().lock().unwrap();
    if let Some(s) = m.get(distro) {
        if !s.dead.load(SeqCst) { *s.last_use.lock().unwrap() = Instant::now(); return Ok(s.clone()); }
        // A dead relay: make sure its wsl.exe is gone before opening a new one.
        s.kill();
    }
    let s = spawn(distro)?;
    m.insert(distro.to_string(), s.clone());
    Ok(s)
}

fn begin(distro: &str, t: &str, body: &[u8]) -> anyhow::Result<(Arc<Session>, u64, Receiver<Frame>)> {
    for _ in 0..2 {
        let s = session(distro)?;
        let id = s.next.fetch_add(1, SeqCst);
        let (tx, rx) = mpsc::channel();
        s.waiters.lock().unwrap().insert(id, tx);
        if s.send(t, id, body) { return Ok((s, id, rx)); }
        s.kill(); // the relay is gone: open a fresh one once
    }
    anyhow::bail!("could not open a WSL session to {distro}")
}

fn died(s: &Session, distro: &str) -> anyhow::Error {
    let err = s.stderr.lock().unwrap().clone();
    if err.contains("python3") && (err.contains("not found") || err.contains("No such file")) { return anyhow::anyhow!("python3 is missing in {distro}"); }
    let tail: String = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").chars().take(200).collect();
    anyhow::anyhow!("the WSL session to {distro} ended{}", if tail.is_empty() { String::new() } else { format!(" ({})", tail.trim()) })
}

fn fail(distro: &str, e: &str) -> anyhow::Error {
    if e.contains("FileNotFoundError") || e.contains("ConnectionRefused") { return anyhow::anyhow!("dockerd is not running in {distro}"); }
    anyhow::anyhow!("{}", e.chars().take(300).collect::<String>())
}

/// Hung relay: the request timed out and nothing at all came back since it began.
fn on_timeout(s: &Session, since: Instant) {
    if *s.last_rx.lock().unwrap() < since { s.kill(); }
}

/// One HTTP request to the distro's /var/run/docker.sock, answered as soon as it is complete.
pub fn http(distro: &str, req: &[u8], timeout: Duration) -> anyhow::Result<Resp> {
    let start = Instant::now();
    let (s, id, rx) = begin(distro, "H", req)?;
    let deadline = start + timeout;
    let mut buf = Vec::new();
    let res = loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Frame::Data(b)) => {
                buf.extend_from_slice(&b);
                if buf.len() > MAX_BODY + 65536 { break Err(anyhow::anyhow!("response too large")); }
                match parse_response(&buf, false) { Ok(Some(r)) => break Ok(r), Ok(None) => {} Err(e) => break Err(e) }
            }
            Ok(Frame::End) => break parse_response(&buf, true).and_then(|r| r.ok_or_else(|| anyhow::anyhow!("empty answer"))),
            Ok(Frame::Fail(e)) => break Err(fail(distro, &e)),
            Ok(Frame::Sh(..)) => break Err(anyhow::anyhow!("unexpected answer from the WSL relay")),
            Err(RecvTimeoutError::Timeout) => { on_timeout(&s, start); break Err(anyhow::anyhow!("the engine did not answer within {}s", timeout.as_secs())); }
            Err(RecvTimeoutError::Disconnected) => break Err(died(&s, distro)),
        }
    };
    s.waiters.lock().unwrap().remove(&id);
    if !s.dead.load(SeqCst) { s.send("X", id, b""); } // close the engine connection if it is still open
    res
}

/// Runs a short `sh -c` script in the distro through the relay (stdout + stderr).
pub fn sh(distro: &str, script: &str, secs: u64) -> anyhow::Result<String> {
    let start = Instant::now();
    let (s, id, rx) = begin(distro, "S", script.as_bytes())?;
    let r = rx.recv_timeout(Duration::from_secs(secs));
    s.waiters.lock().unwrap().remove(&id);
    match r {
        Ok(Frame::Sh(0, out)) => Ok(out),
        Ok(Frame::Sh(_, out)) => anyhow::bail!("{}", out.trim()),
        Ok(Frame::Fail(e)) => Err(fail(distro, &e)),
        Ok(_) => anyhow::bail!("unexpected answer from the WSL relay"),
        Err(RecvTimeoutError::Timeout) => { on_timeout(&s, start); anyhow::bail!("WSL did not answer within {secs}s") }
        Err(RecvTimeoutError::Disconnected) => Err(died(&s, distro)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// live_idle: pretend the engine has no running container, to exercise the idle close.
    pub(super) static IGNORE_RUNNING: AtomicBool = AtomicBool::new(false);

    #[test]
    fn python3_missing_is_named() {
        let s = Session {
            child: Mutex::new(Command::new("cmd").args(["/c", "exit"]).stdout(Stdio::null()).spawn().unwrap()),
            stdin: Mutex::new(None), waiters: Mutex::new(HashMap::new()), next: AtomicU64::new(1), dead: AtomicBool::new(true),
            last_rx: Mutex::new(Instant::now()), last_use: Mutex::new(Instant::now()),
            stderr: Mutex::new("<3>WSL (394 - Relay) ERROR: CreateProcessCommon:881: execvpe(python3) failed: No such file or directory".into()),
        };
        assert_eq!(died(&s, "Debian").to_string(), "python3 is missing in Debian");
        assert_eq!(fail("U", "FileNotFoundError: [Errno 2] No such file or directory").to_string(), "dockerd is not running in U");
    }

    #[test]
    fn base64_matches_rfc4648() {
        assert_eq!(b64(b""), "");
        assert_eq!(b64(b"M"), "TQ==");
        assert_eq!(b64(b"Ma"), "TWE=");
        assert_eq!(b64(b"Man"), "TWFu");
        assert_eq!(b64(b"foobar"), "Zm9vYmFy");
        assert_eq!(b64(&[0xfb, 0xff]), "+/8=");
    }

    fn count(name: &str) -> usize {
        let o = Command::new("tasklist").args(["/FI", &format!("IMAGENAME eq {name}"), "/NH", "/FO", "CSV"]).output().unwrap();
        String::from_utf8_lossy(&o.stdout).lines().filter(|l| l.starts_with('"')).count()
    }

    /// Live: WAGONR_WSL_DISTRO=Ubuntu cargo test --lib wslbridge::tests::live -- --ignored --nocapture
    /// Many concurrent requests + sh calls over ONE relay; reads only (GET).
    #[test]
    #[ignore]
    fn live() {
        let d = std::env::var("WAGONR_WSL_DISTRO").unwrap_or_else(|_| "Ubuntu".into());
        let req = b"GET /_ping HTTP/1.1\r\nHost: docker\r\nConnection: close\r\n\r\n";
        let big = b"GET /containers/json?all=1 HTTP/1.1\r\nHost: docker\r\nConnection: close\r\n\r\n";
        let (wsl0, host0) = (count("wsl.exe"), count("wslhost.exe"));
        let t = Instant::now();
        for _ in 0..30 {
            let hs: Vec<_> = (0..10).map(|k| {
                let d = d.clone();
                std::thread::spawn(move || http(&d, if k % 2 == 0 { req } else { big }, Duration::from_secs(10)).unwrap())
            }).collect();
            for h in hs { assert_eq!(h.join().unwrap().status, 200); }
        }
        for _ in 0..20 { assert!(sh(&d, "head -1 /proc/meminfo", 10).unwrap().contains("MemTotal")); }
        assert!(sh(&d, "exit 3", 10).is_err());
        let (wsl1, host1) = (count("wsl.exe"), count("wslhost.exe"));
        println!("300 http + 21 sh in {:?}; sessions={} wsl.exe {wsl0}->{wsl1} wslhost {host0}->{host1}", t.elapsed(), open_sessions());
        assert_eq!(open_sessions(), 1);
        assert!(wsl1 <= wsl0 + 1, "more than one wsl.exe opened");
        println!("has_running={}", has_running(&d));
    }

    /// Live idle close (pretends no container runs; closing our own session is all it does):
    /// WAGONR_WSL_IDLE_DISTRO=Ubuntu cargo test --lib wslbridge::tests::live_idle -- --ignored --nocapture --exact
    #[test]
    #[ignore]
    fn live_idle() {
        let d = std::env::var("WAGONR_WSL_IDLE_DISTRO").expect("set WAGONR_WSL_IDLE_DISTRO");
        IGNORE_RUNNING.store(true, SeqCst);
        assert!(sh(&d, "echo hi", 60).unwrap().contains("hi"));
        assert!(alive(&d));
        let t = Instant::now();
        while alive(&d) && t.elapsed() < IDLE + Duration::from_secs(30) { std::thread::sleep(Duration::from_secs(1)); }
        println!("closed after {:?}", t.elapsed());
        assert!(!alive(&d), "idle session was not closed");
    }

    /// Live recovery: our relay's wsl.exe is killed from outside (as by wsl --shutdown);
    /// the next request opens a new relay. Only our own process is killed.
    /// WAGONR_WSL_DISTRO=Ubuntu cargo test --lib wslbridge::tests::live_recover -- --ignored --nocapture --exact
    #[test]
    #[ignore]
    fn live_recover() {
        let d = std::env::var("WAGONR_WSL_DISTRO").unwrap_or_else(|_| "Ubuntu".into());
        let req = b"GET /_ping HTTP/1.1\r\nHost: docker\r\nConnection: close\r\n\r\n";
        assert_eq!(http(&d, req, Duration::from_secs(10)).unwrap().status, 200);
        let pid = pool().lock().unwrap().get(&d).unwrap().child.lock().unwrap().id();
        let k = Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output().unwrap();
        assert!(k.status.success());
        let t = Instant::now();
        while alive(&d) && t.elapsed() < Duration::from_secs(10) { std::thread::sleep(Duration::from_millis(100)); }
        assert!(!alive(&d), "dead relay not noticed");
        assert_eq!(http(&d, req, Duration::from_secs(15)).unwrap().status, 200);
        let pid2 = pool().lock().unwrap().get(&d).unwrap().child.lock().unwrap().id();
        assert_ne!(pid, pid2);
        println!("recovered: relay {pid} killed, new relay {pid2}");
    }

    /// Live keep: a distro WITH running containers keeps its session past IDLE.
    /// WAGONR_WSL_DISTRO=Ubuntu cargo test --lib wslbridge::tests::live_keep -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_keep() {
        let d = std::env::var("WAGONR_WSL_DISTRO").unwrap_or_else(|_| "Ubuntu".into());
        assert!(has_running(&d), "needs a running container");
        std::thread::sleep(IDLE + Duration::from_secs(20));
        assert!(alive(&d), "session closed although containers run");
        println!("kept past IDLE: sessions={}", open_sessions());
    }
}
