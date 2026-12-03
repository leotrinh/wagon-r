# Wagon R — work ledger

## 2026-12-03 (session handover from Leo)
- Scaffolded Tauri v2 + React/Vite + Rust core; MIT, author Leo.
- Studied Laragon layout (bin/<kind>/<version>, etc/, www/, data/, usr/laragon.ini) read-only. Nothing copied, nothing written there.
- Core: config, discovery, ports (bind probe + netstat/tasklist owner), vhost (+ hosts managed block), services, logs, downloader (catalog URLs HEAD-checked 200).
- Fixes found by smoke test: Apache proxy:fcgi needs trailing `/` and SCRIPT_FILENAME rewrite (ProxyFCGISetEnvIf) for php-cgi on Windows.
- Verified: `cargo test` 10/10; smoke test (Laragon bin read-only, temp home, ports 18088/18089/19071/13307): Apache + Nginx vhost → PHP OK, MySQL init + query OK, conflict detected, PHP 8.3 → 7.4 switch OK, no orphan processes.

## Open
- Not yet: SSL/mkcert, tray icon, auto-start, Redis/Mailpit, HeidiSQL-like DB tool, import of Laragon DBs.
- Downloader not exercised end-to-end in tests (URLs verified only).
- hosts sync needs UAC; not run in tests.
- No remote push (owner has not asked).

## 2026-12-03 round 2 (owner: Wagon R must NOT depend on Laragon)
- Root cause of "not installed": fresh home had empty bin. Added first-run Install stack (official downloads, no Laragon detection).
- Added Redis, Mailpit, HTTPS (mkcert, own CA), tray + close-to-tray, autostart (HKCU Run), Start All on launch, MySQL data import (copy; source read-only).
- Smoke tests now use only Wagon R's own downloaded binaries: install 6 services + mkcert OK; HTTP+HTTPS on Apache and Nginx, PHP mail -> Mailpit, Redis PONG, MySQL 8.4.3, port conflict OK.
- Import test: real old data folder (366 MB, 18 DBs incl. conarum_support_dev) copied into a temp home, upgraded by 8.4.3, SHOW DATABASES OK, source files (size+mtime) unchanged.
- Fixes: Apache SSLSessionCache, php sendmail_from, mysql_native_password=ON for 8.4+.
- Release exe builds; launch + close-to-tray checked.

## Open
- hosts sync and "trust CA" (mkcert -install) need a Windows prompt; not run in tests.
- Code signing, auto-update not done. No remote push.
