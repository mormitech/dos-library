//! Matching the folders of a games folder against the catalog.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::catalog::Catalog;
use crate::fsx::{find_ci, names, subdirs};

/// One game found in the games folder.
#[derive(Debug, Clone)]
pub struct Found {
    /// Stable id: `<folder>|<game id>` (`?` for a folder the catalog doesn't know).
    pub key: String,
    pub folder: String,
    /// Index into `Catalog::games`, `None` for an unknown folder.
    pub game: Option<usize>,
    /// The folder with the game's files (the matched folder, or its `sub` folder).
    pub src: PathBuf,
    /// Entry names of `src`.
    pub src_list: Vec<String>,
    /// Folder name of the game's copy in the games-data folder.
    pub slug: String,
}

impl Found {
    pub fn is_known(&self) -> bool {
        self.game.is_some()
    }
}

/// Scan every sub-folder of `root`. A folder can hold several remake games
/// (Monkey Island 1 and 2 in sub-folders); a DOSBox-only match ends the search
/// for that folder, and a folder nothing matches becomes an unknown DOSBox entry.
pub fn scan(root: &Path, cat: &Catalog) -> Vec<Found> {
    let mut out = Vec::new();
    let mut taken = BTreeSet::new();
    for folder in subdirs(root) {
        let base = root.join(&folder);
        let here = names(&base);
        let mut matched = false;
        for (i, g) in cat.games.iter().enumerate() {
            let (src, list) = match &g.sub {
                Some(sub) => match find_ci(&here, sub) {
                    Some(real) => {
                        let p = base.join(real);
                        let l = names(&p);
                        (p, l)
                    }
                    None => continue,
                },
                None => (base.clone(), here.clone()),
            };
            if !g.detect.iter().all(|f| find_ci(&list, f).is_some()) {
                continue;
            }
            if matched && g.is_dosbox_only() {
                continue;
            }
            matched = true;
            let mut slug = g.slug();
            let sub_key = g.sub.clone().unwrap_or_default();
            if taken.contains(&(slug.clone(), sub_key.clone())) {
                slug = format!("{slug} ({folder})");
            }
            taken.insert((slug.clone(), sub_key));
            out.push(Found { key: format!("{folder}|{}", g.id), folder: folder.clone(), game: Some(i), src, src_list: list, slug });
            if g.is_dosbox_only() {
                break;
            }
        }
        if !matched {
            out.push(Found { key: format!("{folder}|?"), folder: folder.clone(), game: None, src: base, src_list: here, slug: folder.clone() });
        }
    }
    out
}

/// DOS programs in a folder listing.
pub fn executables(list: &[String]) -> Vec<String> {
    list.iter()
        .filter(|n| {
            let l = n.to_lowercase();
            l.ends_with(".exe") || l.ends_with(".bat") || l.ends_with(".com")
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"x").unwrap();
    }

    #[test]
    fn matches_known_games_and_unknown_folders() {
        let cat = Catalog::builtin();
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("doom/doom.wad"));
        touch(&r.join("doom/DOOM.EXE"));
        touch(&r.join("MI1-2/monkey1/MONKEY.000"));
        touch(&r.join("MI1-2/MONKEY2/monkey2.000"));
        touch(&r.join("carma/CARMA95.EXE"));
        fs::create_dir_all(r.join("carma/DATA")).unwrap();
        touch(&r.join("civ/CIV.EXE"));
        touch(&r.join("mystery/GAME.EXE"));
        fs::create_dir_all(r.join(".hidden")).unwrap();

        let rows = scan(r, &cat);
        let keys: Vec<&str> = rows.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, ["carma|carma", "civ|civ", "doom|doom", "MI1-2|monkey", "MI1-2|monkey2", "mystery|?"]);

        let mi: Vec<&Found> = rows.iter().filter(|f| f.folder == "MI1-2").collect();
        assert_eq!(mi[0].slug, "Monkey Island 1-2");
        assert_eq!(mi[1].slug, "Monkey Island 1-2");
        assert!(mi[0].src.ends_with("monkey1"));
        assert!(!rows.last().unwrap().is_known());
    }

    #[test]
    fn same_game_twice_gets_folder_in_slug() {
        let cat = Catalog::builtin();
        let t = tempfile::tempdir().unwrap();
        touch(&t.path().join("doom/DOOM.WAD"));
        touch(&t.path().join("doom-copy/DOOM.WAD"));
        let rows = scan(t.path(), &cat);
        assert_eq!(rows[0].slug, "Doom");
        assert_eq!(rows[1].slug, "Doom (doom-copy)");
    }

    #[test]
    fn executables_are_dos_programs() {
        let l = vec!["A.EXE".into(), "go.bat".into(), "x.com".into(), "readme.txt".into()];
        assert_eq!(executables(&l), ["A.EXE", "go.bat", "x.com"]);
    }
}
