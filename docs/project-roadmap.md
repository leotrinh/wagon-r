# Project Roadmap

## v0.1.0 — released

Install stack from official sources, services with Start All / tray / autostart, PHP version switch, auto `.test` vhosts + hosts sync, mkcert HTTPS, port-conflict detection, log viewer, Mailpit, MySQL data import, light/dark + EN/VI, About/donate.

## Since v0.1.0 (on `main`)

- [x] Data lives in the install folder; move old `%USERPROFILE%\WagonR` data
- [x] New site wizard (PHP, HTML, WordPress, Laravel, optional DB); per-site open folder / open DB (Adminer)
- [x] Config tab: user overrides for PHP / Apache / Nginx / MySQL, php.ini quick settings
- [x] PHP extension manager with auto-find (PECL, Xdebug, ionCube)
- [x] Active PHP + one-click switch, install more PHP versions in place
- [x] Port owner (program, PID, exe path), kill with confirmation, reveal folder, Windows reserved ranges, Tools → Ports
- [x] Cloudflare Tunnel: quick URL per site, own domain with tunnel + API token
- [x] Full-page Settings with sub menu
- [x] Single instance, splash screen, tray About, red Stop All

## Next

- [ ] Release v0.2.0 with the above
- [ ] Move startup toggles (autostart, Start All on launch, close to tray) and language into Settings → General
- [ ] Code signing and auto-update (Tauri updater)
- [ ] Verify on clean machines: hosts sync, mkcert CA trust, reserved-port release (admin prompts)
- [ ] Complete VI translations
- [ ] Cloudflare domain mode: test with a real account; optional Cloudflare Access protection
- [ ] Node.js / Python version manager
- [ ] PostgreSQL, MongoDB servers
