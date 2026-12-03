# Code Standards

## General

- Keep Wagon R standalone: never read, copy or depend on another stack's files or binaries. Download only official builds and record the URL in `catalog/catalog.json` or the module that resolves it.
- Never overwrite user files: generated files are rendered from `Settings`; user changes go to `user.*` override files created once.
- Destructive or elevated actions (kill a process, hosts file, reserved ports, data move) must be explicit user actions with confirmation or a clear label.

## Rust (`src-tauri/src`)

- One module per concern; a `//!` header explains what the module does.
- Errors: `anyhow::Result` inside modules; commands return `R<T>` (`Result<T, String>`) via `map_err(e)`.
- Blocking work (downloads, process spawn, netstat, Cloudflare API) runs in `tauri::async_runtime::spawn_blocking`.
- Spawned processes use `CREATE_NO_WINDOW` (`quiet()` helpers).
- Parsing of tool output (netstat, netsh, php -i, cloudflared) lives in small pure functions with unit tests.
- `Settings` fields use `#[serde(default)]` so old `wagon-r.json` files keep loading.
- Format with `cargo fmt`; no new warnings in `cargo test --lib`.

## TypeScript / React (`src`)

- Function components and hooks; state per view; `run(key, fn, okText)` wraps every command (busy flag, toast, refresh).
- Every user-visible string goes through `t()` and gets a VI entry in `i18n.ts` (no duplicate keys — TypeScript rejects them).
- Use design tokens (`var(--accent)`, `--border`, `--warn`, `--err`…) — never colors that only work in one theme.
- Accessible controls: `aria-label` on icon buttons, `role` on custom radios/dialogs, focus visible, Esc closes dialogs/settings.

## Git

- Author identity: `leotrinh <tinhtd.info@gmail.com>` (git global config). Never invent author emails.
- Conventional commits: `feat:`, `fix:`, `docs:`, `chore:`.
- Smoke-test homes and caches (`.smoke/`) are not committed.
