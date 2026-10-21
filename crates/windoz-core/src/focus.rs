//! Focus model: frozen/live focus, previous focus and previous workspace, and detection of
//! focus changes that fire callbacks and subscribe events.
//!
//! Ported from AeroSpace (MIT), Sources/AppBundle/focus.swift.

use windoz_types::WindowId;

use crate::model::{FrozenFocus, LiveFocus, Place};
use crate::state::State;

impl State {
    /// Workspace a window visually belongs to (None for minimized windows and popups).
    pub fn window_visual_workspace(&self, w: WindowId) -> Option<String> {
        let win = self.windows.get(&w)?;
        match win.place {
            Place::Tree | Place::HiddenApp | Place::NativeFullscreen | Place::Ghost => {
                win.workspace.clone()
            }
            Place::Minimized | Place::Popup => None,
        }
    }

    /// The window that gets focus when `ws` is activated (AeroSpace `toLiveFocus`).
    pub fn workspace_live_focus(&self, ws: &str) -> LiveFocus {
        let mut window = self
            .workspaces
            .get(ws)
            .and_then(|w| w.tree.most_recent_window());
        if window.is_none() {
            window = self
                .windows
                .values()
                .find(|w| {
                    w.workspace.as_deref() == Some(ws)
                        && matches!(w.place, Place::HiddenApp | Place::NativeFullscreen)
                })
                .map(|w| w.id());
        }
        LiveFocus {
            window,
            workspace: ws.to_string(),
        }
    }

    pub fn window_live_focus(&self, w: WindowId) -> Option<LiveFocus> {
        self.window_visual_workspace(w).map(|ws| LiveFocus {
            window: Some(w),
            workspace: ws,
        })
    }

    fn frozen_live(&self, f: &FrozenFocus) -> LiveFocus {
        let ws_focus = self.workspace_live_focus(&f.workspace);
        let win_focus = f
            .window
            .and_then(|w| self.window_live_focus(w))
            .unwrap_or_else(|| ws_focus.clone());
        if win_focus.workspace != ws_focus.workspace {
            ws_focus
        } else {
            win_focus
        }
    }

    pub fn live_focus(&self) -> LiveFocus {
        self.frozen_live(&self.focus)
    }

    pub fn focused_window(&self) -> Option<WindowId> {
        self.live_focus().window
    }

    pub fn freeze(&self, f: &LiveFocus) -> FrozenFocus {
        let monitor = self.workspace_monitor(&f.workspace);
        FrozenFocus {
            window: f.window,
            workspace: f.workspace.clone(),
            monitor: self.monitors[monitor].id,
        }
    }

    /// Mark a window as the most recently used one in its workspace tree.
    pub fn mark_most_recent(&mut self, w: WindowId) {
        let Some(win) = self.windows.get(&w) else {
            return;
        };
        if win.place != Place::Tree {
            return;
        }
        let Some(ws) = win.workspace.clone() else {
            return;
        };
        if let Some(wsr) = self.workspaces.get_mut(&ws) {
            if wsr.tree.contains(w) {
                wsr.tree.mark_focused(w);
            }
        }
    }

    /// AeroSpace `setFocus(to:)`. Activates the workspace on its monitor.
    pub fn set_focus(&mut self, new: LiveFocus) -> bool {
        self.ensure_ws(&new.workspace);
        let frozen = self.freeze(&new);
        if frozen == self.focus {
            return true;
        }
        let old = self.live_focus();
        if old.workspace != new.workspace {
            if let Some(w) = old.window {
                self.mark_most_recent(w);
            }
        }
        // Switching to another tiling window of the same workspace exits `fullscreen`.
        if let Some(w) = new.window {
            if let Some(ws) = self.workspaces.get_mut(&new.workspace) {
                if let Some(fs) = ws.tree.fullscreen_window() {
                    if fs != w && ws.tree.contains(w) && !ws.tree.is_floating(w) {
                        ws.tree.set_fullscreen(None, false);
                    }
                }
            }
        }
        self.focus = frozen;
        let monitor = self.workspace_monitor(&new.workspace);
        let point = self.monitors[monitor].key();
        let status = self.set_active_workspace(point, &new.workspace);
        if let Some(w) = new.window {
            self.mark_most_recent(w);
        }
        self.ensure_visible_workspaces();
        status
    }

    pub fn focus_window(&mut self, w: WindowId) -> bool {
        match self.window_live_focus(w) {
            Some(f) => self.set_focus(f),
            None => false,
        }
    }

    pub fn focus_workspace(&mut self, ws: &str) -> bool {
        self.ensure_ws(ws);
        let f = self.workspace_live_focus(ws);
        self.set_focus(f)
    }

    /// Compare against the last known focus; update previous focus/workspace and fire
    /// `on-focus-changed`, `exec-on-workspace-change`, `on-focused-monitor-changed` (and the
    /// subscribe events). AeroSpace `checkOnFocusChangedCallbacks`.
    pub fn check_focus_changes(&mut self, q: &dyn windoz_types::PlatformQuery) {
        let live = self.live_focus();
        let frozen = self.freeze(&live);
        let last = self.last_known_focus.clone();
        let focus_changed = frozen != last;
        let ws_changed = frozen.workspace != last.workspace;
        let monitor_changed = frozen.monitor != last.monitor;
        if focus_changed {
            self.prev_focus = Some(last.clone());
        }
        if ws_changed {
            self.prev_workspace = Some(last.workspace.clone());
        }
        self.last_known_focus = frozen.clone();
        if self.startup_session || self.in_focus_callback || !self.enabled {
            return;
        }
        self.in_focus_callback = true;
        if focus_changed {
            self.fire_focus_changed(&live, &mut crate::commands::Io::default(), q);
        }
        if ws_changed {
            self.fire_workspace_changed(&last.workspace, &frozen.workspace, &live);
        }
        if monitor_changed {
            self.fire_focused_monitor_changed(&live, &mut crate::commands::Io::default(), q);
        }
        self.in_focus_callback = false;
    }

    /// AeroSpace `prevFocus`: previous focus if it still resolves to something else.
    pub fn prev_focus_live(&self) -> Option<LiveFocus> {
        let p = self.prev_focus.as_ref()?;
        if !self.workspaces.contains_key(&p.workspace) && p.window.is_none() {
            return None;
        }
        let live = self.frozen_live(p);
        if live == self.live_focus() {
            None
        } else {
            Some(live)
        }
    }
}
