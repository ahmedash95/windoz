//! Shared vocabulary between the pure core and the macOS platform layer.
//!
//! CONTRACT CRATE: owned by the lead. Agents may add items but must not change or remove
//! existing ones without coordinating, because every other crate depends on this one.
//!
//! Coordinates: global, top-left origin, points (not pixels), y grows downward. This is the
//! Accessibility API's coordinate space. `windoz-macos` converts NSScreen (bottom-left) frames
//! once, at the boundary.

#[macro_use]
mod macros;

use serde::{Deserialize, Serialize};

/// CGWindowID, obtained via `_AXUIElementGetWindow`. Same ids AeroSpace prints.
pub type WindowId = u32;
pub type Pid = i32;
/// 1-based, monitors sorted left-to-right by frame origin x (then y). Matches `%{monitor-id}`.
pub type MonitorId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
    pub fn min_x(&self) -> f64 {
        self.x
    }
    pub fn min_y(&self) -> f64 {
        self.y
    }
    pub fn max_x(&self) -> f64 {
        self.x + self.width
    }
    pub fn max_y(&self) -> f64 {
        self.y + self.height
    }
    pub fn center(&self) -> Point {
        Point {
            x: self.x + self.width / 2.0,
            y: self.y + self.height / 2.0,
        }
    }
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.max_x() && p.y >= self.y && p.y < self.max_y()
    }
    /// True when every edge is within `tolerance` points of `other`.
    pub fn approx_eq(&self, other: &Rect, tolerance: f64) -> bool {
        (self.x - other.x).abs() <= tolerance
            && (self.y - other.y).abs() <= tolerance
            && (self.width - other.width).abs() <= tolerance
            && (self.height - other.height).abs() <= tolerance
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Orientation {
    Horizontal,
    Vertical,
}

impl Orientation {
    pub fn opposite(self) -> Self {
        match self {
            Orientation::Horizontal => Orientation::Vertical,
            Orientation::Vertical => Orientation::Horizontal,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Direction {
    Left,
    Down,
    Up,
    Right,
}

impl Direction {
    pub fn orientation(self) -> Orientation {
        match self {
            Direction::Left | Direction::Right => Orientation::Horizontal,
            Direction::Up | Direction::Down => Orientation::Vertical,
        }
    }
    /// Right/Down move towards higher child indices.
    pub fn is_positive(self) -> bool {
        matches!(self, Direction::Right | Direction::Down)
    }
    pub fn opposite(self) -> Self {
        match self {
            Direction::Left => Direction::Right,
            Direction::Right => Direction::Left,
            Direction::Up => Direction::Down,
            Direction::Down => Direction::Up,
        }
    }
}

/// Tiling container layout kinds. `MasterStack` is windoz-only (phase 6, replaces the
/// `custom` 60/40 script layout).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ContainerLayout {
    Tiles,
    Accordion,
    MasterStack,
}

/// Monitor as reported by the platform.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    /// Stable-ish platform id (CGDirectDisplayID). Not the 1-based `%{monitor-id}`; core
    /// computes that by sorting.
    pub display_id: u32,
    /// `NSScreen.localizedName`
    pub name: String,
    /// 1-based index in `NSScreen.screens` (`%{monitor-appkit-nsscreen-screens-id}`)
    pub appkit_screen_index: u32,
    /// Full frame, top-left global coordinates
    pub frame: Rect,
    /// Frame minus menu bar and Dock, top-left global coordinates
    pub visible_frame: Rect,
    /// `NSScreen.screens[0]`, the one with the menu bar per System Settings "main display"
    pub is_main: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppInfo {
    pub pid: Pid,
    pub bundle_id: Option<String>,
    pub name: String,
    pub exec_path: Option<String>,
    pub bundle_path: Option<String>,
    /// macOS "Hide application" (cmd-h) state
    pub is_hidden: bool,
}

/// Platform classification of a window, computed in `windoz-macos` from AX role/subrole/buttons
/// and app-specific quirks (ported from AeroSpace).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindowKind {
    /// Normal window that should tile by default
    Tileable,
    /// Dialog / sheet-like / floating panel: managed, but starts floating
    Dialog,
    /// Popups, tooltips, menus, splash screens: never managed
    Popup,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: WindowId,
    pub pid: Pid,
    pub title: String,
    pub kind: WindowKind,
    pub frame: Rect,
    pub is_minimized: bool,
    pub is_native_fullscreen: bool,
    /// From CGWindowList kCGWindowIsOnscreen (layer 0). False for inactive native tabs,
    /// windows on another macOS Space, minimized windows.
    pub is_on_screen: bool,
}

bitflags_lite! {
    /// Hotkey modifiers
    pub struct Modifiers: u8 {
        const CMD = 1;
        const ALT = 2;
        const CTRL = 4;
        const SHIFT = 8;
    }
}

/// A global hotkey: macOS virtual key code (kVK_*) + modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Hotkey {
    pub key_code: u16,
    pub modifiers: Modifiers,
}

/// Opaque id the core assigns to a registered hotkey; echoed back in `PlatformEvent::Hotkey`.
pub type HotkeyId = u32;

/// Everything the platform layer reports to the core. Sent over a channel to the core thread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PlatformEvent {
    /// Full initial snapshot at startup (after Accessibility permission is granted) and after
    /// wake / `Resync`. Core reconciles its model against it.
    Snapshot {
        monitors: Vec<MonitorInfo>,
        apps: Vec<AppInfo>,
        windows: Vec<WindowInfo>,
        focused_window: Option<WindowId>,
        focused_app: Option<Pid>,
    },
    AppLaunched(AppInfo),
    AppTerminated {
        pid: Pid,
    },
    AppActivated {
        pid: Pid,
    },
    AppHidden {
        pid: Pid,
    },
    AppShown {
        pid: Pid,
    },
    WindowCreated(WindowInfo),
    WindowDestroyed {
        id: WindowId,
    },
    /// Focused (key) window changed for reasons outside the core (user clicked, app opened a
    /// window, cmd-tab, …). `None` = an app without windows is focused.
    FocusChanged {
        window: Option<WindowId>,
        pid: Option<Pid>,
    },
    /// A window moved/resized. `mouse_down` = left mouse button held (user drag).
    WindowFrameChanged {
        id: WindowId,
        frame: Rect,
        mouse_down: bool,
    },
    WindowMinimized {
        id: WindowId,
    },
    WindowDeminimized {
        id: WindowId,
    },
    WindowNativeFullscreenChanged {
        id: WindowId,
        fullscreen: bool,
    },
    WindowTitleChanged {
        id: WindowId,
        title: String,
    },
    /// Updated on-screen state for windows (sent after debounce when it changes).
    OnScreenChanged {
        on_screen: Vec<WindowId>,
    },
    MonitorsChanged(Vec<MonitorInfo>),
    /// Left mouse button released, with cursor position. Ends a drag.
    MouseUp {
        position: Point,
    },
    /// Mouse moved (only sent while focus-follows-mouse is enabled, throttled).
    MouseMoved {
        position: Point,
    },
    Hotkey {
        id: HotkeyId,
    },
    SystemWillSleep,
    SystemDidWake,
    /// macOS Accessibility returns the app itself where windows belong, for most apps, so no
    /// window can be managed. Sent once after a snapshot finds it. A reboot fixes it; locking
    /// and unlocking the screen might (the platform checks again on unlock).
    AccessibilityBroken {
        /// Names of the affected apps.
        apps: Vec<String>,
    },
    /// A snapshot after `AccessibilityBroken` found Accessibility working again.
    AccessibilityRecovered,
}

/// Everything the core asks the platform to do. Executed in order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Effect {
    SetFrame {
        id: WindowId,
        frame: Rect,
    },
    /// Focus window: activate its app and make it key/main, raise it.
    FocusWindow {
        id: WindowId,
    },
    /// Activate an app with no window to focus (empty workspace keeps focus somewhere sane).
    FocusApp {
        pid: Pid,
    },
    RaiseWindow {
        id: WindowId,
    },
    CloseWindow {
        id: WindowId,
    },
    QuitApp {
        pid: Pid,
    },
    MinimizeWindow {
        id: WindowId,
    },
    SetNativeFullscreen {
        id: WindowId,
        fullscreen: bool,
    },
    UnhideApp {
        pid: Pid,
    },
    WarpMouse {
        position: Point,
    },
    /// Replace the full set of registered global hotkeys.
    RegisterHotkeys(Vec<(HotkeyId, Hotkey)>),
    /// Start/stop delivering `MouseMoved` events.
    SetMouseMoveTracking(bool),
    /// Spawn a detached process. `argv[0]` is resolved via PATH from `env`.
    Exec {
        argv: Vec<String>,
        env: Vec<(String, String)>,
    },
    /// `volume` command
    Volume(VolumeAction),
    SetStartAtLogin(bool),
    /// Request a fresh `PlatformEvent::Snapshot`.
    Resync,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum VolumeAction {
    Up,
    Down,
    MuteToggle,
    MuteOn,
    MuteOff,
    Set(u8),
}

/// Synchronous queries the core may make while executing a command.
pub trait PlatformQuery {
    fn mouse_position(&self) -> Point;
    /// 0..=100, and muted flag. Used by `volume` to compute the new level.
    fn volume(&self) -> (u8, bool);
}
