//! The game and engine catalog: plain data in `catalog/*.json`, compiled into the app.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::platform::Platform;

/// A string that may differ per platform: either a plain string or
/// `{ "macos": "...", "windows": "...", "linux": "...", "default": "..." }`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum PStr {
    One(String),
    Per(BTreeMap<String, String>),
}

impl PStr {
    pub fn get(&self, p: Platform) -> Option<&str> {
        match self {
            PStr::One(s) => Some(s),
            PStr::Per(m) => m.get(p.key()).or_else(|| m.get("default")).map(|s| s.as_str()),
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Zip,
    Dmg,
    Bin,
    Nsis,
    Manual,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Resolve {
    /// GitHub API URL of a release.
    pub api: String,
    /// Regex that picks the asset's download URL.
    pub pattern: String,
}

/// How to get and start an engine on one platform.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EngineBuild {
    #[serde(default)]
    pub url: Option<String>,
    pub kind: Kind,
    /// Name of the app or folder to take out of the download (zip and dmg).
    #[serde(default)]
    pub find: Option<String>,
    /// Where it goes inside the engines folder (default: the engine id).
    #[serde(default)]
    pub dest: Option<String>,
    /// Executable, relative to the engine folder.
    #[serde(default)]
    pub exe: Option<String>,
    /// macOS fix-ups after unpacking: "sign", "sdl3", "rpath".
    #[serde(default)]
    pub post: Vec<String>,
    #[serde(default)]
    pub resolve: Option<Resolve>,
    /// More things to take out of a zip or dmg, next to the main one.
    #[serde(default)]
    pub extra: Vec<Extra>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Extra {
    /// Name to find in the download.
    pub find: String,
    /// Where it goes, relative to the engines folder.
    pub dest: String,
    /// A zip of its own to download it from (default: the engine's own download).
    #[serde(default)]
    pub url: Option<String>,
}

/// Where a project names its newest version, if it doesn't use GitHub or Codeberg releases.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Latest {
    pub page: String,
    /// Regex whose first group is a version, written as in the download address.
    pub pattern: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Engine {
    pub name: String,
    pub page: String,
    #[serde(default)]
    pub latest: Option<Latest>,
    #[serde(default)]
    pub macos: Option<EngineBuild>,
    #[serde(default)]
    pub windows: Option<EngineBuild>,
    #[serde(default)]
    pub linux: Option<EngineBuild>,
    /// Places where the engine may already be installed system-wide
    /// (absolute paths, `{home}` templates, or bare command names looked up on PATH).
    #[serde(default)]
    pub system: BTreeMap<String, Vec<String>>,
}

impl Engine {
    pub fn build(&self, p: Platform) -> Option<&EngineBuild> {
        match p {
            Platform::MacOS => self.macos.as_ref(),
            Platform::Windows => self.windows.as_ref(),
            Platform::Linux => self.linux.as_ref(),
        }
    }
}

/// One step of setting up or starting a game. Exactly one action field is set.
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Step {
    /// Copy the files (not folders) of `from` whose name matches this regex (case-insensitive) into `to`.
    #[serde(default)]
    pub copy_match: Option<String>,
    /// Copy these sub-folders (names matched case-insensitively) of `from` into `to`.
    #[serde(default)]
    pub copy_dirs: Option<Vec<String>>,
    /// Copy one file to `to` (a file path).
    #[serde(default)]
    pub copy_file: Option<String>,
    /// Ad-hoc sign the engine (macOS).
    #[serde(default)]
    pub sign: Option<bool>,
    /// Set numbered lines of text files, keeping a `.orig` backup that every patch starts from.
    #[serde(default)]
    pub patch_lines: Option<PatchLines>,
    /// Set keys in an INI file (created if missing), keeping everything else in it.
    #[serde(default)]
    pub write_ini: Option<WriteIni>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    /// Only run on this platform.
    #[serde(default)]
    pub platform: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PatchLines {
    pub dir: String,
    pub files: Vec<String>,
    /// Zero-based line number -> new content.
    pub set: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct WriteIni {
    pub file: PStr,
    /// Section -> key -> value.
    pub set: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Launch {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<PStr>,
    #[serde(default)]
    pub pre: Vec<Step>,
    /// Only offered when the game folder has this file.
    #[serde(default)]
    pub when_file: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(default)]
    pub pre: Vec<Step>,
    #[serde(default)]
    pub args: Vec<String>,
    /// The engine's own parameter for this choice, such as `--keys=arrows`. An engine that knows it gets it,
    /// and `pre` is not run: files that `pre` changed earlier get their original contents back.
    #[serde(default)]
    pub own_arg: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum GameOption {
    Bool {
        id: String,
        label: String,
        #[serde(default)]
        default: bool,
        #[serde(default)]
        args: Vec<String>,
        /// Start this program, next to the engine's own, instead. The option is only offered when it is there.
        #[serde(default)]
        exe: Option<String>,
    },
    Choice {
        id: String,
        label: String,
        default: String,
        choices: Vec<Choice>,
    },
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Game {
    pub id: String,
    pub title: String,
    /// Folder name for the game's copy (defaults to the title without special characters).
    #[serde(default)]
    pub slug: Option<String>,
    /// Files or folders that must all be present (case-insensitive).
    pub detect: Vec<String>,
    /// The game lives in this sub-folder of the matched folder.
    #[serde(default)]
    pub sub: Option<String>,
    pub engine: String,
    /// Program to start in DOSBox.
    #[serde(default)]
    pub dos: Option<String>,
    #[serde(default)]
    pub data_dir: Option<PStr>,
    #[serde(default)]
    pub ready: Vec<String>,
    /// Replaces the default "copy the whole folder" step.
    #[serde(default)]
    pub copy: Option<Vec<Step>>,
    #[serde(default)]
    pub setup: Vec<Step>,
    #[serde(default)]
    pub launch: Vec<Launch>,
    #[serde(default)]
    pub need: Vec<String>,
    #[serde(default)]
    pub need_msg: Option<String>,
    #[serde(default)]
    pub warn: Option<String>,
    /// The engine asks for the data folder on first start.
    #[serde(default)]
    pub pick: bool,
    /// This file must not be PKLITE-compressed for the engine to read it.
    #[serde(default)]
    pub pklite: Option<String>,
    #[serde(default)]
    pub options: Vec<GameOption>,
    /// Other engines that run this game, with what differs for them.
    #[serde(default)]
    pub alts: Vec<Alt>,
}

/// Another engine for a game. Fields that are set replace the game's own.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Alt {
    pub engine: String,
    #[serde(default)]
    pub data_dir: Option<PStr>,
    #[serde(default)]
    pub ready: Option<Vec<String>>,
    #[serde(default)]
    pub copy: Option<Vec<Step>>,
    #[serde(default)]
    pub setup: Option<Vec<Step>>,
    #[serde(default)]
    pub launch: Option<Vec<Launch>>,
    #[serde(default)]
    pub options: Option<Vec<GameOption>>,
    #[serde(default)]
    pub warn: Option<String>,
    #[serde(default)]
    pub pick: Option<bool>,
}

impl Game {
    /// The game's engines: its own first, then the alternatives.
    pub fn engine_ids(&self) -> Vec<&str> {
        std::iter::once(self.engine.as_str()).chain(self.alts.iter().map(|a| a.engine.as_str())).collect()
    }

    /// The game as set up for one of its engines.
    pub fn with_engine(&self, id: &str) -> Option<Game> {
        if id == self.engine {
            return Some(self.clone());
        }
        let a = self.alts.iter().find(|a| a.engine == id)?;
        let mut g = self.clone();
        g.engine = a.engine.clone();
        g.alts.clear();
        if let Some(v) = &a.data_dir { g.data_dir = Some(v.clone()); }
        if let Some(v) = &a.ready { g.ready = v.clone(); }
        if let Some(v) = &a.copy { g.copy = Some(v.clone()); }
        if let Some(v) = &a.setup { g.setup = v.clone(); }
        if let Some(v) = &a.launch { g.launch = v.clone(); }
        if let Some(v) = &a.options { g.options = v.clone(); }
        if let Some(v) = &a.warn { g.warn = Some(v.clone()); }
        if let Some(v) = a.pick { g.pick = v; }
        Some(g)
    }

    pub fn slug(&self) -> String {
        if let Some(s) = &self.slug {
            return s.clone();
        }
        self.title
            .chars()
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '&' | '\'' | '-' | '_'))
            .collect::<String>()
            .trim()
            .to_string()
    }

    pub fn is_dosbox_only(&self) -> bool {
        self.engine == DOSBOX
    }
}

pub const DOSBOX: &str = "dosbox";

#[derive(Debug, Clone)]
pub struct Catalog {
    pub engines: BTreeMap<String, Engine>,
    pub games: Vec<Game>,
}

impl Catalog {
    pub fn parse(engines: &str, games: &str) -> Result<Self, String> {
        let engines: BTreeMap<String, Engine> =
            serde_json::from_str(engines).map_err(|e| format!("engines.json: {e}"))?;
        let games: Vec<Game> = serde_json::from_str(games).map_err(|e| format!("games.json: {e}"))?;
        let cat = Catalog { engines, games };
        cat.check()?;
        Ok(cat)
    }

    pub fn builtin() -> Self {
        Self::parse(
            include_str!("../../catalog/engines.json"),
            include_str!("../../catalog/games.json"),
        )
        .expect("built-in catalog is valid")
    }

    pub fn engine(&self, id: &str) -> &Engine {
        &self.engines[id]
    }

    fn check(&self) -> Result<(), String> {
        if !self.engines.contains_key(DOSBOX) {
            return Err("catalog has no dosbox engine".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for g in &self.games {
            if !ids.insert(&g.id) {
                return Err(format!("duplicate game id {}", g.id));
            }
            for e in g.engine_ids() {
                if !self.engines.contains_key(e) {
                    return Err(format!("game {} uses unknown engine {e}", g.id));
                }
            }
            if g.detect.is_empty() {
                return Err(format!("game {} has nothing to detect", g.id));
            }
            for s in g.setup.iter().chain(g.copy.iter().flatten()) {
                if let Some(re) = &s.copy_match {
                    regex::Regex::new(re).map_err(|e| format!("game {}: bad regex {re}: {e}", g.id))?;
                }
            }
        }
        Ok(())
    }
}
