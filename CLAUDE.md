# DOS Library

A Tauri 2 desktop app (Rust in `src-tauri`, plain HTML/JS in `ui`). The catalog of engines and games is data: `catalog/engines.json` and `catalog/games.json`.

- If you are asked to **install this app** on a computer, follow `INSTALL.md`. Do not build it from source for that.
- Run the tests with `cd src-tauri && cargo test`.
- Releases are built by `.github/workflows/release.yml` when a tag like `v1.0.0` is pushed.
