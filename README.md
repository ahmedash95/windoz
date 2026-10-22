<p align="center">
  <img src="docs/assets/icon.png" width="128" alt="windoz app icon">
</p>

<h1 align="center">windoz</h1>

<p align="center">
  A tiling window manager for macOS, written in Rust.<br>
  Speaks <a href="https://github.com/nikitabobko/AeroSpace">AeroSpace</a>'s config and CLI, and remembers your layout across restarts.
</p>

---

windoz is a port of AeroSpace 0.21.3. Your `aerospace.toml` works as-is. Every AeroSpace command is there, with the same flags, output formats and exit codes, so scripts and keybindings carry over. On top of that it does natively what used to take helper scripts: layout presets, remembering windows and layouts across restarts, and per-monitor-setup arrangements.

## Features

- **Tiling with emulated workspaces.** i3-style tree layouts (tiles and accordion), gaps, and workspaces that don't depend on macOS Spaces.
- **AeroSpace-compatible.** Same TOML config, binding modes, callbacks, `on-window-detected` rules, and all 46 commands (`focus`, `move`, `join-with`, `layout`, `workspace`, `list-windows --json`, `subscribe`, …).
- **Layout presets.** Cycle a workspace through fullscreen, column, rows and a 60/40 main-and-stack layout with one key. The choice is remembered per workspace.
- **Remembers everything.** Each window's workspace, window order and layouts survive restarts and reboots. Each monitor setup (laptop only, office, home desk) keeps its own arrangement, so plugging in or unplugging a monitor puts every window back where it was in that setup.
- **Smart placement.** New windows open on their app's usual workspace, without flashing on the current one first.
- **No ghost tiles.** Inactive native tabs and windows on other Spaces don't take up space.
- **Menu bar.** Shows the current workspace and lists the ones in use. Also has launch at login, config reload and a window inspector.

## Install

**From the DMG.** Open `windoz-<version>.dmg`, drag windoz to Applications and launch it. It lives in the menu bar. When asked, drag its icon into System Settings → Privacy & Security → Accessibility.

**From source** (Rust stable, macOS 13+, Command Line Tools are enough):

```sh
cargo xtask dmg          # → dist/windoz-<version>.dmg
cargo xtask install      # → ~/Applications/windoz.app + ~/.local/bin/windoz
```

Optional CLI on your PATH:

```sh
ln -s /Applications/windoz.app/Contents/MacOS/windoz ~/.local/bin/windoz
```

## Configure

windoz reads `~/.config/windoz/windoz.toml` (or `~/.windoz.toml`). The format is [AeroSpace's](https://nikitabobko.github.io/AeroSpace/guide), so you can start by copying your `aerospace.toml` there. **Open config** in the menu creates one from the defaults.

windoz adds a few keys of its own. They're all on by default:

```toml
layout-presets = ['fullscreen', 'column', 'rows', 'custom']   # order for `layout-preset --cycle`
remember-layout-presets = true        # per workspace, per monitor setup
restore-workspaces-on-startup = true  # windows, order and layouts survive restarts
remember-monitor-setups = true        # each monitor combination keeps its window placement
ignore-offscreen-windows = true       # inactive tabs / other Spaces don't tile

[layout-preset.custom]
kind = 'master-stack'
main-ratio = 0.6

[app-workspace-memory]
enabled = true
roaming-apps = []                     # bundle ids that always open where you are
```

Then bind presets like any command:

```toml
[mode.main.binding]
    alt-ctrl-left = 'layout-preset --cycle'
    alt-ctrl-m    = 'layout-preset custom'
```

## CLI

```sh
windoz workspace A
windoz move-node-to-workspace --focus-follows-window 3
windoz list-windows --all --format '%{window-id} %{app-name} %{workspace}'
windoz subscribe focus-changed focused-workspace-changed
```

`windoz --help` lists every command, and they take the same flags as in AeroSpace's docs. Hooks get both `WINDOZ_*` and `AEROSPACE_*` environment variables.

## Development

```sh
cargo test --workspace     # ~300 tests: tree, layout, commands, config, the WM core
cargo xtask deploy         # build, install to /Applications, restart the running app
```

The core is pure Rust with no macOS calls. It takes platform events in and returns effects, so most behaviour is tested without touching real windows. `windoz-macos` holds the Accessibility, CoreGraphics and Carbon code, and `windoz-app` is the GPUI shell. See [`PLAN.md`](PLAN.md) for the design and [`docs/building.md`](docs/building.md) for signing and packaging. Run `cargo xtask create-dev-cert` once so macOS keeps the Accessibility permission across rebuilds.

## Credits

windoz ports the design, semantics and window heuristics of [AeroSpace](https://github.com/nikitabobko/AeroSpace) by Nikita Bobko (MIT). windoz is MIT licensed.

---

<sub>Generated with Claude AI — please review before distribution.</sub>
