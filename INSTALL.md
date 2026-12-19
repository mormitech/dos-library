# Installing DOS Library

This file is written so that a person, or an AI coding assistant (for example Claude Code) working on a fresh computer, can install the app by following it from top to bottom.

**What it is:** a desktop app that finds a folder of old DOS games and runs each one with the best option: an open-source remake or DOSBox. It ships no games. It downloads engines (DOSBox, dethrace, ScummVM and others) from their official release pages when you press Install for a game.

**Where the installers are:** the GitHub releases of the private repository `mormitech/dos-library`. The repository is private, so downloads need the GitHub CLI signed in to an account that can read it.

## 1. Sign in to GitHub (all systems)

Check first:

```bash
gh auth status
```

If `gh` is missing: macOS `brew install gh`; Windows `winget install --id GitHub.cli`; Debian/Ubuntu `sudo apt install gh`. Then sign in with `gh auth login` (GitHub.com, HTTPS, browser login). The person must sign in themselves; an assistant must not ask for or type their password or token.

## 2. Install, by system

Replace `v1.0.0` with the newest release tag (`gh release list --repo mormitech/dos-library`). Download into a new, empty folder.

### Windows 10/11 (64-bit)

```powershell
mkdir $env:TEMP\doslib; cd $env:TEMP\doslib
gh release download v1.0.0 --repo mormitech/dos-library --pattern "*x64-setup.exe"
.\DOS.Library_1.0.0_x64-setup.exe
```

The installer is not code-signed, so Windows SmartScreen may say "Windows protected your PC". Choose **More info**, then **Run anyway**. (A `*.msi` installer is also attached, for managed computers.) The app installs for the current user and appears in the Start menu as "DOS Library".

### macOS (Apple silicon and Intel)

```bash
mkdir -p /tmp/doslib && cd /tmp/doslib
gh release download v1.0.0 --repo mormitech/dos-library --pattern "*.dmg"
open DOS.Library_1.0.0_universal.dmg
```

Drag **DOS Library** into **Applications**. The app is not notarized, so on first start macOS may refuse it. Then run `xattr -dr com.apple.quarantine "/Applications/DOS Library.app"` and open it again (or right-click, Open).

### Linux (x86-64)

```bash
mkdir -p /tmp/doslib && cd /tmp/doslib
gh release download v1.0.0 --repo mormitech/dos-library --pattern "*.AppImage"
chmod +x DOS.Library_1.0.0_amd64.AppImage
./DOS.Library_1.0.0_amd64.AppImage
```

Debian/Ubuntu can use the `*.deb` instead (`sudo apt install ./DOS.Library_1.0.0_amd64.deb`), Fedora the `*.rpm`. On Linux the app finds games and runs DOSBox; remakes are linked to their project pages rather than downloaded.

## 3. First start

1. The app looks for the DOS games folder by itself (DOSBox config files and the usual folders). If it finds nothing, press **Browse…** and choose the folder that holds one sub-folder per game.
2. Pick a game. Use the engine dropdown, and press **Install** the first time (it downloads the engine and copies the game's data into the app's own folder; the original game folder is never changed), then **Play**.
3. Settings are in `settings.json` (macOS `~/Library/Application Support/com.mormitech.doslibrary/`, Windows `%APPDATA%\com.mormitech.doslibrary\`). See the README for the keys.

## Notes

- The game files must already be on the computer. The app does not provide them.
- The Carmageddon entry "dethrace wide (software renderer)" has no download yet: it needs a build of `mormitech/dethrace-wide` set under `engine_paths` in `settings.json`. The other Carmageddon engines install by themselves.
- Building from source instead: install Rust and Node.js, then `npm install` and `npm run build` (see the README).
