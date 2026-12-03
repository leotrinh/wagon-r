# Wagon R — Project Overview & PDR

> Local stack, zero drag. A standalone, open-source (MIT) local web stack for Windows by Leo ([@leotrinh](https://github.com/leotrinh)).

## Problem

PHP developers on Windows want a one-click local stack (web server, PHP, MySQL, mail catcher, `.test` domains, HTTPS) without WSL/Docker overhead. Existing tools are closed-source, bundle third-party binaries with licensing questions, or are heavy.

## Product principles

1. **Standalone.** Wagon R does not depend on, read config from, or copy binaries of any other stack (Laragon, XAMPP, WAMP…). It downloads **official** builds only (apachelounge.com, windows.php.net, cdn.mysql.com, nginx.org, GitHub releases of Redis/Mailpit/mkcert/cloudflared/Adminer).
2. **Your data, your folder.** All binaries, configs, sites and databases live in one home folder — the folder chosen in the installer. Uninstall keeps it.
3. **Never overwrite the user.** Generated configs are re-rendered on every start; user changes live in separate override files that Wagon R creates once and never touches again.
4. **Small and native.** Rust + Tauri v2, ~3 MB installer.
5. **Safe by default.** No admin rights except for explicit actions (hosts sync, trusting the mkcert CA, releasing reserved ports), each behind a visible button.

## Users

- Solo PHP / WordPress / Laravel developers on Windows 10/11 x64.
- Freelancers who need to show a local site to a client quickly (Cloudflare Tunnel).

## Functional requirements (v0.1.x — shipped)

| Area | Requirement |
|---|---|
| Stack install | First run offers **Install stack**: Apache, PHP, MySQL, Nginx, Redis, Mailpit from `catalog/catalog.json`. Downloads tab installs other versions. |
| Services | Start / Stop / Restart each service; **Start All** (hidden once all Start-All services run) and red **Stop All**; tray menu. |
| PHP versions | Multiple PHP versions side by side; Config → PHP shows the active one and switches with one click; "+ PHP x.y" downloads more. |
| PHP extensions | Toggle bundled extensions; find & install PECL / Xdebug / ionCube builds matching PHP minor, TS/NTS and VC runtime; load-probe before enabling. |
| Config | Editors for `etc/php/user.ini`, `etc/apache/user.conf`, `etc/nginx/user.conf`, `etc/mysql/user.cnf`; php.ini quick settings; config test before saving Apache/Nginx. |
| Sites | Every folder in `www/` becomes `<folder>.<tld>` (default `test`); New site wizard (PHP, HTML, WordPress, Laravel, optional DB); per-site open folder and open DB (Adminer, auto login). |
| HTTPS | mkcert with Wagon R's own CA. |
| Ports | Conflict detection with owner program, PID and exe path; open folder; kill with confirmation; Windows reserved ranges detected; Tools → Ports lists all listeners. |
| Sharing | Cloudflare Tunnel: quick `trycloudflare.com` URL per site, or `<site>.<domain>` with tunnel token + API token + domain. |
| Data | Portable home next to the exe when installed to a user folder; migrate old `%USERPROFILE%\WagonR`; import a MySQL data folder by copying. |
| App | Single instance, close to tray, autostart, splash screen, light/dark, EN/VI, About with donate links. |

## Non-functional requirements

- Windows 10/11 x64; per-user NSIS install (no admin).
- No telemetry. Tokens and settings stay in `<home>\wagon-r.json`.
- Every service bound to `127.0.0.1` unless the user changes it.

## Out of scope (for now)

macOS/Linux, code signing, auto-update, PostgreSQL/MongoDB servers, Node/Python version managers — see [project-roadmap.md](project-roadmap.md).

## Success metrics

- Fresh machine → `http://blog.test` served in under 3 minutes.
- No service config edited by hand is ever lost on restart or upgrade.
