# Codebase Summary

Repo: `github.com/leotrinh/wagon-r` · Rust + Tauri v2 + React/TypeScript (Vite).

## Layout

```
src/                     React UI
  App.tsx                (~1080 LOC) all views: Services, Sites, Logs, Config, Tools, Downloads, Settings page, dialogs
  i18n.ts                EN→VI strings, t()
  styles.css             design tokens, light/dark themes, components
  main.tsx
index.html               splash screen (logo + loading bar) shown until the first snapshot
public/logo.png
src-tauri/
  src/lib.rs             (~630) Tauri commands, tray, App state, single instance
  src/config.rs          Settings (wagon-r.json), Ports, Versions, home resolution
  src/services.rs        (~470) config rendering, spawn/stop, status, user override files
  src/discovery.rs       find installed binaries (bin/ + extra read-only roots)
  src/downloader.rs      catalog, HTTP client, zip extract, install
  src/vhost.rs           www/ scan → <name>.<tld>, hosts sync
  src/sites.rs           New site templates, DB list, Adminer DB manager
  src/phpext.rs          PHP extension list / toggle / resolve / install / probe
  src/ports.rs           port free check, owner (netstat + tasklist + PowerShell), listeners, kill, reserved ranges
  src/tunnel.rs          Cloudflare Tunnel quick + domain mode
  src/ssl.rs             mkcert with own CAROOT
  src/dbimport.rs        copy a MySQL data folder in (source read-only)
  src/logs.rs            log list and tail
  src/autostart.rs       HKCU Run key
  catalog/catalog.json   official download URLs per service/version
  tests/smoke.rs         ignored end-to-end tests with real downloads
  installer/             NSIS images and icon
  tauri.conf.json
docs/                    this documentation
```

## Main Tauri commands

| Group | Commands |
|---|---|
| State | `snapshot`, `save_settings`, `catalog`, `missing`, `install_missing`, `download` |
| Services | `service`, `start_all`, `stop_all`, `set_version`, `port_check`, `config_test` |
| Sites | `reload_sites`, `sync_hosts`, `create_site`, `list_dbs`, `open_db`, `open_path`, `reveal_path` |
| Config | `conf_get`, `conf_save`, `php_exts`, `php_ext_set`, `php_ext_install` |
| Ports | `list_listeners`, `kill_pid`, `reset_reserved_ports`, `port_check_deep` (PID 4 → http.sys queues + Windows services via `netsh http show servicestate`), `stop_win_service` (elevated `net stop`, optional Manual start) |
| Tunnel | `tunnel_status`, `tunnel_verify`, `site_share`, `site_unshare` |
| Other | `ssl_*`, `autostart_get/set`, `import_inspect`, `import_run`, `move_legacy`, logs |

## Tests

- `cargo test --lib` — unit tests (netstat/netsh parsing, token decoding, ingress merge, config, vhosts…).
- `cargo test --test smoke -- --ignored` with `WAGONR_SMOKE_HOME` — real installs: services, new sites (WordPress/Laravel), DB manager, PHP extensions + overrides, port owner + kill, quick Cloudflare tunnel.

## Dependencies

Rust: `tauri 2` (tray-icon), `tauri-plugin-single-instance`, `serde`, `serde_json`, `anyhow`, `dirs`, `reqwest` (blocking, rustls), `zip`, `tempfile`. UI: React, `@tauri-apps/api`, Vite, TypeScript.
