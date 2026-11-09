//! The window manager brain: monitors, workspaces, focus, modes, command execution, callbacks,
//! subscriptions and (phase 6) layout presets / workspace memory / monitor setups / ghost
//! windows. Pure: consumes `PlatformEvent`s, produces `Effect`s + `Notice`s.
//!
//! The `Wm` API below is a CONTRACT (lead-owned) used by windoz-app. The core agent implements
//! it and may ADD items; changing existing signatures needs coordination.

mod callbacks;
mod commands;
mod debug;
mod events;
mod focus;
mod ghosts;
mod hotkeys;
mod memory;
mod model;
mod monitors;
mod mouse;
mod presets;
mod session;
mod state;
mod subscribe;
mod workspaces;

use std::path::PathBuf;

use windoz_command::SubscribeEvent;
use windoz_config::ConfigError;
use windoz_types::{Effect, PlatformEvent, PlatformQuery, WindowId};

pub struct WmInit {
    /// User's home dir; config lookup (`windoz_config::find_config_path`) starts here.
    pub home: PathBuf,
    /// Contents of ~/.local/state/windoz/state.json from the previous run, if any.
    pub persisted_state: Option<String>,
    /// Environment of the server process (for `exec.inherit-env-vars`).
    pub env: Vec<(String, String)>,
    pub version: String,
}

/// Per-invocation context for CLI commands.
#[derive(Debug, Clone, Default)]
pub struct CommandContext {
    pub window_id: Option<WindowId>,
    pub workspace: Option<String>,
    pub stdin: Option<String>,
}

/// Result of a CLI command. `stdout`/`stderr` are lines joined with `\n`, without a trailing
/// newline (the CLI prints them with one, like AeroSpace's client).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Things for the app layer (not the platform): UI, persistence, IPC fan-out.
#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    /// Send this JSON line to every `subscribe` client that asked for `event`.
    Broadcast { event: SubscribeEvent, json: String },
    /// Menu-bar status: focused workspace, current mode, enabled flag, and the workspaces worth
    /// showing (non-empty ones plus the focused one) in display order.
    Status {
        workspace: String,
        mode: String,
        enabled: bool,
        workspaces: Vec<WorkspaceStatus>,
    },
    /// Config failed to load/reload; show the GPUI error window unless `no_gui`.
    ConfigErrors {
        errors: Vec<ConfigError>,
        no_gui: bool,
    },
    /// Persist this JSON to ~/.local/state/windoz/state.json (app debounces writes).
    PersistState(String),
    /// Show the volume HUD (level 0..=100, muted).
    VolumeHud { level: u8, muted: bool },
    /// Show the mode HUD (config `show-mode-hud`).
    ModeHud(String),
    /// Start/stop watching the config file (auto-reload-config).
    WatchConfig(Option<PathBuf>),
    /// Append a line to ~/Library/Logs/windoz/placement.log (restores, setup changes, moves).
    PlacementLog(String),
    /// macOS Accessibility is broken (apps list themselves instead of their windows): tell the
    /// user to restart the Mac.
    AccessibilityBroken { apps: Vec<String> },
    /// Accessibility works again: close that warning.
    AccessibilityRecovered,
}

/// One workspace in the menu-bar status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceStatus {
    pub name: String,
    pub focused: bool,
    /// Shown on some monitor (several can be in a multi-monitor setup).
    pub visible: bool,
    /// 1-based `%{monitor-id}` the workspace belongs to.
    pub monitor_id: u32,
    pub window_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Output {
    pub effects: Vec<Effect>,
    pub notices: Vec<Notice>,
}

pub struct Wm {
    state: state::State,
}

impl Wm {
    /// Loads config (errors → Notice::ConfigErrors and built-in default config), registers the
    /// main mode's hotkeys. Waits for the first `PlatformEvent::Snapshot` before managing.
    pub fn new(init: WmInit) -> (Wm, Output) {
        let mut state = state::State::new(init);
        let out = state.take_output();
        (Wm { state }, out)
    }

    /// Feed one platform event. Runs a full refresh session (sync → on-window-detected →
    /// normalize → layout → diff → callbacks) and returns what to do.
    pub fn handle_event(&mut self, ev: PlatformEvent, q: &dyn PlatformQuery) -> Output {
        self.state.begin_session();
        self.state.handle_platform_event(ev, q);
        self.state.finish_session(q);
        self.state.take_output()
    }

    /// Execute one CLI request (argv without program name). `subscribe` is handled by the app's
    /// server (it calls `subscribe_initial` then forwards Broadcast notices).
    pub fn run_cli(
        &mut self,
        args: &[String],
        ctx: CommandContext,
        q: &dyn PlatformQuery,
    ) -> (CommandOutput, Output) {
        self.state.begin_session();
        let out = self
            .state
            .run_cli(args, ctx.window_id, ctx.workspace, ctx.stdin, q);
        (out, self.state.take_output())
    }

    /// Initial JSON lines sent to a new `subscribe` client.
    pub fn subscribe_initial(&self, events: &[SubscribeEvent]) -> Vec<String> {
        self.state.subscribe_initial(events)
    }

    /// Re-read the config file from disk (auto-reload watcher, menu-bar "Reload config").
    pub fn reload_config(
        &mut self,
        no_gui: bool,
        q: &dyn PlatformQuery,
    ) -> (CommandOutput, Output) {
        // Works while disabled too (menu bar), unlike the CLI path.
        self.state.begin_session();
        let out = self.state.reload_config_now(no_gui, q);
        (out, self.state.take_output())
    }

    /// Menu-bar Enable/Disable.
    pub fn set_enabled(&mut self, enabled: bool, q: &dyn PlatformQuery) -> Output {
        self.state.begin_session();
        self.state.set_enabled_state(enabled);
        self.state.after_command(q);
        self.state.finish_session(q);
        self.state.take_output()
    }

    /// Text for the debug-windows viewer: model dump (trees per workspace, classification,
    /// frames).
    pub fn debug_dump(&self) -> String {
        self.state.debug_dump()
    }

    /// Before quitting: bring every hidden window back on screen (like AeroSpace on quit/disable).
    pub fn shutdown(&mut self) -> Output {
        self.state.shutdown();
        self.state.take_output()
    }

    // ----- inspection helpers (added by core; used by tests and the app) -----

    /// Focused window, if any.
    pub fn focused_window(&self) -> Option<WindowId> {
        self.state.focused_window()
    }

    /// Focused workspace name.
    pub fn focused_workspace(&self) -> String {
        self.state.live_focus().workspace
    }

    /// Workspace a window belongs to (`None` for unknown, minimized and popup windows).
    pub fn window_workspace(&self, w: WindowId) -> Option<String> {
        self.state.window_visual_workspace(w)
    }

    /// Visible workspace per monitor, in `%{monitor-id}` order.
    pub fn visible_workspaces(&self) -> Vec<String> {
        self.state.visible_workspaces()
    }

    /// Tree dump of a workspace (`h_tiles\n├── window 1 …`), `None` if it doesn't exist.
    pub fn workspace_tree_dump(&self, ws: &str) -> Option<String> {
        self.state.workspaces.get(ws).map(|w| w.tree.dump())
    }

    /// Current binding mode (`None` while disabled).
    pub fn mode(&self) -> Option<String> {
        self.state.mode.clone()
    }

    pub fn is_enabled(&self) -> bool {
        self.state.enabled
    }

    /// Last frame the core asked the platform to apply to a window.
    pub fn applied_frame(&self, w: WindowId) -> Option<windoz_types::Rect> {
        self.state.windows.get(&w).and_then(|x| x.last_applied)
    }
}
