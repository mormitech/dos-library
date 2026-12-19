//! Prints what the app would find, without the window: `cargo run --example scan [folder]`.
use dos_library_lib::{catalog::Catalog, discover, library, platform::Platform, scan, settings::Settings};
use std::path::PathBuf;

fn main() {
    let cat = Catalog::builtin();
    let home = PathBuf::from(std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).expect("home folder"));
    let p = Platform::current();
    let found = discover::discover(&home, p, &cat);
    for c in &found {
        println!("candidate {} ({} known of {}) - {}", c.path, c.known, c.folders, c.source);
    }
    let root = std::env::args().nth(1).map(PathBuf::from).or_else(|| found.first().map(|c| PathBuf::from(&c.path)));
    let Some(root) = root else { return println!("no games folder found") };
    let env = library::Env::new(p, home.clone(), &home.join(".dos-library"), &Settings::default());
    for f in scan::scan(&root, &cat) {
        let r = library::row(&env, &cat, &f);
        let engines: Vec<String> = r.engines.iter().map(|v| format!("{}={:?}", v.id, v.state)).collect();
        println!("{:<12} {:<34} {}", r.folder, r.title, engines.join(" "));
    }
}
