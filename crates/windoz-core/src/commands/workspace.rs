//! Workspace and monitor commands: `workspace`, `workspace-back-and-forth`,
//! `move-node-to-workspace`, `summon-workspace`, `move-workspace-to-monitor`, `focus-monitor`,
//! `move-node-to-monitor`.
//!
//! Ported from AeroSpace (MIT), Sources/AppBundle/command/impl/{WorkspaceCommand,
//! MoveNodeToWorkspaceCommand, SummonWorkspaceCommand, MoveWorkspaceToMonitorCommand,
//! FocusMonitorCommand, MoveNodeToMonitorCommand}.swift.

use windoz_command::{MonitorTarget, NextPrev, WorkspaceTarget};
use windoz_tree::InsertPosition;
use windoz_types::{Rect, WindowId};

use super::{from_bool, Env, Io, FAIL, NO_WINDOW_IS_FOCUSED, SUCC};
use crate::model::{compare_workspace_names, LiveFocus, Place};
use crate::state::State;

impl State {
    /// AeroSpace `getNextPrevWorkspace`.
    pub(crate) fn next_prev_workspace(
        &mut self,
        current: &str,
        next: bool,
        wrap: bool,
        stdin: Option<&str>,
        target: &LiveFocus,
    ) -> Result<String, String> {
        let list: Vec<String> = match stdin {
            Some(s) => s
                .split_whitespace()
                .map(str::to_string)
                .filter(|w| !w.is_empty())
                .collect(),
            None => {
                let mon = self.workspace_monitor(current);
                let mut v: Vec<String> = self
                    .workspaces
                    .keys()
                    .filter(|n| self.workspace_monitor(n) == mon)
                    .cloned()
                    .collect();
                if !v.iter().any(|n| n == current) {
                    v.push(current.to_string());
                }
                v.sort_by(|a, b| compare_workspace_names(a, b));
                v
            }
        };
        if list.is_empty() {
            return Err("The list of workspaces is empty".to_string());
        }
        let n = list.len() as isize;
        let index = list
            .iter()
            .position(|w| *w == target.workspace)
            .map(|i| if next { i as isize + 1 } else { i as isize - 1 })
            .unwrap_or(0);
        if wrap {
            return Ok(list[index.rem_euclid(n) as usize].clone());
        }
        if index >= 0 && index < n {
            Ok(list[index as usize].clone())
        } else if index >= n {
            Err("Reached the end of the supplied workspaces list".to_string())
        } else {
            // Typo kept for byte compatibility with AeroSpace 0.21.3.
            Err("Rached the beginning of the supplied workspaces list".to_string())
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cmd_workspace(
        &mut self,
        target: &WorkspaceTarget,
        auto_back_and_forth: bool,
        fail_if_noop: bool,
        wrap: bool,
        use_stdin: bool,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(None, None, env, io) else {
            return FAIL;
        };
        let focused_ws = focus.workspace.clone();
        let name = match target {
            WorkspaceTarget::NextPrev(np) => {
                let stdin = if use_stdin {
                    Some(io.stdin.clone().unwrap_or_default())
                } else {
                    None
                };
                match self.next_prev_workspace(
                    &focused_ws,
                    *np == NextPrev::Next,
                    wrap,
                    stdin.as_deref(),
                    &focus,
                ) {
                    Ok(w) => w,
                    Err(e) => return io.fail(e),
                }
            }
            WorkspaceTarget::Name(n) => {
                if auto_back_and_forth && focused_ws == *n {
                    return self.cmd_workspace_back_and_forth();
                }
                n.clone()
            }
        };
        if focused_ws == name {
            if fail_if_noop {
                return FAIL;
            }
            return io.succ_msg(format!(
                "Workspace '{name}' is already focused. Tip: use --fail-if-noop to exit with non-zero code"
            ));
        }
        from_bool(self.focus_workspace(&name))
    }

    pub(crate) fn cmd_workspace_back_and_forth(&mut self) -> i32 {
        match self.prev_workspace.clone() {
            Some(ws) => from_bool(self.focus_workspace(&ws)),
            None => FAIL,
        }
    }

    /// Detach a window from its workspace tree. Returns (was floating, floating frame).
    pub(crate) fn detach_from_tree(&mut self, w: WindowId) -> Option<(bool, Rect)> {
        let win = self.windows.get(&w)?;
        if win.place != Place::Tree {
            return None;
        }
        let ws = win.workspace.clone()?;
        let frame = win.last_applied.unwrap_or(win.info.frame);
        let wsr = self.workspaces.get_mut(&ws)?;
        let floating = wsr.tree.is_floating(w);
        let frame = if floating {
            wsr.tree.floating_frame(w).unwrap_or(frame)
        } else {
            frame
        };
        wsr.tree.remove(w);
        Some((floating, frame))
    }

    /// AeroSpace `moveWindowToWorkspace`.
    pub(crate) fn move_window_to_workspace(
        &mut self,
        w: WindowId,
        target_ws: &str,
        io: &mut Io,
        focus_follows: bool,
        fail_if_noop: bool,
        pos: InsertPosition,
    ) -> i32 {
        let Some(win) = self.windows.get(&w) else {
            return io.fail(format!("Can't find window with ID {w}"));
        };
        if win.workspace.as_deref() == Some(target_ws) {
            if fail_if_noop {
                return FAIL;
            }
            return io.succ_msg(format!(
                "Window '{w}' already belongs to workspace '{target_ws}'. Tip: use --fail-if-noop to exit with non-zero code"
            ));
        }
        self.ensure_ws(target_ws);
        self.place_window_on_workspace(w, target_ws, pos);
        if focus_follows {
            from_bool(self.focus_window(w))
        } else {
            SUCC
        }
    }

    /// Move a window (tree or special) to another workspace, keeping its tiling/floating kind.
    pub(crate) fn place_window_on_workspace(
        &mut self,
        w: WindowId,
        target_ws: &str,
        pos: InsertPosition,
    ) {
        self.ensure_ws(target_ws);
        let detached = self.detach_from_tree(w);
        if let Some(win) = self.windows.get_mut(&w) {
            win.workspace = Some(target_ws.to_string());
            win.last_workspace = Some(target_ws.to_string());
        }
        if let Some((floating, frame)) = detached {
            if let Some(wsr) = self.workspaces.get_mut(target_ws) {
                if floating {
                    wsr.tree.insert_floating(w, frame);
                } else {
                    let pos = match pos {
                        InsertPosition::After(t) | InsertPosition::Before(t)
                            if !wsr.tree.contains(t) || wsr.tree.is_floating(t) =>
                        {
                            InsertPosition::AppendToRoot
                        }
                        p => p,
                    };
                    wsr.tree.insert_tiling(w, pos);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cmd_move_node_to_workspace(
        &mut self,
        target: &WorkspaceTarget,
        window_id: Option<WindowId>,
        focus_follows: bool,
        wrap: bool,
        fail_if_noop: bool,
        use_stdin: bool,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(window_id, None, env, io) else {
            return FAIL;
        };
        let Some(w) = focus.window else {
            return io.fail(NO_WINDOW_IS_FOCUSED);
        };
        let target_ws = match target {
            WorkspaceTarget::NextPrev(np) => {
                let Some(subject) = self.windows.get(&w).and_then(|x| x.workspace.clone()) else {
                    return io.fail(format!("Window {w} doesn't belong to any workspace"));
                };
                let stdin = if use_stdin {
                    Some(io.stdin.clone().unwrap_or_default())
                } else {
                    None
                };
                match self.next_prev_workspace(
                    &subject,
                    *np == NextPrev::Next,
                    wrap,
                    stdin.as_deref(),
                    &focus,
                ) {
                    Ok(ws) => ws,
                    Err(e) => return io.fail(e),
                }
            }
            WorkspaceTarget::Name(n) => n.clone(),
        };
        self.move_window_to_workspace(
            w,
            &target_ws,
            io,
            focus_follows,
            fail_if_noop,
            InsertPosition::AppendToRoot,
        )
    }

    pub(crate) fn cmd_summon_workspace(
        &mut self,
        name: &str,
        fail_if_noop: bool,
        io: &mut Io,
    ) -> i32 {
        self.ensure_ws(name);
        let focused = self.live_focus().workspace;
        let monitor = self.workspace_monitor(&focused);
        if self.active_workspace_of(monitor) == name {
            if fail_if_noop {
                return FAIL;
            }
            return io.succ_msg(format!(
                "Workspace '{name}' is already visible on the focused monitor. Tip: use --fail-if-noop to exit with non-zero code"
            ));
        }
        let point = self.monitors[monitor].key();
        if self.set_active_workspace(point, name) {
            self.ensure_visible_workspaces();
            from_bool(self.focus_workspace(name))
        } else {
            let mname = self.monitors[monitor].info.name.clone();
            io.fail(format!(
                "Can't move workspace '{name}' to monitor '{mname}'. workspace-to-monitor-force-assignment doesn't allow it"
            ))
        }
    }

    pub(crate) fn cmd_move_workspace_to_monitor(
        &mut self,
        workspace: Option<&str>,
        target: &MonitorTarget,
        wrap: bool,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(None, workspace, env, io) else {
            return FAIL;
        };
        let ws = focus.workspace;
        let prev = self.workspace_monitor(&ws);
        match self.resolve_monitor_target(target, prev, wrap) {
            Ok(m) => {
                if m == prev {
                    return SUCC;
                }
                let point = self.monitors[m].key();
                if self.set_active_workspace(point, &ws) {
                    self.ensure_visible_workspaces();
                    // Focus follows the workspace.
                    if self.focus.workspace == ws {
                        self.focus.monitor = self.monitors[m].id;
                    }
                    SUCC
                } else {
                    let mname = self.monitors[m].info.name.clone();
                    io.fail(format!(
                        "Can't move workspace '{ws}' to monitor '{mname}'. workspace-to-monitor-force-assignment doesn't allow it"
                    ))
                }
            }
            Err(e) => io.fail(e),
        }
    }

    pub(crate) fn cmd_focus_monitor(
        &mut self,
        target: &MonitorTarget,
        wrap: bool,
        env: &Env,
        io: &mut Io,
    ) -> i32 {
        let Some(focus) = self.resolve_target(None, None, env, io) else {
            return FAIL;
        };
        let current = self.workspace_monitor(&focus.workspace);
        match self.resolve_monitor_target(target, current, wrap) {
            Ok(m) => {
                let ws = self.active_workspace_of(m);
                from_bool(self.focus_workspace(&ws))
            }
            Err(e) => io.fail(e),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cmd_move_node_to_monitor(
        &mut self,
        target: &MonitorTarget,
        window_id: Option<WindowId>,
        focus_follows: bool,
        wrap: bool,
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
        let Some(ws) = self.window_visual_workspace(w) else {
            return io.fail(format!(
                "Window {w} is not part of tree (minimized or hidden)"
            ));
        };
        let current = self.workspace_monitor(&ws);
        match self.resolve_monitor_target(target, current, wrap) {
            Ok(m) => {
                let target_ws = self.active_workspace_of(m);
                let pos = match target {
                    MonitorTarget::Direction(dir) if dir.is_positive() => {
                        let root_orientation = self
                            .workspaces
                            .get(&target_ws)
                            .map(|x| x.tree.root_layout().1);
                        let first = self
                            .workspaces
                            .get(&target_ws)
                            .and_then(|x| x.tree.tiling_windows().first().copied());
                        match (root_orientation, first) {
                            (Some(o), Some(f)) if o == dir.orientation() => {
                                InsertPosition::Before(f)
                            }
                            _ => InsertPosition::AppendToRoot,
                        }
                    }
                    _ => InsertPosition::AppendToRoot,
                };
                self.move_window_to_workspace(w, &target_ws, io, focus_follows, fail_if_noop, pos)
            }
            Err(e) => io.fail(e),
        }
    }
}
