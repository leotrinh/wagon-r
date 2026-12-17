# Project Roadmap

Release notes for each version: [GitHub Releases](https://github.com/leotrinh/wagon-r/releases).

## Shipped

- [x] Install stack from official sources; services with Start All / tray / autostart; PHP version switch; auto vhosts + hosts sync; mkcert HTTPS; port-conflict detection; log viewer; Mailpit; light/dark + EN/VI
- [x] New site wizard (PHP, HTML, WordPress, Laravel, optional DB); Adminer per site
- [x] Config overrides for PHP / Apache / Nginx / MySQL; PHP extension manager (PECL, Xdebug, ionCube)
- [x] Home folder chosen once, movable from Settings → General
- [x] Cloudflare Tunnel: quick URL per site, own domain with tunnel + API token
- [x] PostgreSQL, MongoDB; Node.js / Python version manager; live MySQL import; Dashboard with RAM/CPU
- [x] Auto-update with signed update packages (About → Check for updates)
- [x] Modules (Settings → Modules & Plugins): LAMP default, Docker opt-in
- [x] Docker workspace without Docker Desktop: engine in WSL, compose projects, containers/images/volumes/networks, terminal, files, `docker` shim, import named volumes from Docker Desktop

## Next

- [ ] Code-signed installer (no SmartScreen warning)
- [ ] Docker: named-pipe relay for tools that need `npipe:` (VS Code Dev Containers, Testcontainers)
- [ ] Docker: verify pipe / TCP / Kiri endpoints, multi-service compose, pull progress and cancel
- [ ] Verify on clean machines: hosts sync, mkcert CA trust, reserved-port release (admin prompts), Nginx on 443
- [ ] Complete VI translations
- [ ] Cloudflare domain mode: test with a real account; optional Cloudflare Access protection
