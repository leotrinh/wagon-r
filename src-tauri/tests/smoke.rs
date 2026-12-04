//! Real-service smoke tests, ignored by default. They use only Wagon R's own
//! downloader and binaries â€” no other stack is needed.
//!
//!   set WAGONR_SMOKE_HOME=D:\path\.smoke      (kept between runs as a download cache)
//!   cargo test --test smoke -- --ignored --nocapture --test-threads=1

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use wagon_r_lib::config::Settings;
use wagon_r_lib::discovery::Kind;
use wagon_r_lib::services::{Manager, State};
use wagon_r_lib::{downloader, ssl};

fn cache_home() -> PathBuf {
    PathBuf::from(std::env::var("WAGONR_SMOKE_HOME").expect("set WAGONR_SMOKE_HOME"))
}

fn http_get(port: u16, host: &str, path: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

/// Step 1: first-run self install from the official catalog (what "Install stack" does).
#[test]
#[ignore]
fn a_install_stack() {
    let s = Settings::load(&cache_home()).unwrap();
    for e in downloader::missing_defaults(&s) {
        println!("installing {} from {}", e.version, e.url);
        let p = downloader::install(&s, &e, |_, _| {}).unwrap();
        println!("  -> {}", p.display());
    }
    ssl::download_mkcert(&s).unwrap();
    assert!(downloader::missing_defaults(&s).is_empty());
    for k in Kind::ALL {
        let i = wagon_r_lib::discovery::selected(&s, k).unwrap_or_else(|| panic!("{k:?} missing"));
        assert!(i.path.join(k.exe()).is_file());
    }
}

/// Step 2: run everything from a fresh home whose binaries are the downloaded ones.
#[test]
#[ignore]
fn b_full_stack() {
    let cache = Settings::load(&cache_home()).unwrap();
    let home = std::env::temp_dir().join(format!("wagonr-smoke-{}", std::process::id()));
    let mut s = Settings::load(&home).unwrap();
    s.extra_bin_roots = vec![cache.bin()];
    s.ports.http = 18088;
    s.ports.https = 18443;
    s.ports.nginx = 18089;
    s.ports.nginx_https = 18444;
    s.ports.php_fcgi = 19071;
    s.ports.mysql = 13307;
    s.ports.redis = 16379;
    s.ports.mailpit_smtp = 11025;
    s.ports.mailpit_ui = 18025;
    std::fs::create_dir_all(s.www().join("demo")).unwrap();
    std::fs::write(s.www().join("demo/index.php"), "<?php echo 'demo-ok PHP ' . PHP_VERSION . ' ' . (extension_loaded('pdo_mysql') ? 'pdo' : 'nopdo');").unwrap();
    std::fs::write(s.www().join("demo/mail.php"), "<?php echo mail('a@b.test','hello wagon','body') ? 'sent' : 'fail';").unwrap();
    s.save().unwrap();

    // SSL: mkcert from the cache, CA kept inside this home (no -install in tests).
    std::fs::create_dir_all(s.bin().join("mkcert")).unwrap();
    std::fs::copy(ssl::mkcert_exe(&cache), ssl::mkcert_exe(&s)).unwrap();
    ssl::issue(&s).unwrap();
    s.ssl = true;

    let mut m = Manager::default();
    for k in [Kind::Php, Kind::Mysql, Kind::Redis, Kind::Mailpit, Kind::Apache, Kind::Nginx] {
        let r = m.start(&s, k);
        println!("start {:?}: {:?}", k, r);
        r.unwrap();
    }

    let a = http_get(18088, "demo.test", "/");
    println!("apache vhost: {}", a.lines().last().unwrap_or(""));
    assert!(a.contains("demo-ok PHP"), "{a}");
    let n = http_get(18089, "demo.test", "/");
    println!("nginx vhost: {}", n.lines().last().unwrap_or(""));
    assert!(n.contains("demo-ok PHP"), "{n}");

    // HTTPS through curl with Wagon R's CA.
    let ca = s.etc().join("ssl/ca/rootCA.pem");
    for port in [18443, 18444] {
        let out = std::process::Command::new("curl")
            .args(["-sS", "--ssl-no-revoke", "--cacert"]).arg(&ca)
            .args(["--resolve", &format!("demo.test:{port}:127.0.0.1"), &format!("https://demo.test:{port}/")])
            .output().unwrap();
        let body = String::from_utf8_lossy(&out.stdout);
        println!("https :{port}: {body}");
        assert!(body.contains("demo-ok PHP"), "https {port}: {}", String::from_utf8_lossy(&out.stderr));
    }

    // PHP mail() lands in Mailpit.
    assert!(http_get(18088, "demo.test", "/mail.php").contains("sent"));
    std::thread::sleep(std::time::Duration::from_millis(500));
    let mp = http_get(18025, "localhost", "/api/v1/messages");
    println!("mailpit: {}", mp.lines().last().unwrap_or("").chars().take(120).collect::<String>());
    assert!(mp.contains("hello wagon"));

    // Redis answers.
    let mut r = TcpStream::connect(("127.0.0.1", 16379)).unwrap();
    r.write_all(b"PING\r\n").unwrap();
    let mut buf = [0u8; 16];
    let n = r.read(&mut buf).unwrap();
    println!("redis: {}", String::from_utf8_lossy(&buf[..n]).trim());
    assert!(buf.starts_with(b"+PONG"));

    // MySQL answers.
    let my = wagon_r_lib::discovery::selected(&s, Kind::Mysql).unwrap();
    let out = std::process::Command::new(my.path.join("bin/mysql.exe"))
        .args(["-uroot", "-h127.0.0.1", "-P13307", "-N", "-e", "SELECT VERSION()"]).output().unwrap();
    println!("mysql: {}", String::from_utf8_lossy(&out.stdout).trim());
    assert!(out.status.success());

    // Port conflict is reported.
    let err = Manager::default().start(&s, Kind::Php).unwrap_err().to_string();
    println!("conflict: {err}");
    assert!(err.contains("in use"));

    m.stop_all(&s);
    for k in Kind::ALL {
        assert_ne!(m.status(&s, k).state, State::Running);
    }
    drop(m);
    let _ = std::fs::remove_dir_all(&home);
}

/// Optional: import a real MySQL data folder (only read) and query it.
///   set WAGONR_IMPORT_SRC=C:\other-stack\data\mysql-8
#[test]
#[ignore]
fn c_import_real_data() {
    let src = PathBuf::from(std::env::var("WAGONR_IMPORT_SRC").expect("set WAGONR_IMPORT_SRC"));
    let cache = Settings::load(&cache_home()).unwrap();
    let home = std::env::temp_dir().join(format!("wagonr-import-{}", std::process::id()));
    let mut s = Settings::load(&home).unwrap();
    s.extra_bin_roots = vec![cache.bin()];
    s.ports.mysql = 13308;
    let plan = wagon_r_lib::dbimport::inspect(&s, &src).unwrap();
    println!("plan: {} dbs, {} MB, from {:?} -> {:?}", plan.databases.len(), plan.size_mb, plan.server_version, plan.use_version);
    let snap = |p: &std::path::Path| -> Vec<(String, u64, std::time::SystemTime)> {
        let mut v = vec![];
        fn walk(p: &std::path::Path, v: &mut Vec<(String, u64, std::time::SystemTime)>) {
            for e in std::fs::read_dir(p).unwrap().flatten() {
                let m = e.metadata().unwrap();
                if m.is_dir() { walk(&e.path(), v) } else { v.push((e.path().display().to_string(), m.len(), m.modified().unwrap())) }
            }
        }
        walk(p, &mut v);
        v
    };
    let before = snap(&src);
    wagon_r_lib::dbimport::import(&s, &src, &|_| {}).unwrap();
    assert_eq!(snap(&src), before, "source folder changed!");
    let mut m = Manager::default();
    m.start(&s, Kind::Mysql).unwrap();
    let my = wagon_r_lib::discovery::selected(&s, Kind::Mysql).unwrap();
    let out = std::process::Command::new(my.path.join("bin/mysql.exe"))
        .args(["-uroot", "-h127.0.0.1", "-P13308", "-N", "-e", "SHOW DATABASES"]).output().unwrap();
    println!("databases: {}", String::from_utf8_lossy(&out.stdout).split_whitespace().collect::<Vec<_>>().join(" "));
    println!("stderr: {}", String::from_utf8_lossy(&out.stderr).trim());
    assert!(String::from_utf8_lossy(&out.stdout).contains(&plan.databases[0]));
    m.stop_all(&s);
    drop(m);
    assert_eq!(snap(&src), before, "source folder changed!");
    let _ = std::fs::remove_dir_all(&home);
}

/// Real template downloads: WordPress zip + Laravel via Composer, into the smoke home.
#[test]
#[ignore]
fn d_create_sites() {
    let home = std::path::PathBuf::from(std::env::var("WAGONR_SMOKE_HOME").expect("WAGONR_SMOKE_HOME"));
    let s = wagon_r_lib::config::Settings::load(&home).unwrap();
    for (n, stack, probe) in [("wp-smoke", "wordpress", "wp-config-sample.php"), ("lv-smoke", "laravel", "artisan")] {
        let _ = std::fs::remove_dir_all(s.www().join(n));
        let req = wagon_r_lib::sites::NewSite { name: n.into(), stack: stack.into(), database: false };
        let d = wagon_r_lib::sites::create(&s, &req, |m| println!("  {m}")).unwrap();
        assert!(s.www().join(n).join(probe).exists(), "{stack} missing {probe}");
        println!("{stack} ok -> {d}");
        let _ = std::fs::remove_dir_all(s.www().join(n));
    }
}

/// DB manager (Adminer via php -S) opens a database without a login form.
#[test]
#[ignore]
fn e_db_manager() {
    use wagon_r_lib::{discovery::Kind, services::Manager};
    let cache = Settings::load(&cache_home()).unwrap();
    let home = std::env::temp_dir().join(format!("wagonr-dbm-{}", std::process::id()));
    let mut s = Settings::load(&home).unwrap();
    s.extra_bin_roots = vec![cache.bin()];
    s.ports.mysql = 13317;
    s.ensure_layout().unwrap();
    let mut m = Manager::default();
    m.start(&s, Kind::Mysql).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(4));
    wagon_r_lib::sites::create(&s, &wagon_r_lib::sites::NewSite { name: "dbm-smoke".into(), stack: "php".into(), database: true }, |_| {}).unwrap();
    assert!(wagon_r_lib::sites::list_dbs(&s).contains(&"dbm_smoke".to_string()));
    let url = wagon_r_lib::sites::db_manager(&s, Some("dbm_smoke")).unwrap();
    // Browser-like: first hit signs in and redirects; follow it with the session cookies.
    let c = reqwest::blocking::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let r = c.get(&url).send().unwrap();
    let loc = r.headers().get("location").expect("redirect after auto sign-in").to_str().unwrap().to_string();
    let cookies: Vec<String> = r.headers().get_all("set-cookie").iter().map(|v| v.to_str().unwrap().split(';').next().unwrap().to_string()).collect();
    let next = if loc.starts_with("http") { loc.clone() } else { format!("{}{}", url.split('?').next().unwrap().trim_end_matches('/'), loc) };
    let body = c.get(&next).header("cookie", cookies.join("; ")).send().unwrap().text().unwrap();
    std::fs::write(std::env::temp_dir().join("adminer-body.html"), &body).unwrap();
    wagon_r_lib::sites::stop_db_manager();
    m.stop_all(&s);
    let _ = std::fs::remove_dir_all(&home);
    println!("{url}");
    assert!(body.contains("dbm_smoke") && !body.contains("name=\"auth[password]\""), "{}", &body[..body.len().min(1500)]);
}

/// Find + install PECL / Zend extensions for the smoke PHP and prove they load;
/// user overrides survive re-rendering.
#[test]
#[ignore]
fn f_php_extensions_and_overrides() {
    use wagon_r_lib::{discovery::Kind, phpext, services};
    let cache = Settings::load(&cache_home()).unwrap();
    let home = std::env::temp_dir().join(format!("wagonr-ext-{}", std::process::id()));
    let mut s = Settings::load(&home).unwrap();
    s.extra_bin_roots = vec![cache.bin()];
    let i = phpext::selected(&s).unwrap();
    println!("PHP {:?} {:?}", i.version, phpext::meta(&i).unwrap());
    for n in ["mongodb", "redis", "xdebug", "ioncube"] {
        let url = phpext::install(&s, &i, n, |m| println!("  {m}")).unwrap();
        phpext::set(&mut s, n, true);
        println!("{n} <- {url}");
    }
    let (mods, err) = phpext::loaded_modules(&s, &i).unwrap();
    for want in ["mongodb", "redis", "xdebug", "ioncube loader"] {
        assert!(mods.iter().any(|m| m == want), "{want} not loaded: {err}");
    }
    assert!(err.is_empty(), "startup warnings: {err}");
    // ionCube must be the first zend_extension
    let ini = std::fs::read_to_string(services::render_php(&s, &i).unwrap()).unwrap();
    assert!(ini.find("ioncube_loader").unwrap() < ini.find("zend_extension = xdebug").unwrap());
    // user override survives and wins
    let u = services::user_file(&s, Kind::Php).unwrap();
    std::fs::write(&u, "memory_limit = 777M\n").unwrap();
    let ini = services::render_php(&s, &i).unwrap();
    let out = std::process::Command::new(i.path.join("php.exe")).arg("-c").arg(&ini).args(["-r", "echo ini_get('memory_limit');"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "777M");
    // disable again
    phpext::set(&mut s, "xdebug", false);
    let (mods, _) = phpext::loaded_modules(&s, &i).unwrap();
    assert!(!mods.iter().any(|m| m == "xdebug"));
    // apache / nginx / mysql user files are included and still valid
    std::fs::write(services::user_file(&s, Kind::Apache).unwrap(), "Timeout 600\n").unwrap();
    println!("apache: {}", services::config_test(&s, Kind::Apache).unwrap());
    std::fs::write(services::user_file(&s, Kind::Nginx).unwrap(), "client_max_body_size 1g;\n").unwrap();
    println!("nginx: {}", services::config_test(&s, Kind::Nginx).unwrap());
    let my = std::fs::read_to_string(services::generated_file(&s, Kind::Mysql).unwrap()).unwrap();
    assert!(my.contains("!include"));
    let _ = std::fs::remove_dir_all(&home);
}

/// Port owner lookup (name + exe path), reserved ranges, listing and kill.
#[test]
#[ignore]
fn g_port_owner_and_kill() {
    use wagon_r_lib::ports;
    println!("3306: {:?}", ports::inspect(3306));
    // a throwaway listener in another process
    let mut child = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", "$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Any,18997);$l.Start();Start-Sleep 60"])
        .spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(4));
    let i = ports::inspect(18997);
    println!("18997: {i:?}");
    assert_eq!(i.pid, Some(child.id()));
    assert!(i.path.as_deref().unwrap_or("").to_lowercase().ends_with("powershell.exe"));
    let all = ports::listeners();
    println!("listeners: {}", all.len());
    assert!(all.iter().any(|p| p.port == 18997 && p.path.is_some()));
    ports::kill(child.id()).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(1));
    assert!(child.try_wait().unwrap().is_some());
    assert!(ports::is_free(18997));
    assert!(ports::kill(4).is_err());
}

/// Quick Cloudflare tunnel: a local origin becomes reachable on trycloudflare.com,
/// with the site's Host header passed through.
#[test]
#[ignore]
fn h_quick_tunnel() {
    use wagon_r_lib::tunnel;
    let cache = Settings::load(&cache_home()).unwrap();
    let home = std::env::temp_dir().join(format!("wagonr-tun-{}", std::process::id()));
    let mut s = Settings::load(&home).unwrap();
    s.ensure_layout().unwrap();
    s.ports.http = 18080;
    let php = std::fs::read_dir(cache.bin().join("php")).unwrap().next().unwrap().unwrap().path().join("php.exe");
    let doc = home.join("doc");
    std::fs::create_dir_all(&doc).unwrap();
    std::fs::write(doc.join("index.php"), "<?php echo 'wagon-tunnel-ok host=' . $_SERVER['HTTP_HOST'];").unwrap();
    let mut srv = std::process::Command::new(php).args(["-S", "127.0.0.1:18080", "-t"]).arg(&doc).spawn().unwrap();
    let sh = tunnel::share(&s, "demo", "demo.test").unwrap();
    println!("url: {}", sh.url);
    let c = wagon_r_lib::downloader::client().unwrap();
    let mut body = String::new();
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_secs(3));
        if let Ok(r) = c.get(&sh.url).send() { body = r.text().unwrap_or_default(); if body.contains("wagon-tunnel-ok") { break; } }
    }
    println!("body: {}", body.chars().take(120).collect::<String>());
    assert!(tunnel::status(&s).shares.iter().any(|x| x.site == "demo"));
    tunnel::unshare(&s, "demo");
    assert!(tunnel::status(&s).shares.is_empty());
    let _ = srv.kill();
    assert!(body.contains("wagon-tunnel-ok host=demo.test"), "{body}");
    let _ = std::fs::remove_dir_all(&home);
}

/// Live import: dump a database from one MySQL server into Wagon R's MySQL.
#[test]
#[ignore]
fn i_mysql_import_live() {
    use wagon_r_lib::mysqlimport::{self, Source};
    let cache = Settings::load(&cache_home()).unwrap();
    let root = std::env::temp_dir().join(format!("wagonr-imp-{}", std::process::id()));
    let mut s = Settings::load(&root.join("home")).unwrap();
    s.extra_bin_roots = vec![cache.bin()];
    s.ports.mysql = 13320;
    let my = std::fs::read_dir(cache.bin().join("mysql")).unwrap().next().unwrap().unwrap().path().join("bin");
    let start = |name: &str, port: u16| {
        let d = root.join(name);
        std::fs::create_dir_all(&d).unwrap();
        let st = std::process::Command::new(my.join("mysqld.exe")).arg("--initialize-insecure").arg(format!("--datadir={}", d.join("data").display())).status().unwrap();
        assert!(st.success());
        std::process::Command::new(my.join("mysqld.exe")).arg(format!("--datadir={}", d.join("data").display()))
            .arg(format!("--port={port}")).arg("--mysqlx=OFF").arg("--bind-address=127.0.0.1").spawn().unwrap()
    };
    let mut a = start("src", 13319);
    let mut b = start("dst", 13320);
    std::thread::sleep(std::time::Duration::from_secs(8));
    let sql = |port: u16, q: &str| { let o = std::process::Command::new(my.join("mysql.exe")).args(["-h127.0.0.1", "-uroot", &format!("-P{port}"), "-N", "-B", "-e", q]).output().unwrap(); assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)); String::from_utf8_lossy(&o.stdout).trim().to_string() };
    sql(13319, "CREATE DATABASE shop_demo; CREATE TABLE shop_demo.items (id INT PRIMARY KEY AUTO_INCREMENT, name VARCHAR(50) CHARACTER SET utf8mb4); INSERT INTO shop_demo.items(name) VALUES (CONVERT(X'43C3A0207068C3AA' USING utf8mb4)),('Tea'),('Cake'); CREATE TABLE shop_demo.logs (n INT); CREATE TRIGGER shop_demo.t AFTER INSERT ON shop_demo.items FOR EACH ROW INSERT INTO shop_demo.logs VALUES (NEW.id);");
    let src = Source { host: "127.0.0.1".into(), port: 13319, user: "root".into(), password: String::new() };
    let dbs = mysqlimport::list(&s, &src).unwrap();
    println!("source dbs: {dbs:?}");
    assert_eq!(dbs, vec!["shop_demo".to_string()]);
    let r = mysqlimport::import(&s, &src, &dbs, false, |m| println!("  {m}")).unwrap();
    println!("result: {r:?}");
    assert!(r[0].ok);
    assert_eq!(sql(13320, "SELECT HEX(GROUP_CONCAT(name ORDER BY id)) FROM shop_demo.items"), sql(13319, "SELECT HEX(GROUP_CONCAT(name ORDER BY id)) FROM shop_demo.items"));
    assert_eq!(sql(13320, "SELECT HEX(name) FROM shop_demo.items WHERE id=1"), "43C3A0207068C3AA");
    assert_eq!(sql(13320, "SELECT COUNT(*) FROM information_schema.triggers WHERE trigger_schema='shop_demo'"), "1");
    // second run without replace skips
    let r = mysqlimport::import(&s, &src, &dbs, false, |_| {}).unwrap();
    assert!(!r[0].ok && r[0].message.contains("skipped"));
    // own MySQL as source is refused
    let own = Source { port: 13320, ..src.clone() };
    assert!(mysqlimport::list(&s, &own).is_err());
    let _ = a.kill(); let _ = b.kill(); let _ = a.wait(); let _ = b.wait();
    std::thread::sleep(std::time::Duration::from_secs(2));
    let _ = std::fs::remove_dir_all(&root);
}

/// PHP worker pool: 8 slow requests at once finish in about the time of one.
#[test]
#[ignore]
fn j_php_pool_parallel() {
    let cache = Settings::load(&cache_home()).unwrap();
    let home = std::env::temp_dir().join(format!("wagonr-pool-{}", std::process::id()));
    let mut s = Settings::load(&home).unwrap();
    s.extra_bin_roots = vec![cache.bin()];
    s.ports.http = 18091;
    s.ports.nginx = 18092;
    s.ports.php_fcgi = 19271;
    std::fs::create_dir_all(s.www().join("demo")).unwrap();
    std::fs::write(s.www().join("demo/slow.php"), "<?php usleep(1000000); echo 'pid=' . getmypid() . ' opc=' . (int)(opcache_get_status(false)['opcache_enabled'] ?? 0);").unwrap();
    s.save().unwrap();
    let mut m = Manager::default();
    for k in [Kind::Php, Kind::Apache, Kind::Nginx] { m.start(&s, k).unwrap(); }
    println!("php workers: {:?}", m.pids(Kind::Php));
    for port in [18091u16, 18092] {
        let t = std::time::Instant::now();
        let hs: Vec<_> = (0..8).map(|_| std::thread::spawn(move || http_get(port, "demo.wgt", "/slow.php"))).collect();
        let outs: Vec<String> = hs.into_iter().map(|h| h.join().unwrap()).collect();
        let secs = t.elapsed().as_secs_f32();
        let mut pids: Vec<String> = outs.iter().filter_map(|o| o.split("pid=").nth(1).map(|x| x.split(' ').next().unwrap().to_string())).collect();
        pids.sort(); pids.dedup();
        println!("port {port}: 8 x sleep(1) took {secs:.2}s over {} workers; sample: {}", pids.len(), outs[0].lines().last().unwrap_or(""));
        assert!(outs.iter().all(|o| o.contains("pid=")), "{:?}", outs[0]);
        assert!(secs < 3.5, "{secs}");
        assert!(pids.len() >= 4);
    }
    m.stop_all(&s);
    assert!(m.pids(Kind::Php).is_empty());
    std::thread::sleep(std::time::Duration::from_secs(1));
    let _ = std::fs::remove_dir_all(&home);
}

/// PostgreSQL + MongoDB: install from the catalog (into the smoke cache), init, start, query, stop.
#[test]
#[ignore]
fn k_postgres_mongodb() {
    let cache = Settings::load(&cache_home()).unwrap();
    for kind in ["postgres", "mongodb"] {
        let k = Kind::parse(kind).unwrap();
        if wagon_r_lib::discovery::selected(&cache, k).is_none() {
            let e = downloader::catalog().into_iter().find(|e| e.kind == kind).unwrap();
            println!("installing {} …", e.version);
            downloader::install(&cache, &e, |_, _| {}).unwrap();
        }
    }
    let home = std::env::temp_dir().join(format!("wagonr-pgmongo-{}", std::process::id()));
    let mut s = Settings::load(&home).unwrap();
    s.extra_bin_roots = vec![cache.bin()];
    s.ports.postgres = 15433;
    s.ports.mongodb = 27018;
    s.save().unwrap();
    let mut m = Manager::default();
    for k in [Kind::Postgres, Kind::Mongodb] {
        let r = m.start(&s, k);
        println!("start {k:?}: {r:?}");
        r.unwrap();
        assert_eq!(m.status(&s, k).state, State::Running);
    }
    let pg = wagon_r_lib::discovery::selected(&s, Kind::Postgres).unwrap();
    let out = std::process::Command::new(pg.path.join("bin/psql.exe"))
        .args(["-h", "localhost", "-p", "15433", "-U", "postgres", "-tA", "-c", "CREATE DATABASE shop", "-c", "SELECT 'pg-ok ' || version()"]).output().unwrap();
    let txt = String::from_utf8_lossy(&out.stdout).to_string();
    println!("psql: {} {}", txt.trim(), String::from_utf8_lossy(&out.stderr).trim());
    assert!(txt.contains("pg-ok PostgreSQL"));
    // MongoDB speaks its own protocol; an open port + the log line is enough here.
    assert!(TcpStream::connect(("127.0.0.1", 27018)).is_ok());
    let log = std::fs::read_to_string(s.logs().join("mongodb.log")).unwrap_or_default();
    assert!(log.contains("Waiting for connections"), "mongod log: {}", &log[log.len().saturating_sub(400)..]);
    for k in [Kind::Postgres, Kind::Mongodb] { m.stop(&s, k).unwrap(); }
    assert!(TcpStream::connect(("127.0.0.1", 15433)).is_err());
    // restart keeps the cluster
    m.start(&s, Kind::Postgres).unwrap();
    let out = std::process::Command::new(pg.path.join("bin/psql.exe"))
        .args(["-h", "127.0.0.1", "-p", "15433", "-U", "postgres", "-tAc", "SELECT datname FROM pg_database WHERE datname='shop'"]).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "shop");
    m.stop_all(&s);
    std::thread::sleep(std::time::Duration::from_secs(2));
    let _ = std::fs::remove_dir_all(&home);
}

/// Node.js + Python manager: official lists, install, shims, pip.
#[test]
#[ignore]
fn l_runtimes() {
    use wagon_r_lib::rt;
    let home = std::env::temp_dir().join(format!("wagonr-rt-{}", std::process::id()));
    let mut s = Settings::load(&home).unwrap();
    for lang in ["node", "python"] {
        let a = rt::available(lang).unwrap();
        println!("{lang} available: {:?}", a.iter().map(|x| format!("{} ({})", x.version, x.label)).collect::<Vec<_>>());
        let pick = if lang == "node" { a.iter().find(|x| x.label.starts_with("LTS")).unwrap() } else { &a[1] };
        rt::install(&s, lang, &pick.version, |_, _| {}).unwrap();
        if lang == "node" { s.runtimes.node = Some(pick.version.clone()) } else { s.runtimes.python = Some(pick.version.clone()) }
    }
    rt::write_shims(&s).unwrap();
    let run = |cmd: &str, args: &[&str]| {
        let o = std::process::Command::new("cmd").arg("/C").arg(rt::shims(&s).join(format!("{cmd}.cmd"))).args(args).output().unwrap();
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).trim().to_string()
    };
    let nv = run("node", &["-v"]); let npm = run("npm", &["-v"]);
    let pv = run("python", &["--version"]); let pip = run("pip", &["--version"]);
    println!("node {nv} | npm {npm} | {pv} | {pip}");
    assert!(nv.starts_with('v') && !npm.is_empty() && pv.starts_with("Python 3") && pip.starts_with("pip "));
    let st = rt::state(&s);
    assert!(st.langs.iter().all(|l| l.installed.len() == 1 && l.active.is_some()));
    let _ = std::fs::remove_dir_all(&home);
}
