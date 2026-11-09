//! Plain data records of the window-manager model: monitors, apps, windows and workspaces.
//!
//! Behaviour lives in the other modules (`workspaces`, `focus`, `session`, …) as `impl State`
//! blocks; this module only holds the shapes and tiny helpers.

use std::cmp::Ordering;

use windoz_tree::{InsertPosition, WorkspaceTree};
use windoz_types::{MonitorInfo, Point, Rect, WindowId, WindowInfo};

/// Monitors are identified by the top-left corner of their frame, like AeroSpace does
/// (`monitor.rect.topLeftCorner`). Rounded to whole points so it can be a map key.
pub(crate) type PointKey = (i64, i64);

pub(crate) fn point_key(r: &Rect) -> PointKey {
    (r.x.round() as i64, r.y.round() as i64)
}

pub(crate) fn key_point(k: PointKey) -> Point {
    Point {
        x: k.0 as f64,
        y: k.1 as f64,
    }
}

/// A connected monitor. `id` is the 1-based `%{monitor-id}` (left-to-right order).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mon {
    pub info: MonitorInfo,
    pub id: u32,
}

impl Mon {
    pub fn key(&self) -> PointKey {
        point_key(&self.info.frame)
    }
    pub fn rect(&self) -> Rect {
        self.info.frame
    }
    pub fn visible_rect(&self) -> Rect {
        self.info.visible_frame
    }
}

/// Where a managed window currently lives. Only `Tree` windows are part of their workspace's
/// `WorkspaceTree`; the others are AeroSpace's "macOS unconventional" containers plus the
/// windoz-only ghost state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// Tiling or floating window in `workspace`'s tree.
    Tree,
    /// macOS minimized. Not on any workspace (AeroSpace keeps them in a global container).
    Minimized,
    /// Window of a macOS-hidden app (cmd-h). Stays attached to its workspace.
    HiddenApp,
    /// macOS native fullscreen. Stays attached to its workspace.
    NativeFullscreen,
    /// windoz-only: not drawn by macOS (inactive native tab, other Space). Keeps its workspace.
    Ghost,
    /// Popups, menus, tooltips: never managed.
    Popup,
}

/// Where a window that temporarily left the tree should be put back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Anchor {
    After(WindowId),
    Before(WindowId),
}

impl Anchor {
    pub fn to_insert(self) -> InsertPosition {
        match self {
            Anchor::After(w) => InsertPosition::After(w),
            Anchor::Before(w) => InsertPosition::Before(w),
        }
    }
    pub fn target(self) -> WindowId {
        match self {
            Anchor::After(w) | Anchor::Before(w) => w,
        }
    }
}

/// Where a window was when it was forgotten, to put it back if the same window shows up again.
#[derive(Debug, Clone)]
pub(crate) struct Slot {
    pub workspace: String,
    pub anchor: Option<Anchor>,
    /// Floating frame, for floating windows.
    pub floating: Option<Rect>,
}

#[derive(Debug, Clone)]
pub(crate) struct Win {
    /// Latest state reported by the platform (title, frame, flags).
    pub info: WindowInfo,
    /// Owning workspace. `None` for popups and minimized windows.
    pub workspace: Option<String>,
    pub place: Place,
    /// Whether the window was floating before it entered a special state.
    pub prev_floating: bool,
    /// Tree position to return to (ghost windows).
    pub anchor: Option<Anchor>,
    /// Floating frame the window had when it left the tree (restored when it comes back).
    pub saved_frame: Option<Rect>,
    /// Size the window had the last time it was floating (`layout floating` restores it).
    pub last_floating_size: Option<(f64, f64)>,
    /// Proportional top-left position inside the monitor rect, remembered when the window was
    /// moved into the hidden corner. `Some` == currently hidden in the corner.
    pub hidden_pos: Option<(f64, f64)>,
    /// Last frame we asked the platform to apply.
    pub last_applied: Option<Rect>,
    /// Desired frame that we already re-applied once after the app changed it on its own
    /// (prevents fighting forever with apps that clamp their size).
    pub reapplied: Option<Rect>,
    /// Workspace the window was last seen on (persistence of minimized windows).
    pub last_workspace: Option<String>,
}

impl Win {
    pub fn new(info: WindowInfo) -> Self {
        Win {
            info,
            workspace: None,
            place: Place::Popup,
            prev_floating: false,
            anchor: None,
            saved_frame: None,
            last_floating_size: None,
            hidden_pos: None,
            last_applied: None,
            reapplied: None,
            last_workspace: None,
        }
    }
    pub fn id(&self) -> WindowId {
        self.info.id
    }
    pub fn is_managed(&self) -> bool {
        self.place != Place::Popup
    }
}

/// A workspace: name + arrangement + the monitor it was last shown on.
#[derive(Debug, Clone)]
pub(crate) struct Ws {
    pub tree: WorkspaceTree,
    /// Monitor (top-left point) the workspace was last made visible on / assigned to. Only
    /// meaningful while the workspace is invisible (AeroSpace `assignedMonitorPoint`).
    pub assigned: Option<PointKey>,
}

/// Focus captured as plain data (AeroSpace `FrozenFocus`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FrozenFocus {
    pub window: Option<WindowId>,
    pub workspace: String,
    /// 1-based monitor id; only used to detect focused-monitor changes.
    pub monitor: u32,
}

/// Resolved focus: a window, or an empty workspace (AeroSpace `LiveFocus`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LiveFocus {
    pub window: Option<WindowId>,
    pub workspace: String,
}

/// AeroSpace's "logical segments" ordering for workspace names: digit runs compare as numbers,
/// numbers sort before text, shorter prefix first.
pub(crate) fn compare_workspace_names(a: &str, b: &str) -> Ordering {
    let sa = logical_segments(a);
    let sb = logical_segments(b);
    for (x, y) in sa.iter().zip(sb.iter()) {
        let o = x.cmp(y);
        if o != Ordering::Equal {
            return o;
        }
    }
    sa.len().cmp(&sb.len())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Number(u128),
    Text(String),
}

impl PartialOrd for Segment {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Segment {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Segment::Number(a), Segment::Number(b)) => a.cmp(b),
            (Segment::Text(a), Segment::Text(b)) => a.cmp(b),
            (Segment::Number(_), Segment::Text(_)) => Ordering::Less,
            (Segment::Text(_), Segment::Number(_)) => Ordering::Greater,
        }
    }
}

fn logical_segments(s: &str) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_digit = false;
    for c in s.chars() {
        let d = c.is_ascii_digit();
        if !cur.is_empty() && d != cur_digit {
            out.push(to_segment(&cur, cur_digit));
            cur.clear();
        }
        cur.push(c);
        cur_digit = d;
    }
    if !cur.is_empty() {
        out.push(to_segment(&cur, cur_digit));
    }
    out
}

fn to_segment(s: &str, digit: bool) -> Segment {
    if digit {
        if let Ok(n) = s.parse::<u128>() {
            return Segment::Number(n);
        }
    }
    Segment::Text(s.to_string())
}

/// Distance from a point to a rect (0 when inside).
pub(crate) fn distance_to_rect(p: Point, r: &Rect) -> f64 {
    let dx = if p.x < r.min_x() {
        r.min_x() - p.x
    } else if p.x > r.max_x() {
        p.x - r.max_x()
    } else {
        0.0
    };
    let dy = if p.y < r.min_y() {
        r.min_y() - p.y
    } else if p.y > r.max_y() {
        p.y - r.max_y()
    } else {
        0.0
    };
    (dx * dx + dy * dy).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_names_sort_logically() {
        let mut v = vec!["B", "10", "2", "A", "1", "a1", "a10", "a2"];
        v.sort_by(|a, b| compare_workspace_names(a, b));
        assert_eq!(v, vec!["1", "2", "10", "A", "B", "a1", "a2", "a10"]);
    }

    #[test]
    fn distance_inside_is_zero() {
        let r = Rect::new(0.0, 0.0, 100.0, 100.0);
        assert_eq!(distance_to_rect(Point { x: 50.0, y: 50.0 }, &r), 0.0);
        assert_eq!(distance_to_rect(Point { x: 103.0, y: 104.0 }, &r), 5.0);
    }
}
