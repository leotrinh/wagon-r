//! Wagon R - Local stack, zero drag. MIT (c) Leo.

pub mod autostart;
pub mod config;
pub mod dbimport;
pub mod discovery;
pub mod docker;
pub mod dockerimport;
pub mod downloader;
pub mod logs;
pub mod rt;
pub mod metrics;
pub mod mysqlimport;
pub mod phpext;
pub mod ports;
pub mod services;
pub mod sites;
pub mod tunnel;
pub mod ssl;
pub mod vhost;
pub mod wslbridge;

use config::Settings;
use discovery::Kind;
use serde::Serialize;
use std::sync::Mutex;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager as _, State};

pub struct App {
    settings: Mutex<Settings>,
    manager: Mutex<services::Manager>,
    home_source: Mutex<config::HomeSource>,
}

type R<T> = Result<T, String>;
fn e<E: std::fmt::Display>(x: E) -> String {
    format!("{x:#}")
}

fn kind(k: &str) -> R<Kind> {
    Kind::parse(k).ok_or_else(|| format!("unknown service {k}"))
}

#[derive(Serialize)]
struct Snapshot {
    settings: Settings,
    home: String,
    www: String,
    services: Vec<services::Status>,
    installs: Vec<discovery::Install>,
    sites: Vec<vhost::Site>,
    /// Data found in the old default home that can be moved here.
    legacy: Option<String>,
    home_source: config::HomeSource,
    suggested_home: String,
    pointer_file: String,
}

#[tauri::command]
async fn snapshot(app: State<'_, App>) -> R<Snapshot> {
    let s = app.settings.lock().unwrap().clone();
    let mut m = app.manager.lock().unwrap();
    Ok(Snapshot {
        home: s.home.display().to_string(),
        www: s.www().display().to_string(),
        services: Kind::ALL.iter().map(|k| m.status(&s, *k)).collect(),
        installs: discovery::scan(&s),
        sites: vhost::scan(&s),
        legacy: legacy_data(&s).map(|p| p.display().to_string()),
        home_source: *app.home_source.lock().unwrap(),
        suggested_home: config::suggested_home().display().to_string(),
        pointer_file: config::pointer_file().display().to_string(),
        settings: s,
    })
}

#[tauri::command]
async fn service(app: tauri::AppHandle, name: String, action: String) -> R<()> {
    let k = kind(&name)?;
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = st.settings.lock().unwrap().clone();
        let mut m = st.manager.lock().unwrap();
        match action.as_str() {
            "start" => m.start(&s, k),
            "stop" => m.stop_user(&s, k),
            "restart" => m.restart(&s, k),
            _ => Err(anyhow::anyhow!("unknown action {action}")),
        }
        .map_err(e)
    })
    .await
    .map_err(e)?
}

/// Starts every configured service; returns per-service errors instead of failing fast.
#[tauri::command]
async fn start_all(app: tauri::AppHandle) -> R<Vec<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = st.settings.lock().unwrap().clone();
        let mut m = st.manager.lock().unwrap();
        // PHP first so the web server can reach FastCGI immediately.
        start_all_inner(&s, &mut m)
    })
    .await
    .map_err(e)
}

#[tauri::command]
async fn stop_all(app: tauri::AppHandle) -> R<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = st.settings.lock().unwrap().clone();
        st.manager.lock().unwrap().stop_all(&s);
    })
    .await
    .map_err(e)
}

#[tauri::command]
async fn set_version(app: tauri::AppHandle, name: String, version: String) -> R<()> {
    let k = kind(&name)?;
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = {
            let mut s = st.settings.lock().unwrap();
            let slot = match k { Kind::Apache => &mut s.versions.apache, Kind::Mysql => &mut s.versions.mysql, Kind::Php => &mut s.versions.php, Kind::Nginx => &mut s.versions.nginx, Kind::Redis => &mut s.versions.redis, Kind::Mailpit => &mut s.versions.mailpit, Kind::Postgres => &mut s.versions.postgres, Kind::Mongodb => &mut s.versions.mongodb };
            *slot = Some(version);
            s.save().map_err(e)?;
            s.clone()
        };
        let mut m = st.manager.lock().unwrap();
        if m.is_running(k) { m.restart(&s, k).map_err(e)?; }
        Ok(())
    })
    .await
    .map_err(e)?
}

// ---------------------------------------------------------------- Docker workspace

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> anyhow::Result<T> + Send + 'static) -> R<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(e)?.map_err(e)
}

fn docker_ep(app: &tauri::AppHandle) -> anyhow::Result<docker::Endpoint> {
    let saved = app.state::<App>().settings.lock().unwrap().docker_endpoint.clone();
    docker::resolve(&saved)
}

#[derive(Serialize)]
struct DockerState {
    /// Saved setting ("" = automatic).
    setting: String,
    overview: Option<docker::Overview>,
    error: Option<String>,
    /// WSL distros (only listed, never started) for "start an engine".
    distros: Vec<docker::Distro>,
}

#[tauri::command]
async fn docker_overview(app: tauri::AppHandle) -> R<DockerState> {
    blocking(move || {
        let setting = app.state::<App>().settings.lock().unwrap().docker_endpoint.clone();
        let r = docker_ep(&app).and_then(|ep| docker::overview(&ep));
        Ok(match r {
            Ok(o) => DockerState { setting, overview: Some(o), error: None, distros: vec![] },
            Err(err) => DockerState { setting, overview: None, error: Some(format!("{err:#}")), distros: docker::wsl_distros() },
        })
    }).await
}

#[tauri::command]
async fn docker_action(app: tauri::AppHandle, id: String, action: String) -> R<()> {
    blocking(move || docker::container_action(&docker_ep(&app)?, &id, &action)).await
}

#[tauri::command]
async fn docker_project(app: tauri::AppHandle, project: String, action: String) -> R<usize> {
    blocking(move || docker::project_action(&docker_ep(&app)?, &project, &action)).await
}

#[tauri::command]
async fn docker_logs(app: tauri::AppHandle, id: String, tail: u32) -> R<Vec<docker::LogLine>> {
    blocking(move || docker::logs(&docker_ep(&app)?, &id, tail)).await
}

#[tauri::command]
async fn docker_inspect(app: tauri::AppHandle, id: String) -> R<serde_json::Value> {
    blocking(move || docker::inspect(&docker_ep(&app)?, &id)).await
}

#[tauri::command]
async fn docker_stats(app: tauri::AppHandle, id: String) -> R<docker::Stats> {
    blocking(move || docker::stats(&docker_ep(&app)?, &id)).await
}

#[tauri::command]
async fn docker_remove(app: tauri::AppHandle, what: String, name: String) -> R<()> {
    blocking(move || docker::remove(&docker_ep(&app)?, &what, &name)).await
}

#[tauri::command]
async fn docker_pull(app: tauri::AppHandle, image: String) -> R<String> {
    blocking(move || docker::pull(&docker_ep(&app)?, image.trim())).await
}

#[tauri::command]
async fn docker_run(app: tauri::AppHandle, spec: docker::RunSpec) -> R<String> {
    blocking(move || docker::run(&docker_ep(&app)?, &spec)).await
}

#[tauri::command]
async fn docker_cli_state(app: tauri::AppHandle) -> R<docker::CliState> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    Ok(docker::cli_state(&s))
}

#[tauri::command]
async fn docker_cli_install(app: tauri::AppHandle, force: Option<bool>) -> R<String> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    blocking(move || docker::install_cli(&s, force.unwrap_or(false))).await
}

/// `docker compose <action>` for a folder (Compose up dialog) or a running project (its labels).
#[tauri::command]
async fn docker_compose(app: tauri::AppHandle, dir: String, files: String, project: String, action: String) -> R<String> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    blocking(move || docker::compose(&s, &docker_ep(&app)?, &dir, &files, &project, &action)).await
}

/// Import from Docker Desktop: target must be the WSL engine.
fn import_target(app: &tauri::AppHandle) -> anyhow::Result<docker::Endpoint> {
    let ep = docker_ep(app)?;
    if !matches!(ep, docker::Endpoint::Wsl(_)) { anyhow::bail!("wsl-needed: choose the Docker engine in WSL first (Engine page), then import"); }
    Ok(ep)
}

#[tauri::command]
async fn docker_import_scan(app: tauri::AppHandle) -> R<dockerimport::Scan> {
    blocking(move || {
        let s = dockerimport::Scan { installed: dockerimport::dd_cli().is_some(), running: dockerimport::dd_running(), ..Default::default() };
        if !s.installed || !s.running { return Ok(s); }
        dockerimport::scan(&import_target(&app)?)
    }).await
}

#[tauri::command]
async fn docker_import_volume(app: tauri::AppHandle, name: String) -> R<dockerimport::Copied> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    blocking(move || dockerimport::copy_volume(&s, &import_target(&app)?, &name)).await
}

#[tauri::command]
async fn docker_import_run(app: tauri::AppHandle, names: Vec<String>) -> R<()> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    blocking(move || dockerimport::start_job(s, import_target(&app)?, names)).await
}

#[tauri::command]
fn docker_import_job() -> dockerimport::Job { dockerimport::job() }

#[tauri::command]
fn docker_import_start_dd() -> R<()> { dockerimport::start_dd().map_err(e) }

#[tauri::command]
async fn docker_import_cleanup() -> R<()> { blocking(dockerimport::cleanup).await }

#[tauri::command]
fn docker_find_compose(dir: String) -> Option<String> { docker::find_compose_file(dir.trim()) }

#[tauri::command]
async fn docker_exec(app: tauri::AppHandle, id: String, line: String) -> R<docker::ExecOut> {
    blocking(move || docker::run_command(&docker_ep(&app)?, &id, &line)).await
}

#[tauri::command]
async fn docker_shell(app: tauri::AppHandle, id: String) -> R<()> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    blocking(move || docker::open_shell(&s, &docker_ep(&app)?, &id)).await
}

#[tauri::command]
async fn docker_ls(app: tauri::AppHandle, id: String, path: String) -> R<Vec<docker::FileEntry>> {
    blocking(move || docker::list_dir(&docker_ep(&app)?, &id, &path)).await
}

#[tauri::command]
async fn docker_cat(app: tauri::AppHandle, id: String, path: String) -> R<docker::FileText> {
    blocking(move || docker::read_file(&docker_ep(&app)?, &id, &path)).await
}

#[tauri::command]
async fn docker_download(app: tauri::AppHandle, id: String, path: String) -> R<String> {
    blocking(move || docker::download_file(&docker_ep(&app)?, &id, &path)).await
}

#[tauri::command]
async fn docker_upload(app: tauri::AppHandle, id: String, dir: String, name: String, data: Vec<u8>) -> R<()> {
    blocking(move || docker::upload_file(&docker_ep(&app)?, &id, &dir, &name, &data)).await
}

#[derive(Serialize)]
struct ShellState { distro: Option<String>, cli: bool, enabled: bool, on_path: bool, shims: String, wins: Option<String> }

/// Is `docker` in a Windows terminal the WSL engine? (shim written, shims on PATH, what wins first)
#[tauri::command]
async fn docker_shell_state(app: tauri::AppHandle) -> R<ShellState> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    blocking(move || Ok(ShellState {
        distro: s.docker_endpoint.strip_prefix("wsl:").map(String::from),
        cli: docker::cli_state(&s).docker.is_some(),
        enabled: s.docker_shim,
        on_path: rt::on_path(&s),
        shims: rt::shims(&s).display().to_string(),
        wins: rt::path_hit_pub(&s, "docker"),
    })).await
}

/// Turn the docker shim on/off; on also puts the shims folder on the user PATH (explicit click).
#[tauri::command]
async fn docker_shell_set(app: tauri::AppHandle, on: bool) -> R<()> {
    blocking(move || {
        let st = app.state::<App>();
        let s = { let mut g = st.settings.lock().unwrap(); g.docker_shim = on; g.save()?; g.clone() };
        rt::write_shims(&s)?;
        if on { rt::add_to_path(&s)?; }
        Ok(())
    }).await
}

#[tauri::command]
async fn docker_projects(app: tauri::AppHandle) -> R<Vec<docker::ProjectInfo>> {
    let reg = app.state::<App>().settings.lock().unwrap().docker_projects.clone();
    blocking(move || {
        let ctrs = docker_ep(&app).and_then(|ep| request_containers(&ep)).unwrap_or_default();
        Ok(docker::projects(&reg, &ctrs))
    }).await
}

fn request_containers(ep: &docker::Endpoint) -> anyhow::Result<Vec<docker::Ctr>> {
    let v = docker::request(ep, "GET", "/containers/json?all=1", None, std::time::Duration::from_secs(8))?;
    Ok(docker::parse_containers(&v.json()?))
}

/// Create a project folder (new compose file / Dockerfile) or adopt an existing one, and remember it.
#[tauri::command]
async fn docker_project_create(app: tauri::AppHandle, name: String, dir: String, mode: String, compose: String, dockerfile: String) -> R<docker::ProjectReg> {
    blocking(move || {
        let st = app.state::<App>();
        let root = st.settings.lock().unwrap().home.join("docker");
        let r = docker::project_create(&root, name.trim(), &dir, &mode, &compose, &dockerfile)?;
        let mut s = st.settings.lock().unwrap();
        s.docker_projects.retain(|p| p.name != r.name);
        s.docker_projects.push(r.clone());
        s.save()?;
        Ok(r)
    }).await
}

/// Forget a project (its folder, containers and volumes are not touched).
#[tauri::command]
fn docker_project_forget(app: State<App>, name: String) -> R<()> {
    let mut s = app.settings.lock().unwrap();
    s.docker_projects.retain(|p| p.name != name);
    s.save().map_err(e)
}

#[tauri::command]
fn docker_project_file(dir: String, file: String) -> R<Option<String>> { docker::project_file_get(&dir, &file).map_err(e) }

#[tauri::command]
fn docker_project_save(dir: String, file: String, text: String) -> R<()> { docker::project_file_set(&dir, &file, &text).map_err(e) }

#[derive(Serialize)]
struct DockerNumbers { df: Option<docker::DiskUse>, vm: Option<docker::VmStats> }

/// Disk use of Docker and, for a WSL engine, RAM / CPU / disk of the distro.
#[tauri::command]
async fn docker_numbers(app: tauri::AppHandle) -> R<DockerNumbers> {
    blocking(move || {
        let ep = docker_ep(&app)?;
        let vm = match &ep { docker::Endpoint::Wsl(d) => docker::wsl_stats(d).ok(), _ => None };
        Ok(DockerNumbers { df: docker::system_df(&ep).ok(), vm })
    }).await
}

#[tauri::command]
async fn docker_prune(app: tauri::AppHandle, what: String) -> R<u64> {
    blocking(move || docker::prune(&docker_ep(&app)?, &what)).await
}

#[tauri::command]
async fn docker_wsl_check(distro: String) -> R<docker::WslCheck> {
    blocking(move || docker::wsl_check(&distro)).await
}

/// Starts/stops dockerd inside a WSL distro; a successful start makes it the engine.
#[tauri::command]
async fn docker_wsl_engine(app: tauri::AppHandle, distro: String, start: bool) -> R<()> {
    blocking(move || {
        docker::wsl_engine(&distro, start)?;
        if start {
            let st = app.state::<App>();
            let mut s = st.settings.lock().unwrap();
            s.docker_endpoint = format!("wsl:{distro}");
            s.save()?;
            let _ = rt::write_shims(&s); // the docker shim follows the engine's distro
        }
        Ok(())
    }).await
}

/// Turns a workspace module on/off; at least one known module stays on.
#[tauri::command]
fn set_module(app: State<App>, id: String, on: bool) -> R<Vec<String>> {
    if !config::MODULES.contains(&id.as_str()) { return Err(format!("unknown module {id}")); }
    let mut s = app.settings.lock().unwrap();
    let mut m = s.modules.clone();
    m.retain(|x| x != &id);
    if on { m.push(id.clone()); }
    if !m.iter().any(|x| config::MODULES.contains(&x.as_str())) { return Err("at-least-one".into()); }
    s.modules = m.clone();
    s.save().map_err(e)?;
    Ok(m)
}

#[tauri::command]
async fn docker_set_endpoint(app: tauri::AppHandle, endpoint: String) -> R<()> {
    blocking(move || {
        let v = endpoint.trim().to_string();
        if !v.is_empty() && v != "auto" && docker::Endpoint::parse(&v).is_none() { anyhow::bail!("invalid endpoint {v:?}"); }
        let st = app.state::<App>();
        let mut s = st.settings.lock().unwrap();
        s.docker_endpoint = if v == "auto" { String::new() } else { v };
        s.save()
    }).await
}

#[tauri::command]
fn save_settings(app: State<App>, settings: Settings) -> R<()> {
    let mut cur = app.settings.lock().unwrap();
    let home = cur.home.clone();
    // the domain suffix changes only through set_tld (it rewrites vhosts, hosts and certs)
    let tld = cur.tld.clone();
    // modules and the Docker engine have their own commands (no stale overwrite from a form)
    let modules = cur.modules.clone();
    let docker_endpoint = cur.docker_endpoint.clone();
    let docker_shim = cur.docker_shim;
    let docker_projects = cur.docker_projects.clone();
    *cur = Settings { home, tld, modules, docker_endpoint, docker_shim, docker_projects, ..settings };
    cur.save().map_err(e)
}

#[tauri::command]
async fn port_check(port: u16) -> ports::PortInfo {
    tauri::async_runtime::spawn_blocking(move || ports::inspect(port)).await.unwrap_or(ports::PortInfo { port, free: true, pid: None, process: None, path: None, reserved: None, http: vec![] })
}
#[tauri::command]
async fn port_check_deep(port: u16) -> ports::PortInfo {
    tauri::async_runtime::spawn_blocking(move || ports::inspect_deep(port)).await.unwrap_or(ports::PortInfo { port, free: true, pid: None, process: None, path: None, reserved: None, http: vec![] })
}
#[tauri::command]
async fn stop_win_service(app: tauri::AppHandle, name: String, manual: bool) -> R<()> {
    tauri::async_runtime::spawn_blocking(move || ports::stop_service(&name, manual)).await.map_err(e)?.map_err(e)?;
    let _ = app.emit("services-changed", ());
    Ok(())
}
#[allow(dead_code)]
fn port_check_sync(port: u16) -> ports::PortInfo {
    ports::inspect(port)
}

/// Regenerates vhost files and reloads running web servers.
#[tauri::command]
async fn reload_sites(app: tauri::AppHandle) -> R<usize> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = st.settings.lock().unwrap().clone();
        let mut m = st.manager.lock().unwrap();
        for k in [Kind::Apache, Kind::Nginx] {
            if m.is_running(k) { m.restart(&s, k).map_err(e)?; }
        }
        Ok(vhost::scan(&s).len())
    })
    .await
    .map_err(e)?
}

fn legacy_data(s: &Settings) -> Option<std::path::PathBuf> {
    let old = config::legacy_home();
    let fresh = !s.bin().read_dir().map(|mut d| d.next().is_some()).unwrap_or(false);
    (old != s.home && fresh && Settings::file(&old).exists()).then_some(old)
}

/// Move the data of the old home (C:\Users\<you>\WagonR) into the current home.
/// The old folder is kept, renamed to WagonR.moved.
#[tauri::command]
async fn move_legacy(app: tauri::AppHandle) -> R<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = st.settings.lock().unwrap().clone();
        let old = legacy_data(&s).ok_or("nothing to move")?;
        st.manager.lock().unwrap().stop_all(&s);
        let mut done = 0u64;
        dbimport::copy_dir(&old, &s.home, &mut done, &|_| {}).map_err(e)?;
        let mut moved = old.clone().into_os_string();
        moved.push(".moved");
        let moved = std::path::PathBuf::from(moved);
        let renamed = std::fs::rename(&old, &moved).is_ok();
        let mut ns = Settings::load(&s.home).map_err(e)?;
        if ns.www.as_ref().map(|w| w.starts_with(&old)).unwrap_or(false) { ns.www = None; }
        ns.save().map_err(e)?;
        *st.settings.lock().unwrap() = ns;
        let _ = app.emit("services-changed", ());
        Ok(if renamed { moved.display().to_string() } else { old.display().to_string() })
    })
    .await
    .map_err(e)?
}
fn restart_if_running(app: &tauri::AppHandle, k: Kind) -> R<()> {
    let st = app.state::<App>();
    let s = st.settings.lock().unwrap().clone();
    let mut m = st.manager.lock().unwrap();
    if m.is_running(k) { m.restart(&s, k).map_err(e)?; }
    drop(m);
    let _ = app.emit("services-changed", ());
    Ok(())
}

#[tauri::command]
async fn php_exts(app: tauri::AppHandle) -> R<Vec<phpext::Ext>> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || -> R<Vec<phpext::Ext>> {
        let i = phpext::selected(&s).map_err(e)?;
        Ok(phpext::list(&s, &i))
    }).await.map_err(e)?
}

#[tauri::command]
async fn php_ext_set(app: tauri::AppHandle, name: String, on: bool) -> R<()> {
    tauri::async_runtime::spawn_blocking(move || {
        {
            let st = app.state::<App>();
            let mut s = st.settings.lock().unwrap();
            phpext::set(&mut s, &name, on);
            s.save().map_err(e)?;
        }
        restart_if_running(&app, Kind::Php)
    }).await.map_err(e)?
}

/// Finds, downloads and enables an extension; returns `php -m` style proof.
#[tauri::command]
async fn php_ext_install(app: tauri::AppHandle, name: String) -> R<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = st.settings.lock().unwrap().clone();
        let i = phpext::selected(&s).map_err(e)?;
        let a2 = app.clone();
        let url = phpext::install(&s, &i, &name, |m| { let _ = a2.emit("ext-step", m.to_string()); }).map_err(e)?;
        let s2 = {
            let mut g = st.settings.lock().unwrap();
            phpext::set(&mut g, &name, true);
            g.save().map_err(e)?;
            g.clone()
        };
        let (mods, err) = phpext::loaded_modules(&s2, &i).map_err(e)?;
        if !mods.iter().any(|m| m == phpext::loaded_name(&name)) {
            let mut g = st.settings.lock().unwrap();
            phpext::set(&mut g, &name, false);
            let _ = g.save();
            return Err(format!("{name} was downloaded but PHP could not load it: {}", err.trim()));
        }
        restart_if_running(&app, Kind::Php)?;
        Ok(url)
    }).await.map_err(e)?
}

#[derive(Serialize)]
struct ConfFiles { user_path: String, user_text: String, generated_path: String, generated_text: String }

#[tauri::command]
async fn conf_get(app: tauri::AppHandle, name: String) -> R<ConfFiles> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || -> R<ConfFiles> {
        let k = Kind::parse(&name).ok_or("unknown service")?;
        let u = services::user_file(&s, k).map_err(e)?;
        let g = services::generated_file(&s, k).ok();
        Ok(ConfFiles {
            user_text: std::fs::read_to_string(&u).unwrap_or_default(),
            user_path: u.display().to_string(),
            generated_text: g.as_ref().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_else(|| "(not installed)".into()),
            generated_path: g.map(|p| p.display().to_string()).unwrap_or_default(),
        })
    }).await.map_err(e)?
}

/// Saves the user file, checks the result where the server has a checker, restarts if running.
#[tauri::command]
async fn conf_save(app: tauri::AppHandle, name: String, text: String) -> R<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.state::<App>().settings.lock().unwrap().clone();
        let k = Kind::parse(&name).ok_or("unknown service")?;
        let u = services::user_file(&s, k).map_err(e)?;
        let old = std::fs::read_to_string(&u).unwrap_or_default();
        std::fs::write(&u, text.replace("\r\n", "\n")).map_err(e)?;
        if matches!(k, Kind::Apache | Kind::Nginx) && discovery::selected(&s, k).is_some() {
            if let Err(err) = services::config_test(&s, k) {
                let _ = std::fs::write(&u, old);
                return Err(format!("Not saved, the config test failed: {err}"));
            }
        }
        restart_if_running(&app, k)?;
        Ok(u.display().to_string())
    }).await.map_err(e)?
}
#[tauri::command]
async fn kill_pid(app: tauri::AppHandle, pid: u32) -> R<()> {
    tauri::async_runtime::spawn_blocking(move || ports::kill(pid)).await.map_err(e)?.map_err(e)?;
    let _ = app.emit("services-changed", ());
    Ok(())
}

#[tauri::command]
async fn reset_reserved_ports() -> R<()> {
    tauri::async_runtime::spawn_blocking(ports::reset_reserved).await.map_err(e)?.map_err(e)
}

#[tauri::command]
fn reveal_path(path: String) -> R<()> {
    std::process::Command::new("explorer").arg(format!("/select,{path}")).spawn().map(|_| ()).map_err(e)
}

/// Every TCP port something listens on, with its owner (for Tools > Ports).
#[tauri::command]
async fn list_listeners() -> R<Vec<ports::PortInfo>> {
    tauri::async_runtime::spawn_blocking(|| ports::listeners()).await.map_err(e)
}

#[tauri::command]
fn tunnel_status(app: tauri::AppHandle) -> tunnel::TunnelStatus {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    tunnel::status(&s)
}

#[tauri::command]
async fn tunnel_verify(app: tauri::AppHandle) -> R<String> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || tunnel::verify(&s)).await.map_err(e)?.map_err(e)
}

#[tauri::command]
async fn site_share(app: tauri::AppHandle, site: String, domain: String) -> R<tunnel::Share> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || tunnel::share(&s, &site, &domain)).await.map_err(e)?.map_err(e)
}

#[tauri::command]
async fn site_unshare(app: tauri::AppHandle, site: String) -> R<()> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || tunnel::unshare(&s, &site)).await.map_err(e)
}

/// Choose (or change) Home. mode "use": point to that folder as it is (existing
/// Wagon R data there is kept, an empty folder starts fresh). mode "move": copy the
/// current Home into it first. The old folder is never deleted.
#[tauri::command]
async fn set_home(app: tauri::AppHandle, path: String, mode: String) -> R<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let new = std::path::PathBuf::from(path.trim());
        if !new.is_absolute() { return Err("choose a full path, e.g. D:\\WagonR".to_string()); }
        if !config::user_dir(&new) { return Err("pick a folder of your own (not Program Files, AppData or Windows)".into()); }
        let st = app.state::<App>();
        let s = st.settings.lock().unwrap().clone();
        let unset = *st.home_source.lock().unwrap() == config::HomeSource::Unset;
        st.manager.lock().unwrap().stop_all(&s);
        sites::stop_db_manager();
        tunnel::stop_all();
        std::fs::create_dir_all(&new).map_err(e)?;
        if mode == "move" && !unset && new != s.home {
            if new.starts_with(&s.home) { return Err("the new folder is inside the current Home".into()); }
            let mut done = 0u64;
            dbimport::copy_dir(&s.home, &new, &mut done, &|_| {}).map_err(e)?;
        }
        config::write_pointer(&new).map_err(e)?;
        let mut ns = Settings::load(&new).map_err(e)?;
        if unset && !Settings::file(&new).exists() { ns.theme = s.theme.clone(); ns.lang = s.lang.clone(); }
        if ns.www.as_ref().map(|w| w.starts_with(&s.home)).unwrap_or(false) { ns.www = None; }
        ns.ensure_layout().map_err(e)?;
        ns.save().map_err(e)?;
        *st.settings.lock().unwrap() = ns;
        *st.home_source.lock().unwrap() = config::HomeSource::Pointer;
        if unset { let _ = std::fs::remove_dir_all(&s.home); }
        let _ = app.emit("services-changed", ());
        Ok(new.display().to_string())
    })
    .await
    .map_err(e)?
}

#[tauri::command]
async fn mysql_sources() -> Vec<mysqlimport::Found> {
    tauri::async_runtime::spawn_blocking(mysqlimport::detect).await.unwrap_or_default()
}

#[tauri::command]
async fn mysql_source_dbs(app: tauri::AppHandle, src: mysqlimport::Source) -> R<Vec<String>> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || mysqlimport::list(&s, &src)).await.map_err(e)?.map_err(e)
}

#[tauri::command]
async fn mysql_import(app: tauri::AppHandle, src: mysqlimport::Source, dbs: Vec<String>, replace: bool) -> R<Vec<mysqlimport::Outcome>> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    let a = app.clone();
    tauri::async_runtime::spawn_blocking(move || mysqlimport::import(&s, &src, &dbs, replace, |m| { let _ = a.emit("import-step", m); }))
        .await.map_err(e)?.map_err(e)
}

#[derive(Serialize)]
struct TldResult { tld: String, sites: usize, hosts: String, ssl: bool }

/// Changes the local development domain (e.g. "wgt" → blog.wgt) for every site:
/// regenerates vhosts (restarts Apache/Nginx if running), re-issues the HTTPS
/// certificate, rewrites Wagon R's block in the hosts file and stops shares.
#[tauri::command]
async fn set_tld(app: tauri::AppHandle, tld: String) -> R<TldResult> {
    tauri::async_runtime::spawn_blocking(move || {
        let tld = tld.trim().trim_start_matches('.').to_lowercase();
        config::check_tld(&tld).map_err(e)?;
        let st = app.state::<App>();
        let s = { let mut cur = st.settings.lock().unwrap(); cur.tld = tld.clone(); cur.save().map_err(e)?; cur.clone() };
        tunnel::stop_all();
        let mut ssl_ok = false;
        if s.ssl { ssl::issue(&s).map_err(e)?; ssl_ok = true; }
        {
            let mut m = st.manager.lock().unwrap();
            for k in [Kind::Apache, Kind::Nginx] { if m.is_running(k) { m.restart(&s, k).map_err(e)?; } }
        }
        let sites = vhost::scan(&s);
        let hosts = match vhost::apply_hosts(&s, &sites) {
            Ok(true) => "updated".to_string(),
            Ok(false) => "unchanged".to_string(),
            Err(x) => format!("not updated: {x}"),
        };
        let _ = app.emit("services-changed", ());
        Ok(TldResult { tld, sites: sites.len(), hosts, ssl: ssl_ok })
    })
    .await
    .map_err(e)?
}

/// RAM/CPU of each running service and of the machine (polled by the dashboard).
#[tauri::command]
async fn metrics(app: tauri::AppHandle) -> metrics::Metrics {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let roots: Vec<(String, Vec<u32>)> = {
            let mut m = st.manager.lock().unwrap();
            Kind::ALL.iter().filter_map(|k| { let p = m.pids(*k); if p.is_empty() { return None; } Some((serde_json::to_value(k).ok()?.as_str()?.to_string(), p)) }).collect()
        };
        metrics::sample(&roots)
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
async fn rt_state(app: tauri::AppHandle) -> rt::State {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || rt::state(&s)).await.unwrap()
}

#[tauri::command]
async fn rt_available(lang: String) -> R<Vec<rt::Available>> {
    tauri::async_runtime::spawn_blocking(move || rt::available(&lang).map_err(e)).await.map_err(e)?
}

/// Install a runtime version; the first one installed becomes active.
#[tauri::command]
async fn rt_install(app: tauri::AppHandle, lang: String, version: String) -> R<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.state::<App>().settings.lock().unwrap().clone();
        let (a2, v) = (app.clone(), format!("{lang}-{version}"));
        rt::install(&s, &lang, &version, move |done, total| {
            if done % (1 << 20) < 262_144 || done == total {
                let _ = a2.emit("download-progress", Progress { version: v.clone(), done, total });
            }
        }).map_err(e)?;
        let st = app.state::<App>();
        let mut cur = st.settings.lock().unwrap();
        let slot = if lang == "node" { &mut cur.runtimes.node } else { &mut cur.runtimes.python };
        if slot.is_none() { *slot = Some(version); }
        cur.save().map_err(e)?;
        rt::write_shims(&cur).map_err(e)
    }).await.map_err(e)?
}

#[tauri::command]
fn rt_use(app: State<App>, lang: String, version: String) -> R<()> {
    let mut cur = app.settings.lock().unwrap();
    if !rt::installed(&cur, &lang).contains(&version) { return Err(format!("{lang} {version} is not installed")); }
    if lang == "node" { cur.runtimes.node = Some(version) } else { cur.runtimes.python = Some(version) }
    cur.save().map_err(e)?;
    rt::write_shims(&cur).map_err(e)
}

#[tauri::command]
fn rt_remove(app: State<App>, lang: String, version: String) -> R<()> {
    let mut cur = app.settings.lock().unwrap();
    rt::remove(&cur, &lang, &version).map_err(e)?;
    let slot = if lang == "node" { &mut cur.runtimes.node } else { &mut cur.runtimes.python };
    if slot.as_deref() == Some(version.as_str()) { *slot = None; }
    cur.save().map_err(e)?;
    rt::write_shims(&cur).map_err(e)
}

#[tauri::command]
fn rt_add_path(app: State<App>) -> R<()> {
    let s = app.settings.lock().unwrap().clone();
    rt::write_shims(&s).map_err(e)?;
    rt::add_to_path(&s).map_err(e)
}

#[tauri::command]
async fn list_dbs(app: tauri::AppHandle) -> R<Vec<String>> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || sites::list_dbs(&s)).await.map_err(e)
}

#[tauri::command]
async fn open_db(app: tauri::AppHandle, db: Option<String>) -> R<String> {
    let s = app.state::<App>().settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || sites::db_manager(&s, db.as_deref())).await.map_err(e)?.map_err(e)
}

#[tauri::command]
async fn create_site(app: tauri::AppHandle, site: sites::NewSite) -> R<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = st.settings.lock().unwrap().clone();
        let a2 = app.clone();
        let domain = sites::create(&s, &site, |m| { let _ = a2.emit("site-step", m.to_string()); }).map_err(e)?;
        let mut m = st.manager.lock().unwrap();
        for k in [Kind::Apache, Kind::Nginx] {
            if m.is_running(k) { m.restart(&s, k).map_err(e)?; }
        }
        Ok(domain)
    })
    .await
    .map_err(e)?
}

#[tauri::command]
async fn sync_hosts(app: tauri::AppHandle) -> R<bool> {
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.state::<App>().settings.lock().unwrap().clone();
        vhost::apply_hosts(&s, &vhost::scan(&s)).map_err(e)
    })
    .await
    .map_err(e)?
}

#[tauri::command]
fn log_list(app: State<App>) -> Vec<logs::LogFile> {
    logs::list(&app.settings.lock().unwrap())
}

#[tauri::command]
fn log_tail(app: State<App>, name: String, lines: usize) -> R<Vec<String>> {
    logs::tail(&app.settings.lock().unwrap(), &name, lines).map_err(e)
}

#[tauri::command]
fn log_clear(app: State<App>, name: String) -> R<()> {
    logs::clear(&app.settings.lock().unwrap(), &name).map_err(e)
}

#[tauri::command]
fn catalog() -> Vec<downloader::Entry> {
    downloader::catalog()
}

#[derive(Clone, Serialize)]
struct Progress {
    version: String,
    done: u64,
    total: u64,
}

#[tauri::command]
async fn download(app: tauri::AppHandle, entry: downloader::Entry) -> R<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.state::<App>().settings.lock().unwrap().clone();
        let v = entry.version.clone();
        let a2 = app.clone();
        downloader::install(&s, &entry, move |done, total| {
            if done % (1 << 20) < 262_144 || done == total {
                let _ = a2.emit("download-progress", Progress { version: v.clone(), done, total });
            }
        })
        .map(|p| p.display().to_string())
        .map_err(e)
    })
    .await
    .map_err(e)?
}

/// Opens an http(s) link in the default browser (anchors do nothing inside the webview).
/// HTTP status of every site (Sites page "status" column).
#[tauri::command]
async fn site_probe(app: tauri::AppHandle) -> Vec<vhost::Probe> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = st.settings.lock().unwrap().clone();
        let mut m = st.manager.lock().unwrap();
        let port = if m.is_running(Kind::Apache) || (m.is_running(Kind::Nginx) && services::nginx_is_main()) { s.ports.http } else if m.is_running(Kind::Nginx) { s.ports.nginx } else { return vec![] };
        drop(m);
        vhost::probe(&vhost::scan(&s), port)
    }).await.unwrap_or_default()
}

/// Opens a terminal in a folder: Windows Terminal when present, else cmd.
#[tauri::command]
fn open_terminal(path: String) -> R<()> {
    let p = std::path::PathBuf::from(&path);
    if !p.is_dir() { return Err(format!("{path} is not a folder")); }
    let wt = std::process::Command::new("wt").args(["-d", &path]).spawn();
    if wt.is_ok() { return Ok(()); }
    std::process::Command::new("cmd").args(["/C", "start", "", "cmd", "/K", "cd", "/d"]).arg(&path).spawn().map(|_| ()).map_err(e)
}

/// Opens a folder in VS Code (or Cursor), else in Explorer.
#[tauri::command]
fn open_editor(path: String) -> R<String> {
    for ed in ["code", "cursor"] {
        let ok = ports::quiet(&mut std::process::Command::new("cmd")).args(["/C", ed]).arg(&path).status().map(|s| s.success()).unwrap_or(false);
        if ok { return Ok(ed.into()); }
    }
    std::process::Command::new("explorer").arg(&path).spawn().map_err(e)?;
    Ok("explorer".into())
}

/// Import a project that lives elsewhere: link it into www as <name> (directory junction, no admin).
#[tauri::command]
fn site_link(app: State<App>, path: String, name: String) -> R<String> {
    let s = app.settings.lock().unwrap().clone();
    let src = std::path::PathBuf::from(path.trim());
    if !src.is_dir() { return Err(format!("{} is not a folder", src.display())); }
    let name = name.trim().to_lowercase();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("name: use letters, digits, - or _".into());
    }
    let dst = s.www().join(&name);
    if dst.exists() { return Err(format!("{name} already exists in www")); }
    if src.starts_with(s.www()) { return Err("that folder is already inside www".into()); }
    let out = ports::quiet(&mut std::process::Command::new("cmd")).args(["/C", "mklink", "/J"]).arg(&dst).arg(&src).output().map_err(e)?;
    if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()); }
    Ok(format!("{name}.{}", s.tld))
}

/// Remove a site: a linked project only loses its link; a real folder goes to the Recycle Bin.
#[tauri::command]
async fn site_delete(app: tauri::AppHandle, name: String) -> R<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = st.settings.lock().unwrap().clone();
        let site = vhost::scan(&s).into_iter().find(|x| x.name == name).ok_or("site not found")?;
        if site.linked {
            std::fs::remove_dir(&site.dir).map_err(e)?;
        } else {
            let p = site.dir.display().to_string().replace('\'', "''");
            let cmd = format!("Add-Type -AssemblyName Microsoft.VisualBasic; [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory('{p}','OnlyErrorDialogs','SendToRecycleBin')");
            let out = ports::quiet(&mut std::process::Command::new("powershell")).args(["-NoProfile", "-Command", &cmd]).output().map_err(e)?;
            if site.dir.exists() { return Err(format!("could not move it to the Recycle Bin: {}", String::from_utf8_lossy(&out.stderr).trim())); }
        }
        {
            let mut g = st.settings.lock().unwrap();
            g.aliases.remove(&name);
            g.save().map_err(e)?;
        }
        let s = st.settings.lock().unwrap().clone();
        let mut m = st.manager.lock().unwrap();
        for k in [Kind::Apache, Kind::Nginx] { if m.is_running(k) { let _ = m.restart(&s, k); } }
        let _ = app.emit("services-changed", ());
        Ok(if site.linked { "link removed (the project folder is untouched)".into() } else { "moved to the Recycle Bin".into() })
    }).await.map_err(e)?
}

/// Domain mapping: set the extra domains of one site, then reload the web servers.
#[tauri::command]
async fn site_aliases(app: tauri::AppHandle, name: String, aliases: Vec<String>) -> R<Vec<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let mut list: Vec<String> = aliases.iter().map(|a| a.trim().to_lowercase()).filter(|a| !a.is_empty()).collect();
        list.dedup();
        if let Some(bad) = list.iter().find(|a| !vhost::valid_domain(a)) { return Err(format!("not a valid domain: {bad}")); }
        let s = {
            let mut g = st.settings.lock().unwrap();
            let taken: Vec<String> = vhost::scan(&g).into_iter().filter(|x| x.name != name).flat_map(|x| x.all_domains()).collect();
            if let Some(d) = list.iter().find(|a| taken.contains(a)) { return Err(format!("{d} is already used by another site")); }
            if list.is_empty() { g.aliases.remove(&name); } else { g.aliases.insert(name.clone(), list.clone()); }
            g.save().map_err(e)?;
            g.clone()
        };
        let mut m = st.manager.lock().unwrap();
        for k in [Kind::Apache, Kind::Nginx] { if m.is_running(k) { m.restart(&s, k).map_err(e)?; } }
        let _ = app.emit("services-changed", ());
        Ok(list)
    }).await.map_err(e)?
}

#[tauri::command]
fn open_url(url: String) -> R<()> {
    if !(url.starts_with("http://") || url.starts_with("https://")) || url.contains('"') { return Err("not a web link".into()); }
    std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", &url]).spawn().map(|_| ()).map_err(e)
}

#[tauri::command]
fn open_path(path: String) -> R<()> {
    std::process::Command::new("explorer").arg(path).spawn().map(|_| ()).map_err(e)
}

#[tauri::command]
fn config_test(app: State<App>, name: String) -> R<String> {
    let s = app.settings.lock().unwrap().clone();
    services::config_test(&s, kind(&name)?).map_err(e)
}

/// Downloads the recommended build of every service that is not installed yet.
#[tauri::command]
async fn install_missing(app: tauri::AppHandle) -> R<Vec<String>> {
    tauri::async_runtime::spawn_blocking(move || {
        let s = app.state::<App>().settings.lock().unwrap().clone();
        let mut done = vec![];
        for entry in downloader::missing_defaults(&s) {
            let v = entry.version.clone();
            let a2 = app.clone();
            let _ = app.emit("install-step", &v);
            downloader::install(&s, &entry, move |d, t| {
                if d % (1 << 20) < 262_144 || d == t {
                    let _ = a2.emit("download-progress", Progress { version: v.clone(), done: d, total: t });
                }
            })
            .map_err(|x| format!("{}: {x:#}", entry.version))?;
            done.push(entry.version);
        }
        Ok(done)
    })
    .await
    .map_err(e)?
}

#[tauri::command]
fn missing(app: State<App>) -> Vec<downloader::Entry> {
    downloader::missing_defaults(&app.settings.lock().unwrap())
}

#[tauri::command]
fn ssl_status(app: State<App>) -> ssl::SslStatus {
    ssl::status(&app.settings.lock().unwrap())
}

/// Downloads mkcert, trusts Wagon R's CA, issues a cert, turns SSL on and restarts web servers.
#[tauri::command]
async fn ssl_enable(app: tauri::AppHandle, trust: bool) -> R<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = st.settings.lock().unwrap().clone();
        ssl::download_mkcert(&s).map_err(e)?;
        if trust { ssl::trust(&s).map_err(e)?; }
        ssl::issue(&s).map_err(e)?;
        let s = { let mut cur = st.settings.lock().unwrap(); cur.ssl = true; cur.save().map_err(e)?; cur.clone() };
        let mut m = st.manager.lock().unwrap();
        for k in [Kind::Apache, Kind::Nginx] { if m.is_running(k) { m.restart(&s, k).map_err(e)?; } }
        Ok(())
    })
    .await
    .map_err(e)?
}

#[tauri::command]
async fn ssl_disable(app: tauri::AppHandle) -> R<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = { let mut cur = st.settings.lock().unwrap(); cur.ssl = false; cur.save().map_err(e)?; cur.clone() };
        let mut m = st.manager.lock().unwrap();
        for k in [Kind::Apache, Kind::Nginx] { if m.is_running(k) { m.restart(&s, k).map_err(e)?; } }
        Ok(())
    })
    .await
    .map_err(e)?
}

#[tauri::command]
fn autostart_get() -> bool {
    autostart::enabled()
}

#[tauri::command]
fn autostart_set(on: bool) -> R<()> {
    autostart::set(on).map_err(e)
}

#[tauri::command]
fn import_inspect(app: State<App>, path: String) -> R<dbimport::Plan> {
    dbimport::inspect(&app.settings.lock().unwrap(), std::path::Path::new(&path)).map_err(e)
}

#[tauri::command]
async fn import_run(app: tauri::AppHandle, path: String) -> R<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<App>();
        let s = st.settings.lock().unwrap().clone();
        let mut m = st.manager.lock().unwrap();
        let was = m.is_running(Kind::Mysql);
        if was { m.stop(&s, Kind::Mysql).map_err(e)?; }
        let a2 = app.clone();
        let r = dbimport::import(&s, std::path::Path::new(&path), &move |d| {
            if d % (16 << 20) < (1 << 20) { let _ = a2.emit("import-progress", d); }
        });
        if was || r.is_ok() { m.start(&s, Kind::Mysql).map_err(|x| format!("copied, but MySQL did not start: {x:#} (see mysql_error.log)"))?; }
        r.map(|p| p.display().to_string()).map_err(e)
    })
    .await
    .map_err(e)?
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn quit(app: &tauri::AppHandle) {
    let st = app.state::<App>();
    let s = st.settings.lock().unwrap().clone();
    st.manager.lock().unwrap().stop_all(&s); sites::stop_db_manager(); tunnel::stop_all();
    app.exit(0);
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Open Wagon R", true, None::<&str>)?;
    let start = MenuItem::with_id(app, "start_all", "Start All", true, None::<&str>)?;
    let stop = MenuItem::with_id(app, "stop_all", "Stop All", true, None::<&str>)?;
    let www = MenuItem::with_id(app, "www", "Open www folder", true, None::<&str>)?;
    let about = MenuItem::with_id(app, "about", "About Wagon R", true, None::<&str>)?;
    let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&show, &start, &stop, &sep, &www, &PredefinedMenuItem::separator(app)?, &about, &quit_i])?;
    let mut b = TrayIconBuilder::with_id("main").tooltip("Wagon R - Local stack, zero drag").menu(&menu).show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() { b = b.icon(icon.clone()); }
    b.on_menu_event(|app, ev| match ev.id().as_ref() {
        "show" => show_main(app),
        "start_all" | "stop_all" => {
            let app = app.clone();
            let id = ev.id().as_ref().to_string();
            std::thread::spawn(move || {
                let st = app.state::<App>();
                let s = st.settings.lock().unwrap().clone();
                let mut m = st.manager.lock().unwrap();
                if id == "stop_all" { m.stop_all(&s); } else { start_all_inner(&s, &mut m); }
                let _ = app.emit("services-changed", ());
            });
        }
        "www" => { let s = app.state::<App>().settings.lock().unwrap().www(); let _ = std::process::Command::new("explorer").arg(s).spawn(); }
        "about" => { show_main(app); let _ = app.emit("show-about", ()); }
        "quit" => quit(app),
        _ => {}
    })
    .on_tray_icon_event(|tray, ev| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
            show_main(tray.app_handle());
        }
    })
    .build(app)?;
    Ok(())
}

fn start_all_inner(s: &Settings, m: &mut services::Manager) -> Vec<String> {
    let mut order: Vec<Kind> = s.start_all.iter().filter_map(|n| Kind::parse(n)).collect();
    order.sort_by_key(|k| match k { Kind::Php => 0, Kind::Mysql | Kind::Postgres | Kind::Mongodb | Kind::Redis | Kind::Mailpit => 1, _ => 2 });
    order.into_iter().filter_map(|k| m.start(s, k).err().map(|x| format!("{}: {x:#}", k.id()))).collect()
}

pub fn run() {
    let (home, source) = config::resolve_home();
    let settings = Settings::load(&home).expect("cannot create Wagon R home");
    let minimized = std::env::args().any(|a| a == "--minimized");
    let mut builder = tauri::Builder::default();
    // one Wagon R at a time: a second launch just brings the running one to front.
    // WAGONR_SECOND_INSTANCE=1 together with its own WAGONR_HOME (tests) skips it.
    if std::env::var_os("WAGONR_SECOND_INSTANCE").is_none() || std::env::var_os("WAGONR_HOME").is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)));
    }
    builder
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(App { settings: Mutex::new(settings), manager: Mutex::new(services::Manager::default()), home_source: Mutex::new(source) })
        .invoke_handler(tauri::generate_handler![
            snapshot, service, start_all, stop_all, set_version, save_settings, port_check, reload_sites,
            sync_hosts, log_list, log_tail, log_clear, catalog, download, open_path, config_test,
            install_missing, missing, ssl_status, ssl_enable, ssl_disable, autostart_get, autostart_set,
            import_inspect, import_run, create_site, list_dbs, open_db, move_legacy, set_home, open_url, site_probe, open_terminal, open_editor, site_link, site_delete, site_aliases, set_tld, metrics, rt_state, rt_available, rt_install, rt_use, rt_remove, rt_add_path, mysql_sources, mysql_source_dbs, mysql_import, kill_pid, reset_reserved_ports, port_check_deep, stop_win_service, reveal_path, list_listeners, tunnel_status, tunnel_verify, site_share, site_unshare, php_exts, php_ext_set, php_ext_install, conf_get, conf_save,
            docker_overview, docker_action, docker_project, docker_logs, docker_inspect, docker_stats, docker_remove, docker_prune, docker_wsl_check, docker_wsl_engine, docker_set_endpoint, set_module, docker_pull, docker_run, docker_cli_state, docker_cli_install, docker_compose, docker_find_compose, docker_import_scan, docker_import_volume, docker_import_run, docker_import_job, docker_import_start_dd, docker_import_cleanup,
            docker_exec, docker_shell, docker_ls, docker_cat, docker_download, docker_upload, docker_shell_state, docker_shell_set,
            docker_projects, docker_project_create, docker_project_forget, docker_project_file, docker_project_save, docker_numbers
        ])
        .setup(move |app| {
            build_tray(app)?;
            if minimized {
                if let Some(w) = app.get_webview_window("main") { let _ = w.hide(); }
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let st = handle.state::<App>();
                let s = st.settings.lock().unwrap().clone();
                if s.start_all_on_launch && s.modules.iter().any(|m| m == "lamp") {
                    let mut m = st.manager.lock().unwrap();
                    let _ = start_all_inner(&s, &mut m);
                    let _ = handle.emit("services-changed", ());
                }
            });
            Ok(())
        })
        .on_window_event(|w, ev| match ev {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                let close_to_tray = w.state::<App>().settings.lock().unwrap().close_to_tray;
                if close_to_tray { api.prevent_close(); let _ = w.hide(); } else { quit(w.app_handle()); }
            }
            _ => {}
        })
        .run(tauri::generate_context!())
        .expect("error while running Wagon R");
}
