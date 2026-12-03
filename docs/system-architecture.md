# System Architecture

## Overview

Wagon R is a Tauri v2 desktop app: a Rust core (`src-tauri/src`) that downloads, configures and supervises native Windows server processes, and a React UI (`src/`) that talks to it through Tauri commands and events.

```mermaid
flowchart LR
  subgraph UI["React UI (WebView2)"]
    App["App.tsx<br/>Services · Sites · Logs · Config · Tools · Downloads<br/>Settings page"]
  end
  subgraph Core["Rust core (wagon_r_lib)"]
    Cmd["lib.rs<br/>commands · tray · single instance"]
    Cfg["config.rs<br/>Settings, home layout"]
    Svc["services.rs<br/>render configs, spawn/stop"]
    Disc["discovery.rs"]
    Dl["downloader.rs<br/>catalog.json"]
    Vh["vhost.rs"]
    Sites["sites.rs<br/>New site, Adminer"]
    Ext["phpext.rs"]
    Ports["ports.rs"]
    Tun["tunnel.rs"]
    Ssl["ssl.rs"]
  end
  subgraph Proc["Child processes"]
    Apache[httpd]; Nginx[nginx]; PHP["php-cgi (FastCGI)"]; MySQL[mysqld]; Redis[redis]; Mailpit[mailpit]; CF[cloudflared]; Adm["php -S (Adminer)"]
  end
  Net[(Official download sites)]
  CFAPI[(Cloudflare API)]
  App -- invoke / events --> Cmd
  Cmd --> Cfg & Svc & Sites & Ext & Ports & Tun & Ssl & Dl
  Svc --> Disc & Vh
  Svc --> Apache & Nginx & PHP & MySQL & Redis & Mailpit
  Sites --> Adm
  Tun --> CF
  Tun --> CFAPI
  Dl --> Net
  Ext --> Net
```

## Home folder

`config::default_home()` resolves, in order:

1. `WAGONR_HOME` environment variable.
2. The exe folder, when `portable_dir()` accepts it (not under `%LOCALAPPDATA%`, Program Files or `%windir%`, not a cargo `target` folder, writable). Installing to `D:\WagonR` therefore keeps everything there.
3. `legacy_home()` = `%USERPROFILE%\WagonR`.

Layout: `bin\<kind>\<version>`, `etc\` (generated + user override configs), `www\`, `data\`, `logs\`, `tmp\`, `wagon-r.json`. The UI offers **Move data here** when an old `%USERPROFILE%\WagonR` exists and the current home is empty (copy, then rename the old folder to `WagonR.moved`).

## Services

- `services.rs` renders configs from `Settings` on every start (`httpd.conf`, `nginx.conf`, `php.ini`, `my.ini`), then spawns the process hidden (`CREATE_NO_WINDOW`) and tracks its PID.
- PHP runs as one FastCGI server (`php-cgi -b 127.0.0.1:9071`) shared by Apache (`mod_proxy_fcgi`) and Nginx, so switching PHP restarts only PHP.
- User overrides are included last: `php.ini` + `etc/php/user.ini`; Apache `Include etc/apache/user.conf`; Nginx `include etc/nginx/user.conf` inside `http {}`; MySQL `!include etc/mysql/user.cnf`.
- Before start, `ports::inspect` checks the port. Busy ports report owner name, PID, exe path, or a Windows excluded range.

## Virtual hosts & sites

- `vhost.rs` scans `www/`; each folder `<name>` → `<name>.<tld>` (serves `public/` when present).
- `sites.rs` creates sites from templates (WordPress from wordpress.org, Laravel via `composer.phar` with a CLI php.ini through `PHPRC`), creates the DB, and serves Adminer 4.8.1 on `127.0.0.1:8765+` with an auto-login wrapper.

## PHP extensions (`phpext.rs`)

1. Read PHP metadata with `php -n -i` (minor, TS/NTS, vc15/vs16/vs17).
2. Candidates: PECL `windows.php.net/downloads/pecl/releases/<ext>/<ver>/php_<ext>-<ver>-<minor>-<nts>-<vc>-x64.zip` (newest build per x.y series, max 6), Xdebug DLLs scraped from xdebug.org, ionCube loader zips from ioncube.com.
3. Each candidate is probed in a bare PHP; the first that loads is kept. ionCube is written first as a `zend_extension`.
4. Aliases: `mongo`→`mongodb`, `phpredis`→`redis`, `ioncube_loader`→`ioncube`.

## Cloudflare Tunnel (`tunnel.rs`)

- `cloudflared.exe` is downloaded from the official GitHub release into `bin\cloudflared\`.
- **Quick mode** (no account): one `cloudflared tunnel --url http://localhost:<port> --http-host-header <site>.test` per site; the `trycloudflare.com` URL is parsed from its output.
- **Domain mode** (tunnel token + API token + domain): the token (base64 JSON `{a,t,s}`) gives account and tunnel IDs; Wagon R updates the tunnel ingress (`PUT /accounts/{a}/cfd_tunnel/{t}/configurations`) and a proxied CNAME `<site>.<domain>` → `<t>.cfargotunnel.com`, then runs one connector with `tunnel run --token`.

## App shell

- `tauri-plugin-single-instance`: a second launch focuses the running window.
- Tray: Open Wagon R, service shortcuts, About Wagon R, Quit (stops services, DB manager and tunnels).
- Events: `services-changed`, `download-progress`, `install-step`, `site-step`, `ext-step`, `import-progress`, `show-about`.
