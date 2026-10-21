//! Typed commands. CONTRACT: owned by the lead. The command agent may ADD variants/fields
//! needed to represent AeroSpace 0.21.3 syntax faithfully, but must not rename/remove existing
//! ones without coordinating (windoz-core matches on these).
//!
//! Spec: docs/reference/aerospace-0.21.3/man/aerospace-<name>.txt

use serde::{Deserialize, Serialize};
use windoz_types::{Direction, WindowId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NextPrev {
    Next,
    Prev,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DfsDirection {
    DfsNext,
    DfsPrev,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Boundaries {
    Workspace,
    AllMonitorsOuterFrame,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FocusBoundariesAction {
    Stop,
    Fail,
    WrapAroundTheWorkspace,
    WrapAroundAllMonitors,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MoveBoundariesAction {
    Stop,
    Fail,
    CreateImplicitContainer,
}

/// `<target-layout>` values of the `layout` command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayoutArg {
    HTiles,
    VTiles,
    HAccordion,
    VAccordion,
    Tiles,
    Accordion,
    Horizontal,
    Vertical,
    Tiling,
    Floating,
    /// windoz-only: `master_stack` / `h_master_stack` (phase 6)
    MasterStack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitArg {
    Horizontal,
    Vertical,
    Opposite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResizeDimension {
    Smart,
    SmartOpposite,
    Width,
    Height,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum ResizeAmount {
    Add(f64),
    Subtract(f64),
    Set(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MousePosition {
    MonitorLazyCenter,
    MonitorForceCenter,
    WindowLazyCenter,
    WindowForceCenter,
}

/// Monitor pattern, same grammar as `workspace-to-monitor-force-assignment` values:
/// `main`, `secondary`, a 1-based sequence number, or a case-insensitive regex on the name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonitorPattern {
    Main,
    Secondary,
    Number(u32),
    /// Stored as source text; compiled by the consumer (case-insensitive).
    Regex(String),
}

/// `--monitor` filter values in list-* commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonitorFilter {
    All,
    Mouse,
    Focused,
    Id(u32),
}

/// `--workspace` filter values in list-windows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkspaceFilter {
    Focused,
    Visible,
    Name(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OnOffToggle {
    On,
    Off,
    Toggle,
}

/// Output options shared by list-* commands.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OutputOpts {
    /// Raw `--format` string; parse with `crate::format::Template::parse`.
    pub format: Option<String>,
    pub count: bool,
    pub json: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallbackName {
    OnWindowDetected {
        for_every_window: bool,
        window_id: Option<WindowId>,
    },
    OnFocusChanged,
    OnFocusedMonitorChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubscribeEvent {
    FocusChanged,
    FocusedMonitorChanged,
    FocusedWorkspaceChanged,
    ModeChanged,
    WindowDetected,
    /// `binding-triggered` (AeroSpace 0.21.3 `subscribe` event, added by the command agent)
    BindingTriggered,
}

impl SubscribeEvent {
    /// All events, in the order the man page lists them.
    pub const ALL: [SubscribeEvent; 6] = [
        SubscribeEvent::FocusChanged,
        SubscribeEvent::FocusedMonitorChanged,
        SubscribeEvent::FocusedWorkspaceChanged,
        SubscribeEvent::ModeChanged,
        SubscribeEvent::WindowDetected,
        SubscribeEvent::BindingTriggered,
    ];

    /// Wire name (`focus-changed`, …), also the `_event` field of subscription JSON lines.
    pub fn name(self) -> &'static str {
        match self {
            SubscribeEvent::FocusChanged => "focus-changed",
            SubscribeEvent::FocusedMonitorChanged => "focused-monitor-changed",
            SubscribeEvent::FocusedWorkspaceChanged => "focused-workspace-changed",
            SubscribeEvent::ModeChanged => "mode-changed",
            SubscribeEvent::WindowDetected => "window-detected",
            SubscribeEvent::BindingTriggered => "binding-triggered",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfigQuery {
    Get {
        name: String,
        json: bool,
        keys: bool,
    },
    MajorKeys,
    AllKeys,
    ConfigPath,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FocusTarget {
    Direction(Direction),
    Dfs(DfsDirection),
    WindowId(WindowId),
    DfsIndex(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonitorTarget {
    Direction(Direction),
    NextPrev(NextPrev),
    Patterns(Vec<MonitorPattern>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkspaceTarget {
    Name(String),
    /// next/prev among workspaces of the focused monitor (or among stdin list when `stdin`)
    NextPrev(NextPrev),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SwapTarget {
    Direction(Direction),
    Dfs(DfsDirection),
}

/// windoz-only `layout-preset` command (phase 6, replaces cycle-layout.sh).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LayoutPresetArg {
    Name(String),
    Cycle,
    Forget,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    BalanceSizes {
        workspace: Option<String>,
    },
    Close {
        quit_if_last_window: bool,
        window_id: Option<WindowId>,
    },
    CloseAllWindowsButCurrent {
        quit_if_last_window: bool,
    },
    Config(ConfigQuery),
    DebugWindows {
        window_id: Option<WindowId>,
    },
    Echo {
        stderr: bool,
        window_id: Option<WindowId>,
        strings: Vec<String>,
    },
    Enable {
        mode: OnOffToggle,
        fail_if_noop: bool,
    },
    /// The expression text; parse with `crate::expr::parse`. `stdin` = read expr from stdin.
    Eval {
        stdin: bool,
        expr: Option<String>,
    },
    /// Rest of the line, passed to `/bin/bash -c`.
    ExecAndForget {
        script: String,
    },
    False,
    True,
    FlattenWorkspaceTree {
        workspace: Option<String>,
    },
    Focus {
        target: FocusTarget,
        ignore_floating: bool,
        boundaries: Boundaries,
        boundaries_action: FocusBoundariesAction,
        fail_if_fullscreen: bool,
        fail_if_macos_native_fullscreen: bool,
    },
    FocusBackAndForth,
    FocusMonitor {
        target: MonitorTarget,
        wrap_around: bool,
    },
    Fullscreen {
        mode: OnOffToggle,
        window_id: Option<WindowId>,
        no_outer_gaps: bool,
        fail_if_noop: bool,
    },
    JoinWith {
        direction: Direction,
        window_id: Option<WindowId>,
    },
    Layout {
        targets: Vec<LayoutArg>,
        window_id: Option<WindowId>,
        workspace: Option<String>,
        root: bool,
        fail_if_noop: bool,
    },
    ListApps {
        macos_native_hidden: Option<bool>,
        output: OutputOpts,
    },
    ListExecEnvVars,
    ListModes {
        current: bool,
        count: bool,
        json: bool,
    },
    ListMonitors {
        focused: Option<bool>,
        mouse: Option<bool>,
        output: OutputOpts,
    },
    ListWindows {
        /// `--all` is represented as monitors = [All]; `--focused` as `focused = true`.
        focused: bool,
        monitors: Vec<MonitorFilter>,
        workspaces: Vec<WorkspaceFilter>,
        pid: Option<i32>,
        app_bundle_id: Option<String>,
        output: OutputOpts,
    },
    ListWorkspaces {
        /// `--all` = monitors [All]; `--focused` = monitors [Focused] + visible Some(true)
        monitors: Vec<MonitorFilter>,
        visible: Option<bool>,
        empty: Option<bool>,
        focused: bool,
        output: OutputOpts,
    },
    MacosNativeFullscreen {
        mode: OnOffToggle,
        window_id: Option<WindowId>,
        fail_if_noop: bool,
    },
    MacosNativeMinimize {
        window_id: Option<WindowId>,
    },
    Mode {
        name: String,
    },
    Move {
        direction: Direction,
        window_id: Option<WindowId>,
        boundaries: Boundaries,
        boundaries_action: MoveBoundariesAction,
        fail_if_fullscreen: bool,
        fail_if_macos_native_fullscreen: bool,
    },
    MoveMouse {
        position: MousePosition,
        fail_if_noop: bool,
    },
    MoveNodeToMonitor {
        target: MonitorTarget,
        window_id: Option<WindowId>,
        focus_follows_window: bool,
        wrap_around: bool,
        fail_if_noop: bool,
    },
    MoveNodeToWorkspace {
        target: WorkspaceTarget,
        window_id: Option<WindowId>,
        focus_follows_window: bool,
        wrap_around: bool,
        fail_if_noop: bool,
        stdin: bool,
    },
    MoveWorkspaceToMonitor {
        workspace: Option<String>,
        target: MonitorTarget,
        wrap_around: bool,
    },
    ReloadConfig {
        no_gui: bool,
        dry_run: bool,
        warnings_as_errors: bool,
    },
    Resize {
        dimension: ResizeDimension,
        amount: ResizeAmount,
        window_id: Option<WindowId>,
    },
    RunCallback(CallbackName),
    Split {
        arg: SplitArg,
        window_id: Option<WindowId>,
    },
    Subscribe {
        all: bool,
        no_send_initial: bool,
        events: Vec<SubscribeEvent>,
    },
    SummonWorkspace {
        name: String,
        fail_if_noop: bool,
    },
    Swap {
        target: SwapTarget,
        window_id: Option<WindowId>,
        swap_focus: bool,
        wrap_around: bool,
    },
    /// `test` / `test-not`: `<lhs> = <rhs>` or `<lhs> ~= <rhs>` (regex). Sides may contain %{vars}.
    Test {
        negate: bool,
        lhs: String,
        regex: bool,
        rhs: String,
    },
    TriggerBinding {
        mode: String,
        binding: String,
    },
    Volume {
        action: windoz_types::VolumeAction,
        no_gui: bool,
    },
    Workspace {
        target: WorkspaceTarget,
        auto_back_and_forth: bool,
        fail_if_noop: bool,
        wrap_around: bool,
        stdin: bool,
    },
    WorkspaceBackAndForth,
    /// windoz-only (phase 6)
    LayoutPreset {
        arg: LayoutPresetArg,
        workspace: Option<String>,
    },
}

impl Command {
    /// Canonical command name as written on the command line (`move-node-to-workspace`, …).
    pub fn name(&self) -> &'static str {
        match self {
            Command::BalanceSizes { .. } => "balance-sizes",
            Command::Close { .. } => "close",
            Command::CloseAllWindowsButCurrent { .. } => "close-all-windows-but-current",
            Command::Config(_) => "config",
            Command::DebugWindows { .. } => "debug-windows",
            Command::Echo { .. } => "echo",
            Command::Enable { .. } => "enable",
            Command::Eval { .. } => "eval",
            Command::ExecAndForget { .. } => "exec-and-forget",
            Command::False => "false",
            Command::True => "true",
            Command::FlattenWorkspaceTree { .. } => "flatten-workspace-tree",
            Command::Focus { .. } => "focus",
            Command::FocusBackAndForth => "focus-back-and-forth",
            Command::FocusMonitor { .. } => "focus-monitor",
            Command::Fullscreen { .. } => "fullscreen",
            Command::JoinWith { .. } => "join-with",
            Command::Layout { .. } => "layout",
            Command::ListApps { .. } => "list-apps",
            Command::ListExecEnvVars => "list-exec-env-vars",
            Command::ListModes { .. } => "list-modes",
            Command::ListMonitors { .. } => "list-monitors",
            Command::ListWindows { .. } => "list-windows",
            Command::ListWorkspaces { .. } => "list-workspaces",
            Command::MacosNativeFullscreen { .. } => "macos-native-fullscreen",
            Command::MacosNativeMinimize { .. } => "macos-native-minimize",
            Command::Mode { .. } => "mode",
            Command::Move { .. } => "move",
            Command::MoveMouse { .. } => "move-mouse",
            Command::MoveNodeToMonitor { .. } => "move-node-to-monitor",
            Command::MoveNodeToWorkspace { .. } => "move-node-to-workspace",
            Command::MoveWorkspaceToMonitor { .. } => "move-workspace-to-monitor",
            Command::ReloadConfig { .. } => "reload-config",
            Command::Resize { .. } => "resize",
            Command::RunCallback(_) => "run-callback",
            Command::Split { .. } => "split",
            Command::Subscribe { .. } => "subscribe",
            Command::SummonWorkspace { .. } => "summon-workspace",
            Command::Swap { .. } => "swap",
            Command::Test { negate: false, .. } => "test",
            Command::Test { negate: true, .. } => "test-not",
            Command::TriggerBinding { .. } => "trigger-binding",
            Command::Volume { .. } => "volume",
            Command::Workspace { .. } => "workspace",
            Command::WorkspaceBackAndForth => "workspace-back-and-forth",
            Command::LayoutPreset { .. } => "layout-preset",
        }
    }
}
