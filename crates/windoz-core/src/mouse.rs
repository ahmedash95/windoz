//! Mouse: dragging tiled windows (move → swap/insert, other monitor → that workspace; resize →
//! weights) and focus-follows-mouse.
//!
//! Ported from AeroSpace (MIT), Sources/AppBundle/mouse/{moveWithMouse,resizeWithMouse,
//! focusFollowsMouse}.swift.

use windoz_tree::InsertPosition;
use windoz_types::{Effect, Orientation, Point, Rect, WindowId};

use crate::model::Place;
use crate::state::State;

/// A tiled window being moved or resized with the mouse.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Drag {
    pub window: WindowId,
    /// Frame we had applied before the drag started.
    pub start: Option<Rect>,
}

impl State {
    pub fn on_mouse_up(&mut self, position: Point) {
        let Some(drag) = self.drag.take() else { return };
        let w = drag.window;
        let Some(win) = self.windows.get(&w) else {
            return;
        };
        if win.place != Place::Tree {
            return;
        }
        let Some(ws) = win.workspace.clone() else {
            return;
        };
        let cur = win.info.frame;
        let resized = drag
            .start
            .map(|s| (s.width - cur.width).abs() > 5.0 || (s.height - cur.height).abs() > 5.0)
            .unwrap_or(false);
        let padding = self.config.accordion_padding as f64;
        if resized {
            let m = self.workspace_monitor(&ws);
            let rect = self.workspace_rect(m);
            let gaps = self.gaps_for_monitor(m);
            if let Some(x) = self.workspaces.get_mut(&ws) {
                x.tree.resize_to_frame(w, cur, rect, &gaps);
            }
        } else {
            let m = self.monitor_approx(position);
            let target_ws = self.active_workspace_of(m);
            let rect = self.workspace_rect(m);
            let gaps = self.gaps_for_monitor(m);
            let swap_target = self
                .workspaces
                .get(&target_ws)
                .and_then(|x| x.tree.tiling_window_at(position, rect, &gaps, padding))
                .filter(|t| *t != w);
            if target_ws != ws {
                let pos = match swap_target {
                    Some(t) => {
                        let orientation = self
                            .workspaces
                            .get(&target_ws)
                            .and_then(|x| {
                                x.tree
                                    .container_layout(windoz_tree::ContainerTarget::ParentOf(t))
                            })
                            .map(|(_, o)| o)
                            .unwrap_or(Orientation::Horizontal);
                        let center = self.window_rect(t).map(|r| r.center()).unwrap_or(position);
                        let after = match orientation {
                            Orientation::Horizontal => position.x >= center.x,
                            Orientation::Vertical => position.y >= center.y,
                        };
                        if after {
                            InsertPosition::After(t)
                        } else {
                            InsertPosition::Before(t)
                        }
                    }
                    None => match self
                        .workspaces
                        .get(&target_ws)
                        .and_then(|x| x.tree.tiling_windows().first().copied())
                    {
                        Some(first) => InsertPosition::Before(first),
                        None => InsertPosition::AppendToRoot,
                    },
                };
                self.place_window_on_workspace(w, &target_ws, pos);
                self.focus_window(w);
            } else if let Some(t) = swap_target {
                if let Some(x) = self.workspaces.get_mut(&ws) {
                    x.tree.swap(w, t);
                }
            }
        }
        if let Some(win) = self.windows.get_mut(&w) {
            win.last_applied = None;
            win.reapplied = None;
        }
    }

    pub fn on_mouse_moved(&mut self, position: Point) {
        if !self.config.focus_follows_mouse || !self.enabled || self.drag.is_some() {
            return;
        }
        let m = self.monitor_approx(position);
        let Some(ws) = self.visible_ws_of(m) else {
            return;
        };
        let Some(wsr) = self.workspaces.get(&ws) else {
            return;
        };
        let mut target = None;
        for f in wsr.tree.floating_windows().into_iter().rev() {
            if wsr
                .tree
                .floating_frame(f)
                .map(|r| r.contains(position))
                .unwrap_or(false)
            {
                target = Some(f);
                break;
            }
        }
        if target.is_none() {
            target = wsr.tree.fullscreen_window();
        }
        if target.is_none() {
            let rect = self.workspace_rect(m);
            let gaps = self.gaps_for_monitor(m);
            target = wsr.tree.tiling_window_at(
                position,
                rect,
                &gaps,
                self.config.accordion_padding as f64,
            );
        }
        let Some(t) = target else { return };
        if self.focused_window() == Some(t) {
            return;
        }
        if self.focus_window(t) {
            self.effect(Effect::FocusWindow { id: t });
            self.native_focus = Some(t);
        }
    }
}
