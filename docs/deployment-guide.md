# Build & Release Guide

## Prerequisites

- Windows 10/11 x64, Node.js 20+, Rust stable (`rustup`), WebView2 (preinstalled on Windows 11).
- `npm install` once.

## Develop

```powershell
npx tauri dev                      # app with hot reload
cd src-tauri; cargo test --lib     # unit tests
$env:WAGONR_SMOKE_HOME="$PWD\..\.smoke"; cargo test --test smoke -- --ignored --nocapture   # real downloads
```

Use `WAGONR_HOME=<folder>` to run against a throwaway home; smoke tests use their own ports (e.g. MySQL 13317) so they never touch a running stack.

## Build the installer

```powershell
npx tauri build
# → src-tauri\target\release\bundle\nsis\Wagon R_<version>_x64-setup.exe
```

NSIS settings (`tauri.conf.json`): per-user install (`installMode: currentUser`), installer icon/header/sidebar from `src-tauri/installer/`. The uninstaller removes program files only; the data folder is kept.

## Release

1. Bump `version` in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and `package.json`.
2. `npx tauri build`.
3. Copy the installer to a name without spaces, e.g. `Wagon_R_0.1.0_x64-setup.exe`.
4. `gh release create v<version> <file> --repo leotrinh/wagon-r --title "Wagon R v<version>" --notes-file notes.md`.
5. The landing page links `https://github.com/leotrinh/wagon-r/releases/latest/download/<file>`; keep the file name pattern or update the landing page.

The installer is not code-signed yet: SmartScreen shows "More info → Run anyway". Mention this in the release notes.

## Landing page

Separate repo `leotrinh/ladipage-wagon-r`, deployed on Vercel (`wagonr.tinhtd.info`).
