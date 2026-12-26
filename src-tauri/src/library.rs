//! The library: game states, installing engines and game data, starting games.

use serde::Serialize;
use std::collections::BTreeMap;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::catalog::{Catalog, Engine, EngineBuild, Game, GameOption, Kind, Launch, Step, DOSBOX};
use crate::engines::{self, Release};
use crate::fsx::{self, find_ci, names};
use crate::platform::Platform;
use crate::scan::{executables, Found};
use crate::settings::Settings;

/// Where things live on this computer.
#[derive(Debug, Clone)]
pub struct Env {
    pub platform: Platform,
    pub home: PathBuf,
    pub engines_dir: PathBuf,
    pub games_dir: PathBuf,
    pub temp: PathBuf,
    pub engine_paths: BTreeMap<String, String>,
}

impl Env {
    pub fn new(platform: Platform, home: PathBuf, data: &Path, s: &Settings) -> Self {
        Env {
            platform,
            engines_dir: s.engines_dir(&home, data, platform),
            games_dir: s.games_dir(&home, data, platform),
            home,
            temp: std::env::temp_dir(),
            engine_paths: s.engine_paths.clone(),
        }
    }

    /// Folder (or, for a macOS single binary, file) of a downloaded engine.
    pub fn engine_base(&self, id: &str, b: Option<&EngineBuild>) -> PathBuf {
        match (self.platform, b) {
            (Platform::MacOS, Some(b)) => join(&self.engines_dir, b.dest.as_deref().unwrap_or(id)),
            _ => self.engines_dir.join(id),
        }
    }

    pub fn engine_exe(&self, id: &str, b: Option<&EngineBuild>) -> PathBuf {
        let base = self.engine_base(id, b);
        match b {
            Some(b) if self.platform == Platform::MacOS && b.kind == Kind::Bin => base,
            Some(b) => match &b.exe {
                Some(e) if !e.is_empty() => join(&base, e),
                _ => base,
            },
            None => base,
        }
    }

    /// The engine's executable if it is installed: a path from the settings,
    /// the downloaded copy, or a system-wide install.
    pub fn installed_engine(&self, id: &str, e: &Engine) -> Option<PathBuf> {
        if let Some(p) = self.engine_paths.get(id) {
            let p = PathBuf::from(expand_home(p, &self.home));
            if p.exists() {
                return Some(p);
            }
        }
        let own = self.engine_exe(id, e.build(self.platform));
        if own.exists() {
            return Some(own);
        }
        for s in e.system.get(self.platform.key()).into_iter().flatten() {
            let s = expand_home(s, &self.home);
            if s.contains('/') || s.contains('\\') {
                let p = PathBuf::from(&s);
                if p.exists() {
                    return Some(p);
                }
            } else if let Some(p) = fsx::which(&s) {
                return Some(p);
            }
        }
        None
    }
}

fn expand_home(s: &str, home: &Path) -> String {
    let s = s.replace("{home}", &home.to_string_lossy());
    match s.strip_prefix("~/") {
        Some(rest) => home.join(rest).to_string_lossy().into_owned(),
        None => s,
    }
}

/// Join a catalog path that uses `/` onto a base folder.
fn join(base: &Path, rel: &str) -> PathBuf {
    let mut p = base.to_path_buf();
    for part in rel.split('/').filter(|s| !s.is_empty()) {
        p.push(part);
    }
    p
}

/// The values catalog templates can use for one game.
#[derive(Debug, Clone)]
pub struct Ctx {
    vars: BTreeMap<String, String>,
    /// Entry names of the game's copy (or of the original folder before it's copied).
    list: Vec<String>,
    pub game_dir: PathBuf,
    pub root: PathBuf,
    pub data_dir: PathBuf,
    pub source: PathBuf,
}

impl Ctx {
    /// `game` is the game as set up for the chosen engine (`None` for DOSBox or an unknown folder);
    /// `extra` adds more template values, such as the screen size.
    pub fn new(env: &Env, cat: &Catalog, f: &Found, game: Option<&Game>, extra: &BTreeMap<String, String>) -> Self {
        let root = env.games_dir.join(&f.slug);
        let game_dir = match game.and_then(|g| g.sub.as_ref()) {
            Some(sub) => root.join(sub),
            None => root.clone(),
        };
        let mut vars = BTreeMap::new();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        vars.insert("home".to_string(), s(&env.home));
        vars.insert("game".to_string(), s(&game_dir));
        vars.insert("root".to_string(), s(&root));
        vars.insert("source".to_string(), s(&f.src));
        vars.insert("engines".to_string(), s(&env.engines_dir));
        if let Some(g) = game {
            let e = cat.engine(&g.engine);
            let b = e.build(env.platform);
            vars.insert("engine".to_string(), s(&env.engine_base(&g.engine, b)));
            vars.insert("exe".to_string(), s(&env.engine_exe(&g.engine, b)));
        }
        for (k, v) in extra {
            vars.insert(k.clone(), v.clone());
        }
        let copied = names(&game_dir);
        let list = if copied.is_empty() { f.src_list.clone() } else { copied };
        let mut c = Ctx { vars, list, game_dir: game_dir.clone(), root, data_dir: game_dir.clone(), source: f.src.clone() };
        if let Some(d) = game.and_then(|g| g.data_dir.as_ref()).and_then(|d| d.get(env.platform)) {
            c.data_dir = PathBuf::from(c.expand(d));
        }
        c.vars.insert("data".to_string(), c.data_dir.to_string_lossy().into_owned());
        c
    }

    /// Fill in `{home}`, `{engines}`, `{engine}`, `{exe}`, `{game}`, `{root}`, `{data}`, `{source}`,
    /// extra values such as `{screen_width}`, and `{file:NAME}` (NAME found case-insensitively
    /// in the game folder).
    pub fn expand(&self, s: &str) -> String {
        let mut out = String::new();
        let mut rest = s;
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            let Some(len) = rest[start..].find('}') else {
                out.push_str(&rest[start..]);
                return out;
            };
            let key = &rest[start + 1..start + len];
            if let Some(name) = key.strip_prefix("file:") {
                let real = find_ci(&self.list, name).cloned().unwrap_or_else(|| name.to_string());
                out.push_str(&self.game_dir.join(real).to_string_lossy());
            } else if let Some(v) = self.vars.get(key) {
                out.push_str(v);
            } else {
                out.push_str(&rest[start..=start + len]);
            }
            rest = &rest[start + len + 1..];
        }
        out.push_str(rest);
        out
    }

    pub fn path(&self, s: &str) -> PathBuf {
        let e = self.expand(s);
        if cfg!(windows) {
            PathBuf::from(e.replace('/', "\\"))
        } else {
            PathBuf::from(e)
        }
    }

    pub fn has(&self, name: &str) -> bool {
        find_ci(&self.list, name).is_some()
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Ready to play.
    Play,
    /// Engine or data missing; Install gets them.
    Install,
    /// No download for this platform; get the engine from its project page.
    Manual,
    /// The game's own files are incomplete.
    Bad,
}

/// One way to play a game: DOSBox or a remake engine.
#[derive(Debug, Clone, Serialize)]
pub struct EngineView {
    pub id: String,
    pub name: String,
    pub page: String,
    pub dosbox: bool,
    pub state: State,
    /// Labels of the Play buttons.
    pub launches: Vec<String>,
    pub notes: Vec<String>,
    pub options: Vec<GameOption>,
}

/// What the interface shows for one game.
#[derive(Debug, Clone, Serialize)]
pub struct Row {
    pub key: String,
    pub game_id: Option<String>,
    pub title: String,
    pub folder: String,
    pub sub: Option<String>,
    /// DOSBox first (when the folder has a DOS program), then the game's engines.
    pub engines: Vec<EngineView>,
    /// The engine to select when the user hasn't chosen one.
    pub default_engine: String,
    /// DOS programs in the folder, for DOSBox.
    pub executables: Vec<String>,
    pub dos: Option<String>,
    pub source: String,
}

pub fn launches(g: &Game, c: &Ctx) -> Vec<Launch> {
    let v: Vec<Launch> = if g.launch.is_empty() { vec![Launch::default()] } else { g.launch.clone() };
    let v: Vec<Launch> = v.into_iter().filter(|l| l.when_file.as_ref().is_none_or(|f| c.has(f))).collect();
    if v.is_empty() {
        vec![Launch::default()]
    } else {
        v
    }
}

fn dosbox_view(env: &Env, cat: &Catalog) -> EngineView {
    let e = cat.engine(DOSBOX);
    EngineView {
        id: DOSBOX.into(),
        name: "DOSBox".into(),
        page: e.page.clone(),
        dosbox: true,
        state: if env.installed_engine(DOSBOX, e).is_some() { State::Play } else { State::Install },
        launches: vec![],
        notes: vec![],
        options: vec![],
    }
}

/// Does the program know this parameter? Its file has the name in it, up to the `=`. (The version doesn't tell: it can be the user's own build.)
fn knows(program: &Path, arg: &str) -> bool {
    let name = &arg.as_bytes()[..arg.find('=').map_or(arg.len(), |i| i + 1)];
    std::fs::read(program).is_ok_and(|b| b.windows(name.len()).any(|w| w == name))
}

/// An option that starts another program is only offered when the installed engine has that program.
fn offered(o: &GameOption, engine: Option<&Path>) -> bool {
    match o {
        GameOption::Bool { exe: Some(x), .. } => engine.is_some_and(|e| e.with_file_name(x).exists()),
        _ => true,
    }
}

/// The state of a game with one remake engine (`g` is the game as set up for it).
pub fn engine_view(env: &Env, cat: &Catalog, f: &Found, g: &Game) -> EngineView {
    let c = Ctx::new(env, cat, f, Some(g), &BTreeMap::new());
    let e = cat.engine(&g.engine);
    let build = e.build(env.platform);
    let engine = env.installed_engine(&g.engine, e);
    let has_data = !names(&c.game_dir).is_empty();
    let data_ok = has_data && g.ready.iter().all(|r| c.path(r).exists());
    let incomplete = !g.need.iter().all(|n| find_ci(&f.src_list, n).is_some());
    let manual = engine.is_none() && build.is_none_or(|b| b.kind == Kind::Manual);
    let packed = g.pklite.as_ref().is_some_and(|p| fsx::is_pklite(&c.path(&format!("{{file:{p}}}"))));

    let state = if incomplete {
        State::Bad
    } else if manual {
        State::Manual
    } else if engine.is_some() && data_ok {
        State::Play
    } else {
        State::Install
    };

    let mut notes = Vec::new();
    if state == State::Bad {
        notes.push(g.need_msg.clone().unwrap_or_else(|| "Some of the game's files are missing.".into()));
    }
    if packed {
        let p = g.pklite.as_deref().unwrap_or_default();
        notes.push(format!("{p} is PKLITE-compressed: unpack it (for example with deark) before the remake can read it, or play it in DOSBox."));
    }
    if let Some(w) = &g.warn {
        notes.push(w.clone());
    }
    if g.pick && state == State::Play {
        notes.push(format!("On first start, choose this folder: {}", c.game_dir.display()));
    }
    if state == State::Manual {
        notes.push(format!("No direct download of {} for {}; DOSBox works meanwhile.", e.name, env.platform.name()));
    }
    EngineView {
        id: g.engine.clone(),
        name: e.name.clone(),
        page: e.page.clone(),
        dosbox: false,
        state,
        launches: launches(g, &c).into_iter().map(|l| l.label.unwrap_or_else(|| "Play".into())).collect(),
        notes,
        options: g.options.iter().filter(|o| offered(o, engine.as_deref())).cloned().collect(),
    }
}

pub fn row(env: &Env, cat: &Catalog, f: &Found) -> Row {
    let execs = executables(&f.src_list);
    let game = f.game.map(|i| &cat.games[i]);
    let mut engines = Vec::new();
    if !execs.is_empty() || game.is_some_and(|g| g.is_dosbox_only()) {
        engines.push(dosbox_view(env, cat));
    }
    if let Some(g) = game.filter(|g| !g.is_dosbox_only()) {
        for id in g.engine_ids() {
            if let Some(v) = g.with_engine(id) {
                engines.push(engine_view(env, cat, f, &v));
            }
        }
    }
    let default_engine = game.filter(|g| !g.is_dosbox_only()).map_or(DOSBOX.to_string(), |g| g.engine.clone());
    Row {
        key: f.key.clone(),
        game_id: game.map(|g| g.id.clone()),
        title: game.map_or_else(|| f.folder.clone(), |g| g.title.clone()),
        folder: f.folder.clone(),
        sub: game.and_then(|g| g.sub.clone()),
        engines,
        default_engine,
        dos: game.and_then(|g| g.dos.as_ref()).and_then(|d| find_ci(&execs, d).cloned()).or_else(|| execs.first().cloned()),
        executables: execs,
        source: f.src.to_string_lossy().into_owned(),
    }
}

/// The game as set up for the chosen engine.
pub fn game_for(cat: &Catalog, f: &Found, engine: &str) -> Result<Game, String> {
    let g = f.game.map(|i| &cat.games[i]).ok_or("not a known game")?;
    g.with_engine(engine).ok_or_else(|| format!("{} doesn't run {}", engine, g.title))
}

pub type Log<'a> = &'a (dyn Fn(&str) + Sync);

/// Run catalog steps.
pub fn run_steps(env: &Env, cat: &Catalog, g: Option<&Game>, c: &Ctx, steps: &[Step], log: Log) -> Result<(), String> {
    for s in steps {
        if s.platform.as_ref().is_some_and(|p| p != env.platform.key()) {
            continue;
        }
        let from = s.from.as_deref().map(|x| c.path(x)).unwrap_or_else(|| c.game_dir.clone());
        if let Some(re) = &s.copy_match {
            let to = c.path(s.to.as_deref().ok_or("copy_match needs `to`")?);
            let n = fsx::copy_match(&from, re, &to)?;
            log(&format!("Copied {n} files to {}", to.display()));
        } else if let Some(dirs) = &s.copy_dirs {
            let to = c.path(s.to.as_deref().ok_or("copy_dirs needs `to`")?);
            let n = fsx::copy_dirs(&from, dirs, &to)?;
            log(&format!("Copied {n} files to {}", to.display()));
        } else if let Some(file) = &s.copy_file {
            let src = c.path(file);
            let to = c.path(s.to.as_deref().ok_or("copy_file needs `to`")?);
            if let Some(d) = to.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            std::fs::copy(&src, &to).map_err(|e| format!("{}: {e}", src.display()))?;
        } else if s.sign == Some(true) {
            if env.platform == Platform::MacOS {
                if let Some(g) = g {
                    let base = env.engine_base(&g.engine, cat.engine(&g.engine).build(env.platform));
                    run_script(env, &format!("export PATH=/usr/bin:/bin:$PATH\ncodesign --force --deep -s - {}\n", q(env, &base.to_string_lossy())), log)?;
                }
            }
        } else if let Some(p) = &s.patch_lines {
            let set: Vec<(usize, String)> = p.set.iter().filter_map(|(k, v)| k.parse().ok().map(|k| (k, v.clone()))).collect();
            fsx::patch_lines(&c.path(&p.dir), &p.files, &set)?;
        } else if let Some(w) = &s.write_ini {
            let set: Vec<(String, String, String)> =
                w.set.iter().flat_map(|(sec, kv)| kv.iter().map(move |(k, v)| (sec.clone(), k.clone(), c.expand(v)))).collect();
            let file = w.file.get(env.platform).ok_or("write_ini has no file for this platform")?;
            fsx::write_ini(&c.path(file), &set)?;
        }
    }
    Ok(())
}

/// Copy the game's files to its own folder in the games-data folder, once.
pub fn copy_data(env: &Env, cat: &Catalog, f: &Found, g: &Game, log: Log) -> Result<(), String> {
    let c = Ctx::new(env, cat, f, Some(g), &BTreeMap::new());
    if c.root.exists() {
        return Ok(());
    }
    log(&format!("Copying game data to {}…", c.root.display()));
    match &g.copy {
        Some(steps) => {
            std::fs::create_dir_all(&c.root).map_err(|e| e.to_string())?;
            run_steps(env, cat, Some(g), &c, steps, log)
        }
        None => {
            // A game in a sub-folder: copy the whole matched folder so the sub-folder comes along.
            let src = if g.sub.is_some() { f.src.parent().unwrap_or(&f.src).to_path_buf() } else { f.src.clone() };
            fsx::copy_tree(&src, &c.root).map(|_| ()).map_err(|e| e.to_string())
        }
    }
}

/// Install what the chosen engine needs: the engine itself and, for a remake, the game's data.
pub fn install(env: &Env, cat: &Catalog, f: &Found, engine: &str, log: Log) -> Result<(), String> {
    if engine == DOSBOX {
        ensure_engine(env, cat, DOSBOX, log)?;
        log("Ready.");
        return Ok(());
    }
    let g = game_for(cat, f, engine)?;
    ensure_engine(env, cat, &g.engine, log)?;
    copy_data(env, cat, f, &g, log)?;
    if !g.setup.is_empty() {
        log("Setting up…");
        run_steps(env, cat, Some(&g), &Ctx::new(env, cat, f, Some(&g), &BTreeMap::new()), &g.setup, log)?;
    }
    log("Ready.");
    Ok(())
}

pub fn ensure_engine(env: &Env, cat: &Catalog, id: &str, log: Log) -> Result<PathBuf, String> {
    let e = cat.engine(id);
    if let Some(p) = env.installed_engine(id, e) {
        return Ok(p);
    }
    let b = e.build(env.platform).filter(|b| b.kind != Kind::Manual).ok_or_else(|| format!("No download of {} for {}: get it from {}", e.name, env.platform.name(), e.page))?;
    run_script(env, &engine_script(env, id, e, b)?, log)?;
    let exe = env.installed_engine(id, e).ok_or_else(|| format!("{} was downloaded but its program wasn't found", e.name))?;
    if let Some(r) = engines::known(b) {
        let had = engines::load(&env.engines_dir).remove(id).filter(|x| x.url == r.url).unwrap_or_default();
        let _ = engines::remember(&env.engines_dir, id, Release { at: engines::now(), pinned: had.pinned, beta: had.beta, ..r });
    }
    Ok(exe)
}

/// Install another release of an engine in place of the installed one, and set up the games that use it again.
/// If anything goes wrong the old one stays.
pub fn upgrade(env: &Env, cat: &Catalog, found: &[Found], id: &str, new: &Release, log: Log) -> Result<(), String> {
    if engines::is_own(env, id, cat.engine(id)) {
        return Err("this is your own copy of the engine; DOSlib doesn't change it".into());
    }
    let mut cat = cat.clone();
    let old_version = cat.engine(id).build(env.platform).and_then(engines::known).map(|k| k.version).unwrap_or_default();
    engines::apply(cat.engines.get_mut(id).ok_or("unknown engine")?, new, env.platform);
    let e = cat.engine(id);
    let b = e.build(env.platform).ok_or("no download for this system")?;
    let script = engine_script(env, id, e, b)?;
    let dest = env.engine_base(id, Some(b));
    let mut keep = dest.clone().into_os_string();
    keep.push(".previous");
    let keep = PathBuf::from(keep);
    let remove = |p: &Path| if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
    if keep.exists() {
        // Left by an update that was cut off: the engine itself, if it isn't there
        if dest.exists() { remove(&keep) } else { std::fs::rename(&keep, &dest) }.map_err(|e| e.to_string())?;
    }
    let had = dest.exists();
    let since = engines::user_files_since(env, id, &dest);
    if had {
        std::fs::rename(&dest, &keep).map_err(|e| format!("can't replace the old version ({e}). If the game is running, close it first"))?;
    }
    let done = run_script(env, &script, log).and_then(|_| match env.engine_exe(id, Some(b)).exists() {
        true => Ok(()),
        false if new.pinned => Err(format!("version {} is packed differently; DOSlib can't install it", new.version)),
        false => Err("the new version is packed differently; it needs a newer DOSlib".to_string()),
    });
    if let Err(m) = done {
        if dest.exists() {
            let _ = remove(&dest);
        }
        if had {
            std::fs::rename(&keep, &dest).map_err(|e| format!("{m}; and the old version is still in {} ({e})", keep.display()))?;
            log("The old version was kept.");
        }
        return Err(m);
    }
    if had {
        if let Some(t) = since.filter(|_| keep.is_dir()) {
            let n = engines::carry_over(&keep, &dest, t, (&old_version, &new.version));
            if n > 0 {
                log(&format!("Kept {n} of your files (settings, saved games)."));
            }
        }
        let _ = remove(&keep);
    }
    engines::remember(&env.engines_dir, id, Release { at: engines::now(), ..new.clone() })?;
    for f in found {
        let Ok(g) = game_for(&cat, f, id) else { continue };
        let c = Ctx::new(env, &cat, f, Some(&g), &BTreeMap::new());
        if c.root.exists() && !g.setup.is_empty() {
            if let Err(m) = run_steps(env, &cat, Some(&g), &c, &g.setup, log) {
                log(&format!("Setting up {} again failed: {m}", g.title));
            }
        }
    }
    log(&format!("{} is installed.", cat.engine(id).name));
    Ok(())
}

/// Quote for the platform's script language.
fn q(env: &Env, s: &str) -> String {
    match env.platform {
        Platform::Windows => format!("'{}'", s.replace('\'', "''")),
        _ => format!("'{}'", s.replace('\'', "'\\''")),
    }
}

/// The script that downloads and unpacks an engine.
pub fn engine_script(env: &Env, id: &str, e: &Engine, b: &EngineBuild) -> Result<String, String> {
    let url = b.url.as_deref().ok_or("no download URL")?;
    let dest = env.engine_base(id, Some(b));
    let dest_s = dest.to_string_lossy();
    let engines = env.engines_dir.to_string_lossy();
    let find = b.find.as_deref().unwrap_or(id);
    let qq = |s: &str| q(env, s);
    if env.platform == Platform::Windows {
        let mut s = format!(
            "$ErrorActionPreference='Stop'\n$T=Join-Path $env:TEMP ('doslib'+[guid]::NewGuid())\nNew-Item -ItemType Directory $T | Out-Null\nWrite-Output 'Downloading {name}...'\ncurl.exe -fL --retry 2 --progress-bar -o \"$T\\pkg\" {url}\nif($LASTEXITCODE){{throw 'download failed'}}\n$D={dest}\nif(Test-Path $D){{Remove-Item -Recurse -Force $D}}\nNew-Item -ItemType Directory -Force $D | Out-Null\n",
            name = e.name,
            url = qq(url),
            dest = qq(&dest_s)
        );
        match b.kind {
            Kind::Zip => s.push_str("tar -xf \"$T\\pkg\" -C $D\nif($LASTEXITCODE){throw 'unpack failed'}\n"),
            Kind::Nsis => s.push_str("Move-Item \"$T\\pkg\" \"$T\\setup.exe\"\nStart-Process -Wait -FilePath \"$T\\setup.exe\" -ArgumentList '/S',(\"/D=\"+$D)\n"),
            Kind::Bin => s.push_str(&format!("Copy-Item \"$T\\pkg\" (Join-Path $D {})\n", qq(b.exe.as_deref().unwrap_or("game.exe")))),
            _ => return Err(format!("can't unpack a {:?} download on Windows", b.kind)),
        }
        for (i, x) in b.extra.iter().enumerate() {
            let Some(xu) = x.url.as_deref() else { continue };
            let d = join(&env.engines_dir, &x.dest);
            s.push_str(&format!(
                "curl.exe -fL --retry 2 --progress-bar -o \"$T\\x{i}.zip\" {u}\nif($LASTEXITCODE){{throw 'download failed'}}\nNew-Item -ItemType Directory \"$T\\x{i}\" | Out-Null\ntar -xf \"$T\\x{i}.zip\" -C \"$T\\x{i}\"\nif($LASTEXITCODE){{throw 'unpack failed'}}\n$X=Get-ChildItem \"$T\\x{i}\" -Recurse -Directory -Filter {f} | Select-Object -First 1\nif(-not $X){{throw 'Not found in the download: {fl}'}}\n$XD={d}\nif(Test-Path $XD){{Remove-Item -Recurse -Force $XD}}\nNew-Item -ItemType Directory -Force (Split-Path $XD) | Out-Null\nCopy-Item -Recurse $X.FullName $XD\n",
                u = qq(xu),
                f = qq(&x.find),
                fl = x.find,
                d = qq(&d.to_string_lossy())
            ));
        }
        s.push_str("Remove-Item -Recurse -Force $T\nWrite-Output 'Done.'\n");
        return Ok(s);
    }

    let mut s = String::from("set -euo pipefail\nexport PATH=/usr/bin:/bin:/usr/sbin:/sbin:$PATH\nT=$(mktemp -d)\n");
    if env.platform == Platform::MacOS {
        s.push_str("trap 'hdiutil detach \"$T/m\" -quiet 2>/dev/null || true; rm -rf \"$T\" || true' EXIT\n");
    } else {
        s.push_str("trap 'rm -rf \"$T\" || true' EXIT\n");
    }
    s.push_str(&format!("echo {}\n", qq(&format!("Downloading {}…", e.name))));
    match &b.resolve {
        Some(r) => s.push_str(&format!(
            "U=$(curl -fsL {api} | grep -oE '\"browser_download_url\": *\"[^\"]*' | sed 's/.*\"//' | grep -E {pat} | head -1)\n[ -n \"$U\" ] || {{ echo 'Could not find the latest download'; exit 1; }}\necho \"$U\"\n",
            api = qq(&r.api),
            pat = qq(&r.pattern)
        )),
        None => s.push_str(&format!("U={}\n", qq(url))),
    }
    s.push_str(&format!("curl -fL --retry 2 --progress-bar -o \"$T/pkg\" \"$U\"\nmkdir -p {}\n", qq(&engines)));
    match b.kind {
        Kind::Bin => s.push_str(&format!("mkdir -p \"$(dirname {d})\"\ncp \"$T/pkg\" {d}\nchmod +x {d}\n", d = qq(&dest_s))),
        Kind::Zip | Kind::Dmg => {
            if b.kind == Kind::Zip {
                if env.platform == Platform::MacOS {
                    s.push_str("ditto -x -k \"$T/pkg\" \"$T/x\"\n");
                } else {
                    s.push_str("mkdir -p \"$T/x\" && unzip -q \"$T/pkg\" -d \"$T/x\"\n");
                }
                if b.find.is_some() {
                    s.push_str(&format!("A=$(find \"$T/x\" -maxdepth 4 -name {} | {TOPMOST})\n", qq(find)));
                } else {
                    s.push_str("A=\"$T/x\"\n");
                }
            } else {
                if env.platform != Platform::MacOS {
                    return Err("dmg downloads only work on macOS".into());
                }
                s.push_str(&format!(
                    "mkdir \"$T/m\"\nhdiutil attach -nobrowse -readonly -noverify -mountpoint \"$T/m\" \"$T/pkg\" >/dev/null\nA=$(find \"$T/m\" -maxdepth 2 -name {} | {TOPMOST})\n",
                    qq(find)
                ));
            }
            s.push_str(&format!("[ -n \"$A\" ] || {{ echo {}; exit 1; }}\nrm -rf {d}\n", qq(&format!("Not found in the download: {find}")), d = qq(&dest_s)));
            if env.platform == Platform::MacOS {
                s.push_str(&format!("ditto \"$A\" {}\n", qq(&dest_s)));
            } else {
                s.push_str(&format!("mkdir -p {d} && cp -R \"$A\"/. {d}\n", d = qq(&dest_s)));
            }
            let from = if b.kind == Kind::Dmg { "$T/m" } else { "$T/x" };
            for (i, x) in b.extra.iter().enumerate() {
                let d = join(&env.engines_dir, &x.dest);
                let d = d.to_string_lossy();
                let from = match x.url.as_deref() {
                    Some(xu) => {
                        let unz = if env.platform == Platform::MacOS {
                            format!("ditto -x -k \"$T/x{i}.zip\" \"$T/x{i}\"")
                        } else {
                            format!("mkdir -p \"$T/x{i}\" && unzip -q \"$T/x{i}.zip\" -d \"$T/x{i}\"")
                        };
                        s.push_str(&format!("curl -fL --retry 2 --progress-bar -o \"$T/x{i}.zip\" {}\n{unz}\n", qq(xu)));
                        format!("$T/x{i}")
                    }
                    None => from.to_string(),
                };
                s.push_str(&format!(
                    "X=$(find \"{from}\" -maxdepth 4 -name {f} | {TOPMOST})\n[ -n \"$X\" ] || {{ echo {miss}; exit 1; }}\nrm -rf {d}\nmkdir -p \"$(dirname {d})\"\ncp -R \"$X\" {d}\n",
                    f = qq(&x.find),
                    miss = qq(&format!("Not found in the download: {}", x.find)),
                    d = qq(&d)
                ));
            }
        }
        _ => return Err(format!("can't unpack a {:?} download here", b.kind)),
    }
    if env.platform == Platform::MacOS {
        s.push_str(&format!("xattr -dr com.apple.quarantine {} 2>/dev/null || true\n", qq(&dest_s)));
        let sign = format!("codesign --force --deep -s - {}\n", qq(&dest_s));
        if b.post.iter().any(|p| p == "sdl3") {
            s.push_str(&format!(
                "L=\"\"\nfor d in /opt/homebrew/lib /usr/local/lib; do [ -f \"$d/libSDL3.dylib\" ] && L=\"$d/libSDL3.dylib\" && break; done\n[ -n \"$L\" ] || {{ echo 'SDL3 is needed. Install it with: brew install sdl3'; exit 1; }}\ncp -L \"$L\" {}\n{sign}",
                qq(&join(&dest, "Contents/MacOS/libSDL3.dylib").to_string_lossy())
            ));
        } else if b.post.iter().any(|p| p == "rpath") {
            s.push_str(&format!(
                "B={}\nif [ \"$(otool -l \"$B\" | grep -c '@loader_path/../Frameworks/')\" -gt 1 ]; then install_name_tool -delete_rpath '@loader_path/../Frameworks/' \"$B\"; fi\n{sign}",
                qq(&env.engine_exe(id, Some(b)).to_string_lossy())
            ));
        } else if b.post.iter().any(|p| p == "sign") {
            s.push_str(&sign);
        }
    }
    s.push_str("echo Done.\n");
    Ok(s)
}

/// Of the paths `find` lists, the one least deep in the download. A package can hold an app twice
/// (dethrace wide up to 1.2.0 has a second one in bin, without its libraries), and `find` lists them in any order.
const TOPMOST: &str = "awk -F/ '{print NF \"\\t\" $0}' | sort -n | head -1 | cut -f2-";

/// Run a script and send its output, line by line, to the log.
pub fn run_script(env: &Env, body: &str, log: Log) -> Result<(), String> {
    let win = env.platform == Platform::Windows;
    let file = env.temp.join(format!("doslib-{}-{}.{}", std::process::id(), nanos(), if win { "ps1" } else { "sh" }));
    std::fs::write(&file, body).map_err(|e| e.to_string())?;
    let mut cmd = if win {
        let mut c = Command::new("powershell.exe");
        c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"]).arg(&file);
        c
    } else {
        let mut c = Command::new("/bin/bash");
        c.arg(&file);
        c
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: no console window for the installer
    }
    let res = stream(&mut cmd, log, true);
    let _ = std::fs::remove_file(&file);
    match res? {
        Some(0) => Ok(()),
        code => Err(format!("failed (exit code {})", code.map_or("none".into(), |c| c.to_string()))),
    }
}

fn nanos() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

/// The percentage in a download progress line such as `#####   45.2%` (curl's progress bar), if it is one.
fn percent(line: &str) -> Option<f32> {
    let t = line.trim();
    let n = t.strip_suffix('%')?;
    n.rsplit(|c: char| !(c.is_ascii_digit() || c == '.')).next()?.parse().ok().filter(|p: &f32| (0.0..=100.0).contains(p))
}

/// Pass what a program prints to the log, a line at a time. Progress updates (which end in a
/// carriage return, not a new line) become `@progress N` lines, at most one per whole percent.
fn pump(mut r: impl std::io::Read, log: Log) {
    let mut buf = [0u8; 4096];
    let mut line: Vec<u8> = Vec::new();
    let mut last = -1i32;
    let emit = |line: &mut Vec<u8>, last: &mut i32| {
        let text = String::from_utf8_lossy(line).into_owned();
        line.clear();
        if let Some(p) = percent(&text) {
            if p as i32 != *last {
                *last = p as i32;
                log(&format!("@progress {}", p as i32));
            }
        } else if !text.trim().is_empty() {
            log(text.trim_end());
        }
    };
    while let Ok(n) = r.read(&mut buf) {
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            if b == b'\n' || b == b'\r' {
                emit(&mut line, &mut last);
            } else {
                line.push(b);
            }
        }
    }
    emit(&mut line, &mut last);
}

/// Start a program and pass its output to the log. With `wait`, return its exit code.
fn stream(cmd: &mut Command, log: Log, wait: bool) -> Result<Option<i32>, String> {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let out = child.stdout.take();
    let err = child.stderr.take();
    std::thread::scope(|s| {
        if let Some(o) = out {
            s.spawn(move || pump(o, log));
        }
        if let Some(e) = err {
            s.spawn(move || pump(e, log));
        }
    });
    if wait {
        child.wait().map(|s| s.code()).map_err(|e| e.to_string())
    } else {
        Ok(None)
    }
}

/// A program to start.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    pub exe: PathBuf,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
}

/// Get a remake ready to start: run the launch's and the options' extra steps.
/// `opts` holds the user's choices (option id -> true/false or a choice value).
#[allow(clippy::too_many_arguments)]
pub fn prepare_play(
    env: &Env,
    cat: &Catalog,
    f: &Found,
    engine: &str,
    index: usize,
    opts: &BTreeMap<String, serde_json::Value>,
    extra: &BTreeMap<String, String>,
    log: Log,
) -> Result<Start, String> {
    let g = &game_for(cat, f, engine)?;
    let own = env.installed_engine(&g.engine, cat.engine(&g.engine)).ok_or("the engine isn't installed")?;
    let mut exe = own.clone();
    let c = Ctx::new(env, cat, f, Some(g), extra);
    let l = launches(g, &c).into_iter().nth(index).ok_or("no such launch")?;
    run_steps(env, cat, Some(g), &c, &l.pre, log)?;
    let mut args: Vec<String> = l.args.iter().map(|a| c.expand(a)).collect();
    for o in g.options.iter().filter(|o| offered(o, Some(&own))) {
        match o {
            GameOption::Bool { id, default, args: extra, exe: other, .. } => {
                if opts.get(id).and_then(|v| v.as_bool()).unwrap_or(*default) {
                    if let Some(x) = other {
                        exe = own.with_file_name(x);
                    }
                    args.extend(extra.iter().map(|a| c.expand(a)));
                }
            }
            GameOption::Choice { id, default, choices, .. } => {
                let v = opts.get(id).and_then(|v| v.as_str()).unwrap_or(default);
                if let Some(ch) = choices.iter().find(|ch| ch.value == v) {
                    if let Some(a) = ch.own_arg.as_ref().filter(|a| knows(&own, a)) {
                        for p in ch.pre.iter().filter_map(|s| s.patch_lines.as_ref()) {
                            fsx::unpatch(&c.path(&p.dir), &p.files)?;
                        }
                        args.push(a.clone());
                    } else {
                        run_steps(env, cat, Some(g), &c, &ch.pre, log)?;
                    }
                    args.extend(ch.args.iter().map(|a| c.expand(a)));
                }
            }
        }
    }
    let cwd = l.cwd.as_ref().and_then(|p| p.get(env.platform)).map(|p| c.path(p));
    Ok(Start { exe, args, cwd })
}

/// DOSBox speed presets, passed as `--set`. DOSBox's own default
/// (3000 cycles in real mode) is far too slow for most games.
pub const SPEEDS: &[(&str, &str, &[&str])] = &[
    ("fast", "Fast (Pentium, 100000 cycles)", &["cputype=pentium", "cpu_cycles=100000", "cpu_cycles_protected=max", "core=dynamic"]),
    ("max", "Max (uses a full CPU core)", &["cputype=pentium", "cpu_cycles=max", "cpu_cycles_protected=max", "core=dynamic"]),
    ("mid", "Medium (486, 30000 cycles)", &["cputype=486", "cpu_cycles=30000", "cpu_cycles_protected=30000"]),
    ("auto", "DOSBox default (slow)", &[]),
];

/// Start a game's original DOS program in DOSBox, from its own folder.
pub fn dosbox_start(dosbox: PathBuf, f: &Found, program: &str, speed: &str) -> Start {
    let mut args = Vec::new();
    let preset = SPEEDS.iter().find(|s| s.0 == speed).unwrap_or(&SPEEDS[0]);
    for s in preset.2 {
        args.push("--set".to_string());
        args.push(s.to_string());
    }
    args.push("-c".into());
    args.push(format!("mount c \"{}\"", f.src.display()));
    args.push("-c".into());
    args.push("c:".into());
    args.push("-c".into());
    args.push(program.to_string());
    Start { exe: dosbox, args, cwd: Some(f.src.clone()) }
}

/// Start the program without waiting; its output goes to the log until it exits.
pub fn spawn(start: Start, log: impl Fn(&str) + Send + Sync + 'static) -> Result<(), String> {
    let mut cmd = Command::new(&start.exe);
    cmd.args(&start.args);
    if let Some(d) = &start.cwd {
        cmd.current_dir(d);
    }
    log(&format!("Starting {}…", start.exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    std::thread::spawn(move || {
        let code = stream(&mut cmd, &log, true);
        match code {
            Ok(c) => log(&format!("Exited ({}).", c.map_or("signal".into(), |c| c.to_string()))),
            Err(e) => log(&format!("Could not start: {e}")),
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::scan;
    use std::fs;

    fn env(t: &Path, p: Platform) -> Env {
        Env {
            platform: p,
            home: t.join("home"),
            engines_dir: t.join("engines"),
            games_dir: t.join("games"),
            temp: t.join("tmp"),
            engine_paths: BTreeMap::new(),
        }
    }

    fn setup() -> (tempfile::TempDir, Catalog, Vec<Found>) {
        let t = tempfile::tempdir().unwrap();
        let r = t.path().join("dos");
        for f in ["doom/DOOM.WAD", "doom/DOOM.EXE", "cnc/CONQUER.MIX", "cnc/general.gdi", "cnc/C&C.EXE", "civ/CIV.EXE", "dune2/DUNE2.EXE", "dune2/DUNE.PAK", "dune2/ATRE.PAK"] {
            let p = r.join(f);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b"x").unwrap();
        }
        let cat = Catalog::builtin();
        let rows = scan(&r, &cat);
        (t, cat, rows)
    }

    fn by<'a>(rows: &'a [Found], key: &str) -> &'a Found {
        rows.iter().find(|f| f.key == key).unwrap()
    }

    fn fake_engine(e: &Env, cat: &Catalog, id: &str) -> PathBuf {
        let exe = e.engine_exe(id, cat.engine(id).build(e.platform));
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, b"").unwrap();
        exe
    }

    fn view<'a>(r: &'a Row, id: &str) -> &'a EngineView {
        r.engines.iter().find(|v| v.id == id).unwrap()
    }

    const NONE: &BTreeMap<String, String> = &BTreeMap::new();

    #[test]
    fn templates() {
        let (t, cat, rows) = setup();
        let e = env(t.path(), Platform::MacOS);
        let f = by(&rows, "dune2|dune2");
        let g = game_for(&cat, f, "dunedynasty").unwrap();
        let c = Ctx::new(&e, &cat, f, Some(&g), NONE);
        assert_eq!(c.data_dir, t.path().join("engines/Dune Dynasty.app/Contents/Resources/data"));
        assert_eq!(c.expand("{file:atre.pak}"), t.path().join("games/Dune II/ATRE.PAK").to_string_lossy());
        assert_eq!(c.expand("x{unknown}y"), "x{unknown}y");
    }

    #[test]
    fn states_and_install_without_download() {
        let (t, cat, rows) = setup();
        let e = env(t.path(), Platform::MacOS);
        let doom = by(&rows, "doom|doom");
        let r = row(&e, &cat, doom);
        assert_eq!(r.engines.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["dosbox", "uzdoom"]);
        assert_eq!(r.default_engine, "uzdoom");
        assert_eq!(view(&r, "uzdoom").state, State::Install);

        // With the engine in place, Install only copies the data.
        let exe = fake_engine(&e, &cat, "uzdoom");
        install(&e, &cat, doom, "uzdoom", &|_| {}).unwrap();
        assert!(t.path().join("games/Doom/DOOM.WAD").exists());
        let r = row(&e, &cat, doom);
        assert_eq!(view(&r, "uzdoom").state, State::Play);
        assert_eq!(r.dos.as_deref(), Some("DOOM.EXE"));

        let s = prepare_play(&e, &cat, doom, "uzdoom", 0, &BTreeMap::new(), NONE, &|_| {}).unwrap();
        assert_eq!(s.exe, exe);
        assert_eq!(s.args, vec!["-iwad".to_string(), t.path().join("games/Doom/DOOM.WAD").to_string_lossy().into_owned()]);
        assert!(prepare_play(&e, &cat, doom, "raze", 0, &BTreeMap::new(), NONE, &|_| {}).is_err());
    }

    #[test]
    fn launches_depend_on_files_and_run_pre_steps() {
        let (t, cat, rows) = setup();
        let e = env(t.path(), Platform::Windows);
        let cnc = by(&rows, "cnc|cnc");
        fake_engine(&e, &cat, "vanillatd");
        install(&e, &cat, cnc, "vanillatd", &|_| {}).unwrap();
        let r = row(&e, &cat, cnc);
        let v = view(&r, "vanillatd");
        assert_eq!(v.launches, ["GDI"]);
        assert_eq!(v.state, State::Play);
        prepare_play(&e, &cat, cnc, "vanillatd", 0, &BTreeMap::new(), NONE, &|_| {}).unwrap();
        assert!(t.path().join("engines/vanillatd/GENERAL.MIX").exists());
    }

    #[test]
    fn dosbox_games_and_unknown_folders() {
        let (t, cat, rows) = setup();
        let e = env(t.path(), Platform::Linux);
        let civ = by(&rows, "civ|civ");
        let r = row(&e, &cat, civ);
        assert_eq!(r.engines.len(), 1);
        assert_eq!(r.default_engine, "dosbox");
        assert_eq!(r.dos.as_deref(), Some("CIV.EXE"));
        let s = dosbox_start(PathBuf::from("/bin/dosbox"), civ, "CIV.EXE", "fast");
        assert_eq!(&s.args[..2], ["--set", "cputype=pentium"]);
        assert_eq!(s.args[s.args.len() - 1], "CIV.EXE");
        assert!(s.args.contains(&format!("mount c \"{}\"", civ.src.display())));
    }

    #[test]
    fn engine_scripts() {
        let (t, cat, _) = setup();
        let mac = env(t.path(), Platform::MacOS);
        let e = cat.engine("dethrace");
        let s = engine_script(&mac, "dethrace", e, e.build(Platform::MacOS).unwrap()).unwrap();
        assert!(s.contains("hdiutil attach") && s.contains("libSDL3.dylib") && s.contains("codesign"));
        assert!(s.contains(TOPMOST) && !s.contains("| head -1)"));
        let win = env(t.path(), Platform::Windows);
        let s = engine_script(&win, "dethrace", e, e.build(Platform::Windows).unwrap()).unwrap();
        assert!(s.contains("tar -xf") && s.contains("curl.exe"));
        let omf = cat.engine("openomf");
        let s = engine_script(&mac, "openomf", omf, omf.build(Platform::MacOS).unwrap()).unwrap();
        assert!(s.contains("api.github.com"));
    }

    #[test]
    #[cfg(unix)]
    fn the_app_on_top_is_taken() {
        let t = tempfile::tempdir().unwrap();
        for d in ["a b/Deth Race.app", "Deth Race.app", "bin/Deth Race.app"] {
            fs::create_dir_all(t.path().join("m").join(d)).unwrap();
        }
        // find's own order, and the other way round
        for order in ["cat", "sort -r"] {
            let out = Command::new("bash")
                .args(["-c", &format!("find \"$0/m\" -maxdepth 2 -name 'Deth Race.app' | {order} | {TOPMOST}")])
                .arg(t.path())
                .output()
                .unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), t.path().join("m/Deth Race.app").to_string_lossy());
        }
    }

    #[test]
    fn manual_engines() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path().join("dos");
        fs::create_dir_all(r.join("descent")).unwrap();
        fs::write(r.join("descent/DESCENT.HOG"), b"x").unwrap();
        let cat = Catalog::builtin();
        let rows = scan(&r, &cat);
        let row = row(&env(t.path(), Platform::MacOS), &cat, &rows[0]);
        let v = view(&row, "d1x");
        assert_eq!(v.state, State::Manual);
        assert!(v.notes[0].contains("No direct download"));
    }

    fn carma() -> (tempfile::TempDir, Catalog, Vec<Found>, String) {
        let t = tempfile::tempdir().unwrap();
        let r = t.path().join("dos");
        fs::create_dir_all(r.join("carma/DATA")).unwrap();
        fs::write(r.join("carma/CARMA95.EXE"), b"x").unwrap();
        let keys: String = (0..60).map(|i| format!("{i}\r\n")).collect();
        fs::write(r.join("carma/DATA/KEYMAP_0.TXT"), &keys).unwrap();
        let cat = Catalog::builtin();
        let rows = scan(&r, &cat);
        (t, cat, rows, keys)
    }

    #[test]
    fn carmageddon_options() {
        let (t, cat, rows, keys) = carma();
        let e = env(t.path(), Platform::MacOS);
        fake_engine(&e, &cat, "dethrace");
        install(&e, &cat, &rows[0], "dethrace", &|_| {}).unwrap();

        let mut opts = BTreeMap::new();
        opts.insert("controls".to_string(), serde_json::json!("wasd"));
        let s = prepare_play(&e, &cat, &rows[0], "dethrace", 0, &opts, NONE, &|_| {}).unwrap();
        assert!(s.args.contains(&"-hires".to_string()));
        let km = fs::read_to_string(t.path().join("games/Carmageddon/DATA/KEYMAP_0.TXT")).unwrap();
        assert_eq!(km.split("\r\n").nth(48), Some("43"));
        // The original folder is untouched.
        assert_eq!(fs::read_to_string(t.path().join("dos/carma/DATA/KEYMAP_0.TXT")).unwrap(), keys);
    }

    #[test]
    fn carmageddon_keys_as_a_parameter() {
        let (t, cat, rows, keys) = carma();
        let e = env(t.path(), Platform::MacOS);
        fake_engine(&e, &cat, "dethrace_wide");
        let art = e.engines_dir.join("Deth Race Wide Data/DATA");
        fs::create_dir_all(art.join("11X48X8/PIXELMAP")).unwrap();
        fs::write(art.join("11X48X8/PIXELMAP/CKPT80F.PIX"), b"x").unwrap();
        fs::write(art.join("COCKPIT.TXT"), b"x").unwrap();
        install(&e, &cat, &rows[0], "dethrace_wide", &|_| {}).unwrap();
        let file = t.path().join("games/Carmageddon/DATA/KEYMAP_0.TXT");
        let start = |keys: &str| {
            let opts = BTreeMap::from([("controls".to_string(), serde_json::json!(keys))]);
            prepare_play(&e, &cat, &rows[0], "dethrace_wide", 0, &opts, NONE, &|_| {}).unwrap().args
        };

        // An older version doesn't know it: the key file is changed
        assert!(!start("arrows").iter().any(|a| a.starts_with("--keys")));
        assert_eq!(fs::read_to_string(&file).unwrap().split("\r\n").nth(48), Some("72"));

        // One that does gets the parameter, and its key file back
        let exe = e.installed_engine("dethrace_wide", cat.engine("dethrace_wide")).unwrap();
        fs::write(&exe, b"xx --keys=%s is not known xx").unwrap();
        for k in ["arrows", "wasd", "numpad"] {
            assert!(start(k).contains(&format!("--keys={k}")));
            assert_eq!(fs::read_to_string(&file).unwrap(), keys);
        }
        // A key chosen in the game's own menu stays
        fs::write(&file, "own").unwrap();
        start("arrows");
        assert_eq!(fs::read_to_string(&file).unwrap(), "own");
    }

    #[test]
    fn carmageddon_engines() {
        let (t, cat, rows, _) = carma();
        let e = env(t.path(), Platform::MacOS);
        let r = row(&e, &cat, &rows[0]);
        assert_eq!(r.engines.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["dosbox", "dethrace", "dethrace_wide"]);
        assert_eq!(r.default_engine, "dethrace");

        // Plain dethrace installed: the widescreen engine still needs installing.
        fake_engine(&e, &cat, "dethrace");
        install(&e, &cat, &rows[0], "dethrace", &|_| {}).unwrap();
        let r = row(&e, &cat, &rows[0]);
        assert_eq!(view(&r, "dethrace").state, State::Play);
        assert_eq!(view(&r, "dethrace_wide").state, State::Install);
    }

    #[test]
    fn carmageddon_wide_software() {
        let (t, cat, rows, _) = carma();
        let mut e = env(t.path(), Platform::MacOS);
        // It downloads on macOS and Windows, together with the widened cockpit pictures.
        let r = row(&e, &cat, &rows[0]);
        assert_eq!(view(&r, "dethrace_wide").state, State::Install);
        let wide = cat.engine("dethrace_wide");
        let sc = engine_script(&e, "dethrace_wide", wide, wide.build(Platform::MacOS).unwrap()).unwrap();
        assert!(sc.contains("dethrace-wide-art.zip") && sc.contains("Deth Race Wide Data/DATA"), "{sc}");
        let win = env(t.path(), Platform::Windows);
        let sw = engine_script(&win, "dethrace_wide", wide, wide.build(Platform::Windows).unwrap()).unwrap();
        assert!(sw.contains("dethrace-wide-art.zip") && sw.contains("Deth Race Wide Data"), "{sw}");

        // The user's own build, and the widened cockpit pictures next to the engines.
        let own = t.path().join("my/dethrace");
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(&own, b"").unwrap();
        e.engine_paths.insert("dethrace_wide".into(), own.to_string_lossy().into_owned());
        let art = t.path().join("engines/Deth Race Wide Data/DATA");
        fs::create_dir_all(art.join("11X48X8/PIXELMAP")).unwrap();
        fs::write(art.join("11X48X8/PIXELMAP/CKPT80F.PIX"), b"x").unwrap();
        fs::write(art.join("COCKPIT.TXT"), b"x").unwrap();

        // The game copy has no cockpit pictures yet: installing copies them in.
        let r = row(&e, &cat, &rows[0]);
        assert_eq!(view(&r, "dethrace_wide").state, State::Install);
        install(&e, &cat, &rows[0], "dethrace_wide", &|_| {}).unwrap();
        let game = t.path().join("games/Carmageddon/DATA");
        assert!(game.join("11X48X8/PIXELMAP/CKPT80F.PIX").exists());
        assert!(game.join("COCKPIT.TXT").exists());
        let r = row(&e, &cat, &rows[0]);
        assert_eq!(view(&r, "dethrace_wide").state, State::Play);

        let mut screen = BTreeMap::new();
        screen.insert("screen_width".to_string(), "3440".to_string());
        screen.insert("screen_height".to_string(), "1440".to_string());
        let s = prepare_play(&e, &cat, &rows[0], "dethrace_wide", 0, &BTreeMap::new(), &screen, &|_| {}).unwrap();
        assert!(s.args.contains(&"--width=3440".to_string()) && s.args.contains(&"--height=1440".to_string()), "{:?}", s.args);
        assert!(s.args.contains(&"-hires".to_string()) && !s.args.contains(&"--opengl".to_string()), "{:?}", s.args);

        // The screen's own size and shape; the game remembers its own window state (no
        // --full-screen, which would override it). The only setting left is the keys.
        assert!(!s.args.contains(&"--full-screen".to_string()), "{:?}", s.args);
        let carma = cat.games.iter().find(|g| g.id == "carma").unwrap();
        let alt = carma.alts.iter().find(|a| a.engine == "dethrace_wide").unwrap();
        let ids: Vec<String> = alt.options.as_ref().unwrap().iter().map(|o| match o {
            GameOption::Bool { id, .. } | GameOption::Choice { id, .. } => id.clone(),
        }).collect();
        assert_eq!(ids, ["controls", "developer", "quickstart", "asan"]);
        // developer mode is off unless it is switched on
        assert!(!s.args.contains(&"--developer".to_string()), "{:?}", s.args);
        let mut dev = BTreeMap::new();
        dev.insert("developer".to_string(), serde_json::json!(true));
        let s = prepare_play(&e, &cat, &rows[0], "dethrace_wide", 0, &dev, &screen, &|_| {}).unwrap();
        assert!(s.args.contains(&"--developer".to_string()), "{:?}", s.args);
        // quick start is a switch of its own, with or without developer mode
        assert!(!s.args.contains(&"--quickstart".to_string()), "{:?}", s.args);
        let mut quick = BTreeMap::new();
        quick.insert("quickstart".to_string(), serde_json::json!(true));
        let s = prepare_play(&e, &cat, &rows[0], "dethrace_wide", 0, &quick, &screen, &|_| {}).unwrap();
        assert!(s.args.contains(&"--quickstart".to_string()) && !s.args.contains(&"--developer".to_string()), "{:?}", s.args);
    }

    #[test]
    fn engine_path_from_settings_wins() {
        let (t, cat, _) = setup();
        let mut e = env(t.path(), Platform::MacOS);
        let own = t.path().join("my/FreeserfNet");
        fs::create_dir_all(own.parent().unwrap()).unwrap();
        fs::write(&own, b"").unwrap();
        e.engine_paths.insert("freeserf".into(), own.to_string_lossy().into_owned());
        assert_eq!(e.installed_engine("freeserf", cat.engine("freeserf")), Some(own));
    }

    #[test]
    fn progress_lines() {
        assert_eq!(percent("######                 45.2%"), Some(45.2));
        assert_eq!(percent("#################### 100.0%"), Some(100.0));
        assert_eq!(percent("Downloading Deth Race..."), None);
    }

    #[test]
    fn asan_program_is_offered_when_it_is_there() {
        let (t, cat, rows, _) = carma();
        let e = env(t.path(), Platform::Windows);
        let exe = fake_engine(&e, &cat, "dethrace_wide");
        let has = |r: &Row| view(r, "dethrace_wide").options.iter().any(|o| matches!(o, GameOption::Bool { id, .. } if id == "asan"));
        let mut opts = BTreeMap::new();
        opts.insert("asan".to_string(), serde_json::Value::Bool(true));
        let start = |o: &BTreeMap<String, serde_json::Value>| prepare_play(&e, &cat, &rows[0], "dethrace_wide", 0, o, NONE, &|_| {}).unwrap().exe;
        // A version without it: not offered, and a tick from before starts the normal program
        assert!(!has(&row(&e, &cat, &rows[0])));
        assert_eq!(start(&opts), exe);
        let asan = exe.with_file_name("dethrace-asan.exe");
        fs::write(&asan, b"").unwrap();
        assert!(has(&row(&e, &cat, &rows[0])));
        assert_eq!(start(&opts), asan);
        assert_eq!(start(&BTreeMap::new()), exe);
    }

    /// Really downloads and switches versions: `cargo test real_versions -- --ignored --nocapture`
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore]
    fn real_versions() {
        let (t, cat, rows, _) = carma();
        let e = env(t.path(), Platform::MacOS);
        let id = "dethrace_wide";
        fs::create_dir_all(&e.temp).unwrap();
        fs::create_dir_all(&e.engines_dir).unwrap();
        for (v, beta) in [(None, false), (Some("1.0.0"), false), (Some("1.2.0-beta.1"), true), (None, true), (None, false)] {
            let now = engines::overlay(&cat, &e.engines_dir, e.platform);
            let new = engines::choose(engines::available(now.engine(id), e.platform, beta, engines::on_beta(&e.engines_dir, id)).unwrap(), v).unwrap();
            upgrade(&e, &now, &rows, id, &new, &|_| {}).unwrap();
            let now = engines::overlay(&cat, &e.engines_dir, e.platform);
            let c = engines::check(&e, &now, id, beta);
            let exe = e.installed_engine(id, now.engine(id)).unwrap();
            let has = String::from_utf8_lossy(&fs::read(exe).unwrap()).contains(&format!("v{}", new.version));
            println!("{:?}: {} installed {:?}, {} of {:?}, its program says so: {has}", v, now.engine(id).name, c.installed, c.state, c.latest);
            assert_eq!(c.installed.as_deref(), Some(new.version.as_str()));
            assert!(v.is_none_or(|v| v == new.version));
            assert!(beta || c.betas.is_empty() && !new.version.contains("beta"));
        }
    }

    /// Replacing an engine, with a download from a local file.
    #[cfg(unix)]
    #[test]
    fn upgrade_keeps_the_old_engine_on_failure() {
        let (t, cat, rows, _) = carma();
        let e = env(t.path(), Platform::Linux);
        fs::create_dir_all(&e.temp).unwrap();
        let mut cat = cat;
        let en = cat.engines.get_mut("dethrace_wide").unwrap();
        en.linux = Some(serde_json::from_value(serde_json::json!({"kind": "bin", "url": "file:///x-1.0", "exe": ""})).unwrap());
        let dir = e.engines_dir.join("dethrace_wide");
        fs::create_dir_all(&e.engines_dir).unwrap();
        fs::write(&dir, b"old").unwrap();
        let rel = |p: &Path, v: &str| Release { version: v.into(), url: format!("file://{}", p.display()), exe: Some(String::new()), ..Release::default() };
        assert!(upgrade(&e, &cat, &rows, "dethrace_wide", &rel(&t.path().join("missing"), "1.1"), &|_| {}).is_err());
        assert_eq!(fs::read(&dir).unwrap(), b"old");
        let new = t.path().join("new-1.1");
        fs::write(&new, b"new").unwrap();
        upgrade(&e, &cat, &rows, "dethrace_wide", &rel(&new, "1.1"), &|_| {}).unwrap();
        assert_eq!(fs::read(&dir).unwrap(), b"new");
        assert_eq!(engines::load(&e.engines_dir)["dethrace_wide"].version, "1.1");
        assert!(!e.engines_dir.join("dethrace_wide.previous").exists());
    }
}
