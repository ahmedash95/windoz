//! The core state (`State`) behind `Wm`, plus construction and config loading.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;

use windoz_config::{Config, ConfigError};
use windoz_types::{AppInfo, Effect, HotkeyId, Pid, WindowId};

use crate::memory::Memory;
use crate::model::{FrozenFocus, Mon, PointKey, Slot, Win, Ws};
use crate::mouse::Drag;
use crate::{Notice, Output, WmInit, WorkspaceStatus};

/// The built-in default config (upstream AeroSpace default), used for `config --get` queries
/// when no config file exists.
pub(crate) const DEFAULT_CONFIG_SRC: &str =
    include_str!("../../../docs/reference/aerospace-0.21.3/default-config.toml");

pub(crate) const APP_NAME: &str = "windoz";

pub(crate) struct State {
    pub home: PathBuf,
    pub env: Vec<(String, String)>,
    pub version: String,

    pub config: Config,
    /// Source text of the active config (for `config --get`).
    pub config_src: String,
    pub config_path: Option<PathBuf>,

    /// Window management enabled (`enable on|off`).
    pub enabled: bool,
    /// First `Snapshot` received.
    pub started: bool,
    /// The startup session is running (on-window-detected `if.during-aerospace-startup`).
    pub startup_session: bool,
    /// Active binding mode. `None` while disabled.
    pub mode: Option<String>,

    /// Sorted left-to-right; `id` = index + 1.
    pub monitors: Vec<Mon>,
    /// `monitors` is a stand-in until the first snapshot arrives.
    pub fallback_monitor: bool,
    pub apps: BTreeMap<Pid, AppInfo>,
    pub windows: BTreeMap<WindowId, Win>,
    pub workspaces: BTreeMap<String, Ws>,
    /// Monitor point → visible workspace.
    pub visible: BTreeMap<PointKey, String>,
    /// Monitor point → previously visible workspace (stub workspace preference).
    pub prev_visible: BTreeMap<PointKey, String>,

    pub focus: FrozenFocus,
    pub last_known_focus: FrozenFocus,
    pub prev_focus: Option<FrozenFocus>,
    pub prev_workspace: Option<String>,
    pub in_focus_callback: bool,
    /// Window the platform last reported as focused (or that we last asked it to focus).
    pub native_focus: Option<WindowId>,
    /// A `FocusChanged` arrived that hasn't been applied to the model yet.
    pub native_focus_dirty: bool,
    /// Focused window when the current session started (native focus sync).
    pub session_start_focus: Option<WindowId>,
    /// Last app the platform reported as active.
    pub active_app: Option<Pid>,

    pub hotkey_seq: HotkeyId,
    /// Registered hotkey id → (mode, binding index in that mode).
    pub hotkeys: HashMap<HotkeyId, (String, usize)>,

    pub drag: Option<Drag>,
    /// Recently removed windows and where they were, newest last (see `register_window`).
    pub forgotten: VecDeque<(WindowId, Slot)>,
    pub memory: Memory,

    /// Effects/notices produced by the running session.
    pub out: Output,
    /// Windows to raise after frames are applied (fullscreen command).
    pub pending_raise: Vec<WindowId>,

    pub pending_mode_callbacks: u32,
    pub last_status: Option<(String, String, bool, Vec<WorkspaceStatus>)>,
    pub last_persisted: Option<String>,
    pub mouse_tracking: bool,
}

pub(crate) struct LoadedConfig {
    pub config: Config,
    pub src: String,
    pub path: Option<PathBuf>,
    pub errors: Vec<ConfigError>,
    pub warnings: Vec<ConfigError>,
}

impl State {
    pub fn new(init: WmInit) -> State {
        let memory = Memory::from_persisted(init.persisted_state.as_deref());
        let initial_ws = "1".to_string();
        let focus = FrozenFocus {
            window: None,
            workspace: initial_ws,
            monitor: 1,
        };
        let mut s = State {
            home: init.home,
            env: init.env,
            version: init.version,
            config: Config::default(),
            config_src: DEFAULT_CONFIG_SRC.to_string(),
            config_path: None,
            enabled: true,
            started: false,
            startup_session: false,
            mode: None,
            monitors: Vec::new(),
            fallback_monitor: true,
            apps: BTreeMap::new(),
            windows: BTreeMap::new(),
            workspaces: BTreeMap::new(),
            visible: BTreeMap::new(),
            prev_visible: BTreeMap::new(),
            focus: focus.clone(),
            last_known_focus: focus,
            prev_focus: None,
            prev_workspace: None,
            in_focus_callback: false,
            native_focus: None,
            native_focus_dirty: false,
            forgotten: VecDeque::new(),
            session_start_focus: None,
            active_app: None,
            hotkey_seq: 0,
            hotkeys: HashMap::new(),
            drag: None,
            memory,
            out: Output::default(),
            pending_raise: Vec::new(),
            pending_mode_callbacks: 0,
            last_status: None,
            last_persisted: None,
            mouse_tracking: false,
        };
        s.set_fallback_monitor();
        let loaded = s.load_config_from_disk();
        if !loaded.errors.is_empty() {
            tracing::warn!(
                count = loaded.errors.len(),
                "config has errors, using the built-in default"
            );
            s.notice(Notice::ConfigErrors {
                errors: loaded.errors,
                no_gui: false,
            });
            // Keep the default config but remember the path so `reload-config` re-reads it.
            s.config_path = loaded.path;
        } else {
            s.config = loaded.config;
            s.config_src = loaded.src;
            s.config_path = loaded.path;
        }
        s.ensure_persistent_workspaces();
        s.ensure_visible_workspaces();
        let ws = s.active_workspace_of(s.main_monitor_index());
        s.focus = FrozenFocus {
            window: None,
            workspace: ws.clone(),
            monitor: 1,
        };
        s.last_known_focus = s.focus.clone();
        s.apply_config_side_effects();
        s.activate_mode(Some("main".to_string()), true);
        s.push_status();
        s
    }

    pub fn effect(&mut self, e: Effect) {
        self.out.effects.push(e);
    }

    pub fn notice(&mut self, n: Notice) {
        self.out.notices.push(n);
    }

    pub fn take_output(&mut self) -> Output {
        std::mem::take(&mut self.out)
    }

    /// Reads and parses the config file. Missing file → built-in default.
    pub fn load_config_from_disk(&self) -> LoadedConfig {
        match windoz_config::find_config_path(&self.home) {
            Err(e) => LoadedConfig {
                config: Config::default(),
                src: DEFAULT_CONFIG_SRC.to_string(),
                path: None,
                errors: vec![e],
                warnings: Vec::new(),
            },
            Ok(None) => LoadedConfig {
                config: Config::default(),
                src: DEFAULT_CONFIG_SRC.to_string(),
                path: None,
                errors: Vec::new(),
                warnings: Vec::new(),
            },
            Ok(Some(path)) => match std::fs::read_to_string(&path) {
                Err(e) => LoadedConfig {
                    config: Config::default(),
                    src: DEFAULT_CONFIG_SRC.to_string(),
                    path: Some(path.clone()),
                    errors: vec![ConfigError {
                        key_path: String::new(),
                        message: format!("Can't read config file '{}': {e}", path.display()),
                    }],
                    warnings: Vec::new(),
                },
                Ok(src) => {
                    let parsed = windoz_config::parse_config(&src);
                    LoadedConfig {
                        config: parsed.config,
                        src,
                        path: Some(path),
                        errors: parsed.errors,
                        warnings: parsed.warnings,
                    }
                }
            },
        }
    }

    /// Platform-facing consequences of the active config: mouse tracking, login item, config
    /// watcher.
    pub fn apply_config_side_effects(&mut self) {
        let track = self.config.focus_follows_mouse && self.enabled;
        self.mouse_tracking = track;
        self.effect(windoz_types::Effect::SetMouseMoveTracking(track));
        let sal = self.config.start_at_login;
        self.effect(windoz_types::Effect::SetStartAtLogin(sal));
        let watch = if self.config.auto_reload_config {
            self.config_path.clone()
        } else {
            None
        };
        self.notice(Notice::WatchConfig(watch));
    }

    pub fn push_status(&mut self) {
        let ws = self.focus.workspace.clone();
        let mode = self.mode.clone().unwrap_or_else(|| "main".to_string());
        let workspaces = self.status_workspaces(&ws);
        let st = (ws, mode, self.enabled, workspaces);
        if self.last_status.as_ref() != Some(&st) {
            self.last_status = Some(st.clone());
            self.notice(Notice::Status {
                workspace: st.0,
                mode: st.1,
                enabled: st.2,
                workspaces: st.3,
            });
        }
    }

    /// Workspaces for the menu bar: every non-empty one plus the focused one, in the same order
    /// as `list-workspaces`. Empty persistent workspaces are left out.
    fn status_workspaces(&self, focused: &str) -> Vec<WorkspaceStatus> {
        let visible = self.visible_workspaces();
        self.sorted_workspace_names()
            .into_iter()
            .filter(|name| name == focused || !self.ws_is_empty(name))
            .map(|name| {
                let window_count = self
                    .workspaces
                    .get(&name)
                    .map_or(0, |w| w.tree.all_windows().len())
                    + self.special_windows_of(&name).len();
                let monitor_id = self
                    .monitors
                    .get(self.workspace_monitor(&name))
                    .map_or(1, |m| m.id);
                WorkspaceStatus {
                    focused: name == focused,
                    visible: visible.contains(&name),
                    monitor_id,
                    window_count,
                    name,
                }
            })
            .collect()
    }

    /// App identity used by workspace memory: bundle id, falling back to the app name.
    pub fn app_key(&self, pid: Pid) -> String {
        match self.apps.get(&pid) {
            Some(a) => a.bundle_id.clone().unwrap_or_else(|| a.name.clone()),
            None => format!("pid-{pid}"),
        }
    }

    pub fn app_name(&self, pid: Pid) -> String {
        self.apps
            .get(&pid)
            .map(|a| a.name.clone())
            .unwrap_or_default()
    }
}
