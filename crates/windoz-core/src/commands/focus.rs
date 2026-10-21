//! `focus`, `focus-back-and-forth`, `move-mouse`.
//!
//! Ported from AeroSpace (MIT), Sources/AppBundle/command/impl/{FocusCommand,
//! FocusBackAndForthCommand, MoveMouseCommand}.swift.

use windoz_command::{Boundaries, DfsDirection, FocusBoundariesAction, FocusTarget, MousePosition};
use windoz_types::{Direction, Effect, PlatformQuery, Point, Rect, WindowId};

use super::{from_bool, Env, Io, FAIL, NO_WINDOW_IS_FOCUSED, SUCC};
use crate::model::{LiveFocus, Place};
use crate::state::State;

impl State {
    pub(crate) fn is_window_fullscreen(&self, w: WindowId) -> bool {
        self.windows
            .get(&w)
            .and_then(|win| win.workspace.as_ref())
            .and_then(|ws| self.workspaces.get(ws))
            .map(|ws| ws.tree.fullscreen_window() == Some(w))
            .unwrap_or(false)
    }

    pub(crate) fn is_window_native_fullscreen(&self, w: WindowId) -> bool {
        self.windows
            .get(&w)
            .map(|x| x.place == Place::NativeFullscreen || x.info.is_native_fullscreen)
            .unwrap_or(false)
    }

    /// Tree neighbour of a window in its workspace.
    fn tree_neighbor(
        &self,
        w: WindowId,
        ws: &str,
        dir: Direction,
        include_floating: bool,
    ) -> Option<WindowId> {
        let win = self.windows.get(&w)?;
        if win.place != Place::Tree {
            return None;
        }
        let wsr = self.workspaces.get(ws)?;
        if !wsr.tree.contains(w) {
            return None;
        }
        if include_floating && !wsr.tree.floating_windows().is_empty() {
            let m = self.workspace_monitor(ws);
            let gaps = self.gaps_for_monitor(m);
            let rect = self.workspace_rect(m);
            wsr.tree.neighbor_with_floating(
                w,
                dir,
                rect,
                &gaps,
                self.config.accordion_padding as f64,
            )
        } else {
            wsr.tree.neighbor(w, dir, false)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cmd_focus(
        &mut self,
        target: &FocusTarget,
        ignore_floating: bool,
        boundaries: Boundaries,
        action: FocusBoundariesAction,
        fail_if_fullscreen: bool,
        fail_if_native_fullscreen: bool,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(None, None, env, io) else {
            return FAIL;
        };
        if let Some(w) = focus.window {
            if fail_if_fullscreen && self.is_window_fullscreen(w) {
                return FAIL;
            }
            if fail_if_native_fullscreen && self.is_window_native_fullscreen(w) {
                return FAIL;
            }
        }
        match target {
            FocusTarget::Direction(dir) => {
                let n = focus
                    .window
                    .and_then(|w| self.tree_neighbor(w, &focus.workspace, *dir, !ignore_floating));
                match n {
                    Some(n) => from_bool(self.focus_window(n)),
                    None => self.focus_hit_boundaries(&focus, *dir, boundaries, action, io),
                }
            }
            FocusTarget::WindowId(id) => {
                if self
                    .windows
                    .get(id)
                    .map(|w| w.is_managed())
                    .unwrap_or(false)
                {
                    from_bool(self.focus_window(*id))
                } else {
                    io.fail(format!("Can't find window with ID {id}"))
                }
            }
            FocusTarget::DfsIndex(i) => {
                let w = self
                    .workspaces
                    .get(&focus.workspace)
                    .and_then(|ws| ws.tree.tiling_windows().get(*i as usize).copied());
                match w {
                    Some(w) => from_bool(self.focus_window(w)),
                    None => io.fail(format!("Can't find window with DFS index {i}")),
                }
            }
            FocusTarget::Dfs(d) => {
                let windows = self
                    .workspaces
                    .get(&focus.workspace)
                    .map(|ws| ws.tree.tiling_windows())
                    .unwrap_or_default();
                let Some(cur) = windows.iter().position(|w| Some(*w) == focus.window) else {
                    return FAIL;
                };
                let n = windows.len() as isize;
                let mut t = cur as isize + if *d == DfsDirection::DfsNext { 1 } else { -1 };
                if t < 0 || t >= n {
                    match action {
                        FocusBoundariesAction::Stop => return SUCC,
                        FocusBoundariesAction::Fail => return FAIL,
                        FocusBoundariesAction::WrapAroundTheWorkspace => t = t.rem_euclid(n),
                        FocusBoundariesAction::WrapAroundAllMonitors => {
                            return io.fail("Must be discarded by args parser")
                        }
                    }
                }
                from_bool(self.focus_window(windows[t as usize]))
            }
        }
    }

    fn focus_wrap_around_the_workspace(
        &mut self,
        focus: &LiveFocus,
        dir: Direction,
        io: &mut Io,
    ) -> i32 {
        let edge = self
            .workspaces
            .get(&focus.workspace)
            .and_then(|ws| ws.tree.edge_window(dir.opposite()));
        match edge {
            Some(w) => from_bool(self.focus_window(w)),
            None => io.fail(NO_WINDOW_IS_FOCUSED),
        }
    }

    fn focus_hit_boundaries(
        &mut self,
        focus: &LiveFocus,
        dir: Direction,
        boundaries: Boundaries,
        action: FocusBoundariesAction,
        io: &mut Io,
    ) -> i32 {
        match boundaries {
            Boundaries::Workspace => match action {
                FocusBoundariesAction::Stop => SUCC,
                FocusBoundariesAction::Fail => FAIL,
                FocusBoundariesAction::WrapAroundTheWorkspace => {
                    self.focus_wrap_around_the_workspace(focus, dir, io)
                }
                FocusBoundariesAction::WrapAroundAllMonitors => {
                    io.fail("Must be discarded by args parser")
                }
            },
            Boundaries::AllMonitorsOuterFrame => {
                let current = self.workspace_monitor(&focus.workspace);
                let (list, idx) = self.find_relative_monitor(current, dir);
                let n = list.len() as isize;
                if idx >= 0 && idx < n {
                    let ws = self.active_workspace_of(list[idx as usize]);
                    return from_bool(self.focus_workspace(&ws));
                }
                if n == 0 {
                    return io.fail("Should never happen. Can't find the current monitor");
                }
                let wrapped = list[idx.rem_euclid(n) as usize];
                match action {
                    FocusBoundariesAction::Stop => SUCC,
                    FocusBoundariesAction::Fail => FAIL,
                    FocusBoundariesAction::WrapAroundTheWorkspace => {
                        self.focus_wrap_around_the_workspace(focus, dir, io)
                    }
                    FocusBoundariesAction::WrapAroundAllMonitors => {
                        let ws = self.active_workspace_of(wrapped);
                        if let Some(edge) = self
                            .workspaces
                            .get(&ws)
                            .and_then(|x| x.tree.edge_window(dir.opposite()))
                        {
                            self.mark_most_recent(edge);
                        }
                        from_bool(self.focus_workspace(&ws))
                    }
                }
            }
        }
    }

    pub(crate) fn cmd_focus_back_and_forth(&mut self, io: &mut Io) -> i32 {
        match self.prev_focus_live() {
            Some(f) => from_bool(self.set_focus(f)),
            None => io.fail("Prev window has been closed"),
        }
    }

    /// Frame of a window as last applied (or reported).
    pub(crate) fn window_rect(&self, w: WindowId) -> Option<Rect> {
        let win = self.windows.get(&w)?;
        Some(win.last_applied.unwrap_or(win.info.frame))
    }

    pub(crate) fn cmd_move_mouse(
        &mut self,
        position: MousePosition,
        fail_if_noop: bool,
        env: &Env,
        io: &mut Io,
        q: &dyn PlatformQuery,
    ) -> i32 {
        let mouse = q.mouse_position();
        let Some(focus) = self.resolve_target(None, None, env, io) else {
            return FAIL;
        };
        let warp = |s: &mut State, p: Point| {
            s.effect(Effect::WarpMouse { position: p });
            SUCC
        };
        match position {
            MousePosition::WindowLazyCenter | MousePosition::WindowForceCenter => {
                let Some(w) = focus.window else {
                    return io.fail(NO_WINDOW_IS_FOCUSED);
                };
                let Some(rect) = self.window_rect(w) else {
                    return io.fail(format!("Failed to get rect of window '{w}'"));
                };
                if position == MousePosition::WindowLazyCenter && rect.contains(mouse) {
                    if fail_if_noop {
                        return FAIL;
                    }
                    return io.succ_msg(
                        "The mouse already belongs to the window. Tip: use --fail-if-noop to exit with non-zero code",
                    );
                }
                warp(self, rect.center())
            }
            MousePosition::MonitorLazyCenter | MousePosition::MonitorForceCenter => {
                let m = self.workspace_monitor(&focus.workspace);
                let rect = self.monitors[m].rect();
                if position == MousePosition::MonitorLazyCenter && rect.contains(mouse) {
                    if fail_if_noop {
                        return FAIL;
                    }
                    return io.succ_msg(
                        "The mouse already belongs to the monitor. Tip: use --fail-if-noop to exit with non-zero code",
                    );
                }
                warp(self, rect.center())
            }
        }
    }
}
