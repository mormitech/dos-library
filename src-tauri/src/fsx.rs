//! File helpers. DOS file names are matched case-insensitively everywhere.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Names of the entries of a folder (empty if it can't be read).
pub fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    v.sort_by_key(|s| s.to_lowercase());
    v
}

/// Sub-folder names, sorted, without hidden ones (starting with `.` or `_`).
pub fn subdirs(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| !n.starts_with('.') && !n.starts_with('_'))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|s| s.to_lowercase());
    v
}

/// The real spelling of `name` in `list`, compared case-insensitively.
pub fn find_ci<'a>(list: &'a [String], name: &str) -> Option<&'a String> {
    list.iter().find(|x| x.eq_ignore_ascii_case(name))
}

pub fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<u64> {
    if src.is_file() {
        if let Some(p) = dst.parent() {
            fs::create_dir_all(p)?;
        }
        fs::copy(src, dst)?;
        return Ok(1);
    }
    fs::create_dir_all(dst)?;
    let mut n = 0;
    for e in fs::read_dir(src)? {
        let e = e?;
        let t = e.file_type()?;
        let to = dst.join(e.file_name());
        if t.is_dir() {
            n += copy_tree(&e.path(), &to)?;
        } else if t.is_file() {
            fs::copy(e.path(), to)?;
            n += 1;
        }
    }
    Ok(n)
}

/// Copy the files of `src` whose names match `re` (case-insensitive) into `dst`.
pub fn copy_match(src: &Path, re: &str, dst: &Path) -> Result<u64, String> {
    let re = regex::RegexBuilder::new(re).case_insensitive(true).build().map_err(|e| e.to_string())?;
    fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let mut n = 0;
    for name in names(src) {
        let p = src.join(&name);
        if p.is_file() && re.is_match(&name) {
            fs::copy(&p, dst.join(&name)).map_err(|e| format!("{}: {e}", p.display()))?;
            n += 1;
        }
    }
    Ok(n)
}

/// Copy the listed sub-folders of `src` (found case-insensitively) into `dst`, keeping the listed spelling.
pub fn copy_dirs(src: &Path, dirs: &[String], dst: &Path) -> Result<u64, String> {
    let list = names(src);
    let mut n = 0;
    for d in dirs {
        if let Some(real) = find_ci(&list, d) {
            n += copy_tree(&src.join(real), &dst.join(d)).map_err(|e| format!("{d}: {e}"))?;
        }
    }
    Ok(n)
}

/// Set zero-based lines of the files (found case-insensitively in `dir`).
/// The first patch keeps a `.orig` copy; every patch starts again from it,
/// so an empty `set` restores the original.
pub fn patch_lines(dir: &Path, files: &[String], set: &[(usize, String)]) -> Result<u64, String> {
    let list = names(dir);
    let mut n = 0;
    for f in files {
        let Some(real) = find_ci(&list, f) else { continue };
        let path = dir.join(real);
        let orig = dir.join(format!("{real}.orig"));
        if !orig.exists() {
            fs::copy(&path, &orig).map_err(|e| format!("{}: {e}", orig.display()))?;
        }
        let bytes = fs::read(&orig).map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&bytes);
        let mut lines: Vec<String> = text.split('\n').map(|l| l.trim_end_matches('\r').to_string()).collect();
        for (i, v) in set {
            if *i < lines.len() {
                lines[*i] = v.clone();
            }
        }
        fs::write(&path, lines.join("\r\n")).map_err(|e| e.to_string())?;
        n += 1;
    }
    Ok(n)
}

/// Undo `patch_lines`: put the kept originals back. Without one there is nothing to do, so later changes by the game stay.
pub fn unpatch(dir: &Path, files: &[String]) -> Result<(), String> {
    let list = names(dir);
    for f in files {
        if let Some(orig) = find_ci(&list, &format!("{f}.orig")) {
            let path = dir.join(orig);
            fs::rename(&path, path.with_extension("")).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// Set `section` -> `key` = `value` entries in an INI file, creating it if needed and
/// keeping its other lines. Sections and keys are matched case-insensitively.
pub fn write_ini(path: &Path, set: &[(String, String, String)]) -> Result<(), String> {
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    for (section, key, value) in set {
        let header = format!("[{section}]");
        let start = lines.iter().position(|l| l.trim().eq_ignore_ascii_case(&header));
        let start = match start {
            Some(i) => i,
            None => {
                if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                    lines.push(String::new());
                }
                lines.push(header);
                lines.len() - 1
            }
        };
        let end = lines[start + 1..].iter().position(|l| l.trim_start().starts_with('[')).map_or(lines.len(), |i| start + 1 + i);
        let found = (start + 1..end).find(|&i| {
            let l = lines[i].trim_start();
            !l.starts_with(';') && l.split('=').next().is_some_and(|k| k.trim().eq_ignore_ascii_case(key))
        });
        let line = format!("{key} = {value}");
        match found {
            Some(i) => lines[i] = line,
            None => {
                // after the section's last non-empty line
                let mut at = end;
                while at > start + 1 && lines[at - 1].trim().is_empty() {
                    at -= 1;
                }
                lines.insert(at, line);
            }
        }
    }
    if let Some(d) = path.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    fs::write(path, lines.join("\n") + "\n").map_err(|e| format!("{}: {e}", path.display()))
}

/// True if the DOS executable is PKLITE-compressed.
pub fn is_pklite(path: &Path) -> bool {
    let mut buf = [0u8; 64];
    let Ok(mut f) = fs::File::open(path) else { return false };
    let Ok(n) = f.read(&mut buf) else { return false };
    n >= 40 && buf[28..40].windows(6).any(|w| w == b"PKLITE")
}

/// Look a bare command name up on PATH (plus the usual package-manager folders,
/// which apps started from the Finder don't have on PATH).
pub fn which(cmd: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    for extra in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/var/lib/flatpak/exports/bin"] {
        dirs.push(PathBuf::from(extra));
    }
    let exts: &[&str] = if cfg!(windows) { &["", ".exe", ".bat", ".cmd"] } else { &[""] };
    for d in dirs {
        for ext in exts {
            let p = d.join(format!("{cmd}{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_ci_ignores_case() {
        let list = vec!["Doom.Wad".to_string(), "x".to_string()];
        assert_eq!(find_ci(&list, "DOOM.WAD").map(|s| s.as_str()), Some("Doom.Wad"));
        assert!(find_ci(&list, "DOOM2.WAD").is_none());
    }

    #[test]
    fn patch_lines_keeps_original() {
        let t = tempfile::tempdir().unwrap();
        fs::write(t.path().join("keymap_0.txt"), "a\r\nb\r\nc").unwrap();
        let files = vec!["KEYMAP_0.TXT".to_string()];
        patch_lines(t.path(), &files, &[(1, "X".into())]).unwrap();
        assert_eq!(fs::read_to_string(t.path().join("keymap_0.txt")).unwrap(), "a\r\nX\r\nc");
        patch_lines(t.path(), &files, &[(0, "Y".into())]).unwrap();
        assert_eq!(fs::read_to_string(t.path().join("keymap_0.txt")).unwrap(), "Y\r\nb\r\nc");
        patch_lines(t.path(), &files, &[]).unwrap();
        assert_eq!(fs::read_to_string(t.path().join("keymap_0.txt")).unwrap(), "a\r\nb\r\nc");
    }

    #[test]
    fn copy_match_and_dirs() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        fs::create_dir_all(src.join("geodata")).unwrap();
        fs::write(src.join("geodata/a.dat"), "1").unwrap();
        fs::write(src.join("DUNE.PAK"), "1").unwrap();
        fs::write(src.join("readme.txt"), "1").unwrap();
        let dst = t.path().join("dst");
        assert_eq!(copy_match(&src, r"\.pak$", &dst).unwrap(), 1);
        assert!(dst.join("DUNE.PAK").exists() && !dst.join("readme.txt").exists());
        assert_eq!(copy_dirs(&src, &["GEODATA".into(), "MAPS".into()], &dst).unwrap(), 1);
        assert!(dst.join("GEODATA/a.dat").exists());
    }

    #[test]
    fn write_ini_merges() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("dethrace.ini");
        fs::write(&p, "[General]\nCdCheck = 0\n\n[slop]\n; Width = 1\nwidth = 640\nMsaa = 8\n").unwrap();
        let set = |s: &str, k: &str, v: &str| (s.to_string(), k.to_string(), v.to_string());
        write_ini(&p, &[set("Slop", "Width", "3440"), set("Slop", "Height", "1440"), set("Sound", "Enabled", "1")]).unwrap();
        assert_eq!(
            fs::read_to_string(&p).unwrap(),
            "[General]\nCdCheck = 0\n\n[slop]\n; Width = 1\nWidth = 3440\nMsaa = 8\nHeight = 1440\n\n[Sound]\nEnabled = 1\n"
        );
        let q = t.path().join("new/x.ini");
        write_ini(&q, &[set("A", "b", "c")]).unwrap();
        assert_eq!(fs::read_to_string(&q).unwrap(), "[A]\nb = c\n");
    }

    #[test]
    fn pklite_detection() {
        let t = tempfile::tempdir().unwrap();
        let mut b = vec![0u8; 64];
        b[30..36].copy_from_slice(b"PKLITE");
        fs::write(t.path().join("UGH.EXE"), &b).unwrap();
        fs::write(t.path().join("PLAIN.EXE"), vec![0u8; 64]).unwrap();
        assert!(is_pklite(&t.path().join("UGH.EXE")));
        assert!(!is_pklite(&t.path().join("PLAIN.EXE")));
    }
}
