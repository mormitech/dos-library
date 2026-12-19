//! Finding the games folder: DOSBox configuration files first (their `mount` lines),
//! then the usual places people keep DOS games.

use serde::Serialize;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::catalog::Catalog;
use crate::fsx::{find_ci, names, subdirs};
use crate::platform::Platform;
use crate::scan::scan;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Candidate {
    pub path: String,
    /// Where it came from, for example the configuration file that mounts it.
    pub source: String,
    /// Sub-folders the catalog recognises as games.
    pub known: usize,
    /// All sub-folders.
    pub folders: usize,
}

/// Folders mounted as a hard drive in a DOSBox configuration (`[autoexec]` section).
/// CD-ROM, floppy and unmount lines are skipped. Relative paths are taken from the
/// configuration file's folder; `~` is the home folder.
pub fn mounts_in_conf(text: &str, conf_dir: &Path, home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut in_autoexec = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            in_autoexec = line.eq_ignore_ascii_case("[autoexec]");
            continue;
        }
        if !in_autoexec {
            continue;
        }
        let toks = tokens(line);
        if toks.len() < 3 || !toks[0].eq_ignore_ascii_case("mount") {
            continue;
        }
        let drive = toks[1].trim_end_matches(':');
        if drive.len() != 1 || !drive.chars().all(|c| c.is_ascii_alphabetic()) {
            continue; // `mount -u c` and friends
        }
        let lower: Vec<String> = toks.iter().map(|t| t.to_lowercase()).collect();
        if let Some(i) = lower.iter().position(|t| t == "-t") {
            if lower.get(i + 1).is_some_and(|t| t == "cdrom" || t == "floppy" || t == "iso") {
                continue;
            }
        }
        let p = &toks[2];
        let path = if p == "~" {
            home.to_path_buf()
        } else if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
            home.join(rest)
        } else if Path::new(p).is_absolute() || p.starts_with('/') {
            PathBuf::from(p)
        } else {
            conf_dir.join(p)
        };
        out.push(path);
    }
    out
}

/// Split a DOS command line, keeping "quoted parts" together.
fn tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Folders that hold DOSBox configuration files on this platform.
fn conf_dirs(home: &Path, p: Platform) -> Vec<PathBuf> {
    let h = |s: &str| home.join(s);
    match p {
        Platform::MacOS => vec![
            h("Library/Preferences/DOSBox"),
            h("Library/Preferences/DOSBox Staging"),
            h("Library/Preferences/DOSBox-X"),
            h("Library/Preferences"),
        ],
        Platform::Windows => {
            let mut v = Vec::new();
            for var in ["LOCALAPPDATA", "APPDATA"] {
                if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
                    for d in ["DOSBox", "DOSBox Staging", "DOSBox-X"] {
                        v.push(base.join(d));
                    }
                }
            }
            v
        }
        Platform::Linux => vec![
            h(".dosbox"),
            h(".config/dosbox"),
            h(".config/dosbox-staging"),
            h(".config/dosbox-x"),
            h(".var/app/io.github.dosbox-staging/config/dosbox"),
        ],
    }
}

/// The usual places for a DOS games folder.
fn common_dirs(home: &Path, p: Platform) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = ["DOSbox", "DOSBox", "dosbox", "DOS", "dos", "Games/DOS", "Documents/DOSBox", "Documents/DOS"]
        .iter()
        .map(|s| home.join(s))
        .collect();
    if p == Platform::Windows {
        for s in ["C:\\DOSBox", "C:\\DOS", "C:\\GAMES", "C:\\DOSGAMES"] {
            v.push(PathBuf::from(s));
        }
    }
    v
}

fn conf_files(dir: &Path) -> Vec<PathBuf> {
    names(dir)
        .into_iter()
        .filter(|n| {
            let l = n.to_lowercase();
            l.ends_with(".conf") && (l.contains("dosbox") || !dir.ends_with("Preferences"))
        })
        .map(|n| dir.join(n))
        .filter(|p| p.is_file())
        .collect()
}

/// A mounted drive is often the whole "hard disk" with the games one level down
/// (C:\GAMES): offer both.
fn with_games_child(p: &Path) -> Vec<PathBuf> {
    let mut v = vec![p.to_path_buf()];
    let list = names(p);
    for child in ["GAMES", "HDD"] {
        if let Some(real) = find_ci(&list, child) {
            let c = p.join(real);
            if c.is_dir() {
                v.extend(with_games_child(&c));
            }
        }
    }
    v
}

pub fn discover(home: &Path, p: Platform, cat: &Catalog) -> Vec<Candidate> {
    let mut raw: Vec<(PathBuf, String)> = Vec::new();

    let mut confs: Vec<PathBuf> = conf_dirs(home, p).iter().flat_map(|d| conf_files(d)).collect();
    for d in common_dirs(home, p) {
        confs.extend(conf_files(&d));
    }
    for conf in confs {
        let Ok(text) = fs::read_to_string(&conf) else { continue };
        let dir = conf.parent().unwrap_or(Path::new("/"));
        for m in mounts_in_conf(&text, dir, home) {
            for c in with_games_child(&m) {
                raw.push((c, format!("mounted in {}", conf.display())));
            }
        }
    }
    for d in common_dirs(home, p) {
        if d.is_dir() {
            for c in with_games_child(&d) {
                raw.push((c, "common location".into()));
            }
        }
    }

    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (path, source) in raw {
        if !path.is_dir() {
            continue;
        }
        let canon = fs::canonicalize(&path).unwrap_or(path.clone());
        if !seen.insert(canon.to_string_lossy().to_lowercase()) {
            continue;
        }
        let rows = scan(&path, cat);
        out.push(Candidate {
            path: path.to_string_lossy().into_owned(),
            source,
            known: rows.iter().filter(|r| r.is_known()).map(|r| &r.folder).collect::<BTreeSet<_>>().len(),
            folders: subdirs(&path).len(),
        });
    }
    // Most recognised games first; a config mount wins a tie with a common location.
    out.sort_by(|a, b| b.known.cmp(&a.known));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_mount_lines() {
        let home = Path::new("/home/u");
        let conf = "[sdl]\nmount c /nope\n[autoexec]\nmount -u c\nmount c /Users/u/DOSbox/HDD\nMOUNT D \"/Volumes/My CD\" -t cdrom\nmount e \"~/dos games\"\nmount f rel\nimgmount d x.iso\nc:\n";
        let m = mounts_in_conf(conf, Path::new("/etc/dosbox"), home);
        assert_eq!(m, vec![PathBuf::from("/Users/u/DOSbox/HDD"), home.join("dos games"), PathBuf::from("/etc/dosbox/rel")]);
    }

    #[test]
    fn finds_games_folder_through_a_config_file() {
        let cat = Catalog::builtin();
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        let hdd = home.join("Retro/HDD");
        fs::create_dir_all(hdd.join("GAMES/doom")).unwrap();
        fs::write(hdd.join("GAMES/doom/DOOM.WAD"), "x").unwrap();
        fs::create_dir_all(hdd.join("GAMES/civ")).unwrap();
        fs::write(hdd.join("GAMES/civ/CIV.EXE"), "x").unwrap();
        let prefs = home.join(".dosbox");
        fs::create_dir_all(&prefs).unwrap();
        fs::write(prefs.join("dosbox-staging.conf"), format!("[autoexec]\nmount c \"{}\"\n", hdd.display())).unwrap();

        let c = discover(home, Platform::Linux, &cat);
        assert_eq!(c[0].path, hdd.join("GAMES").to_string_lossy());
        assert_eq!(c[0].known, 2);
        assert!(c[0].source.contains("dosbox-staging.conf"));
    }
}
