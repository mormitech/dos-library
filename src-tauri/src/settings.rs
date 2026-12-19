//! User settings, kept in `settings.json` in the app's config folder.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::platform::Platform;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    /// The games folder scanned last.
    pub last_root: Option<String>,
    /// Where downloaded engines go.
    pub engines_dir: Option<String>,
    /// Where game data is copied for the engines (the original folder is never changed).
    pub games_dir: Option<String>,
    /// Use these engine executables instead of downloading them (engine id -> path),
    /// for example your own build of a source port.
    pub engine_paths: BTreeMap<String, String>,
}

impl Settings {
    pub fn load(file: &Path) -> Self {
        std::fs::read_to_string(file).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> Result<(), String> {
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(file, serde_json::to_string_pretty(self).unwrap()).map_err(|e| e.to_string())
    }

    pub fn engines_dir(&self, home: &Path, data: &Path, p: Platform) -> PathBuf {
        match &self.engines_dir {
            Some(d) => PathBuf::from(d),
            // .app bundles belong in an Applications folder on macOS.
            None if p == Platform::MacOS => home.join("Applications").join("Engines"),
            None => data.join("Engines"),
        }
    }

    pub fn games_dir(&self, home: &Path, data: &Path, p: Platform) -> PathBuf {
        match &self.games_dir {
            Some(d) => PathBuf::from(d),
            None if p == Platform::MacOS => home.join("Games"),
            None => data.join("Games"),
        }
    }
}
