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
