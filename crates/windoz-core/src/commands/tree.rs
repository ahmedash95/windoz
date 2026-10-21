//! Tree and window-state commands: `move`, `swap`, `join-with`, `split`, `layout`, `resize`,
//! `balance-sizes`, `flatten-workspace-tree`, `fullscreen`, `close`,
//! `close-all-windows-but-current`, `macos-native-fullscreen`, `macos-native-minimize`.
//!
//! Ported from AeroSpace (MIT), Sources/AppBundle/command/impl/*.swift.

use windoz_command::{
    Boundaries, DfsDirection, LayoutArg, MonitorTarget, MoveBoundariesAction, OnOffToggle,
    ResizeAmount, ResizeDimension, SplitArg, SwapTarget,
};
use windoz_tree::{ContainerTarget, MoveOutcome, ResizeAxis, ResizeBy};
use windoz_types::{ContainerLayout, Direction, Effect, Orientation, Rect, WindowId};

use super::{from_bool, Env, Io, FAIL, NO_WINDOW_IS_FOCUSED, SUCC};
use crate::model::Place;
use crate::state::State;

const MOVE_UNCONVENTIONAL: &str = "moving macOS fullscreen, minimized windows and windows of hidden apps isn't yet supported. This behavior is subject to change";

pub(crate) fn layout_arg_name(a: LayoutArg) -> &'static str {
    match a {
        LayoutArg::HTiles => "h_tiles",
        LayoutArg::VTiles => "v_tiles",
        LayoutArg::HAccordion => "h_accordion",
        LayoutArg::VAccordion => "v_accordion",
        LayoutArg::Tiles => "tiles",
        LayoutArg::Accordion => "accordion",
        LayoutArg::Horizontal => "horizontal",
        LayoutArg::Vertical => "vertical",
        LayoutArg::Tiling => "tiling",
        LayoutArg::Floating => "floating",
        LayoutArg::MasterStack => "master_stack",
    }
}

/// Layout node a `layout` command acts on.
#[derive(Debug, Clone, Copy)]
enum LayoutNode {
    Tiling(ContainerTarget, ContainerLayout, Orientation),
    Floating,
}

fn matches_layout(node: LayoutNode, d: LayoutArg) -> bool {
    match node {
        LayoutNode::Floating => d == LayoutArg::Floating,
        LayoutNode::Tiling(_, l, o) => match d {
            LayoutArg::Accordion => l == ContainerLayout::Accordion,
            LayoutArg::Tiles => l == ContainerLayout::Tiles,
            LayoutArg::Horizontal => o == Orientation::Horizontal,
            LayoutArg::Vertical => o == Orientation::Vertical,
            LayoutArg::HAccordion => {
                l == ContainerLayout::Accordion && o == Orientation::Horizontal
            }
            LayoutArg::VAccordion => l == ContainerLayout::Accordion && o == Orientation::Vertical,
            LayoutArg::HTiles => l == ContainerLayout::Tiles && o == Orientation::Horizontal,
            LayoutArg::VTiles => l == ContainerLayout::Tiles && o == Orientation::Vertical,
            LayoutArg::MasterStack => l == ContainerLayout::MasterStack,
            LayoutArg::Tiling => true,
            LayoutArg::Floating => false,
        },
    }
}

impl State {
    /// Workspace of a tree window, or an error message for the command.
    fn tree_window_ws(&self, w: WindowId) -> Result<String, &'static str> {
        let Some(win) = self.windows.get(&w) else {
            return Err(NO_WINDOW_IS_FOCUSED);
        };
        match win.place {
            Place::Tree => win.workspace.clone().ok_or(NO_WINDOW_IS_FOCUSED),
            Place::Popup => Err(NO_WINDOW_IS_FOCUSED),
            _ => Err(MOVE_UNCONVENTIONAL),
        }
    }

    fn ws_geometry(&self, ws: &str) -> (Rect, windoz_tree::LayoutGaps) {
        let m = self.workspace_monitor(ws);
        (self.workspace_rect(m), self.gaps_for_monitor(m))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cmd_move(
        &mut self,
        dir: Direction,
        window_id: Option<WindowId>,
        boundaries: Boundaries,
        action: MoveBoundariesAction,
        fail_if_fullscreen: bool,
        fail_if_native_fullscreen: bool,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(window_id, None, env, io) else {
            return FAIL;
        };
        let Some(w) = focus.window else {
            return io.fail(NO_WINDOW_IS_FOCUSED);
        };
        if fail_if_fullscreen && self.is_window_fullscreen(w) {
            return FAIL;
        }
        if fail_if_native_fullscreen && self.is_window_native_fullscreen(w) {
            return FAIL;
        }
        let ws = match self.tree_window_ws(w) {
            Ok(ws) => ws,
            Err(e) => return io.fail(e),
        };
        if self
            .workspaces
            .get(&ws)
            .map(|x| x.tree.is_floating(w))
            .unwrap_or(false)
        {
            return io.fail("moving floating windows isn't yet supported");
        }
        let create = action == MoveBoundariesAction::CreateImplicitContainer;
        match boundaries {
            Boundaries::Workspace => {
                let out = match self.workspaces.get_mut(&ws) {
                    Some(x) => x.tree.move_window(w, dir, create),
                    None => return io.fail(NO_WINDOW_IS_FOCUSED),
                };
                match (out, action) {
                    (MoveOutcome::Moved, _) => SUCC,
                    (MoveOutcome::AtBoundary, MoveBoundariesAction::Fail) => FAIL,
                    (MoveOutcome::AtBoundary, _) => SUCC,
                }
            }
            Boundaries::AllMonitorsOuterFrame => {
                let out = match self.workspaces.get_mut(&ws) {
                    Some(x) => x.tree.move_window(w, dir, false),
                    None => return io.fail(NO_WINDOW_IS_FOCUSED),
                };
                if out == MoveOutcome::Moved {
                    return SUCC;
                }
                let current = self.workspace_monitor(&ws);
                let (list, idx) = self.find_relative_monitor(current, dir);
                if idx >= 0 && (idx as usize) < list.len() {
                    let follows = self.focused_window() == Some(w);
                    return self.cmd_move_node_to_monitor(
                        &MonitorTarget::Direction(dir),
                        Some(w),
                        follows,
                        false,
                        false,
                        env,
                        io,
                    );
                }
                match action {
                    MoveBoundariesAction::Stop => SUCC,
                    MoveBoundariesAction::Fail => FAIL,
                    MoveBoundariesAction::CreateImplicitContainer => {
                        if let Some(x) = self.workspaces.get_mut(&ws) {
                            x.tree.move_window(w, dir, true);
                        }
                        SUCC
                    }
                }
            }
        }
    }

    pub(crate) fn cmd_swap(
        &mut self,
        target: &SwapTarget,
        window_id: Option<WindowId>,
        swap_focus: bool,
        wrap: bool,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(window_id, None, env, io) else {
            return FAIL;
        };
        let Some(w) = focus.window else {
            return io.fail(NO_WINDOW_IS_FOCUSED);
        };
        let ws = focus.workspace.clone();
        let Some(tree) = self.workspaces.get(&ws).map(|x| &x.tree) else {
            return FAIL;
        };
        if !tree.contains(w) {
            return FAIL;
        }
        let other = match target {
            SwapTarget::Direction(dir) => match tree.neighbor(w, *dir, false) {
                Some(n) => Some(n),
                None if wrap => tree.edge_window(dir.opposite()),
                None => return FAIL,
            },
            SwapTarget::Dfs(d) => {
                let windows = tree.tiling_windows();
                let Some(cur) = windows.iter().position(|x| *x == w) else {
                    return FAIL;
                };
                let n = windows.len() as isize;
                let mut t = cur as isize + if *d == DfsDirection::DfsNext { 1 } else { -1 };
                if t < 0 || t >= n {
                    if !wrap {
                        return FAIL;
                    }
                    t = t.rem_euclid(n);
                }
                Some(windows[t as usize])
            }
        };
        let Some(other) = other else { return FAIL };
        if other != w {
            if let Some(x) = self.workspaces.get_mut(&ws) {
                x.tree.swap(w, other);
            }
        }
        if swap_focus {
            return from_bool(self.focus_window(other));
        }
        SUCC
    }

    pub(crate) fn cmd_join_with(
        &mut self,
        dir: Direction,
        window_id: Option<WindowId>,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(window_id, None, env, io) else {
            return FAIL;
        };
        let Some(w) = focus.window else {
            return io.fail(NO_WINDOW_IS_FOCUSED);
        };
        let ws = match self.tree_window_ws(w) {
            Ok(ws) => ws,
            Err(e) => return io.fail(e),
        };
        let ok = self
            .workspaces
            .get_mut(&ws)
            .map(|x| x.tree.join_with(w, dir))
            .unwrap_or(false);
        if !ok {
            return io.fail("No windows in the specified direction");
        }
        self.forget_preset(&ws);
        SUCC
    }

    pub(crate) fn cmd_split(
        &mut self,
        arg: SplitArg,
        window_id: Option<WindowId>,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        if self.config.enable_normalization_flatten_containers {
            return io.fail("'split' has no effect when 'enable-normalization-flatten-containers' normalization enabled. My recommendation: keep the normalizations enabled, and prefer 'join-with' over 'split'.");
        }
        let Some(focus) = self.resolve_target(window_id, None, env, io) else {
            return FAIL;
        };
        let Some(w) = focus.window else {
            return io.fail(NO_WINDOW_IS_FOCUSED);
        };
        let ws = match self.tree_window_ws(w) {
            Ok(ws) => ws,
            Err(_) => {
                return io.fail("Can't split macos fullscreen, minimized windows and windows of hidden apps. This behavior may change in the future")
            }
        };
        let Some(tree) = self.workspaces.get(&ws).map(|x| &x.tree) else {
            return FAIL;
        };
        if tree.is_floating(w) {
            return io.fail("Can't split floating windows");
        }
        let parent_orientation = tree
            .container_layout(ContainerTarget::ParentOf(w))
            .map(|(_, o)| o);
        let orientation = match arg {
            SplitArg::Horizontal => Orientation::Horizontal,
            SplitArg::Vertical => Orientation::Vertical,
            SplitArg::Opposite => parent_orientation
                .unwrap_or(Orientation::Horizontal)
                .opposite(),
        };
        if let Some(x) = self.workspaces.get_mut(&ws) {
            x.tree.split(w, orientation, false);
        }
        self.forget_preset(&ws);
        SUCC
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cmd_layout(
        &mut self,
        targets: &[LayoutArg],
        window_id: Option<WindowId>,
        workspace: Option<&str>,
        root: bool,
        fail_if_noop: bool,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(window_id, workspace, env, io) else {
            return FAIL;
        };
        let ws = focus.workspace.clone();
        self.ensure_ws(&ws);
        let window = if root { None } else { focus.window };
        let node = match window {
            Some(w) => {
                let place = self
                    .windows
                    .get(&w)
                    .map(|x| x.place)
                    .unwrap_or(Place::Popup);
                match place {
                    Place::Tree => {
                        let tree = &self.workspaces[&ws].tree;
                        if tree.is_floating(w) {
                            LayoutNode::Floating
                        } else {
                            match tree.container_layout(ContainerTarget::ParentOf(w)) {
                                Some((l, o)) => LayoutNode::Tiling(ContainerTarget::ParentOf(w), l, o),
                                None => {
                                    let (l, o) = tree.root_layout();
                                    LayoutNode::Tiling(ContainerTarget::Root, l, o)
                                }
                            }
                        }
                    }
                    Place::Popup => return io.fail(NO_WINDOW_IS_FOCUSED),
                    _ => {
                        return io.fail("Can't change layout for macOS minimized, fullscreen windows or windows or hidden apps. This behavior is subject to change")
                    }
                }
            }
            None => {
                let (l, o) = self.workspaces[&ws].tree.root_layout();
                LayoutNode::Tiling(ContainerTarget::Root, l, o)
            }
        };
        let Some(first) = targets.first().copied() else {
            return io.fail("No layout specified");
        };
        let desc = targets
            .iter()
            .copied()
            .find(|d| !matches_layout(node, *d))
            .unwrap_or(first);
        if matches_layout(node, desc) {
            if fail_if_noop {
                return FAIL;
            }
            return io.succ_msg(format!(
                "Already in the requested {} mode. Tip: use --fail-if-noop to exit with non-zero exit code",
                layout_arg_name(desc)
            ));
        }
        let (layout, orientation): (Option<ContainerLayout>, Option<Orientation>) = match desc {
            LayoutArg::HAccordion => (
                Some(ContainerLayout::Accordion),
                Some(Orientation::Horizontal),
            ),
            LayoutArg::VAccordion => (
                Some(ContainerLayout::Accordion),
                Some(Orientation::Vertical),
            ),
            LayoutArg::HTiles => (Some(ContainerLayout::Tiles), Some(Orientation::Horizontal)),
            LayoutArg::VTiles => (Some(ContainerLayout::Tiles), Some(Orientation::Vertical)),
            LayoutArg::Accordion => (Some(ContainerLayout::Accordion), None),
            LayoutArg::Tiles => (Some(ContainerLayout::Tiles), None),
            LayoutArg::Horizontal => (None, Some(Orientation::Horizontal)),
            LayoutArg::Vertical => (None, Some(Orientation::Vertical)),
            LayoutArg::MasterStack => (
                Some(ContainerLayout::MasterStack),
                Some(Orientation::Horizontal),
            ),
            LayoutArg::Tiling => {
                let Some(w) = focus.window else {
                    return io.fail(NO_WINDOW_IS_FOCUSED);
                };
                if let LayoutNode::Floating = node {
                    let frame = self.workspaces[&ws]
                        .tree
                        .floating_frame(w)
                        .or_else(|| self.window_rect(w));
                    if let (Some(f), Some(win)) = (frame, self.windows.get_mut(&w)) {
                        win.last_floating_size = Some((f.width, f.height));
                    }
                    if let Some(x) = self.workspaces.get_mut(&ws) {
                        x.tree.make_tiling(w);
                    }
                }
                return SUCC;
            }
            LayoutArg::Floating => {
                let Some(w) = focus.window else {
                    return io.fail(NO_WINDOW_IS_FOCUSED);
                };
                self.make_window_floating(w, &ws);
                return SUCC;
            }
        };
        match node {
            LayoutNode::Floating => io.fail("The window is non-tiling"),
            LayoutNode::Tiling(target, _, _) => {
                if let Some(x) = self.workspaces.get_mut(&ws) {
                    x.tree.set_container_layout(target, layout, orientation);
                }
                self.forget_preset(&ws);
                SUCC
            }
        }
    }

    /// Tiling → floating, restoring the last floating size (AeroSpace `bindAsFloatingWindow`).
    pub(crate) fn make_window_floating(&mut self, w: WindowId, ws: &str) {
        let Some(win) = self.windows.get(&w) else {
            return;
        };
        let mut frame = win.last_applied.unwrap_or(win.info.frame);
        if let Some((width, height)) = win.last_floating_size {
            frame.width = width;
            frame.height = height;
        }
        if let Some(x) = self.workspaces.get_mut(ws) {
            if x.tree.contains(w) {
                x.tree.make_floating(w, frame);
            }
        }
    }

    pub(crate) fn cmd_resize(
        &mut self,
        dimension: ResizeDimension,
        amount: ResizeAmount,
        window_id: Option<WindowId>,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        const FLOATING_MSG: &str =
            "resize command doesn't support floating windows yet https://github.com/nikitabobko/AeroSpace/issues/9";
        let Some(focus) = self.resolve_target(window_id, None, env, io) else {
            return FAIL;
        };
        let Some(w) = focus.window else {
            return io.fail(FLOATING_MSG);
        };
        let Ok(ws) = self.tree_window_ws(w) else {
            return io.fail(FLOATING_MSG);
        };
        if self
            .workspaces
            .get(&ws)
            .map(|x| x.tree.is_floating(w))
            .unwrap_or(true)
        {
            return io.fail(FLOATING_MSG);
        }
        let axis = match dimension {
            ResizeDimension::Smart => ResizeAxis::Smart,
            ResizeDimension::SmartOpposite => ResizeAxis::SmartOpposite,
            ResizeDimension::Width => ResizeAxis::Width,
            ResizeDimension::Height => ResizeAxis::Height,
        };
        let by = match amount {
            ResizeAmount::Add(n) => ResizeBy::Add(n),
            ResizeAmount::Subtract(n) => ResizeBy::Subtract(n),
            ResizeAmount::Set(n) => ResizeBy::Set(n),
        };
        let (rect, gaps) = self.ws_geometry(&ws);
        let ok = self
            .workspaces
            .get_mut(&ws)
            .map(|x| x.tree.try_resize(w, axis, by, rect, &gaps))
            .unwrap_or(false);
        from_bool(ok)
    }

    pub(crate) fn cmd_balance_sizes(
        &mut self,
        workspace: Option<&str>,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(None, workspace, env, io) else {
            return FAIL;
        };
        if let Some(x) = self.workspaces.get_mut(&focus.workspace) {
            x.tree.balance();
        }
        SUCC
    }

    pub(crate) fn cmd_flatten(&mut self, workspace: Option<&str>, env: &Env, io: &mut Io) -> i32 {
        let Some(focus) = self.resolve_target(None, workspace, env, io) else {
            return FAIL;
        };
        if let Some(x) = self.workspaces.get_mut(&focus.workspace) {
            x.tree.flatten();
        }
        self.forget_preset(&focus.workspace);
        SUCC
    }

    pub(crate) fn cmd_fullscreen(
        &mut self,
        mode: OnOffToggle,
        window_id: Option<WindowId>,
        no_outer_gaps: bool,
        fail_if_noop: bool,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(window_id, None, env, io) else {
            return FAIL;
        };
        let Some(w) = focus.window else {
            return io.fail(NO_WINDOW_IS_FOCUSED);
        };
        let Ok(ws) = self.tree_window_ws(w) else {
            return io.fail(NO_WINDOW_IS_FOCUSED);
        };
        let current = self.is_window_fullscreen(w);
        let new = match mode {
            OnOffToggle::On => true,
            OnOffToggle::Off => false,
            OnOffToggle::Toggle => !current,
        };
        if new == current {
            if fail_if_noop {
                return FAIL;
            }
            return io.succ_msg(if new {
                "Already fullscreen. Tip: use --fail-if-noop to exit with non-zero code"
            } else {
                "Already not fullscreen. Tip: use --fail-if-noop to exit with non-zero code"
            });
        }
        if let Some(x) = self.workspaces.get_mut(&ws) {
            if new {
                x.tree.set_fullscreen(Some(w), no_outer_gaps);
            } else {
                x.tree.set_fullscreen(None, no_outer_gaps);
                x.tree.mark_focused(w);
            }
        }
        if new {
            self.pending_raise.push(w);
        }
        SUCC
    }

    /// Close (or quit the app of) one window. AeroSpace `CloseCommand`. The window stays in the
    /// model until the platform reports `WindowDestroyed` / `AppTerminated`: apps may refuse to
    /// close (unsaved-changes sheets) and must not end up unmanaged.
    fn close_window(&mut self, w: WindowId, quit_if_last: bool, io: &mut Io) -> i32 {
        let Some(win) = self.windows.get(&w) else {
            return io.fail(format!("Can't find window with ID {w}"));
        };
        let pid = win.info.pid;
        let app_windows = self
            .windows
            .values()
            .filter(|x| x.info.pid == pid && x.is_managed())
            .count();
        if quit_if_last && app_windows == 1 {
            self.effect(Effect::QuitApp { pid });
        } else {
            self.effect(Effect::CloseWindow { id: w });
        }
        SUCC
    }

    pub(crate) fn cmd_close(
        &mut self,
        quit_if_last: bool,
        window_id: Option<WindowId>,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(window_id, None, env, io) else {
            return FAIL;
        };
        let Some(w) = focus.window else {
            return io.fail("Empty workspace");
        };
        self.close_window(w, quit_if_last, io)
    }

    pub(crate) fn cmd_close_all_but_current(
        &mut self,
        quit_if_last: bool,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(None, None, env, io) else {
            return FAIL;
        };
        let Some(focused) = focus.window else {
            return io.fail("Empty workspace");
        };
        let Some(ws) = self.windows.get(&focused).and_then(|w| w.workspace.clone()) else {
            return io.fail(format!(
                "Focused window '{focused}' doesn't belong to workspace"
            ));
        };
        let mut ids: Vec<WindowId> = self
            .workspaces
            .get(&ws)
            .map(|x| x.tree.all_windows())
            .unwrap_or_default();
        ids.extend(self.special_windows_of(&ws));
        let mut result = SUCC;
        for id in ids {
            if id == focused {
                continue;
            }
            let r = self.close_window(id, quit_if_last, io);
            if result == SUCC {
                result = r;
            }
        }
        result
    }

    pub(crate) fn cmd_macos_native_fullscreen(
        &mut self,
        mode: OnOffToggle,
        window_id: Option<WindowId>,
        fail_if_noop: bool,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(window_id, None, env, io) else {
            return FAIL;
        };
        let Some(w) = focus.window else {
            return io.fail(NO_WINDOW_IS_FOCUSED);
        };
        let prev = self.is_window_native_fullscreen(w);
        let new = match mode {
            OnOffToggle::On => true,
            OnOffToggle::Off => false,
            OnOffToggle::Toggle => !prev,
        };
        if new == prev {
            if fail_if_noop {
                return FAIL;
            }
            return io.succ_msg(format!(
                "{}Tip: use --fail-if-noop to exit with non-zero exit code",
                if new {
                    "Already fullscreen. "
                } else {
                    "Already not fullscreen. "
                }
            ));
        }
        self.effect(Effect::SetNativeFullscreen {
            id: w,
            fullscreen: new,
        });
        if self.window_visual_workspace(w).is_none() {
            return io.fail(format!(
                "Window {w} is not part of tree (minimized or hidden)"
            ));
        }
        if let Some(win) = self.windows.get_mut(&w) {
            win.info.is_native_fullscreen = new;
        }
        if new {
            self.enter_special(w, Place::NativeFullscreen);
        } else {
            self.exit_special(w);
        }
        SUCC
    }

    pub(crate) fn cmd_macos_native_minimize(
        &mut self,
        window_id: Option<WindowId>,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(window_id, None, env, io) else {
            return FAIL;
        };
        let Some(w) = focus.window else {
            return io.fail(NO_WINDOW_IS_FOCUSED);
        };
        self.effect(Effect::MinimizeWindow { id: w });
        if let Some(win) = self.windows.get_mut(&w) {
            win.info.is_minimized = true;
        }
        self.enter_special(w, Place::Minimized);
        SUCC
    }
}
