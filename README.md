<p align="center"><img src="wagon-r.png" width="120" alt="Wagon R"></p>

# Wagon R

**Local stack, zero drag.** A small, open-source (MIT) local web stack manager for Windows — Apache, Nginx, PHP and MySQL with automatic `.test` virtual hosts. Built with Rust + Tauri + React.

## Features (MVP)

- Start / Stop / Restart Apache, Nginx, PHP (FastCGI) and MySQL; **Start All / Stop All**
- **PHP version switch** — PHP runs as `php-cgi -b`, shared by Apache (`mod_proxy_fcgi`) and Nginx, so switching restarts only PHP
- **Auto virtual hosts** — every folder in `www/` becomes `<folder>.test` (serves `public/` when present); one click syncs the Windows `hosts` file (UAC prompt, managed block only)
- **Port conflict detection** — shows which process (name + PID) holds a port before starting
- **Log viewer** — live tail of Apache / Nginx / PHP / MySQL logs
- **Downloads** — official builds from apachelounge.com, windows.php.net, cdn.mysql.com, nginx.org (`src-tauri/catalog/catalog.json`)
- Reuse binaries you already have: add a folder laid out as `<root>/<apache|php|mysql|nginx>/<version>` under *Extra binary folders*. Wagon R only reads it; configs, data and logs stay in its own home.
- **First run: Install stack** — one click downloads the recommended Apache, PHP, MySQL, Nginx, Redis and Mailpit into Wagon R's own `bin/`. Wagon R needs no other stack.
- **Redis** and **Mailpit** (PHP `mail()` goes to Mailpit; web UI on :8025)
- **HTTPS** via mkcert with Wagon R's own CA (`etc/ssl/ca`); Apache :443, Nginx :8443
- **Tray icon** (Start All / Stop All / open www / Quit), close-to-tray, **launch at sign-in** (HKCU Run), Start All on launch
- **Import MySQL data** from any other local stack: the folder is copied (source only read, refused while its MySQL runs); MySQL 8.4 keeps `mysql_native_password` users working
- Dark-first UI (WCAG AA), optional light theme

## Layout

Home is `%USERPROFILE%\WagonR` (override with `WAGONR_HOME`):

```
bin/<kind>/<version>/   binaries
etc/                    generated configs (httpd.conf, nginx.conf, php.ini, my.ini)
www/                    document root
data/mysql-<x.y>/       MySQL data (one dir per major.minor)
logs/  tmp/
wagon-r.json            settings
```

MySQL is initialised with `--initialize-insecure` (root, no password, bound to 127.0.0.1).

## Develop

Requirements: Rust (stable, MSVC), Node 20+, WebView2.

```
npm install
npm run tauri dev       # run
npm run tauri build     # NSIS installer in src-tauri/target/release/bundle/nsis
cd src-tauri && cargo test
# real-service smoke tests: downloads the stack once into .smoke, runs everything on spare ports:
set WAGONR_SMOKE_HOME=%CD%\..\.smoke && cargo test --test smoke -- --ignored --nocapture --test-threads=1
```

## License

MIT © Leo
