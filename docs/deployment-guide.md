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

The app version lives in `src-tauri/tauri.conf.json` and `src-tauri/Cargo.toml` (+ `Cargo.lock`), and is shown in `src-tauri/installer/ABOUT.txt`. `package.json` keeps its own unrelated version.

1. Bump the version in those files and commit on `main`.
2. Build with the updater signing key (minisign; the public key is `plugins.updater.pubkey` in `tauri.conf.json`):
   ```powershell
   $env:TAURI_SIGNING_PRIVATE_KEY = "$env:USERPROFILE\.tauri\wagon-r.key"
   $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""
   npx tauri build      # → Wagon R_<version>_x64-setup.exe + .sig
   ```
3. `powershell -File scripts\release.ps1 -Notes notes.md` — see the script header for what it uploads (versioned installer, a stable-name installer for the website, `latest.json` for the in-app updater) and the checks it runs.
4. The landing page links `https://github.com/leotrinh/wagon-r/releases/latest/download/Wagon_R_x64-setup.exe`; keep that name or update the landing page.

Losing the signing key means existing installs can no longer verify updates; keep it backed up outside the repo.

The installer is not code-signed yet: SmartScreen shows "More info → Run anyway". Mention this in the release notes.

## Landing page

Separate repo `leotrinh/ladipage-wagon-r`, deployed on Vercel (`wagonr.tinhtd.info`).
