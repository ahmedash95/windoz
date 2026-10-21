//! One workspace's window arrangement: the tiling tree + floating windows, the layout engine
//! and every tree-local operation (focus/move/swap/join/split/resize/balance/flatten/normalize).
//!
//! Pure Rust, no OS. Mirrors AeroSpace's tree semantics (see man pages for move, join-with,
//! split, layout, resize, focus, swap, flatten-workspace-tree, balance-sizes).
//!
//! Public API signatures are a CONTRACT (lead-owned). The tree agent implements bodies and may
//! ADD methods; changing/removing existing signatures needs coordination (windoz-core uses them).

//!
//! Tree semantics are ported from AeroSpace 0.21.3 (MIT, Copyright (c) 2023 Nikita Bobko,
//! https://github.com/nikitabobko/AeroSpace). Files that port logic closely say so.

mod arena;
mod layout;
mod ops;
mod persist;

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use windoz_types::{ContainerLayout, Direction, Orientation, Point, Rect, WindowId};

use crate::arena::{FloatingWindow, Node, NodeId, INDEX_LAST, WEIGHT_AUTO};
use crate::layout::LayoutCtx;

/// Gaps resolved for the monitor this workspace is on (core resolves per-monitor gap rules).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct LayoutGaps {
    pub inner_horizontal: f64,
    pub inner_vertical: f64,
    pub outer_left: f64,
    pub outer_right: f64,
    pub outer_top: f64,
    pub outer_bottom: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormalizeOpts {
    pub flatten_containers: bool,
    pub opposite_orientation_for_nested_containers: bool,
}

impl Default for NormalizeOpts {
    /// AeroSpace's default config: both normalizations enabled.
    fn default() -> Self {
        Self {
            flatten_containers: true,
            opposite_orientation_for_nested_containers: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MasterStackOpts {
    /// 0.0..1.0 share of the main window along the container orientation
    pub main_ratio: f64,
    /// When the container has a single window, keep it at `main_ratio` and leave the rest empty
    pub keep_main_size_when_alone: bool,
}

impl Default for MasterStackOpts {
    fn default() -> Self {
        Self {
            main_ratio: 0.6,
            keep_main_size_when_alone: true,
        }
    }
}

/// Which container a layout change targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerTarget {
    Root,
    /// The parent container of this tiling window
    ParentOf(WindowId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveOutcome {
    Moved,
    /// The window is already at the workspace edge in that direction. Core decides what to do
    /// based on --boundaries/--boundaries-action (stop, fail, move to next monitor, …).
    AtBoundary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeAxis {
    Width,
    Height,
    /// parent orientation axis
    Smart,
    SmartOpposite,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ResizeBy {
    Add(f64),
    Subtract(f64),
    /// absolute size in points
    Set(f64),
}

/// Where to drop a window (mouse drag, workspace memory restore).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertPosition {
    /// Append to the root container
    AppendToRoot,
    /// Insert into `target`'s parent right after `target` (AeroSpace default for new windows:
    /// next to the focused window)
    After(WindowId),
    Before(WindowId),
}

/// Serializable snapshot of the whole arrangement, used for workspace-memory persistence and
/// for snapshot tests. Must round-trip exactly through `to_snapshot`/`from_snapshot`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SnapshotNode {
    Window {
        id: WindowId,
        weight: f64,
    },
    Container {
        layout: ContainerLayout,
        orientation: Orientation,
        weight: f64,
        children: Vec<SnapshotNode>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TreeSnapshot {
    pub root: SnapshotNode,
    pub floating: Vec<(WindowId, Rect)>,
    pub fullscreen: Option<(WindowId, bool)>,
}

/// One workspace's arrangement. Arena-backed internally (implementation detail).
///
/// Model (AeroSpace's): a root tiling container (never removed, possibly empty), floating
/// windows with their frames, a most-recently-used child per container, and whether the
/// tiling tree or the floating windows were used last. Operations don't normalize on their
/// own; like AeroSpace, the caller runs `normalize` once per refresh, before `layout`.
#[derive(Debug, Clone)]
pub struct WorkspaceTree {
    nodes: Vec<Option<Node>>,
    free: Vec<NodeId>,
    root: NodeId,
    floating: Vec<FloatingWindow>,
    /// most recent last
    floating_mru: Vec<WindowId>,
    /// The workspace's MRU child is the floating "container" rather than the tiling root.
    floating_is_mru: bool,
    fullscreen: Option<(WindowId, bool)>,
    master_stack: MasterStackOpts,
    /// Last options passed to `normalize` (`changeOrientation` depends on them too).
    normalize_opts: NormalizeOpts,
    /// Context of the last `layout` call (AeroSpace keeps `lastAppliedLayout*Rect` per node);
    /// used by `neighbor` with floating windows and by `resize` for accordion padding.
    last_layout: LastLayout,
}

#[derive(Debug, Default)]
struct LastLayout(Mutex<Option<LayoutCtx>>);

impl LastLayout {
    fn get(&self) -> Option<LayoutCtx> {
        match self.0.lock() {
            Ok(g) => *g,
            Err(poisoned) => *poisoned.into_inner(),
        }
    }
    fn set(&self, ctx: LayoutCtx) {
        match self.0.lock() {
            Ok(mut g) => *g = Some(ctx),
            Err(poisoned) => *poisoned.into_inner() = Some(ctx),
        }
    }
}

impl Clone for LastLayout {
    fn clone(&self) -> Self {
        Self(Mutex::new(self.get()))
    }
}

impl WorkspaceTree {
    pub fn new(root_layout: ContainerLayout, root_orientation: Orientation) -> Self {
        let mut t = WorkspaceTree {
            nodes: Vec::new(),
            free: Vec::new(),
            root: 0,
            floating: Vec::new(),
            floating_mru: Vec::new(),
            floating_is_mru: false,
            fullscreen: None,
            master_stack: MasterStackOpts::default(),
            normalize_opts: NormalizeOpts::default(),
            last_layout: LastLayout::default(),
        };
        t.root = t.new_container(root_layout, root_orientation);
        t
    }

    // ----- queries -----

    /// Tiling windows in depth-first order (top-to-bottom, left-to-right).
    pub fn tiling_windows(&self) -> Vec<WindowId> {
        self.windows_below(self.root)
    }
    pub fn floating_windows(&self) -> Vec<WindowId> {
        self.floating.iter().map(|f| f.id).collect()
    }
    /// All windows: tiling DFS order, then floating.
    pub fn all_windows(&self) -> Vec<WindowId> {
        let mut all = self.tiling_windows();
        all.extend(self.floating_windows());
        all
    }
    pub fn contains(&self, w: WindowId) -> bool {
        self.contains_impl(w)
    }
    pub fn is_floating(&self, w: WindowId) -> bool {
        self.floating_index(w).is_some()
    }
    /// No windows at all (AeroSpace `isEffectivelyEmpty`). Empty containers don't count.
    pub fn is_empty(&self) -> bool {
        self.floating.is_empty() && self.window_nodes_below(self.root).is_empty()
    }
    pub fn root_layout(&self) -> (ContainerLayout, Orientation) {
        let c = self.root_data();
        (c.layout, c.orientation)
    }
    /// Layout of the container `target` refers to. `None` if the window is floating/absent.
    pub fn container_layout(
        &self,
        target: ContainerTarget,
    ) -> Option<(ContainerLayout, Orientation)> {
        let id = self.target_container(target)?;
        self.container(id).map(|c| (c.layout, c.orientation))
    }
    /// 0-based DFS index of a tiling window.
    pub fn dfs_index(&self, w: WindowId) -> Option<usize> {
        self.tiling_windows().iter().position(|&x| x == w)
    }
    /// The window that should get focus when this workspace is activated: most recently
    /// focused, falling back to the first window.
    ///
    /// Follows AeroSpace's MRU chain (`workspace.mostRecentWindowRecursive`): inserting or
    /// moving a window marks it as most recent, exactly like AeroSpace's `bind`. Trees built by
    /// `from_snapshot` start with the first window as the most recent one.
    pub fn most_recent_window(&self) -> Option<WindowId> {
        if self.floating_is_mru {
            if let Some(&w) = self.floating_mru.last() {
                return Some(w);
            }
        }
        // The MRU chain can end in an empty container until the next normalize.
        self.root_mru_window()
            .or_else(|| self.tiling_windows().first().copied())
            .or_else(|| self.floating_mru.last().copied())
    }
    pub fn fullscreen_window(&self) -> Option<WindowId> {
        self.fullscreen
            .map(|(w, _)| w)
            .filter(|&w| self.contains_impl(w))
    }
    /// `--no-outer-gaps` flag of the current fullscreen window.
    pub fn fullscreen_no_outer_gaps(&self) -> bool {
        self.fullscreen.is_some_and(|(_, nog)| nog)
    }
    /// Raw weight of a tiling window (its share along the parent's orientation).
    pub fn window_weight(&self, w: WindowId) -> Option<f64> {
        self.find_window(w).map(|n| self.node(n).weight)
    }
    pub fn master_stack_opts(&self) -> MasterStackOpts {
        self.master_stack
    }

    // ----- mutation: membership -----

    /// Add a tiling window at `pos`. A window that's already present is moved there.
    pub fn insert_tiling(&mut self, w: WindowId, pos: InsertPosition) {
        self.remove(w);
        let node = self.new_window_node(w);
        let anchor = match pos {
            InsertPosition::AppendToRoot => None,
            InsertPosition::After(t) | InsertPosition::Before(t) => self.find_window(t),
        };
        match (
            pos,
            anchor.and_then(|a| Some((self.parent(a)?, self.own_index(a)?))),
        ) {
            (InsertPosition::After(_), Some((p, i))) => {
                self.bind(node, p, WEIGHT_AUTO, Some(i + 1))
            }
            (InsertPosition::Before(_), Some((p, i))) => self.bind(node, p, WEIGHT_AUTO, Some(i)),
            _ => {
                let root = self.root;
                self.bind(node, root, WEIGHT_AUTO, INDEX_LAST)
            }
        }
        self.sync_fullscreen();
    }
    /// Where AeroSpace puts a new tiling window (MacWindow.swift
    /// unbindAndGetBindingDataForNewTilingWindow): right after the workspace's most recent
    /// window if that one is tiling, otherwise at the end of the root.
    pub fn default_insert_position(&self) -> InsertPosition {
        match self
            .workspace_mru_window_literal()
            .filter(|&w| self.find_window(w).is_some())
        {
            Some(w) => InsertPosition::After(w),
            None => InsertPosition::AppendToRoot,
        }
    }
    /// Add a floating window (or move an existing one to the floating layer) with `frame`.
    pub fn insert_floating(&mut self, w: WindowId, frame: Rect) {
        self.remove(w);
        self.floating.push(FloatingWindow { id: w, frame });
        self.mark_floating_mru(w);
    }
    /// Remove from wherever it is. Returns false if absent.
    pub fn remove(&mut self, w: WindowId) -> bool {
        let removed = if let Some(n) = self.find_window(w) {
            self.unbind(n);
            self.dealloc(n);
            true
        } else {
            self.remove_floating(w).is_some()
        };
        if removed && self.fullscreen.is_some_and(|(f, _)| f == w) {
            self.fullscreen = None;
        }
        removed
    }
    /// floating → tiling.
    ///
    /// AeroSpace semantics (`layout tiling`, MacWindow.swift unbindAndGetBindingDataForNewTilingWindow):
    /// inserted right after the workspace's most recent window when that one is tiling,
    /// otherwise appended to the root. So a focused floating window goes to the end of the root.
    pub fn make_tiling(&mut self, w: WindowId) {
        if self.remove_floating(w).is_none() {
            return;
        }
        let node = self.new_window_node(w);
        let anchor = self
            .workspace_mru_window_literal()
            .and_then(|m| self.find_window(m));
        match anchor.and_then(|a| Some((self.parent(a)?, self.own_index(a)?))) {
            Some((p, i)) => self.bind(node, p, WEIGHT_AUTO, Some(i + 1)),
            None => {
                let root = self.root;
                self.bind(node, root, WEIGHT_AUTO, INDEX_LAST)
            }
        }
        self.sync_fullscreen();
    }
    /// tiling → floating with the given frame. An already floating window just gets the frame.
    pub fn make_floating(&mut self, w: WindowId, frame: Rect) {
        if let Some(i) = self.floating_index(w) {
            self.floating[i].frame = frame;
            return;
        }
        let was_fullscreen = self.fullscreen.filter(|(f, _)| *f == w);
        self.insert_floating(w, frame);
        self.fullscreen = was_fullscreen.or(self.fullscreen);
        self.sync_fullscreen();
    }
    pub fn set_floating_frame(&mut self, w: WindowId, frame: Rect) {
        if let Some(i) = self.floating_index(w) {
            self.floating[i].frame = frame;
        }
    }
    /// Stored frame of a floating window.
    pub fn floating_frame(&self, w: WindowId) -> Option<Rect> {
        self.floating_index(w).map(|i| self.floating[i].frame)
    }
    /// Record focus: updates most-recently-used child chain (used by accordion and directional
    /// focus tie-breaks). Focusing another tiling window exits AeroSpace fullscreen.
    pub fn mark_focused(&mut self, w: WindowId) {
        self.mark_focused_impl(w);
        self.sync_fullscreen();
    }

    // ----- mutation: tree operations (AeroSpace semantics) -----

    /// Nearest window in direction (tree-based, descending into the MRU child). With
    /// `include_floating`, floating windows participate as children of the smallest tiling
    /// container containing their center (`focus` without --ignore-floating).
    ///
    /// Placing floating windows needs geometry: it uses the context of the last `layout` call
    /// (or `set_layout_context`). Without one, floating windows are ignored. Use
    /// `neighbor_with_floating` to pass the geometry explicitly.
    pub fn neighbor(
        &self,
        w: WindowId,
        dir: Direction,
        include_floating: bool,
    ) -> Option<WindowId> {
        if include_floating && !self.floating.is_empty() {
            if let Some(ctx) = self.last_layout.get() {
                return self.neighbor_floating_as_tiling(w, dir, &ctx);
            }
        }
        self.neighbor_plain(w, dir)
    }
    /// `neighbor` with floating windows seen as tiling, with explicit geometry.
    pub fn neighbor_with_floating(
        &self,
        w: WindowId,
        dir: Direction,
        workspace_rect: Rect,
        gaps: &LayoutGaps,
        accordion_padding: f64,
    ) -> Option<WindowId> {
        let ctx = LayoutCtx {
            rect: workspace_rect,
            gaps: *gaps,
            accordion_padding,
        };
        self.neighbor_floating_as_tiling(w, dir, &ctx)
    }
    /// The tiling window at the workspace edge `snapped_to` (AeroSpace
    /// `findLeafWindowRecursive(snappedTo:)`), descending into MRU children across the axis.
    /// `focus --boundaries-action wrap-around-the-workspace <dir>` and `swap --wrap-around <dir>`
    /// target `edge_window(dir.opposite())`.
    pub fn edge_window(&self, snapped_to: Direction) -> Option<WindowId> {
        let leaf = self.find_leaf_snapped(self.root, snapped_to)?;
        self.window_id(leaf)
    }
    /// dfs-next / dfs-prev, optionally wrapping.
    pub fn dfs_neighbor(&self, w: WindowId, next: bool, wrap: bool) -> Option<WindowId> {
        let windows = self.tiling_windows();
        let i = windows.iter().position(|&x| x == w)? as isize;
        let n = windows.len() as isize;
        let j = if next { i + 1 } else { i - 1 };
        let j = if (0..n).contains(&j) {
            j
        } else if wrap {
            (j + n) % n
        } else {
            return None;
        };
        windows.get(j as usize).copied()
    }
    /// `move` command, including implicit container creation (man page examples 1-4).
    ///
    /// At the workspace edge: with `create_implicit_container` the root is wrapped in a new
    /// container (returns `Moved`), otherwise nothing changes and `AtBoundary` is returned.
    /// A master-stack root is never wrapped (`AtBoundary`). Floating or unknown windows return
    /// `AtBoundary` without changes (AeroSpace: "moving floating windows isn't yet supported").
    pub fn move_window(
        &mut self,
        w: WindowId,
        dir: Direction,
        create_implicit_container: bool,
    ) -> MoveOutcome {
        let out = self.move_impl(w, dir, create_implicit_container);
        self.sync_fullscreen();
        out
    }
    /// Swap two windows' positions (both tiling, or tiling ↔ floating keeps each kind's slot).
    /// `a` ends up as the most recent window (AeroSpace `swapWindows(mruDominant:)`).
    pub fn swap(&mut self, a: WindowId, b: WindowId) {
        self.swap_impl(a, b);
        self.sync_fullscreen();
    }
    /// `join-with`. Returns false if there's no node in that direction.
    pub fn join_with(&mut self, w: WindowId, dir: Direction) -> bool {
        let out = self.join_with_impl(w, dir);
        self.sync_fullscreen();
        out
    }
    /// `split`. `orientation` already resolved from horizontal|vertical|opposite by caller.
    /// No-op when `flatten_enabled` (AeroSpace behavior). Returns whether anything changed.
    pub fn split(&mut self, w: WindowId, orientation: Orientation, flatten_enabled: bool) -> bool {
        let out = self.split_impl(w, orientation, flatten_enabled);
        self.sync_fullscreen();
        out
    }
    /// Change a container's layout and/or orientation. `None` keeps the current value.
    ///
    /// Orientation changes follow AeroSpace's `changeOrientation`: when the last `normalize`
    /// ran with `opposite_orientation_for_nested_containers` (the default), every ancestor is
    /// flipped too so orientations keep alternating.
    pub fn set_container_layout(
        &mut self,
        target: ContainerTarget,
        layout: Option<ContainerLayout>,
        orientation: Option<Orientation>,
    ) {
        let Some(id) = self.target_container(target) else {
            return;
        };
        if let (Some(l), Some(c)) = (layout, self.container_mut(id)) {
            c.layout = l;
        }
        if let Some(o) = orientation {
            self.change_orientation(id, o);
        }
    }
    /// Make `w` the first child (main) of its parent; used by master-stack presets. Keeps the
    /// window's weight and the MRU state.
    pub fn make_first_in_parent(&mut self, w: WindowId) {
        let Some(n) = self.find_window(w) else { return };
        let Some(p) = self.parent(n) else { return };
        if let Some(c) = self.container_mut(p) {
            if let Some(i) = c.children.iter().position(|&x| x == n) {
                c.children.remove(i);
                c.children.insert(0, n);
            }
        }
    }
    pub fn set_master_stack_opts(&mut self, opts: MasterStackOpts) {
        self.master_stack = opts;
    }
    /// `resize`. Needs the workspace rect + gaps to convert points ↔ weights.
    pub fn resize(
        &mut self,
        w: WindowId,
        axis: ResizeAxis,
        by: ResizeBy,
        workspace_rect: Rect,
        gaps: &LayoutGaps,
    ) {
        self.try_resize(w, axis, by, workspace_rect, gaps);
    }
    /// `resize`, reporting whether anything could be resized (AeroSpace fails when no tiles
    /// ancestor splits along the axis, when the parent has a single child, and for floating
    /// windows). Accordion and master-stack parents are skipped, like AeroSpace skips accordion.
    pub fn try_resize(
        &mut self,
        w: WindowId,
        axis: ResizeAxis,
        by: ResizeBy,
        workspace_rect: Rect,
        gaps: &LayoutGaps,
    ) -> bool {
        let ctx = self.ctx_for(workspace_rect, gaps);
        self.resize_impl(w, axis, by, &ctx)
    }
    /// Adjust weights so that `w` ends up with `frame` after a user mouse-resize.
    ///
    /// Port of AeroSpace's resizeWithMouse. Edge moves of 5 points or less are ignored. It is
    /// relative to the current tree, so call it on mouse-up (or on every event, re-laying out
    /// in between).
    pub fn resize_to_frame(
        &mut self,
        w: WindowId,
        frame: Rect,
        workspace_rect: Rect,
        gaps: &LayoutGaps,
    ) {
        let ctx = self.ctx_for(workspace_rect, gaps);
        self.resize_to_frame_impl(w, frame, &ctx);
    }
    pub fn balance(&mut self) {
        self.balance_node(self.root);
    }
    /// `flatten-workspace-tree`: every tiling window becomes a direct child of the root.
    pub fn flatten(&mut self) {
        self.flatten_impl();
        self.sync_fullscreen();
    }
    /// Remove empty containers, flatten single-child containers, alternate orientations
    /// (per `opts`). The root stays a container; a master-stack root is never replaced.
    /// Also remembers `opts` for later orientation changes.
    pub fn normalize(&mut self, opts: NormalizeOpts) {
        self.normalize_impl(opts);
        self.sync_fullscreen();
    }
    /// Remember normalization settings without normalizing (see `set_container_layout`).
    pub fn set_normalize_opts(&mut self, opts: NormalizeOpts) {
        self.normalize_opts = opts;
    }
    /// `fullscreen` command state (AeroSpace fullscreen, not macOS native).
    ///
    /// `Some(w)` also marks `w` as most recent (AeroSpace does). Fullscreen ends when another
    /// tiling window becomes the most recent one (focus, insert, move …), like AeroSpace.
    pub fn set_fullscreen(&mut self, w: Option<WindowId>, no_outer_gaps: bool) {
        match w {
            Some(w) if self.contains_impl(w) => {
                self.fullscreen = Some((w, no_outer_gaps));
                self.mark_focused_impl(w);
            }
            Some(_) => {}
            None => self.fullscreen = None,
        }
    }

    // ----- layout -----

    /// Compute frames for every window. `workspace_rect` = monitor visible frame (outer gaps
    /// not yet applied). Floating windows return their stored frame. A fullscreen window covers
    /// the rect (minus outer gaps unless no_outer_gaps) and other tiling windows keep their
    /// computed frames (core stacks the fullscreen one on top).
    ///
    /// Order: tiling windows in DFS order, then floating windows. Frames are whole points.
    pub fn layout(
        &self,
        workspace_rect: Rect,
        gaps: &LayoutGaps,
        accordion_padding: f64,
    ) -> Vec<(WindowId, Rect)> {
        let ctx = LayoutCtx {
            rect: workspace_rect,
            gaps: *gaps,
            accordion_padding,
        };
        self.last_layout.set(ctx);
        let pass = self.compute_layout(&ctx);
        let fullscreen_rect = |no_outer_gaps: bool| {
            if no_outer_gaps {
                layout::round_rect(workspace_rect)
            } else {
                pass.tiling_rect
            }
        };
        let mut out = Vec::new();
        let root_mru = self.root_mru_window();
        for n in self.window_nodes_below(self.root) {
            let Some(w) = self.window_id(n) else { continue };
            let frame = match self.fullscreen {
                Some((f, nog)) if f == w && root_mru == Some(w) => fullscreen_rect(nog),
                _ => pass.physical[n].unwrap_or(pass.tiling_rect),
            };
            out.push((w, frame));
        }
        for f in &self.floating {
            let frame = match self.fullscreen {
                Some((fw, nog)) if fw == f.id => fullscreen_rect(nog),
                _ => f.frame,
            };
            out.push((f.id, frame));
        }
        out
    }
    /// Tiling window whose computed frame contains `p` (mouse drop target).
    pub fn tiling_window_at(
        &self,
        p: Point,
        workspace_rect: Rect,
        gaps: &LayoutGaps,
        accordion_padding: f64,
    ) -> Option<WindowId> {
        let ctx = LayoutCtx {
            rect: workspace_rect,
            gaps: *gaps,
            accordion_padding,
        };
        let pass = self.compute_layout(&ctx);
        let n = self.find_window_node_at(p, &pass, false)?;
        self.window_id(n)
    }
    /// Record the geometry used by `neighbor(.., include_floating = true)` and `resize`
    /// (accordion padding). `layout` records it automatically.
    pub fn set_layout_context(
        &mut self,
        workspace_rect: Rect,
        gaps: &LayoutGaps,
        accordion_padding: f64,
    ) {
        self.last_layout.set(LayoutCtx {
            rect: workspace_rect,
            gaps: *gaps,
            accordion_padding,
        });
    }

    // ----- persistence -----

    pub fn to_snapshot(&self) -> TreeSnapshot {
        self.to_snapshot_impl()
    }
    /// Rebuild from snapshot, keeping only windows for which `keep` returns true (closed
    /// windows dropped, empty containers pruned).
    pub fn from_snapshot(s: &TreeSnapshot, keep: &dyn Fn(WindowId) -> bool) -> Self {
        Self::from_snapshot_impl(s, keep)
    }
    /// Debug tree dump in the man-page style (`h_tiles\n├── window 1 …`), used by tests and
    /// `debug-windows`. Floating windows follow in a `floating` section with their frames.
    pub fn dump(&self) -> String {
        self.dump_impl(None)
    }
    /// `dump` with `(focused)` after the focused window, like the man page examples.
    pub fn dump_with_focus(&self, focused: Option<WindowId>) -> String {
        self.dump_impl(focused)
    }
    /// Parse the `dump` format (e.g. a man page example). All weights are 1. Every container's
    /// most recent child is its first child, then the `(focused)` window (returned) is marked
    /// as most recent. `(fullscreen)` sets the fullscreen state.
    pub fn from_dump(s: &str) -> Result<(Self, Option<WindowId>), String> {
        Self::from_dump_impl(s)
    }

    // ----- private helpers -----

    fn contains_impl(&self, w: WindowId) -> bool {
        self.floating_index(w).is_some() || self.find_window(w).is_some()
    }

    fn mark_focused_impl(&mut self, w: WindowId) {
        if let Some(n) = self.find_window(w) {
            self.mark_mru(n);
        } else if self.floating_index(w).is_some() {
            self.mark_floating_mru(w);
        }
    }

    fn target_container(&self, target: ContainerTarget) -> Option<NodeId> {
        match target {
            ContainerTarget::Root => Some(self.root),
            ContainerTarget::ParentOf(w) => self.find_window(w).and_then(|n| self.parent(n)),
        }
    }

    fn ctx_for(&self, rect: Rect, gaps: &LayoutGaps) -> LayoutCtx {
        let accordion_padding = self
            .last_layout
            .get()
            .map(|c| c.accordion_padding)
            .unwrap_or(0.0);
        LayoutCtx {
            rect,
            gaps: *gaps,
            accordion_padding,
        }
    }
}

/// windoz-core keeps workspaces on its own thread and may share them; keep the tree Send + Sync.
#[allow(dead_code)]
fn _assert_send_sync() {
    fn check<T: Send + Sync>() {}
    check::<WorkspaceTree>();
}
