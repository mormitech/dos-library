//! DOSlib: finds your DOS games, offers open-source remakes and source ports
//! that run them natively, and starts everything else in DOSBox.

pub mod catalog;
pub mod discover;
pub mod engines;
pub mod fsx;
pub mod library;
pub mod platform;
pub mod scan;
pub mod settings;
pub mod update;

use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};

use catalog::{Catalog, DOSBOX};
use discover::Candidate;
use library::{Env, Row};
use platform::Platform;
use scan::Found;
use settings::Settings;

/// The app's folders used to be named after its old identifier. Move what is in them to the new
/// folder, keeping anything already there (the web view may have started a new one).
pub fn move_old_folder(old: &std::path::Path, new: &std::path::Path) {
    if !old.is_dir() || old == new {
        return;
    }
    if !new.exists() {
        if std::fs::rename(old, new).is_ok() {
            return;
        }
    }
    let _ = std::fs::create_dir_all(new);
    if let Ok(entries) = std::fs::read_dir(old) {
        for e in entries.flatten() {
            let to = new.join(e.file_name());
            if !to.exists() {
                let _ = std::fs::rename(e.path(), to);
            }
        }
    }
    let _ = std::fs::remove_dir(old);
}

struct App {
    catalog: Catalog,
    settings: Mutex<Settings>,
    settings_file: PathBuf,
    home: PathBuf,
    data: PathBuf,
    found: Mutex<Vec<Found>>,
}

impl App {
    fn env(&self) -> Env {
        Env::new(Platform::current(), self.home.clone(), &self.data, &self.settings.lock().unwrap())
    }

    fn found(&self, key: &str) -> Result<Found, String> {
        self.found.lock().unwrap().iter().find(|f| f.key == key).cloned().ok_or_else(|| format!("unknown game {key}"))
    }

    /// The catalog with the engine updates installed on this computer.
    fn cat(&self) -> Catalog {
        let env = self.env();
        engines::overlay(&self.catalog, &env.engines_dir, env.platform)
    }

    fn rows(&self) -> Vec<Row> {
        let (env, cat) = (self.env(), self.cat());
        self.found.lock().unwrap().iter().map(|f| library::row(&env, &cat, f)).collect()
    }
}

#[derive(Serialize, Clone)]
struct LogLine {
    key: String,
    line: String,
}

fn logger(app: &AppHandle, key: &str) -> impl Fn(&str) + Send + Sync + 'static {
    let app = app.clone();
    let key = key.to_string();
    move |line: &str| {
        let _ = app.emit("log", LogLine { key: key.clone(), line: line.to_string() });
    }
}

#[derive(Serialize)]
struct Info {
    platform: Platform,
    last_root: Option<String>,
    engines_dir: String,
    games_dir: String,
    remakes: usize,
    speeds: Vec<(String, String)>,
}

#[tauri::command]
fn info(app: State<App>) -> Info {
    let env = app.env();
    Info {
        platform: env.platform,
        last_root: app.settings.lock().unwrap().last_root.clone(),
        engines_dir: env.engines_dir.to_string_lossy().into_owned(),
        games_dir: env.games_dir.to_string_lossy().into_owned(),
        remakes: app.catalog.games.iter().filter(|g| !g.is_dosbox_only()).count(),
        speeds: library::SPEEDS.iter().map(|s| (s.0.to_string(), s.1.to_string())).collect(),
    }
}

#[tauri::command]
async fn check_update(handle: AppHandle) -> Result<Option<update::Update>, String> {
    let current = handle.package_info().version.to_string();
    tauri::async_runtime::spawn_blocking(move || update::check(&current)).await.map_err(|e| e.to_string())?
}

/// Windows: download the new installer and start it, then quit so it can replace the files. Mac: replace the app and start the new one.
#[tauri::command]
async fn apply_update(handle: AppHandle, app: State<'_, App>, update: update::Update) -> Result<(), String> {
    let dir = app.data.join("update");
    tauri::async_runtime::spawn_blocking(move || update::download_and_run(&update, &dir)).await.map_err(|e| e.to_string())??;
    handle.exit(0);
    Ok(())
}

#[tauri::command]
async fn discover(app: State<'_, App>) -> Result<Vec<Candidate>, String> {
    Ok(discover::discover(&app.home, Platform::current(), &app.catalog))
}

#[tauri::command]
async fn scan(app: State<'_, App>, root: String) -> Result<Vec<Row>, String> {
    let path = PathBuf::from(&root);
    if !path.is_dir() {
        return Err(format!("Can't read the folder {root}"));
    }
    *app.found.lock().unwrap() = scan::scan(&path, &app.catalog);
    {
        let mut s = app.settings.lock().unwrap();
        s.last_root = Some(root);
        let _ = s.save(&app.settings_file);
    }
    Ok(app.rows())
}

#[tauri::command]
async fn refresh(app: State<'_, App>) -> Result<Vec<Row>, String> {
    Ok(app.rows())
}

#[tauri::command]
async fn install(handle: AppHandle, app: State<'_, App>, key: String, engine: String) -> Result<Row, String> {
    let f = app.found(&key)?;
    let env = app.env();
    let cat = app.cat();
    let log = logger(&handle, &key);
    let f2 = f.clone();
    tauri::async_runtime::spawn_blocking(move || library::install(&env, &cat, &f2, &engine, &log)).await.map_err(|e| e.to_string())??;
    Ok(library::row(&app.env(), &app.cat(), &f))
}

/// Ask the release pages of a game's engines (DOSBox too) for newer versions; pre-releases count for the engines in `beta`.
#[tauri::command]
async fn check_engines(app: State<'_, App>, key: String, beta: Vec<String>) -> Result<Vec<engines::Check>, String> {
    let f = app.found(&key)?;
    let (env, cat) = (app.env(), app.cat());
    tauri::async_runtime::spawn_blocking(move || {
        let ids: Vec<String> = library::row(&env, &cat, &f).engines.into_iter().map(|v| v.id).collect();
        std::thread::scope(|s| {
            let jobs: Vec<_> = ids.iter().map(|id| s.spawn(|| engines::check(&env, &cat, id, beta.contains(id)))).collect();
            jobs.into_iter().filter_map(|j| j.join().ok()).collect()
        })
    })
    .await
    .map_err(|e| e.to_string())
}

/// The versions of one engine that can be installed, and the installed one.
#[tauri::command]
async fn engine_versions(app: State<'_, App>, key: String, engine: String, beta: bool) -> Result<engines::Check, String> {
    let f = app.found(&key)?;
    let (env, cat) = (app.env(), app.cat());
    tauri::async_runtime::spawn_blocking(move || {
        if !library::row(&env, &cat, &f).engines.iter().any(|v| v.id == engine) {
            return Err(format!("{engine} doesn't run this game"));
        }
        Ok(engines::check(&env, &cat, &engine, beta))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Install a release of an engine: the newest, or the `version` the user chose.
#[tauri::command]
async fn update_engine(handle: AppHandle, app: State<'_, App>, key: String, engine: String, version: Option<String>, beta: bool) -> Result<(), String> {
    let f = app.found(&key)?;
    let (env, cat) = (app.env(), app.cat());
    let found = app.found.lock().unwrap().clone();
    let log = logger(&handle, &key);
    tauri::async_runtime::spawn_blocking(move || {
        if !library::row(&env, &cat, &f).engines.iter().any(|v| v.id == engine) {
            return Err(format!("{engine} doesn't run this game"));
        }
        let new = engines::choose(engines::available(cat.engine(&engine), env.platform, beta, engines::on_beta(&env.engines_dir, &engine))?, version.as_deref())?;
        library::upgrade(&env, &cat, &found, &engine, &new, &log)?;
        // The game's own data, if this engine is new for it
        if engine != DOSBOX {
            library::install(&env, &engines::overlay(&cat, &env.engines_dir, env.platform), &f, &engine, &log)?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// `screen` is the screen size in pixels, for engines that take a resolution.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn play(
    handle: AppHandle,
    app: State<'_, App>,
    key: String,
    engine: String,
    index: usize,
    options: BTreeMap<String, serde_json::Value>,
    screen: (u32, u32),
) -> Result<(), String> {
    let f = app.found(&key)?;
    let env = app.env();
    let log = logger(&handle, &key);
    let mut extra = BTreeMap::new();
    extra.insert("screen_width".to_string(), screen.0.to_string());
    extra.insert("screen_height".to_string(), screen.1.to_string());
    let start = library::prepare_play(&env, &app.cat(), &f, &engine, index, &options, &extra, &log)?;
    library::spawn(start, log)
}

#[tauri::command]
async fn play_dos(handle: AppHandle, app: State<'_, App>, key: String, program: String, speed: String) -> Result<(), String> {
    let f = app.found(&key)?;
    let env = app.env();
    let cat = app.cat();
    let log = logger(&handle, &key);
    let dosbox = tauri::async_runtime::spawn_blocking(move || library::ensure_engine(&env, &cat, DOSBOX, &log))
        .await
        .map_err(|e| e.to_string())??;
    library::spawn(library::dosbox_start(dosbox, &f, &program, &speed), logger(&handle, &key))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // Remember where the window was, its size, and whether it was maximized or full screen
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED
                        | tauri_plugin_window_state::StateFlags::FULLSCREEN,
                )
                .build(),
        )
        .setup(|app| {
            let home = app.path().home_dir()?;
            let data = app.path().app_local_data_dir()?;
            let settings_file = app.path().app_config_dir()?.join("settings.json");
            for dir in [app.path().app_local_data_dir()?, app.path().app_config_dir()?] {
                if let Some(parent) = dir.parent() {
                    move_old_folder(&parent.join("com.mormitech.doslibrary"), &dir);
                }
            }
            let settings = Settings::load(&settings_file);
            app.manage(App {
                catalog: Catalog::builtin(),
                settings: Mutex::new(settings),
                settings_file,
                home,
                data,
                found: Mutex::new(Vec::new()),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![info, check_update, apply_update, discover, scan, refresh, install, check_engines, engine_versions, update_engine, play, play_dos])
        .run(tauri::generate_context!())
        .expect("error while running DOSlib");
}

#[cfg(test)]
mod tests {
    use super::move_old_folder;
    use std::fs;

    #[test]
    fn old_folder_moves_to_the_new_name() {
        let t = tempfile::tempdir().unwrap();
        let (old, new) = (t.path().join("com.mormitech.doslibrary"), t.path().join("doslib"));
        fs::create_dir_all(old.join("Engines/x")).unwrap();
        fs::write(old.join("settings.json"), b"{}").unwrap();
        move_old_folder(&old, &new);
        assert!(new.join("settings.json").exists() && new.join("Engines/x").is_dir() && !old.exists());

        // The new folder was already started (by the web view): its files stay, the rest is moved in
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("settings.json"), b"old").unwrap();
        fs::write(old.join("more.txt"), b"m").unwrap();
        move_old_folder(&old, &new);
        assert_eq!(fs::read(new.join("settings.json")).unwrap(), b"{}");
        assert!(new.join("more.txt").exists());
    }
}
