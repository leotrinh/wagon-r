# Contributing to Wagon R

Thanks for your interest! Bug reports, ideas, docs and code are all welcome.

## Ground rules

- Be kind — see the [Code of Conduct](CODE_OF_CONDUCT.md).
- Wagon R is written from scratch under MIT. Do **not** copy code, configs or binaries from proprietary tools.
- Wagon R must stay self-contained: it downloads official server builds and never depends on another local stack being installed.
- Security issues: please follow [SECURITY.md](SECURITY.md) instead of opening a public issue.

## Development setup

Requirements: Windows 10/11, [Rust](https://rustup.rs) (stable, MSVC toolchain), Node.js 20+, WebView2 (preinstalled on Windows 11).

```bash
git clone https://github.com/leotrinh/wagon-r.git
cd wagon-r
npm install
npm run tauri dev
```

Use a throwaway home while developing so your real sites are untouched:

```powershell
$env:WAGONR_HOME = "$env:TEMP\wagonr-dev"; npm run tauri dev
```

## Project layout

```
src/                 React UI (App.tsx = LAMP views, docker.tsx = Docker workspace, styles.css = design tokens, i18n.ts)
src-tauri/src/
  config.rs          settings + on-disk layout
  discovery.rs       finds installed binaries
  services.rs        config rendering + process lifecycle
  vhost.rs           auto <folder>.<tld> virtual hosts, hosts file
  ports.rs           port probes + owner lookup
  ssl.rs             mkcert certificates
  downloader.rs      official builds (catalog/catalog.json)
  dbimport.rs, mysqlimport.rs   MySQL data folder / live import
  rt.rs              Node.js / Python runtimes + shims
  docker.rs, dockerimport.rs    Docker workspace + import from Docker Desktop
  metrics.rs, autostart.rs, logs.rs, sites.rs, phpext.rs, tunnel.rs
  lib.rs             Tauri commands, tray, modules
src-tauri/tests/smoke.rs   real-service tests
scripts/release.ps1        publish a release (docs/deployment-guide.md)
```

## Tests

```bash
cd src-tauri
cargo test                       # unit tests
# real services on spare ports, downloads the stack once into .smoke/
set WAGONR_SMOKE_HOME=%CD%\..\.smoke
cargo test --test smoke -- --ignored --nocapture --test-threads=1
```

Please run `cargo test`, `npm run build` and, for service changes, the smoke tests before opening a PR.

## Pull requests

1. Fork and create a branch: `feat/short-name` or `fix/short-name`.
2. Keep PRs focused; describe what changed and how you tested it. Screenshots for UI changes.
3. Use [Conventional Commits](https://www.conventionalcommits.org) where you can (`feat:`, `fix:`, `docs:` …).
4. Add yourself to [CONTRIBUTORS.md](CONTRIBUTORS.md) in your first PR.

## Design

Dark-first, WCAG AA. Use the tokens in `src/styles.css` (Obsidian Slate `#0B0D10`, Charcoal Panel `#14171D`, Signal Emerald `#10B981` …), 1px hairline borders, no heavy shadows, JetBrains Mono for ports, domains, paths and logs.

## Updating server versions

Edit `src-tauri/catalog/catalog.json` (first entry per service is the default "Install stack" pick) and run the `a_install_stack` smoke test.
