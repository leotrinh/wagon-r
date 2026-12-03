//! Real-service smoke test. Ignored by default; run with
//!   WAGONR_SMOKE_BIN_ROOT=<folder with apache/ php/ mysql/ nginx/> cargo test --test smoke -- --ignored --nocapture
//! The bin root is only read. All configs, data and logs go to a temp home.

use std::io::{Read, Write};
use std::net::TcpStream;
use wagon_r_lib::config::Settings;
use wagon_r_lib::discovery::Kind;
use wagon_r_lib::services::Manager;

fn http_get(port: u16, host: &str, path: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[test]
#[ignore]
fn full_stack() {
    let root = std::env::var("WAGONR_SMOKE_BIN_ROOT").expect("set WAGONR_SMOKE_BIN_ROOT");
    let home = std::env::temp_dir().join(format!("wagonr-smoke-{}", std::process::id()));
    let mut s = Settings::load(&home).unwrap();
    s.extra_bin_roots = vec![root.into()];
    s.ports.http = 18088;
    s.ports.nginx = 18089;
    s.ports.php_fcgi = 19071;
    s.ports.mysql = 13307;
    std::fs::create_dir_all(s.www().join("demo")).unwrap();
    std::fs::write(s.www().join("demo/index.php"), "<?php echo 'demo-ok PHP ' . PHP_VERSION . ' ' . (extension_loaded('pdo_mysql') ? 'pdo' : 'nopdo');").unwrap();
    std::fs::write(s.www().join("index.php"), "<?php echo 'root-ok';").unwrap();
    s.save().unwrap();

    let mut m = Manager::default();
    for k in [Kind::Php, Kind::Apache, Kind::Nginx, Kind::Mysql] {
        let r = m.start(&s, k);
        println!("start {:?}: {:?}", k, r);
        r.unwrap();
    }

    let a = http_get(18088, "demo.test", "/");
    println!("apache vhost: {}", a.lines().last().unwrap_or(""));
    assert!(a.contains("demo-ok PHP"), "{a}");
    assert!(http_get(18088, "localhost", "/").contains("root-ok"));
    let n = http_get(18089, "demo.test", "/");
    println!("nginx vhost: {}", n.lines().last().unwrap_or(""));
    assert!(n.contains("demo-ok PHP"), "{n}");

    // Port conflict is reported, not ignored.
    let mut m2 = Manager::default();
    let err = m2.start(&s, Kind::Php).unwrap_err().to_string();
    println!("conflict: {err}");
    assert!(err.contains("in use"));

    // MySQL answers with the client binary.
    let my = wagon_r_lib::discovery::selected(&s, Kind::Mysql).unwrap();
    let out = std::process::Command::new(my.path.join("bin/mysql.exe"))
        .args(["-uroot", "-h127.0.0.1", "-P13307", "-e", "SELECT VERSION()"])
        .output()
        .unwrap();
    println!("mysql: {}", String::from_utf8_lossy(&out.stdout).trim());
    assert!(out.status.success());

    // PHP version switch: pick another php and restart only php.
    let phps: Vec<_> = wagon_r_lib::discovery::scan(&s).into_iter().filter(|i| i.kind == Kind::Php).collect();
    if phps.len() > 1 {
        let cur = m.status(&s, Kind::Php).version.unwrap();
        let other = phps.iter().find(|i| i.version != cur).unwrap();
        s.versions.php = Some(other.version.clone());
        m.restart(&s, Kind::Php).unwrap();
        let a2 = http_get(18088, "demo.test", "/");
        println!("after switch to {}: {}", other.version, a2.lines().last().unwrap_or(""));
        assert!(a2.contains("demo-ok PHP"));
    }

    m.stop_all(&s);
    for k in Kind::ALL {
        assert_ne!(m.status(&s, k).state, wagon_r_lib::services::State::Running);
    }
    drop(m);
    let _ = std::fs::remove_dir_all(&home);
}
