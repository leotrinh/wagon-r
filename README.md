<p align="center">
  <img src="wagon-r.png" width="128" alt="Wagon R logo">
</p>

<h1 align="center">Wagon R</h1>

<p align="center"><b>Local stack, zero drag.</b><br>
A free, open-source local web development stack for Windows — Apache, Nginx, PHP, MySQL, PostgreSQL, MongoDB, Redis and Mailpit with automatic <code>.wgt</code> domains and one-click HTTPS. Optional Docker workspace that runs your containers and compose projects without Docker Desktop.</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-10B981" alt="MIT License"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-14171D" alt="Windows">
  <img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%20%2B%20React-242933" alt="Rust + Tauri + React">
  <a href="https://github.com/leotrinh/wagon-r/stargazers"><img src="https://img.shields.io/github/stars/leotrinh/wagon-r?style=flat&color=10B981" alt="Stars"></a>
  <a href="CONTRIBUTING.md"><img src="https://img.shields.io/badge/PRs-welcome-34D399" alt="PRs welcome"></a>
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#install">Install</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#docker-workspace-optional">Docker</a> ·
  <a href="#development">Development</a> ·
  <a href="#contributing">Contributing</a> ·
  <a href="README.vi.md">Tiếng Việt</a>
</p>

---

## Why Wagon R?

- **Self-contained** — one click downloads official server builds into its own folder. No other stack, no account, no license key.
- **Small and fast** — a ~4 MB installer; a native Rust core instead of a heavy runtime.
- **Modules** — LAMP is on by default; switch on Docker (or switch LAMP off) in **Settings → Modules & Plugins**.
- **Open source, MIT** — read it, fork it, ship it.

## Features

| | |
|---|---|
| 🚀 **Install stack** | First run downloads Apache, PHP, MySQL, Nginx, Redis and Mailpit from their official sources; PostgreSQL and MongoDB from **Downloads** |
| 📊 **Dashboard** | Service status with live RAM / CPU per service and for the machine |
| ▶️ **Start / Stop / Restart** | Per service, plus **Start All / Stop All** — from the window or the tray icon |
| 🐘 **PHP version switch** | PHP runs as FastCGI shared by Apache and Nginx; switching restarts only PHP |
| 🧩 **PHP extensions** | Toggle bundled extensions; find & install ionCube, Xdebug, MongoDB, Redis, APCu… built for your PHP version (PECL, xdebug.org, ioncube.com) |
| ⚙️ **Config like Laragon** | Edit your own `php.ini` / Apache / Nginx / MySQL overrides (never overwritten) + php.ini quick settings |
| ➕ **New site** | PHP, HTML, WordPress or Laravel in one step, optional database; open folder / open DB (Adminer) per site |
| ☁️ **Cloudflare Tunnel** | Share any site on the internet: instant `trycloudflare.com` URL, or `<site>.<your-domain>` with your tunnel token |
| 🌐 **Auto virtual hosts** | Every folder in `www/` becomes `<folder>.wgt` (suffix configurable in **Settings → General**; serves `public/` for Laravel/Symfony); one-click `hosts` sync |
| 🔒 **HTTPS** | mkcert certificates from Wagon R's own local CA |
| 🔌 **Port conflicts** | Shows the program, PID and exe path holding a port; open its folder or end it (with confirmation); detects Windows-reserved port ranges. **Tools → Ports** lists every listening port |
| 📜 **Log viewer** | Live tail of Apache, Nginx, PHP, MySQL logs |
| ✉️ **Mailpit** | PHP `mail()` lands in Mailpit (web UI on `:8025`) |
| 🗄️ **Import MySQL data** | **Tools**: import databases live from Laragon or any MySQL server (`mysqldump | mysql`), or copy a data folder; the source is only read |
| 🟩 **Runtimes** | Node.js and Python versions side by side (official builds), one active version through `.cmd` shims in `<home>\bin\shims` |
| 🐳 **Docker workspace** | Opt-in module: containers, compose projects, images, volumes, networks, terminal and files — on dockerd in WSL, no Docker Desktop. See [below](#docker-workspace-optional) |
| 🔄 **Auto-update** | Checks GitHub releases at launch (signed update packages); **About → Check for updates** any time |
| 🖥️ **Tray & autostart** | Close to tray, launch at sign-in, Start All on launch |
| 🎨 **Dark / light, EN / VI** | One-click theme and language toggle, WCAG AA contrast |

## Install

Download `Wagon R_x.y.z_x64-setup.exe` from [Releases](https://github.com/leotrinh/wagon-r/releases) and run it (per-user install, no admin needed).

> Apache Lounge builds need the latest [Microsoft Visual C++ Redistributable](https://aka.ms/vs/17/release/vc_redist.x64.exe).

## Quick start

1. Open Wagon R → **Install stack**.
2. Press **Start All**.
3. Press **+ New site** in **Sites** (or create a folder in `<home>\www`, e.g. `blog`, then **Reload vhosts** and **Sync hosts**).
4. Open `http://blog.wgt`. Optional: **Tools → Enable HTTPS** for `https://blog.wgt`.

MySQL: `127.0.0.1:3306`, user `root`, empty password (local only).

## Docker workspace (optional)

Manage Docker without Docker Desktop. Wagon R talks to a Docker Engine (`dockerd`) that runs inside a WSL 2 distro, so nothing is exposed on the network.

**You need:** WSL 2 and a distro with Docker Engine installed (for example Ubuntu + [Docker Engine for Ubuntu](https://docs.docker.com/engine/install/ubuntu/)). Wagon R does not install `dockerd` for you.

1. **Settings → Modules & Plugins** → switch on **Docker**. A Docker tab appears next to LAMP.
2. Open any Docker page → **Start Docker here** on your distro. Wagon R starts the distro and `dockerd` and remembers that engine (`wsl:<distro>`). An existing engine also works: `npipe:<name>` or `tcp://host:port` in **Engine → Engine address**.
3. **Engine → Docker CLI + Compose** downloads the official static `docker` CLI, Compose and Buildx (checksum-verified) into `<home>\bin\docker-cli`. They run inside the distro; nothing is installed in it.

What you get:

- **Overview** — engine health, containers, running projects, CPU / RAM / disk use.
- **Projects** — compose projects (Synology Container Manager style): create from a new compose file, an uploaded file or an existing folder (optional `Dockerfile`), edit files, save & rebuild, up / down. New projects live in `<home>\docker\<name>`.
- **Containers / Images / Volumes / Networks** — start, stop, logs, stats, pull, run (ports, folders, env, restart policy), remove.
- **Terminal and Files** — run a command or open an interactive shell in a container; browse, view, download and upload its files.
- **`docker` in Windows terminals** (opt-in, **Engine** page) — `docker` / `docker-compose` shims in `<home>\bin\shims` forward to the WSL engine, with the current folder mapped to `/mnt/<drive>/…`. Another `docker.exe` earlier on `PATH` (e.g. Docker Desktop) still wins.
- **Import from Docker Desktop** (**Engine** page) — copies named volumes with their compose labels into the WSL engine and verifies each copy. Docker Desktop's data is only read. Register each project again (**Projects → Create → Existing folder**, same project name) so compose reuses its volumes.

### Folder layout

```
<Home>\                     chosen once (installer folder or first-run prompt), saved in %APPDATA%\dev.leotrinh.wagonr\home.json; change in Settings → General
├─ bin\<service>\<version>\   server binaries (also bin\node, bin\python)
├─ bin\shims\                 node / python / docker .cmd shims (add to PATH to use them)
├─ bin\docker-cli\            docker CLI, Compose, Buildx (Docker module)
├─ docker\<project>\          compose projects created in Wagon R
├─ etc\                       generated configs (httpd.conf, nginx.conf, php.ini, my.ini, ssl)
├─ www\                       your sites
├─ data\                      database, Redis and Mailpit data
├─ logs\  tmp\
└─ wagon-r.json               settings
```

### Default ports

| Service | Port |
|---|---|
| Apache HTTP / HTTPS | 80 / 443 |
| Nginx HTTP / HTTPS | 8080 / 8443 |
| PHP FastCGI | 9071 |
| MySQL | 3306 |
| PostgreSQL | 5432 |
| MongoDB | 27017 |
| Redis | 6379 |
| Mailpit SMTP / UI | 1025 / 8025 |

All ports are editable in **Settings → Ports**.

More: [docs/](docs/) (architecture, codebase summary, roadmap, deployment).

## Development

Requirements: Rust (stable, MSVC), Node.js 20+, WebView2.

```bash
npm install
npm run tauri dev       # run the app
npm run tauri build     # installer → src-tauri/target/release/bundle/nsis
cd src-tauri && cargo test
```

Real-service smoke tests (download the stack once into `.smoke/`, run everything on spare ports):

```bash
cd src-tauri
set WAGONR_SMOKE_HOME=%CD%\..\.smoke
cargo test --test smoke -- --ignored --nocapture --test-threads=1
```

Releases: build with the updater signing key, then `scripts/release.ps1` — see [docs/deployment-guide.md](docs/deployment-guide.md).

See [CONTRIBUTING.md](CONTRIBUTING.md) for the project layout and guidelines.

## Roadmap

- [ ] Code-signed installer (no SmartScreen warning)
- [ ] Docker: named-pipe relay for tools that need `npipe:` (VS Code, Testcontainers)
- [x] Auto-update (signed update packages)
- [x] Docker workspace without Docker Desktop
- [x] Node.js / Python version manager
- [x] PostgreSQL, MongoDB
- [x] Quick app templates (Laravel, WordPress)
- [x] Database browser (Adminer)
- [x] Cloudflare Tunnel sharing

Ideas welcome in [Issues](https://github.com/leotrinh/wagon-r/issues).

## Contributing

Contributions of every size are welcome — read [CONTRIBUTING.md](CONTRIBUTING.md) and the [Code of Conduct](CODE_OF_CONDUCT.md). Contributors are listed in [CONTRIBUTORS.md](CONTRIBUTORS.md). Security reports: [SECURITY.md](SECURITY.md).

## Support

Wagon R is free and always will be. If it saves you time, you can buy Leo a coffee:

<p>
  <a href="https://buymeacoffee.com/leotrinh"><img src="https://img.shields.io/badge/Buy%20me%20a%20coffee-%E2%98%95-FFDD00?style=for-the-badge&logo=buymeacoffee&logoColor=black" alt="Buy me a coffee"></a>
  <a href="https://me.momo.vn/2pIou1iyFkuKtGT9TbIy"><img src="https://img.shields.io/badge/Momo-Donate-A50064?style=for-the-badge" alt="Donate via Momo"></a>
</p>

A star on GitHub helps too. ⭐ More apps by Leo: [store.tinhtd.info](http://store.tinhtd.info)

## Privacy

No telemetry, no ads. Wagon R goes online only to download what you ask for (server builds, runtimes, the Docker CLI, container images) and to check GitHub for a new Wagon R release at launch.

## License

[MIT](LICENSE) © [Leo](https://github.com/leotrinh) · Made with ❤️ by [Leo](http://store.tinhtd.info)

Server binaries are downloaded from their official sources and remain under their own licenses.
