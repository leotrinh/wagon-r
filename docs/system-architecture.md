# System Architecture

## Overview

Wagon R is a Tauri v2 desktop app: a Rust core (`src-tauri/src`) that downloads, configures and supervises native Windows server processes, and a React UI (`src/`) that talks to it through Tauri commands and events.

Features are grouped in **modules** (`Settings.modules`, Settings → Modules & Plugins): `lamp` (the native stack, on by default) and `docker` (opt-in). At least one stays on; Start All on launch runs only when `lamp` is on. Workspace tabs appear only when more than one module is on.

```mermaid
flowchart LR
  subgraph UI["React UI (WebView2)"]
    App["App.tsx<br/>Dashboard · Services · Sites · Logs · Config · Tools · Runtimes · Downloads<br/>Settings page"]
    Dui["docker.tsx<br/>Docker workspace"]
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
    Rt["rt.rs<br/>Node / Python"]
    Dk["docker.rs · dockerimport.rs<br/>Engine API client, compose, import"]
  end
  subgraph Proc["Child processes"]
    Apache[httpd]; Nginx[nginx]; PHP["php-cgi (FastCGI)"]; MySQL[mysqld]; Redis[redis]; Mailpit[mailpit]; CF[cloudflared]; Adm["php -S (Adminer)"]
  end
  WSL[("WSL 2 distro<br/>dockerd")]
  Net[(Official download sites)]
  CFAPI[(Cloudflare API)]
  App -- invoke / events --> Cmd
  Dui -- invoke --> Cmd
  Cmd --> Cfg & Svc & Sites & Ext & Ports & Tun & Ssl & Dl & Rt & Dk
  Dk -- wsl.exe bridge --> WSL
  Rt --> Net
  Svc --> Disc & Vh
  Svc --> Apache & Nginx & PHP & MySQL & Redis & Mailpit
  Sites --> Adm
  Tun --> CF
  Tun --> CFAPI
  Dl --> Net
  Ext --> Net
```

## Home folder (one source of truth)

`config::resolve_home()`:

1. `WAGONR_HOME` environment variable (dev/tests).
2. `portable.flag` next to `wagon-r.exe` → Home = the exe folder (explicit portable mode).
3. The pointer file `%APPDATA%\dev.leotrinh.wagonr\home.json` (`{"home": "D:\\WagonR"}`) — the single source of truth, used the same way by the installed app, a bare exe and a future MSIX build (AppData is per-package there; install dirs are read-only).
4. No pointer yet: adopt an existing Home once and write the pointer — the installer's folder (`HKCU\Software\Leo\Wagon R`) when it holds `wagon-r.json`, else the pre-0.2 `%USERPROFILE%\WagonR` when it holds data.
5. Otherwise Home is **unset**: the first run asks for a folder (suggestion: the install folder when it is the user's own, else `%USERPROFILE%\WagonR`). Nothing is created in user folders before that.

Settings → General → **Home folder** changes it: *Move data here* (copy, keep the old folder) or *Switch to this folder* (use as is). Both stop services and rewrite the pointer. Program Files, AppData, WindowsApps and build folders are refused.

Layout: `bin\<kind>\<version>`, `etc\`, `www\`, `data\`, `logs\`, `tmp\`, `wagon-r.json`.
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
- **Quick mode** (no account): one `cloudflared tunnel --url http://localhost:<port> --http-host-header <site>.<tld>` per site; the `trycloudflare.com` URL is parsed from its output.
- **Domain mode** (tunnel token + API token + domain): the token (base64 JSON `{a,t,s}`) gives account and tunnel IDs; Wagon R updates the tunnel ingress (`PUT /accounts/{a}/cfd_tunnel/{t}/configurations`) and a proxied CNAME `<site>.<domain>` → `<t>.cfargotunnel.com`, then runs one connector with `tunnel run --token`.

## Runtimes (`rt.rs`)

Node.js and Python versions live side by side in `bin\<lang>\<version>` (official nodejs.org zips, python.org NuGet package). The active version is exposed through `.cmd` shims in `bin\shims`, which the user adds to `PATH`; Wagon R reports when another install earlier on `PATH` wins.

## Docker workspace (`docker.rs`, `dockerimport.rs`, `src/docker.tsx`)

Goal: manage containers without Docker Desktop. Decisions:

- **Own Engine API client** (HTTP/1.1 over one connection per request) instead of bollard or `docker.exe`: no async runtime in the app, and no dependency on a CLI that disappears with Docker Desktop. Transports: `npipe:<name>`, `tcp://host:port`, `wsl:<distro>` (a tiny bridge run with `wsl.exe -u root` relays the request to `/var/run/docker.sock`). Automatic mode probes known pipes, `tcp://127.0.0.1:2375` and WSL 2 distros that are already running; it never starts a stopped distro.
- **dockerd is the user's** (installed in their distro). Wagon R only starts/stops it on request and remembers the chosen engine in `Settings.docker_endpoint`.
- **Compose, CLI and Buildx run inside the distro** from official static Linux builds kept in `bin\docker-cli` (checksums verified), so project paths are Linux paths (`/mnt/<drive>/…`) the engine can mount. Nothing is installed in the distro.
- **Projects** are compose projects: the registry in `Settings.docker_projects` is merged with compose labels on running containers. Wagon R never overwrites an existing file when creating one; the editor only touches compose files, `Dockerfile` and `.env`.
- **`docker` for Windows terminals** is an opt-in `.cmd` shim into WSL rather than a named-pipe relay: a relay would hand the Linux engine `C:\` paths it cannot mount. A relay remains an option for tools that require `npipe:`.
- **Terminal** opens a real TTY in Windows Terminal (`docker exec -it` through WSL) instead of embedding a terminal emulator.
- **Import from Docker Desktop** streams each named volume as a tar from Docker Desktop's engine into a new volume (same name and labels) in the WSL engine, then compares a content + owner/mode fingerprint on both sides. Existing target volumes are skipped; the source is only read.
- Docker Desktop and its data are never modified.

## Updates

`tauri-plugin-updater` reads `latest.json` from the latest GitHub release at launch and from About → Check for updates; packages are verified with the public key in `tauri.conf.json`. Publishing: [deployment-guide.md](deployment-guide.md).

## App shell

- `tauri-plugin-single-instance`: a second launch focuses the running window.
- Tray: Open Wagon R, service shortcuts, About Wagon R, Quit (stops services, DB manager and tunnels).
- Events: `services-changed`, `download-progress`, `install-step`, `site-step`, `ext-step`, `import-progress`, `show-about`.
