//! Newer releases of the engines: asks each engine's own release page, so that a new version can be
//! installed without a new DOSlib. The catalog says where an engine comes from and how to unpack it;
//! what was installed later is kept in `doslib-engines.json` in the engines folder and laid over the catalog.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::catalog::{Catalog, Engine, EngineBuild, Kind};
use crate::library::Env;
use crate::platform::Platform;

const FILE: &str = "doslib-engines.json";

/// One release of an engine, as downloaded (or to be downloaded).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub exe: Option<String>,
    pub find: Option<String>,
    /// When the download was last changed on the server: tells the builds of a rolling release apart.
    pub stamp: String,
    /// When it was installed (seconds since 1970).
    pub at: u64,
    /// An older version the user chose: it stays, also when a later DOSlib knows a newer one.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// A pre-release, which is only offered to users who want beta versions.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub beta: bool,
}

pub type Records = BTreeMap<String, Release>;

/// Projects that got a new name: old and new. GitHub forwards the old addresses, but lists the downloads under the new name.
const RENAMED: [(&str, &str); 1] = [("https://github.com/mormitech/dethrace-wide/", "https://github.com/mormitech/mormiRace/")];

pub fn load(engines_dir: &Path) -> Records {
    let mut all: Records = std::fs::read_to_string(engines_dir.join(FILE)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    for r in all.values_mut() {
        for (old, new) in RENAMED {
            if let Some(rest) = r.url.strip_prefix(old) {
                r.url = format!("{new}{rest}");
            }
        }
    }
    all
}

pub fn remember(engines_dir: &Path, id: &str, r: Release) -> Result<(), String> {
    let mut all = load(engines_dir);
    all.insert(id.to_string(), r);
    std::fs::write(engines_dir.join(FILE), serde_json::to_string_pretty(&all).unwrap()).map_err(|e| e.to_string())
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A download on a site with GitHub-like releases.
struct Repo {
    /// Address that lists the releases.
    api: String,
    /// What every download address of this project starts with.
    downloads: String,
    tag: String,
    asset: String,
}

fn repo(url: &str) -> Option<Repo> {
    let m = Regex::new(r"^(https://(github\.com|codeberg\.org)/([\w.-]+/[\w.-]+)/releases/download/)([^/]+)/([^/]+)$").unwrap().captures(url)?;
    Some(Repo {
        api: match &m[2] {
            "github.com" => format!("https://api.github.com/repos/{}/releases?per_page=100", &m[3]),
            _ => format!("https://codeberg.org/api/v1/repos/{}/releases?limit=50", &m[3]),
        },
        downloads: m[1].to_string(),
        tag: m[4].to_string(),
        asset: m[5].to_string(),
    })
}

/// A tag's project name and version: `s25client_0.9.5-20261201` is `s25client` and `0.9.5-20261201`.
/// `None` for a rolling tag such as `latest`.
fn split_tag(tag: &str) -> Option<(String, String)> {
    let m = Regex::new(r"(?i)^(.*?)[-_]?v?(\d+(?:\.\d+)+.*)$").unwrap().captures(tag)?;
    Some((m[1].to_lowercase(), m[2].to_string()))
}

/// The version written in a file name or address.
fn version_in(s: &str) -> Option<String> {
    Regex::new(r"\d+(?:\.\d+)+(?:-\d+-[0-9a-f]{6,})?|\d{4}(?:_\d+)+|\b[0-9a-f]{7,40}\b").unwrap().find(s).map(|m| m.as_str().to_string())
}

fn nums(s: &str) -> Vec<u64> {
    Regex::new(r"\d+").unwrap().find_iter(s).filter_map(|m| m.as_str().parse().ok()).collect()
}

fn cmp_nums(a: &[u64], b: &[u64]) -> Ordering {
    let at = |v: &[u64], i: usize| v.get(i).copied().unwrap_or(0);
    (0..a.len().max(b.len())).map(|i| at(a, i).cmp(&at(b, i))).find(|o| o.is_ne()).unwrap_or(Ordering::Equal)
}

/// Compare versions: 1.0.0-beta.3 < 1.0.0 < 1.0.0-20270101 < 1.0.1
pub fn compare(a: &str, b: &str) -> Ordering {
    let head = Regex::new(r"^\d+(?:[._]\d+)*").unwrap();
    let pre = Regex::new(r"(?i)alpha|beta|rc|pre").unwrap();
    let cut = |s: &str| head.find(s).map_or(0, |m| m.end());
    let ((ha, ra), (hb, rb)) = (a.split_at(cut(a)), b.split_at(cut(b)));
    cmp_nums(&nums(ha), &nums(hb))
        .then_with(|| pre.is_match(rb).cmp(&pre.is_match(ra)))
        .then_with(|| cmp_nums(&nums(ra), &nums(rb)))
}

/// Finds the same file in another release: the file name with its version left open.
fn asset_pattern(asset: &str, version: Option<&str>) -> Regex {
    let any = r"[0-9][0-9A-Za-z.+_-]*";
    let mut pat = None;
    match version {
        Some(v) => {
            for v in [v.to_string(), v.replace('_', "-")] {
                if let Some(i) = asset.find(&v) {
                    // "1.11.0b-windows": the letter belongs to the version
                    let rest = Regex::new(r"^[a-z]([^0-9A-Za-z])").unwrap().replace(&asset[i + v.len()..], "$1").into_owned();
                    pat = Some(format!("{}{any}{}", regex::escape(&asset[..i]), regex::escape(&rest)));
                    break;
                }
            }
        }
        None => {
            if let Some(v) = version_in(asset) {
                let any = if v.contains('.') { any } else { "[0-9a-f]{7,40}" };
                pat = Some(regex::escape(asset).replace(&regex::escape(&v), any));
            }
        }
    }
    Regex::new(&format!("(?i)^{}$", pat.unwrap_or_else(|| regex::escape(asset)))).unwrap()
}

fn swap(s: &Option<String>, pairs: &[(&str, &str)]) -> Option<String> {
    s.as_ref().map(|s| pairs.iter().find(|(old, _)| !old.is_empty() && s.contains(old)).map_or_else(|| s.clone(), |(old, new)| s.replace(old, new)))
}

fn stem(asset: &str) -> &str {
    asset.rsplit_once('.').map_or(asset, |x| x.0)
}

/// The releases in a list of releases that have the engine's file for this platform, newest first; never empty.
/// Pre-releases are only among them with `beta`, or if the catalog itself names one (`only_pre`): some projects have nothing else.
fn all(json: &str, r: &Repo, b: &EngineBuild, beta: bool, only_pre: bool) -> Result<Vec<Release>, String> {
    let list: serde_json::Value = serde_json::from_str(json).map_err(|_| "the release page gave no usable answer")?;
    let list = list.as_array().ok_or("the release page gave no usable answer")?;
    let current = split_tag(&r.tag);
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let is_pre = |x: &serde_json::Value| x["prerelease"].as_bool().unwrap_or(false);
    let only_pre = only_pre && list.iter().any(|x| x["tag_name"] == r.tag.as_str() && is_pre(x));
    let pattern = match &b.resolve {
        Some(x) => Regex::new(&x.pattern).map_err(|e| e.to_string())?,
        None => asset_pattern(&r.asset, current.as_ref().map(|c| c.1.as_str())),
    };
    let mut found: Vec<Release> = Vec::new();
    for x in list {
        let tag = text(&x["tag_name"]);
        let version = match (&current, split_tag(&tag)) {
            (Some(c), Some(t)) if c.0 == t.0 && (beta || only_pre || !is_pre(x)) => t.1,
            (None, _) if tag == r.tag => String::new(),
            _ => continue,
        };
        if x["draft"].as_bool().unwrap_or(false) {
            continue;
        }
        let Some(a) = x["assets"].as_array().and_then(|a| a.iter().find(|a| pattern.is_match(a["name"].as_str().unwrap_or_default()))) else { continue };
        let (name, url) = (text(&a["name"]), text(&a["browser_download_url"]));
        // Only ever download from the project's own releases
        if !url.starts_with(&r.downloads) || url.contains(['\'', '"', ' ', '\n']) {
            continue;
        }
        let stamp = [&a["updated_at"], &a["created_at"]].iter().map(|v| text(v)).find(|s| !s.is_empty()).unwrap_or_default();
        let old = current.as_ref().map_or("", |c| c.1.as_str());
        let pairs = [(stem(&r.asset), stem(&name)), (old, version.as_str())];
        found.push(Release {
            exe: swap(&b.exe, &pairs),
            find: swap(&b.find, &pairs),
            version: if version.is_empty() { version_in(&name).unwrap_or_else(|| stamp.chars().take(10).collect()) } else { version },
            url,
            stamp,
            beta: is_pre(x) && !only_pre && current.is_some(),
            ..Release::default()
        });
    }
    found.sort_by(|a, b| compare(&b.version, &a.version));
    found.dedup_by(|a, b| a.version == b.version);
    if current.is_none() {
        found.truncate(1); // a rolling release has only its present build
    }
    if found.is_empty() && list.len() >= 100 {
        // A busy page shared by many projects: the known release is older than all of these, and none of them is this project's
        found.extend(known(b));
    }
    if found.is_empty() {
        return Err("no release with a download for this system was found".into());
    }
    Ok(found)
}

/// The newest version named on a project's own page.
fn newest_on_page(text: &str, pattern: &str, b: &EngineBuild) -> Result<Release, String> {
    let url = b.url.as_deref().ok_or("no download address")?;
    let old = version_in(url).ok_or("no version in the download address")?;
    let re = Regex::new(pattern).map_err(|e| e.to_string())?;
    let new = re.captures_iter(text).map(|c| c[1].to_string()).max_by(|a, b| compare(a, b)).ok_or("the release page names no version")?;
    let pairs = [(old.as_str(), new.as_str())];
    Ok(Release { url: url.replace(&old, &new), exe: swap(&b.exe, &pairs), find: swap(&b.find, &pairs), version: new.clone(), ..Release::default() })
}

/// The release the catalog (or what was laid over it) names.
pub fn known(b: &EngineBuild) -> Option<Release> {
    let url = b.url.clone()?;
    let version = match repo(&url) {
        Some(r) => split_tag(&r.tag).map(|t| t.1).or_else(|| version_in(&r.asset)),
        None => version_in(&url),
    };
    Some(Release { version: version.unwrap_or_default(), url, exe: b.exe.clone(), find: b.find.clone(), ..Release::default() })
}

fn rolling(url: &str) -> bool {
    repo(url).is_some_and(|r| split_tag(&r.tag).is_none())
}

fn newer(a: &Release, b: &Release) -> bool {
    if rolling(&b.url) {
        a.url != b.url || (!a.stamp.is_empty() && !b.stamp.is_empty() && a.stamp != b.stamp)
    } else {
        compare(&a.version, &b.version).is_gt()
    }
}

fn build_mut(e: &mut Engine, p: Platform) -> Option<&mut EngineBuild> {
    match p {
        Platform::MacOS => e.macos.as_mut(),
        Platform::Windows => e.windows.as_mut(),
        Platform::Linux => e.linux.as_mut(),
    }
}

/// Make the catalog's engine be this release.
pub fn apply(e: &mut Engine, r: &Release, p: Platform) {
    let Some(b) = build_mut(e, p) else { return };
    let old = known(b).map(|k| k.version).unwrap_or_default();
    b.url = Some(r.url.clone());
    b.exe = r.exe.clone();
    b.find = r.find.clone();
    b.resolve = None;
    if !old.is_empty() {
        e.name = e.name.replace(&old, &r.version);
    }
}

/// The catalog with the newer releases that were installed on this computer.
pub fn overlay(cat: &Catalog, engines_dir: &Path, p: Platform) -> Catalog {
    let mut cat = cat.clone();
    for (id, r) in load(engines_dir) {
        let Some(e) = cat.engines.get_mut(&id) else { continue };
        if e.build(p).and_then(known).is_some_and(|k| r.url != k.url && (r.pinned || newer(&r, &k))) {
            apply(e, &r, p);
        }
    }
    cat
}

/// Ask the engine's release page for its releases, newest first; never empty. A page that isn't a list of
/// GitHub-like releases only tells the newest. `beta`: with the pre-releases. `on_beta`: the engine is one now.
pub fn available(e: &Engine, p: Platform, beta: bool, on_beta: bool) -> Result<Vec<Release>, String> {
    let b = e.build(p).ok_or("no download for this system")?;
    let url = b.url.as_deref().ok_or("no download for this system")?;
    let get = |u: &str| {
        let out = crate::update::curl().arg(u).output().map_err(|e| format!("can't run curl: {e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(format!("couldn't reach {}", u.split('/').nth(2).unwrap_or(u)))
        }
    };
    if let Some(l) = &e.latest {
        return Ok(vec![newest_on_page(&get(&l.page)?, &l.pattern, b)?]);
    }
    let r = repo(url).ok_or("this engine's page can't be checked automatically")?;
    all(&get(&r.api)?, &r, b, beta, !on_beta)
}

/// Is the installed release of this engine a beta?
pub fn on_beta(engines_dir: &Path, id: &str) -> bool {
    load(engines_dir).get(id).is_some_and(|r| r.beta)
}

/// One of the available releases: the newest, or the version the user chose.
pub fn choose(mut list: Vec<Release>, version: Option<&str>) -> Result<Release, String> {
    let Some(v) = version else { return Ok(list.swap_remove(0)) };
    let i = list.iter().position(|r| r.version == v).ok_or_else(|| format!("version {v} isn't available for this system"))?;
    // Not older than the newest final version: that isn't going back, so a newer version may replace it later
    Ok(Release { pinned: list[..i].iter().any(|r| !r.beta), ..list.swap_remove(i) })
}

/// What a check found out about one engine.
#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub id: String,
    pub name: String,
    /// `update`: newer than the installed one; `latest`: the installed one is the newest; `new`: not installed;
    /// `own`: the user's own copy, not DOSlib's; `manual`: no download for this system; `error`.
    pub state: &'static str,
    pub installed: Option<String>,
    pub latest: Option<String>,
    /// Every version that can be installed, newest first.
    pub versions: Vec<String>,
    /// Those of them that are pre-releases.
    pub betas: Vec<String>,
    /// Does this engine have a release page that could offer pre-releases?
    pub can_beta: bool,
    pub message: Option<String>,
}

/// The installed release, if DOSlib installed the engine. The version is empty when it isn't known
/// (installed by an older DOSlib, into a folder without a version in its name).
fn installed(env: &Env, id: &str, b: &EngineBuild) -> Option<Release> {
    if !env.engine_exe(id, Some(b)).exists() {
        return None;
    }
    if let Some(r) = load(&env.engines_dir).remove(id) {
        return Some(r);
    }
    let k = known(b)?;
    let sure = !k.version.is_empty() && b.exe.as_ref().is_some_and(|e| e.contains(&k.version));
    Some(if sure { k } else { Release::default() })
}

fn judge(have: Option<&Release>, new: &Release) -> &'static str {
    match have {
        None => "new",
        Some(h) if h.url.is_empty() || newer(new, h) => "update",
        Some(_) => "latest",
    }
}

pub fn is_own(env: &Env, id: &str, e: &Engine) -> bool {
    env.installed_engine(id, e).is_some_and(|p| p != env.engine_exe(id, e.build(env.platform)))
}

pub fn check(env: &Env, cat: &Catalog, id: &str, beta: bool) -> Check {
    let e = cat.engine(id);
    let mut c = Check { id: id.into(), name: e.name.clone(), state: "manual", installed: None, latest: None, versions: vec![], betas: vec![], can_beta: false, message: None };
    if is_own(env, id, e) {
        c.state = "own";
        return c;
    }
    let Some(b) = e.build(env.platform).filter(|b| b.kind != Kind::Manual) else { return c };
    let have = installed(env, id, b);
    c.installed = have.as_ref().map(|h| h.version.clone());
    c.can_beta = e.latest.is_none() && b.url.as_deref().and_then(repo).is_some_and(|r| split_tag(&r.tag).is_some());
    match available(e, env.platform, beta, on_beta(&env.engines_dir, id)) {
        Ok(list) => {
            c.betas = list.iter().filter(|r| r.beta).map(|r| r.version.clone()).collect();
            c.state = judge(have.as_ref(), &list[0]);
            c.latest = Some(list[0].version.clone());
            c.versions = list.into_iter().map(|r| r.version).collect();
        }
        Err(m) => {
            c.state = "error";
            c.message = Some(m);
        }
    }
    c
}

/// Bring the files the user or the game wrote into the engine's folder (settings, saved games) over to
/// the new version: everything changed after `since`, except programs.
pub fn carry_over(old: &Path, new: &Path, since: SystemTime, versions: (&str, &str)) -> usize {
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => walk(&e.path(), out),
                Ok(t) if t.is_file() => out.push(e.path()),
                _ => {}
            }
        }
    }
    let mut files = Vec::new();
    walk(old, &mut files);
    let app = new.extension().is_some_and(|x| x == "app");
    let mut n = 0;
    for f in files {
        let Ok(rel) = f.strip_prefix(old) else { continue };
        let ext = rel.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        let changed = f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t > since);
        if !changed || matches!(ext.as_str(), "exe" | "dll" | "pdb" | "so" | "dylib") || (app && !rel.starts_with("Contents/Resources")) {
            continue;
        }
        let mut rel = rel.to_string_lossy().into_owned();
        if !versions.0.is_empty() && !versions.1.is_empty() {
            rel = rel.replace(versions.0, versions.1);
        }
        let to = new.join(rel);
        if let Some(d) = to.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        n += std::fs::copy(&f, &to).is_ok() as usize;
    }
    n
}

/// From when on a changed file in the engine's folder is the user's.
pub fn user_files_since(env: &Env, id: &str, dir: &Path) -> Option<SystemTime> {
    match load(&env.engines_dir).get(id) {
        Some(r) if r.at > 0 => Some(UNIX_EPOCH + Duration::from_secs(r.at)),
        _ => dir.metadata().and_then(|m| m.created()).ok().map(|t| t + Duration::from_secs(120)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(id: &str, p: Platform) -> EngineBuild {
        Catalog::builtin().engine(id).build(p).unwrap().clone()
    }

    fn releases(repo: &str, list: &[(&str, bool, &[&str])]) -> String {
        let v: Vec<_> = list
            .iter()
            .map(|(tag, pre, assets)| {
                let assets: Vec<_> = assets.iter().map(|a| serde_json::json!({"name": a, "updated_at": "2026-12-24T10:00:00Z", "browser_download_url": format!("https://github.com/{repo}/releases/download/{tag}/{a}")})).collect();
                serde_json::json!({"tag_name": tag, "prerelease": pre, "draft": false, "assets": assets})
            })
            .collect();
        serde_json::to_string(&v).unwrap()
    }

    fn find(json: &str, b: &EngineBuild) -> Result<Release, String> {
        choose(all(json, &repo(b.url.as_deref().unwrap()).unwrap(), b, false, true)?, None)
    }

    #[test]
    fn versions() {
        for (a, b) in [("1.0.28", "1.0.29"), ("1.9.9", "1.10.0"), ("1.0.0-beta.3", "1.0.0-beta.4"), ("1.0.0-beta.3", "1.0.0"), ("0.9.5-20261201", "0.9.5-20270101"), ("2026_06_05_2205", "2026_07_01_1200"), ("1.24_RC-20261126", "1.24-20270101")] {
            assert_eq!(compare(a, b), Ordering::Less, "{a} {b}");
            assert_eq!(compare(b, a), Ordering::Greater, "{a} {b}");
        }
        assert_eq!(compare("1.0", "1.0.0"), Ordering::Equal);
        assert_eq!(split_tag("s25client_0.9.5-20261201").unwrap(), ("s25client".into(), "0.9.5-20261201".into()));
        assert_eq!(split_tag("v0.83.1").unwrap(), ("".into(), "0.83.1".into()));
        assert!(split_tag("latest").is_none());
    }

    #[test]
    fn newest_dethrace_wide() {
        let b = build("dethrace_wide", Platform::Windows);
        let j = releases("mormitech/mormiRace", &[
            ("v9.0.2", false, &["dethrace-v9.0.2-linux-x64.tar.gz"]), // the Windows file isn't there yet
            ("v9.0.0", false, &["dethrace-v9.0.0-windows-x64.zip"]),
            ("v9.0.1", false, &["dethrace-v9.0.1-macos-arm64-x64.dmg", "dethrace-v9.0.1-windows-x64.zip", "dethrace-v9.0.1-windows-x86.zip"]),
            ("v9.9.9", true, &["dethrace-v9.9.9-windows-x64.zip"]),
        ]);
        let r = find(&j, &b).unwrap();
        assert_eq!((r.version.as_str(), r.exe.as_deref()), ("9.0.1", Some("dethrace-v9.0.1-windows-x64/dethrace.exe")));
        assert!(r.url.ends_with("/v9.0.1/dethrace-v9.0.1-windows-x64.zip"));
        // A download from somewhere else is never taken
        assert!(find(&releases("someone/else", &[("v9.0.1", false, &["dethrace-v9.0.1-windows-x64.zip"])]), &b).is_err());
    }

    #[test]
    fn older_versions() {
        let b = build("dethrace_wide", Platform::Windows);
        let zip = |v: &str| format!("dethrace-v{v}-windows-x64.zip");
        let (a, c, d) = (zip("9.0.2"), zip("9.0.10"), zip("9.0.9"));
        let j = releases("mormitech/mormiRace", &[("v9.0.2", false, &[&a]), ("v9.0.10", false, &[&c]), ("v9.0.9", false, &[&d]), ("v9.0.8", false, &["dethrace-v9.0.8-linux-x64.tar.gz"])]);
        let list = all(&j, &repo(b.url.as_deref().unwrap()).unwrap(), &b, false, true).unwrap();
        assert_eq!(list.iter().map(|r| r.version.as_str()).collect::<Vec<_>>(), ["9.0.10", "9.0.9", "9.0.2"]);
        let r = choose(list.clone(), Some("9.0.2")).unwrap();
        assert!(r.pinned && r.url.ends_with("/v9.0.2/dethrace-v9.0.2-windows-x64.zip"));
        assert_eq!(r.exe.as_deref(), Some("dethrace-v9.0.2-windows-x64/dethrace.exe"));
        assert!(!choose(list.clone(), Some("9.0.10")).unwrap().pinned && !choose(list.clone(), None).unwrap().pinned);
        assert!(choose(list, Some("9.0.8")).is_err());
    }

    #[test]
    fn beta_versions() {
        let mut b = build("dethrace_wide", Platform::Windows);
        let zip = |v: &str| format!("dethrace-v{v}-windows-x64.zip");
        let (f1, f2, b1, b2, b10) = (zip("9.0.0"), zip("9.1.0"), zip("9.1.0-beta.1"), zip("9.2.0-beta.2"), zip("9.2.0-beta.10"));
        let j = releases("mormitech/mormiRace", &[("v9.1.0", false, &[&f2]), ("v9.2.0-beta.2", true, &[&b2]), ("v9.2.0-beta.10", true, &[&b10]), ("v9.1.0-beta.1", true, &[&b1]), ("v9.0.0", false, &[&f1])]);
        let list = |b: &EngineBuild, beta, only_pre| all(&j, &repo(b.url.as_deref().unwrap()).unwrap(), b, beta, only_pre).unwrap();
        let names = |l: &[Release]| l.iter().map(|r| r.version.clone()).collect::<Vec<_>>();
        assert_eq!(names(&list(&b, false, true)), ["9.1.0", "9.0.0"]);
        let l = list(&b, true, true);
        assert_eq!(names(&l), ["9.2.0-beta.10", "9.2.0-beta.2", "9.1.0", "9.1.0-beta.1", "9.0.0"]);
        assert_eq!(l.iter().filter(|r| r.beta).count(), 3);
        let r = choose(l.clone(), None).unwrap();
        assert!(r.beta && !r.pinned);
        assert_eq!(r.exe.as_deref(), Some("dethrace-v9.2.0-beta.10-windows-x64/dethrace.exe"));
        // the newest final version isn't an old one, whatever betas there are
        assert!(!choose(l.clone(), Some("9.1.0")).unwrap().pinned && choose(l, Some("9.0.0")).unwrap().pinned);
        // with a beta installed and beta off again: only final versions, and the way back leads to the right file
        (b.url, b.exe) = (Some(r.url), r.exe);
        let l = list(&b, false, false);
        assert_eq!(names(&l), ["9.1.0", "9.0.0"]);
        assert_eq!(l[0].exe.as_deref(), Some("dethrace-v9.1.0-windows-x64/dethrace.exe"));
        // a project whose known release is a pre-release has nothing else to offer: those aren't betas
        let l = list(&b, false, true);
        assert!(l.len() == 5 && l.iter().all(|r| !r.beta));
    }

    /// Every engine that can be downloaded has a page to ask, and finds its own release there.
    #[test]
    fn every_engine_finds_itself() {
        let cat = Catalog::builtin();
        for (id, e) in &cat.engines {
            for p in [Platform::Windows, Platform::MacOS, Platform::Linux] {
                let Some(b) = e.build(p).filter(|b| b.kind != Kind::Manual) else { continue };
                let url = b.url.as_deref().unwrap();
                if e.latest.is_some() {
                    assert!(!known(b).unwrap().version.is_empty(), "{id}");
                    continue;
                }
                let r = repo(url).unwrap_or_else(|| panic!("{id} has no release page to ask"));
                assert!(asset_pattern(&r.asset, split_tag(&r.tag).as_ref().map(|t| t.1.as_str())).is_match(&r.asset), "{id}");
            }
        }
    }

    #[test]
    fn file_names_of_other_releases() {
        let ok = |id: &str, p, name: &str| {
            let r = repo(build(id, p).url.as_deref().unwrap()).unwrap();
            asset_pattern(&r.asset, split_tag(&r.tag).as_ref().map(|t| t.1.as_str())).is_match(name)
        };
        let (w, m) = (Platform::Windows, Platform::MacOS);
        assert!(ok("raze", w, "raze-1.12.0-windows.zip") && !ok("raze", w, "Raze-1.12.0-windows-pdb.7z"));
        assert!(ok("sdlpop", m, "SDLPoP-1.24-20270101.dmg"));
        assert!(ok("vanillatd", w, "vanilla-conquer-release-win-msvc-x86_64-0123abc.zip") && !ok("vanillatd", w, "vanilla-conquer-release-win-msvc-x86_64-0123abc-debug.zip"));
        assert!(ok("pizzalegacy", w, "PizzaLegacy_v1.0.0_win64.zip"));
        assert!(!ok("dethrace_wide", w, "dethrace-v1.0.30-windows-x86.zip"));
    }

    #[test]
    fn page_shared_by_many_projects() {
        let b = build("rttr", Platform::MacOS);
        let many: Vec<_> = (0..100).map(|i| (format!("other_1.{i}"), vec![format!("other-1.{i}.dmg")])).collect();
        let refs: Vec<Vec<&str>> = many.iter().map(|m| m.1.iter().map(|s| s.as_str()).collect()).collect();
        let list: Vec<_> = many.iter().zip(&refs).map(|(m, r)| (m.0.as_str(), false, r.as_slice())).collect();
        assert_eq!(judge(known(&b).as_ref(), &find(&releases("MacSourcePorts/MSPBuildSystem", &list), &b).unwrap()), "latest");
        assert!(find(&releases("MacSourcePorts/MSPBuildSystem", &list[..5]), &b).is_err());
    }

    #[test]
    fn rolling_release() {
        let b = build("vanillatd", Platform::Windows);
        let j = releases("TheAssemblyArmada/Vanilla-Conquer", &[("latest", true, &["vanilla-conquer-release-win-msvc-x86_64-0123abc.zip"])]);
        let r = find(&j, &b).unwrap();
        assert_eq!(r.version, "0123abc");
        let k = known(&b).unwrap();
        assert_eq!(judge(Some(&k), &r), "update");
        assert_eq!(judge(Some(&r), &r), "latest");
        assert_eq!(judge(Some(&Release { stamp: "2026-12-01".into(), ..r.clone() }), &r), "update");
    }

    #[test]
    fn versions_on_pages() {
        let cat = Catalog::builtin();
        let at = |id: &str, text: &str| {
            let e = cat.engine(id);
            newest_on_page(text, &e.latest.as_ref().unwrap().pattern, e.build(Platform::Windows).unwrap()).unwrap()
        };
        let r = at("openttd", "latest:\n- version: 99.1\n  name: stable\n  category: openttd\n- version: 99.2-beta1\n  name: testing\n");
        assert_eq!(r.url, "https://cdn.openttd.org/openttd-releases/99.1/openttd-99.1-windows-win64.zip");
        assert_eq!(r.exe.as_deref(), Some("openttd-99.1-windows-win64/openttd.exe"));
        assert_eq!(at("scummvm", r#"<a href="2098.9.0/"> <a href="2098.10.0/"> <a href="extra/">"#).version, "2098.10.0");
        assert!(at("openxcom", "openxcom_git_2098_01_02_0304_win64.zip").url.ends_with("openxcom_git_2098_01_02_0304_win64.zip"));
    }

    #[test]
    fn installed_release_is_laid_over_the_catalog() {
        let t = tempfile::tempdir().unwrap();
        let cat = Catalog::builtin();
        let p = Platform::Windows;
        let k = known(cat.engine("dethrace_wide").build(p).unwrap()).unwrap();
        let at = |v: &str| Release { version: v.into(), url: k.url.replace(&k.version, v), exe: k.exe.as_ref().map(|e| e.replace(&k.version, v)), ..k.clone() };
        remember(t.path(), "dethrace_wide", at("9.0.1")).unwrap();
        let o = overlay(&cat, t.path(), p);
        assert!(o.engine("dethrace_wide").name.contains("9.0.1"));
        assert_eq!(known(o.engine("dethrace_wide").build(p).unwrap()).unwrap().version, "9.0.1");
        // A newer DOSlib that knows a newer engine wins
        remember(t.path(), "dethrace_wide", at("0.0.1")).unwrap();
        assert_eq!(overlay(&cat, t.path(), p).engine("dethrace_wide").name, cat.engine("dethrace_wide").name);
        // but not over an older version the user chose
        remember(t.path(), "dethrace_wide", Release { pinned: true, ..at("0.0.1") }).unwrap();
        let o = overlay(&cat, t.path(), p);
        assert!(o.engine("dethrace_wide").name.contains("0.0.1"));
        assert!(o.engine("dethrace_wide").build(p).unwrap().exe.as_ref().unwrap().contains("0.0.1"));
    }

    /// Installed when the project still had its old name: finds the releases under the new one.
    #[test]
    fn renamed_project() {
        let t = tempfile::tempdir().unwrap();
        let (cat, p) = (Catalog::builtin(), Platform::Windows);
        let zip = |v: &str| format!("dethrace-v{v}-windows-x64.zip");
        let old = Release {
            version: "9.0.1".into(),
            url: format!("https://github.com/mormitech/dethrace-wide/releases/download/v9.0.1/{}", zip("9.0.1")),
            exe: Some("dethrace-v9.0.1-windows-x64/dethrace.exe".into()),
            ..Release::default()
        };
        remember(t.path(), "dethrace_wide", old).unwrap();
        let o = overlay(&cat, t.path(), p);
        let b = o.engine("dethrace_wide").build(p).unwrap();
        let (a, c) = (zip("9.0.1"), zip("9.0.2"));
        let r = find(&releases("mormitech/mormiRace", &[("v9.0.1", false, &[&a]), ("v9.0.2", false, &[&c])]), b).unwrap();
        assert_eq!((r.version.as_str(), r.exe.as_deref()), ("9.0.2", Some("dethrace-v9.0.2-windows-x64/dethrace.exe")));
        assert_eq!(judge(known(b).as_ref(), &r), "update");
    }

    #[test]
    fn user_files_come_along() {
        let t = tempfile::tempdir().unwrap();
        let (old, new) = (t.path().join("old"), t.path().join("new"));
        std::fs::create_dir_all(old.join("x-1.0/save")).unwrap();
        std::fs::create_dir_all(new.join("x-1.1")).unwrap();
        for f in ["x-1.0/save/1.sav", "x-1.0/game.exe"] {
            std::fs::write(old.join(f), b"u").unwrap();
        }
        assert_eq!(carry_over(&old, &new, SystemTime::now() + Duration::from_secs(60), ("1.0", "1.1")), 0);
        assert_eq!(carry_over(&old, &new, UNIX_EPOCH, ("1.0", "1.1")), 1);
        assert!(new.join("x-1.1/save/1.sav").exists() && !new.join("x-1.1/game.exe").exists());
    }

    /// Asks the real pages: `cargo test real_pages -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_pages() {
        let cat = Catalog::builtin();
        for (id, e) in &cat.engines {
            for p in [Platform::Windows, Platform::MacOS] {
                if e.build(p).is_some_and(|b| b.kind != Kind::Manual) {
                    let have = known(e.build(p).unwrap()).unwrap();
                    match available(e, p, false, false) {
                        Ok(l) => println!("{id} {}: have {}, {} versions, newest {} ({}) {} {:?}", p.key(), have.version, l.len(), l[0].version, judge(Some(&have), &l[0]), l[0].url, l[0].exe),
                        Err(m) => println!("{id} {}: ERROR {m}", p.key()),
                    }
                }
            }
        }
    }
}
