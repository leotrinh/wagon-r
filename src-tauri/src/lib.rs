//! Wagon R — Local stack, zero drag. MIT © Leo.

pub mod config;
pub mod discovery;
pub mod downloader;
pub mod logs;
pub mod ports;
pub mod services;
pub mod vhost;

use config::Settings;
use discovery::Kind;
use serde::Serialize;
use std::sync::Mutex;
use tauri::{Emitter, Manager as _, State};

pub struct App {
    settings: Mutex<Settings>,
    manager: Mutex<services::Manager>,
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
            "stop" => m.stop(&s, k),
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
        let mut order: Vec<Kind> = s.start_all.iter().filter_map(|n| Kind::parse(n)).collect();
        order.sort_by_key(|k| match k { Kind::Php => 0, Kind::Mysql => 1, _ => 2 });
        order.into_iter().filter_map(|k| m.start(&s, k).err().map(|x| format!("{}: {x:#}", k.id()))).collect()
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
            let slot = match k { Kind::Apache => &mut s.versions.apache, Kind::Mysql => &mut s.versions.mysql, Kind::Php => &mut s.versions.php, Kind::Nginx => &mut s.versions.nginx };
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

#[tauri::command]
fn save_settings(app: State<App>, settings: Settings) -> R<()> {
    let mut cur = app.settings.lock().unwrap();
    let home = cur.home.clone();
    *cur = Settings { home, ..settings };
    cur.save().map_err(e)
}

#[tauri::command]
fn port_check(port: u16) -> ports::PortInfo {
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

#[tauri::command]
fn open_path(path: String) -> R<()> {
    std::process::Command::new("explorer").arg(path).spawn().map(|_| ()).map_err(e)
}

#[tauri::command]
fn config_test(app: State<App>, name: String) -> R<String> {
    let s = app.settings.lock().unwrap().clone();
    services::config_test(&s, kind(&name)?).map_err(e)
}

pub fn run() {
    let settings = Settings::load(&config::default_home()).expect("cannot create Wagon R home");
    tauri::Builder::default()
        .manage(App { settings: Mutex::new(settings), manager: Mutex::new(services::Manager::default()) })
        .invoke_handler(tauri::generate_handler![
            snapshot, service, start_all, stop_all, set_version, save_settings, port_check, reload_sites,
            sync_hosts, log_list, log_tail, log_clear, catalog, download, open_path, config_test
        ])
        .on_window_event(|w, ev| {
            if let tauri::WindowEvent::Destroyed = ev {
                let st = w.state::<App>();
                let s = st.settings.lock().unwrap().clone();
                st.manager.lock().unwrap().stop_all(&s);
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running Wagon R");
}
