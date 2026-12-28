# DOSlib

A desktop app for your folder of old DOS games. It finds the folder, recognises the games, and for each one offers the best way to play it:

- **an open-source remake or source port** that runs the game natively on macOS, Windows or Linux, using your original game files (for example dethrace for Carmageddon, Freeserf.net for The Settlers, OpenXcom for UFO: Enemy Unknown, ScummVM for the LucasArts adventures), or
- **DOSBox** for everything else, with one click.

Install downloads the engine from its official release page and copies the game's data to where the engine expects it. Your original game folder is never changed. DOSBox runs games from their own folders, just like your own DOSBox setup does.

The app ships no game files and never downloads any: it only uses what's on your disk.

## Finding your games

On start the app looks for your games folder by itself:

1. It reads the DOSBox, DOSBox Staging and DOSBox-X configuration files in their usual places and takes the folders from their `mount c ...` lines (and the `GAMES` folder inside a mounted "hard disk").
2. It checks the usual folders: `~/DOSBox`, `~/dosbox`, `~/DOS`, `C:\DOSBox`, `C:\GAMES` and others.

The folder with the most recognised games is picked. If nothing is found, choose the folder with **Browse…**: it's the folder with one sub-folder per game.

## The catalog

What the app knows lives in two data files, so adding a game needs no code:

- [`catalog/engines.json`](catalog/engines.json): each engine's project page and, per platform, the release download, how to unpack it and the program to start.
- [`catalog/games.json`](catalog/games.json): how to recognise each game (files that must be present, compared case-insensitively), its engine, the DOS program to start in DOSBox, and the steps to set it up and start it.

Templates in the game entries: `{game}` (the game's copy), `{source}` (the original folder), `{engine}` (the engine's folder), `{data}` (the engine's data folder for this game), `{home}`, and `{file:NAME}` (a file in the game folder, found case-insensitively). A value can differ per platform: `{ "macos": "...", "default": "..." }`.

Games without a remake are listed with `"engine": "dosbox"` so they get a proper title and start program.

A game can have more than one remake engine: `alts` lists the others, each with only what differs (its own `launch`, `options`, `setup`…). In the app every game with a DOS program gets an engine dropdown: DOSBox, then the game's own engine, then the alternatives. When the selected engine isn't installed yet, its button says Install. Carmageddon, for example, offers DOSBox, dethrace, and the widescreen dethrace fork (with a resolution choice that defaults to your screen, including 21:9).

Carmageddon also lists **mormiRace (software renderer)**, called dethrace wide before: a widescreen build of dethrace that keeps the software renderer (no OpenGL), built from [mormitech/mormiRace](https://github.com/mormitech/mormiRace). Installing it copies the widened 21:9 cockpit pictures from `Deth Race Wide Data/DATA` (next to the engines) into the game's copy. Options: the keys, developer mode, quick start (straight into a race on a random track), and on Windows the **memory checker**: it starts `dethrace-asan.exe`, a slower build of the same game that finds the cause of crashes (shown when the installed version has it).

## Engine updates

Every game has a **Check for engine updates** button. It asks the release pages of that game's engines (DOSBox too) for newer versions, and offers Update or Install for each. So a new version of an engine doesn't need a new DOSlib.

**Version** (under "Play with") lists every version of the selected engine that can be installed, the newest marked **(latest)**. Choose one and press Install to go back to an older version or forward again. An older version you chose stays until you choose another or press Update; settings and saved games come along. The list is there for engines with releases on GitHub or Codeberg.

**Beta**, next to it, also lists the versions a project marked as pre-release, the newest version on top. Without it only final versions are listed and offered. It is a choice per engine; a beta you installed stays when you switch it off, until you choose another version or a newer final version is out.

- Engines on GitHub or Codeberg need nothing extra in the catalog: the page, the file for your system and the program in it follow from the download address in `engines.json`. Other projects name their page in `latest` (`page`, and a regex `pattern` whose first group is the version).
- Downloads only ever come from the project's own release page, the same one the catalog names.
- The old version is put back if anything goes wrong, and settings and saved games in the engine's folder move to the new one.
- What was installed is kept in `doslib-engines.json` in the engines folder. A DOSlib that knows a newer version than that uses its own, except over an older version you chose.
- Engines you installed yourself (system-wide, or set in `engine_paths`) are never changed.

An option of a game can start another program of the engine: `"exe"` in a `bool` option, next to the engine's own program. It is only shown when that program is there.

## Settings

`settings.json` in the app's config folder (on macOS `~/Library/Application Support/doslib/`):

```json
{
  "engines_dir": "/path/for/engines",
  "games_dir": "/path/for/game-data-copies",
  "engine_paths": { "freeserf": "/Applications/Settlers.app/Contents/MacOS/FreeserfNet" }
}
```

`engine_paths` uses your own build of an engine instead of downloading one. Defaults: engines in `~/Applications/Engines` and game data in `~/Games` on macOS, and in the app's data folder on Windows and Linux.

## Installing

Installers for macOS, Windows and Linux are on the [releases page](../../releases). Step-by-step instructions, including for a fresh computer, are in [INSTALL.md](INSTALL.md).

## Building

You need [Rust](https://rustup.rs) and Node.js.

```bash
npm install
npm run dev      # run it
npm test         # Rust tests
npm run build    # app bundle and installers in src-tauri/target/release/bundle
```

`cargo run --example scan` (in `src-tauri`) prints what the app finds on this computer without opening a window.

## Status

Early. Remake downloads are set up for macOS and Windows; on Linux the app scans and runs DOSBox, and remakes are linked to their project pages. Builds aren't signed yet, so macOS and Windows warn when you first open the app.

## License

MIT. The engines it installs have their own licenses; the games belong to their publishers.
