//! Checks GitHub for a newer DOS Library release, and on Windows downloads and starts its installer.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

use crate::platform::Platform;

pub const LATEST: &str = "https://api.github.com/repos/mormitech/dos-library/releases/latest";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Update {
    pub version: String,
    pub page: String,
    pub asset_name: String,
    pub asset_url: String,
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
    let asset = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str().map_or(false, |n| wanted(p, n))))
        .ok_or("the new release has no installer for this system yet")?;
    Ok(Some(Update {
        version: tag.trim_start_matches(['v', 'V']).to_string(),
        page: v["html_url"].as_str().unwrap_or("https://github.com/mormitech/dos-library/releases").to_string(),
        asset_name: asset["name"].as_str().unwrap_or_default().to_string(),
        asset_url: asset["browser_download_url"].as_str().ok_or("no download address")?.to_string(),
    }))
}

fn curl() -> Command {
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

/// Windows: download the installer into `dir` and start it. The caller then quits the app.
pub fn download_and_run(u: &Update, dir: &Path) -> Result<(), String> {
    if !u.asset_url.starts_with("https://github.com/mormitech/dos-library/releases/download/") {
        return Err("unexpected download address".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let file = dir.join(&u.asset_name);
    let st = curl().args(["--max-time", "600", "-o"]).arg(&file).arg(&u.asset_url).status().map_err(|e| e.to_string())?;
    if !st.success() {
        return Err("download failed".into());
    }
    Command::new(&file).spawn().map_err(|e| e.to_string())?;
    Ok(())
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
    fn picks_the_installer() {
        let j = r#"{"tag_name":"v1.4.0","html_url":"https://github.com/mormitech/dos-library/releases/tag/v1.4.0","assets":[
          {"name":"DOS.Library_1.4.0_universal.dmg","browser_download_url":"https://x/a.dmg"},
          {"name":"DOS.Library_1.4.0_x64-setup.exe","browser_download_url":"https://x/s.exe"},
          {"name":"DOS.Library_1.4.0_amd64.AppImage","browser_download_url":"https://x/a.AppImage"}]}"#;
        let u = parse(j, "1.3.1", Platform::Windows).unwrap().unwrap();
        assert_eq!((u.version.as_str(), u.asset_url.as_str()), ("1.4.0", "https://x/s.exe"));
        assert_eq!(parse(j, "1.3.1", Platform::MacOS).unwrap().unwrap().asset_name, "DOS.Library_1.4.0_universal.dmg");
        assert_eq!(parse(j, "1.4.0", Platform::Windows).unwrap(), None);
        assert!(parse(r#"{"tag_name":"v1.4.0","assets":[]}"#, "1.3.1", Platform::Windows).is_err());
    }
}
