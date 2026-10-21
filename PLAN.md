# windoz: an AeroSpace port in Rust + GPUI

The goal is a tiling window manager for macOS that works like AeroSpace **0.21.3-Beta**, the version installed on this machine. It reads the same TOML config format, has the same command set and CLI output formats, and uses the same emulated workspaces. The behaviour your helper scripts add (layout presets, ghost-window filtering, workspace memory) is **built into windoz**, not run as scripts. That removes the limitations listed in your README. There is no script compatibility layer (decided 2026-10-21).

Reference material in this repo:

| Path | What |
|---|---|
| `docs/reference/aerospace-0.21.3/man/*.txt` | The 46 AeroSpace man pages, one per command plus the main page. This is the command spec. |
| `docs/reference/aerospace-0.21.3/default-config.toml` | Upstream default config. windoz builds it in as its fallback config. |
| `docs/reference/aerospace-0.21.3/help.txt` | Top-level command list |
| `fixtures/user-config/aerospace.toml` | Your config. It must parse with no errors, and it's the source for the windoz version written in phase 6. |
| `fixtures/user-config/scripts/*.sh` | Your helper scripts: the behaviour spec for the phase 6 built-in features. They're never run. |

AeroSpace is MIT-licensed, so reading its source for algorithms and app-specific workarounds is allowed. Keep its copyright notice in any file that ports logic closely.

---

## 0. Risks to check before writing real code

1. **Company policy and MDM.** If AeroSpace is blocked by an MDM accessibility (PPPC) profile or a binary allowlist like Santa, a binary you build yourself may be blocked the same way. The phase 0 spike checks this in the first few days, before weeks of work go in.
2. **Accessibility permission resets on every build.** macOS ties the Accessibility grant to the code signature. With ad-hoc signing, every rebuild loses the grant. Create one self-signed code-signing certificate and sign every dev build with it, from the start.
3. **GPUI and Metal shaders.** Only the Command Line Tools are installed (`xcrun metal` is missing). GPUI either needs full Xcode or its runtime-shader build option. Which one works gets settled in phase 0.
4. **GPUI is a small part of this project.** About 90% of the work is Accessibility, CoreGraphics and AppKit calls plus a pure-Rust core. GPUI only draws the UI (section 6). It does not provide a menu-bar status item, so that part uses `objc2` directly.
5. **Slow or hung apps.** Some apps take seconds to answer Accessibility calls, and some never do. All Accessibility calls run on per-app threads with a messaging timeout, so one slow app can't freeze tiling. AeroSpace learned this the hard way. It's built in from day one here.
6. **Rust isn't set up yet.** Homebrew's `rustup` is installed, but no toolchain is.

---

## 1. Architecture

```
┌──────────────────────── windoz.app (LSUIElement, one process) ───────────────────────┐
│                                                                                       │
│  Main thread (NSApplication run loop, owned by GPUI)                                  │
│   ├─ GPUI windows: config-error dialog, volume/mode HUD, debug-windows viewer         │
│   ├─ NSStatusItem + NSMenu (objc2): focused workspace, mode, enable, reload, quit     │
│   ├─ Carbon RegisterEventHotKey: global hotkeys ─────────────┐                        │
│   └─ NSWorkspace / NSScreen notifications ───────────────────┤                        │
│                                                              ▼                        │
│  Core thread (owns all WM state, single-threaded) ◀── Event channel ◀── socket server │
│   ├─ Model: monitors, workspaces, tree, focus history, modes                          │
│   ├─ Command engine (pure) → Vec<Effect>                                              │
│   ├─ Refresh session: sync → callbacks → normalize → layout → diff → apply            │
│   └─ Callbacks / exec-and-forget (spawns /bin/bash -c)                                │
│                                 │ AxRequest                  ▲ AxEvent / replies       │
│                                 ▼                            │                         │
│  One Accessibility thread per app (own CFRunLoop)                                     │
│   ├─ AXObserver for that pid (window created/destroyed/moved/resized/minimized/...)   │
│   ├─ Owns that app's AXUIElement handles (not Send; they never leave this thread)     │
│   └─ AXUIElementSetMessagingTimeout, batched frame writes                             │
│                                                                                       │
│  Socket server thread: Unix socket, JSON requests, one-way stream for `subscribe`     │
└───────────────────────────────────────────────────────────────────────────────────────┘
          ▲
          │  /tmp/windoz-$USER.sock
   windoz CLI (thin client: forwards argv, prints stdout/stderr, returns exit code)
```

**Design rule: functional core, imperative shell.** `windoz-core` has no macOS dependencies. Commands take the model and return a new model plus a list of `Effect`s (`SetFrame`, `Focus`, `Raise`, `Close`, `Exec`, `WarpMouse`, `Minimize`, …). Only the platform layer carries effects out. That makes the tree logic, layout and every command testable without a real Mac session.

### Cargo workspace

```
crates/
  windoz-core      model (arena tree), layout engine, normalization, command semantics, effects
  windoz-command   command grammar: binding strings, `eval` expressions (; && || quoting),
                   argument parsing per command, %{var} format interpolation
  windoz-config    TOML → typed config, strict validation with AeroSpace-style errors, defaults,
                   key notation + key-mapping presets (qwerty/dvorak/colemak) → virtual keycodes
  windoz-ipc       request/response/event types (serde), socket path, framing
  windoz-macos     the Platform trait implemented with Accessibility (HIServices), CGWindowList,
                   NSWorkspace, NSScreen, Carbon hotkeys, CoreAudio (volume), SMAppService
  windoz-app       binary: GPUI shell, thread wiring, socket server, status item, UI windows
  windoz-cli       binary `windoz`: socket client
xtask/             bundle .app, sign with the dev certificate, install to ~/Applications, install CLI symlink
```

Expected dependencies (exact versions get pinned in phase 0): `gpui` (fixed Zed git revision or crates.io release), `objc2`, `objc2-foundation`, `objc2-app-kit`, `objc2-core-foundation`, `objc2-core-graphics`, `objc2-application-services` (Accessibility; if its coverage has gaps, fall back to hand-written `extern "C"`), `crossbeam-channel`, `serde`, `serde_json`, `toml`, `regex`, `notify` (auto-reload), `tracing`. For tests: `insta`, `proptest`.

---

## 2. Core model (`windoz-core`)

Mirrors AeroSpace's tree:

```
Workspace
 ├─ root TilingContainer { layout: Tiles|Accordion, orientation: H|V, children: [Node], weights }
 ├─ floating windows        (keep their own frame, relative to the monitor)
 └─ special containers      macOS-minimized / macOS-hidden-app / macOS-native-fullscreen /
                            popups (not managed). They keep windows out of the tiling layout
                            without losing their place in the tree.
Node = Window(WindowId) | TilingContainer
```

- **Arena storage** (`Vec` + generational ids). Parent links are indices, not `Rc`, so mutation stays simple.
- **WindowId = CGWindowID (u32)**, read with the private `_AXUIElementGetWindow` call, the same way AeroSpace does it. CLI output and `--window-id` use the same ids as AeroSpace, which the phase 0 golden traces rely on.
- **Weights:** each child has a weight along its parent's orientation. `resize` and `balance-sizes` change weights; frames come from weights.
- **Focus state:** focused window, the most recently used child per container (needed by accordion and by `focus` direction tie-breaks), previous focus (`focus-back-and-forth`), previous workspace (`workspace-back-and-forth`).
- **Normalization** (both settings from your config):
  - *flatten containers*: a container with one child is replaced by that child.
  - *opposite orientation for nested containers*: a child container always has the opposite orientation of its parent.
- **Workspaces:** a workspace is created when it's needed and removed when it's empty and not visible, unless it's in `persistent-workspaces`. Each monitor shows exactly one workspace.
- **Monitor assignment:** `workspace-to-monitor-force-assignment` patterns are `main`, `secondary`, a monitor number, a name regex, or a list of these tried in order (your config uses `['secondary', 'main']`).

### Layout engine (pure)

`layout(workspace, monitor_rect, gaps, accordion_padding) -> HashMap<WindowId, Rect>`

- **Tiles:** split the rect along the container's orientation by weight, then subtract inner gaps between siblings.
- **Accordion:** every child gets the full rect, shifted by `accordion-padding` depending on whether it comes before or after the most recently used child. Yours is `0`, which turns accordion into your "fullscreen" layout.
- **Outer gaps:** a constant or per-monitor (`[{ monitor.main = 16 }, { monitor."regex" = 32 }, 24]`), applied to the monitor's visible frame, which excludes the menu bar and Dock.
- **`fullscreen` command:** the window covers the whole visible frame, with or without outer gaps (`--no-outer-gaps`).
- **Coordinates:** Accessibility uses global coordinates with a top-left origin; NSScreen uses a bottom-left origin. Convert once in `windoz-macos` and use top-left everywhere else.

### Emulated workspaces (AeroSpace's approach, no macOS Spaces)

Windows on hidden workspaces are moved almost entirely off-screen to the monitor's bottom-right corner, with 1px left on screen because macOS pushes fully off-screen windows back onto the screen. Floating windows remember their position relative to the monitor so it can be restored. Switching workspace means: lay out the target workspace, move the other workspace's windows into the corner, focus the target's most recently used window.

### Refresh session (what runs after every event or command)

1. **Sync** with the platform: new and destroyed apps/windows, focus changes, minimized/hidden/native-fullscreen state, monitor changes.
2. **New windows:** classify them (section 4), put them in the tree next to the focused window, run `on-window-detected` callbacks (also `if.during-aerospace-startup` during the startup scan).
3. **Commands** from the triggering hotkey or CLI request run in order on the model, in the same session.
4. **Normalize**, then lay out every visible workspace and the corner positions for hidden ones.
5. **Compare** with the last frames that were applied, and send only the changes to the per-app threads, batched per app.
6. **Fire callbacks** for state changes: `on-focus-changed`, `on-focused-monitor-changed`, `exec-on-workspace-change`, `on-mode-changed`, and `subscribe` events.

Sessions are debounced. A burst of Accessibility notifications (one app opening five windows) becomes one session.

---

## 3. Commands, config, CLI

### Command parity matrix (all 46 man pages)

| Group | Commands | Phase |
|---|---|---|
| Workspace | `workspace` (name, next/prev, `--wrap-around`, `--auto-back-and-forth`, `--stdin`), `workspace-back-and-forth`, `summon-workspace`, `move-workspace-to-monitor` | 3 |
| Monitor | `focus-monitor`, `move-node-to-monitor`, `move-mouse` (`monitor-lazy-center`, `window-lazy-center`, …) | 3 |
| Moving windows | `move-node-to-workspace` (`--focus-follows-window`, next/prev, `--window-id`) | 3 |
| Focus | `focus` (directions, dfs-next/prev, `--dfs-index`, `--window-id`, `--boundaries`, `--boundaries-action`, `--ignore-floating`), `focus-back-and-forth` | 4 |
| Tree | `move`, `swap` (`--swap-focus`, dfs), `join-with`, `split`, `flatten-workspace-tree`, `balance-sizes`, `resize` (smart, smart-opposite, width, height) | 4 |
| Layout | `layout` (tiles, accordion, horizontal, vertical, h_tiles, v_tiles, h_accordion, v_accordion, floating, tiling; several values toggle between them; `--root`, `--workspace`) | 4 |
| Window state | `fullscreen`, `macos-native-fullscreen`, `macos-native-minimize`, `close`, `close-all-windows-but-current` | 4 |
| Modes and bindings | `mode`, `trigger-binding`, `list-modes` | 5 |
| Queries | `list-windows`, `list-workspaces`, `list-monitors`, `list-apps`, `list-exec-env-vars`, `config` (`--get`, `--json`, `--keys`, `--major-keys`, `--all-keys`, `--config-path`) | 5 |
| Scripting | `eval` (`;`, `&&`, `\|\|`, `--stdin`), `echo`, `test`, `test-not`, `true`, `false`, `exec-and-forget` | 5 |
| Lifecycle | `reload-config` (`--dry-run`, `--no-gui`, `--warnings-as-errors`), `enable` (on, off, toggle), `run-callback`, `subscribe` (5 event types, JSON lines) | 5 |
| Misc | `volume` (with a GPUI HUD unless `--no-gui`), `debug-windows` | 5 / 8 |
| windoz-only | `layout-preset <name>`, `layout-preset --cycle`, `layout-preset --forget` | 6 |

Common flags handled once in the parser: `--window-id`, `--workspace`, `--fail-if-noop`, `--json`, `--count`, `--format`.

**Format interpolation:** `%{window-id}`, `%{window-title}`, `%{window-is-fullscreen}`, `%{window-layout}`, `%{window-parent-container-layout}`, `%{app-bundle-id}`, `%{app-name}`, `%{app-pid}`, `%{app-exec-path}`, `%{app-bundle-path}`, `%{workspace}`, `%{workspace-is-focused}`, `%{workspace-is-visible}`, `%{workspace-root-container-layout}`, `%{monitor-id}`, `%{monitor-appkit-nsscreen-screens-id}`, `%{monitor-name}`, `%{monitor-is-main}`, `%{right-padding}`, `%{newline}`, `%{tab}`. The `--json` output uses the same keys.

**Exit codes and stderr** match AeroSpace, because scripts depend on them (for example `aerospace move-node-to-workspace … && echo` in `workspace-memory.sh`).

### Config (`windoz-config`)

Every top-level key in `default-config.toml`, plus the ones that only appear in the guide or man pages: `config-version`, `after-startup-command`, `start-at-login`, `auto-reload-config`, both normalization flags, `accordion-padding`, `default-root-container-layout`, `default-root-container-orientation` (`auto` means horizontal on wide monitors, vertical on tall ones), `on-focused-monitor-changed`, `on-focus-changed`, `on-mode-changed`, `exec-on-workspace-change`, `automatically-unhide-macos-hidden-apps`, `persistent-workspaces`, `focus-follows-mouse.enabled`, `key-mapping.preset`, `key-mapping.key-notation-to-key-code`, `gaps.*` (constant or per monitor), `workspace-to-monitor-force-assignment`, `mode.<name>.binding`, `[[on-window-detected]]` (`if.app-id`, `if.app-name-regex-substring`, `if.window-title-regex-substring`, `if.workspace`, `if.during-aerospace-startup`, `check-further-callbacks`, `run`), `exec.inherit-env-vars`, `exec.env-vars`.

- **Strict validation:** unknown keys and bad values cause errors naming the key path, and they're shown in the GPUI error window. A failed reload keeps the previous config, as AeroSpace does.
- **Bindings:** the key is a modifier-key string (`alt-shift-semicolon`); the value is a command string or a list of them. Command strings are parsed and validated when the config loads, not when the key is pressed.
- **Config lookup order:** `~/.config/windoz/windoz.toml`, then `~/.windoz.toml`, then the built-in default. The AeroSpace config path is deliberately left out, so the old script hooks can never run by accident.

### CLI and IPC

- `windoz <command> [args…]` sends argv unchanged to the server, which parses it. This is how AeroSpace's CLI works, and it keeps the grammar in one place.
- Socket: `/tmp/windoz-$USER.sock`, length-prefixed JSON `{args, stdin, windowId?, workspace?}` → `{exitCode, stdout, stderr}`. `subscribe` keeps the connection open and streams JSON lines.
- **exec environment:** `exec-and-forget` and callbacks run in `/bin/bash -c` with `PATH` inherited according to `exec.inherit-env-vars`. Context variables are exported as `WINDOZ_*` (`WINDOZ_WINDOW_ID`, `WINDOZ_WORKSPACE`, plus the focused/previous workspace for `exec-on-workspace-change`). The same values are also exported under AeroSpace's `AEROSPACE_*` names, so any `exec-and-forget` hooks written for AeroSpace still get their variables.

---

## 4. Platform layer (`windoz-macos`)

| Area | API | Notes |
|---|---|---|
| Permission | `AXIsProcessTrustedWithOptions` | Ask on first launch, show a GPUI explainer window, poll until granted |
| Apps | `NSWorkspace.runningApplications`, did-launch / did-terminate / did-activate notifications | Ignore apps that aren't regular Dock apps |
| Windows | `AXUIElementCreateApplication`, `kAXWindowsAttribute`, `_AXUIElementGetWindow` | Runs on the per-app thread |
| Observers | `AXObserverCreate` + `kAXWindowCreated`, `UIElementDestroyed`, `FocusedWindowChanged`, `WindowMoved`, `WindowResized`, `WindowMiniaturized`, `WindowDeminiaturized`, `ApplicationHidden`, `ApplicationShown`, `TitleChanged` | Run loop source added to the per-app thread's CFRunLoop |
| Frames | `kAXPositionAttribute` / `kAXSizeAttribute` | Write size, then position, then size again, because some apps clamp. Skip writes when nothing changed. |
| Focus | `kAXMainAttribute`, `kAXRaiseAction`, `NSRunningApplication.activate` | Native tabs and some apps (Electron, JetBrains) need workarounds; port AeroSpace's list of app quirks |
| Classification | role, subrole (`AXStandardWindow` vs dialog/floating/system dialog), presence of fullscreen/minimize/close buttons | Decides tiling vs floating vs ignored. The most bug-prone part: budget time for it and use `debug-windows` dumps. |
| Monitors | `NSScreen.screens` (frame, visibleFrame, `localizedName`), `CGDisplay` ids, screen-parameters-changed notification | Monitor ids are ordered left to right, to match AeroSpace |
| On-screen check | `CGWindowListCopyWindowInfo(OnScreenOnly)` | For ghost-window detection (phase 6) |
| Hotkeys | Carbon `RegisterEventHotKey` | No Input Monitoring permission needed. Register again when the mode changes. |
| Mouse | `CGWarpMouseCursorPosition`, `NSEvent` global monitors (mouse moved/dragged/up), `NSEvent.pressedMouseButtons` | move-mouse, focus-follows-mouse, drag to move or resize |
| Volume | CoreAudio default output device volume and mute | For the `volume` command |
| Login item | `SMAppService.mainApp` | `start-at-login` |
| Sleep and wake | `NSWorkspace` will-sleep / did-wake | Full resync after wake |

---

## 5. Mouse interaction (phase 7)

- **Drag a tiled window** (Accessibility reports it moved while the mouse button is down): on release, drop it into the tree at the window under the cursor (swap with it or move next to it), then lay out again. Dropping it on another monitor moves it to that monitor's workspace.
- **Drag a tiled window's edge** (resized while the button is down): turn the new size into sibling weight changes on release, and correct small drift on every resize event.
- **focus-follows-mouse:** a global mouse-moved monitor, debounced, that focuses the tiled window under the cursor. Off in your config, but needed for full parity.

---

## 6. UI with GPUI (phase 8)

GPUI covers the parts that need drawing; native objc2 code covers the menu-bar item.

- **Menu-bar item (objc2 NSStatusItem):** shows the focused workspace name and the current mode, like AeroSpace's menu-bar icon. Menu: Enable/Disable, Reload config, Open config, Open logs, Quit.
- **Config error window (GPUI):** the key path, the message and a "Reload" button. It opens on a failed load or reload unless `--no-gui` was passed.
- **Accessibility setup window (GPUI):** a first-run explainer with a button that opens System Settings.
- **HUDs (GPUI, transparent click-through windows):** the `volume` level, and optionally the mode name when it changes (off by default).
- **debug-windows viewer (GPUI):** a live table of windows with their Accessibility role, subrole, buttons, classification and frame. This is the main tool for fixing classification bugs.
- **App activation policy:** the app is Accessory (no Dock icon), via `LSUIElement` in Info.plist and checked at runtime.

---

## 7. Phases

Every phase ends with a working state; the exit criteria are the definition of done.

### Phase 0: feasibility spike (go/no-go)
- Set up the toolchain (`rustup default stable`). Build the GPUI hello-world, choosing between Xcode and runtime shaders.
- Use `xtask bundle` to build a signed, Accessory `.app` with a stable dev certificate.
- Request Accessibility, move a Finder window with Accessibility, read its id with `_AXUIElementGetWindow`, register `alt-1` with Carbon.
- **Exit:** pressing alt-1 moves a Finder window. The Accessibility grant survives a rebuild. MDM or Santa doesn't block the app. **If any of these fails, stop and look at the policy before going further.**
- **Also, while AeroSpace still runs here:** record golden traces. Scripted scenarios (open N TextEdit windows, run command X) capture `list-windows --all --json`, `list-workspaces`, and window frames from CGWindowList, saved under `fixtures/golden/`. These are the reference for compatibility testing once AeroSpace is gone.

### Phase 1: pure core
- `windoz-core`: arena tree, normalization, layout engine, focus model, workspace/monitor model.
- `windoz-command`: grammar, all 46 commands' argument parsers, eval expressions, format interpolation.
- `windoz-config`: full schema, strict validation, defaults, key notation and the three presets.
- **Exit:** `fixtures/user-config/aerospace.toml` and `default-config.toml` parse with zero errors. Every binding in your config parses into a typed command. Layout snapshot tests cover tiles, accordion, nested containers, gaps and per-monitor gaps. Property tests: normalization is idempotent, and no command ever loses a window.

### Phase 2: tiling on one monitor
- `windoz-macos`: app and window discovery, per-app Accessibility threads, observers, classification v1, frame application, focus.
- Core thread wired to the refresh session.
- Commands: `focus` (directions), `layout`, `close`, `balance-sizes`, `flatten-workspace-tree`.
- **Exit:** on the built-in display, every normal window tiles with 10px gaps. Opening and closing windows re-tiles. `alt-hjkl` focus works. One hung app doesn't stall tiling (tested with a SIGSTOP'd app).

### Phase 3: workspaces and monitors
- Emulated workspaces (corner hiding), persistent workspaces, force assignment, multiple monitors, display hot-plug.
- Commands: `workspace` (all forms), `workspace-back-and-forth`, `move-node-to-workspace`, `summon-workspace`, `move-workspace-to-monitor`, `focus-monitor`, `move-node-to-monitor`, `move-mouse`; the `on-focused-monitor-changed` callback.
- **Exit:** `alt-1..9`, `alt-a..z`, `alt-shift-*`, `alt-tab`, `alt-shift-tab` and `alt-ctrl-h/l` behave like AeroSpace with laptop plus one external display. Workspaces 1–10 stay on the main display and A–Z on the secondary one.

### Phase 4: the rest of the tree commands
- `move`, `swap`, `join-with`, `split`, `resize`, every `layout` variant including floating and tiling, `fullscreen`, `macos-native-fullscreen`, `macos-native-minimize`, `close-all-windows-but-current`, `focus` dfs/`--dfs-index`/boundaries, `focus-back-and-forth`.
- **Exit:** each command matches the phase 0 golden traces, compared on tree shape and frames within 2px.

### Phase 5: bindings, modes, callbacks, CLI (AeroSpace parity complete)
- Hotkeys and modes, `trigger-binding`, every callback, exec environment, socket server and `windoz` CLI, every `list-*` command with `--format`/`--json`/`--count`, `subscribe`, `eval`, `echo`, `test`, `config`, `reload-config`, `auto-reload-config` (with `notify`), `enable`, `run-callback`, `volume`, the `debug-windows` text dump.
- **Exit:** every AeroSpace feature your config uses works (the parity items in section 8), with the script hooks removed. The phase 0 golden traces pass for the CLI queries.

### Phase 6: your scripts, built in (**daily-driver milestone**)
Each item replaces one script and removes a limitation listed in your README:

| Today (script) | Built-in replacement |
|---|---|
| `cycle-layout.sh`: fullscreen, column, rows, custom 60/40, with the solo window floated to fake empty space | A new container layout `master-stack` with `main-ratio` and `keep-main-size-when-alone`. Empty space is a layout feature instead of a floating hack. New commands: `layout-preset <name>` and `layout-preset --cycle`, with the preset list and order in config (`layout-presets = ['fullscreen', 'column', 'rows', 'custom']`). |
| Layout remembered per workspace and per monitor setup, in files; falls back to the last layout picked anywhere | Remembered in `~/.local/state/windoz/state.json`, keyed by setup, with the same fallback. A setup is the sorted list of monitor names with duplicates numbered, the same rule as `state.sh`. The main window of `custom` is remembered too. |
| `cycle-layout.sh forget` on manual layout keys | Built in: any manual tree command on a workspace (`layout`, `join-with`, `flatten-workspace-tree`, …) clears that workspace's remembered preset. |
| `hide-ghost-windows.sh` floats windows macOS isn't drawing, polling with a 0.3s sleep | Built in: windows that aren't on screen (inactive native tabs, windows on another macOS Space) go into a "ghost" special container during sync and come back when visible. No race, no tiles left empty. Setting: `ignore-offscreen-windows = true`. |
| `workspace-memory.sh save/watch` polls every 3s | The state file is written by the core on every change, debounced. No polling. |
| `workspace-memory.sh restore` matches by id, then app + title, then the app's last workspace | The same matching order, but it restores **the whole tree**: window order, container nesting and weights. That fixes "window order isn't restored". Restore runs inside the startup scan, before the first layout. |
| Monitor setups: re-arrange after two matching 1s checks | Driven by the screen-parameters-changed notification with a debounce. Each setup's workspace↔monitor map and visible workspaces are restored. A setup seen for the first time keeps the default arrangement and is remembered from then on. |
| `workspace-memory.sh place`: the new window flashes on the current workspace, then moves | Placement runs during sync, before the first layout, so there's no flash. Same rules: join the app's windows when they're all on one workspace, otherwise the app's last workspace; stay put if the app already has a window here or is spread over several; dialogs and floating windows stay put; focus follows the window if you were using that app. Setting: `[app-workspace-memory] enabled = true, roaming-apps = [...]`. User `[[on-window-detected]]` rules run first and win. |
| `restore.log` | A `windoz` log target (`~/Library/Logs/windoz/placement.log`) listing every restore, setup change and new-window move. |

Deliverable: `fixtures/user-config/windoz.toml`, your config ported with no `exec-and-forget` script calls. It becomes your real config.

- **Exit:** everything in section 8 works, including the native items. The README's behaviour is reproduced with its "Limits" bullets fixed. Uninstall AeroSpace and use windoz for a week.

### Phase 7: mouse and hardening
- Drag to move and resize, focus-follows-mouse, `automatically-unhide-macos-hidden-apps`, special containers (minimized, hidden, native fullscreen), sleep/wake resync, app quirks (JetBrains splash and dialogs, Electron, Finder desktop, System Settings sheets, Chrome PiP), native tabs.
- **Exit:** a manual QA matrix (section 9) passes, and a week of daily use produces no stuck windows.

### Phase 8: GPUI UI and packaging
- Menu-bar item, the GPUI windows from section 6, `start-at-login`, `xtask install` (copies the app to `~/Applications` and symlinks the CLI into `~/.local/bin`), log rotation in `~/Library/Logs/windoz`.
- **Exit:** a fresh-Mac install from the repo needs only `cargo xtask install` and granting Accessibility.

---

## 8. Acceptance checklist from your config

**AeroSpace parity (phase 5):**
- [ ] `config-version = 2`; every top-level key in `aerospace.toml` accepted
- [ ] Gaps of 10px inner and outer, accordion padding 0, default `tiles` layout, `auto` orientation
- [ ] Both normalizations on
- [ ] `on-focused-monitor-changed = ['move-mouse monitor-lazy-center']`
- [ ] `on-focus-changed`, `exec-on-workspace-change` and `after-startup-command` fire with the correct environment (tested with a dummy hook)
- [ ] 31 persistent workspaces; 1–10 → `main`, letters → `['secondary', 'main']`
- [ ] Main mode: `alt-slash` and `alt-comma` (layout toggles with two values), `cmd-alt-ctrl-left` (`swap dfs-next --wrap-around`), `alt-ctrl-h/l` (`workspace --wrap-around prev/next`), `alt-hjkl`, `alt-minus` and `alt-equal` (`resize smart ±50`), `alt-1..9` / `alt-a..z`, `alt-shift-1..9` / `alt-shift-a..z`, `alt-tab`, `alt-shift-tab`, `alt-shift-semicolon` → service mode
- [ ] Service mode: `esc` (reload and return to main), `r` (flatten), `f` (`layout floating tiling`), `backspace` (close all but current), `alt-shift-hjkl` (`join-with`)
- [ ] `[[on-window-detected]]` matching with `if.during-aerospace-startup`, `check-further-callbacks`

**Built-in features (phase 6), bound in `windoz.toml`:**
- [ ] `alt-ctrl-left` → `layout-preset --cycle` (fullscreen → column → rows → custom)
- [ ] `alt-ctrl-f/c/r/m` → `layout-preset fullscreen|column|rows|custom`; custom = focused window 60% on the left, gaps included, and keeps 60% when alone
- [ ] Manual layout keys (`alt-slash`, `alt-comma`, service `r` and `alt-shift-hjkl`) clear the remembered preset
- [ ] Presets are remembered per workspace and per monitor setup, and applied again on new windows, restart and hot-plug
- [ ] Inactive native tabs, minimized windows and windows on other Spaces don't take a tile
- [ ] After a restart, windows return to their workspaces **in their previous order**; after a reboot, apps return to their last workspace
- [ ] Each monitor setup (laptop only, office, home) restores its own workspace↔monitor map and visible workspaces
- [ ] New windows go to their app's workspace with no flash; `roaming-apps` are left alone

---

## 9. Testing strategy

| Layer | How |
|---|---|
| Core | Unit tests per command; `insta` snapshots of the tree and frames; `proptest` invariants (no lost windows, normalization idempotent, frames inside the monitor, weights add up) |
| Command parser and config | Table-driven tests built from every man page synopsis; fixture configs including yours and the default config; error-message snapshots |
| Refresh loop | A `FakePlatform` that implements the Platform trait with simulated apps, windows and monitors, scripted event sequences (open, close, minimize, hot-plug) and assertions on effects |
| Compatibility | Replay of the phase 0 golden traces against windoz on a real Mac session (`cargo xtask compat`) |
| Manual QA matrix | Ghostty, cmux, Chrome (tabs, PiP), Slack, Zed, IntelliJ, Finder, System Settings, Preview; laptop only, laptop + external, two externals with the lid closed; sleep/wake; hot-plug |

CI: `cargo test` for the platform-free crates runs anywhere; macOS-only crates build on a macOS runner.

---

## 10. Decisions

- **2026-10-21: the scripts are replaced by built-in features (phase 6), with no compatibility layer.** The CLI is only `windoz`, with no `aerospace` symlink.
- **Open: GPUI source.** A fixed Zed git revision (the newest APIs, but upgrades can break things) or the crates.io release (stable, but behind). This gets settled in phase 0.

---

*Generated with Claude AI — please review before distribution.*
