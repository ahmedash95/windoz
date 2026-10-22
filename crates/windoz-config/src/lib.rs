//! windoz.toml (AeroSpace-compatible TOML) → typed `Config`.
//!
//! The types and function signatures here are a CONTRACT (lead-owned): the config agent
//! implements bodies and may ADD fields, but must not rename/remove existing ones without
//! coordinating (windoz-core reads them).
//!
//! Schema, defaults, validation rules and messages follow AeroSpace 0.21.3 (MIT,
//! `Sources/AppBundle/config/*`, Copyright © 2023 Nikita Bobko), plus the windoz-only keys
//! documented in `docs/AGENTS.md`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use windoz_command::expr::Expr;
use windoz_command::{Command, MonitorPattern};
use windoz_types::{ContainerLayout, Hotkey, Orientation};

pub mod keys;
mod parse;
mod query;

pub use keys::KeyMappingPreset;

/// The upstream AeroSpace 0.21.3 default config, embedded. `Config::default()` parses it.
pub const DEFAULT_CONFIG_TOML: &str =
    include_str!("../../../docs/reference/aerospace-0.21.3/default-config.toml");

#[derive(Debug, Clone, PartialEq)]
pub enum DefaultOrientation {
    Horizontal,
    Vertical,
    /// wide monitor → horizontal, tall → vertical
    Auto,
}

/// A gap value: constant, or per-monitor list `[{ monitor.main = 16 }, { monitor."re" = 32 }, 24]`.
#[derive(Debug, Clone, PartialEq)]
pub enum GapValue {
    Constant(u32),
    PerMonitor {
        rules: Vec<(MonitorPattern, u32)>,
        default: u32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gaps {
    pub inner_horizontal: GapValue,
    pub inner_vertical: GapValue,
    pub outer_left: GapValue,
    pub outer_bottom: GapValue,
    pub outer_top: GapValue,
    pub outer_right: GapValue,
}

impl Gaps {
    pub fn zero() -> Gaps {
        Gaps {
            inner_horizontal: GapValue::Constant(0),
            inner_vertical: GapValue::Constant(0),
            outer_left: GapValue::Constant(0),
            outer_bottom: GapValue::Constant(0),
            outer_top: GapValue::Constant(0),
            outer_right: GapValue::Constant(0),
        }
    }
}

/// A binding: the parsed hotkey, its original notation (for `trigger-binding` and
/// `config --get`), and the command list it runs.
///
/// A command string with shell operators other than `;` (`a && b`, `a || b`, pipes, parens) is
/// stored as one `Command::Eval { stdin: false, expr: Some(<string>) }`; run it through
/// `windoz_command::expr::parse`. `a; b` strings are flattened into separate commands.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub notation: String,
    pub hotkey: Hotkey,
    pub commands: Vec<Command>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mode {
    pub name: String,
    pub bindings: Vec<Binding>,
}

/// `[[on-window-detected]]`
#[derive(Debug, Clone, PartialEq)]
pub struct WindowDetectedCallback {
    pub app_id: Option<String>,
    /// case-insensitive regex source
    pub app_name_regex_substring: Option<String>,
    pub window_title_regex_substring: Option<String>,
    /// workspace name the window is on when detected
    pub workspace: Option<String>,
    pub during_startup: Option<bool>,
    pub check_further_callbacks: bool,
    /// AeroSpace 0.21.3 accepts any command here (the old allow-list is gone); only `eval` is
    /// rejected. Validated at load time.
    pub run: Vec<Command>,
    /// AeroSpace 0.21.3 command-style matcher: `if = 'test %{app-bundle-id} = com.foo'`.
    /// The window matches when the expression exits 0. `None` for the legacy `if.*` table form
    /// (or when `if` is omitted). Added by the config agent.
    pub if_command: Option<Expr>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExecConfig {
    pub inherit_env_vars: bool,
    /// Values may reference `${VAR}` of the inherited env; expanded at exec time by core.
    pub env_vars: BTreeMap<String, String>,
}

impl Default for ExecConfig {
    /// AeroSpace's fallback when there's no `[exec]` section: inherit, and put Homebrew on PATH.
    fn default() -> Self {
        ExecConfig {
            inherit_env_vars: true,
            env_vars: BTreeMap::from([(
                "PATH".to_string(),
                "/opt/homebrew/bin:/opt/homebrew/sbin:${PATH}".to_string(),
            )]),
        }
    }
}

// ---------- windoz-only (phase 6: built-in replacements of the user's scripts) ----------

#[derive(Debug, Clone, PartialEq)]
pub enum PresetKind {
    /// root h_accordion (each window fills the screen)
    Fullscreen,
    /// root h_tiles, balanced
    Column,
    /// root v_tiles, balanced
    Rows,
    /// master-stack: main window left `main_ratio`, others stacked right
    MasterStack {
        main_ratio: f64,
        keep_main_size_when_alone: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutPreset {
    pub name: String,
    pub kind: PresetKind,
}

impl LayoutPreset {
    /// The built-in presets: fullscreen, column, rows, custom (master-stack 0.6, keeps its size
    /// when alone). Always defined, even when not configured; `[layout-preset.<name>]` can
    /// override them.
    pub fn builtins() -> Vec<LayoutPreset> {
        vec![
            LayoutPreset {
                name: "fullscreen".into(),
                kind: PresetKind::Fullscreen,
            },
            LayoutPreset {
                name: "column".into(),
                kind: PresetKind::Column,
            },
            LayoutPreset {
                name: "rows".into(),
                kind: PresetKind::Rows,
            },
            LayoutPreset {
                name: "custom".into(),
                kind: PresetKind::MasterStack {
                    main_ratio: 0.6,
                    keep_main_size_when_alone: true,
                },
            },
        ]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AppWorkspaceMemory {
    pub enabled: bool,
    /// bundle ids whose new windows stay where they open
    pub roaming_apps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub config_version: u32,
    pub after_startup_command: Vec<Command>,
    pub start_at_login: bool,
    pub auto_reload_config: bool,
    pub enable_normalization_flatten_containers: bool,
    pub enable_normalization_opposite_orientation_for_nested_containers: bool,
    pub accordion_padding: u32,
    pub default_root_container_layout: ContainerLayout,
    pub default_root_container_orientation: DefaultOrientation,
    pub on_focused_monitor_changed: Vec<Command>,
    pub on_focus_changed: Vec<Command>,
    pub on_mode_changed: Vec<Command>,
    /// argv, e.g. ['/bin/bash', '-c', '...']
    pub exec_on_workspace_change: Vec<String>,
    pub automatically_unhide_macos_hidden_apps: bool,
    pub persistent_workspaces: Vec<String>,
    pub focus_follows_mouse: bool,
    pub gaps: Gaps,
    /// workspace name → ordered monitor patterns
    pub workspace_to_monitor_force_assignment: BTreeMap<String, Vec<MonitorPattern>>,
    /// always contains "main"
    pub modes: BTreeMap<String, Mode>,
    pub on_window_detected: Vec<WindowDetectedCallback>,
    pub exec: ExecConfig,
    // windoz-only
    /// Ordered list used by `layout-preset --cycle`. Default: fullscreen, column, rows, custom.
    pub layout_presets: Vec<LayoutPreset>,
    /// Remember presets per workspace per monitor setup and re-apply them.
    pub remember_layout_presets: bool,
    /// Float windows that aren't on screen (inactive native tabs, other Spaces) out of tiling.
    pub ignore_offscreen_windows: bool,
    /// Persist the full tree + window→workspace placement and restore after restart.
    pub restore_workspaces_on_startup: bool,
    /// Remember workspace↔monitor map + visible workspaces per monitor setup.
    pub remember_monitor_setups: bool,
    pub app_workspace_memory: AppWorkspaceMemory,
    /// Show a HUD with the mode name on mode change.
    pub show_mode_hud: bool,
    // ---- added by the config agent ----
    /// `key-mapping.preset`
    pub key_mapping_preset: KeyMappingPreset,
    /// `key-mapping.key-notation-to-key-code`, resolved to key codes.
    pub key_notation_to_key_code: BTreeMap<String, u16>,
    /// Every preset `layout-preset <name>` can address: the built-ins (possibly overridden)
    /// followed by user-defined `[layout-preset.<name>]` tables. `layout_presets` is the
    /// `--cycle` subset/order.
    pub layout_preset_definitions: Vec<LayoutPreset>,
}

impl Config {
    /// Look up a preset by name among `layout_preset_definitions`.
    pub fn layout_preset(&self, name: &str) -> Option<&LayoutPreset> {
        self.layout_preset_definitions
            .iter()
            .find(|p| p.name == name)
    }

    /// AeroSpace's fallback values (what you get for keys you omit), with windoz-only features
    /// off and the built-in layout presets defined.
    pub fn fallback() -> Config {
        Config {
            config_version: 1,
            after_startup_command: Vec::new(),
            start_at_login: false,
            auto_reload_config: false,
            enable_normalization_flatten_containers: true,
            enable_normalization_opposite_orientation_for_nested_containers: true,
            accordion_padding: 30,
            default_root_container_layout: ContainerLayout::Tiles,
            default_root_container_orientation: DefaultOrientation::Auto,
            on_focused_monitor_changed: Vec::new(),
            on_focus_changed: Vec::new(),
            on_mode_changed: Vec::new(),
            exec_on_workspace_change: Vec::new(),
            automatically_unhide_macos_hidden_apps: false,
            persistent_workspaces: Vec::new(),
            focus_follows_mouse: false,
            gaps: Gaps::zero(),
            workspace_to_monitor_force_assignment: BTreeMap::new(),
            modes: BTreeMap::from([(
                "main".to_string(),
                Mode {
                    name: "main".into(),
                    bindings: Vec::new(),
                },
            )]),
            on_window_detected: Vec::new(),
            exec: ExecConfig::default(),
            layout_presets: LayoutPreset::builtins(),
            // windoz's built-in replacements for the AeroSpace helper scripts are on unless a
            // config turns them off: without them a restart loses every window's workspace.
            remember_layout_presets: true,
            ignore_offscreen_windows: true,
            restore_workspaces_on_startup: true,
            remember_monitor_setups: true,
            app_workspace_memory: AppWorkspaceMemory {
                enabled: true,
                roaming_apps: Vec::new(),
            },
            show_mode_hud: false,
            key_mapping_preset: KeyMappingPreset::Qwerty,
            key_notation_to_key_code: BTreeMap::new(),
            layout_preset_definitions: LayoutPreset::builtins(),
        }
    }
}

impl Default for Config {
    /// Equivalent to parsing docs/reference/aerospace-0.21.3/default-config.toml (embedded),
    /// with windoz-only features on.
    fn default() -> Self {
        let parsed = parse_config(DEFAULT_CONFIG_TOML);
        debug_assert!(
            parsed.errors.is_empty(),
            "default config: {:?}",
            parsed.errors
        );
        parsed.config
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    /// TOML key path, e.g. `mode.main.binding.alt-q`
    pub key_path: String,
    pub message: String,
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.key_path.is_empty() {
            write!(f, "{}", self.message)
        } else {
            write!(f, "{}: {}", self.key_path, self.message)
        }
    }
}

/// Result of parsing: on any error the config is still produced from defaults + whatever
/// parsed, so callers decide (AeroSpace keeps the previous config on reload failure).
#[derive(Debug, Clone)]
pub struct ParsedConfig {
    pub config: Config,
    pub errors: Vec<ConfigError>,
    pub warnings: Vec<ConfigError>,
}

pub fn parse_config(toml_src: &str) -> ParsedConfig {
    parse::parse_config(toml_src)
}

/// Lookup order: `~/.config/windoz/windoz.toml`, `~/.windoz.toml`. `None` → built-in default.
/// Both existing is an error (like AeroSpace).
pub fn find_config_path(home: &Path) -> Result<Option<PathBuf>, ConfigError> {
    let candidates = [
        home.join(".config").join("windoz").join("windoz.toml"),
        home.join(".windoz.toml"),
    ];
    let existing: Vec<PathBuf> = candidates.into_iter().filter(|p| p.is_file()).collect();
    match existing.len() {
        0 => Ok(None),
        1 => Ok(existing.into_iter().next()),
        _ => Err(ConfigError {
            key_path: String::new(),
            message: format!(
                "Ambiguous config error. Several configs found:\n{}",
                existing
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
        }),
    }
}

/// Value for `config --get <name>` (dotted key path, e.g. `gaps.inner.horizontal`,
/// `mode.main.binding`). Returns the TOML-ish text or JSON when `json`.
///
/// Like AeroSpace 0.21.3, only the `mode.*` subtree is exposed (`config --get mode --keys`,
/// `config --get mode.main.binding --json`, `config --get mode.main.binding.alt-1`).
pub fn query(config_src: &str, name: &str, json: bool, keys: bool) -> Result<String, String> {
    query::query(config_src, name, json, keys)
}

/// All leaf key paths (`config --all-keys`) and top-level keys (`--major-keys`).
pub fn all_keys(config_src: &str) -> Vec<String> {
    query::all_keys(config_src)
}
pub fn major_keys(config_src: &str) -> Vec<String> {
    query::major_keys(config_src)
}

/// Orientation for `auto` given monitor size.
pub fn resolve_orientation(o: &DefaultOrientation, width: f64, height: f64) -> Orientation {
    match o {
        DefaultOrientation::Horizontal => Orientation::Horizontal,
        DefaultOrientation::Vertical => Orientation::Vertical,
        DefaultOrientation::Auto => {
            if width >= height {
                Orientation::Horizontal
            } else {
                Orientation::Vertical
            }
        }
    }
}

/// Set a top-level boolean key (e.g. `start-at-login`) in config source text, keeping comments
/// and formatting. Adds the key before the first table when it's missing.
pub fn set_top_level_bool(config_src: &str, key: &str, value: bool) -> Result<String, String> {
    let mut doc: toml_edit::DocumentMut = config_src
        .parse()
        .map_err(|e: toml_edit::TomlError| e.to_string())?;
    match doc.get_mut(key) {
        Some(item) if item.is_value() => {
            let decor = item.as_value().map(|v| v.decor().clone());
            *item = toml_edit::value(value);
            if let (Some(decor), Some(v)) = (decor, item.as_value_mut()) {
                *v.decor_mut() = decor;
            }
        }
        Some(_) => return Err(format!("'{key}' isn't a plain value")),
        None => {
            doc.insert(key, toml_edit::value(value));
        }
    }
    Ok(doc.to_string())
}
