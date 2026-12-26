//! Checks GitHub for a newer DOSlib release, and on Windows downloads and starts its installer; on a Mac it puts the new app in the place of this one.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::platform::Platform;

pub const LATEST: &str = "https://api.github.com/repos/mormitech/dos-library/releases/latest";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Update {
    pub version: String,
    pub page: String,
    pub asset_name: String,
    pub asset_url: String,
    /// Mac: the app itself, packed. The dmg above is for doing it by hand.
    #[serde(default)]
    pub app_url: Option<String>,
}

fn nums(v: &str) -> Vec<u64> {
    v.trim().trim_start_matches(['v', 'V']).split(['.', '-', '+']).map_while(|p| p.parse().ok()).collect()
}

/// Is `latest` a higher version than `current`?
pub fn newer(latest: &str, current: &str) -> bool {
    let (a, b) = (nums(latest), nums(current));
    (0..a.len().max(b.len())).map(|i| (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0))).find(|(x, y)| x != y).map_or(false, |(x, y)| x > y)
}

fn wanted(p: Platform, name: &str) -> bool {
    match p {
        Platform::Windows => name.ends_with("x64-setup.exe"),
        Platform::MacOS => name.ends_with("universal.dmg"),
        Platform::Linux => name.ends_with(".AppImage"),
    }
}

/// The update described by a GitHub "latest release" answer, if it is newer than `current`.
pub fn parse(json: &str, current: &str, p: Platform) -> Result<Option<Update>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let tag = v["tag_name"].as_str().ok_or("no release found")?;
    if !newer(tag, current) {
        return Ok(None);
    }
    let find = |f: &dyn Fn(&str) -> bool| v["assets"].as_array().and_then(|a| a.iter().find(|x| x["name"].as_str().map_or(false, f)));
    let asset = find(&|n| wanted(p, n))
        .ok_or("the new release has no installer for this system yet")?;
    Ok(Some(Update {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        page: v["html_url"].as_str().unwrap_or("https://github.com/mormitech/dos-library/releases").to_string(),
        asset_name: asset["name"].as_str().unwrap_or_default().to_string(),
        asset_url: asset["browser_download_url"].as_str().ok_or("no download address")?.to_string(),
        app_url: if p == Platform::MacOS { find(&|n| n.ends_with(".app.tar.gz")).and_then(|x| x["browser_download_url"].as_str()).map(String::from) } else { None },
    }))
}

pub fn curl() -> Command {
    let mut c = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // no console window
    }
    c.args(["-fsSL", "--max-time", "20", "-H", "User-Agent: dos-library", "-H", "Accept: application/vnd.github+json"]);
    c
}

pub fn check(current: &str) -> Result<Option<Update>, String> {
    let out = curl().arg(LATEST).output().map_err(|e| format!("can't run curl: {e}"))?;
    if !out.status.success() {
        return Err("couldn't reach GitHub".into());
    }
    parse(&String::from_utf8_lossy(&out.stdout), current, Platform::current())
}

fn download(url: &str, file: &Path) -> Result<(), String> {
    if !url.starts_with("https://github.com/mormitech/dos-library/releases/download/") {
        return Err("unexpected download address".into());
    }
    let st = curl().args(["--connect-timeout", "20", "--max-time", "600", "-o"]).arg(file).arg(url).status().map_err(|e| e.to_string())?;
    if st.success() { Ok(()) } else { Err("the download failed".into()) }
}

/// Windows: download the installer into `dir` and start it. Mac: put the new app in the place of this one and start it. The caller then quits the app.
pub fn download_and_run(u: &Update, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    if cfg!(target_os = "macos") {
        let app = this_app(&std::env::current_exe().map_err(|e| e.to_string())?)?;
        let packed = dir.join("DOSlib.app.tar.gz");
        download(u.app_url.as_deref().ok_or("this release has no app to install from here")?, &packed)?;
        replace_app(&packed, &u.version, &app)?;
        let _ = std::fs::remove_file(&packed);
        // a moment later, when this one has gone
        Command::new("/bin/sh").args(["-c", "sleep 1; exec /usr/bin/open -n \"$0\""]).arg(&app).spawn().map_err(|e| e.to_string())?;
        return Ok(());
    }
    let file = dir.join(&u.asset_name);
    download(&u.asset_url, &file)?;
    Command::new(&file).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// The .app this program runs from, if it can be replaced there.
fn this_app(exe: &Path) -> Result<PathBuf, String> {
    let app = exe.ancestors().find(|p| p.extension().map_or(false, |e| e == "app")).ok_or("DOSlib does not run from an app")?;
    if app.starts_with("/Volumes") || app.to_string_lossy().contains("/AppTranslocation/") {
        return Err("DOSlib is not in the Applications folder. Move it there, open it again and try once more".into());
    }
    Ok(app.to_path_buf())
}

fn plist(app: &Path, key: &str) -> String {
    let out = Command::new("/usr/bin/plutil").args(["-extract", key, "raw"]).arg(app.join("Contents/Info.plist")).output();
    out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

/// Unpack beside the old app, look at it, then change the two with renames: there is always a complete app, also when something fails.
fn replace_app(packed: &Path, version: &str, app: &Path) -> Result<(), String> {
    let parent = app.parent().ok_or("no folder")?;
    let work = parent.join(format!(".DOSlib-update-{}", std::process::id()));
    std::fs::create_dir(&work).map_err(|e| format!("macOS does not let DOSlib change {}: {e}", parent.display()))?;
    let result = (|| {
        let st = Command::new("/usr/bin/tar").arg("-xzf").arg(packed).arg("-C").arg(&work).status().map_err(|e| e.to_string())?;
        let new = work.join("DOSlib.app");
        if !st.success() || plist(&new, "CFBundleIdentifier") != "doslib" || plist(&new, "CFBundleShortVersionString") != version {
            return Err("the downloaded app is damaged".to_string());
        }
        let old = work.join("old.app");
        std::fs::rename(app, &old).map_err(|e| format!("macOS does not let DOSlib replace itself: {e}"))?;
        if let Err(e) = std::fs::rename(&new, app) {
            let _ = std::fs::rename(&old, app);
            return Err(format!("macOS does not let DOSlib replace itself: {e}"));
        }
        Ok(())
    })();
    if app.exists() {
        let _ = std::fs::remove_dir_all(&work); // only what was put here above
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer("v1.3.2", "1.3.1") && newer("1.10.0", "1.9.9") && newer("2.0", "1.9.9"));
        assert!(!newer("v1.3.1", "1.3.1") && !newer("1.3.0", "1.3.1") && !newer("junk", "1.3.1"));
    }

    #[test]
    fn where_the_app_is() {
        assert_eq!(this_app(Path::new("/Applications/DOSlib.app/Contents/MacOS/dos-library")).unwrap(), Path::new("/Applications/DOSlib.app"));
        assert!(this_app(Path::new("/Volumes/DOSlib/DOSlib.app/Contents/MacOS/dos-library")).is_err());
        assert!(this_app(Path::new("/private/var/folders/x/AppTranslocation/1/d/DOSlib.app/Contents/MacOS/dos-library")).is_err());
        assert!(this_app(Path::new("/tmp/target/debug/dos-library")).is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn replaces_the_app() {
        let dir = std::env::temp_dir().join(format!("doslib-update-test-{}", std::process::id()));
        let make = |root: &Path, version: &str| {
            let c = root.join("DOSlib.app/Contents");
            std::fs::create_dir_all(&c).unwrap();
            std::fs::write(c.join("Info.plist"), format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>doslib</string><key>CFBundleShortVersionString</key><string>{version}</string></dict></plist>")).unwrap();
        };
        make(&dir.join("new"), "2.0.0");
        make(&dir.join("Applications"), "1.0.0");
        let packed = dir.join("a.tar.gz");
        assert!(Command::new("/usr/bin/tar").arg("-czf").arg(&packed).arg("-C").arg(dir.join("new")).arg("DOSlib.app").status().unwrap().success());
        let app = dir.join("Applications/DOSlib.app");
        assert!(replace_app(&packed, "3.0.0", &app).is_err()); // another one than expected
        assert_eq!(plist(&app, "CFBundleShortVersionString"), "1.0.0");
        replace_app(&packed, "2.0.0", &app).unwrap();
        assert_eq!(plist(&app, "CFBundleShortVersionString"), "2.0.0");
        assert_eq!(std::fs::read_dir(dir.join("Applications")).unwrap().count(), 1); // nothing is left behind
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn picks_the_installer() {
        let j = r#"{"tag_name":"v1.4.0","html_url":"https://github.com/mormitech/dos-library/releases/tag/v1.4.0","assets":[
          {"name":"DOS.Library_1.4.0_universal.dmg","browser_download_url":"https://x/a.dmg"},
          {"name":"DOSlib_universal.app.tar.gz","browser_download_url":"https://x/a.tar.gz"},
          {"name":"DOS.Library_1.4.0_x64-setup.exe","browser_download_url":"https://x/s.exe"},
          {"name":"DOS.Library_1.4.0_amd64.AppImage","browser_download_url":"https://x/a.AppImage"}]}"#;
        let u = parse(j, "1.3.1", Platform::Windows).unwrap().unwrap();
        assert_eq!((u.version.as_str(), u.asset_url.as_str()), ("1.4.0", "https://x/s.exe"));
        assert_eq!(u.app_url, None);
        let m = parse(j, "1.3.1", Platform::MacOS).unwrap().unwrap();
        assert_eq!((m.asset_name.as_str(), m.app_url.as_deref()), ("DOS.Library_1.4.0_universal.dmg", Some("https://x/a.tar.gz")));
        assert_eq!(parse(j, "1.4.0", Platform::Windows).unwrap(), None);
        assert!(parse(r#"{"tag_name":"v1.4.0","assets":[]}"#, "1.3.1", Platform::Windows).is_err());
    }
}
