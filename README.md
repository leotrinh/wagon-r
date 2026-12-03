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
# real-service smoke test (reads binaries from a bin root, writes only to a temp home):
set WAGONR_SMOKE_BIN_ROOT=C:\path\to\bin && cargo test --test smoke -- --ignored --nocapture
```

## License

MIT © Leo
